use super::{AnimatedLength, AnimatedProperty, AnimationValue};
use crate::{fonts, FontOpticalSizing, LayoutStyle};

const CORE: &[&str] = &["font-size", "font-weight", "font-family", "font-optical-sizing"];

pub(super) fn properties(name: &str) -> Option<Vec<AnimatedProperty>> {
    if name == "font-variation-settings" { return Some(vec![AnimatedProperty::Font("font-variation-settings")]); }
    if name == "font" {
        return Some(CORE.iter().copied().chain(fonts::INITIAL.iter().map(|&(key, _)| key)
            .filter(|key| !key.starts_with("font-synthesis") && *key != "font-palette"))
            .map(AnimatedProperty::Font).chain([AnimatedProperty::LineHeight]).collect());
    }
    if name == "font-variant" {
        return Some(fonts::VARIANTS.iter().map(|key| AnimatedProperty::Font(key)).collect());
    }
    let key = CORE.iter().copied().find(|k| *k == name).or_else(|| fonts::descriptor(name).map(|p| p.0))?;
    Some(vec![AnimatedProperty::Font(key)])
}

pub(super) fn size(style: &LayoutStyle, parent: f32, root: f32) -> f32 {
    match style.font_size_raw {
        Some(crate::Dimension::Percent(n) | crate::Dimension::Em(n)) => parent * n,
        Some(crate::Dimension::Rem(n)) => root * n,
        _ => style.font_size.unwrap_or(parent),
    }.max(0.)
}

pub(super) fn root_size(tree: &obscura_dom::tree::DomTree,
    styles: Option<&std::collections::HashMap<obscura_dom::tree::NodeId, LayoutStyle>>) -> f32 {
    styles.and_then(|styles| tree.children(tree.document()).into_iter()
        .find_map(|id| styles.get(&id))).map_or(16., |s| size(s, 16., 16.))
}

pub(super) fn value(style: &LayoutStyle, name: &str) -> Option<AnimationValue> {
    let field = |key| style.font_properties.as_ref().and_then(|f| f.get(key)).map(String::as_str);
    let keyword = |s: &str| Some(AnimationValue::Keyword(Some(s.to_string())));
    match name {
        "font-variation-settings" => Some(AnimationValue::FontAxes(style.font_variation_settings.clone().unwrap_or_default())),
        "font-family" => keyword(style.font_family.as_deref().unwrap_or(crate::fonts::INITIAL_FAMILY)),
        "font-optical-sizing" => keyword(if style.font_optical_sizing == Some(FontOpticalSizing::None) { "none" } else { "auto" }),
        "font-size" => Some(AnimationValue::Number(style.font_size.unwrap_or(16.))),
        "font-weight" => Some(AnimationValue::Number(style.font_weight.as_deref().and_then(|n| n.parse().ok())
            .unwrap_or_else(|| crate::style::used_font_weight(style) as f32))),
        "font-stretch" => {
            let source = style.pending_math.as_ref().and_then(|fields| fields.get("font-stretch"))
                .map(String::as_str).or_else(|| field("font-stretch")).unwrap_or("normal");
            let width = if source.contains('(') { AnimatedLength::Expression(source.into()) }
                else { AnimatedLength::Dimension(crate::Dimension::Percent(fonts::width(source)? / 100.)) };
            Some(AnimationValue::Length(width))
        }
        "font-synthesis" => keyword(&fonts::synthesis(&style.font_properties)),
        _ => {
            let (key, initial) = fonts::descriptor(name)?;
            keyword(field(key).unwrap_or(initial))
        }
    }
}

pub(super) fn apply(style: &mut LayoutStyle, name: &str, value: AnimationValue) {
    match (name, value) {
        ("font-variation-settings", AnimationValue::FontAxes(axes)) => style.font_variation_settings = Some(axes),
        ("font-size", AnimationValue::Number(px)) => {
            style.font_size_expression = None;
            style.font_size_raw = None;
            style.font_size = Some(px.max(0.));
        }
        ("font-weight", AnimationValue::Number(n)) => style.font_weight = Some(n.clamp(1., 1000.).to_string()),
        ("font-stretch", AnimationValue::Length(width)) => {
            let value = match width {
                AnimatedLength::Dimension(crate::Dimension::Percent(n)) => format!("{}%", n.max(0.) * 100.),
                AnimatedLength::Expression(css) => css,
                _ => return,
            };
            crate::style::apply_animation_property_value(style, name, &value);
        }
        (_, AnimationValue::Keyword(Some(text))) => crate::style::apply_animation_property_value(style, name, &text),
        _ => {}
    }
}
