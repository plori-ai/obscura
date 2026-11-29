//! SVG 2 `pathLength`: distances along a shape, including stroke dashing, scale by its computed length over the author's.

use super::{DomTree, NodeId};
use crate::LayoutStyle;
use obscura_dom::svg_path::PathMetrics;
use std::collections::HashMap;

fn attribute(tree: &DomTree, styles: &HashMap<NodeId, LayoutStyle>, id: NodeId, name: &str) -> Option<String> {
    let style = styles.get(&id);
    style.and_then(|s| s.svg_animated.as_deref()).and_then(|m| m.get(name)).cloned()
        .or_else(|| style.and_then(|s| s.svg_paint.as_deref()).and_then(|m| m.get(name)).cloned())
        .or_else(|| tree.borrow_node(id)?.get_attribute(name).map(str::to_owned))
}

fn length(tree: &DomTree, styles: &HashMap<NodeId, LayoutStyle>, id: NodeId, name: &str) -> Option<f64> {
    match attribute(tree, styles, id, name) {
        None => Some(0.),
        Some(value) => {
            let value = value.trim();
            let number = value.strip_suffix("px").unwrap_or(value);
            number.parse::<f64>().ok().filter(|v| v.is_finite())
        }
    }
}

/// The length of the shape in user units, or `None` when a coordinate is relative to a viewport.
fn shape_length(tree: &DomTree, styles: &HashMap<NodeId, LayoutStyle>, id: NodeId) -> Option<f64> {
    let node = tree.borrow_node(id)?;
    let n = |name: &str| length(tree, styles, id, name);
    let data = match node.as_element()?.local.as_ref() {
        "path" => {
            let d = attribute(tree, styles, id, "d")?;
            let d = d.strip_prefix("path(\"").and_then(|s| s.strip_suffix("\")")).map(str::to_owned).unwrap_or(d);
            return PathMetrics::of(&d).map(|m| m.total());
        }
        "line" => return Some((n("x2")? - n("x1")?).hypot(n("y2")? - n("y1")?)),
        "polyline" | "polygon" => {
            let points = attribute(tree, styles, id, "points")?;
            let coordinates: Vec<f64> = svgtypes::NumberListParser::from(points.as_str()).map_while(Result::ok).collect();
            let closed = node.as_element()?.local.as_ref() == "polygon";
            let mut pairs = coordinates.chunks_exact(2).map(|p| format!("{} {}", p[0], p[1]));
            let first = pairs.next()?;
            format!("M{first}{}{}", pairs.map(|p| format!(" L{p}")).collect::<String>(), if closed { " Z" } else { "" })
        }
        "circle" => return Some(std::f64::consts::TAU * n("r")?),
        "ellipse" => {
            let (cx, cy, rx, ry) = (n("cx")?, n("cy")?, n("rx")?, n("ry")?);
            format!("M{} {cy} A{rx} {ry} 0 1 0 {} {cy} A{rx} {ry} 0 1 0 {} {cy}", cx - rx, cx + rx, cx - rx)
        }
        "rect" => {
            let (x, y, w, h) = (n("x")?, n("y")?, n("width")?, n("height")?);
            let radius = |name: &str| match attribute(tree, styles, id, name).filter(|v| v.trim() != "auto") {
                None => Some(None),
                Some(_) => n(name).map(Some),
            };
            let (rx, ry) = (radius("rx")?, radius("ry")?);
            let rx = rx.or(ry).unwrap_or(0.).clamp(0., w / 2.);
            let ry = ry.or(Some(rx)).unwrap_or(0.).clamp(0., h / 2.);
            format!("M{} {y} H{} A{rx} {ry} 0 0 1 {} {} V{} A{rx} {ry} 0 0 1 {} {} H{} A{rx} {ry} 0 0 1 {x} {} V{} A{rx} {ry} 0 0 1 {} {y} Z",
                x + rx, x + w - rx, x + w, y + ry, y + h - ry, x + w - rx, y + h, x + rx, y + h - ry, y + ry, x + rx)
        }
        _ => return None,
    };
    PathMetrics::of(&data).map(|m| m.total())
}

fn inherited(tree: &DomTree, styles: &HashMap<NodeId, LayoutStyle>, id: NodeId, name: &str) -> Option<String> {
    std::iter::once(id).chain(tree.ancestors(id)).find_map(|node| {
        styles.get(&node).and_then(|s| s.svg_paint.as_deref()).and_then(|m| m.get(name)).cloned()
            .or_else(|| tree.borrow_node(node)?.get_attribute(name).map(str::to_owned))
            .filter(|v| v.trim() != "inherit")
    })
}

fn scaled(value: &str, scale: f64) -> Option<String> {
    let length = value.trim();
    let number = length.strip_suffix("px").unwrap_or(length).parse::<f64>().ok()?;
    Some(format!("{}px", number * scale))
}

/// The stroke dash declarations of `id` scaled by its `pathLength`, when it has one.
pub(super) fn dash_declarations(tree: &DomTree, styles: &HashMap<NodeId, LayoutStyle>, id: NodeId) -> Vec<(&'static str, String)> {
    let Some(author) = attribute(tree, styles, id, "pathLength").and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| *v > 0. && v.is_finite()) else {
        return Vec::new();
    };
    let Some(total) = shape_length(tree, styles, id) else { return Vec::new() };
    let scale = total / author;
    let mut out = Vec::new();
    if let Some(dashes) = inherited(tree, styles, id, "stroke-dasharray").filter(|d| d.trim() != "none") {
        let parts: Option<Vec<_>> = dashes.split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter(|s| !s.is_empty()).map(|s| scaled(s, scale)).collect();
        if let Some(parts) = parts {
            out.push(("stroke-dasharray", parts.join(", ")));
        }
    }
    if let Some(offset) = inherited(tree, styles, id, "stroke-dashoffset").and_then(|o| scaled(&o, scale)) {
        out.push(("stroke-dashoffset", offset));
    }
    out
}

#[cfg(test)]
mod tests {
    use obscura_dom::tree_sink::parse_html;

    fn render(shapes: &str) -> tiny_skia::Pixmap {
        let page = format!(r#"<body style="margin:0"><svg width="300" height="100">{shapes}</svg></body>"#);
        super::super::paint_dom(&parse_html(&page), (300., 100.), None).unwrap()
    }

    #[test]
    fn path_length_scales_dashes_of_every_shape_kind() {
        for (scaled, plain) in [
            (r#"<path d="M10 20 H290" stroke="black" stroke-width="6" pathLength="1" stroke-dasharray="0.5 0.25"/>"#,
                r#"<path d="M10 20 H290" stroke="black" stroke-width="6" stroke-dasharray="140 70"/>"#),
            (r#"<line x1="10" y1="50" x2="290" y2="50" stroke="black" stroke-width="4" pathLength="10" style="stroke-dasharray:2;stroke-dashoffset:1"/>"#,
                r#"<line x1="10" y1="50" x2="290" y2="50" stroke="black" stroke-width="4" style="stroke-dasharray:56;stroke-dashoffset:28"/>"#),
            (r#"<g stroke-dasharray="1 1"><rect x="20" y="20" width="100" height="50" fill="none" stroke="black" pathLength="6"/></g>"#,
                r#"<rect x="20" y="20" width="100" height="50" fill="none" stroke="black" stroke-dasharray="50 50"/>"#),
            (r#"<circle cx="150" cy="50" r="30" fill="none" stroke="black" stroke-width="4" pathLength="4" stroke-dasharray="1"/>"#,
                &format!(r#"<circle cx="150" cy="50" r="30" fill="none" stroke="black" stroke-width="4" stroke-dasharray="{}"/>"#, std::f64::consts::TAU * 30. / 4.)),
        ] {
            let expected = render(plain);
            assert!(expected.pixels().iter().any(|p| p.alpha() > 0), "{plain}");
            assert!(render(scaled).data() == expected.data(), "{scaled}");
        }
    }
}
