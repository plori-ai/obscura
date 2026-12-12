// Copyright 2020 Yevhenii Reizner
//
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

use super::{f32x8, u16x16};

#[cfg(all(feature = "simd", target_feature = "avx2"))]
use bytemuck::cast;
#[cfg(all(feature = "simd", target_feature = "avx2", target_arch = "x86"))]
use core::arch::x86::*;
#[cfg(all(feature = "simd", target_feature = "avx2", target_arch = "x86_64"))]
use core::arch::x86_64::*;

#[derive(Copy, Clone, Debug)]
#[repr(C, align(32))]
pub struct f32x16(pub f32x8, pub f32x8);

unsafe impl bytemuck::Zeroable for f32x16 {}
unsafe impl bytemuck::Pod for f32x16 {}

impl Default for f32x16 {
    fn default() -> Self {
        Self::splat(0.0)
    }
}

impl f32x16 {
    pub fn splat(n: f32) -> Self {
        Self(f32x8::splat(n), f32x8::splat(n))
    }

    #[inline]
    pub fn abs(&self) -> Self {
        // Yes, Skia does it in the same way.
        let abs = |x| bytemuck::cast::<i32, f32>(bytemuck::cast::<f32, i32>(x) & 0x7fffffff);

        let n0: [f32; 8] = self.0.into();
        let n1: [f32; 8] = self.1.into();
        Self(
            f32x8::from([
                abs(n0[0]),
                abs(n0[1]),
                abs(n0[2]),
                abs(n0[3]),
                abs(n0[4]),
                abs(n0[5]),
                abs(n0[6]),
                abs(n0[7]),
            ]),
            f32x8::from([
                abs(n1[0]),
                abs(n1[1]),
                abs(n1[2]),
                abs(n1[3]),
                abs(n1[4]),
                abs(n1[5]),
                abs(n1[6]),
                abs(n1[7]),
            ]),
        )
    }

    pub fn cmp_gt(self, rhs: &Self) -> Self {
        Self(self.0.cmp_gt(rhs.0), self.1.cmp_gt(rhs.1))
    }

    pub fn blend(self, t: Self, f: Self) -> Self {
        Self(self.0.blend(t.0, f.0), self.1.blend(t.1, f.1))
    }

    pub fn normalize(&self) -> Self {
        Self(self.0.normalize(), self.1.normalize())
    }

    pub fn floor(&self) -> Self {
        // Yes, Skia does it in the same way.
        let roundtrip = self.round();
        roundtrip
            - roundtrip
                .cmp_gt(self)
                .blend(f32x16::splat(1.0), f32x16::splat(0.0))
    }

    pub fn sqrt(&self) -> Self {
        Self(self.0.sqrt(), self.1.sqrt())
    }

    pub fn round(&self) -> Self {
        Self(self.0.round(), self.1.round())
    }

    // This method is too heavy and shouldn't be inlined.
    pub fn save_to_u16x16(&self, dst: &mut u16x16) {
        cfg_if::cfg_if! {
            if #[cfg(all(feature = "simd", target_feature = "avx2"))] {
                // Clamping first gives `as u16` results for every input, NaN included.
                unsafe {
                    let to_i32 = |v: f32x8| {
                        let v = _mm256_min_ps(_mm256_max_ps(cast(v), _mm256_setzero_ps()), _mm256_set1_ps(65535.0));
                        _mm256_cvttps_epi32(v)
                    };
                    let packed = _mm256_packus_epi32(to_i32(self.0), to_i32(self.1));
                    dst.0 = cast(_mm256_permute4x64_epi64::<0xD8>(packed));
                }
            } else {
                // Do not use to_i32x8, because it involves rounding,
                // and Skia cast's without it.

                let n0: [f32; 8] = self.0.into();
                let n1: [f32; 8] = self.1.into();

                dst.0[0] = n0[0] as u16;
                dst.0[1] = n0[1] as u16;
                dst.0[2] = n0[2] as u16;
                dst.0[3] = n0[3] as u16;

                dst.0[4] = n0[4] as u16;
                dst.0[5] = n0[5] as u16;
                dst.0[6] = n0[6] as u16;
                dst.0[7] = n0[7] as u16;

                dst.0[8] = n1[0] as u16;
                dst.0[9] = n1[1] as u16;
                dst.0[10] = n1[2] as u16;
                dst.0[11] = n1[3] as u16;

                dst.0[12] = n1[4] as u16;
                dst.0[13] = n1[5] as u16;
                dst.0[14] = n1[6] as u16;
                dst.0[15] = n1[7] as u16;
            }
        }
    }
}

impl core::ops::Add<f32x16> for f32x16 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self(self.0 + rhs.0, self.1 + rhs.1)
    }
}

impl core::ops::Sub<f32x16> for f32x16 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self(self.0 - rhs.0, self.1 - rhs.1)
    }
}

impl core::ops::Mul<f32x16> for f32x16 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self::Output {
        Self(self.0 * rhs.0, self.1 * rhs.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(values: [f32; 16]) {
        let mut dst = u16x16::default();
        f32x16(f32x8::from(*values.first_chunk().unwrap()), f32x8::from(*values.last_chunk().unwrap()))
            .save_to_u16x16(&mut dst);
        for (lane, value) in values.iter().enumerate() {
            assert_eq!(dst.0[lane], *value as u16, "{value}");
        }
    }

    #[test]
    fn save_to_u16x16_saturates_like_a_cast() {
        check([
            f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY,
            -0.0, -0.9, -1.0, -65536.0,
            0.9, 255.5, 65535.0, 65535.9,
            65536.0, 2147483648.0, 4294967296.0, f32::MAX,
        ]);
    }

    #[test]
    fn save_to_u16x16_matches_a_cast_across_the_float_range() {
        for start in (0..=u32::MAX).step_by(16 * 4099) {
            check(core::array::from_fn(|lane| f32::from_bits(start.wrapping_add(lane as u32 * 4099))));
        }
    }
}
