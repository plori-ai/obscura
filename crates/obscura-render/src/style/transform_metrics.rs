use crate::{Dimension, LayoutStyle, TransformLength};
use crate::inline::TextEngine;

#[derive(Clone, Copy, Default)]
struct Needs {
    local: [bool; 3],
    root: [bool; 3],
}

impl Needs {
    fn add(&mut self, unit: &str) {
        for (i, (local, root)) in [("ch", "rch"), ("ex", "rex"), ("lh", "rlh")].into_iter().enumerate() {
            self.local[i] |= unit.eq_ignore_ascii_case(local);
            self.root[i] |= unit.eq_ignore_ascii_case(root);
        }
    }
}

pub(super) fn uses_font_metrics(name: &str, value: &str) -> bool {
    matches!(name, "transform" | "translate" | "perspective" | "transform-origin" | "perspective-origin")
        && (value.contains('\\') || value.split(|c: char| !c.is_ascii_alphabetic()).any(|unit| {
            ["ch", "ex", "lh", "rch", "rex", "rlh"].iter().any(|suffix| unit.eq_ignore_ascii_case(suffix))
        }))
}

fn visit(style: &mut LayoutStyle, mut f: impl FnMut(&mut TransformLength)) {
    super::transform_inheritance::map_lengths(&mut style.transform_ops, &mut f);
    for length in style.perspective.iter_mut().chain(style.transform_origin_z.iter_mut())
        .chain(style.individual_translate_z.as_deref_mut()) {
        f(length);
    }
    if let Some(axes) = style.perspective_origin.as_deref_mut() {
        for length in axes { f(length); }
    }
    let mut axis = |value: &mut Dimension, expression: &mut Option<String>| {
        let mut length = TransformLength { value: *value, expression: expression.take() };
        f(&mut length);
        *value = length.value;
        *expression = length.expression;
    };
    if let Some((x, y)) = &mut style.individual_translate {
        let [ex, ey] = &mut style.individual_translate_expressions;
        axis(x, ex);
        axis(y, ey);
    }
    if let Some((x, y)) = &mut style.transform_origin {
        let mut empty = [None, None];
        let [ex, ey] = style.transform_origin_expressions.as_deref_mut().unwrap_or(&mut empty);
        axis(x, ex);
        axis(y, ey);
    }
}

fn needs(style: &mut LayoutStyle) -> Needs {
    let mut needs = Needs::default();
    if style.transform_ops.is_empty() && style.perspective.is_none() && style.perspective_origin.is_none()
        && style.individual_translate.is_none() && style.transform_origin.is_none() {
        return needs;
    }
    visit(style, |length| {
        needs.local[0] |= matches!(length.value, Dimension::Ch(_));
        needs.local[1] |= matches!(length.value, Dimension::Ex(_));
        if let Some(value) = &length.expression {
            for unit in value.split(|c: char| !c.is_ascii_alphabetic()) { needs.add(unit); }
        }
    });
    needs
}

pub(crate) fn root_needs(style: &mut LayoutStyle) -> [bool; 3] {
    let mut result = needs(style).root;
    let pseudos = [
        &mut style.before_pseudo, &mut style.after_pseudo,
        &mut style.first_line_style, &mut style.first_letter_style,
    ];
    for pseudo in pseudos.into_iter().filter_map(Option::as_deref_mut) {
        for (flag, needed) in result.iter_mut().zip(needs(pseudo).root) { *flag |= needed; }
    }
    result
}

pub(crate) fn measure(engine: &TextEngine, style: &LayoutStyle, [ch, ex, line]: [bool; 3]) -> [f32; 3] {
    [
        if ch { engine.zero_advance(style) } else { 0. },
        if ex { engine.x_height(style) } else { 0. },
        if line { engine.selected_line_height(style) } else { 0. },
    ]
}

pub(crate) fn resolve(style: &mut LayoutStyle, engine: &TextEngine, root: Option<[f32; 3]>) {
    let needs = needs(style);
    if !needs.local.contains(&true) && !needs.root.contains(&true) { return; }
    let local = measure(engine, style, std::array::from_fn(|i| needs.local[i] || root.is_none() && needs.root[i]));
    let root = root.unwrap_or(local);
    visit(style, |length| {
        if let Some(value) = &length.expression {
            if let Some(computed) = super::math::font_relative_coordinate(value, local, root)
                .and_then(|css| super::parse_transform_length(&css)) {
                *length = computed;
            }
        } else {
            match length.value {
                Dimension::Ch(n) => length.value = Dimension::Px(n * local[0]),
                Dimension::Ex(n) => length.value = Dimension::Px(n * local[1]),
                _ => {}
            }
        }
    });
}
