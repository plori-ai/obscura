use super::{serialize_svg_node_with_effects, svg_metadata_options, DomTree, NodeId};
use crate::style::transform_box::TransformBox;
use crate::{dom::DomLayout, svg_style, Rect};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

pub(super) struct Geometry {
    pub targets: HashSet<NodeId>,
    pub foreign: HashMap<NodeId, Rect>,
}

/// CSS Transforms 1 `view-box`: the nearest SVG viewport's coordinate system and size.
pub(super) fn view_box(tree: &DomTree, layout: &DomLayout, id: NodeId) -> Rect {
    let mut parent = crate::dom::rendered_parent(tree, id);
    while let Some(ancestor) = parent {
        parent = crate::dom::rendered_parent(tree, ancestor);
        let Some(node) = tree.borrow_node(ancestor) else { continue };
        if !node.as_element().is_some_and(|el| el.local.as_ref() == "svg") {
            continue;
        }
        if let Some(view) = node.get_attribute("viewBox").and_then(|v| v.parse::<svgtypes::ViewBox>().ok())
            .filter(|v| v.w > 0. && v.h > 0.)
        {
            return Rect { x: view.x as f32, y: view.y as f32, width: view.w as f32, height: view.h as f32 };
        }
        let outer = parent.and_then(|p| tree.borrow_node(p)).is_none_or(|p| {
            !p.as_element().is_some_and(|e| e.ns.as_ref() == "http://www.w3.org/2000/svg")
        });
        if outer {
            let (Some(rect), Some(s)) = (layout.rects.get(&ancestor), layout.styles.get(&ancestor)) else {
                return Rect::default();
            };
            return Rect {
                x: 0.,
                y: 0.,
                width: (rect.width - s.border.left - s.border.right - s.padding.left - s.padding.right).max(0.),
                height: (rect.height - s.border.top - s.border.bottom - s.padding.top - s.padding.bottom).max(0.),
            };
        }
        let containing = view_box(tree, layout, ancestor);
        let axis = |name: &str, basis: f32| {
            node.get_attribute(name)
                .and_then(svg_style::GeometryLength::parse)
                .map_or(basis, |length| length.resolve(basis))
        };
        return Rect {
            x: 0.,
            y: 0.,
            width: axis("width", containing.width),
            height: axis("height", containing.height),
        };
    }
    Rect::default()
}

/// Whether usvg cannot read a geometry value: a percentage and length sum, or font-relative or other CSS units.
pub(super) fn unresolved_length(value: &str) -> bool {
    svg_style::GeometryLength::parse(value).is_none_or(|length| length.is_mixed())
}

/// Resolves such geometry values to user units against the element's font size and nearest SVG viewport.
pub(super) fn resolve_lengths(tree: &DomTree, layout: &mut DomLayout, nodes: Vec<NodeId>, viewport: (f32, f32), rem: f32) {
    for id in nodes {
        let view = view_box(tree, layout, id);
        let Some(style) = layout.styles.get_mut(&id) else { continue };
        let em = style.font_size.unwrap_or(16.);
        let Some(paint) = style.svg_paint.as_mut() else { continue };
        for name in svg_style::GEOMETRY {
            let Some(value) = paint.get(name).filter(|v| unresolved_length(v)) else { continue };
            let basis = match name {
                "x" | "cx" | "rx" => view.width,
                "y" | "cy" | "ry" => view.height,
                _ => view.width.hypot(view.height) / std::f32::consts::SQRT_2,
            };
            if let Some(px) = crate::style::resolve_contextual_length(value, em, rem, viewport.0 / 100., viewport.1 / 100., basis) {
                paint.insert(name, format!("{px}px"));
            }
        }
    }
}

pub(super) fn prepare(
    tree: &DomTree,
    layout: &mut DomLayout,
    nodes: Vec<NodeId>,
    viewport: (f32, f32),
    rem: f32,
    fonts: &Option<Arc<usvg::fontdb::Database>>,
) {
    let targets: HashSet<_> = nodes
        .iter()
        .copied()
        .filter(|id| layout.styles[id].transform_box != TransformBox::View)
        .collect();
    let mut groups: BTreeMap<usize, HashMap<NodeId, Vec<NodeId>>> = BTreeMap::new();
    for id in nodes {
        let mut root = None;
        let mut depth = 0;
        for ancestor in tree.ancestors(id) {
            let Some(node) = tree.borrow_node(ancestor) else {
                break;
            };
            let Some(el) = node.as_element() else { break };
            if el.ns.as_ref() != "http://www.w3.org/2000/svg"
                || el.local.as_ref() == "foreignObject"
            {
                break;
            }
            if el.local.as_ref() == "svg" {
                root = Some(ancestor);
            }
            if targets.contains(&ancestor) {
                depth += 1;
            }
        }
        let Some(root) = root else { continue };
        if targets.contains(&id) {
            groups
                .entry(depth)
                .or_default()
                .entry(root)
                .or_default()
                .push(id);
        } else {
            let bounds = view_box(tree, layout, id);
            let Some(style) = layout.styles.get_mut(&id) else {
                continue;
            };
            svg_style::resolve_transform(tree, id, style, bounds, rem, viewport);
        }
    }
    if groups.is_empty() {
        return;
    }
    let images = targets.iter().filter(|&&id| {
        tree.with_node(id, |n| n.as_element().is_some_and(|el| el.local.as_ref() == "image")).unwrap_or(false)
    });
    let foreign = layout
        .foreign_nodes
        .iter()
        .chain(images)
        .filter_map(|&id| {
            layout
                .foreign_viewport(tree, id, viewport)
                .map(|(_, rect)| (id, rect))
        })
        .collect();
    let geometry = Geometry { targets, foreign };
    let mut options = svg_metadata_options();
    if let Some(fonts) = fonts {
        options.fontdb = Arc::clone(fonts);
    } else if super::has_inline_svg_text(tree) {
        options.fontdb = super::svg_font_database();
    }
    options.font_family = options.fontdb.family_name(&usvg::fontdb::Family::Serif).to_owned();
    options.font_resolver.select_font = crate::inline::platform_fonts::svg_font_selector();
    for (_, roots) in groups.into_iter().rev() {
        for (root, nodes) in roots {
            let mut markup = String::new();
            let mut effects = Vec::new();
            serialize_svg_node_with_effects(
                tree,
                root,
                true,
                Some(&layout.styles),
                Some(&layout.custom_properties),
                None,
                &mut markup,
                &mut effects,
                None,
                Some(&geometry),
            );
            let Ok(parsed) = usvg::Tree::from_str(&markup, &options) else {
                continue;
            };
            let ids: HashMap<_, _> = effects.into_iter().map(|e| (e.node, e.id)).collect();
            let mut objects = HashMap::new();
            let mut groups = vec![parsed.root()];
            while let Some(group) = groups.pop() {
                for child in group.children() {
                    if !child.id().is_empty() {
                        objects.entry(child.id()).or_insert(child);
                    }
                    if let usvg::Node::Group(inner) = child {
                        groups.push(inner);
                    }
                }
            }
            for id in nodes {
                let Some(style) = layout.styles.get_mut(&id) else {
                    continue;
                };
                let bounds = ids
                    .get(&id)
                    .and_then(|name| objects.get(name.as_str()))
                    .map(|node| {
                        let b = match style.transform_box {
                            TransformBox::Stroke | TransformBox::Border => {
                                node.stroke_bounding_box()
                            }
                            _ => node.bounding_box(),
                        };
                        Rect {
                            x: b.x(),
                            y: b.y(),
                            width: b.width(),
                            height: b.height(),
                        }
                    })
                    .unwrap_or_default();
                svg_style::resolve_transform(tree, id, style, bounds, rem, viewport);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use obscura_dom::tree_sink::parse_html;

    fn render(shapes: &str) -> tiny_skia::Pixmap {
        let page = format!(
            r#"<body style="margin:0"><svg width="200" height="80"><style>.fill{{transform-box:fill-box}}</style>{shapes}</svg></body>"#
        );
        super::super::paint_dom(&parse_html(&page), (200., 80.), None).unwrap()
    }

    #[test]
    fn individual_transform_properties_compose_like_the_equivalent_transform_attribute() {
        for (properties, attribute) in [
            (r#"class="fill" style="rotate:90deg""#, r#"transform="rotate(90 10 10)""#),
            (r#"class="fill" style="transform-origin:center;scale:2""#, r#"transform="translate(30 20) scale(2) translate(-30 -20)""#),
            (r#"style="translate:20px 30px""#, r#"transform="translate(20 30)""#),
            (r#"class="fill" style="transform-origin:50% 50%;rotate:45deg;transform:translate(10px,10px)""#,
                r#"transform="rotate(45 30 20) translate(10 10)""#),
            (r#"style="scale:0.5;transform-origin:100px 40px""#, r#"transform="translate(100 40) scale(0.5) translate(-100 -40)""#),
        ] {
            let shape = |extra: &str| format!(r#"<rect x="10" y="10" width="40" height="20" fill="black" {extra}/>"#);
            let styled = render(&shape(properties));
            let expected = render(&shape(attribute));
            assert!(expected.pixels().iter().any(|p| p.red() < 128), "{attribute}");
            assert!(styled.data() == expected.data(), "{properties}");
        }
    }
}
