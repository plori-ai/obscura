use super::add_length;
use crate::css::transform_interpolation;
use crate::{Dimension, TransformLength, TransformOp};

fn translate(op: &TransformOp) -> Option<[TransformLength; 3]> {
    match op {
        TransformOp::Translate(x, y) => Some([x.clone(), y.clone(), TransformLength::px(0.0)]),
        TransformOp::Translate3d(axes) => Some(axes.clone()),
        _ => None,
    }
}

fn scale_axes(op: &TransformOp) -> Option<[f32; 3]> {
    match *op {
        TransformOp::Scale(x, y) => Some([x, y, 1.0]),
        TransformOp::Scale3d(axes) => Some(axes),
        _ => None,
    }
}

pub(super) fn accumulate(base: &[TransformOp], delta: &[TransformOp], count: f32) -> Vec<TransformOp> {
    use TransformOp::*;
    let mut combined = Vec::with_capacity(base.len().max(delta.len()));
    for i in 0..base.len().max(delta.len()) {
        let (a, b) = match (base.get(i), delta.get(i)) {
            (Some(a), Some(b)) => (a.clone(), b.clone()),
            (Some(a), None) => { combined.push(a.clone()); continue; }
            (None, Some(b)) => (crate::css::identity_transform_operation(b), b.clone()),
            (None, None) => break,
        };
        let scale = |a: f32, b: f32| a + (b - 1.) * count;
        let length = |a: &TransformLength, b: &TransformLength| add_length(a, b, count);
        let a = a.primitive().unwrap_or(a);
        let b = b.primitive().unwrap_or(b);
        combined.push(match (a, b) {
            (Skew(x, y), Skew(u, v)) => Skew(x + u * f64::from(count), y + v * f64::from(count)),
            (SkewX(a), SkewX(b)) => SkewX(a + b * f64::from(count)),
            (SkewY(a), SkewY(b)) => SkewY(a + b * f64::from(count)),
            (Rotate(x), Rotate(y)) => Rotate(x + y * count),
            (Rotate3d(a, x), Rotate3d(b, y)) => {
                let (axis, angle) = transform_interpolation::add_rotation(Some((a, x)), Some((b, y * count))).unwrap();
                Rotate3d(axis, angle)
            }
            (Scale(x, y), Scale(u, v)) => Scale(scale(x, u), scale(y, v)),
            (Scale3d(a), Scale3d(b)) => Scale3d(std::array::from_fn(|i| scale(a[i], b[i]))),
            (Translate(x, y), Translate(u, v)) => Translate(length(&x, &u), length(&y, &v)),
            (Translate3d(a), Translate3d(b)) => Translate3d(std::array::from_fn(|i| length(&a[i], &b[i]))),
            (ref a @ (Scale(..) | Scale3d(_)), ref b @ (Scale(..) | Scale3d(_))) => {
                let (a, b) = (scale_axes(a).unwrap(), scale_axes(b).unwrap());
                Scale3d(std::array::from_fn(|i| scale(a[i], b[i])))
            }
            (ref a @ (Translate(..) | Translate3d(_)), ref b @ (Translate(..) | Translate3d(_))) => {
                let (a, b) = (translate(a).unwrap(), translate(b).unwrap());
                Translate3d(std::array::from_fn(|i| length(&a[i], &b[i])))
            }
            _ => {
                let base_tail = &base[i.min(base.len())..];
                let delta_tail = &delta[i..];
                let absolute = |d: &TransformLength, _| match (&d.expression, d.value) {
                    (None, Dimension::Px(px)) => Some(px), _ => None,
                };
                let result = match (transform_interpolation::matrix(base_tail, &absolute), transform_interpolation::matrix(delta_tail, &absolute)) {
                    (Some(a), Some(b)) => {
                        let m = transform_interpolation::accumulate_matrices(a, b, f64::from(count)).unwrap_or(b);
                        transform_interpolation::affine(m).map_or(Matrix3d(m), Matrix)
                    }
                    _ => AccumulatedMatrix { base: base_tail.to_vec(), delta: delta_tail.to_vec(), count },
                };
                combined.push(result);
                break;
            }
        });
    }
    combined
}
