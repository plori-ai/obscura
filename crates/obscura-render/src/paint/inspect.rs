//! Read the same prepared layout and scroll snapshot as viewport paint.
use super::{DomTree, NodeId, PreparedRender, ResolvedScrollState};
use crate::{Rect, dom::{rendered_descendants, rendered_parent, ScrollId}};
use std::collections::HashMap;

impl PreparedRender {
    pub fn document_scroll_limit(&self) -> (f32, f32) {
        self.scroll_tree.containers[0].max_offset
    }

    /// Distribute pixel deltas from the hit element outwards. Programmatic
    /// scrolling may move overflow:hidden containers, but a wheel cannot.
    pub fn wheel_scroll(
        &self, tree: &DomTree, scroll: &ResolvedScrollState, target: Option<NodeId>,
        remaining: &mut (f32, f32), mut moved: impl FnMut(Option<NodeId>, (f32, f32), (f32, f32)),
    ) {
        let mut apply = |id: ScrollId, axes: (bool, bool)| {
            let container = self.scroll_tree.containers[id.index()];
            let old = scroll.container_offsets[id.index()];
            let request = (
                if axes.0 { old.0 + remaining.0 } else { old.0 },
                if axes.1 { old.1 + remaining.1 } else { old.1 },
            );
            let new = self.scroll_tree.destination(id, request);
            if new == old { return; }
            // Rounding and snap points must never produce a reverse delta.
            let unused = |delta: f32, used: f32| (delta - used).clamp(delta.min(0.), delta.max(0.));
            remaining.0 = unused(remaining.0, new.0 - old.0);
            remaining.1 = unused(remaining.1, new.1 - old.1);
            moved(container.node, new, container.max_offset);
        };
        for node in std::iter::successors(target, |&n| rendered_parent(tree, n)).take(tree.len()) {
            let Some(id) = self.scroll_tree.node_container.get(node.index()).copied().flatten() else { continue };
            if id != ScrollId::ROOT {
                if let Some(style) = self.layout.styles.get(&node) {
                    apply(id, crate::style::wheel_axes(style));
                }
            }
        }
        let mut root = (true, true);
        let html = tree.find_child(tree.document(), |n| n.is_element());
        let body = html.and_then(|h| tree.find_child(h, |n| {
            n.as_element().is_some_and(|e| e.local.as_ref() == "body")
        }));
        for node in html.into_iter().chain(body) {
            if let Some(style) = self.layout.styles.get(&node).filter(|s| s.overflow_propagated_to_viewport) {
                let axes = crate::style::wheel_axes(style);
                root.0 &= axes.0;
                root.1 &= axes.1;
            }
        }
        apply(ScrollId::ROOT, root);
    }
}

fn has_area(r: Rect) -> bool {
    r.width > 0. && r.height > 0. && [r.x, r.y, r.width, r.height].iter().all(|n| n.is_finite())
}

fn visible(scroll: &ResolvedScrollState, id: NodeId, viewport: Rect, r: Rect) -> bool {
    has_area(r) && viewport.intersect(&r).is_some_and(|part| {
            scroll.inherited_clip_for(id).is_none_or(|clip| clip.intersect_rect(&part).is_some())
        })
}

impl PreparedRender {
    /// Emit unclipped CSS pixel boxes for fragments intersecting the viewport.
    /// Only request element geometry where the caller needs it.
    pub fn inspect_viewport(
        &self, tree: &DomTree, scroll: &ResolvedScrollState,
        wants_box: impl Fn(NodeId) -> bool,
        mut element: impl FnMut(NodeId, Rect, bool), mut text: impl FnMut(&str, Rect),
    ) {
        let viewport = Rect { width: self.viewport.0, height: self.viewport.1, ..Rect::default() };
        let layout = &self.layout;
        let paint = super::ScrollPaintState::from_resolved(tree, self.viewport,
            &self.viewport_fixed, scroll, None, None, (0., 0.));
        let mut svg_boxes = HashMap::new();
        for id in rendered_descendants(tree, tree.document()) {
            let Some(node) = tree.borrow_node(id) else { continue };
            let Some(parent) = node.as_element().map(|_| id).or_else(|| rendered_parent(tree, id)) else { continue };
            let Some(style) = layout.styles.get(&parent) else { continue };
            let tag = node.as_element().map(|e| e.local.as_ref());
            if matches!(tag, Some("script" | "style" | "title" | "noscript")) { continue; }
            if tag == Some("svg") && layout.rects.contains_key(&id) && !style.effectively_invisible {
                self.inspect_svg(tree, id, scroll, viewport, &wants_box, &mut svg_boxes, &mut text);
            }
            if node.is_element() && !style.effectively_invisible && wants_box(id) {
                let bounds = svg_boxes.remove(&id).or_else(|| self.viewport_rect_with_scroll(id, scroll))
                    .or_else(|| {
                        // usvg stores tspans as glyph spans, without element ids.
                        if !matches!(tag, Some("tspan" | "textPath")) { return None; }
                        tree.descendants(id).into_iter().filter_map(|n| {
                            tree.borrow_node(n)?.text_content_of_text_node()?;
                            self.svg_text_range(tree, scroll, n, 0, usize::MAX)
                        }).reduce(|a, b| a.union(&b))
                    });
                if let Some(rect) = bounds.filter(|&r| has_area(r)) {
                    // Focus can remain on a control after scrolling it out of view.
                    element(id, rect, visible(scroll, id, viewport, rect));
                }
            }
            if style.content_hidden { continue; }
            if let Some(marker) = style.marker.as_deref().filter(|m| node.is_element()
                && !m.inside && m.image.is_none() && !m.text.is_empty() && !style.effectively_invisible)
            {
                if let Some(rect) = layout.rects.get(&id) {
                    let font = marker.pseudo.as_deref().unwrap_or(style);
                    let width = super::measure_text(&marker.text, font.font_size.unwrap_or(16.),
                        crate::style::used_font_weight(font) >= 600, font.font_family.as_deref());
                    let height = layout.text_engine.inline_font_box_height(font);
                    let x = if style.direction == Some(taffy::Direction::Rtl) {
                        rect.x + rect.width - style.border.right - style.padding.right
                    } else { rect.x + style.border.left + style.padding.left - width };
                    let y = rect.y + style.border.top + style.padding.top
                        + (layout.text_engine.selected_line_height(style) - height) / 2.;
                    let mut r = layout.transforms.get(&id).copied().unwrap_or_default()
                        .map_rect(Rect { x, y, width, height });
                    let (dx, dy) = scroll.movement_for(id);
                    r.x += dx;
                    r.y += dy;
                    if visible(scroll, id, viewport, r) { text(&marker.text, r); }
                }
            }
            if !layout.ifc_items.contains_key(&id)
                && !layout.run_ifc_items.contains_key(&id) && !layout.word_ifc_items.contains_key(&id)
                && !layout.text_runs.contains_key(&id) && !matches!(tag, Some("input" | "select" | "textarea")) {
                continue;
            }
            let clip = paint.shaped_text_overflow_clip_for(layout, id);
            let offset = scroll.content_offset(&self.scroll_tree, id);
            let mut emit = |owner, value: &str, rect| {
                let Some(s) = layout.styles.get(&owner) else { return };
                if s.effectively_invisible || s.font_size == Some(0.) || value.trim().is_empty() { return; }
                let transform = layout.transforms.get(&owner).or_else(|| layout.transforms.get(&parent));
                let mut r = transform.map_or(rect, |m| m.map_rect(rect));
                let (x, y) = scroll.movement_for(id);
                r.x += x - offset.0;
                r.y += y - offset.1;
                if clip.as_ref().is_some_and(|c| c.intersect_rect(&r).is_none()) { return; }
                if visible(scroll, id, viewport, r) { text(value, r); }
            };
            for &index in layout.ifc_items.get(&id).into_iter()
                .chain(layout.run_ifc_items.get(&id).into_iter().flatten())
                .chain(layout.word_ifc_items.get(&id).into_iter().flatten())
            {
                layout.text_engine.inspect_item(index, parent, &layout.styles, &mut emit);
            }
            if !layout.word_ifc_items.contains_key(&id) {
                if let Some(runs) = layout.text_runs.get(&id) {
                    for (r, word) in runs { emit(parent, word, *r); }
                }
            }
            if matches!(tag, Some("input" | "select" | "textarea")) {
                let Some(rect) = layout.rects.get(&id) else { continue };
                let kind = node.get_attribute("type").unwrap_or("").to_ascii_lowercase();
                if matches!(kind.as_str(), "checkbox" | "radio" | "hidden") { continue; }
                let value = match tag {
                    Some("select") => super::selected_option_label(tree, id),
                    Some("textarea") if !tree.text_content(id).is_empty() => None,
                    _ => {
                        let value = tree.form_control_state(id).and_then(|c| c.value)
                            .or_else(|| node.get_attribute("value").map(str::to_owned));
                        match value.filter(|v| !v.is_empty()) {
                            Some(v) if kind == "password" => Some("•".repeat(v.chars().count())),
                            Some(v) => Some(v),
                            None => node.get_attribute("placeholder").map(str::to_owned),
                        }
                    }
                };
                if let Some(value) = value {
                    let height = layout.text_engine.inline_font_box_height(style);
                    let width = super::measure_text(&value, style.font_size.unwrap_or(16.),
                        crate::style::used_font_weight(style) >= 600, style.font_family.as_deref());
                    emit(id, &value, Rect { x: rect.x + style.padding.left + style.border.left,
                        y: rect.y + (rect.height - height) / 2., width: width.min(rect.width), height });
                }
            }
        }
    }

    // Resolve the whole SVG once. This preserves viewBox, inherited fonts,
    // anchors and nested transforms, including anonymous groups and <use>.
    fn inspect_svg(
        &self, tree: &DomTree, root: NodeId, scroll: &ResolvedScrollState, viewport: Rect,
        wants_box: &impl Fn(NodeId) -> bool, boxes: &mut HashMap<NodeId, Rect>,
        emit: &mut impl FnMut(&str, Rect),
    ) {
        let layout = &self.layout;
        let style = &layout.styles[&root];
        let content = crate::style::transform_box::content_rect(style, &layout.rects[&root]);
        if content.width <= 0. || content.height <= 0. { return; }
        let targets = tree.descendants(root).into_iter().filter(|&id| wants_box(id)).collect();
        let geometry = super::svg_transform::Geometry { targets, foreign: HashMap::new() };
        let mut markup = String::new();
        let mut ids = Vec::new();
        super::serialize_svg_node_with_effects(tree, root, true, Some(&layout.styles),
            Some(&layout.custom_properties), None, &mut markup, &mut ids, None, Some(&geometry));
        let Some(bytes) = super::svg_with_root_viewport(markup.as_bytes(), content.width, content.height, true) else { return };
        let fonts = self.svg_fonts.clone().unwrap_or_else(super::svg_font_database);
        let Some(svg) = super::parse_svg_tree(&bytes, content.width.ceil() as u32, content.height.ceil() as u32,
            &fonts, true, &HashMap::new(), 1., super::svg_text_device_transform(layout, root, 1.)) else { return };
        let ids: HashMap<_, _> = ids.into_iter().map(|e| (e.id, e.node)).collect();
        let matrix = layout.transforms.get(&root).copied().unwrap_or_default();
        let (dx, dy) = scroll.movement_for(root);
        let screen = |mut rect: Rect| {
            rect.x += content.x;
            rect.y += content.y;
            let mut r = matrix.map_rect(rect);
            r.x += dx;
            r.y += dy;
            r
        };
        let bounds = screen(Rect { x: 0., y: 0., ..content });
        let overflow = super::inline_svg_visible_overflow(style);
        let shown = |r: Rect| visible(scroll, root, viewport, r)
            && (overflow.0 || (r.x < bounds.x + bounds.width && r.x + r.width > bounds.x))
            && (overflow.1 || (r.y < bounds.y + bounds.height && r.y + r.height > bounds.y));
        let mut metrics = HashMap::new();
        let mut stack: Vec<_> = svg.tree.root().children().iter().rev().collect();
        while let Some(node) = stack.pop() {
            match node {
                usvg::Node::Group(g) if g.opacity().get() == 0. => continue,
                usvg::Node::Group(g) => stack.extend(g.children().iter().rev()),
                usvg::Node::Path(p) if !p.is_visible() => continue,
                usvg::Node::Image(i) if !i.is_visible() => continue,
                _ => {}
            }
            if let Some(&id) = ids.get(node.id()) {
                let b = node.abs_bounding_box();
                let r = screen(Rect { x: b.x(), y: b.y(), width: b.width(), height: b.height() });
                if shown(r) || tree.is_focused(id) { boxes.insert(id, r); }
            }
            let usvg::Node::Text(t) = node else { continue };
            for span in t.layouted() {
                if !span.visible || (span.fill.as_ref().is_none_or(|f| f.opacity().get() == 0.)
                    && span.stroke.as_ref().is_none_or(|s| s.opacity().get() == 0.)) { continue; }
                let mut value = String::new();
                let mut bounds: Option<Rect> = None;
                for glyph in &span.positioned_glyphs {
                    use ab_glyph::{Font, FontRef};
                    let (a, d) = *metrics.entry(glyph.font).or_insert_with(|| {
                        svg.tree.fontdb().with_face_data(glyph.font, |data, index| {
                            let f = FontRef::try_from_slice_and_index(data, index).ok()?;
                            Some((f.ascent_unscaled(), f.descent_unscaled()))
                        }).flatten().unwrap_or((f32::from(glyph.units_per_em()), 0.))
                    });
                    let m = t.abs_transform().pre_concat(glyph.transform());
                    let mut corners = [tiny_skia::Point::from_xy(0., -a), tiny_skia::Point::from_xy(glyph.advance(), -a),
                        tiny_skia::Point::from_xy(0., -d), tiny_skia::Point::from_xy(glyph.advance(), -d)];
                    m.map_points(&mut corners);
                    for p in corners {
                        let point = Rect { x: p.x, y: p.y, ..Rect::default() };
                        bounds = Some(bounds.map_or(point, |b| b.union(&point)));
                    }
                    value.push_str(&glyph.text);
                }
                if let Some(r) = bounds.map(screen).filter(|&r| shown(r)) {
                    if !value.trim().is_empty() { emit(&value, r); }
                }
            }
        }
    }
}
