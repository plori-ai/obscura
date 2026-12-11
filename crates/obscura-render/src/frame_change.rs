use crate::CaptureRegion;
use obscura_dom::{DomTree, NodeId};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum FrameChange {
    Nothing,
    Composite,
    Paint,
    #[default]
    Layout,
}

/// The strongest observed change wins when several mutations affect a node during one frame.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RasterChange {
    Position,
    Composite,
    Content,
}

pub struct VideoStyleProbe {
    styles: Vec<(NodeId, crate::LayoutStyle, Option<crate::Rect>)>,
    forced: Vec<NodeId>,
    foreign: HashSet<NodeId>,
    generated: Vec<crate::dom::GeneratedBox>,
}

// At the 3.6 µs per node measured on the development host on 2026-11-30, 512 nodes fit the 2 ms thread CPU budget.
const VIDEO_STYLE_PROBE_NODE_BUDGET: usize = 512;

fn foreign_owners(tree: &DomTree) -> (HashMap<NodeId, NodeId>, Vec<(NodeId, String)>) {
    let mut owners = HashMap::new();
    let mut uses = Vec::new();
    for id in tree.descendants(tree.document()) {
        let Some(node) = tree.borrow_node(id) else { continue };
        let element = node.as_element();
        let owner = node.parent.and_then(|parent| owners.get(&parent).copied())
            .or_else(|| element.filter(|tag| tag.ns.as_ref() != "http://www.w3.org/1999/xhtml").map(|_| id));
        let Some(owner) = owner else { continue };
        owners.insert(id, owner);
        if element.is_some_and(|tag| tag.local.as_ref() == "use") {
            if let Some(fragment) = node.get_attribute("href").or_else(|| node.get_attribute("xlink:href"))
                .and_then(|href| href.strip_prefix('#')).filter(|fragment| !fragment.is_empty())
            {
                uses.push((owner, fragment.to_owned()));
            }
        }
    }
    (owners, uses)
}

impl VideoStyleProbe {
    pub fn capture(
        tree: &obscura_dom::DomTree, prepared: &crate::PreparedRender,
        sheets: &mut crate::css::StylesheetCache, mutations: &[crate::dom::RetainedStyleMutation],
    ) -> Option<Self> {
        let declined = |reason| { crate::frame_stats::probe_declined(reason); None };
        use crate::dom::{RetainedStyleMutation, TreeStyleMutation};
        let mut nodes = crate::dom::video_style_scope(tree, prepared.viewport(), sheets, mutations)?;
        let layout = prepared.layout();
        let mut forced = Vec::new();
        let mut direct = Vec::new();
        let (owners, uses) = foreign_owners(tree);
        let mut affected_ids = HashSet::new();
        for mutation in mutations {
            match mutation {
                RetainedStyleMutation::Tree(tree_mutation) => {
                    for parent in tree_mutation.parents() {
                        forced.push(parent);
                        if layout.styles.get(&parent).is_some_and(|style| style.display_contents)
                            && !owners.contains_key(&parent)
                        {
                            let mut ancestors = std::iter::successors(crate::dom::rendered_parent(tree, parent), |node| {
                                crate::dom::rendered_parent(tree, *node)
                            });
                            forced.extend(ancestors.find(|node| layout.rects.contains_key(node) &&
                                layout.styles.get(node).is_some_and(|style| !style.display_contents)));
                        }
                    }
                    match tree_mutation {
                        TreeStyleMutation::Insert { node, .. } => direct.push(*node),
                        TreeStyleMutation::Remove { removed_ids, .. } | TreeStyleMutation::Replace { removed_ids, .. }
                            if !uses.is_empty() => {
                            affected_ids.extend(removed_ids.iter().cloned());
                        }
                        _ => {}
                    }
                }
                RetainedStyleMutation::Attribute(attribute) => {
                    direct.push(attribute.node);
                    let name = attribute.name.to_ascii_lowercase();
                    if name == "id" && !uses.is_empty() { affected_ids.extend(attribute.old_value.iter().cloned()); }
                    if !matches!(name.as_str(), "style" | "class" | "id") && !name.starts_with("data-") {
                        forced.push(attribute.node);
                    }
                }
                _ => {}
            }
        }
        nodes.extend(direct);
        nodes.extend(forced.iter().copied());
        let scoped_count = nodes.len();
        let mut foreign: HashSet<_> = nodes.iter().filter_map(|node| owners.get(node).copied()).collect();
        if !uses.is_empty() {
            let mut seen = HashSet::new();
            for &node in &nodes {
                let mut current = Some(node);
                while let Some(node) = current.filter(|&node| seen.insert(node)) {
                    current = tree.with_node(node, |data| {
                        if let Some(id) = data.get_attribute("id") { affected_ids.insert(id.to_owned()); }
                        data.parent
                    }).flatten();
                }
            }
            foreign.extend(uses.into_iter().filter_map(|(owner, id)| affected_ids.contains(&id).then_some(owner)));
        }
        forced.retain(|node| !owners.contains_key(node));
        forced.sort_unstable_by_key(|node| node.index());
        forced.dedup();

        nodes.retain(|node| !owners.contains_key(node));
        nodes.extend(foreign.iter().copied());
        let dirty_count = scoped_count.max(nodes.len());
        if dirty_count > VIDEO_STYLE_PROBE_NODE_BUDGET {
            crate::frame_stats::probe_declined(format_args!(
                "more than {VIDEO_STYLE_PROBE_NODE_BUDGET} dirty nodes ({dirty_count})"
            ));
            return None;
        }
        let mut styles = Vec::with_capacity(nodes.len().min(layout.styles.len()));
        for node in nodes {
            let Some(style) = layout.styles.get(&node) else { continue };
            if style.flex_basis_calc.is_some() || style.grid_calc_expressions.iter().any(|v| !v.is_empty()) {
                return declined("calc() flex or grid size in scope");
            }
            styles.push((node, style.clone(), layout.rects.get(&node).copied()));
        }
        Some(Self { styles, forced, foreign, generated: layout.generated_boxes.clone() })
    }

    pub fn finish(self, next: &crate::PreparedRender) -> FrameChange {
        self.finish_with_changed_nodes(next, &mut Vec::new())
    }

    pub fn finish_with_changed_nodes(self, next: &crate::PreparedRender, nodes: &mut Vec<NodeId>) -> FrameChange {
        self.finish_with_raster_changes(next, |id, _| nodes.push(id))
    }

    pub fn finish_with_raster_changes(
        self, next: &crate::PreparedRender, mut record: impl FnMut(NodeId, RasterChange),
    ) -> FrameChange {
        let mut change = if self.forced.is_empty() { FrameChange::Nothing } else { FrameChange::Layout };
        for node in self.forced { record(node, RasterChange::Content); }
        if !self.foreign.is_empty() { change = change.max(FrameChange::Paint); }
        for &node in &self.foreign { record(node, RasterChange::Content); }
        let fresh = &next.layout().generated_boxes;
        let same = |a: &crate::dom::GeneratedBox, b: &crate::dom::GeneratedBox| (a.host, a.kind) == (b.host, b.kind);
        let moved = self.generated.iter().filter(|old| !fresh.iter().any(|new| same(old, new)
                && (new.rect, new.text_start, new.text_end) == (old.rect, old.text_start, old.text_end)))
            .chain(fresh.iter().filter(|new| !self.generated.iter().any(|old| same(old, new))));
        for generated in moved {
            record(generated.host, RasterChange::Content);
            change = FrameChange::Layout;
        }
        for (node, old, rect) in self.styles {
            let layout = next.layout();
            let Some(new) = layout.styles.get(&node) else {
                record(node, RasterChange::Content);
                change = FrameChange::Layout;
                continue;
            };
            let next_rect = layout.rects.get(&node).copied();
            let foreign_changed = self.foreign.contains(&node) && old != *new;
            let (style_impact, raster) = style_change(old, new);
            let impact = if rect != next_rect || foreign_changed { FrameChange::Layout } else { style_impact };
            if impact != FrameChange::Nothing {
                let size_equal = rect.map(|r| (r.width, r.height)) == next_rect.map(|r| (r.width, r.height));
                record(node, if size_equal && !foreign_changed { raster } else { RasterChange::Content });
            }
            change = change.max(impact);
        }
        change
    }
}

fn style_change(mut old: crate::LayoutStyle, new: &crate::LayoutStyle) -> (FrameChange, RasterChange) {
    if old.used_preserve_3d() != new.used_preserve_3d()
        || old.establishes_positioning_containing_block() != new.establishes_positioning_containing_block() {
        return (FrameChange::Layout, RasterChange::Content);
    }
    let transformed = old.has_authored_transform() && new.has_authored_transform();
    let relayout = (old.opacity.unwrap_or(1.0) < 1.0) != (new.opacity.unwrap_or(1.0) < 1.0)
        || (old.opacity.unwrap_or(1.0) <= 0.0) != (new.opacity.unwrap_or(1.0) <= 0.0)
        || old.filter_blur.as_deref().map(<[_]>::len) != new.filter_blur.as_deref().map(<[_]>::len)
        || old.filter_color_ops.is_some() != new.filter_color_ops.is_some()
        || !old.filter_color_ops.as_deref().unwrap_or_default().iter().map(std::mem::discriminant)
            .eq(new.filter_color_ops.as_deref().unwrap_or_default().iter().map(std::mem::discriminant))
        || old.containing_block_triggers != new.containing_block_triggers;
    let mut impact = FrameChange::Nothing;
    macro_rules! compare_fields {
        ($class:expr, $($field:ident),+) => {
            $(if old.$field != new.$field {
                old.$field.clone_from(&new.$field);
                impact = impact.max($class);
            })+
        };
    }
    compare_fields!(FrameChange::Composite, opacity, transform_ops, transform_origin, individual_translate,
        individual_translate_expressions, individual_rotate, individual_scale);
    if crate::paint::RasterSourceClass::Filtered.retained() && old.point_filters().is_some() && new.point_filters().is_some()
        && (old.filter_color_ops.is_some() == new.filter_color_ops.is_some() || transformed) {
        compare_fields!(FrameChange::Composite, filter_color_ops, filter_blur);
        if transformed && old.containing_block_triggers ^ new.containing_block_triggers == crate::CB_TRIGGER_FILTER {
            compare_fields!(FrameChange::Layout, containing_block_triggers);
        }
    }
    compare_fields!(FrameChange::Layout, inset, inset_expressions);
    if old.mix_blend_mode.is_some() == new.mix_blend_mode.is_some() {
        compare_fields!(FrameChange::Layout, mix_blend_mode);
    }
    if old == *new {
        let raster = if impact == FrameChange::Nothing { RasterChange::Position } else { RasterChange::Composite };
        return (if relayout { FrameChange::Layout } else { impact }, raster);
    }
    compare_fields!(FrameChange::Composite, filter_blur, filter_color_ops);
    compare_fields!(FrameChange::Paint, background_color, color);
    (if !relayout && old == *new { impact } else { FrameChange::Layout }, RasterChange::Content)
}


#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameKey {
    pub realm: u64,
    pub document: u64,
    pub classified_activity: u64,
    pub composite: u64,
    pub paint: u64,
    pub active: bool,
    pub activity: u64,
    pub layout: u64,
    pub stylesheet: u64,
    pub scroll: u64,
    pub viewport: (f32, f32),
    pub region: CaptureRegion,
    pub background: [u8; 4],
}

impl FrameKey {
    pub fn unchanged(previous: Option<Self>, current: Option<Self>) -> bool {
        Self::change(previous, current) == FrameChange::Nothing
    }

    pub fn context_difference(self, next: Self) -> Option<&'static str> {
        [
            (self.realm != next.realm || self.document != next.document, "document replaced"),
            (self.stylesheet != next.stylesheet, "stylesheet changed"),
            (self.scroll != next.scroll, "scroll changed"),
            (self.viewport != next.viewport || self.region != next.region, "viewport or region changed"),
            (self.background != next.background, "background changed"),
            (next.activity.wrapping_sub(self.activity) != next.classified_activity.wrapping_sub(self.classified_activity),
                "unclassified DOM mutation"),
        ].into_iter().find_map(|(differs, name)| differs.then_some(name))
    }

    pub fn same_paint_context(self, next: Self) -> bool {
        self.realm == next.realm && self.document == next.document && self.stylesheet == next.stylesheet
            && self.scroll == next.scroll && self.viewport == next.viewport && self.region == next.region
            && self.background == next.background
            && next.activity.wrapping_sub(self.activity) == next.classified_activity.wrapping_sub(self.classified_activity)
    }

    pub fn change(previous: Option<Self>, current: Option<Self>) -> FrameChange {
        let (Some(old), Some(new)) = (previous, current) else { return FrameChange::Layout };
        if old.layout != new.layout || !old.same_paint_context(new) {
            FrameChange::Layout
        } else if old.paint != new.paint {
            FrameChange::Paint
        } else if old.composite != new.composite || new.active {
            FrameChange::Composite
        } else if old != new {
            FrameChange::Layout
        } else {
            FrameChange::Nothing
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_source_changes_when_opacity_flattens_a_scene() {
        let scene = crate::LayoutStyle { display: crate::Display::Block, preserve_3d: true, ..Default::default() };
        let flat = crate::LayoutStyle { opacity: Some(0.6), ..scene.clone() };
        assert_eq!(style_change(scene.clone(), &flat), (FrameChange::Layout, RasterChange::Content));
        assert_eq!(style_change(flat, &scene), (FrameChange::Layout, RasterChange::Content));
    }

    #[test]
    fn same_time_requires_the_same_viewport_surface_and_region() {
        let key = FrameKey {
            realm: 1, document: 1, classified_activity: 0, composite: 0, paint: 0, active: false,
            activity: 2,
            layout: 3,
            stylesheet: 4,
            scroll: 5,
            viewport: (64.0, 32.0),
            region: CaptureRegion::new(0.0, 0.0, 64.0, 32.0, 1.0),
            background: [255; 4],
        };
        assert!(FrameKey::unchanged(Some(key), Some(key)));
        assert!(!FrameKey::unchanged(None, None));
        for changed in [
            FrameKey {
                background: [0; 4],
                ..key
            },
            FrameKey {
                viewport: (32.0, 64.0),
                ..key
            },
            FrameKey {
                region: CaptureRegion::new(1.0, 0.0, 64.0, 32.0, 1.0),
                ..key
            },
        ] {
            assert!(!FrameKey::unchanged(Some(key), Some(changed)));
        }
    }
}
