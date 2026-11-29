use crate::{Affine2, Matrix4, TransformLength, TransformOp};

pub(crate) fn primitive_matrix<L, N: Copy + Into<f64> + From<u8>>(
    op: &TransformOp<L, N>, length: &impl Fn(&L, usize) -> Option<N>, scalar: impl Fn(f64) -> N,
) -> Option<[N; 16]> {
    use obscura_dom::matrix::{rotation, scale, translation};
    use TransformOp::*;
    let (zero, one) = (N::from(0), N::from(1));
    let skew = |x: f64, y: f64| {
        let mut m = scale([one; 3]);
        m[4] = scalar(obscura_dom::matrix::tan_degrees(x));
        m[1] = scalar(obscura_dom::matrix::tan_degrees(y));
        m
    };
    let rotate = |axis: [N; 3], degrees: N| rotation(axis.map(Into::into), degrees.into()).map(&scalar);
    Some(match op {
        TranslateAxis(axis, v) => translation(axis.components(length(v, usize::from(*axis == crate::TransformAxis::Y))?, zero)),
        Translate(x, y) => translation([length(x, 0)?, length(y, 1)?, zero]),
        Translate3d([x,y,z]) => translation([length(x, 0)?, length(y, 1)?, length(z, 0)?]),
        ScaleAxis(axis, v) => scale(axis.components(*v, one)),
        Scale(x, y) => scale([*x, *y, one]),
        Scale3d(axes) => scale(*axes),
        Rotate(a) => rotate([zero, zero, one], *a),
        RotateAxis(axis, a) => rotate(axis.components(one, zero), *a),
        Rotate3d(axis, a) => rotate(*axis, *a),
        Skew(x,y) => skew(*x,*y),
        SkewX(x) => skew(*x,0.),
        SkewY(y) => skew(0.,*y),
        Perspective(d) => {
            let mut m = scale([one; 3]);
            m[11] = scalar(-1. / length(d, 0)?.into().max(1.));
            m
        }
        _ => return None,
    })
}

pub(crate) fn matrix(
    ops: &[TransformOp],
    length: &impl Fn(&TransformLength, usize) -> Option<f32>,
) -> Option<Matrix4> {
    let mut result = Matrix4::IDENTITY;
    for op in ops {
        let next = match op {
            TransformOp::Matrix(m) => (*m).into(),
            TransformOp::Matrix3d(m) => *m,
            TransformOp::AccumulatedMatrix { base, delta, count } => {
                let (a, b) = (matrix(base, length)?, matrix(delta, length)?);
                accumulate_matrices(a, b, f64::from(*count)).unwrap_or(b)
            }
            TransformOp::InterpolatedMatrix { from, to, progress } => {
                blend_matrices(matrix(from, length)?, matrix(to, length)?, *progress)
            }
            _ => Matrix4(primitive_matrix(op, length, |v| v as f32)?),
        };
        result = result.then(next);
    }
    Some(result)
}

pub(super) fn affine(m: Matrix4) -> Option<Affine2> {
    m.planar_affine().filter(|a| Matrix4::from(*a) == m)
}

pub(super) fn matrix_operation(
    from: &[TransformOp],
    to: &[TransformOp],
    progress: f32,
) -> Option<TransformOp> {
    let absolute = |d: &TransformLength, _| match (&d.expression, d.value) {
        (None, crate::Dimension::Px(px)) => Some(px),
        _ => None,
    };
    if let (Some(a), Some(b)) = (matrix(from, &absolute), matrix(to, &absolute)) {
        let m = interpolate_matrices(a, b, progress)?;
        return Some(affine(m).map_or(TransformOp::Matrix3d(m), TransformOp::Matrix));
    }
    Some(TransformOp::InterpolatedMatrix {
        from: from.to_vec(),
        to: to.to_vec(),
        progress,
    })
}

fn blend_matrices(a: Matrix4, b: Matrix4, progress: f32) -> Matrix4 {
    interpolate_matrices(a, b, progress).unwrap_or(if progress < 0.5 { a } else { b })
}

fn interpolate_matrices(a: Matrix4, b: Matrix4, progress: f32) -> Option<Matrix4> {
    match (affine(a), affine(b)) {
        (Some(a), Some(b)) => interpolate(a, b, progress).map(Matrix4::from),
        _ => interpolate_3d(a, b, f64::from(progress)),
    }
}

struct Components {
    sx: f32,
    sy: f32,
    degrees: f32,
    residual: Affine2,
}

fn decompose(matrix: Affine2) -> Option<Components> {
    let det = matrix.a * matrix.d - matrix.b * matrix.c;
    if det == 0.0 { return None; }
    let mut sx = matrix.a.hypot(matrix.b);
    let mut sy = matrix.c.hypot(matrix.d);
    if det < 0.0 {
        if matrix.a < matrix.d { sx = -sx; } else { sy = -sy; }
    }
    let normalized = Affine2 { a: matrix.a/sx, b: matrix.b/sx, c: matrix.c/sy, d: matrix.d/sy,
        ..Affine2::IDENTITY };
    let degrees = normalized.b.atan2(normalized.a).to_degrees();
    Some(Components { sx, sy, degrees, residual: normalized.then(Affine2::rotate(-degrees)) })
}

pub(super) fn interpolate(from: Affine2, to: Affine2, t: f32) -> Option<Affine2> {
    let mut a = decompose(from)?;
    let b = decompose(to)?;
    if a.sx < 0.0 && b.sy < 0.0 || a.sy < 0.0 && b.sx < 0.0 {
        a.sx = -a.sx;
        a.sy = -a.sy;
        a.degrees += if a.degrees < 0.0 { 180.0 } else { -180.0 };
    }
    let lerp = |a, b| a + (b-a)*t;
    let mut delta = b.degrees - a.degrees;
    if delta > 180.0 { delta -= 360.0; }
    if delta < -180.0 { delta += 360.0; }
    let residual = Affine2 {
        a: lerp(a.residual.a, b.residual.a), b: lerp(a.residual.b, b.residual.b),
        c: lerp(a.residual.c, b.residual.c), d: lerp(a.residual.d, b.residual.d),
        e: lerp(from.e, to.e), f: lerp(from.f, to.f),
    };
    Some(residual.then(Affine2::rotate(a.degrees + delta*t))
        .then(Affine2::scale(lerp(a.sx,b.sx), lerp(a.sy,b.sy))))
}

type Vector = [f64; 3];
type Quaternion = [f64; 4];

fn dot<const N: usize>(a: [f64; N], b: [f64; N]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn mix<const N: usize>(a: [f64; N], b: [f64; N], t: f64) -> [f64; N] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn unit<const N: usize>(v: [f64; N]) -> Option<[f64; N]> {
    let length = dot(v, v).sqrt();
    (length > 0.0).then(|| v.map(|x| x / length))
}

fn slerp(a: Quaternion, mut b: Quaternion, t: f64) -> Quaternion {
    let mut cosine = dot(a, b);
    if cosine < 0.0 {
        b = b.map(|v| -v);
        cosine = -cosine;
    }
    if cosine >= 1.0 - 1e-12 {
        return unit(mix(a, b, t)).unwrap_or(a);
    }
    let theta = cosine.acos();
    let left = ((1.0 - t) * theta).sin() / theta.sin();
    let right = (t * theta).sin() / theta.sin();
    std::array::from_fn(|i| a[i] * left + b[i] * right)
}

fn rotation_basis([x, y, z, w]: Quaternion) -> [Vector; 3] {
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
        ],
        [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
        ],
        [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

fn quaternion(basis: [Vector; 3]) -> Quaternion {
    let [x, y, z] = basis;
    let trace = x[0] + y[1] + z[2];
    let q = if trace > 0.0 {
        [y[2] - z[1], z[0] - x[2], x[1] - y[0], 1.0 + trace]
    } else {
        let mut q = [0.0; 4];
        let i = if x[0] >= y[1] && x[0] >= z[2] {
            0
        } else if y[1] >= z[2] {
            1
        } else {
            2
        };
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        q[i] = 1.0 + basis[i][i] - basis[j][j] - basis[k][k];
        q[j] = basis[i][j] + basis[j][i];
        q[k] = basis[i][k] + basis[k][i];
        q[3] = basis[j][k] - basis[k][j];
        q
    };
    unit(q).unwrap_or([0.0, 0.0, 0.0, 1.0])
}

type Rotation = ([f32; 3], f32);

fn rotation_quaternion(v: Vector, degrees: f32) -> Quaternion {
    let (s, c) = (f64::from(degrees % 360.).to_radians() / 2.0).sin_cos();
    [v[0] * s, v[1] * s, v[2] * s, c]
}

fn axis_angle(q: Quaternion) -> Rotation {
    let vector = [q[0], q[1], q[2]];
    let length = dot(vector, vector).sqrt();
    let axis = unit(vector).map(|v| v.map(|n| n as f32)).unwrap_or(crate::style::rotation::Z);
    (axis, (2. * length.atan2(q[3])).to_degrees() as f32)
}

pub(super) fn mix_rotation(a: Option<Rotation>, b: Option<Rotation>, t: f32) -> Option<Rotation> {
    let normalized = |(axis, angle): Rotation| {
        (unit(axis.map(f64::from)).map_or(axis, |axis| axis.map(|v| v as f32)), angle)
    };
    let (a, b) = (a.map(normalized), b.map(normalized));
    let (axis, _) = a.or(b)?;
    let (a, x) = a.unwrap_or((axis, 0.));
    let (b, y) = b.unwrap_or((axis, 0.));
    let Some(left) = unit(a.map(f64::from)).filter(|_| x != 0.) else { return Some((b, y * t)); };
    let Some(right) = unit(b.map(f64::from)).filter(|_| y != 0.) else { return Some((a, x * (1. - t))); };
    if dot(left, right) >= 1. - 1e-12 { return Some((a, x + (y - x) * t)); }
    Some(axis_angle(slerp(rotation_quaternion(left, x), rotation_quaternion(right, y), f64::from(t))))
}

pub(super) fn add_rotation(a: Option<Rotation>, b: Option<Rotation>) -> Option<Rotation> {
    let (Some((a, x)), Some((b, y))) = (a, b) else { return a.or(b); };
    let Some(left) = unit(a.map(f64::from)).filter(|_| x != 0.) else { return Some((b, y)); };
    let Some(right) = unit(b.map(f64::from)).filter(|_| y != 0.) else { return Some((a, x)); };
    if dot(left, right) >= 1. - 1e-12 { return Some((a, x + y)); }
    Some(axis_angle(multiply_quaternions(rotation_quaternion(left, x), rotation_quaternion(right, y))))
}

fn multiply_quaternions([ax, ay, az, aw]: Quaternion, [bx, by, bz, bw]: Quaternion) -> Quaternion {
    [aw*bx + ax*bw + ay*bz - az*by, aw*by - ax*bz + ay*bw + az*bx,
        aw*bz + ax*by - ay*bx + az*bw, aw*bw - ax*bx - ay*by - az*bz]
}

pub(super) fn rotate(a: [f32; 3], x: f32, b: [f32; 3], y: f32, t: f32) -> TransformOp {
    let left = unit(a.map(f64::from));
    let right = unit(b.map(f64::from));
    if left.is_none() || x == 0.0 {
        return TransformOp::Rotate3d(b, t * y);
    }
    if right.is_none() || y == 0.0 {
        return TransformOp::Rotate3d(a, (1.0 - t) * x);
    }
    let (a, b) = (left.unwrap(), right.unwrap());
    if dot(a, b) >= 1.0 - 1e-12 {
        return TransformOp::Rotate3d(a.map(|v| v as f32), x + (y - x) * t);
    }
    let q = slerp(rotation_quaternion(a, x), rotation_quaternion(b, y), f64::from(t));
    let basis = rotation_basis(q);
    let mut m = Matrix4::IDENTITY;
    for (i, column) in basis.iter().enumerate() {
        m.0[i * 4..i * 4 + 3].copy_from_slice(&column.map(|v| v as f32));
    }
    TransformOp::Matrix3d(m)
}

struct Components3d {
    translation: Vector,
    scale: Vector,
    skew: Vector,
    perspective: [f64; 4],
    rotation: Quaternion,
}

fn decompose_3d(matrix: Matrix4) -> Option<Components3d> {
    let w = f64::from(matrix.0[15]);
    if w == 0.0 {
        return None;
    }
    let m = matrix.0.map(|v| f64::from(v) / w);
    let [a, b, c, translation] = [0, 4, 8, 12].map(|i| [m[i], m[i + 1], m[i + 2]]);
    let det = dot(a, cross(b, c));
    if det == 0.0 {
        return None;
    }
    let reciprocal_basis = [cross(b, c), cross(c, a), cross(a, b)];
    let p = std::array::from_fn(|i| {
        (m[3] * reciprocal_basis[0][i]
            + m[7] * reciprocal_basis[1][i]
            + m[11] * reciprocal_basis[2][i])
            / det
    });
    let perspective = [p[0], p[1], p[2], 1.0 - dot(p, translation)];
    let x = unit(a)?;
    let xy = dot(x, b);
    let b: Vector = std::array::from_fn(|i| b[i] - xy * x[i]);
    let y = unit(b)?;
    let xz = dot(x, c);
    let yz = dot(y, c);
    let c: Vector = std::array::from_fn(|i| c[i] - xz * x[i] - yz * y[i]);
    let z = unit(c)?;
    let scale = [dot(a, a).sqrt(), dot(b, b).sqrt(), dot(c, c).sqrt()];
    let skew = [xy / scale[1], xz / scale[2], yz / scale[2]];
    let sign = det.signum();
    let rotation = quaternion([x, y, z].map(|col| col.map(|v| v * sign)));
    Some(Components3d {
        translation,
        scale: scale.map(|v| v * sign),
        skew,
        perspective,
        rotation,
    })
}

fn interpolate_3d(from: Matrix4, to: Matrix4, t: f64) -> Option<Matrix4> {
    let a = decompose_3d(from)?;
    let b = decompose_3d(to)?;
    recompose(Components3d {
        translation: mix(a.translation, b.translation, t),
        scale: mix(a.scale, b.scale, t),
        skew: mix(a.skew, b.skew, t),
        perspective: mix(a.perspective, b.perspective, t),
        rotation: slerp(a.rotation, b.rotation, t),
    })
}

pub(super) fn accumulate_matrices(base: Matrix4, delta: Matrix4, count: f64) -> Option<Matrix4> {
    let a = decompose_3d(base)?;
    let b = decompose_3d(delta)?;
    recompose(Components3d {
        translation: std::array::from_fn(|i| a.translation[i] + b.translation[i] * count),
        scale: std::array::from_fn(|i| a.scale[i] + (b.scale[i] - 1.) * count),
        skew: std::array::from_fn(|i| a.skew[i] + b.skew[i] * count),
        perspective: std::array::from_fn(|i| a.perspective[i] + (b.perspective[i] - if i == 3 { 1. } else { 0. }) * count),
        rotation: multiply_quaternions(a.rotation, slerp([0., 0., 0., 1.], b.rotation, count)),
    })
}

fn recompose(parts: Components3d) -> Option<Matrix4> {
    let [x, y, z] = rotation_basis(parts.rotation);
    let [sx, sy, sz] = parts.scale;
    let [xy, xz, yz] = parts.skew;
    let translation = parts.translation;
    let p = parts.perspective;
    let columns = [
        x.map(|v| v * sx),
        std::array::from_fn(|i| (x[i] * xy + y[i]) * sy),
        std::array::from_fn(|i| (x[i] * xz + y[i] * yz + z[i]) * sz),
        translation,
    ];
    let mut m = Matrix4::IDENTITY;
    for (i, col) in columns.iter().enumerate() {
        m.0[i * 4..i * 4 + 3].copy_from_slice(&col.map(|v| v as f32));
        m.0[i * 4 + 3] = (dot(*col, [p[0], p[1], p[2]]) + if i == 3 { p[3] } else { 0.0 }) as f32;
    }
    m.0.iter().all(|v| v.is_finite()).then_some(m)
}
