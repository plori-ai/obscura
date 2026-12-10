use ab_glyph::{Font, FontRef};
use obscura_dom::{DomTree, tree::NodeId};
use tiny_skia::Point;

use super::{PreparedRender, serialize_svg_node};

pub(super) fn display_text<'a>(
    tree: &DomTree,
    parent: Option<NodeId>,
    styles: Option<&std::collections::HashMap<NodeId, crate::LayoutStyle>>,
    text: &'a str,
) -> std::borrow::Cow<'a, str> {
    let transform = parent.and_then(|id| {
        let transform = styles?.get(&id)?.text_transform?;
        if transform == crate::TextTransform::None {
            return None;
        }
        tree.with_node(id, |node| {
            node.as_element().is_some_and(|element| {
                matches!(element.local.as_ref(), "text" | "tspan" | "textPath")
            })
        })
        .unwrap_or(false)
        .then_some(transform)
    });
    match transform {
        Some(transform) => crate::dom::transform_word_leaf_text(text, transform).into(),
        None => text.into(),
    }
}

impl PreparedRender {
    pub(super) fn svg_text_range(&self, tree: &DomTree, scroll: &super::ResolvedScrollState, node: NodeId, start: usize, end: usize) -> Option<crate::Rect> {
        let parent = tree.borrow_node(node)?.parent?;
        let (root, _, matrix) = self.layout.svg_user_to_document(tree, parent, self.viewport)?;
        let cells = self.svg_text_cells(tree, node);
        let bounds = if start == end {
            let cell = cells.get(start).or_else(|| cells.last())?;
            let x = if start < cells.len() { cell[0] } else { cell[2] };
            let y = if start < cells.len() { cell[1] } else { cell[3] };
            if (cell[2] - cell[0]).abs() >= (cell[3] - cell[1]).abs() {
                crate::Rect { x, y: cell[5], width: 0., height: cell[7] - cell[5] }
            } else { crate::Rect { x: cell[4], y, width: cell[6] - cell[4], height: 0. } }
        } else {
            cells.get(start..end.min(cells.len()))?.iter().map(|c| crate::Rect {
                x: c[4], y: c[5], width: c[6] - c[4], height: c[7] - c[5],
            }).reduce(|a, b| a.union(&b))?
        };
        let mut rect = matrix.map_rect(bounds);
        let (dx, dy) = scroll.movement_for(root);
        rect.x += dx;
        rect.y += dy;
        Some(rect)
    }

    pub fn svg_text_cells(&self, tree: &DomTree, id: NodeId) -> Vec<[f32; 9]> {
        let Some(text) = std::iter::once(id).chain(tree.ancestors(id)).find(|&node| {
            tree.with_node(node, |n| {
                n.as_element().is_some_and(|e| e.local.as_ref() == "text")
            })
            .unwrap_or(false)
        }) else {
            return Vec::new();
        };
        let mut source = String::new();
        let mut selected = None;
        let mut paths = Vec::new();
        let mut modes = Vec::new();
        for child in tree.descendants(text) {
            let Some(node) = tree.borrow_node(child) else {
                continue;
            };
            if node.as_element().is_some_and(|n| n.local.as_ref() == "textPath") {
                let path = node.get_attribute_ns("", "href").or_else(|| node.get_attribute_ns("http://www.w3.org/1999/xlink", "href"))
                    .and_then(|href| href.strip_prefix('#')).and_then(|id| tree.get_element_by_id(id));
                if let Some(path) = path.filter(|id| !paths.contains(id)) { paths.push(path); }
            }
            let Some(value) = node.text_content_of_text_node() else {
                continue;
            };
            let start = source.len();
            source.push_str(&display_text(
                tree,
                node.parent,
                Some(&self.layout.styles),
                value,
            ));
            let mode = node.parent.and_then(|p| self.layout.styles.get(&p)).and_then(|style| style.writing_mode).unwrap_or_default();
            modes.push((source.len(), mode));
            if text == id || child == id || tree.ancestors(child).contains(&id) {
                selected.get_or_insert(start..start).end = source.len();
            }
        }
        let Some(selected) = selected else {
            return Vec::new();
        };
        let inherited = tree.borrow_node(text).and_then(|node| node.parent)
            .and_then(|parent| self.layout.styles.get(&parent));
        let letter = inherited.and_then(|style| style.letter_spacing).unwrap_or(0.);
        let word = inherited.and_then(|style| style.word_spacing).unwrap_or(0.);
        let size = inherited.and_then(|style| style.font_size).unwrap_or(16.);
        let mut markup = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" font-size=\"{size}\" letter-spacing=\"{letter}\" word-spacing=\"{word}\">",
            self.viewport.0.max(1.),
            self.viewport.1.max(1.)
        );
        if !paths.is_empty() {
            markup.push_str("<defs>");
            for path in paths {
                if tree.with_node(path, |n| n.as_element().is_some_and(|el| el.ns.as_ref() == "http://www.w3.org/2000/svg" && el.local.as_ref() == "path")).unwrap_or(false) {
                    serialize_svg_node(tree, path, false, Some(&self.layout.styles), Some(&self.layout.custom_properties), None, &mut markup);
                }
            }
            markup.push_str("</defs>");
        }
        serialize_svg_node(
            tree,
            text,
            false,
            Some(&self.layout.styles),
            Some(&self.layout.custom_properties),
            None,
            &mut markup,
        );
        markup.push_str("</svg>");
        let mut options = usvg::Options::default();
        options.fontdb = self.svg_fonts.clone().unwrap_or_else(super::svg_font_database);
        options.font_family = options.fontdb.family_name(&usvg::fontdb::Family::Serif).to_owned();
        options.font_resolver = crate::inline::platform_fonts::svg_font_resolver();
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        let Ok(svg) = usvg::Tree::from_str(&markup, &options) else {
            return Vec::new();
        };
        let mut stack = vec![svg.root()];
        let mut cells = Vec::new();
        let mut cursor = 0;
        while let Some(group) = stack.pop() {
            for node in group.children() {
                let text = match node {
                    usvg::Node::Group(group) => {
                        stack.push(group);
                        continue;
                    }
                    usvg::Node::Text(text) => text,
                    _ => continue,
                };
                for span in text.layouted() {
                    for glyph in &span.positioned_glyphs {
                        let Some(offset) = source[cursor..].find(&glyph.text) else {
                            continue;
                        };
                        let byte = cursor + offset;
                        cursor = byte + glyph.text.len();
                        if !selected.contains(&byte) {
                            continue;
                        }
                        let Some((ascent, descent)) = svg
                            .fontdb()
                            .with_face_data(glyph.font, |data, index| {
                                let font = FontRef::try_from_slice_and_index(data, index).ok()?;
                                Some((font.ascent_unscaled(), font.descent_unscaled()))
                            })
                            .flatten()
                        else {
                            continue;
                        };
                        let count = glyph.text.encode_utf16().count();
                        if count == 0 {
                            continue;
                        }
                        let advance = glyph.advance() / count as f32;
                        let ts = glyph.transform();
                        let mode = modes.get(modes.partition_point(|(end, _)| *end <= byte)).map(|m| m.1);
                        let pen_y = if matches!(mode, Some(crate::WritingMode::VerticalRl | crate::WritingMode::VerticalLr | crate::WritingMode::SidewaysRl)) {
                            -(ascent + descent) / 2.
                        } else {
                            0.
                        };
                        for index in 0..count {
                            let x = index as f32 * advance;
                            let x0 = x.min(x + advance);
                            let x1 = x.max(x + advance);
                            let mut points = [
                                Point::from_xy(x0, pen_y), Point::from_xy(x1, pen_y),
                                Point::from_xy(x0, -ascent), Point::from_xy(x1, -ascent),
                                Point::from_xy(x0, -descent), Point::from_xy(x1, -descent),
                            ];
                            ts.map_points(&mut points);
                            let [start, end, ..] = points;
                            let corners = &points[2..];
                            let left = corners.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
                            let right = corners.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
                            let top = corners.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
                            let bottom = corners.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
                            let length = (end.x - start.x).hypot(end.y - start.y).copysign(advance);
                            cells.push([start.x, start.y, end.x, end.y, left, top, right, bottom, length]);
                        }
                    }
                }
            }
        }
        cells
    }
}
