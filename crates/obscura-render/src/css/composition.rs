use super::{dimension_to_css, interpolate_dimension, AnimatedLength, AnimationValue as Value};
use crate::{Dimension, FilterOperation as Filter, LayoutStyle, TextShadow};

pub(super) mod decoration;
pub(super) mod shadow;
pub(super) mod custom;
mod transform;

pub(super) const DISCRETE: &[&str] = &[
    "align-content", "align-items", "align-self", "appearance", "backface-visibility",
    "background-attachment", "background-blend-mode", "background-clip",
    "background-origin", "background-repeat", "border-collapse", "border-top-style",
    "border-right-style", "border-bottom-style", "border-left-style", "box-sizing", "caption-side",
    "clear", "counter-increment", "counter-reset", "counter-set", "cursor", "empty-cells", "flex-direction", "flex-flow", "flex-wrap", "float", "font-family",
    "font-feature-settings", "font-kerning", "font-style", "font-variant-caps", "grid-area",
    "grid-auto-columns", "grid-auto-rows", "grid-auto-flow", "grid-template", "grid-column", "grid-column-end", "grid-column-start", "grid-row",
    "grid-row-end", "grid-row-start", "grid-template-areas", "hyphens", "justify-content",
    "isolation", "justify-items", "justify-self", "list-style-position", "list-style-type", "mix-blend-mode",
    "object-fit", "overflow-x", "overflow-y", "pointer-events", "position", "table-layout",
    "text-align", "text-overflow", "text-transform", "transform-box", "transform-style", "white-space", "word-break",
];

pub(super) const SCALARS: &[&str] = &[
    "flex-grow", "flex-shrink", "font-size", "z-index",
    "outline-offset", "outline-width", "border-left-width", "border-right-width", "border-top-width", "border-bottom-width",
];

pub(super) fn scalar(style: &LayoutStyle, name: &str) -> Option<f32> {
    Some(match name {
        "flex-grow" => style.flex_grow.unwrap_or(0.0), "flex-shrink" => style.flex_shrink.unwrap_or(1.0),
        "font-size" => style.font_size.unwrap_or(16.0), "z-index" => style.z_index? as f32,
        "outline-offset" => style.outline.offset, "outline-width" => style.outline.specified_width,
        "border-left-width" => style.border_model.specified_widths.left,
        "border-right-width" => style.border_model.specified_widths.right,
        "border-top-width" => style.border_model.specified_widths.top,
        "border-bottom-width" => style.border_model.specified_widths.bottom,
        _ => return None,
    })
}

pub(super) fn set_scalar(style: &mut LayoutStyle, name: &str, value: f32) {
    match name {
        "flex-grow" => style.flex_grow = Some(value.max(0.0)), "flex-shrink" => style.flex_shrink = Some(value.max(0.0)),
        "font-size" => style.font_size = Some(value.max(0.0)), "z-index" => style.z_index = Some(value.round() as i32),
        "outline-offset" => style.outline.offset = value,
        "outline-width" => style.outline.specified_width = value.max(0.),
        _ => crate::style::apply_animation_property_value(style,name,&format!("{}px",value.max(0.0))),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Composite {
    #[default]
    Replace,
    Add,
    Accumulate,
}

impl Composite {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "add" => Some(Self::Add),
            "accumulate" => Some(Self::Accumulate),
            "replace" => Some(Self::Replace),
            _ => None,
        }
    }
}

pub(super) fn mix_svg_length(a: crate::svg_style::GeometryLength, b: crate::svg_style::GeometryLength, position: f32) -> Value {
    Value::SvgLength(a.mix(b, position))
}

fn add_shadow(a: TextShadow, b: TextShadow) -> Option<TextShadow> {
    Some(TextShadow {
        offset_x: sum_dimension(a.offset_x, b.offset_x)?,
        offset_y: sum_dimension(a.offset_y, b.offset_y)?,
        blur: sum_dimension(a.blur, b.blur)?,
        color: Some(a.color?.add(b.color?)),
    })
}

pub(super) fn svg_value(style: &LayoutStyle, name: &str) -> Option<Value> {
    let prop = crate::svg_style::property(name)?;
    let raw = style.svg_paint.as_ref().and_then(|m| m.get(name)).map_or(prop.initial, String::as_str);
    Some(match name {
        "stroke-dasharray" if raw != "none" => Value::Decoration("stroke-dasharray", decoration::Value::Css(raw.into())),
        "baseline-shift" | "stroke-dashoffset" if crate::style::animation_length(raw).is_some() =>
            Value::Length(AnimatedLength::Expression(raw.to_owned())),
        "fill-opacity" | "flood-opacity" | "stop-opacity" | "stroke-opacity" | "stroke-miterlimit" =>
            Value::Number(raw.parse().ok()?),
        "flood-color" | "lighting-color" | "stop-color" => Value::Color(crate::color::CssColor::parse(
            raw, style.color_scheme_dark, style.color.unwrap_or(crate::color::BLACK))?),
        _ => Value::Keyword(Some(raw.to_owned())),
    })
}

pub(super) fn value_css(name: &str, value: Value) -> Option<String> {
    match value {
        Value::Decoration(_, decoration::Value::Css(css)) => Some(css.to_string()),
        Value::Keyword(css) => css,
        Value::SizeKeyword { css, .. } => Some(css),
        Value::Length(length) => length_text(&length),
        Value::Number(n) if matches!(name, "fill-opacity" | "flood-opacity" | "stop-opacity" | "stroke-opacity") => Some(n.clamp(0.0, 1.0).to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Color(color) => Some(color.to_css()),
        Value::CurrentColor => Some("currentcolor".into()),
        _ => None,
    }
}

pub(super) fn mix_axes(a: &[crate::FontVariationSetting], b: &[crate::FontVariationSetting], x: f32, y: f32) -> Option<Value> {
    if a.len() != b.len() || a.iter().zip(b).any(|(l,r)| l.tag != r.tag) { return None; }
    Some(Value::FontAxes(a.iter().zip(b).map(|(l,r)| crate::FontVariationSetting {
        tag: l.tag, value: l.value*x + r.value*y,
    }).collect()))
}

pub(super) fn compose(base: &Value, effect: Value, mode: Composite) -> Value {
    if mode == Composite::Replace { return effect; }
    if let Some(value) = super::size_interpolation::combine_keywords(base, 1., &effect, 1.) {
        return value;
    }
    match (base, &effect) {
        (Value::RegisteredList(a), Value::RegisteredList(b)) if a.compatible(b) =>
            Value::RegisteredList(a.combine(b, |left, right| compose(left, right.clone(), mode))),
        (Value::FontAxes(a), Value::FontAxes(b)) => mix_axes(a,b,1.,1.).unwrap_or(effect),
        (Value::Decoration(name, a), Value::Decoration(_, b)) =>
            decoration::combine(name, a, b, 1.0, 1.0).map(|v| Value::Decoration(name,v)).unwrap_or(effect),
        (Value::AspectRatio(_), Value::AspectRatio(_)) => base.clone(),
        (Value::SvgLength(a), Value::SvgLength(b)) => Value::SvgLength(a.add(*b)),
        (Value::Number(a), Value::Number(b)) => Value::Number(a + b),
        (Value::Count(Some(a)),Value::Count(Some(b))) => Value::Count(Some(a.saturating_add(*b))),
        (Value::LineInk(a), Value::LineInk(b)) => Value::LineInk(a.combine(b, crate::color::InkOperation::Add)),
        (Value::Color(a), Value::Color(b)) => Value::Color(a.add(*b)),
        (Value::Rotate(a), Value::Rotate(b)) => Value::Rotate(super::transform_interpolation::add_rotation(*a, *b)),
        (Value::Scale(a), Value::Scale(b)) if mode == Composite::Add =>
            Value::Scale(scale(*a, *b, |x, y| x * y)),
        (Value::Scale(a), Value::Scale(b)) => Value::Scale(scale(*a, *b, |x, y| x + y - 1.)),
        (Value::Translate(a), Value::Translate(b)) => Value::Translate(translation(a, b, |x, y| add_length(x, y, 1.))),
        (Value::Length(a), Value::Length(b)) => {
            if let (AnimatedLength::Dimension(a), AnimatedLength::Dimension(b)) = (a, b) {
                if let Some(sum) = sum_dimension(*a, *b) {
                    return Value::Length(AnimatedLength::Dimension(sum));
                }
            }
            match (length_text(a), length_text(b)) {
                (Some(a), Some(b)) => match crate::style::math::combine_intrinsic(&a, 1., &b, 1.) {
                    Some(Some(css)) => Value::Length(AnimatedLength::Expression(css)),
                    Some(None) => effect,
                    None => Value::Length(AnimatedLength::Expression(format!("calc({a} + {b})"))),
                },
                _ => effect,
            }
        }
        (Value::Filters(a), Value::Filters(b)) => {
            if mode == Composite::Add { return Value::Filters([a.as_slice(), b].concat()); }
            let Some(mut list) = a.iter().zip(b).map(|(x, y)| accumulate_filter(x.clone(), y.clone()))
                .collect::<Option<Vec<_>>>() else { return effect; };
            let n = list.len();
            list.extend_from_slice(&a[n..]);
            list.extend_from_slice(&b[n..]);
            Value::Filters(list)
        }
        (Value::TextShadows(a), Value::TextShadows(b)) if mode == Composite::Accumulate => {
            (0..a.len().max(b.len())).map(|i| match (a.get(i), b.get(i)) {
                (Some(&x), Some(&y)) => add_shadow(x, y),
                (x, y) => x.or(y).copied(),
            }).collect::<Option<Vec<_>>>().map(Value::TextShadows).unwrap_or(effect)
        }
        (Value::Transform(a), Value::Transform(b)) if mode == Composite::Accumulate => Value::Transform(transform::accumulate(a, b, 1.)),
        (Value::Transform(a), Value::Transform(b)) => Value::Transform([a.as_slice(), b].concat()),
        (Value::BoxShadows(a), Value::BoxShadows(b)) if mode == Composite::Add =>
            Value::BoxShadows([a.as_slice(), b].concat()),
        (Value::BoxShadows(a), Value::BoxShadows(b)) =>
            shadow::combine(a, b, 1., true).map(Value::BoxShadows).unwrap_or(effect),
        (Value::TextShadows(a), Value::TextShadows(b)) => Value::TextShadows([a.as_slice(), b].concat()),
        _ => effect,
    }
}

pub(super) fn accumulate_iterations(value: &mut Value, last: &Value, n: f32) {
    match (value,last) {
        (Value::RegisteredList(a), Value::RegisteredList(b)) if a.compatible(b) => {
            for (current, last) in a.items.iter_mut().zip(&b.items) { accumulate_iterations(current, last, n); }
        }
        (Value::Decoration(name, a), Value::Decoration(_, b)) => {
            if let Some(sum) = decoration::combine(name, a, b, 1.0, n) { *a = sum; }
        }
        (Value::SvgLength(a), Value::SvgLength(b)) => *a = a.add(crate::svg_style::GeometryLength::default().mix(*b, n)),
        (Value::BoxShadows(a), Value::BoxShadows(b)) => {
            if let Some(sum) = shadow::combine(a, b, n, true) { *a = sum; }
        }
        (Value::Number(a),Value::Number(b)) => *a += b*n,
        (Value::Transform(a), Value::Transform(b)) => *a = transform::accumulate(a, b, n),
        (Value::Rotate(a),Value::Rotate(b)) => *a = super::transform_interpolation::add_rotation(*a, b.map(|(axis, angle)| (axis, angle * n))),
        (Value::Scale(a), Value::Scale(b)) => *a = scale(*a, *b, |x, y| x + (y - 1.) * n),
        (Value::Translate(a), Value::Translate(b)) => *a = translation(a, b, |x, y| add_length(x, y, n)),
        (Value::Length(a),Value::Length(b)) => {
            if let (AnimatedLength::Dimension(Dimension::Px(x)),AnimatedLength::Dimension(Dimension::Px(y))) = (&mut *a,b) {
                *x += y*n;
            } else if let (Some(x),Some(y)) = (length_text(a),length_text(b)) {
                let css = crate::style::math::combine_intrinsic(&x, 1., &y, n)
                    .unwrap_or_else(|| Some(format!("calc({x} + {y} * {n})")));
                if let Some(css) = css { *a = AnimatedLength::Expression(css); }
            }
        }
        _ => {}
    }
}

pub(super) fn scale(a: Option<[f32; 3]>, b: Option<[f32; 3]>, combine: impl Fn(f32, f32) -> f32) -> Option<[f32; 3]> {
    a.or(b)?;
    let (a, b) = (a.unwrap_or([1.; 3]), b.unwrap_or([1.; 3]));
    Some(std::array::from_fn(|i| combine(a[i], b[i])))
}

type Translation = [crate::TransformLength; 3];

pub(super) fn translation(a: &Option<Translation>, b: &Option<Translation>,
    combine: impl Fn(&crate::TransformLength, &crate::TransformLength) -> crate::TransformLength) -> Option<Translation> {
    a.as_ref().or(b.as_ref())?;
    let zero = crate::TransformLength::px(0.);
    Some(std::array::from_fn(|i| combine(a.as_ref().map_or(&zero, |a| &a[i]), b.as_ref().map_or(&zero, |b| &b[i]))))
}

pub(super) fn add_length(a: &crate::TransformLength, b: &crate::TransformLength, n: f32) -> crate::TransformLength {
    if a.expression.is_none() && b.expression.is_none() {
        if let (Dimension::Px(x), Dimension::Px(y)) = (a.value, b.value) { return crate::TransformLength::px(x + n * y); }
        if n == 1. {
            if let Some(value) = sum_dimension(a.value, b.value) { return crate::TransformLength { value, expression: None }; }
        }
    }
    let text = |v: &crate::TransformLength| v.expression.clone().unwrap_or_else(|| dimension_to_css(v.value));
    crate::TransformLength { value: Dimension::Px(0.), expression: Some(format!("calc({} + {} * {n})", text(a), text(b))) }
}

pub(super) fn length_text(value: &AnimatedLength) -> Option<String> {
    match value {
        AnimatedLength::Dimension(Dimension::Auto) | AnimatedLength::Auto => None,
        AnimatedLength::Dimension(d) => Some(dimension_to_css(*d)),
        AnimatedLength::Expression(s) => Some(s.clone()),
    }
}

fn sum_dimension(a: Dimension, b: Dimension) -> Option<Dimension> {
    use Dimension::*;
    Some(match (a, b) {
        (Px(a), Px(b)) => Px(a+b), (Percent(a), Percent(b)) => Percent(a+b),
        (Em(a), Em(b)) => Em(a+b), (Rem(a), Rem(b)) => Rem(a+b), (Ex(a), Ex(b)) => Ex(a+b),
        (Vw(a), Vw(b)) => Vw(a+b), (Vh(a), Vh(b)) => Vh(a+b),
        (Vmin(a), Vmin(b)) => Vmin(a+b), (Vmax(a), Vmax(b)) => Vmax(a+b),
        _ => return None,
    })
}

pub(crate) fn filters(style: &LayoutStyle) -> Vec<Filter> {
    if let Some(ops) = &style.filter_color_ops { return ops.to_vec(); }
    style.filter_blur.iter().flat_map(|list| list.iter().copied().map(Filter::Blur)).collect()
}

pub(super) fn set_filters(style: &mut LayoutStyle, ops: Vec<Filter>) {
    let radii: Vec<_> = ops.iter().filter_map(|op|
        if let Filter::Blur(d) = op { Some(*d) } else { None }).collect();
    super::set_animation_containing_block_trigger(style, crate::CB_TRIGGER_FILTER, !ops.is_empty());
    style.filter_color_ops = (radii.len() != ops.len()).then(|| ops.into_boxed_slice());
    style.filter_blur = (!radii.is_empty()).then(|| radii.into_boxed_slice());
}

fn identity_filter(op: Filter) -> Filter {
    match op {
        Filter::Math(expr) => identity_filter(expr.used.clone()),
        Filter::Url(_) => op,
        Filter::Blur(_) => Filter::Blur(Dimension::Px(0.0)),
        Filter::Brightness(_) => Filter::Brightness(1.0),
        Filter::Contrast(_) => Filter::Contrast(1.0),
        Filter::Opacity(_) => Filter::Opacity(1.0),
        Filter::Grayscale(_) => Filter::Grayscale(0.0),
        Filter::Invert(_) => Filter::Invert(0.0),
        Filter::Sepia(_) => Filter::Sepia(0.0),
        Filter::Saturate(_) => Filter::Saturate(1.0),
        Filter::HueRotate(_) => Filter::HueRotate(0.0),
        Filter::DropShadow(_) => Filter::DropShadow(CLEAR_SHADOW),
    }
}

pub(crate) fn accumulate_filter(a: Filter, b: Filter) -> Option<Filter> {
    use Filter::*;
    Some(match (a,b) {
        (a @ Math(_), b) | (a, b @ Math(_)) => return crate::style::filter_math::accumulate(a, b),
        (Blur(a),Blur(b)) => Blur(sum_dimension(a,b)?),
        (DropShadow(a),DropShadow(b)) => DropShadow(TextShadow {
            offset_x: sum_dimension(a.offset_x, b.offset_x)?,
            offset_y: sum_dimension(a.offset_y, b.offset_y)?,
            blur: sum_dimension(a.blur, b.blur)?,
            color: a.color.zip(b.color).map(|(x, y)| x.add(y)),
        }),
        (Brightness(a),Brightness(b)) => Brightness(a + b - 1.),
        (Contrast(a),Contrast(b)) => Contrast(a + b - 1.),
        (Opacity(a),Opacity(b)) => Opacity(a + b - 1.),
        (Grayscale(a),Grayscale(b)) => Grayscale(a + b),
        (Invert(a), Invert(b)) => Invert(a + b),
        (Sepia(a), Sepia(b)) => Sepia(a + b),
        (Saturate(a), Saturate(b)) => Saturate(a + b - 1.),
        (HueRotate(a), HueRotate(b)) => HueRotate(a + b),
        _ => return None,
    })
}

pub(crate) fn mix_filters(a: &[Filter], b: &[Filter], t: f32) -> Option<Vec<Filter>> {
    use Filter::*;
    if a.iter().chain(b).any(|op| matches!(op, Url(_))) { return None; }
    let lerp = |a, b| a + (b-a)*t;
    (0..a.len().max(b.len())).map(|i| {
        let from = a.get(i).cloned().unwrap_or_else(|| identity_filter(b[i].clone()));
        let to = b.get(i).cloned().unwrap_or_else(|| identity_filter(a[i].clone()));
        Some(match (from, to) {
            (a @ Math(_), b) | (a, b @ Math(_)) => crate::style::filter_math::mix(a, b, t)?,
            (Blur(a), Blur(b)) => {
                let radius = interpolate_dimension(a, b, t)?;
                let negative = matches!(radius.resolve(1.0, 1.0, 1.0, 1.0), Dimension::Px(x) if x < 0.0);
                Blur(if negative { Dimension::Px(0.0) } else { radius })
            }
            (Contrast(a), Contrast(b)) => Contrast(lerp(a, b).max(0.0)),
            (Brightness(a), Brightness(b)) => Brightness(lerp(a, b).max(0.0)),
            (Grayscale(a), Grayscale(b)) => Grayscale(lerp(a, b).clamp(0.0, 1.0)),
            (Opacity(a), Opacity(b)) => Opacity(lerp(a, b).clamp(0.0, 1.0)),
            (Invert(a), Invert(b)) => Invert(lerp(a, b).clamp(0.0, 1.0)),
            (Sepia(a), Sepia(b)) => Sepia(lerp(a, b).clamp(0.0, 1.0)),
            (Saturate(a), Saturate(b)) => Saturate(lerp(a, b).max(0.0)),
            (HueRotate(a), HueRotate(b)) => HueRotate(lerp(a, b)),
            (DropShadow(a),DropShadow(b)) => DropShadow(mix_shadow(a,b,t, filter_shadow_color)?),
            _ => return None,
        })
    }).collect()
}

const CLEAR_SHADOW: TextShadow = TextShadow { offset_x: Dimension::Px(0.0), offset_y: Dimension::Px(0.0),
    blur: Dimension::Px(0.0), color: Some(crate::color::CssColor::Rgba([0; 4])) };

fn filter_shadow_color(from: crate::color::CssColor, to: crate::color::CssColor, t: f32) -> crate::color::CssColor {
    use crate::color::{ColorSpace, CssColor, HueDirection};
    if (0.0..=1.0).contains(&t) { return from.interpolate_default(to, t); }
    let legacy = from.is_legacy() && to.is_legacy();
    let space = if legacy { ColorSpace::Srgb } else { ColorSpace::Oklab };
    let CssColor::Space(mut color) = from.interpolate(to, space, HueDirection::Shorter, t) else {
        return from.interpolate_default(to, t);
    };
    let alpha = color.components[3];
    if alpha <= 0.0 { return CssColor::Rgba([0; 4]); }
    if alpha > 1.0 {
        for channel in &mut color.components[..3] { *channel *= alpha; }
        color.components[3] = 1.0;
    }
    if legacy { CssColor::Legacy(color) } else {
        color.components[0] = color.components[0].clamp(0.0, 1.0);
        CssColor::Space(color)
    }
}

fn mix_shadow(a: TextShadow, b: TextShadow, t: f32,
    interpolate_color: fn(crate::color::CssColor, crate::color::CssColor, f32) -> crate::color::CssColor,
) -> Option<TextShadow> {
    Some(TextShadow { offset_x: interpolate_dimension(a.offset_x,b.offset_x,t)?,
        offset_y: interpolate_dimension(a.offset_y,b.offset_y,t)?, blur: interpolate_dimension(a.blur,b.blur,t)?,
        color: match (a.color, b.color) {
            (Some(x),Some(y)) => Some(interpolate_color(x, y, t)),
            _ if t < 0.5 => a.color, _ => b.color,
        } })
}

pub(super) fn mix_text_shadows(a: &[TextShadow], b: &[TextShadow], t: f32) -> Option<Vec<TextShadow>> {
    (0..a.len().max(b.len())).map(|i| mix_shadow(a.get(i).copied().unwrap_or(CLEAR_SHADOW),
        b.get(i).copied().unwrap_or(CLEAR_SHADOW),t, crate::color::CssColor::interpolate_default)).collect()
}
