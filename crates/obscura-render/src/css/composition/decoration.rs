use crate::style::shape::{Outline, Shape};
use crate::style::{
    animation_position, apply_animation_property_value, split_top_level, split_ws_paren,
};
use crate::{LayoutStyle, RadiusValue};
use std::sync::Arc;

pub(in crate::css) const CORNERS: [&str; 4] = [
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-right-radius",
    "border-bottom-left-radius",
];

pub(in crate::css) const PROPERTIES: &[&str] = &[
    "offset-path", "offset-distance", "offset-rotate", "offset-anchor", "offset-position",
    "border-shape", "corner-top-left-shape", "corner-top-right-shape", "corner-bottom-right-shape", "corner-bottom-left-shape",
    "box-decoration-break",
    "background-image",
    "background-size",
    "background-position-x",
    "background-position-y",
    "mask-type",
    "mask-mode",
    "mask-clip",
    "mask-origin",
    "mask-repeat",
    "mask-composite",
    "clip-rule",
    "image-orientation",
    "image-rendering",
    "border-image-repeat",
    "mask-image",
    "mask-size",
    "mask-position",
    "object-position",
    "object-view-box",
    "shape-outside",
    "shape-margin",
    "shape-image-threshold",
    "border-image-source",
    "border-image-slice",
    "border-image-width",
    "border-image-outset",
    CORNERS[0],
    CORNERS[1],
    CORNERS[2],
    CORNERS[3],
    "clip",
    "clip-path",
];

#[derive(Clone, Debug, PartialEq)]
pub(in crate::css) enum Value {
    Css(Arc<str>),
    Shape(Arc<Shape>),
    Layers(Arc<LayerList>),
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::css) struct LayerList {
    source: LayerSource,
    kinds: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq)]
enum LayerSource {
    Items(Vec<String>),
    Mix(Arc<LayerList>, Arc<LayerList>, f32, f32),
}

impl LayerList {
    fn from_value(name: &str, value: &Value) -> Option<Arc<Self>> {
        match value {
            Value::Layers(list) => Some(list.clone()),
            Value::Css(css) => {
                let items: Vec<_> = split_top_level(css, ',').into_iter().map(|s| s.trim().to_owned()).collect();
                if items.is_empty() { return None; }
                let mut kinds = Vec::new();
                if name.ends_with("-size") {
                    for item in &items {
                        kinds.push(match item.as_str() {
                            "cover" => 4,
                            "contain" => 5,
                            value => {
                                let words = split_ws_paren(value);
                                u8::from(words.first() == Some(&"auto")) +
                                    2 * u8::from(words.get(1).is_none_or(|s| *s == "auto"))
                            }
                        });
                    }
                    if kinds.iter().all(|k| *k == kinds[0]) { kinds.truncate(1); }
                }
                Some(Arc::new(Self { source: LayerSource::Items(items), kinds: kinds.into() }))
            }
            Value::Shape(_) => None,
        }
    }

    fn mix(name: &str, a: &Value, b: &Value, x: f32, y: f32) -> Option<Value> {
        if !matches!(name, "background-position-x" | "background-position-y" | "mask-position" | "background-size" | "mask-size") {
            return None;
        }
        let left = Self::from_value(name, a)?;
        let right = Self::from_value(name, b)?;
        // Two periodic sequences agree everywhere if they agree for the sum of their periods.
        if !left.kinds.iter().cycle().zip(right.kinds.iter().cycle())
            .take(left.kinds.len() + right.kinds.len()).all(|(a,b)| a == b) { return None; }
        let kinds = left.kinds.clone();
        Some(Value::Layers(Arc::new(Self { source: LayerSource::Mix(left,right,x,y), kinds })))
    }

    fn at(&self, name: &str, index: usize) -> Option<std::borrow::Cow<'_, str>> {
        match &self.source {
            LayerSource::Items(items) => Some(items[index % items.len()].as_str().into()),
            LayerSource::Mix(left,right,x,y) => {
                layer(name, &left.at(name,index)?, &right.at(name,index)?, *x, *y).map(Into::into)
            }
        }
    }
}

pub(in crate::css) fn read(style: &LayoutStyle, name: &str) -> Value {
    if name.starts_with("corner-") {
        if let Some(css) = crate::style::border_shape::computed_corner(style, name) {
            return Value::Css(css.into());
        }
    }
    if let Some((_, initial)) = crate::style::motion::PROPERTIES.iter().find(|p| p.0 == name) {
        let Some(motion) = &style.motion else { return Value::Css((*initial).into()) };
        if name == "offset-path" {
            if let Some(shape) = motion.shape() { return Value::Shape(shape); }
        }
        return Value::Css(motion.value(name).into());
    }
    if let Some(raw) = style
        .image_longhands
        .as_ref()
        .and_then(|values| values.get(name))
    {
        if name == "shape-outside" {
            if let Some(shape) = Shape::specified_outside(raw) { return Value::Shape(Arc::new(shape)); }
        } else if name == "object-view-box" {
            if let Some(shape) = Shape::specified(raw) { return Value::Shape(Arc::new(shape)); }
        }
        return Value::Css(raw.as_str().into());
    }
    let css = match name {
        "clip-path" => {
            if let Some(shape) = &style.clip_shape {
                return Value::Shape(shape.clone());
            }
            if let Some(reference) = &style.clip_reference {
                return Value::Css(reference.css().into());
            }
            "none"
        }
        "background-image" => style.background_image_css.as_deref().unwrap_or("none"),
        "mask-image" => style.mask_image_css.as_deref().unwrap_or("none"),
        "border-image-source" => style.border_image_css.as_deref().unwrap_or("none"),
        "border-image-slice" => "100%",
        "border-image-width" => "1",
        "border-image-outset" => "0",
        "object-position" => "50% 50%",
        "mask-position" => "0% 0%",
        "background-position-x" | "background-position-y" => "0%",
        "background-size" => style
            .background_size_expression
            .as_deref()
            .unwrap_or("auto"),
        "clip" | "mask-size" => "auto",
        _ => {
            let radii = style.border_model.radii;
            let corner = match name {
                "border-top-left-radius" => radii.top_left,
                "border-top-right-radius" => radii.top_right,
                "border-bottom-right-radius" => radii.bottom_right,
                "border-bottom-left-radius" => radii.bottom_left,
                _ => {
                    return Value::Css(
                        crate::style::decoration::property(name)
                            .map_or("initial", |(_, s)| s)
                            .into(),
                    )
                }
            };
            let text = |v: RadiusValue| crate::style::pixel_percentage_css(Some(v.length),
                (v.percentage != 0.).then_some(v.percentage * 100.), true);
            return Value::Css(format!("{} {}", text(corner.x), text(corner.y)).into());
        }
    };
    Value::Css(css.into())
}

pub(in crate::css) fn apply(style: &mut LayoutStyle, name: &str, value: &Value) {
    match value {
        Value::Shape(shape) => apply_animation_property_value(style, name, &if name == "shape-outside" { shape.outside_css() } else { shape.css() }),
        Value::Css(css) => apply_animation_property_value(style, name, css),
        Value::Layers(list) => {
            let images = if name.starts_with("mask-") { &style.mask_image_css } else { &style.background_image_css };
            let used = crate::style::image_values::layer_count(images.as_deref());
            if let Some(layers) = (0..used).map(|i| list.at(name,i)).collect::<Option<Vec<_>>>() {
                apply_animation_property_value(style,name,&layers.join(", "));
            }
        }
    }
}

fn scalar(value: &str) -> Option<(f32, &str)> {
    let end = value
        .trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%')
        .len();
    let number: f32 = value[..end].parse().ok()?;
    number.is_finite().then_some((number, &value[end..]))
}

fn component(a: &str, b: &str, x: f32, y: f32, nonnegative: bool) -> Option<String> {
    if a == b && x == 1.0 - y {
        return Some(a.to_owned());
    }
    let clamp = |v: f32| if nonnegative { v.max(0.0) } else { v };
    if let (Some((l, u)), Some((r, v))) = (scalar(a), scalar(b)) {
        if u == v {
            return Some(format!("{}{u}", clamp(l * x + r * y)));
        }
        if u == "px" && v == "%" {
            return Some(crate::style::pixel_percentage_css(
                Some(l * x),
                Some(r * y),
                true,
            ));
        }
        if u == "%" && v == "px" {
            return Some(crate::style::pixel_percentage_css(
                Some(r * y),
                Some(l * x),
                true,
            ));
        }
        if u.is_empty() || v.is_empty() {
            return None;
        }
    } else if !a.starts_with("calc(") && scalar(a).is_none()
        || !b.starts_with("calc(") && scalar(b).is_none()
    {
        return (a == b).then(|| a.to_owned());
    }
    Some(format!("calc({a} * {x} + {b} * {y})"))
}

fn expanded<'a>(parts: &[&'a str], count: usize) -> Option<Vec<&'a str>> {
    match count {
        4 => Some(crate::border::expand_sides(parts)?.as_array().to_vec()),
        2 if parts.len() == 1 => Some(vec![parts[0]; 2]),
        _ if parts.len() == count => Some(parts.to_vec()),
        _ => None,
    }
}

fn pair(a: &str, b: &str, x: f32, y: f32, count: usize, clamp: bool) -> Option<Vec<String>> {
    let left = expanded(&split_ws_paren(a), count)?;
    let right = expanded(&split_ws_paren(b), count)?;
    left.into_iter()
        .zip(right)
        .map(|(a, b)| component(a, b, x, y, clamp))
        .collect()
}

fn center(a: &str, b: &str, x: f32, y: f32) -> Option<String> {
    if a.is_empty() && b.is_empty() {
        return Some(String::new());
    }
    let position = |s: &str| {
        animation_position(
            s.strip_prefix("at ")
                .filter(|v| !v.is_empty())
                .unwrap_or("center"),
        )
    };
    let c = pair(&position(a)?, &position(b)?, x, y, 2, false)?;
    Some(format!("at {}", c.join(" ")))
}

fn path(a: &str, b: &str, x: f32, y: f32) -> Option<String> {
    let mut right = b.split_whitespace();
    let mut words = Vec::new();
    let mut op = "";
    let mut arg = 0;
    for left in a.split_whitespace() {
        let r = right.next()?;
        if left.len() == 1 && left.as_bytes()[0].is_ascii_alphabetic() {
            if left != r {
                return None;
            }
            op = left;
            arg = 0;
            words.push(left.to_owned());
        } else {
            words.push(if op.eq_ignore_ascii_case("a") && matches!(arg, 3 | 4) {
                if x > y { left } else { r }.to_owned()
            } else {
                component(left, r, x, y, false)?
            });
            arg += 1;
        }
    }
    right.next().is_none().then(|| words.join(" "))
}

fn inset_offsets(kind: &str, edges: &[String]) -> Option<String> {
    if kind == "inset" { return Some(edges.join(" ")); }
    let [a,b,c,d] = edges else { return None };
    let start = |v: &str| if v == "auto" { "0%".to_owned() } else { v.to_owned() };
    let end = |v: &str| if v == "auto" { Some("0%".to_owned()) } else { component("100%", v, 1., -1., false) };
    let (top, right, bottom, left) = match kind {
        "rect" => (start(a), end(b)?, end(c)?, start(d)),
        "xywh" => (b.clone(), component(&end(a)?, c, 1., -1., false)?, component(&end(b)?, d, 1., -1., false)?, a.clone()),
        _ => return None,
    };
    Some([top, right, bottom, left].join(" "))
}

fn shape(a: &Shape, b: &Shape, x: f32, y: f32) -> Option<Shape> {
    if a.reference != b.reference {
        return None;
    }
    let outline = match (&a.outline, &b.outline) {
        (Outline::Commands(a), Outline::Commands(b)) => Outline::Commands(a.combine(b, x, y, |a,b| component(a,b,x,y,false))?),
        (Outline::Path {data,evenodd}, Outline::Commands(b)) => {
            let a = crate::style::shape_commands::CommandPath::from_svg(data,*evenodd)?;
            Outline::Commands(a.combine(b,x,y,|a,b| component(a,b,x,y,false))?)
        }
        (Outline::Commands(a), Outline::Path {data,evenodd}) => {
            let b = crate::style::shape_commands::CommandPath::from_svg(data,*evenodd)?;
            Outline::Commands(a.combine(&b,x,y,|a,b| component(a,b,x,y,false))?)
        }
        (Outline::Box, Outline::Box) => Outline::Box,
        (
            Outline::Ellipse {
                circle,
                radii,
                center: ac,
            },
            Outline::Ellipse {
                circle: bc,
                radii: br,
                center: bp,
            },
        ) if circle == bc
            && !radii.is_empty()
            && radii.len() == br.len()
            && radii.iter().chain(br).all(|r| !r.ends_with("-side")) =>
        {
            Outline::Ellipse {
                circle: *circle,
                radii: radii
                    .iter()
                    .zip(br)
                    .map(|(a, b)| component(a, b, x, y, true))
                    .collect::<Option<_>>()?,
                center: center(ac, bp, x, y)?,
            }
        }
        (
            Outline::Inset { kind, edges, radii },
            Outline::Inset {
                kind: bk,
                edges: be,
                radii: br,
            },
        ) => {
            let mut corners = Vec::new();
            if !radii.is_empty() || !br.is_empty() {
                for i in 0..2 {
                    let side = |r: &[Vec<String>]| {
                        r.get(i)
                            .or_else(|| r.first())
                            .map(|v| v.join(" "))
                            .unwrap_or_else(|| "0px".into())
                    };
                    corners.push(pair(&side(radii), &side(br), x, y, 4, true)?);
                }
            }
            if kind == "xywh" && bk == kind {
                Outline::Inset { kind: kind.clone(), edges: pair(&edges.join(" "), &be.join(" "), x, y, 4, false)?, radii: corners }
            } else {
                Outline::Inset {
                    kind: "inset".into(),
                    edges: pair(&inset_offsets(kind, edges)?, &inset_offsets(bk, be)?, x, y, 4, false)?,
                    radii: corners,
                }
            }
        }
        (
            Outline::Polygon {
                points,
                evenodd,
                rounding,
            },
            Outline::Polygon {
                points: bp,
                evenodd: be,
                rounding: br,
            },
        ) if evenodd == be && points.len() == bp.len() => Outline::Polygon {
            points: points
                .iter()
                .zip(bp)
                .map(|((ax, ay), (bx, by))| {
                    Some((
                        component(ax, bx, x, y, false)?,
                        component(ay, by, x, y, false)?,
                    ))
                })
                .collect::<Option<_>>()?,
            evenodd: *evenodd,
            rounding: if rounding.is_some() || br.is_some() {
                Some(component(
                    rounding.as_deref().unwrap_or("0px"),
                    br.as_deref().unwrap_or("0px"),
                    x,
                    y,
                    true,
                )?)
            } else {
                None
            },
        },
        (
            Outline::Path { data, evenodd },
            Outline::Path {
                data: bd,
                evenodd: be,
            },
        ) if evenodd == be => Outline::Path {
            data: path(data, bd, x, y)?,
            evenodd: *evenodd,
        },
        _ => return None,
    };
    Some(Shape {
        reference: a.reference.clone(),
        outline,
    })
}

fn layer(name: &str, a: &str, b: &str, x: f32, y: f32) -> Option<String> {
    if matches!(name, "shape-margin" | "shape-image-threshold") { return component(a, b, x, y, true); }
    if name == "offset-path" {
        use crate::style::motion::Ray;
        return Ray::parse(a)?.combine(Ray::parse(b)?, x, y, |a,b| Some(pair(a,b,x,y,2,false)?.join(" ")));
    }
    if matches!(name, "offset-distance" | "stroke-dasharray") { return component(a, b, x, y, name == "stroke-dasharray"); }
    if name == "offset-rotate" {
        use crate::style::motion::Rotation;
        return Rotation::parse(a)?.combine(Rotation::parse(b)?, x, y);
    }
    if matches!(name, "offset-anchor" | "offset-position") && [a,b].iter().any(|s| matches!(*s,"auto" | "normal")) { return None; }
    if matches!(name, "object-position" | "mask-position" | "offset-anchor" | "offset-position") {
        return Some(
            pair(
                &animation_position(a)?,
                &animation_position(b)?,
                x,
                y,
                2,
                false,
            )?
            .join(" "),
        );
    }
    if CORNERS.contains(&name) {
        return Some(pair(a, b, x, y, 2, true)?.join(" "));
    }
    if name.starts_with("background-position-") {
        return component(
            &crate::style::decoration::animation_axis_position(name, a)?,
            &crate::style::decoration::animation_axis_position(name, b)?,
            x,
            y,
            false,
        );
    }
    if name.ends_with("-size") {
        if matches!(a, "contain" | "cover") || matches!(b, "contain" | "cover") {
            return (a == b).then(|| a.to_owned());
        }
        let size = |s: &str| {
            if split_ws_paren(s).len() == 1 {
                format!("{s} auto")
            } else {
                s.into()
            }
        };
        return Some(pair(&size(a), &size(b), x, y, 2, true)?.join(" "));
    }
    if matches!(
        name,
        "border-image-slice" | "border-image-width" | "border-image-outset"
    ) {
        let sides = |s: &str| {
            let mut words = split_ws_paren(s);
            let fill = words.contains(&"fill");
            words.retain(|&s| s != "fill");
            (words.join(" "), fill)
        };
        let (a, af) = sides(a);
        let (b, bf) = sides(b);
        if af != bf {
            return None;
        }
        let mut value = pair(&a, &b, x, y, 4, true)?.join(" ");
        if af {
            value.push_str(" fill");
        }
        return Some(value);
    }
    None
}

pub(in crate::css) fn combine(name: &str, a: &Value, b: &Value, x: f32, y: f32) -> Option<Value> {
    if let (Value::Shape(a), Value::Shape(b)) = (a, b) {
        return shape(a, b, x, y).map(|s| Value::Shape(Arc::new(s)));
    }
    let endpoints = (a, b);
    let (Value::Css(a), Value::Css(b)) = endpoints else {
        return LayerList::mix(name,a,b,x,y);
    };
    if name == "border-shape" {
        use crate::style::border_shape::BorderShape;
        let (a, b) = (BorderShape::specified(a)?, BorderShape::specified(b)?);
        let inner = if a.inner.is_none() && b.inner.is_none() {
            None
        } else {
            Some(shape(a.inner.as_ref().unwrap_or(&a.outer), b.inner.as_ref().unwrap_or(&b.outer), x, y)?)
        };
        let mixed = BorderShape { outer: shape(&a.outer, &b.outer, x, y)?, inner };
        return Some(Value::Css(mixed.css().into()));
    }
    if name.starts_with("corner-") {
        return crate::style::border_shape::mix_corner(a, b, x, y).map(|v| Value::Css(v.into()));
    }
    if name == "background-image" && (x + y - 1.0).abs() < f32::EPSILON {
        let left = split_top_level(a, ',');
        let right = split_top_level(b, ',');
        if left.len() != right.len() { return None; }
        let layers = left.iter().zip(right).map(|(a,b)| {
            let (a,b) = (a.trim(),b.trim());
            if a == b { return Some(a.to_owned()); }
            if !(a.starts_with("url(") && b.starts_with("url(")) { return None; }
            Some(if y <= 0.0 { a.to_owned() } else if y >= 1.0 { b.to_owned() }
                else { format!("-webkit-cross-fade({a}, {b}, {y})") })
        }).collect::<Option<Vec<_>>>()?;
        return Some(Value::Css(layers.join(", ").into()));
    }
    if matches!(
        name,
        "background-image" | "mask-image" | "border-image-source" | "clip-path" | "shape-outside"
    ) {
        return None;
    }
    if name == "clip" {
        let edges = |v: &str| {
            Some(split_top_level(v.strip_prefix("rect(")?.strip_suffix(')')?, ',').join(" "))
        };
        return Some(Value::Css(
            format!(
                "rect({})",
                pair(&edges(a)?, &edges(b)?, x, y, 4, false)?.join(", ")
            )
            .into(),
        ));
    }
    let left = split_top_level(a, ',');
    let right = split_top_level(b, ',');
    if left.is_empty() || right.is_empty() {
        return None;
    }
    let (mut l, mut r) = (left.len(), right.len());
    while r != 0 {
        (l, r) = (r, l % r);
    }
    let count = (left.len() / l).saturating_mul(right.len());
    if count > 256 {
        return LayerList::mix(name,endpoints.0,endpoints.1,x,y);
    }
    let layers = (0..count)
        .map(|i| {
            layer(
                name,
                left[i % left.len()].trim(),
                right[i % right.len()].trim(),
                x,
                y,
            )
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Value::Css(layers.join(", ").into()))
}
