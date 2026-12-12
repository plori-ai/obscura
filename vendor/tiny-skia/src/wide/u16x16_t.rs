// Copyright 2020 Yevhenii Reizner
//
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

// The arithmetic needs no explicit 256bit AVX2 SIMD.
// `-C target-cpu=native` will autovectorize it better than us.
// Not even sure why explicit instructions are so slow...
// Only the 8888 loads and stores, which move bytes across lanes, use AVX2 directly.
//
// On ARM AArch64 we can actually get up to 2x performance boost by using SIMD.
//
// We also have to inline all the methods. They are pretty large,
// but without the inlining the performance is plummeting.

#[cfg(all(feature = "simd", any(all(target_arch = "aarch64", target_feature = "neon"), target_feature = "avx2")))]
use bytemuck::cast;
#[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))]
use core::arch::aarch64::uint16x8_t;
#[cfg(all(feature = "simd", target_feature = "avx2", target_arch = "x86"))]
use core::arch::x86::*;
#[cfg(all(feature = "simd", target_feature = "avx2", target_arch = "x86_64"))]
use core::arch::x86_64::*;

#[allow(non_camel_case_types)]
#[derive(Copy, Clone, PartialEq, Default, Debug)]
pub struct u16x16(pub [u16; 16]);

macro_rules! impl_u16x16_op {
    ($a:expr, $op:ident, $b:expr) => {
        u16x16([
            $a.0[0].$op($b.0[0]),
            $a.0[1].$op($b.0[1]),
            $a.0[2].$op($b.0[2]),
            $a.0[3].$op($b.0[3]),
            $a.0[4].$op($b.0[4]),
            $a.0[5].$op($b.0[5]),
            $a.0[6].$op($b.0[6]),
            $a.0[7].$op($b.0[7]),
            $a.0[8].$op($b.0[8]),
            $a.0[9].$op($b.0[9]),
            $a.0[10].$op($b.0[10]),
            $a.0[11].$op($b.0[11]),
            $a.0[12].$op($b.0[12]),
            $a.0[13].$op($b.0[13]),
            $a.0[14].$op($b.0[14]),
            $a.0[15].$op($b.0[15]),
        ])
    };
}

#[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))]
macro_rules! impl_aarch64_call {
    ($f:ident, $a:expr, $b:expr) => {
        let a = $a.split();
        let b = $b.split();
        Self(bytemuck::cast([
            unsafe { core::arch::aarch64::$f(a.0, b.0) },
            unsafe { core::arch::aarch64::$f(a.1, b.1) },
        ]))
    };
}

impl u16x16 {
    #[inline]
    pub fn splat(n: u16) -> Self {
        Self([n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n])
    }

    #[inline]
    pub fn as_slice(&self) -> &[u16; 16] {
        &self.0
    }

    #[inline]
    pub fn min(&self, rhs: &Self) -> Self {
        cfg_if::cfg_if! {
            if #[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))] {
                impl_aarch64_call!(vminq_u16, self, rhs)
            } else {
                impl_u16x16_op!(self, min, rhs)
            }
        }
    }

    #[inline]
    pub fn max(&self, rhs: &Self) -> Self {
        cfg_if::cfg_if! {
            if #[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))] {
                impl_aarch64_call!(vmaxq_u16, self, rhs)
            } else {
                impl_u16x16_op!(self, max, rhs)
            }
        }
    }

    #[inline]
    pub fn cmp_le(&self, rhs: &Self) -> Self {
        cfg_if::cfg_if! {
            if #[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))] {
                impl_aarch64_call!(vcleq_u16, self, rhs)
            } else {
                Self([
                    if self.0[ 0] <= rhs.0[ 0] { !0 } else { 0 },
                    if self.0[ 1] <= rhs.0[ 1] { !0 } else { 0 },
                    if self.0[ 2] <= rhs.0[ 2] { !0 } else { 0 },
                    if self.0[ 3] <= rhs.0[ 3] { !0 } else { 0 },
                    if self.0[ 4] <= rhs.0[ 4] { !0 } else { 0 },
                    if self.0[ 5] <= rhs.0[ 5] { !0 } else { 0 },
                    if self.0[ 6] <= rhs.0[ 6] { !0 } else { 0 },
                    if self.0[ 7] <= rhs.0[ 7] { !0 } else { 0 },
                    if self.0[ 8] <= rhs.0[ 8] { !0 } else { 0 },
                    if self.0[ 9] <= rhs.0[ 9] { !0 } else { 0 },
                    if self.0[10] <= rhs.0[10] { !0 } else { 0 },
                    if self.0[11] <= rhs.0[11] { !0 } else { 0 },
                    if self.0[12] <= rhs.0[12] { !0 } else { 0 },
                    if self.0[13] <= rhs.0[13] { !0 } else { 0 },
                    if self.0[14] <= rhs.0[14] { !0 } else { 0 },
                    if self.0[15] <= rhs.0[15] { !0 } else { 0 },
                ])
            }
        }
    }

    #[inline]
    pub fn blend(self, t: Self, e: Self) -> Self {
        (t & self) | (e & !self)
    }

    #[inline]
    #[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))]
    pub fn split(self) -> (uint16x8_t, uint16x8_t) {
        let pair: [uint16x8_t; 2] = cast(self.0);
        (pair[0], pair[1])
    }

    /// Loads 16 RGBA8888 pixels and widens each channel into a u16x16.
    #[inline(always)]
    #[cfg(all(feature = "simd", target_feature = "avx2"))]
    pub fn load_8888(data: &[u8; 64]) -> [Self; 4] {
        unsafe {
            let lo = _mm256_loadu_si256(data.as_ptr() as *const __m256i);
            let hi = _mm256_loadu_si256(data.as_ptr().add(32) as *const __m256i);
            let mask = _mm256_set1_epi32(0xFF);
            // packus works within 128-bit lanes; 0xD8 restores pixel order.
            let pack = |lo, hi| _mm256_permute4x64_epi64::<0xD8>(_mm256_packus_epi32(lo, hi));
            let rgba: [[u16; 16]; 4] = cast([
                pack(_mm256_and_si256(lo, mask), _mm256_and_si256(hi, mask)),
                pack(
                    _mm256_and_si256(_mm256_srli_epi32::<8>(lo), mask),
                    _mm256_and_si256(_mm256_srli_epi32::<8>(hi), mask),
                ),
                pack(
                    _mm256_and_si256(_mm256_srli_epi32::<16>(lo), mask),
                    _mm256_and_si256(_mm256_srli_epi32::<16>(hi), mask),
                ),
                pack(_mm256_srli_epi32::<24>(lo), _mm256_srli_epi32::<24>(hi)),
            ]);
            rgba.map(Self)
        }
    }

    /// Stores 16 RGBA8888 pixels, keeping the low byte of each channel.
    #[inline(always)]
    #[cfg(all(feature = "simd", target_feature = "avx2"))]
    pub fn store_8888(rgba: &[Self; 4], data: &mut [u8; 64]) {
        unsafe {
            let [r, g, b, a]: [__m256i; 4] = cast(rgba.map(|channel| channel.0));
            let low = _mm256_set1_epi16(0xFF);
            let rg = _mm256_or_si256(_mm256_and_si256(r, low), _mm256_slli_epi16::<8>(g));
            let ba = _mm256_or_si256(_mm256_and_si256(b, low), _mm256_slli_epi16::<8>(a));
            let lo = _mm256_unpacklo_epi16(rg, ba);
            let hi = _mm256_unpackhi_epi16(rg, ba);
            _mm256_storeu_si256(data.as_mut_ptr() as *mut __m256i, _mm256_permute2x128_si256::<0x20>(lo, hi));
            _mm256_storeu_si256(data.as_mut_ptr().add(32) as *mut __m256i, _mm256_permute2x128_si256::<0x31>(lo, hi));
        }
    }

    /// Widens 16 bytes into a u16x16.
    #[inline(always)]
    #[cfg(all(feature = "simd", target_feature = "avx2"))]
    pub fn load_u8(data: &[u8; 16]) -> Self {
        Self(cast(unsafe { _mm256_cvtepu8_epi16(_mm_loadu_si128(data.as_ptr() as *const __m128i)) }))
    }
}

impl core::ops::Add<u16x16> for u16x16 {
    type Output = Self;

    #[inline]
    fn add(self, rhs: Self) -> Self::Output {
        cfg_if::cfg_if! {
            if #[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))] {
                impl_aarch64_call!(vaddq_u16, self, rhs)
            } else {
                impl_u16x16_op!(self, add, rhs)
            }
        }
    }
}

impl core::ops::Sub<u16x16> for u16x16 {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Self) -> Self::Output {
        cfg_if::cfg_if! {
            if #[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))] {
                impl_aarch64_call!(vsubq_u16, self, rhs)
            } else {
                impl_u16x16_op!(self, sub, rhs)
            }
        }
    }
}

impl core::ops::Mul<u16x16> for u16x16 {
    type Output = Self;

    #[inline]
    fn mul(self, rhs: Self) -> Self::Output {
        cfg_if::cfg_if! {
            if #[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))] {
                impl_aarch64_call!(vmulq_u16, self, rhs)
            } else {
                impl_u16x16_op!(self, mul, rhs)
            }
        }
    }
}

impl core::ops::Div<u16x16> for u16x16 {
    type Output = Self;

    #[inline]
    fn div(self, rhs: Self) -> Self::Output {
        impl_u16x16_op!(self, div, rhs)
    }
}

impl core::ops::BitAnd<u16x16> for u16x16 {
    type Output = Self;

    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        cfg_if::cfg_if! {
            if #[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))] {
                impl_aarch64_call!(vandq_u16, self, rhs)
            } else {
                impl_u16x16_op!(self, bitand, rhs)
            }
        }
    }
}

impl core::ops::BitOr<u16x16> for u16x16 {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        cfg_if::cfg_if! {
            if #[cfg(all(feature = "simd", target_arch = "aarch64", target_feature = "neon"))] {
                impl_aarch64_call!(vorrq_u16, self, rhs)
            } else {
                impl_u16x16_op!(self, bitor, rhs)
            }
        }
    }
}

impl core::ops::Not for u16x16 {
    type Output = Self;

    #[inline]
    fn not(self) -> Self::Output {
        u16x16([
            !self.0[0],
            !self.0[1],
            !self.0[2],
            !self.0[3],
            !self.0[4],
            !self.0[5],
            !self.0[6],
            !self.0[7],
            !self.0[8],
            !self.0[9],
            !self.0[10],
            !self.0[11],
            !self.0[12],
            !self.0[13],
            !self.0[14],
            !self.0[15],
        ])
    }
}

impl core::ops::Shr for u16x16 {
    type Output = Self;

    #[inline]
    fn shr(self, rhs: Self) -> Self::Output {
        impl_u16x16_op!(self, shr, rhs)
    }
}

#[cfg(all(test, feature = "simd", target_feature = "avx2"))]
mod tests {
    use super::*;

    #[test]
    fn load_8888_widens_every_byte_in_every_lane() {
        for round in 0..256 {
            let data: [u8; 64] = core::array::from_fn(|i| (i * 67 + round) as u8);
            let rgba = u16x16::load_8888(&data);
            for (channel, values) in rgba.iter().enumerate() {
                for lane in 0..16 {
                    assert_eq!(values.0[lane], u16::from(data[lane * 4 + channel]));
                }
            }
        }
    }

    #[test]
    fn store_8888_keeps_the_low_byte_of_every_value() {
        for round in 0..=u16::MAX as usize {
            let rgba: [u16x16; 4] = core::array::from_fn(|channel| {
                u16x16(core::array::from_fn(|lane| (round + lane * 4099 + channel * 16411) as u16))
            });
            let mut data = [0; 64];
            u16x16::store_8888(&rgba, &mut data);
            for lane in 0..16 {
                for channel in 0..4 {
                    assert_eq!(data[lane * 4 + channel], rgba[channel].0[lane] as u8);
                }
            }
        }
    }

    #[test]
    fn load_u8_widens_every_byte_in_every_lane() {
        for round in 0..256 {
            let data: [u8; 16] = core::array::from_fn(|i| (i * 17 + round) as u8);
            assert_eq!(u16x16::load_u8(&data).0, data.map(u16::from));
        }
    }
}
