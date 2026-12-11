// SPDX-License-Identifier: MIT OR Apache-2.0

#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use skrifa::{
    instance::{LocationRef, NormalizedCoord, Size},
    outline::{
        AdjustedMetrics, DrawSettings, Engine, HintingInstance, HintingMode, HintingOptions,
        OutlineGlyphFormat, SmoothMode, Target,
    },
    GlyphId, MetadataProvider,
};

pub use skrifa::outline::OutlinePen;

use crate::{math, CacheKeyFlags, Font};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Hinting {
    None,
    /// Vertical-only hinting by the automatic hinter (`FT_LOAD_TARGET_LIGHT`).
    Light,
    /// `FT_LOAD_TARGET_NORMAL`: the font's instructions, or the automatic hinter without them.
    #[default]
    Normal,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct GlyphRendering {
    pub allows_geometric_precision: bool,
    pub hinting: Hinting,
    pub autohint: bool,
    /// Origins in quarter pixels, advances and kerning in 1/65536 px.
    pub subpixel_positioning: bool,
    pub linear_advances: bool,
}

impl Default for GlyphRendering {
    fn default() -> Self {
        Self {
            allows_geometric_precision: true,
            hinting: Hinting::Normal,
            autohint: false,
            subpixel_positioning: false,
            linear_advances: false,
        }
    }
}

/// The size argument is in CSS pixels.
#[cfg(feature = "std")]
pub type GlyphRenderingFn = dyn Fn(&fontdb::FaceInfo, f32) -> GlyphRendering + Send + Sync;

/// HarfBuzz positions are 16.16 fixed point; a Skia advance enters it truncated.
fn fixed_16_16_truncated(pixels: f32) -> f32 {
    math::truncf(pixels * 65536.0) / 65536.0
}

fn fixed_16_16(pixels: f32) -> f32 {
    math::roundf(pixels * 65536.0) / 65536.0
}

impl GlyphRendering {
    pub fn with_geometric_precision(self, enabled: bool) -> Self {
        if enabled && self.allows_geometric_precision {
            Self {
                allows_geometric_precision: true,
                hinting: Hinting::None,
                autohint: false,
                subpixel_positioning: true,
                linear_advances: true,
            }
        } else {
            self
        }
    }

    pub fn cache_key_flags(self) -> CacheKeyFlags {
        let mut flags = match self.hinting {
            Hinting::None => CacheKeyFlags::HINT_NONE,
            Hinting::Light => CacheKeyFlags::HINT_LIGHT,
            Hinting::Normal => CacheKeyFlags::empty(),
        };
        flags.set(CacheKeyFlags::AUTOHINT, self.autohint);
        flags.set(CacheKeyFlags::SUBPIXEL_POSITION, self.subpixel_positioning);
        flags.set(CacheKeyFlags::LINEAR_ADVANCES, self.linear_advances);
        flags
    }

    pub fn from_cache_key_flags(flags: CacheKeyFlags) -> Self {
        Self {
            allows_geometric_precision: true,
            hinting: if flags.contains(CacheKeyFlags::HINT_NONE) {
                Hinting::None
            } else if flags.contains(CacheKeyFlags::HINT_LIGHT) {
                Hinting::Light
            } else {
                Hinting::Normal
            },
            autohint: flags.contains(CacheKeyFlags::AUTOHINT),
            subpixel_positioning: flags.contains(CacheKeyFlags::SUBPIXEL_POSITION),
            linear_advances: flags.contains(CacheKeyFlags::LINEAR_ADVANCES),
        }
    }

    /// `grid_fitted` is the scaler's 26.6 advance, which Skia rounds when advances are not linear.
    pub fn advance(self, linear: f32, grid_fitted: impl FnOnce() -> Option<f32>) -> f32 {
        let mut advance = linear;
        if !self.linear_advances {
            if let Some(hinted) = grid_fitted().map(math::roundf) {
                if hinted != 0.0 {
                    advance = hinted;
                }
            }
        }
        if self.subpixel_positioning {
            fixed_16_16_truncated(advance)
        } else {
            math::roundf(advance)
        }
    }

    pub fn shaped_advance(self, advance: f32, kerning: f32) -> f32 {
        if self.subpixel_positioning {
            advance + fixed_16_16(kerning)
        } else {
            math::roundf(advance + fixed_16_16(kerning))
        }
    }

    pub fn offset(self, pixels: f32) -> f32 {
        if self.subpixel_positioning {
            fixed_16_16(pixels)
        } else {
            math::roundf(pixels)
        }
    }

    pub fn origin_x(self, x: f32) -> f32 {
        if self.subpixel_positioning {
            x
        } else {
            math::roundf(x)
        }
    }

    fn hinting_options(self, format: Option<OutlineGlyphFormat>) -> HintingOptions {
        let forced = self.autohint || (self.hinting == Hinting::Light && format == Some(OutlineGlyphFormat::Glyf));
        HintingOptions {
            engine: if forced { Engine::Auto(None) } else { Engine::AutoFallback },
            target: Target::Smooth {
                mode: if self.hinting == Hinting::Light { SmoothMode::Light } else { SmoothMode::Normal },
                symmetric_rendering: true,
                preserve_linear_metrics: false,
            },
        }
    }
}

pub fn normalized_coords(font: &Font, settings: impl IntoIterator<Item = ([u8; 4], f32)>) -> Vec<NormalizedCoord> {
    let Some(face) = font.as_skrifa() else { return Vec::new() };
    let location = face
        .axes()
        .location(settings.into_iter().map(|(tag, value)| (skrifa::Tag::new(&tag), value)));
    location.coords().to_vec()
}

struct HintedInstance {
    font: fontdb::ID,
    size_bits: u32,
    hinting: Hinting,
    autohint: bool,
    coords: Vec<NormalizedCoord>,
    instance: Option<HintingInstance>,
}

#[derive(Default)]
pub struct Hinter {
    instances: Vec<HintedInstance>,
}

impl core::fmt::Debug for Hinter {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Hinter").finish_non_exhaustive()
    }
}

const HINTING_INSTANCE_LIMIT: usize = 8;

impl Hinter {
    /// Draws into `pen` in pixels with y up.
    pub fn draw(
        &mut self,
        font: &Font,
        size: f32,
        coords: &[NormalizedCoord],
        rendering: GlyphRendering,
        glyph: u16,
        pen: &mut impl OutlinePen,
    ) -> Option<AdjustedMetrics> {
        let face = font.as_skrifa()?;
        let outlines = face.outline_glyphs();
        let outline = outlines.get(GlyphId::new(glyph.into()))?;
        let location = LocationRef::new(coords);
        if rendering.hinting == Hinting::None {
            return outline.draw((Size::new(size), location), pen).ok();
        }
        let size_bits = size.to_bits();
        let found = self.instances.iter().position(|entry| {
            entry.font == font.id()
                && entry.size_bits == size_bits
                && entry.hinting == rendering.hinting
                && entry.autohint == rendering.autohint
                && entry.coords == coords
        });
        let index = match found {
            Some(index) => index,
            None => {
                if self.instances.len() == HINTING_INSTANCE_LIMIT {
                    self.instances.remove(0);
                }
                let instance = if outlines.require_interpreter() {
                    HintingInstance::new(&outlines, Size::new(size), location, HintingMode::Strong).ok()
                } else {
                    HintingInstance::new(&outlines, Size::new(size), location, rendering.hinting_options(outlines.format())).ok()
                };
                self.instances.push(HintedInstance {
                    font: font.id(),
                    size_bits,
                    hinting: rendering.hinting,
                    autohint: rendering.autohint,
                    coords: coords.to_vec(),
                    instance,
                });
                self.instances.len() - 1
            }
        };
        match &self.instances[index].instance {
            Some(instance) => outline.draw(DrawSettings::hinted(instance, false), pen).ok(),
            None => outline.draw((Size::new(size), location), pen).ok(),
        }
    }
}
