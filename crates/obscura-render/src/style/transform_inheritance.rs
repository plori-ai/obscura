use crate::{Dimension, LayoutStyle, TransformLength, TransformOp};

const PROPERTIES: [(&str, &str); 10] = [
    ("transform", "none"), ("translate", "none"), ("rotate", "none"), ("scale", "none"),
    ("perspective", "none"), ("transform-origin", "50% 50%"), ("perspective-origin", "50% 50%"),
    ("transform-box", "view-box"), ("transform-style", "flat"), ("backface-visibility", "visible"),
];

pub(crate) fn discrete(style: &LayoutStyle, name: &str) -> Option<&'static str> {
    match name {
        "transform-box" => Some(style.transform_box.css()),
        "transform-style" => Some(if style.preserve_3d { "preserve-3d" } else { "flat" }),
        "backface-visibility" => Some(if style.backface_hidden { "hidden" } else { "visible" }),
        _ => None,
    }
}

pub(super) fn initial(name: &str) -> Option<&'static str> {
    PROPERTIES.iter().find(|(key, _)| *key == name).map(|(_, value)| *value)
}

pub(super) fn defer(style: &mut LayoutStyle, name: &str, value: &str) -> bool {
    let inherit = value.eq_ignore_ascii_case("inherit");
    if !inherit && (style.inherited_transforms | style.late_transform_inheritance) == 0 { return false; }
    let Some(index) = PROPERTIES.iter().position(|(key, _)| *key == name) else { return false };
    if inherit { style.inherited_transforms |= 1 << index; }
    else if super::supports_declaration(name, value) {
        style.inherited_transforms &= !(1 << index);
        style.late_transform_inheritance &= !(1 << index);
    }
    inherit
}

pub(super) fn map_lengths(ops: &mut [TransformOp], compute: &mut impl FnMut(&mut TransformLength)) {
    use TransformOp::*;
    for op in ops {
        match op {
            Translate(x, y) => { compute(x); compute(y); }
            Translate3d(axes) => axes.iter_mut().for_each(&mut *compute),
            TranslateAxis(_, length) | Perspective(length) => compute(length),
            InterpolatedMatrix { from, to, .. } => { map_lengths(from, compute); map_lengths(to, compute); }
            AccumulatedMatrix { base, delta, .. } => { map_lengths(base, compute); map_lengths(delta, compute); }
            _ => {}
        }
    }
}

pub(crate) fn resolve(style: &mut LayoutStyle, parent: Option<&LayoutStyle>, root: f32, viewport: (f32, f32)) {
    let bits = std::mem::take(&mut style.inherited_transforms);
    if bits == 0 { return; }
    for (i, (name, _)) in PROPERTIES.iter().enumerate() {
        if matches!(*name, "transform" | "translate" | "perspective" | "transform-origin" | "perspective-origin") {
            style.late_transform_inheritance |= bits & (1 << i);
        }
    }
    resolve_bits(style, parent, root, viewport, bits);
}

pub(crate) fn clear_late(style: &mut LayoutStyle, property: &str) {
    if let Some(i) = PROPERTIES.iter().position(|(name, _)| *name == property) {
        style.late_transform_inheritance &= !(1 << i);
    }
}

pub(crate) fn finish(style: &mut LayoutStyle, parent: &LayoutStyle, root: f32, viewport: (f32,f32)) {
    let bits = std::mem::take(&mut style.late_transform_inheritance);
    resolve_bits(style, Some(parent), root, viewport, bits);
}

fn resolve_bits(style: &mut LayoutStyle, parent: Option<&LayoutStyle>, root: f32, viewport: (f32,f32), bits: u16) {
    for (index, (name, initial)) in PROPERTIES.iter().copied().enumerate() {
        if bits & (1 << index) == 0 { continue; }
        let Some(parent) = parent else {
            super::apply_value(style, name, initial);
            continue;
        };
        let mut compute = |length: &mut TransformLength| {
            if let Some(text) = &length.expression {
                if let Some(value) = super::computed_animation_length(text, parent, root, viewport)
                    .and_then(|s| super::parse_transform_length(&s)) {
                    *length = value;
                }
            } else {
                length.value = length.value.resolve(parent.font_size.unwrap_or(16.), root, viewport.0 / 100., viewport.1 / 100.);
            }
        };
        let trigger = match name {
            "transform" => {
                style.transform_declared = true;
                style.transform_ops.clone_from(&parent.transform_ops);
                map_lengths(&mut style.transform_ops, &mut compute);
                crate::CB_TRIGGER_TRANSFORM
            }
            "translate" => {
                let text = super::cssom::computed_translate(parent, root, viewport);
                super::parse_individual_translate(style, &text);
                crate::CB_TRIGGER_TRANSLATE
            }
            "rotate" => {
                style.individual_rotate = parent.individual_rotate;
                style.individual_rotate_axis = parent.individual_rotate_axis;
                crate::CB_TRIGGER_ROTATE
            }
            "scale" => {
                style.individual_scale = parent.individual_scale;
                style.individual_scale_z = parent.individual_scale_z;
                crate::CB_TRIGGER_SCALE
            }
            "perspective" => {
                style.perspective.clone_from(&parent.perspective);
                if let Some(length) = &mut style.perspective { compute(length); }
                crate::CB_TRIGGER_PERSPECTIVE
            }
            "transform-origin" => {
                let (x, y) = parent.transform_origin.unwrap_or((Dimension::Percent(0.5), Dimension::Percent(0.5)));
                let mut axes = [x, y].map(|value| TransformLength { value, expression: None });
                for (i, length) in axes.iter_mut().enumerate() {
                    length.expression = parent.transform_origin_expressions.as_ref().and_then(|v| v[i].clone());
                    compute(length);
                }
                style.transform_origin = Some((axes[0].value, axes[1].value));
                style.transform_origin_expressions = axes.iter().any(|l| l.expression.is_some())
                    .then(|| Box::new(axes.map(|l| l.expression)));
                style.transform_origin_z.clone_from(&parent.transform_origin_z);
                if let Some(z) = &mut style.transform_origin_z { compute(z); }
                continue;
            }
            "perspective-origin" => {
                style.perspective_origin.clone_from(&parent.perspective_origin);
                if let Some(axes) = &mut style.perspective_origin { axes.iter_mut().for_each(compute); }
                continue;
            }
            "transform-box" => { style.transform_box = parent.transform_box; continue; }
            "transform-style" => { style.preserve_3d = parent.preserve_3d; crate::CB_TRIGGER_PRESERVE_3D }
            "backface-visibility" => { style.backface_hidden = parent.backface_hidden; continue; }
            _ => unreachable!(),
        };
        super::set_containing_block_trigger(style, trigger, parent.containing_block_triggers & trigger != 0);
    }
}
