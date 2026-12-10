use std::fmt;

use tiny_skia_path::{Path, Size, Transform};

use crate::{FontOpticalSizing, FontVariation};

use super::layout::PositionedGlyph;

/// Returns a grid-fitted path in device pixels with y increasing upward.
pub type StrokeOutlineFn<'a> = Box<dyn Fn(
    &fontdb::Database,
    &PositionedGlyph,
    f32,
    &[FontVariation],
    FontOpticalSizing,
) -> Option<Path> + Send + Sync + 'a>;

/// Supplies the target device geometry and outline scaler for stroked text.
pub struct StrokeOutlineResolver<'a> {
    /// Transform from the SVG raster to the device, excluding translation.
    pub transform: Transform,
    /// Pixel dimensions when the document is stretched into a raster target.
    pub raster_size: Option<Size>,
    /// Device outline provider for the selected face and variation coordinates.
    pub outline: StrokeOutlineFn<'a>,
}

impl fmt::Debug for StrokeOutlineResolver<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StrokeOutlineResolver")
            .field("transform", &self.transform)
            .field("raster_size", &self.raster_size)
            .finish_non_exhaustive()
    }
}

impl StrokeOutlineResolver<'_> {
    pub(crate) fn synthesized_path(
        &self,
        database: &fontdb::Database,
        glyph: &PositionedGlyph,
        variations: &[FontVariation],
        optical_sizing: FontOpticalSizing,
    ) -> Option<Path> {
        let ppem = glyph.font_size();
        let outline = (self.outline)(database, glyph, ppem, variations, optical_sizing)?;
        let scale = glyph.units_per_em() as f32 / ppem;
        outline.transform(glyph.outline_transform().pre_scale(scale, scale))
    }

    pub(crate) fn device_transform(&self, document: Size) -> Transform {
        match self.raster_size {
            Some(target) => self.transform.pre_scale(
                target.width() / document.width(),
                target.height() / document.height(),
            ),
            None => self.transform,
        }
    }

    pub(crate) fn path(
        &self,
        database: &fontdb::Database,
        text_transform: Transform,
        glyph: &PositionedGlyph,
        variations: &[FontVariation],
        optical_sizing: FontOpticalSizing,
    ) -> Option<Path> {
        // The device strike caps its cached em at 256 pixels on either axis.
        const MAX_STRIKE_PIXELS: f32 = 256.0;
        let em = glyph.units_per_em() as f32;
        let on_device = text_transform.pre_concat(glyph.transform());
        if em * on_device.sx.hypot(on_device.ky) > MAX_STRIKE_PIXELS
            || em * on_device.kx.hypot(on_device.sy) > MAX_STRIKE_PIXELS
        {
            return None;
        }
        let axes = (text_transform.sx.hypot(text_transform.ky),
            text_transform.kx.hypot(text_transform.sy));
        let ppem = glyph.font_size() * (axes.0.hypot(axes.1) / std::f32::consts::SQRT_2);
        if !ppem.is_finite() || ppem <= 0.0 {
            return None;
        }
        let outline = (self.outline)(database, glyph, ppem, variations, optical_sizing)?;
        outline.transform(glyph.outline_transform().pre_scale(em / ppem, em / ppem))
    }
}
