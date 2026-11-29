use super::{parse_spacing_length, resolve_contextual_length, split_ws_paren};
use crate::{Dimension, LayoutStyle, WritingMode};

pub(crate) const NAMES: [&str; 4] = ["contain-intrinsic-width", "contain-intrinsic-height",
    "contain-intrinsic-inline-size", "contain-intrinsic-block-size"];

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Size {
    remember: bool,
    length: Option<Dimension>,
    expression: Option<String>,
}

impl Size {
    fn parse(tokens: &[&str]) -> Option<(Self, usize)> {
        let remember = tokens.first()?.eq_ignore_ascii_case("auto");
        let value = *tokens.get(usize::from(remember))?;
        let mut size = Self { remember, ..Self::default() };
        if !value.eq_ignore_ascii_case("none") {
            if value.contains('%') { return None; }
            if let Some(d) = parse_spacing_length(value) {
                if !matches!(d.resolve(16.,16.,1.,1.), Dimension::Px(n) if n >= 0.) { return None; }
                size.length = Some(d);
            } else {
                if !value.contains('(') { return None; }
                resolve_contextual_length(value, 16., 16., 1., 1., 0.)?;
                size.expression = Some(value.to_owned());
            }
        }
        Some((size, 1 + usize::from(remember)))
    }

    pub(crate) fn css(&self) -> String {
        let value = self.expression.clone().unwrap_or_else(|| self.length.map_or_else(|| "none".into(), crate::css::dimension_to_css));
        if self.remember { format!("auto {value}") } else { value }
    }

    pub(crate) fn interpolate(&self, to: &Self, t: f32) -> Option<Self> {
        if self.remember != to.remember || self.expression.is_some() || to.expression.is_some() { return None; }
        let mut result = crate::css::interpolate_dimension(self.length?, to.length?, t)?;
        if matches!(result.resolve(1.,1.,1.,1.), Dimension::Px(v) if v < 0.) { result = Dimension::Px(0.); }
        Some(Self { remember: self.remember, length: Some(result), expression: None })
    }
}

fn parsed(name: &str, value: &str) -> Option<(usize, Size, Option<Size>)> {
    let tokens = split_ws_paren(value);
    let (first, used) = Size::parse(&tokens)?;
    if name == "contain-intrinsic-size" {
        if used == tokens.len() { return Some((0, first.clone(), Some(first))); }
        let (second, n) = Size::parse(&tokens[used..])?;
        (used + n == tokens.len()).then_some((0,first,Some(second)))
    } else {
        (used == tokens.len()).then_some((NAMES.iter().position(|k| *k == name)?,first,None))
    }
}

pub(crate) fn expand(name: &str, value: &str) -> Option<Vec<String>> {
    let (_, first, second) = parsed(name,value)?;
    let mut parts = vec![first.css()];
    if let Some(second) = second { parts.push(second.css()); }
    Some(parts)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Declaration { index: usize, size: Option<Size> }

fn set(style: &mut LayoutStyle, index: usize, size: Option<Size>) {
    let entries = style.contain_intrinsic_sizes.get_or_insert_with(Default::default);
    entries.retain(|v| v.index != index);
    entries.push(Declaration { index, size });
}

pub(crate) fn set_sample(style: &mut LayoutStyle, index: usize, size: Size) { set(style,index,Some(size)); }

pub(crate) fn apply(style: &mut LayoutStyle, name: &str, value: &str) {
    if value == "inherit" { style.inherited_layout_properties |= super::INHERITED_ALIGNMENT_OR_SIZE; }
    if matches!(value, "inherit" | "initial" | "unset" | "revert" | "revert-layer") {
        let size = (value != "inherit").then(Size::default);
        if name == "contain-intrinsic-size" { set(style,0,size.clone()); set(style,1,size); }
        else if let Some(i) = NAMES.iter().position(|n| *n == name) { set(style,i,size); }
    } else if let Some((i, first, second)) = parsed(name, value) {
        set_sample(style,i,first);
        if let Some(second) = second { set_sample(style,1,second); }
    }
}

fn physical(index: usize, vertical: bool) -> usize {
    if index < 2 { index } else { (index - 2) ^ usize::from(vertical) }
}

pub(crate) fn read(style: &LayoutStyle, index: usize) -> Size {
    let vertical = style.writing_mode.unwrap_or_default() != WritingMode::HorizontalTb;
    style.contain_intrinsic_sizes.iter().flat_map(|entries| entries.iter().rev())
        .find(|entry| physical(index,vertical) == physical(entry.index,vertical))
        .and_then(|v| v.size.clone()).unwrap_or_default()
}

pub(crate) fn used(style: &LayoutStyle, axis: usize) -> f32 {
    match read(style,axis).length { Some(Dimension::Px(v)) => v, _ => 0. }
}

pub(crate) fn inherit(style: &mut LayoutStyle, parent: Option<&LayoutStyle>) {
    if let Some(entries) = &mut style.contain_intrinsic_sizes {
        for entry in entries.iter_mut().filter(|v| v.size.is_none()) {
            entry.size = Some(parent.map_or_else(Size::default, |p| read(p,entry.index)));
        }
    }
}

pub(crate) fn resolve(style: &mut LayoutStyle, em: f32, rem: f32, vw: f32, vh: f32) {
    if let Some(entries) = &mut style.contain_intrinsic_sizes {
        for size in entries.iter_mut().filter_map(|v| v.size.as_mut()) {
            if let Some(expression) = size.expression.take() {
                size.length = resolve_contextual_length(&expression, em, rem, vw, vh, 0.).map(|v| Dimension::Px(v.max(0.)));
            } else { size.length = size.length.map(|d| d.resolve(em,rem,vw,vh)); }
        }
    }
}
