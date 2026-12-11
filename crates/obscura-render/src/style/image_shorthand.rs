use super::{decoration, gradient, image_values, split_top_level, split_ws_paren};
use std::collections::BTreeMap;

pub(super) fn expand(value: &str, mask: bool) -> Option<BTreeMap<&'static str, String>> {
    parse(value, mask, None)
}

pub(super) fn specified_background(value: &str) -> Option<String> {
    let mut layers = Vec::new();
    parse(value, false, Some(&mut layers))?;
    Some(layers.join(", "))
}

fn parse(value: &str, mask: bool, mut specified: Option<&mut Vec<String>>) -> Option<BTreeMap<&'static str, String>> {
    let keys = if mask {
        [
            "mask-image",
            "mask-position",
            "mask-size",
            "mask-repeat",
            "mask-origin",
            "mask-clip",
            "mask-mode",
            "mask-composite",
        ]
    } else {
        [
            "background-image",
            "background-position",
            "background-size",
            "background-repeat",
            "background-origin",
            "background-clip",
            "background-attachment",
            "background-color",
        ]
    };
    let wide = value.trim().to_ascii_lowercase();
    if matches!(wide.as_str(), "initial" | "inherit" | "unset" | "revert" | "revert-layer") {
        return Some(keys.into_iter().map(|key| (key, wide.clone())).collect());
    }
    let mut result = BTreeMap::new();
    let layers = split_top_level(value, ',');
    for (i, layer) in layers.iter().enumerate() {
        let pieces = split_top_level(layer, '/');
        if pieces.len() > 2 || pieces.iter().any(|v| v.trim().is_empty()) {
            return None;
        }
        let mut image = None;
        let mut position = Vec::new();
        let mut size = Vec::new();
        let mut repeat = Vec::new();
        let mut boxes = Vec::new();
        let mut mode = None;
        let mut color_or_composite = None;
        for (part, piece) in pieces.iter().enumerate() {
            let mut size_open = part == 1;
            let words = split_ws_paren(piece.trim());
            let mut position_end = None;
            for (index, &word) in words.iter().enumerate() {
                let lower = word.to_ascii_lowercase();
                if size_open
                    && size.len() < 2
                    && decoration::serialize(keys[2], &lower, None).is_some()
                {
                    size.push(lower);
                    continue;
                }
                size_open = false;
                if matches!(
                    lower.as_str(),
                    "repeat" | "round" | "space" | "no-repeat" | "repeat-x" | "repeat-y"
                ) {
                    repeat.push(lower);
                } else if matches!(
                    lower.as_str(),
                    "border-box"
                        | "padding-box"
                        | "content-box"
                        | "text"
                        | "border-area"
                        | "no-clip"
                        | "fill-box"
                        | "stroke-box"
                        | "view-box"
                ) {
                    boxes.push(lower);
                } else if decoration::serialize(keys[6], &lower, None).is_some() {
                    if mode.replace(lower).is_some() {
                        return None;
                    }
                } else if mask && decoration::serialize(keys[7], &lower, None).is_some() {
                    if color_or_composite.replace(lower).is_some() {
                        return None;
                    }
                } else if (lower == "none" || lower.contains('('))
                    && image_values::images(word, None).is_some()
                {
                    if image.replace(word.to_owned()).is_some() {
                        return None;
                    }
                } else if !mask
                    && i + 1 == layers.len()
                    && (gradient::color_text(&lower, None).is_some()
                        || super::parse_color(&lower).is_some())
                {
                    if color_or_composite.replace(lower).is_some() {
                        return None;
                    }
                } else if part == 0 && position_end.is_none_or(|end| end == index) {
                    position_end = Some(index + 1);
                    position.push(lower);
                } else {
                    return None;
                }
            }
            if part == 0 && pieces.len() == 2 && position_end != Some(words.len()) {
                return None;
            }
        }
        if pieces.len() == 2 && (size.is_empty() || position.is_empty()) {
            return None;
        }
        let list_value = |key, words: Vec<String>, initial: &str| {
            if words.is_empty() {
                Some(initial.into())
            } else {
                decoration::serialize(key, &words.join(" "), None)
            }
        };
        let has_position = !position.is_empty();
        let has_size = !size.is_empty();
        let has_repeat = !repeat.is_empty();
        let pos = list_value(keys[1], position, "0% 0%")?;
        let size = list_value(keys[2], size, "auto")?;
        let repeat = list_value(keys[3], repeat, "repeat")?;
        let default_origin = if mask { "border-box" } else { "padding-box" };
        let combined_clip = !mask && boxes.iter().any(|v| v == "border-area") && boxes.iter().any(|v| v == "text");
        if combined_clip {
            if boxes.iter().filter(|v| matches!(v.as_str(), "border-area" | "text")).count() != 2 { return None; }
            boxes.retain(|v| v != "text");
            *boxes.iter_mut().find(|v| *v == "border-area")? = "border-area text".into();
        }
        let (origin, clip, show_origin, show_clip) = match boxes.as_slice() {
            [] => (default_origin, "border-box", false, false),
            [clip] if combined_clip => ("border-box", clip.as_str(), true, true),
            [clip] if matches!(clip.as_str(), "text" | "no-clip" | "border-area") => {
                (default_origin, clip.as_str(), false, true)
            }
            [v] => (v.as_str(), v.as_str(), true, false),
            [clip, origin] if matches!(clip.as_str(), "no-clip" | "text" | "border-area" | "border-area text") => {
                (origin.as_str(), clip.as_str(), true, true)
            }
            [a, b] => (a.as_str(), b.as_str(), true, true),
            _ => return None,
        };
        if let Some(layers) = specified.as_deref_mut() {
            let image = match image.as_deref() {
                Some(value) => Some(image_values::image(value, None)?),
                None => None,
            };
            let mut words = Vec::new();
            if let Some(image) = image.as_deref() { words.push(image); }
            if has_position { words.push(&pos); }
            if has_size { words.extend(["/", &size]); }
            if has_repeat { words.push(&repeat); }
            if let Some(mode) = mode.as_deref() { words.push(mode); }
            if show_origin { words.push(origin); }
            if show_clip { words.push(clip); }
            if let Some(color) = color_or_composite.as_deref() { words.push(color); }
            layers.push(words.join(" "));
        }
        let mut values = vec![
            image.unwrap_or_else(|| "none".into()),
            pos,
            size,
            repeat,
            decoration::serialize(keys[4], origin, None)?,
            decoration::serialize(keys[5], clip, None)?,
            mode.unwrap_or_else(|| if mask { "match-source" } else { "scroll" }.into()),
        ];
        if mask || i + 1 == layers.len() {
            values.push(
                color_or_composite
                    .unwrap_or_else(|| if mask { "add" } else { "transparent" }.into()),
            );
        }
        for (key, value) in keys.iter().copied().zip(values) {
            result
                .entry(key)
                .and_modify(|list: &mut String| {
                    list.push_str(", ");
                    list.push_str(&value)
                })
                .or_insert(value);
        }
    }
    Some(result)
}

pub(super) fn serialize<'a>(mask: bool, get: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
    let keys = if mask {
        [
            "mask-image",
            "mask-position",
            "mask-size",
            "mask-repeat",
            "mask-origin",
            "mask-clip",
            "mask-composite",
            "mask-mode",
        ]
    } else {
        [
            "background-image",
            "background-position",
            "background-size",
            "background-repeat",
            "background-origin",
            "background-clip",
            "background-attachment",
            "background-color",
        ]
    };
    let defaults = if mask {
        [
            "none",
            "0% 0%",
            "auto",
            "repeat",
            "border-box",
            "border-box",
            "add",
            "match-source",
        ]
    } else {
        [
            "none",
            "0% 0%",
            "auto",
            "repeat",
            "padding-box",
            "border-box",
            "scroll",
            "rgba(0, 0, 0, 0)",
        ]
    };
    let lists = keys
        .iter()
        .zip(defaults)
        .map(|(k, default)| split_top_level(get(k).unwrap_or(default), ','))
        .collect::<Vec<_>>();
    let count = lists[0].len();
    let mut layers = Vec::new();
    for i in 0..count {
        let at = |k: usize| lists[k][i % lists[k].len()].trim();
        let mut words = Vec::new();
        if at(0) != "none" {
            words.push(at(0))
        }
        if at(1) != defaults[1] || at(2) != defaults[2] {
            words.push(at(1))
        }
        if at(2) != defaults[2] {
            words.extend(["/", at(2)])
        }
        if at(3) != defaults[3] {
            words.push(at(3))
        }
        if at(4) != defaults[4] || at(5) != defaults[5] {
            if !(at(4) == defaults[4] && matches!(at(5), "no-clip" | "text" | "border-area" | "border-area text")) {
                words.push(at(4))
            }
            if at(4) != at(5) {
                words.push(at(5))
            }
        }
        if at(6) != defaults[6] {
            words.push(at(6))
        }
        if (mask || i + 1 == count) && at(7) != defaults[7] && at(7) != "transparent" {
            words.push(at(7))
        }
        if words.is_empty() {
            words.push(if mask { "none" } else { "transparent" })
        }
        layers.push(words.join(" "));
    }
    Some(layers.join(", "))
}

pub(super) fn border(value: &str) -> Option<BTreeMap<&'static str, String>> {
    let parts = split_top_level(value, '/');
    if parts.len() > 3 {
        return None;
    }
    let mut image = None;
    let mut repeat = Vec::new();
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    for (index, part) in parts.iter().enumerate() {
        let words = split_ws_paren(part.trim());
        let mut geometry_end = None;
        for (offset, &word) in words.iter().enumerate() {
            let lower = word.to_ascii_lowercase();
            if matches!(lower.as_str(), "stretch" | "repeat" | "space" | "round") {
                repeat.push(lower)
            } else if lower == "none"
                || word.contains('(') && image_values::images(word, None).is_some()
            {
                if image.replace(word.to_owned()).is_some() {
                    return None;
                }
            } else {
                if geometry_end.is_some_and(|end| end != offset) || (index > 0 && groups[index].is_empty() && offset > 0) {
                    return None;
                }
                geometry_end = Some(offset + 1);
                groups[index].push(lower)
            }
        }
        if index + 1 != parts.len() && !words.is_empty() && geometry_end != Some(words.len()) {
            return None;
        }
    }
    if parts.len() > 1 && groups[0].is_empty()
        || parts.len() == 2 && groups[1].is_empty()
        || parts.len() == 3 && groups[2].is_empty()
    {
        return None;
    }
    let mut result = BTreeMap::new();
    for (key, words, default) in [
        ("border-image-slice", &groups[0], "100%"),
        ("border-image-width", &groups[1], "1"),
        ("border-image-outset", &groups[2], "0"),
        ("border-image-repeat", &repeat, "stretch"),
    ] {
        result.insert(
            key,
            if words.is_empty() {
                default.into()
            } else {
                decoration::serialize(key, &words.join(" "), None)?
            },
        );
    }
    result.insert(
        "border-image-source",
        image.unwrap_or_else(|| "none".into()),
    );
    Some(result)
}

pub(super) fn border_text<'a>(get: impl Fn(&str) -> Option<&'a str>) -> String {
    let image = get("border-image-source").unwrap_or("none");
    let slice = get("border-image-slice").unwrap_or("100%");
    let width = get("border-image-width").unwrap_or("1");
    let outset = get("border-image-outset").unwrap_or("0");
    let repeat = get("border-image-repeat").unwrap_or("stretch");
    let mut words = Vec::new();
    if image != "none" {
        words.push(image)
    }
    if slice != "100%" || width != "1" || outset != "0" {
        words.push(slice)
    }
    if width != "1" || outset != "0" {
        words.extend(["/", width])
    }
    if outset != "0" {
        words.extend(["/", outset])
    }
    if repeat != "stretch" {
        words.push(repeat)
    }
    if words.is_empty() {
        words.push("none")
    }
    words.join(" ")
}
