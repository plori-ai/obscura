use super::{contextual_border_width, for_each_border_cascade_side, physical_border_cascade_side,
    resolve_contextual_length, split_ws_paren, strict_border_length, Side};
use crate::LayoutStyle;
use std::sync::Arc;

pub(crate) fn width<'a>(style: &'a LayoutStyle, name: &str) -> Option<&'a str> {
    let side = match name {
        "border-top-width" => Side::Top, "border-right-width" => Side::Right,
        "border-bottom-width" => Side::Bottom, "border-left-width" => Side::Left,
        _ => return None,
    };
    let direction = style.direction.unwrap_or_default();
    for op in style.border_cascade_ops.iter().rev().filter(|op| op.width.is_some() || op.width_expression.is_some()) {
        let mut applies = false;
        for_each_border_cascade_side(op.side, super::physical_sides_for_flow(style.writing_mode.unwrap_or_default(), direction), |candidate| {
            applies |= physical_border_cascade_side(candidate) == physical_border_cascade_side(side);
        });
        if applies { return op.width_expression.as_deref().filter(|text| *text != "inherit"); }
    }
    None
}

const SPACING: [&str; 2] = ["border-spacing-x", "border-spacing-y"];

pub(crate) fn spacing(style: &LayoutStyle, axis: usize) -> Option<&str> {
    style.longhands.as_ref()?.get(SPACING[axis]).map(String::as_str)
}

pub(crate) fn set_spacing(style: &mut LayoutStyle, axis: usize, value: &str, nominal: f32) {
    let pair = style.border_spacing.get_or_insert((0., 0.));
    if axis == 0 { pair.0 = nominal; } else { pair.1 = nominal; }
    if contextual_border_width(value) {
        Arc::make_mut(style.longhands.get_or_insert_with(Default::default)).insert(SPACING[axis], value.into());
    } else if spacing(style, axis).is_some() {
        Arc::make_mut(style.longhands.as_mut().unwrap()).remove(SPACING[axis]);
    }
}

pub(super) fn apply_spacing(style: &mut LayoutStyle, text: &str) {
    let parts = split_ws_paren(text);
    if let [first, rest @ ..] = parts.as_slice() {
        if rest.len() > 1 { return; }
        let second = rest.first().unwrap_or(first);
        if let (Some(x), Some(y)) = (strict_border_length(first), strict_border_length(second)) {
            if x >= 0. && y >= 0. {
                set_spacing(style, 0, first, x);
                set_spacing(style, 1, second, y);
            }
        }
    }
}

pub(crate) fn resolve_spacing(style: &mut LayoutStyle, em: f32, rem: f32, vw: f32, vh: f32) {
    let px = |text: &str| resolve_contextual_length(text, em, rem, vw, vh, 0.).map(|n| n.max(0.));
    if style.longhands.is_some() && style.border_spacing.is_some() {
        for axis in 0..2 {
            if let Some(n) = spacing(style, axis).and_then(px) {
                let pair = style.border_spacing.as_mut().unwrap();
                if axis == 0 { pair.0 = n; } else { pair.1 = n; }
            }
        }
    }
}
