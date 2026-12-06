use super::{longhands, split_ws_paren};
use crate::LayoutStyle;

const LINES: [&str; 4] = ["underline", "overline", "line-through", "blink"];

pub(super) fn line(value: &str) -> Option<String> {
    if matches!(value, "none" | "spelling-error" | "grammar-error") { return Some(value.into()); }
    let mut selected = [false; 4];
    for word in value.split_ascii_whitespace() {
        let i = LINES.iter().position(|&line| line == word)?;
        if std::mem::replace(&mut selected[i], true) { return None; }
    }
    let result = LINES.into_iter().zip(selected).filter_map(|(word, yes)| yes.then_some(word)).collect::<Vec<_>>();
    (!result.is_empty()).then(|| result.join(" "))
}

fn string(value: &str) -> Option<String> {
    let mut input = cssparser::ParserInput::new(value);
    let mut p = cssparser::Parser::new(&mut input);
    let s = p.expect_string_cloned().ok()?;
    p.expect_exhausted().ok()?;
    Some(s.to_string())
}

pub(super) fn emphasis_style(value: &str) -> Option<String> {
    if let Some(s) = string(value) {
        let mut css = String::new();
        cssparser::serialize_string(&s, &mut css).ok()?;
        return Some(css);
    }
    let lower = value.to_ascii_lowercase();
    if lower == "none" { return Some(lower); }
    let (mut fill, mut shape) = (None, None);
    for word in lower.split_ascii_whitespace() {
        match word {
            "open" | "filled" if fill.is_none() => fill = Some(word),
            "dot" | "circle" | "double-circle" | "triangle" | "sesame" if shape.is_none() => shape = Some(word),
            _ => return None,
        }
    }
    match (fill, shape) {
        (Some("open"), Some(s)) => Some(format!("open {s}")),
        (_, Some(s)) | (Some(s), None) => Some(s.into()),
        _ => None,
    }
}

pub(crate) fn computed_emphasis(value: &str, vertical: bool) -> String {
    let shape = if vertical { "sesame" } else { "circle" };
    match value {
        "filled" => shape.into(), "open" => format!("open {shape}"), _ => value.into(),
    }
}

pub(crate) fn emphasis_mark(style: &LayoutStyle) -> Option<std::borrow::Cow<'static, str>> {
    let value = style.longhands.as_ref()?.get("text-emphasis-style")?;
    mark(value, style.writing_mode.unwrap_or_default() != crate::WritingMode::HorizontalTb)
}

fn mark(value: &str, vertical: bool) -> Option<std::borrow::Cow<'static, str>> {
    use std::borrow::Cow;
    use unicode_segmentation::UnicodeSegmentation;
    let symbol = match value {
        "none" => return None,
        "dot" => "•", "open dot" => "◦", "circle" => "●", "open circle" => "○",
        "double-circle" => "◉", "open double-circle" => "◎", "triangle" => "▲", "open triangle" => "△",
        "sesame" => "﹅", "open sesame" => "﹆",
        "filled" | "open" => return mark(&computed_emphasis(value, vertical), vertical),
        _ => return Some(Cow::Owned(string(value)?.graphemes(true).next()?.to_owned())),
    };
    Some(Cow::Borrowed(symbol))
}

pub(super) fn position(value: &str) -> Option<String> {
    if value == "auto" { return Some(value.into()); }
    let (mut horizontal, mut vertical) = (None, None);
    for word in value.split_ascii_whitespace() {
        match word {
            "over" | "under" if horizontal.is_none() => horizontal = Some(word),
            "left" | "right" if vertical.is_none() => vertical = Some(word),
            _ => return None,
        }
    }
    let side = horizontal?;
    Some(if vertical == Some("left") { format!("{side} left") } else { side.into() })
}

pub(super) fn shorthand(name: &str, value: &str) -> Option<Vec<(&'static str, String)>> {
    let emphasis = name == "text-emphasis";
    let props: &[(&str, &str)] = if emphasis {
        &[("text-emphasis-style", "none"), ("text-emphasis-color", "currentcolor")]
    } else {
        &[("text-decoration-line", "none"), ("text-decoration-thickness", "auto"),
          ("text-decoration-style", "solid"), ("text-decoration-color", "currentcolor")]
    };
    if matches!(value, "inherit" | "initial" | "unset" | "revert" | "revert-layer") {
        return Some(props.iter().map(|&(key, _)| (key, value.to_owned())).collect());
    }
    let mut parts = vec![None; props.len()];
    let mut group = Vec::new();
    let mut closed_group = false;
    let mut input = cssparser::ParserInput::new(value);
    let mut parser = cssparser::Parser::new(&mut input);
    while !parser.is_exhausted() {
        parser.skip_whitespace();
        let start = parser.position();
        if matches!(parser.next().ok()?, cssparser::Token::Function(_)) {
            parser.parse_nested_block(|p| {
            while p.next_including_whitespace_and_comments().is_ok() {}
            Ok::<_, cssparser::ParseError<'_, ()>>(())
            }).ok()?;
        }
        let word = parser.slice_from(start).trim();
        if let Some((i, css)) = props.iter().enumerate().skip(1).find_map(|(i, &(key, _))| {
            longhands::specified(key, word).map(|css| (i, css))
        }) {
            closed_group |= !group.is_empty();
            if parts[i].replace(css).is_some() { return None; }
        } else {
            if closed_group { return None; }
            group.push(word);
        }
    }
    if group.is_empty() && parts.iter().all(Option::is_none) { return None; }
    if !group.is_empty() { parts[0] = Some(longhands::specified(props[0].0, &group.join(" "))?); }
    Some(props.iter().zip(parts).map(|(&(key, initial), css)| (key, css.unwrap_or_else(|| initial.into()))).collect())
}

pub(super) fn serialize(name: &str, value: &str) -> Option<String> {
    let parts = shorthand(name, value)?;
    let mut css = Vec::new();
    for (key, val) in &parts {
        if *val != longhands::property(key)?.1 { css.push(val.as_str()); }
    }
    Some(if css.is_empty() { parts[0].1.clone() } else { css.join(" ") })
}

pub(super) fn apply_lines(style: &mut LayoutStyle, value: &str) {
    let words = split_ws_paren(value);
    style.underline = Some(words.contains(&"underline"));
    style.overline = Some(words.contains(&"overline"));
    style.line_through = Some(words.contains(&"line-through"));
}

pub(super) fn underline_position(value: &str) -> Option<String> {
    if value == "auto" { return Some(value.into()); }
    let (mut offset, mut side) = (None, None);
    for word in value.split_ascii_whitespace() {
        match word {
            "under" | "from-font" if offset.is_none() => offset = Some(word),
            "left" | "right" if side.is_none() => side = Some(word),
            _ => return None,
        }
    }
    let result = [offset, side].into_iter().flatten().collect::<Vec<_>>();
    (!result.is_empty()).then(|| result.join(" "))
}

pub(crate) fn computed_shorthands(style: &LayoutStyle, out: &mut std::collections::HashMap<&'static str, String>) {
    let mut decoration = Vec::new();
    for key in ["text-decoration-line", "text-decoration-thickness", "text-decoration-style", "text-decoration-color"] {
        if longhands::raw(style, key) != longhands::property(key).unwrap().1 { decoration.push(out[key].as_str()); }
    }
    let css = if decoration.is_empty() { "none".into() } else { decoration.join(" ") };
    out.insert("text-decoration", css);
    out.insert("text-emphasis", format!("{} {}", out["text-emphasis-style"], out["text-emphasis-color"]));
}
