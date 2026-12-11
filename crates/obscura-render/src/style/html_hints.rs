use obscura_dom::tree::Node;

use crate::{Dimension, LayoutStyle};

pub(crate) fn dimension(value: &str) -> Option<Dimension> {
    let input = value.trim_start_matches([' ', '\t', '\n', '\r', '\x0c']);
    let bytes = input.as_bytes();
    let mut end = bytes.iter().take_while(|c| c.is_ascii_digit()).count();
    if end == 0 {
        return None;
    }
    if bytes.get(end) == Some(&b'.') {
        end += 1;
        end += bytes[end..].iter().take_while(|c| c.is_ascii_digit()).count();
    }
    let number = input[..end].parse::<f32>().ok()?.min(f32::MAX);
    Some(if bytes.get(end) == Some(&b'%') {
        Dimension::Percent(number / 100.0)
    } else {
        Dimension::Px(number)
    })
}

pub(crate) fn pixel_length(value: &str) -> Option<f32> {
    let value = value.trim_start_matches([' ', '\t', '\n', '\r', '\x0c']);
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    let end = digits.bytes().take_while(u8::is_ascii_digit).count();
    let number = digits[..end].parse::<f32>().ok()?.min(f32::MAX);
    (!value.starts_with('-') || number == 0.0).then_some(number)
}

fn margins(style: &mut LayoutStyle, horizontal: Option<Dimension>, vertical: Option<Dimension>) {
    for (property, value) in [("margin-inline", horizontal), ("margin-block", vertical)] {
        match value {
            Some(Dimension::Percent(fraction)) => super::apply_value(style, property, &format!("{}%", fraction * 100.0)),
            Some(Dimension::Px(px)) => super::apply_value(style, property, &format!("{px}px")),
            _ => {}
        }
    }
}

fn legacy_color(input: &str) -> Option<[u8; 3]> {
    if input.is_empty() {
        return None;
    }
    let input = input.trim_matches([' ', '\t', '\n', '\r', '\x0c']);
    if input.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if let Ok((r, g, b)) = cssparser::color::parse_named_color(input) {
        return Some([r, g, b]);
    }
    if let Some(hex) = input.strip_prefix('#').filter(|hex| hex.len() == 3 && hex.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Some(std::array::from_fn(|i| (hex.as_bytes()[i] as char).to_digit(16).unwrap() as u8 * 17));
    }
    let mut digits = Vec::with_capacity(130);
    for c in input.chars() {
        if digits.len() == 128 { break; }
        if digits.is_empty() && c == '#' { digits.push(b'#'); }
        else if c.is_ascii_hexdigit() { digits.push(c as u8); }
        else {
            digits.push(b'0');
            if c as u32 > 0xffff && digits.len() < 128 { digits.push(b'0'); }
        }
    }
    let offset = usize::from(digits.first() == Some(&b'#'));
    while digits.len() == offset || (digits.len() - offset) % 3 != 0 { digits.push(b'0'); }
    let digits = &digits[offset..];
    let width = digits.len() / 3;
    let mut start = width.saturating_sub(8);
    while width - start > 2 && (0..3).all(|i| digits[i * width + start] == b'0') { start += 1; }
    Some(std::array::from_fn(|i| {
        let mut value = 0;
        for &digit in &digits[i * width + start..i * width + (start + 2).min(width)] {
            value = value * 16 + (digit as char).to_digit(16).unwrap() as u8;
        }
        value
    }))
}

fn color_hint(node: &Node, style: &mut LayoutStyle, attr: &str, property: &str) {
    if let Some([r, g, b]) = node.get_attribute(attr).and_then(legacy_color) {
        super::apply_value(style, property, &format!("#{r:02x}{g:02x}{b:02x}"));
    }
}

pub(crate) fn apply_box_attributes(node: &Node, tag: &str, style: &mut LayoutStyle) {
    let image_button = tag == "input" && node.get_attribute("type").is_some_and(|t| t.eq_ignore_ascii_case("image"));
    let embedded = image_button || matches!(tag, "img" | "iframe" | "embed" | "object" | "video" | "canvas");
    let cell = matches!(tag, "td" | "th");
    let table_part = cell || matches!(tag, "thead" | "tbody" | "tfoot" | "tr");
    if table_part || matches!(tag, "table" | "body" | "marquee") {
        color_hint(node, style, "bgcolor", "background-color");
    }
    if matches!(tag, "hr" | "font") { color_hint(node, style, "color", "color"); }
    if tag == "body" { color_hint(node, style, "text", "color"); }
    if tag == "font" {
        if let Some(face) = node.get_attribute("face") { super::apply_value(style, "font-family", face); }
    }
    if let Some(align) = node.get_attribute("align") {
        let align = align.to_ascii_lowercase();
        if table_part || matches!(tag, "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            super::apply_value(style, "text-align", if align == "middle" { "center" } else { &align });
        } else if (embedded || tag == "table") && matches!(align.as_str(), "left" | "right") {
            super::apply_value(style, "float", &align);
        } else if tag == "hr" || (tag == "table" && align == "center") {
            match align.as_str() {
                "left" => super::apply_value(style, "margin-inline", "0 auto"),
                "right" => super::apply_value(style, "margin-inline", "auto 0"),
                "center" => super::apply_value(style, "margin-inline", "auto"),
                _ => {}
            }
        }
    }
    if table_part {
        if let Some(align) = node.get_attribute("valign") {
            super::apply_value(style, "vertical-align", &align.to_ascii_lowercase());
        }
    }
    if tag == "table" {
        color_hint(node, style, "bordercolor", "border-color");
        if let Some(space) = node.get_attribute("cellspacing").and_then(pixel_length) {
            super::apply_value(style, "border-spacing", &format!("{space}px"));
        }
        if let Some(border) = node.get_attribute("border") {
            let width = pixel_length(border).unwrap_or(1.0);
            super::apply_value(style, "border-width", &format!("{width}px"));
            if width > 0.0 { super::apply_value(style, "border-style", "outset"); }
        }
    }
    if embedded || cell || matches!(tag, "hr" | "table" | "tr" | "col" | "colgroup" | "marquee") {
        let size = |attr, ignore_zero: bool| node.get_attribute(attr).and_then(dimension)
            .filter(|v| !ignore_zero || !matches!(v, Dimension::Percent(0.0) | Dimension::Px(0.0)));
        if !matches!(tag, "tr" | "canvas") {
            if let Some(width) = size("width", cell || tag == "table") {
                style.width = width;
                style.width_set = true;
            }
        }
        if !matches!(tag, "col" | "colgroup" | "hr" | "canvas") {
            if let Some(height) = size("height", cell) {
                style.height = height;
                style.height_set = true;
            }
        }
        if tag == "canvas" {
            let [w, h] = canvas_natural_size(node);
            if w > 0.0 && h > 0.0 {
                style.preferred_ratio = super::aspect_ratio::AspectRatio::mapped(w, h);
                style.aspect_ratio = style.preferred_ratio.used();
                style.aspect_ratio_is_mapped = true;
                style.aspect_ratio_is_intrinsic = true;
            }
        } else if matches!(tag, "img" | "video") || image_button {
            if let (Dimension::Px(w), Dimension::Px(h)) = (style.width, style.height) {
                if w > 0.0 && h > 0.0 && node.get_attribute("width").is_some() && node.get_attribute("height").is_some() {
                    style.preferred_ratio = super::aspect_ratio::AspectRatio::mapped(w, h);
                    style.aspect_ratio = style.preferred_ratio.used();
                    style.aspect_ratio_is_mapped = true;
                    style.aspect_ratio_is_intrinsic = true;
                }
            }
        }
    }
    if image_button || matches!(tag, "img" | "object" | "embed" | "marquee") {
        margins(style, node.get_attribute("hspace").and_then(dimension), node.get_attribute("vspace").and_then(dimension));
    }
    if tag == "body" {
        let margin = |names: [&str; 2]| names.iter().find_map(|name| node.get_attribute(name).and_then(pixel_length)).map(Dimension::Px);
        margins(style, margin(["marginwidth", "leftmargin"]), margin(["marginheight", "topmargin"]));
    }
    if image_button || matches!(tag, "img" | "object") {
        if let Some(width) = node.get_attribute("border").and_then(pixel_length) {
            super::apply_value(style, "border", &format!("{width}px solid"));
        }
    }
}

/// A canvas's natural size is its bitmap size: the `width` and `height` attributes as
/// non-negative integers, 300 by 150 when absent or invalid (HTML 4.12.5). The attributes
/// map only to `aspect-ratio`, not to the `width` and `height` properties (HTML 15.4.3).
pub(crate) fn canvas_natural_size(node: &Node) -> [f32; 2] {
    let parse = |name, default: f32| node.get_attribute(name).and_then(|value| {
        let digits: String = value.trim_start_matches(|c: char| c.is_ascii_whitespace()).trim_start_matches('+')
            .chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<u32>().ok()
    }).map_or(default, |n| n as f32);
    [parse("width", 300.0), parse("height", 150.0)]
}
