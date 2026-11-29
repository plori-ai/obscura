use std::ops::{Add, Mul};

use cssparser::{Parser, ParserInput, Token};

pub type CssMatrix = ([f64; 16], bool);

pub fn functions(text: &str) -> Option<Vec<(String, &str)>> {
    let mut source = ParserInput::new(text);
    let mut parser = Parser::new(&mut source);
    let mut list = Vec::new();
    while !parser.is_exhausted() {
        let name = parser.expect_function().ok()?.to_ascii_lowercase();
        let body = parser.parse_nested_block(|p| {
            let start = p.position();
            while p.next().is_ok() {}
            Ok::<_, cssparser::ParseError<'_, ()>>(p.slice_from(start))
        }).ok()?;
        list.push((name, body));
    }
    Some(list)
}

pub fn transform_list<T>(text: &str, calculation: fn(&str) -> Option<f64>,
    matrix: impl Fn(CssMatrix) -> T, other: impl Fn(&str, &str) -> Option<T>) -> Option<Vec<T>> {
    let mut result = Vec::new();
    for (name, args) in functions(text)? {
        let is_2d = match name.as_str() {
            "matrix" => true,
            "matrix3d" => false,
            _ => {
                result.push(other(&name, args)?);
                continue;
            }
        };
        let mut input = ParserInput::new(args);
        let mut parser = Parser::new(&mut input);
        let values = parser.parse_comma_separated(|p| {
            p.skip_whitespace();
            let start = p.position();
            let value = match p.next()? {
                Token::Number { .. } => p.slice_from(start).parse().ok(),
                Token::Function(_) => {
                    p.parse_nested_block(|q| {
                        while q.next().is_ok() {}
                        Ok(())
                    })?;
                    calculation(p.slice_from(start))
                }
                _ => None,
            };
            value.filter(|v: &f64| v.is_finite()).ok_or_else(|| p.new_custom_error::<(), ()>(()))
        }).ok()?;
        let entries = if is_2d {
            let [a,b,c,d,e,f] = values.try_into().ok()?;
            [a,b,0.,0.,c,d,0.,0.,0.,0.,1.,0.,e,f,0.,1.]
        } else { values.try_into().ok()? };
        result.push(matrix((entries, is_2d)));
    }
    (!result.is_empty()).then_some(result)
}

/// Translation and scale arguments are single precision, as in Chromium's `gfx::Transform` API.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Translate([f32; 3]),
    Scale([f32; 3]),
    Rotate([f64; 3], f64),
    RotateZ(f64),
    Skew(f64, f64),
    Perspective(f64),
    Concat([f64; 16]),
}

pub fn parse_css(text: &str, calculation: fn(&str) -> Option<f64>,
    other: impl Fn(&str, &str) -> Option<(Step, bool)>) -> Option<(Transform, bool)> {
    let mut source = ParserInput::new(text);
    let mut parser = Parser::new(&mut source);
    if text.is_empty() || parser.expect_ident_matching("none").is_ok() && parser.is_exhausted() {
        return Some((Transform::IDENTITY, true));
    }
    let steps = transform_list(text, calculation, |(m, planar)| (Step::Concat(m), planar), other)?;
    let mut transform = Transform::IDENTITY;
    for (step, _) in &steps {
        transform.apply(*step);
    }
    Some((transform, steps.iter().all(|(_, planar)| *planar)))
}

/// Multiplies by pi before dividing by 180, as Chromium's `base/numerics/angle_conversions.h`.
pub fn deg_to_rad(degrees: f64) -> f64 {
    degrees * std::f64::consts::PI / 180.
}

pub fn tan_degrees(degrees: f64) -> f64 {
    deg_to_rad(degrees).tan()
}

/// Exact at multiples of 45 degrees and reduced by octant below 9e7 degrees, as Chromium's `ui/gfx/geometry/sin_cos_degrees.h`.
pub fn sin_cos_degrees(degrees: f64) -> (f64, f64) {
    if !(degrees > -9e7 && degrees < 9e7) {
        let radians = deg_to_rad(degrees % 360.);
        return (radians.sin(), radians.cos());
    }
    let eighths = degrees / 45.;
    let mut octant = eighths as i32;
    if f64::from(octant) == eighths {
        let half = std::f64::consts::SQRT_2 / 2.;
        let table = [(0., 1.), (half, half), (1., 0.), (half, -half), (0., -1.), (-half, -half), (-1., 0.), (-half, half)];
        return table[(octant & 7) as usize];
    }
    if degrees < 0. {
        octant -= 1;
    }
    let mut reduced = degrees - f64::from(octant) * 45.;
    if octant & 1 != 0 {
        reduced = 45. - reduced;
    }
    let radians = deg_to_rad(reduced);
    let (mut sin, mut cos) = (radians.sin(), radians.cos());
    if (octant + 1) & 2 != 0 {
        std::mem::swap(&mut sin, &mut cos);
    }
    if octant & 4 != 0 {
        sin = -sin;
    }
    if (octant + 2) & 4 != 0 {
        cos = -cos;
    }
    (sin, cos)
}

/// The two storage forms of Chromium's `ui/gfx/geometry/transform.h`: single-precision axis-aligned 2D, or a full double matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transform {
    Axis { scale: [f32; 2], translation: [f32; 2] },
    Full([f64; 16]),
}

fn column(m: &[f64; 16], i: usize) -> [f64; 4] {
    [m[i * 4], m[i * 4 + 1], m[i * 4 + 2], m[i * 4 + 3]]
}

fn set_column(m: &mut [f64; 16], i: usize, values: [f64; 4]) {
    m[i * 4..i * 4 + 4].copy_from_slice(&values);
}

fn combine(a: [f64; 4], x: f64, b: [f64; 4], y: f64) -> [f64; 4] {
    std::array::from_fn(|i| a[i] * x + b[i] * y)
}

fn is_planar(m: &[f64; 16]) -> bool {
    m[2] == 0. && m[3] == 0. && m[6] == 0. && m[7] == 0. && m[8] == 0. && m[9] == 0.
        && m[10] == 1. && m[11] == 0. && m[14] == 0. && m[15] == 1.
}

impl Transform {
    pub const IDENTITY: Self = Self::Axis { scale: [1.; 2], translation: [0.; 2] };

    pub fn new(values: [f64; 16], axis: bool) -> Self {
        if axis {
            Self::Axis { scale: [values[0] as f32, values[5] as f32], translation: [values[12] as f32, values[13] as f32] }
        } else {
            Self::Full(values)
        }
    }

    pub fn is_axis(&self) -> bool {
        matches!(self, Self::Axis { .. })
    }

    pub fn values(&self) -> [f64; 16] {
        match *self {
            Self::Axis { scale: [sx, sy], translation: [tx, ty] } => {
                let mut m = scale([f64::from(sx), f64::from(sy), 1.]);
                m[12] = f64::from(tx);
                m[13] = f64::from(ty);
                m
            }
            Self::Full(m) => m,
        }
    }

    fn full(&mut self) -> &mut [f64; 16] {
        if self.is_axis() {
            *self = Self::Full(self.values());
        }
        match self {
            Self::Full(m) => m,
            Self::Axis { .. } => unreachable!("converted to the full form above"),
        }
    }

    pub fn apply(&mut self, step: Step) {
        match step {
            Step::Translate([x, y, z]) => self.translate(x, y, z),
            Step::Scale([x, y, z]) => self.scale(x, y, z),
            Step::Rotate(axis, degrees) => self.rotate(axis, degrees),
            Step::RotateZ(degrees) => self.rotate([0., 0., 1.], degrees),
            Step::Skew(x, y) => self.skew(x, y),
            Step::Perspective(depth) => self.perspective(depth),
            Step::Concat(m) => self.concat(&m),
        }
    }

    pub fn translate(&mut self, x: f32, y: f32, z: f32) {
        if let (Self::Axis { scale, translation }, 0.) = (&mut *self, z) {
            translation[0] += scale[0] * x;
            translation[1] += scale[1] * y;
            return;
        }
        let m = self.full();
        let (x, y, z) = (f64::from(x), f64::from(y), f64::from(z));
        let moved = combine(column(m, 0), x, column(m, 1), y);
        let depth = column(m, 2);
        let origin = column(m, 3);
        set_column(m, 3, std::array::from_fn(|i| if z == 0. { moved[i] + origin[i] } else { moved[i] + depth[i] * z + origin[i] }));
    }

    pub fn scale(&mut self, x: f32, y: f32, z: f32) {
        if let (Self::Axis { scale, .. }, 1.) = (&mut *self, z) {
            scale[0] *= x;
            scale[1] *= y;
            return;
        }
        let m = self.full();
        for (i, factor) in [x, y, z].into_iter().enumerate() {
            let scaled = column(m, i).map(|v| v * f64::from(factor));
            set_column(m, i, scaled);
        }
    }

    pub fn rotate(&mut self, [x, y, z]: [f64; 3], degrees: f64) {
        let (s, c) = sin_cos_degrees(degrees);
        if s == 0. && c == 1. {
            return;
        }
        let length = x * x + y * y + z * z;
        if length == 0. {
            return;
        }
        let k = if length == 1. { 1. } else { 1. / length.sqrt() };
        let (x, y, z) = (x * k, y * k, z * k);
        let plane = |m: &mut [f64; 16], a: usize, b: usize, sign: f64| {
            let (ca, cb) = (column(m, a), column(m, b));
            set_column(m, a, combine(ca, c, cb, s * sign));
            set_column(m, b, combine(cb, c, ca, -s * sign));
        };
        if z == 1. {
            return plane(self.full(), 0, 1, 1.);
        }
        if y == 1. {
            return plane(self.full(), 0, 2, -1.);
        }
        if x == 1. {
            return plane(self.full(), 1, 2, 1.);
        }
        let d = 1. - c;
        let (xs, ys, zs, xd, yd, zd) = (x * s, y * s, z * s, x * d, y * d, z * d);
        let (xyd, yzd, zxd) = (x * yd, y * zd, z * xd);
        self.concat(&[x * xd + c, xyd + zs, zxd - ys, 0.,
            xyd - zs, y * yd + c, yzd + xs, 0.,
            zxd + ys, yzd - xs, z * zd + c, 0.,
            0., 0., 0., 1.]);
    }

    pub fn skew(&mut self, x_degrees: f64, y_degrees: f64) {
        if x_degrees == 0. && y_degrees == 0. {
            return;
        }
        let (tx, ty) = (tan_degrees(x_degrees), tan_degrees(y_degrees));
        let m = self.full();
        let (c0, c1) = (column(m, 0), column(m, 1));
        set_column(m, 0, std::array::from_fn(|i| c0[i] + c1[i] * ty));
        set_column(m, 1, std::array::from_fn(|i| c1[i] + c0[i] * tx));
    }

    pub fn perspective(&mut self, depth: f64) {
        if depth == 0. {
            return;
        }
        let m = self.full();
        let (c2, c3) = (column(m, 2), column(m, 3));
        set_column(m, 2, std::array::from_fn(|i| c2[i] + c3[i] * (-1. / depth)));
    }

    pub fn concat(&mut self, other: &[f64; 16]) {
        let m = self.full();
        *m = concat_full(m, other);
    }

    /// `None` unless the determinant is a normal f32, as Chromium's `matrix44.cc` and `axis_transform2d.h`.
    pub fn inverse(&self) -> Option<Self> {
        match *self {
            Self::Axis { scale: [sx, sy], translation: [tx, ty] } => {
                if !(sx * sy).is_normal() {
                    return None;
                }
                let scale = [1. / sx, 1. / sy];
                Some(Self::Axis { scale, translation: [tx * -scale[0], ty * -scale[1]] })
            }
            Self::Full(m) => inverse(&m).map(Self::Full),
        }
    }
}

pub fn concat_full(left: &[f64; 16], right: &[f64; 16]) -> [f64; 16] {
    if is_planar(left) && is_planar(right) {
        let affine = |m: &[f64; 16]| [m[0], m[1], m[4], m[5], m[12], m[13]];
        let [a, b, c, d, e, f] = multiply_affine(affine(left), affine(right));
        return [a, b, 0., 0., c, d, 0., 0., 0., 0., 1., 0., e, f, 0., 1.];
    }
    multiply(left, right)
}

pub fn translation<T: Copy + From<u8>>([x,y,z]: [T; 3]) -> [T; 16] {
    let (zero, one) = (T::from(0), T::from(1));
    [one,zero,zero,zero, zero,one,zero,zero, zero,zero,one,zero, x,y,z,one]
}

pub fn scale<T: Copy + From<u8>>([x,y,z]: [T; 3]) -> [T; 16] {
    let zero = T::from(0);
    [x,zero,zero,zero, zero,y,zero,zero, zero,zero,z,zero, zero,zero,zero,T::from(1)]
}

pub fn rotation(axis: [f64; 3], degrees: f64) -> [f64; 16] {
    let mut rotation = Transform::Full(scale([1.; 3]));
    rotation.rotate(axis, degrees);
    rotation.values()
}

pub fn transform<T>(matrix: &[T; 16], point: &[T; 4]) -> [T; 4]
where
    T: Copy + Mul<Output = T> + Add<Output = T>,
{
    std::array::from_fn(|row| {
        matrix[row] * point[0] + matrix[4 + row] * point[1]
            + matrix[8 + row] * point[2] + matrix[12 + row] * point[3]
    })
}

pub fn multiply<T>(left: &[T; 16], right: &[T; 16]) -> [T; 16]
where
    T: Copy + Mul<Output = T> + Add<Output = T>,
{
    let columns = std::array::from_fn::<_, 4, _>(|col| {
        transform(left, &std::array::from_fn(|row| right[col * 4 + row]))
    });
    std::array::from_fn(|i| columns[i / 4][i % 4])
}

pub fn multiply_affine<T>([a,b,c,d,e,f]: [T; 6], [x,y,u,v,tx,ty]: [T; 6]) -> [T; 6]
where
    T: Copy + Mul<Output = T> + Add<Output = T>,
{
    [a*x + c*y, b*x + d*y, a*u + c*v, b*u + d*v, a*tx + c*ty + e, b*tx + d*ty + f]
}

/// Returns the inverse of a column-major 3 by 3 matrix.
pub fn inverse_basis([a,b,c,d,e,f,g,h,i]: [f64; 9]) -> Option<[f64; 9]> {
    let first = [e*i-f*h, c*h-b*i, b*f-c*e];
    let det = a*first[0] + d*first[1] + g*first[2];
    if det == 0. || !det.is_finite() { return None; }
    let cofactors = [first[0], first[1], first[2], f*g-d*i, a*i-c*g, c*d-a*f, d*h-e*g, b*g-a*h, a*e-b*d];
    let inverse = cofactors.map(|v| v / det);
    inverse.iter().all(|v| v.is_finite()).then_some(inverse)
}

fn determinant(m: &[f64; 16]) -> f64 {
    let minor = |a: usize, b: usize| m[a * 4 + 2] * m[b * 4 + 3] - m[b * 4 + 2] * m[a * 4 + 3];
    let cofactor = |rest: [usize; 3]| {
        let [p, q, r] = rest;
        m[p * 4 + 1] * minor(q, r) - m[q * 4 + 1] * minor(p, r) + m[r * 4 + 1] * minor(p, q)
    };
    m[0] * cofactor([1, 2, 3]) - m[4] * cofactor([0, 2, 3]) + m[8] * cofactor([0, 1, 3]) - m[12] * cofactor([0, 1, 2])
}

/// `None` unless the determinant is a normal f32; planar matrices use the reciprocal determinant, as Chromium's `matrix44.cc`.
pub fn inverse(values: &[f64; 16]) -> Option<[f64; 16]> {
    if is_planar(values) {
        let [a, b, c, d, e, f] = [values[0], values[1], values[4], values[5], values[12], values[13]];
        let det = a * d - b * c;
        if !(det as f32).is_normal() { return None; }
        let k = 1. / det;
        return Some([d * k, -b * k, 0., 0., -c * k, a * k, 0., 0., 0., 0., 1., 0., (c * f - d * e) * k, (b * e - a * f) * k, 0., 1.]);
    }
    if !(determinant(values) as f32).is_normal() { return None; }
    if let [a,b,c,0.,d,e,f,0.,g,h,i,0.,x,y,z,1.] = *values {
        if let Some([a,b,c,d,e,f,g,h,i]) = inverse_basis([a,b,c,d,e,f,g,h,i]) {
            let result = [a,b,c,0.,d,e,f,0.,g,h,i,0.,-(a*x+d*y+g*z),-(b*x+e*y+h*z),-(c*x+f*y+i*z),1.];
            if result.iter().all(|v| v.is_finite()) { return Some(result); }
        }
    }
    let mut rows: [[f64; 8]; 4] = std::array::from_fn(|r| std::array::from_fn(|c| {
        if c < 4 { values[c * 4 + r] } else { f64::from(c == r + 4) }
    }));
    for c in 0..4 {
        let pivot = (c..4).max_by(|&a, &b| rows[a][c].abs().total_cmp(&rows[b][c].abs()))?;
        rows.swap(c, pivot);
        let divisor = rows[c][c];
        if divisor == 0. || !divisor.is_finite() { return None; }
        for value in &mut rows[c] { *value /= divisor; }
        let normalized = rows[c];
        for (index, row) in rows.iter_mut().enumerate() {
            if index == c { continue; }
            let factor = row[c];
            for (entry, pivot) in row.iter_mut().zip(normalized) { *entry -= pivot * factor; }
        }
    }
    Some(std::array::from_fn(|i| rows[i % 4][4 + i / 4]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn identity_based_transforms_compose_translation_and_scale_in_single_precision() {
        let mut axis = Transform::IDENTITY;
        axis.scale(1.1, 1.1, 1.);
        axis.translate(0.1, 0.2, 0.);
        axis.translate(0.3, 0., 0.);
        assert!(axis.is_axis());
        assert_eq!(axis.values()[12], f64::from(1.1f32 * 0.1 + 1.1f32 * 0.3));
        assert_eq!(axis.values()[13], f64::from(1.1f32 * 0.2));

        let mut full = Transform::Full(scale([1.; 3]));
        full.translate(0.1, 0.2, 0.);
        full.translate(0.3, 0., 0.);
        assert_eq!(full.values()[12], f64::from(0.1f32) + f64::from(0.3f32));
    }

    #[test]
    fn operations_that_need_the_full_matrix_leave_the_single_precision_form() {
        for step in [Step::Translate([0., 0., 2.]), Step::Scale([2., 2., 3.]), Step::RotateZ(30.), Step::Skew(10., 0.),
            Step::Perspective(400.), Step::Concat(scale([1.; 3]))] {
            let mut transform = Transform::IDENTITY;
            transform.apply(step);
            assert!(!transform.is_axis(), "{step:?}");
        }
        for step in [Step::RotateZ(0.), Step::RotateZ(-720.), Step::Rotate([1., 0., 0.], 360.), Step::Rotate([0.; 3], 30.),
            Step::Skew(0., 0.), Step::Perspective(0.), Step::Translate([1., 2., 0.]), Step::Scale([2., 3., 1.])] {
            let mut transform = Transform::IDENTITY;
            transform.apply(step);
            assert!(transform.is_axis(), "{step:?}");
        }
    }

    #[test]
    fn angles_are_exact_at_eighth_turns_and_reduced_by_octant_elsewhere() {
        let half = 2f64.sqrt() / 2.;
        for (degrees, expected) in [(0., (0., 1.)), (45., (half, half)), (90., (1., 0.)), (135., (half, -half)),
            (180., (0., -1.)), (-45., (-half, half)), (-90., (-1., 0.)), (450., (1., 0.)), (-315., (half, half))] {
            assert_eq!(sin_cos_degrees(degrees), expected, "{degrees}");
        }
        let reduced = |d: f64| d * PI / 180.;
        assert_eq!(sin_cos_degrees(100.), (reduced(10.).cos(), -reduced(10.).sin()));
        assert_eq!(sin_cos_degrees(-30.), (-reduced(30.).sin(), reduced(30.).cos()));
        assert_eq!(sin_cos_degrees(200.), (-reduced(20.).sin(), -reduced(20.).cos()));
        assert_eq!(sin_cos_degrees(1e8 + 30.), (reduced((1e8 + 30.) % 360.).sin(), reduced((1e8 + 30.) % 360.).cos()));
        assert_eq!(tan_degrees(89.99), (89.99 * PI / 180.).tan());
    }

    #[test]
    fn rotation_normalizes_the_axis_by_the_reciprocal_length() {
        let m = rotation([0., 0., 2.], 90.);
        assert_eq!(&m[..6], &[0., 1., 0., 0., -1., 0.]);
        let k = 1. / 3f64.sqrt();
        let (s, c) = sin_cos_degrees(40.);
        let (x, d) = (k, 1. - c);
        assert_eq!(rotation([1., 1., 1.], 40.)[0], x * (x * d) + c);
        assert_eq!(rotation([1., 1., 1.], 40.)[1], x * (x * d) + x * s);
    }

    #[test]
    fn inverse_requires_a_normal_single_precision_determinant() {
        let planar = |a: f64, d: f64| [a, 0., 0., 0., 0., d, 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
        assert!(inverse(&planar(1e-20, 1e-20)).is_none());
        assert!(inverse(&planar(1e-19, 1e-19)).is_none());
        assert!(inverse(&planar(1e20, 1e20)).is_none());
        assert!(inverse(&planar(1e-18, 1e-18)).is_some());
        let mut deep = planar(1., 1.);
        deep[10] = 1e-39;
        assert!(inverse(&deep).is_none());
        assert!(Transform::new(planar(1e-20, 1e-20), true).inverse().is_none());
    }

    #[test]
    fn planar_inverse_multiplies_the_adjugate_by_the_reciprocal_determinant() {
        let (a, b, c, d, e, f) = (0.1, 0.2, 0.3, 0.7, 11.3, -4.1);
        let m = [a, b, 0., 0., c, d, 0., 0., 0., 0., 1., 0., e, f, 0., 1.];
        let k = 1. / (a * d - b * c);
        let expected = [d * k, -b * k, 0., 0., -c * k, a * k, 0., 0., 0., 0., 1., 0., (c * f - d * e) * k, (b * e - a * f) * k, 0., 1.];
        let actual = inverse(&m).unwrap();
        assert_eq!(actual, expected);
        assert!(actual.iter().zip(expected).all(|(x, y)| x.to_bits() == y.to_bits()));

        let inverted = Transform::Axis { scale: [3., 4.], translation: [0.5, 0.] }.inverse().unwrap();
        assert_eq!(inverted, Transform::Axis { scale: [1. / 3f32, 0.25], translation: [0.5 * -(1. / 3f32), -0.] });
    }
}
