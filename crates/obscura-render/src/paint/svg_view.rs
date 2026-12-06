use std::collections::HashMap;
use std::ops::Range;
use usvg::roxmltree::{Document, Node, ParsingOptions};

const SVG: &str = "http://www.w3.org/2000/svg";

pub(super) fn parse(source: &str) -> Option<Document<'_>> {
    Document::parse_with_options(
        source,
        ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .ok()
}

pub(super) fn has_foreign_content(bytes: &[u8]) -> bool {
    bytes
        .windows(b"foreignObject".len())
        .any(|tag| tag == b"foreignObject")
        && std::str::from_utf8(bytes)
            .ok()
            .and_then(parse)
            .is_some_and(|doc| {
                doc.descendants()
                    .any(|node| node.has_tag_name((SVG, "foreignObject")))
            })
}

pub(super) fn natural_dimensions(
    width: Option<&str>,
    height: Option<&str>,
    view_box: Option<&str>,
) -> crate::ReplacedIntrinsic {
    let dimension = |value: &str| crate::svg_style::absolute_length_px(value).map(|n| n.max(0.));
    let width = width.and_then(dimension);
    let height = height.and_then(dimension);
    let ratio = width
        .zip(height)
        .filter(|(w, h)| *w > 0. && *h > 0.)
        .map(|(w, h)| w / h)
        .or_else(|| {
            let view = view_box?.parse::<svgtypes::ViewBox>().ok()?;
            Some((view.w / view.h) as f32)
        });
    // Blink represents physical lengths in 1/64 CSS pixels and computes the natural ratio before conversion.
    let physical_length = |v: f32| (v * 64.).round() / 64.;
    crate::ReplacedIntrinsic {
        width: width.map(physical_length),
        height: height.map(physical_length),
        ratio,
    }
}

pub(super) fn select(bytes: &[u8], fragment: &str) -> Option<Vec<u8>> {
    let source = std::str::from_utf8(bytes).ok()?;
    let doc = parse(source)?;
    let view = doc
        .descendants()
        .find(|n| n.attribute("id") == Some(fragment))?;
    if !view.has_tag_name((SVG, "view")) { return None; }
    let root = doc.root_element();
    let mut changes = Vec::new();
    for key in ["viewBox", "preserveAspectRatio"] {
        let Some(value) = view.attribute(key) else {
            continue;
        };
        if (key == "viewBox" && value.parse::<svgtypes::ViewBox>().is_err() && !empty_view(value))
            || (key == "preserveAspectRatio" && value.parse::<svgtypes::AspectRatio>().is_err())
        {
            continue;
        }
        if let Some(attr) = root.attribute_node(key) {
            changes.push((attr.range_value(), value.to_owned()));
        } else {
            let start = root.range().start + 1;
            let offset = start
                + source[start..]
                    .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')?;
            changes.push((offset..offset, format!(" {key}=\"{value}\"")));
        }
    }
    if changes.is_empty() {
        return None;
    }
    let mut result = source.to_owned();
    changes.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    for (range, text) in changes {
        result.replace_range(range, &text);
    }
    Some(result.into_bytes())
}

fn empty_view(value: &str) -> bool {
    let mut n = svgtypes::NumberListParser::from(value);
    match (n.next(), n.next(), n.next(), n.next(), n.next()) {
        (Some(Ok(_)), Some(Ok(_)), Some(Ok(w)), Some(Ok(h)), None) => {
            w >= 0. && h >= 0. && (w == 0. || h == 0.)
        }
        _ => false,
    }
}

fn pattern_values<'a>(
    patterns: &[Node<'a, '_>], parents: &[Option<usize>], key: &str,
) -> Vec<Option<&'a str>> {
    let mut values: Vec<_> = patterns.iter().map(|p| p.attribute(key)).collect();
    let mut visited = vec![false; patterns.len()];
    let mut path = Vec::new();
    for start in 0..patterns.len() {
        let mut index = start;
        while values[index].is_none() && !visited[index] {
            visited[index] = true;
            path.push(index);
            let Some(parent) = parents[index] else { break };
            index = parent;
        }
        let value = values[index];
        for child in path.drain(..) {
            values[child] = value;
        }
    }
    values
}

fn pattern_viewports(doc: &Document<'_>, source: &str, edits: &mut Vec<(Range<usize>, String)>) {
    let patterns: Vec<_> = doc.descendants().filter(|n| n.has_tag_name((SVG, "pattern"))).collect();
    let ids: HashMap<_, _> = patterns.iter().enumerate().filter_map(|(i, n)| Some((n.attribute("id")?, i))).collect();
    let parents: Vec<_> = patterns.iter().map(|node| {
        node.attribute("href").or_else(|| node.attribute(("http://www.w3.org/1999/xlink", "href")))
            .and_then(|href| href.strip_prefix('#')).and_then(|id| ids.get(id).copied())
    }).collect();
    let views = pattern_values(&patterns, &parents, "viewBox");
    let widths = pattern_values(&patterns, &parents, "width");
    for (i, pattern) in patterns.into_iter().enumerate() {
        let width = if views[i].is_some_and(empty_view) {
            "0"
        } else if pattern.attribute("width").is_none() {
            let Some(width) = widths[i] else { continue };
            width
        } else {
            continue;
        };
        if let Some(attr) = pattern.attribute_node("width") {
            edits.push((attr.range_value(), width.into()));
        } else {
            let start = pattern.range().start + 1;
            let Some(end) = source[start..].find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>') else { continue };
            let offset = start + end;
            edits.push((offset..offset, format!(" width=\"{}\"", super::svg_escape_attr_str(width))));
        }
    }
}

pub(super) fn tree(bytes: &[u8], options: &usvg::Options) -> Option<usvg::Tree> {
    let source = std::str::from_utf8(bytes).ok()?;
    let doc = parse(source)?;
    let mut edits = Vec::new();
    let mut empty_pattern = false;
    for node in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().namespace() == Some(SVG))
    {
        let tag = node.tag_name().name();
        if !matches!(tag, "svg" | "symbol" | "marker" | "pattern")
            || !node.attribute("viewBox").is_some_and(empty_view)
        {
            continue;
        }
        if node == doc.root_element() {
            return usvg::Tree::from_str(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#,
                options,
            )
            .ok();
        }
        if tag == "pattern" {
            empty_pattern = true;
            continue;
        }
        let range = node.range();
        let text = &source[range.clone()];
        let end =
            text.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')? + range.start;
        edits.push((end - tag.len()..end, "defs".into()));
        if !text.ends_with("/>") {
            let start = text.rfind("</")? + 2;
            let end = text[start..].find(|c: char| c.is_ascii_whitespace() || c == '>')?
                + start
                + range.start;
            edits.push((end - tag.len()..end, "defs".into()));
        }
    }
    if empty_pattern {
        pattern_viewports(&doc, source, &mut edits);
    }
    if edits.is_empty() {
        return usvg::Tree::from_xmltree(&doc, options).ok();
    }
    edits.sort_unstable_by_key(|(r, _)| r.start);
    let mut result = String::with_capacity(source.len());
    let mut pos = 0;
    for (range, replacement) in edits {
        result.push_str(&source[pos..range.start]);
        result.push_str(&replacement);
        pos = range.end;
    }
    result.push_str(&source[pos..]);
    usvg::Tree::from_str(&result, options).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn paint_fallback_and_pattern_templates_use_the_effective_viewbox() {
        let svg = include_bytes!("../../../../render-repros/svg-pattern-viewports.svg");
        let image = super::super::render_svg(svg, 90, 30).unwrap();
        let colors = [15, 45, 75].map(|x| {
            let pixel = image.pixel(x, 15).unwrap();
            [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
        });
        assert_eq!(colors, [[255, 215, 0, 255], [128, 0, 128, 255], [0, 128, 128, 255]]);
    }
}
