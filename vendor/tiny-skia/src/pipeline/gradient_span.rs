use bytemuck::cast;

use crate::wide::{f32x8, u32x8};
use crate::PremultipliedColorU8;

/// Eight adjacent samples of a floating-point gradient channel.
#[derive(Clone, Copy, Debug, Default)]
pub struct GradientLanes(f32x8);

/// The position of eight samples relative to an inclusive stop boundary.
#[derive(Clone, Copy, Debug)]
pub enum GradientBoundary {
    /// All samples precede the stop.
    Before,
    /// All samples are at or beyond the stop.
    After,
    /// The stop splits the span, with a selection mask for the samples at or beyond it.
    Split(GradientLanes),
}

impl GradientLanes {
    /// A value shared by all eight samples.
    #[inline]
    pub fn splat(value: f32) -> Self {
        Self(f32x8::splat(value))
    }

    /// Clamps each sample to the unit interval.
    #[inline]
    pub fn normalize(self) -> Self {
        Self(self.0.normalize())
    }

    /// Computes a length from each nonnegative squared length.
    #[inline]
    pub fn sqrt(self) -> Self {
        Self(self.0.sqrt())
    }

    /// The inclusive boundary between stops in normalized gradient coordinates.
    #[inline]
    pub fn at_least(self, stop: Self) -> GradientBoundary {
        let mask = self.0.cmp_ge(stop.0);
        let bits: [u64; 4] = cast(mask);
        let [a, b, c, d] = bits;
        if a | b | c | d == 0 {
            GradientBoundary::Before
        } else if a & b & c & d == u64::MAX {
            GradientBoundary::After
        } else {
            GradientBoundary::Split(Self(mask))
        }
    }

    /// Selects samples using the mask from a split stop boundary.
    #[inline]
    pub fn select(self, after: Self, before: Self) -> Self {
        Self(self.0.blend(after.0, before.0))
    }
}

impl From<[f32; 8]> for GradientLanes {
    #[inline]
    fn from(values: [f32; 8]) -> Self {
        Self(f32x8::from(values))
    }
}

impl From<GradientLanes> for [f32; 8] {
    #[inline]
    fn from(values: GradientLanes) -> Self {
        values.0.into()
    }
}

macro_rules! lane_op {
    ($trait:ident, $method:ident, $op:tt) => {
        impl core::ops::$trait for GradientLanes {
            type Output = Self;

            #[inline]
            fn $method(self, rhs: Self) -> Self {
                Self(self.0 $op rhs.0)
            }
        }
    };
}

lane_op!(Add, add, +);
lane_op!(Sub, sub, -);
lane_op!(Mul, mul, *);
lane_op!(Div, div, /);

/// Dither offsets for eight consecutive device samples in normalized 8-bit channel units.
#[inline]
pub fn ordered_dither_span(x: usize, y: usize) -> GradientLanes {
    let row = crate::DITHER_OFFSETS[y & 7];
    let phase = x & 7;
    GradientLanes::from(if phase == 0 { row } else { core::array::from_fn(|i| row[(i + phase) & 7]) })
}

#[inline]
fn byte(value: f32x8) -> u32x8 {
    let integer_spacing = f32x8::splat(1. / f32::EPSILON);
    ((value + integer_spacing) - integer_spacing).trunc_int().to_u32x8_bitcast()
}

#[inline]
fn unpack(dst: [PremultipliedColorU8; 8]) -> u32x8 {
    let words: [u32; 8] = cast(dst);
    cast(words.map(u32::from_le))
}

#[inline]
fn pack(r: u32x8, g: u32x8, b: u32x8, a: u32x8) -> [PremultipliedColorU8; 8] {
    let words: [u32; 8] = cast(r | g.shl::<8>() | b.shl::<16>() | a.shl::<24>());
    cast(words.map(u32::to_le))
}

/// Stores eight opaque gradient samples given normalized RGB and dither offsets.
#[inline]
pub fn store_opaque_gradient_span(
    dst: &mut [PremultipliedColorU8; 8],
    [r, g, b, _]: [GradientLanes; 4],
    dither: GradientLanes,
) {
    let channel = |source: GradientLanes| byte((source.0 + dither.0).normalize() * f32x8::splat(255.));
    *dst = pack(channel(r), channel(g), channel(b), u32x8::splat(255));
}

/// Blends eight premultiplied RGBA gradient samples with normalized dither, coverage and opacity.
#[inline]
pub fn blend_gradient_span(
    dst: &mut [PremultipliedColorU8; 8],
    source: [GradientLanes; 4],
    dither: GradientLanes,
    coverage: GradientLanes,
    opacity: f32,
) {
    let [r, g, b, a] = if opacity == 1. { source.map(|value| value.0) } else {
        source.map(|value| value.0 * f32x8::splat(opacity))
    };
    let dst_rgba = unpack(*dst);
    let dst_byte = |word: u32x8| (word & u32x8::splat(255)).to_i32x8_bitcast().to_f32x8();
    let bytes = f32x8::splat(255.);
    let alpha = a * coverage.0;
    let back = f32x8::splat(1.) - alpha;
    let rgb_back = back / bytes;
    let out_alpha = alpha * bytes + dst_byte(dst_rgba.shr::<24>()) * back;
    let channel = |source: f32x8, dst: u32x8| {
        let src = (source + dither.0).max(f32x8::default()).min(a) * coverage.0;
        byte(((src + dst_byte(dst) * rgb_back) * bytes).min(out_alpha))
    };
    *dst = pack(
        channel(r, dst_rgba),
        channel(g, dst_rgba.shr::<8>()),
        channel(b, dst_rgba.shr::<16>()),
        byte(out_alpha),
    );
}
