use cssparser::{Parser, ParserInput};

pub(super) fn specified(name: &str, value: &str) -> Option<String> {
    let mut input = ParserInput::new(value);
    let mut parser = Parser::new(&mut input);
    let first = parser.expect_ident_cloned().ok()?.to_ascii_lowercase();
    let second = parser.try_parse(|p| p.expect_ident_cloned()).ok().map(|s| s.to_ascii_lowercase());
    parser.expect_exhausted().ok()?;
    let alignment = |s: &str| matches!(s, "none" | "start" | "center" | "end");
    match (name, first.as_str(), second.as_deref()) {
        ("scroll-snap-type", "none", None) => Some(first),
        ("scroll-snap-type", "x" | "y" | "block" | "inline" | "both", None | Some("proximity")) => Some(first),
        ("scroll-snap-type", "x" | "y" | "block" | "inline" | "both", Some("mandatory")) => Some(format!("{first} mandatory")),
        ("scroll-snap-align", a, None) if alignment(a) => Some(first),
        ("scroll-snap-align", a, Some(b)) if alignment(a) && alignment(b) => {
            Some(if a == b { first } else { format!("{a} {b}") })
        }
        ("scroll-snap-stop", "normal" | "always", None) => Some(first),
        _ => None,
    }
}

pub(crate) const MARGINS: [&str; 4] = ["scroll-margin-top", "scroll-margin-right", "scroll-margin-bottom", "scroll-margin-left"];
pub(crate) const PADDINGS: [&str; 4] = ["scroll-padding-top", "scroll-padding-right", "scroll-padding-bottom", "scroll-padding-left"];

pub(super) fn edges(name: &str) -> Option<([&'static str; 4], &str)> {
    name.strip_prefix("scroll-padding").map(|suffix| (PADDINGS, suffix))
        .or_else(|| name.strip_prefix("scroll-margin").map(|suffix| (MARGINS, suffix)))
}

fn side_indices(suffix: &str, logical: [usize; 4]) -> Option<Vec<usize>> {
    Some(match suffix {
        "" => vec![0, 1, 2, 3],
        "-top" => vec![0], "-right" => vec![1], "-bottom" => vec![2], "-left" => vec![3],
        "-inline" => logical[..2].to_vec(), "-block" => logical[2..].to_vec(),
        "-inline-start" => vec![logical[0]], "-inline-end" => vec![logical[1]],
        "-block-start" => vec![logical[2]], "-block-end" => vec![logical[3]], _ => return None,
    })
}

pub(super) fn expand(name: &str, value: &str) -> Option<Vec<String>> {
    let (names, suffix) = edges(name)?;
    let count = side_indices(suffix, [0, 1, 2, 3])?.len();
    let padding = names == PADDINGS;
    let mut parts = Vec::new();
    for token in super::split_ws_paren(value) {
        if padding && token.eq_ignore_ascii_case("auto") { parts.push("auto".into()); continue; }
        if padding && super::cssom::negative_length(token) { return None; }
        let css = super::math::declaration(names[0], token, true)
            .unwrap_or_else(|| super::animation_length(token).ok_or(())).ok()?;
        if !padding && css.contains('%') { return None; }
        parts.push(css);
    }
    if parts.is_empty() || parts.len() > count { return None; }
    if count == 4 {
        let refs: Vec<_> = parts.iter().collect();
        let sides = crate::border::expand_sides(&refs)?;
        return Some([sides.top, sides.right, sides.bottom, sides.left].into_iter().cloned().collect());
    }
    if count == 2 && parts.len() == 1 { parts.push(parts[0].clone()); }
    Some(parts)
}

pub(super) fn apply_edges(style: &mut crate::LayoutStyle, name: &str, value: &str) {
    let Some((names, suffix)) = edges(name) else { return };
    let logical = super::physical_sides_for_flow(style.writing_mode.unwrap_or_default(),
        style.direction.unwrap_or(taffy::Direction::Ltr)).map(|side| side as usize);
    let Some(indices) = side_indices(suffix, logical) else { return };
    let initial = if names == PADDINGS { "auto" } else { "0px" };
    let values = match value {
        "inherit" => vec![value.to_owned(); indices.len()],
        "unset" | "initial" | "revert" | "revert-layer" | "revert-rule" => vec![initial.to_owned(); indices.len()],
        _ => match expand(name, value) { Some(values) => values, None => return },
    };
    let storage = std::sync::Arc::make_mut(style.longhands.get_or_insert_with(Default::default));
    for (index, value) in indices.into_iter().zip(values) { storage.insert(names[index], value); }
}

pub(crate) fn used_edges(style: &crate::LayoutStyle, names: [&str; 4], size: [f32; 2],
    root: f32, viewport: (f32, f32)) -> [f32; 4] {
    let Some(values) = &style.longhands else { return [0.; 4] };
    std::array::from_fn(|i| {
        let Some(value) = values.get(names[i]) else { return 0. };
        let n = super::resolve_contextual_length(value, style.font_size.unwrap_or(16.), root,
            viewport.0 / 100., viewport.1 / 100., size[(i + 1) % 2]).unwrap_or(0.);
        if names == PADDINGS { n.max(0.) } else { n }
    })
}
