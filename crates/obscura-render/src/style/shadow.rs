use super::gradient::{self, Context};
use super::{split_top_level, split_ws_paren};

pub(crate) struct Layer<L, C> {
    pub lengths: Vec<L>,
    pub color: Option<C>,
    pub inset: bool,
}

pub(crate) fn parse<L, C>(
    value: &str,
    length: impl Fn(&str) -> Option<L>,
    color: impl Fn(&str) -> Option<C>,
) -> Option<Layer<L, C>> {
    let mut layer = Layer { lengths: Vec::new(), color: None, inset: false };
    let mut lengths_ended = false;
    for token in split_ws_paren(value.trim()) {
        if token.eq_ignore_ascii_case("inset") && !layer.inset {
            layer.inset = true;
        } else if let Some(ink) = color(token) {
            if layer.color.replace(ink).is_some() { return None; }
        } else {
            if lengths_ended || layer.lengths.len() == 4 || token.contains('%')
                || layer.lengths.len() == 2 && token.starts_with('-') { return None; }
            layer.lengths.push(length(token)?);
            continue;
        }
        lengths_ended = !layer.lengths.is_empty();
    }
    (layer.lengths.len() >= 2).then_some(layer)
}

pub(super) fn serialize(value: &str, context: Option<Context>) -> Option<String> {
    if value == "none" { return Some(value.into()); }
    split_top_level(value, ',').into_iter().map(|item| {
        let mut layer = parse(item, |v| gradient::length(v, context), |v| gradient::color_text(v, context))?;
        if let Some(cx) = context {
            layer.lengths.resize(4, "0px".into());
            if let Some(blur) = layer.lengths[2].strip_suffix("px").and_then(|v| v.parse::<f32>().ok()) {
                if blur < 0. { layer.lengths[2] = "0px".into(); }
            }
            layer.color.get_or_insert_with(|| cx.current.to_css());
        }
        let mut words: Vec<_> = layer.color.into_iter().collect();
        words.extend(layer.lengths);
        if layer.inset { words.push("inset".into()); }
        Some(words.join(" "))
    }).collect::<Option<Vec<_>>>().map(|items| items.join(", "))
}

pub(crate) fn animation_length(token: &str) -> Option<crate::TransformLength> {
    if !token.contains('(') {
        let value = super::dimension_value(token);
        if value != crate::Dimension::Auto {
            return Some(crate::TransformLength { value, expression: None });
        }
    }
    Some(crate::TransformLength { value: crate::Dimension::Px(0.), expression: Some(gradient::length(token, None)?) })
}
