use crate::CaptureRegion;

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum FrameChange {
    Nothing,
    Composite,
    Paint,
    #[default]
    Layout,
}

pub struct VideoStyleProbe {
    styles: Vec<(obscura_dom::NodeId, crate::LayoutStyle, Option<crate::Rect>)>,
    text_parents: Vec<obscura_dom::NodeId>,
}

impl VideoStyleProbe {
    pub fn capture(
        tree: &obscura_dom::DomTree, prepared: &crate::PreparedRender,
        sheets: &mut crate::css::StylesheetCache, mutations: &[crate::dom::RetainedStyleMutation],
    ) -> Option<Self> {
        let nodes = crate::dom::video_style_scope(tree, prepared.viewport(), sheets, mutations)?;
        let layout = prepared.layout();
        if !layout.generated_boxes.is_empty() { return None; }
        let mut styles = Vec::with_capacity(nodes.len());
        for node in nodes {
            let data = tree.borrow_node(node)?;
            if let Some(element) = data.as_element() {
                if element.ns.as_ref() != "http://www.w3.org/1999/xhtml" { return None; }
                let style = layout.styles.get(&node)?;
                if style.flex_basis_calc.is_some() || style.grid_calc_expressions.iter().any(|v| !v.is_empty()) {
                    return None;
                }
                styles.push((node, style.clone(), layout.rects.get(&node).copied()));
            }
        }
        let mut text_parents = Vec::new();
        for mutation in mutations {
            if let crate::dom::RetainedStyleMutation::Tree(tree_mutation) = mutation {
                text_parents.extend(tree_mutation.text_parents(tree)?.into_iter().flatten());
            }
        }
        text_parents.sort_unstable_by_key(|node| node.index());
        text_parents.dedup();
        Some(Self { styles, text_parents })
    }

    pub fn finish(self, next: &crate::PreparedRender) -> FrameChange {
        self.finish_with_changed_nodes(next, &mut Vec::new())
    }

    pub fn finish_with_changed_nodes(self, next: &crate::PreparedRender, nodes: &mut Vec<obscura_dom::NodeId>) -> FrameChange {
        if !next.layout().generated_boxes.is_empty() { return FrameChange::Layout; }
        let mut change = if self.text_parents.is_empty() { FrameChange::Nothing } else { FrameChange::Layout };
        nodes.extend(self.text_parents);
        for (node, old, rect) in self.styles {
            let layout = next.layout();
            let Some(new) = layout.styles.get(&node) else { nodes.clear(); return FrameChange::Layout };
            let impact = if layout.rects.get(&node).copied() != rect {
                FrameChange::Layout
            } else {
                style_change(old, new)
            };
            if impact != FrameChange::Nothing { nodes.push(node); }
            change = change.max(impact);
        }
        change
    }
}

fn style_change(mut old: crate::LayoutStyle, new: &crate::LayoutStyle) -> FrameChange {
    if (old.opacity.unwrap_or(1.0) < 1.0) != (new.opacity.unwrap_or(1.0) < 1.0)
        || (old.opacity.unwrap_or(1.0) <= 0.0) != (new.opacity.unwrap_or(1.0) <= 0.0)
        || old.filter_blur.as_deref().map(<[_]>::len) != new.filter_blur.as_deref().map(<[_]>::len)
        || old.filter_color_ops.is_some() != new.filter_color_ops.is_some()
        || !old.filter_color_ops.as_deref().unwrap_or_default().iter().map(std::mem::discriminant)
            .eq(new.filter_color_ops.as_deref().unwrap_or_default().iter().map(std::mem::discriminant))
        || old.containing_block_triggers != new.containing_block_triggers {
        return FrameChange::Layout;
    }
    let mut impact = FrameChange::Nothing;
    macro_rules! compare_fields {
        ($class:expr, $($field:ident),+) => {
            $(if old.$field != new.$field {
                old.$field.clone_from(&new.$field);
                impact = impact.max($class);
            })+
        };
    }
    compare_fields!(FrameChange::Composite, opacity, transform_ops, individual_translate,
        individual_translate_expressions, individual_rotate, individual_scale, transform_origin,
        filter_blur, filter_color_ops);
    compare_fields!(FrameChange::Paint, background_color, color);
    if old == *new { impact } else { FrameChange::Layout }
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
