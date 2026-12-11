use crate::{LayoutStyle, Sides};

fn serialize(edge: &str, length: &str) -> String {
    if edge == "padding-box" { length.to_owned() }
    else if length == "0px" { edge.to_owned() }
    else { format!("{edge} {length}") }
}

pub(super) fn specified(value: &str) -> Option<String> {
    let mut edge = None;
    let mut length = None;
    for token in super::split_ws_paren(value) {
        let lower = token.to_ascii_lowercase();
        if matches!(lower.as_str(), "border-box" | "padding-box" | "content-box") {
            if edge.replace(lower).is_some() { return None; }
        } else {
            let css = match super::math::declaration("overflow-clip-margin", &lower, true) {
                Some(parsed) => parsed.ok()?,
                None => super::animation_length(&lower).filter(|s| !s.contains('%'))?,
            };
            if length.replace(css).is_some() { return None; }
        }
    }
    if edge.is_none() && length.is_none() { return None; }
    Some(serialize(edge.as_deref().unwrap_or("padding-box"), length.as_deref().unwrap_or("0px")))
}

fn components(css: &str) -> (&str, &str) {
    for keyword in ["border-box", "content-box"] {
        if let Some(rest) = css.strip_prefix(keyword) {
            return (keyword, if rest.is_empty() { "0px" } else { rest.trim_start() });
        }
    }
    ("padding-box", css)
}

pub(super) fn computed(value: &str, style: &LayoutStyle, root: f32, viewport: (f32, f32)) -> Option<String> {
    let (edge, length) = components(value);
    let px = super::computed_animation_length(length, style, root, viewport)?;
    Some(serialize(edge, &px))
}

pub(crate) fn insets(style: &LayoutStyle) -> Sides<f32> {
    let border = style.border;
    let padding = Sides { top: border.top, right: border.right, bottom: border.bottom, left: border.left };
    let Some(css) = style.longhands.as_ref().and_then(|m| m.get("overflow-clip-margin")) else { return padding };
    let (edge, length) = components(css);
    let distance = length.strip_suffix("px").and_then(|n| n.parse::<f32>().ok()).unwrap_or(0.);
    let scrolling = style.overflow_scroll_container;
    let side = |border: f32, padding: f32| {
        let inset = match edge {
            "border-box" if scrolling => border,
            "border-box" => -distance,
            "content-box" => border + padding - distance,
            _ => border - distance,
        };
        if scrolling { inset.max(border) } else { inset }
    };
    Sides { top: side(border.top, style.padding.top), right: side(border.right, style.padding.right),
        bottom: side(border.bottom, style.padding.bottom), left: side(border.left, style.padding.left) }
}
