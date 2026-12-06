use super::math::{Calculation, Grammar};
use crate::{TransformAxis, TransformLength, TransformOp};

#[derive(Clone, Copy)]
enum LengthType { Offset, Depth, Perspective }

pub fn dom_matrix(transform: &str) -> Option<(obscura_dom::matrix::Transform, bool)> {
    use obscura_dom::matrix::Step;
    obscura_dom::matrix::parse_css(transform, super::math::absolute_number, |name, args| {
        let op = function(name, args, |text, kind| {
            if matches!(kind, LengthType::Perspective) && text.eq_ignore_ascii_case("none") { return Some(f64::INFINITY); }
            if text.parse::<f64>() == Ok(0.) { return Some(0.); }
            let length = Calculation::parse(text, Grammar::Length)?;
            if matches!(kind, LengthType::Perspective) && !length.nonnegative() { return None; }
            length.absolute()
        }, |n| n)?;
        let planar = match &op {
            TransformOp::TranslateAxis(axis, _) | TransformOp::ScaleAxis(axis, _) => *axis != TransformAxis::Z,
            TransformOp::RotateAxis(..) | TransformOp::Translate3d(_) | TransformOp::Scale3d(_)
                | TransformOp::Rotate3d(..) | TransformOp::Perspective(_) => false,
            _ => true,
        };
        let narrow = |values: [f64; 3]| values.map(|v| v as f32);
        let step = match op {
            TransformOp::TranslateAxis(axis, v) => Step::Translate(narrow(axis.components(v, 0.))),
            TransformOp::Translate(x, y) => Step::Translate(narrow([x, y, 0.])),
            TransformOp::Translate3d(v) => Step::Translate(narrow(v)),
            TransformOp::ScaleAxis(axis, v) => Step::Scale(narrow(axis.components(v, 1.))),
            TransformOp::Scale(x, y) => Step::Scale(narrow([x, y, 1.])),
            TransformOp::Scale3d(v) => Step::Scale(narrow(v)),
            TransformOp::Rotate(a) => Step::RotateZ(a),
            TransformOp::RotateAxis(axis, a) => Step::Rotate(axis.components(1., 0.), a),
            TransformOp::Rotate3d(axis, a) => Step::Rotate(narrow(axis).map(f64::from), a),
            TransformOp::Skew(x, y) => Step::Skew(x, y),
            TransformOp::SkewX(x) => Step::Skew(x, 0.),
            TransformOp::SkewY(y) => Step::Skew(0., y),
            TransformOp::Perspective(d) => Step::Perspective(if d.is_finite() { d.max(1.) } else { 0. }),
            _ => return None,
        };
        Some((step, planar))
    })
}

pub(super) fn retained(name: &str, args: &str) -> Option<TransformOp> {
    function(name, args, |text, kind| match kind {
        LengthType::Offset => super::parse_transform_length(text),
        LengthType::Depth => super::parse_transform_z_length(text),
        LengthType::Perspective if text.eq_ignore_ascii_case("none") => Some(TransformLength::px(f32::INFINITY)),
        LengthType::Perspective => super::parse_perspective(text),
    }, |n| n as f32)
}

fn function<L, N: Copy>(name: &str, args: &str, length: impl Fn(&str, LengthType) -> Option<L>,
    scalar: impl Fn(f64) -> N) -> Option<TransformOp<L, N>> {
    use TransformOp::*;
    let args = super::split_top_level(args, ',');
    let args = args.iter().map(|text| text.trim()).collect::<Vec<_>>();
    let offset = |text| length(text, LengthType::Offset);
    let depth = |text| length(text, LengthType::Depth);
    let angle = super::math::transform_degrees;
    let number = |text| super::math::absolute_number(text).map(&scalar);
    let scale = |text| Some(scalar(Calculation::parse(text, Grammar::NumberPercent)?.absolute()?));
    let axis = || match name.as_bytes().last()? {
        b'x' => Some(TransformAxis::X), b'y' => Some(TransformAxis::Y), b'z' => Some(TransformAxis::Z), _ => None,
    };
    Some(match (name, args.as_slice()) {
        ("translate", [x]) => Translate(offset(x)?, offset("0px")?),
        ("translate", [x,y]) => Translate(offset(x)?, offset(y)?),
        ("translatex" | "translatey", [v]) => TranslateAxis(axis()?, offset(v)?),
        ("translatez", [v]) => TranslateAxis(TransformAxis::Z, depth(v)?),
        ("translate3d", [x,y,z]) => Translate3d([offset(x)?, offset(y)?, depth(z)?]),
        ("perspective", [v]) => Perspective(length(v, LengthType::Perspective)?),
        ("scale", [v]) => { let v = scale(v)?; Scale(v, v) }
        ("scale", [x,y]) => Scale(scale(x)?, scale(y)?),
        ("scalex" | "scaley" | "scalez", [v]) => ScaleAxis(axis()?, scale(v)?),
        ("scale3d", [x,y,z]) => Scale3d([scale(x)?, scale(y)?, scale(z)?]),
        ("rotate", [v]) => Rotate(scalar(angle(v)?)),
        ("rotatex" | "rotatey" | "rotatez", [v]) => RotateAxis(axis()?, scalar(angle(v)?)),
        ("rotate3d", [x,y,z,v]) => Rotate3d([number(x)?, number(y)?, number(z)?], scalar(angle(v)?)),
        ("skew", [x]) => Skew(angle(x)?, 0.),
        ("skew", [x,y]) => Skew(angle(x)?, angle(y)?),
        ("skewx", [x]) => SkewX(angle(x)?),
        ("skewy", [y]) => SkewY(angle(y)?),
        _ => return None,
    })
}
