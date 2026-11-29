use crate::{Dimension, LayoutStyle};
use super::{dimension_value, deferred_size_expression};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Keyword {
    MinContent,
    MaxContent,
    Stretch,
    FitContent,
}

impl Keyword {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if value.eq_ignore_ascii_case("min-content") { return Some(Self::MinContent); }
        if value.eq_ignore_ascii_case("max-content") { return Some(Self::MaxContent); }
        if value.eq_ignore_ascii_case("stretch") || value.eq_ignore_ascii_case("-webkit-fill-available") {
            return Some(Self::Stretch);
        }
        if value.eq_ignore_ascii_case("fit-content") { return Some(Self::FitContent); }
        None
    }

    pub(crate) fn css(&self) -> String {
        match self {
            Self::MinContent => "min-content".into(),
            Self::MaxContent => "max-content".into(),
            Self::Stretch => "stretch".into(),
            Self::FitContent => "fit-content".into(),
        }
    }

    pub(crate) fn outer_size(self, min: f32, max: f32, fill: f32) -> f32 {
        match self {
            Self::MinContent => min,
            Self::MaxContent => max,
            Self::Stretch => fill,
            Self::FitContent => min.max(max.min(fill)),
        }
    }
}

pub(crate) fn get(style: &LayoutStyle, index: usize) -> Option<&Keyword> {
    if index == 0 && style.width_fit_content { return Some(&Keyword::FitContent); }
    style.size_keywords.as_ref()?[index].as_ref()
}

pub(crate) fn calculation(style: &LayoutStyle, index: usize) -> Option<&str> {
    style.size_expressions[index].as_deref().filter(|v| super::math::is_intrinsic_size(v))
}

pub(crate) fn set(style: &mut LayoutStyle, index: usize, keyword: Option<Keyword>) {
    if index == 0 { style.width_fit_content = keyword == Some(Keyword::FitContent); }
    let value = if index == 0 && style.width_fit_content { None } else { keyword };
    if value.is_some() || style.size_keywords.is_some() || calculation(style, index).is_some() {
        style.size_keywords.get_or_insert_with(Default::default)[index] = value;
    }
}

pub(super) fn apply(style: &mut LayoutStyle, index: usize, text: &str) {
    let keyword = Keyword::parse(text);
    let dimension = if keyword.is_some() { Dimension::Auto } else { dimension_value(text) };
    let expression = if keyword.is_none() { deferred_size_expression(text) } else { None };
    if keyword.is_none() && dimension == Dimension::Auto && expression.is_none()
        && !matches!(text.trim().to_ascii_lowercase().as_str(), "auto" | "none" | "initial" | "unset" | "inherit" | "revert" | "revert-layer") {
        return;
    }
    style.size_expressions[index] = expression;
    set(style,index,keyword);
    match index {
        0 => { style.width = dimension; style.width_set = true; }
        1 => { style.height = dimension; style.height_set = true; }
        2 => style.min_width = dimension,
        3 => style.min_height = dimension,
        4 => style.max_width = dimension,
        _ => style.max_height = dimension,
    }
}
