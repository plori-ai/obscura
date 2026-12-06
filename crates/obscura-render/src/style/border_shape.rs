use super::gradient::Context;
use super::shape::{Outline, Shape};
use super::{physical_sides_for_flow, split_ws_paren};
use crate::LayoutStyle;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BorderShape {
    pub outer: Shape,
    pub inner: Option<Shape>,
}

impl BorderShape {
    pub(crate) fn specified(value: &str) -> Option<Self> {
        Some(Self::authored(value, None)?.with_default_boxes())
    }

    fn authored(value: &str, context: Option<Context>) -> Option<Self> {
        let tokens = split_ws_paren(value);
        let mut words = tokens.as_slice();
        let edge = |words: &mut &[&str]| {
            let (token, more) = words.split_first()?;
            let mut shape = Shape::parse(token, context)?;
            if matches!(shape.outline, Outline::Box) {
                return None;
            }
            *words = more;
            shape.reference.clear();
            if let Some((reference, rest)) = more.split_first() {
                if *reference == "half-border-box" || super::shape::shape_box(reference) {
                    shape.reference.push_str(reference);
                    *words = rest;
                }
            }
            Some(shape)
        };
        let outer = edge(&mut words)?;
        let inner = if words.is_empty() {
            None
        } else {
            Some(edge(&mut words)?)
        };
        words.is_empty().then_some(Self { outer, inner })
    }

    fn with_default_boxes(mut self) -> Self {
        if self.outer.reference.is_empty() {
            self.outer.reference = if self.inner.is_some() {
                "border-box"
            } else {
                "half-border-box"
            }
            .into();
        }
        if let Some(inner) = &mut self.inner {
            if inner.reference.is_empty() {
                inner.reference = "padding-box".into();
            }
        }
        self
    }

    pub(super) fn serialize(value: &str, context: Option<Context>) -> Option<String> {
        let shape = Self::authored(value, context)?;
        if context.is_none() {
            let mut value = shape.outer.with_default_box("");
            if let Some(inner) = shape.inner {
                value.push(' ');
                value.push_str(&inner.with_default_box(""));
            }
            return Some(value);
        }
        let mut shape = shape.with_default_boxes();
        if shape.inner.as_ref() == Some(&shape.outer) {
            shape.inner = None;
        }
        Some(shape.css())
    }

    pub(crate) fn css(&self) -> String {
        match &self.inner {
            Some(inner) => format!(
                "{} {}",
                self.outer.with_default_box("border-box"),
                inner.with_default_box("padding-box")
            ),
            None => self.outer.with_default_box("half-border-box"),
        }
    }
}

pub(crate) fn relevant_side(style: &LayoutStyle) -> (f32, [u8; 4]) {
    let [inline_start, inline_end, block_start, block_end] = physical_sides_for_flow(
        style.writing_mode.unwrap_or_default(),
        style.direction.unwrap_or(taffy::Direction::Ltr),
    );
    let widths = [
        style.border.top,
        style.border.right,
        style.border.bottom,
        style.border.left,
    ];
    let colors = style.border_model.colors.as_array();
    let styles = style.border_model.styles.as_array();
    let index = [block_start, inline_start, block_end, inline_end]
        .into_iter()
        .map(|side| side as usize)
        .find(|&i| styles[i] != crate::BorderStyle::None)
        .unwrap_or(block_start as usize);
    (
        widths[index],
        colors[index]
            .or(style.border_color)
            .or(style.color)
            .unwrap_or(crate::color::BLACK)
            .to_rgba8(),
    )
}

pub(crate) const CORNERS: [&str; 4] = [
    "corner-top-left-shape",
    "corner-top-right-shape",
    "corner-bottom-right-shape",
    "corner-bottom-left-shape",
];

fn corner_value(value: &str) -> Option<f32> {
    Some(match value {
        "round" => 1.,
        "bevel" => 0.,
        "scoop" => -1.,
        "squircle" => 2.,
        "square" => f32::INFINITY,
        "notch" => f32::NEG_INFINITY,
        _ => match value
            .strip_prefix("superellipse(")?
            .strip_suffix(')')?
            .trim()
        {
            "infinity" => f32::INFINITY,
            "-infinity" => f32::NEG_INFINITY,
            number => super::math::number(number)?,
        },
    })
}

const LOGICAL_CORNERS: [&str; 4] = [
    "corner-start-start-shape", "corner-start-end-shape", "corner-end-end-shape", "corner-end-start-shape",
];

const PAIRS: [(&str, [&str; 2]); 8] = [
    ("corner-top-shape", [CORNERS[0], CORNERS[1]]),
    ("corner-right-shape", [CORNERS[1], CORNERS[2]]),
    ("corner-bottom-shape", [CORNERS[3], CORNERS[2]]),
    ("corner-left-shape", [CORNERS[0], CORNERS[3]]),
    ("corner-block-start-shape", [LOGICAL_CORNERS[0], LOGICAL_CORNERS[1]]),
    ("corner-block-end-shape", [LOGICAL_CORNERS[3], LOGICAL_CORNERS[2]]),
    ("corner-inline-start-shape", [LOGICAL_CORNERS[0], LOGICAL_CORNERS[3]]),
    ("corner-inline-end-shape", [LOGICAL_CORNERS[1], LOGICAL_CORNERS[2]]),
];

pub(crate) fn corner_longhands(name: &str) -> Option<&'static [&'static str]> {
    if name == "corner-shape" { return Some(&CORNERS); }
    if let Some(key) = CORNERS.iter().chain(&LOGICAL_CORNERS).find(|&&key| key == name) {
        return Some(std::slice::from_ref(key));
    }
    PAIRS.iter().find(|(key, _)| *key == name).map(|(_, pair)| pair.as_slice())
}

fn flow_corners(style: &LayoutStyle) -> [usize; 4] {
    use super::Side::*;
    let [inline_start, inline_end, block_start, block_end] = physical_sides_for_flow(
        style.writing_mode.unwrap_or_default(), style.direction.unwrap_or(taffy::Direction::Ltr),
    );
    let index = |a, b| match (a, b) {
        (Top, Left) | (Left, Top) => 0,
        (Top, Right) | (Right, Top) => 1,
        (Bottom, Right) | (Right, Bottom) => 2,
        _ => 3,
    };
    [index(block_start, inline_start), index(block_start, inline_end),
        index(block_end, inline_end), index(block_end, inline_start)]
}

fn physical_index(key: &str, flow: &[usize; 4]) -> Option<usize> {
    CORNERS.iter().position(|&k| k == key)
        .or_else(|| LOGICAL_CORNERS.iter().position(|&k| k == key).map(|i| flow[i]))
}

pub(crate) fn computed_corner(style: &LayoutStyle, name: &str) -> Option<String> {
    let values = style.corner_shapes.as_deref()?;
    let keys = corner_longhands(name)?;
    let flow = flow_corners(style);
    let mut css = keys.iter().map(|key| Some(corner_css(values[physical_index(key, &flow)?])))
        .collect::<Option<Vec<_>>>()?;
    super::decoration::compress(&mut css);
    Some(css.join(" "))
}

fn exponent(k: f32) -> String {
    if k == f32::INFINITY {
        "infinity".into()
    } else if k == f32::NEG_INFINITY {
        "-infinity".into()
    } else {
        k.to_string()
    }
}

fn corner_css(k: f32) -> String {
    format!("superellipse({})", exponent(k))
}

pub(super) fn serialize_corners(name: &str, value: &str, computed: bool) -> Option<String> {
    let words = split_ws_paren(value);
    if words.is_empty() || words.len() > corner_longhands(name)?.len() {
        return None;
    }
    let mut css = Vec::with_capacity(words.len());
    for word in words {
        let k = corner_value(word)?;
        css.push(if computed {
            corner_css(k)
        } else if let Some(inner) = word.strip_prefix("superellipse(") {
            if super::math::contains_function(inner) {
                format!("superellipse(calc({}))", exponent(k))
            } else {
                corner_css(k)
            }
        } else {
            word.into()
        });
    }
    super::decoration::compress(&mut css);
    Some(css.join(" "))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CornerDeclarations(Vec<(&'static str, Option<f32>)>);

fn write_corners(style: &mut LayoutStyle, values: [f32; 4]) {
    if style.corner_shapes.as_deref().copied().unwrap_or([1.; 4]) != values {
        style.corner_shapes = (values != [1.; 4]).then(|| std::sync::Arc::new(values));
        super::update_background_layer_geometry(style);
    }
}

pub(crate) fn resolve_corners(style: &mut LayoutStyle, parent: Option<[f32; 4]>) {
    let Some(declarations) = &style.corner_declarations else { return };
    let flow = flow_corners(style);
    let inherited = parent.unwrap_or([1.; 4]);
    let mut values = [1.; 4];
    for &(key, value) in &declarations.0 {
        if let Some(i) = physical_index(key, &flow) { values[i] = value.unwrap_or(inherited[i]); }
    }
    write_corners(style, values);
}

pub(super) fn apply_corner(style: &mut LayoutStyle, name: &str, value: &str) {
    let Some(keys) = corner_longhands(name) else { return };
    let values = if value.eq_ignore_ascii_case("inherit") { [None; 4] } else {
        let words = split_ws_paren(value);
        if words.len() > keys.len() { return; }
        let Some(parsed) = words.into_iter().map(corner_value).collect::<Option<Vec<_>>>() else { return };
        let Some(expanded) = crate::border::expand_sides(&parsed) else { return };
        expanded.as_array().map(Some)
    };
    let mut physical = style.corner_shapes.as_deref().copied().unwrap_or([1.; 4]);
    if keys.iter().all(|k| CORNERS.contains(k)) && values[0].is_some() && style.corner_declarations.is_none() {
        for (&key, value) in keys.iter().zip(values) {
            if let (Some(i), Some(v)) = (CORNERS.iter().position(|&k| k == key), value) { physical[i] = v; }
        }
        write_corners(style, physical);
    } else {
        let declarations = style.corner_declarations.get_or_insert_with(|| std::sync::Arc::new(
            CornerDeclarations(CORNERS.into_iter().zip(physical.map(Some)).collect())));
        let pending = &mut std::sync::Arc::make_mut(declarations).0;
        pending.retain(|(key, _)| !keys.contains(key));
        pending.extend(keys.iter().copied().zip(values));
        resolve_corners(style, None);
    }
}

pub(super) fn inherit(style: &mut LayoutStyle, parent: &LayoutStyle) {
    let Some(values) = style.image_longhands.as_deref() else {
        return;
    };
    let shape = values.get("border-shape").is_some_and(|v| v == "inherit");
    if shape {
        style.border_shape = parent.border_shape.clone();
        let values = std::sync::Arc::make_mut(style.image_longhands.as_mut().unwrap());
        if let Some(shape) = &style.border_shape {
            values.insert("border-shape", shape.css());
        } else {
            values.remove("border-shape");
        }
        super::update_background_layer_geometry(style);
    }
}

pub(crate) fn half_corner(k: f64) -> f64 {
    let convex = 0.5_f64.powf((-k.abs()).exp2());
    if k < 0. {
        1. - convex
    } else {
        convex
    }
}

pub(crate) fn mix_corner(a: &str, b: &str, x: f32, y: f32) -> Option<String> {
    let t = (half_corner(f64::from(corner_value(a)?)) * f64::from(x)
        + half_corner(f64::from(corner_value(b)?)) * f64::from(y))
    .clamp(0., 1.);
    let convex = t.max(1. - t);
    let k = if convex == 1. {
        f64::INFINITY
    } else {
        (-1. / convex.log2()).log2()
    };
    Some(corner_css(if t < 0.5 { -k as f32 } else { k as f32 }))
}
