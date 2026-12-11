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
            return Rect { width: view.w as f32, height: view.h as f32, ..Rect::default() };
        }
        let outer = parent.and_then(|p| tree.borrow_node(p)).is_none_or(|p| {
            !p.as_element().is_some_and(|e| e.ns.as_ref() == "http://www.w3.org/2000/svg")
        });
        if outer {
            let (Some(rect), Some(s)) = (layout.rects.get(&ancestor), layout.styles.get(&ancestor)) else {
                return Rect::default();
            };
            let content = crate::style::transform_box::content_rect(s, rect);
            return Rect { x: 0., y: 0., ..content };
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
            svg_style::resolve_transform(style, bounds, rem, viewport);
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
    options.ignore_outer_transform = true;
    if let Some(fonts) = fonts {
        options.fontdb = Arc::clone(fonts);
    } else if super::has_inline_svg_text(tree) {
        options.fontdb = super::svg_font_database();
    }
    options.font_family = options.fontdb.family_name(&usvg::fontdb::Family::Serif).to_owned();
    options.font_resolver = crate::inline::platform_fonts::svg_font_resolver();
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
                svg_style::resolve_transform(style, bounds, rem, viewport);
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
            (r#"transform="translate(6 3)" style="transform:translate(30px,10px)!important""#,
                r#"transform="translate(30 10)""#),
        ] {
            let shape = |extra: &str| format!(r#"<rect x="10" y="10" width="40" height="20" fill="black" {extra}/>"#);
            let styled = render(&shape(properties));
            let expected = render(&shape(attribute));
            assert!(expected.pixels().iter().any(|p| p.red() < 128), "{attribute}");
            assert!(styled.data() == expected.data(), "{properties}");
        }
        let styled = render(r#"<style>rect{transform:translate(30px,10px)!important}</style>
            <rect x="10" y="10" width="40" height="20" transform="translate(6 3)"/>"#);
        let expected = render(r#"<rect x="10" y="10" width="40" height="20" transform="translate(30 10)"/>"#);
        assert_eq!(styled.data(), expected.data());
    }
    #[test]
    fn outer_svg_css_transform_replaces_the_presentation_attribute() {
        let tree = parse_html(
            r##"<style>
                body{margin:0;background:#10251f}
                svg{position:absolute;left:160px;top:113px;width:180px;height:120px;transform:translate(-50%,-50%)}
              </style>
              <svg viewBox="0 0 180 120" transform="translate(0 -8)">
                <rect x="25" y="35" width="130" height="50" fill="#e7bd6b"/>
              </svg>"##,
        );
        let pixels = super::super::paint_dom(&tree, (320., 240.), None).unwrap();
        let ink: Vec<_> = (0..pixels.height()).filter(|&y| pixels.pixel(160, y).unwrap().red() == 231).collect();
        assert_eq!(ink.first(), Some(&88));
        assert_eq!(ink.last(), Some(&137));
    }

    #[test]
    fn outer_svg_individual_transform_composes_with_the_attribute_in_css_pixels() {
        let tree = parse_html(
            r#"<body style="margin:0">
              <svg id="outer" viewBox="10 8 145 120" width="145" height="120" transform="translate(9 7)"
                   style="display:block;translate:14px 9px">
                <rect x="28" y="24" width="54" height="29"/>
              </svg></body>"#,
        );
        let mut resources = super::super::RenderResourceCache::default();
        let prepared = super::super::prepare_dom(&tree, (200., 160.), None, &mut resources).unwrap();
        let outer = tree.get_element_by_id("outer").unwrap();
        let rect = prepared.document_rect(outer).unwrap();
        assert_eq!((rect.x, rect.y, rect.width, rect.height), (23., 16., 145., 120.));
    }

    #[test]
    fn svg_individual_rotate_with_nonzero_view_box_minimum() {
        let tree = parse_html(
            r#"<body style="margin:0">
              <svg width="145" height="120" viewBox="10 8 145 120">
                <svg x="11" y="12" width="120" height="100" viewBox="10 8 120 100">
                  <g id="target" transform="translate(9 7)" style="rotate:30deg">
                    <rect x="28" y="24" width="54" height="29"/>
                  </g>
                </svg>
              </svg></body>"#,
        );
        let mut resources = super::super::RenderResourceCache::default();
        let prepared = super::super::prepare_dom(&tree, (200., 160.), None, &mut resources).unwrap();
        let target = tree.get_element_by_id("target").unwrap();
        let actual = prepared.svg_css_transform(target).unwrap();
        for (actual, expected) in actual.into_iter().zip([0.8660254, 0.5, -0.5, 0.8660254, 4.2942286, 10.562178]) {
            assert!((actual - expected).abs() < 0.001, "{actual} != {expected}");
        }
    }

    #[test]
    fn outer_svg_transform_cascade_applies_to_the_smil_sample() {
        for (style, expected) in [
            ("", (12., 8.)),
            ("transform:matrix(1,0,0,1,22,14)", (22., 14.)),
            ("transform:none", (0., 0.)),
            ("translate:22px 14px", (34., 22.)),
        ] {
            let tree = parse_html(&format!(
                r#"<body style="margin:0"><svg id="outer" width="144" height="104"
                    viewBox="0 0 144 104" transform="translate(7 5)" style="display:block;{style}">
                  <rect x="22" y="24" width="62" height="32"/>
                  <animateTransform attributeName="transform" type="translate" from="0 0" to="24 16" dur="1s"/>
                </svg></body>"#,
            ));
            let outer = tree.get_element_by_id("outer").unwrap();
            let mut resources = super::super::RenderResourceCache::default();
            let mut styles = crate::css::StylesheetCache::default();
            let mut timeline = crate::AnimationTimelineState::default();
            timeline.begin_frame_clock();
            let prepared = super::super::prepare_dom_with_dynamic_fonts_and_stylesheet_cache_with_animation_state(
                &tree, (200., 160.), None, &mut resources, &[], &mut styles,
                crate::AnimationSample {
                    time: crate::AnimationSampleTime { milliseconds: 500. },
                    mode: crate::AnimationSampleMode::DocumentTime,
                },
                &mut timeline,
            ).unwrap();
            let rect = prepared.document_rect(outer).unwrap();
            assert_eq!((rect.x, rect.y), expected, "{style}");
        }
    }

    #[test]
    fn outer_svg_view_box_uses_the_fractional_content_viewport() {
        let tree = parse_html(r#"<body style="margin:0">
            <svg viewBox="10 8 90 60"
                 style="display:block;width:138.5px;height:114.25px;padding:3.5px;border:2px solid">
              <rect id="target" x="28" y="24" width="54" height="29"/>
            </svg></body>"#);
        let mut resources = super::super::RenderResourceCache::default();
        let viewport = (200., 160.);
        let prepared = super::super::prepare_dom(&tree, viewport, None, &mut resources).unwrap();
        let target = tree.get_element_by_id("target").unwrap();
        let (_, _, matrix) = prepared.layout.svg_user_to_document(&tree, target, viewport).unwrap();
        let (x, y) = matrix.map_point(0., 0.);
        assert!((x + 9.888889).abs() < 0.001, "{x}");
        assert!((y - 4.147222).abs() < 0.001, "{y}");
        assert!((matrix.0[0] - 1.538889).abs() < 0.001, "{}", matrix.0[0]);
    }

    #[test]
    fn outer_svg_transform_tracks_ancestor_css_with_a_warm_raster() {
        let tree = parse_html(r#"<style>
              body{margin:0}
              svg{display:block}
              .moved svg{transform:translateX(20px)}
            </style>
            <div id="owner"><svg width="80" height="60" transform="translate(7 0)">
              <rect x="5" y="5" width="25" height="15" fill="navy"/>
            </svg></div>"#);
        let draw = |resources: &mut super::super::RenderResourceCache| {
            let mut prepared = super::super::prepare_dom(&tree, (120., 70.), None, resources).unwrap();
            super::super::paint_prepared(&tree, &mut prepared, resources, (0., 0.)).unwrap()
        };
        let first_ink = |pixels: &tiny_skia::Pixmap| {
            (0..pixels.width()).find(|&x| {
                let pixel = pixels.pixel(x, 8).unwrap();
                (pixel.red(), pixel.green(), pixel.blue()) == (0, 0, 128)
            })
        };
        let mut resources = super::super::RenderResourceCache::default();
        assert_eq!(first_ink(&draw(&mut resources)), Some(12));
        let owner = tree.get_element_by_id("owner").unwrap();
        tree.with_node_mut(owner, |node| node.set_attribute("class", "moved".into()));
        let moved = draw(&mut resources);
        assert_eq!(first_ink(&moved), Some(25));
        assert_eq!(moved.data(), draw(&mut super::super::RenderResourceCache::default()).data());
    }

    #[test]
    fn outer_svg_transform_attribute_refreshes_retained_styles() {
        let tree = parse_html(r#"<style>body{margin:0}svg{display:block}</style>
            <svg id="target" width="145" height="120" viewBox="10 8 145 120" transform="translate(9 7)">
              <rect x="28" y="24" width="54" height="29"/>
            </svg>"#);
        let target = tree.get_element_by_id("target").unwrap();
        let viewport = (200., 160.);
        let mut resources = super::super::RenderResourceCache::default();
        let mut styles = crate::css::StylesheetCache::default();
        let mut previous = super::super::prepare_dom_with_dynamic_fonts_and_stylesheet_cache(
            &tree, viewport, None, &mut resources, &[], &mut styles,
        ).unwrap();
        let before = previous.document_rect(target).unwrap();
        assert_eq!((before.x, before.y), (9., 7.));
        super::super::paint_prepared(&tree, &mut previous, &mut resources, (0., 0.)).unwrap();
        tree.with_node_mut(target, |node| node.set_attribute("transform", "translate(23 16)".into()));
        let mut retained = super::super::prepare_dom_with_retained_attribute_styles(
            &tree, viewport, None, &mut resources, &[], &mut styles, previous,
            &[crate::dom::AttributeStyleMutation {
                node: target, name: "transform".into(),
                old_value: Some("translate(9 7)".into()),
                new_value: Some("translate(23 16)".into()),
            }],
        ).unwrap();
        let after = retained.document_rect(target).unwrap();
        assert_eq!((after.x, after.y), (23., 16.));
        let actual = super::super::paint_prepared(&tree, &mut retained, &mut resources, (0., 0.)).unwrap();
        let expected = super::super::paint_dom(&tree, viewport, None).unwrap();
        assert_eq!(actual.data(), expected.data());
    }

    #[test]
    fn svg_inner_viewport_paints_the_element_transform_once() {
        for overflow in ["hidden", "visible"] {
            let tree = parse_html(&format!(r##"<style>body{{margin:0;background:#10251f}}</style>
                <svg width="145" height="120" viewBox="10 8 145 120">
                  <svg x="11" y="12" width="120" height="100" viewBox="10 8 120 100"
                       transform="translate(9 7)" overflow="{overflow}">
                    <rect x="28" y="24" width="54" height="29" fill="#e7bd6b"/>
                  </svg>
                </svg>"##));
            let pixels = super::super::paint_dom(&tree, (180., 140.), None).unwrap();
            let first_x = (0..pixels.width()).find(|&x| pixels.pixel(x, 40).unwrap().red() == 231);
            assert_eq!(first_x, Some(28), "{overflow}");
        }
    }

    #[test]
    fn outer_svg_fractional_viewport_preserves_css_user_units() {
        let tree = parse_html(r##"<style>
            body{margin:0;background:white}
            svg{position:absolute;left:16px;width:12.49px;height:11.51px;transform:translate(3px,2px)}
          </style>
          <svg style="top:20px">
            <rect x="8" y="2" width="3" height="6" fill="#008000"/>
          </svg>
          <svg viewBox="0 0 24.96875 23" style="top:40px">
            <rect x="16" y="4" width="6" height="12" fill="#008000"/>
          </svg>"##);
        let pixels = super::super::paint_dom(&tree, (120., 80.), None).unwrap();
        for y in [26, 46] {
            let ink: Vec<_> = (0..pixels.width())
                .filter(|&x| pixels.pixel(x, y).unwrap().red() != 255)
                .collect();
            assert_eq!(ink, [27, 28, 29], "{y}");
        }
    }

    #[test]
    fn svg_foreign_content_uses_the_enclosing_svg_transform_once() {
        let tree = parse_html(r##"<style>
            body{margin:0;background:white}
            svg{display:block}
            div{width:31px;height:17px;background:#008000;will-change:transform}
          </style>
          <svg width="180" height="120" transform="translate(11 7)">
            <foreignObject x="13" y="9" width="90" height="60" transform="translate(20 6)">
              <div id="attribute"></div>
            </foreignObject>
          </svg>
          <svg width="180" height="120" transform="translate(11 7)">
            <foreignObject x="13" y="9" width="90" height="60" transform="translate(20 6)"
                style="transform:translate(30px,8px);translate:5px 3px">
              <div id="author"></div>
            </foreignObject>
          </svg>"##);
        let viewport = (320., 280.);
        let pixels = super::super::paint_dom(&tree, viewport, None).unwrap();
        let mut resources = super::super::RenderResourceCache::default();
        let prepared = super::super::prepare_dom(&tree, viewport, None, &mut resources).unwrap();
        for (id, x, y) in [("attribute", 44, 22), ("author", 59, 147)] {
            let ink: Vec<_> = (0..pixels.width())
                .filter(|&column| pixels.pixel(column, y + 8).unwrap().green() == 128)
                .collect();
            assert_eq!(ink, (x..x + 31).collect::<Vec<_>>(), "{id}");
            let child = tree.get_element_by_id(id).unwrap();
            let rect = prepared.viewport_rect(child, (0., 0.)).unwrap();
            assert_eq!((rect.x, rect.y, rect.width, rect.height), (x as f32, y as f32, 31., 17.), "{id}");
        }
    }
}
