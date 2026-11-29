use super::{angle_degrees, split_ws_paren};

pub(crate) const Z: [f32; 3] = [0., 0., 1.];

pub(super) struct Rotation<'a> {
    pub axis: [f32; 3],
    pub degrees: f32,
    angle: &'a str,
}

pub(super) enum Axis<'a> {
    Named([f32; 3]),
    Vector([&'a str; 3]),
}

pub(super) fn parts<'a>(value: &'a str, angle: impl Fn(&str) -> bool) -> Option<(Axis<'a>, &'a str)> {
    let words = split_ws_paren(value);
    let (&first, rest) = words.split_first()?;
    let (angle, axis) = if angle(first) { (first, rest) } else {
        let (&last, rest) = words.split_last()?;
        if !angle(last) { return None; }
        (last, rest)
    };
    let axis = match axis {
        [] => Axis::Named(Z),
        [k] if k.eq_ignore_ascii_case("x") => Axis::Named([1., 0., 0.]),
        [k] if k.eq_ignore_ascii_case("y") => Axis::Named([0., 1., 0.]),
        [k] if k.eq_ignore_ascii_case("z") => Axis::Named(Z),
        [x, y, z] => Axis::Vector([x, y, z]),
        _ => return None,
    };
    Some((axis, angle))
}

impl<'a> Rotation<'a> {
    pub(super) fn parse(value: &'a str) -> Option<Self> {
        let (axis, text) = parts(value, |s| s.parse::<f32>().is_err() && angle_degrees(s).is_some())?;
        let degrees = angle_degrees(text)?;
        let number = |s: &str| s.parse::<f32>().ok().filter(|v| v.is_finite());
        let axis = match axis {
            Axis::Named(axis) => axis,
            Axis::Vector([x, y, z]) => [number(x)?, number(y)?, number(z)?],
        };
        Some(Self { axis, degrees, angle: text })
    }

    pub(super) fn specified(&self) -> String {
        axis_angle_css(self.axis, self.angle)
    }
}

pub(crate) fn axis_angle_css(axis: [f32; 3], angle: &str) -> String {
    let [x, y, z] = axis;
    let (prefix, direction) = if x != 0. && y == 0. && z == 0. { ("x ", x) }
        else if y != 0. && x == 0. && z == 0. { ("y ", y) }
        else if z != 0. && x == 0. && y == 0. { ("", z) }
        else {
            let [x, y, z] = axis.map(|n| super::math::numeric_text(n.into()));
            return format!("{x} {y} {z} {angle}");
        };
    if direction >= 0. { return format!("{prefix}{angle}"); }
    if let Some(positive) = angle.strip_prefix('-') { return format!("{prefix}{positive}"); }
    if angle.contains('(') { return format!("{prefix}calc(-1 * {angle})"); }
    format!("{prefix}-{}", angle.trim_start_matches('+'))
}
