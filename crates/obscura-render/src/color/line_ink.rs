use super::{ColorDependencies, ColorLengths, CssColor, BLACK};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LineInk {
    Auto, Current, Inherit, Absolute(CssColor), Expression(Arc<str>, ColorLengths, bool),
    Sample(InkOperation, Arc<[LineInk; 2]>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InkOperation { Interpolate(f32), Add }

impl InkOperation {
    fn colors(self, from: CssColor, to: CssColor) -> CssColor {
        match self {
            Self::Interpolate(t) => from.interpolate_default(to, t),
            Self::Add => from.add(to),
        }
    }
}

impl LineInk {
    pub(crate) fn combine(&self, other: &Self, op: InkOperation) -> Self {
        match (self, other) {
            (Self::Absolute(a), Self::Absolute(b)) => Self::Absolute(op.colors(*a, *b)),
            _ => Self::Sample(op, [self.clone(), other.clone()].into()),
        }
    }

    pub(super) fn dependencies(&self, needs: &mut ColorDependencies) {
        match self {
            Self::Expression(source, ..) => needs.include(source),
            Self::Sample(_, inks) => { for ink in inks.iter() { ink.dependencies(needs); } }
            _ => {}
        }
    }

    fn resolve(&mut self, parent: &LineInk, current: CssColor, lengths: ColorLengths, dark: bool) {
        match self {
            Self::Inherit => *self = parent.clone(),
            Self::Expression(_, context, scheme) => { *context = lengths; *scheme = dark; }
            Self::Sample(op, endpoints) => {
                let [a, b] = endpoints.each_ref().map(|ink| {
                    let mut ink = ink.clone();
                    ink.resolve(parent, current, lengths, dark);
                    ink.color(current)
                });
                *self = Self::Absolute(op.colors(a, b));
            }
            _ => {}
        }
    }

    fn color(&self, current: CssColor) -> CssColor {
        match self {
            Self::Absolute(color) => *color,
            Self::Expression(source, lengths, dark) =>
                CssColor::parse_contextual(source, *dark, current, *lengths).map_or(current, |v| v.0),
            _ => current,
        }
    }
}

pub(crate) fn line_ink_index(name: &str) -> Option<usize> {
    match name { "caret-color" => Some(0), "column-rule-color" => Some(1), _ => None }
}

fn initial_line_ink(index: usize) -> LineInk {
    if index == 0 { LineInk::Auto } else { LineInk::Current }
}

pub(crate) fn specified_line_ink(style: &crate::LayoutStyle, index: usize) -> LineInk {
    style.line_inks.as_ref().map(|v| v[index].clone()).unwrap_or_else(||
        if index == 0 { LineInk::Inherit } else { LineInk::Current })
}

/// The value after inheritance, where an absent field is the initial value.
pub(crate) fn computed_line_ink(style: &crate::LayoutStyle, index: usize) -> LineInk {
    style.line_inks.as_ref().map_or_else(|| initial_line_ink(index), |v| v[index].clone())
}

/// Replaces `inherit` in a specified ink with the parent's computed ink, or the initial value at the root.
pub(crate) fn inherit_specified_line_ink(ink: LineInk, parent: Option<&crate::LayoutStyle>, index: usize) -> LineInk {
    match ink {
        LineInk::Inherit => parent.map_or_else(|| initial_line_ink(index), |parent| computed_line_ink(parent, index)),
        ink => ink,
    }
}

pub(crate) fn store_line_ink(style: &mut crate::LayoutStyle, index: usize, ink: LineInk) {
    let fields = style.line_inks.get_or_insert_with(|| [LineInk::Inherit, LineInk::Current].into());
    Arc::make_mut(fields)[index] = ink;
}

pub(crate) type LineInks = Option<Arc<[LineInk; 2]>>;

pub(crate) fn parse_line_ink(index: usize, value: &str, dark: bool) -> Option<LineInk> {
    let caret = index == 0;
    Some(match value.to_ascii_lowercase().as_str() {
        "inherit" => LineInk::Inherit,
        "unset" | "revert" | "revert-layer" if caret => LineInk::Inherit,
        "auto" | "initial" if caret => LineInk::Auto,
        "unset" | "revert" | "revert-layer" | "revert-rule" | "initial" | "currentcolor" => LineInk::Current,
        _ => match CssColor::parse_declaration(value, dark, BLACK) {
            Some((_, true)) => LineInk::Expression(value.into(), ColorLengths::default(), dark),
            Some((c, false)) => LineInk::Absolute(c),
            None => return None,
        },
    })
}

pub(crate) fn set_line_ink(style: &mut crate::LayoutStyle, name: &str, value: &str) {
    if let Some(index) = line_ink_index(name) {
        if let Some(ink) = parse_line_ink(index, value, style.color_scheme_dark) { store_line_ink(style, index, ink); }
    }
}

pub(crate) fn inherit_line_inks(style: &mut crate::LayoutStyle, parent: &LineInks, lengths: ColorLengths) {
    if parent.is_none() && style.line_inks.is_none() { return; }
    let mut inks = style.line_inks.as_deref().cloned().unwrap_or([LineInk::Inherit, LineInk::Current]);
    for (i, ink) in inks.iter_mut().enumerate() {
        let initial = initial_line_ink(i);
        ink.resolve(parent.as_ref().map_or(&initial, |v| &v[i]), style.color.unwrap_or(BLACK), lengths, style.color_scheme_dark);
    }
    if inks == [initial_line_ink(0), initial_line_ink(1)] { style.line_inks = None; }
    else if style.line_inks.as_deref() != Some(&inks) { style.line_inks = Some(inks.into()); }
}

pub(crate) fn line_ink(style: &crate::LayoutStyle, index: usize) -> CssColor {
    let current = style.color.unwrap_or(BLACK);
    style.line_inks.as_ref().map_or(current, |v| v[index].color(current))
}
