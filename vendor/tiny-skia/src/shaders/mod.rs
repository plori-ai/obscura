// Copyright 2006 The Android Open Source Project
// Copyright 2020 Yevhenii Reizner
//
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

mod gradient;
mod linear_gradient;
mod pattern;
mod radial_gradient;
mod sweep_gradient;

use tiny_skia_path::{NormalizedF32, Scalar};

pub use gradient::GradientStop;
pub use linear_gradient::LinearGradient;
pub use pattern::{FilterQuality, Pattern, PixmapPaint};
pub use radial_gradient::RadialGradient;
pub use sweep_gradient::SweepGradient;

use crate::{Color, ColorSpace, Transform};

use crate::pipeline::RasterPipelineBuilder;

/// A shader spreading mode.
#[derive(Copy, Clone, Default, PartialEq, Debug)]
pub enum SpreadMode {
    /// Replicate the edge color if the shader draws outside of its
    /// original bounds.
    #[default]
    Pad,

    /// Repeat the shader's image horizontally and vertically, alternating
    /// mirror images so that adjacent images always seam.
    Reflect,

    /// Repeat the shader's image horizontally and vertically.
    Repeat,
}

/// A shader specifies the source color(s) for what is being drawn.
///
/// If a paint has no shader, then the paint's color is used. If the paint has a
/// shader, then the shader's color(s) are use instead, but they are
/// modulated by the paint's alpha. This makes it easy to create a shader
/// once (e.g. bitmap tiling or gradient) and then change its transparency
/// without having to modify the original shader. Only the paint's alpha needs
/// to be modified.
#[derive(Clone, PartialEq, Debug)]
pub enum Shader<'a> {
    /// A solid color shader.
    SolidColor(Color),
    /// A linear gradient shader.
    LinearGradient(LinearGradient),
    /// A radial gradient shader.
    RadialGradient(RadialGradient),
    /// A sweep gradient shader.
    SweepGradient(SweepGradient),
    /// A pattern shader.
    Pattern(Pattern<'a>),
}

/// Gradient geometry in shader-local coordinates.
#[cfg(feature = "shader-inputs")]
#[derive(Clone, Copy, Debug)]
pub enum GradientGeometry {
    /// Start and end of the gradient line.
    Linear(crate::Point, crate::Point),
    /// Start and end circles, each as a centre and radius.
    Radial((crate::Point, f32), (crate::Point, f32)),
    /// Centre, clockwise start and end angles in degrees from positive x.
    Sweep(crate::Point, f32, f32),
}

/// Borrowed paint inputs before mapping through the draw transform.
#[cfg(feature = "shader-inputs")]
#[derive(Clone, Copy, Debug)]
pub enum ShaderInput<'a> {
    /// Unpremultiplied colour.
    Solid(Color),
    /// Geometry, normalized stops, spread, local transform, and dither flag.
    Gradient(GradientGeometry, &'a [GradientStop], SpreadMode, Transform, bool),
    /// Premultiplied source, sampling quality, spread, opacity, and local transform.
    Pattern(crate::PixmapRef<'a>, FilterQuality, SpreadMode, f32, Transform),
}

impl<'a> Shader<'a> {
    /// Borrows the current inputs, including any applied opacity and local transform.
    #[cfg(feature = "shader-inputs")]
    pub fn input(&self) -> ShaderInput<'_> {
        let (geometry, base) = match self {
            Self::SolidColor(color) => return ShaderInput::Solid(*color),
            Self::Pattern(pattern) => return ShaderInput::Pattern(
                pattern.pixmap, pattern.quality, pattern.spread_mode, pattern.opacity.get(), pattern.transform,
            ),
            Self::LinearGradient(g) => (GradientGeometry::Linear(g.points.0, g.points.1), &g.base),
            Self::RadialGradient(g) => (GradientGeometry::Radial(g.circles.0, g.circles.1), &g.base),
            Self::SweepGradient(g) => (GradientGeometry::Sweep(g.center, g.t0 * 360.0, g.t1 * 360.0), &g.base),
        };
        ShaderInput::Gradient(geometry, &base.stops, base.tile_mode, base.transform, base.dither)
    }

    /// The byte count excludes unused allocation capacity.
    pub fn gradient_heap_bytes(&self) -> usize {
        match self {
            Self::LinearGradient(g) => g.base.heap_bytes(),
            Self::RadialGradient(g) => g.base.heap_bytes(),
            Self::SweepGradient(g) => g.base.heap_bytes(),
            Self::SolidColor(_) | Self::Pattern(_) => 0,
        }
    }

    /// Enables ordered dithering on gradient shaders targeting 8-bit pixels.
    pub fn enable_gradient_dither(&mut self) {
        match self {
            Shader::LinearGradient(g) => g.base.dither = true,
            Shader::RadialGradient(g) => g.base.dither = true,
            Shader::SweepGradient(g) => g.base.dither = true,
            Shader::SolidColor(_) | Shader::Pattern(_) => {}
        }
    }

    /// Checks if the shader is guaranteed to produce only opaque colors.
    pub fn is_opaque(&self) -> bool {
        match self {
            Shader::SolidColor(c) => c.is_opaque(),
            Shader::LinearGradient(g) => g.is_opaque(),
            // A radial gradient may have points that are "undefined" so we just assume that it is
            // not opaque.
            Shader::RadialGradient(_) => false,
            Shader::SweepGradient(g) => g.is_opaque(),
            Shader::Pattern(_) => false,
        }
    }

    // Unlike Skia, we do not have is_constant, because we don't have Color shaders.

    /// If this returns false, then we draw nothing (do not fall back to shader context)
    #[must_use]
    pub(crate) fn push_stages(&self, cs: ColorSpace, p: &mut RasterPipelineBuilder) -> bool {
        match self {
            Shader::SolidColor(color) => {
                let color = cs.expand_color(*color).premultiply();
                p.push_uniform_color(color);
                true
            }
            Shader::LinearGradient(g) => g.push_stages(cs, p),
            Shader::RadialGradient(g) => g.push_stages(cs, p),
            Shader::SweepGradient(g) => g.push_stages(cs, p),
            Shader::Pattern(patt) => patt.push_stages(cs, p),
        }
    }

    /// Transforms the shader.
    pub fn transform(&mut self, ts: Transform) {
        match self {
            Shader::SolidColor(_) => {}
            Shader::LinearGradient(g) => {
                g.base.transform = g.base.transform.post_concat(ts);
            }
            Shader::RadialGradient(g) => {
                g.base.transform = g.base.transform.post_concat(ts);
            }
            Shader::SweepGradient(g) => {
                g.base.transform = g.base.transform.post_concat(ts);
            }
            Shader::Pattern(p) => {
                p.transform = p.transform.post_concat(ts);
            }
        }
    }

    /// Shifts shader's opacity.
    ///
    /// `opacity` will be clamped to the 0..=1 range.
    ///
    /// This is roughly the same as Skia's `SkPaint::setAlpha`.
    ///
    /// Unlike Skia, we do not support global alpha/opacity, which is in Skia
    /// is set via the alpha channel of the `SkPaint::fColor4f`.
    /// Instead, you can shift the opacity of the shader to whatever value you need.
    ///
    /// - For `SolidColor` this function will multiply `color.alpha` by `opacity`.
    /// - For gradients this function will multiply all colors by `opacity`.
    /// - For `Pattern` this function will multiply `Patter::opacity` by `opacity`.
    pub fn apply_opacity(&mut self, opacity: f32) {
        match self {
            Shader::SolidColor(ref mut c) => {
                c.apply_opacity(opacity);
            }
            Shader::LinearGradient(g) => {
                g.base.apply_opacity(opacity);
            }
            Shader::RadialGradient(g) => {
                g.base.apply_opacity(opacity);
            }
            Shader::SweepGradient(g) => {
                g.base.apply_opacity(opacity);
            }
            Shader::Pattern(ref mut p) => {
                p.opacity = NormalizedF32::new(p.opacity.get() * opacity.bound(0.0, 1.0)).unwrap();
            }
        }
    }
}
