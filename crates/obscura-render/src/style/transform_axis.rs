use crate::{TransformLength, TransformOp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis { X, Y, Z }

impl Axis {
    pub(crate) fn components<T: Clone>(self, value: T, other: T) -> [T; 3] {
        let mut result = [other.clone(), other.clone(), other];
        result[self as usize] = value;
        result
    }

    pub(crate) fn suffix(self) -> char {
        match self { Self::X => 'X', Self::Y => 'Y', Self::Z => 'Z' }
    }
}

impl TransformOp {
    pub(crate) fn primitive(&self) -> Option<Self> {
        use TransformOp::*;
        match self {
            TranslateAxis(axis, length) => {
                let [x, y, z] = axis.components(length.clone(), TransformLength::px(0.));
                Some(if *axis == Axis::Z { Translate3d([x, y, z]) } else { Translate(x, y) })
            }
            ScaleAxis(axis, factor) => {
                let [x, y, z] = axis.components(*factor, 1.);
                Some(if *axis == Axis::Z { Scale3d([x, y, z]) } else { Scale(x, y) })
            }
            RotateAxis(axis, angle) => Some(Rotate3d(axis.components(1., 0.), *angle)),
            _ => None,
        }
    }
}
