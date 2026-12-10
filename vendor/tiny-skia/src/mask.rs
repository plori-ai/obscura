// Copyright 2020 Yevhenii Reizner
//
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

#[cfg(all(not(feature = "std"), feature = "no-std-float"))]
use tiny_skia_path::NoStdFloat;

#[cfg(feature = "std")]
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use tiny_skia_path::{IntRect, IntSize, Path, Scalar, Transform};

use crate::blitter::Blitter;
use crate::geom::{IntSizeExt, ScreenIntRect};
use crate::LengthU32;
use crate::painter::DrawTiler;
use crate::pipeline::RasterPipelineBlitter;
use crate::pixmap::SubPixmapMut;
use crate::scan;
use crate::{FillRule, PixmapRef};

/// A mask type.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MaskType {
    /// Transfers only the Alpha channel from `Pixmap` to `Mask`.
    Alpha,
    /// Transfers RGB channels as luminance from `Pixmap` to `Mask`.
    ///
    /// Formula: `Y = 0.2126 * R + 0.7152 * G + 0.0722 * B`
    Luminance,
}

/// A mask.
///
/// During drawing over `Pixmap`, mask's black (0) "pixels" would block rendering
/// and white (255) will allow it.
/// Anything in between is used for gradual masking and anti-aliasing.
///
/// Unlike Skia, we're using just a simple 8bit alpha mask.
/// It's way slower, but easier to implement.
pub struct Mask {
    data: Vec<u8>,
    size: IntSize,
    bounds: Option<IntRect>,
    #[cfg(feature = "std")]
    expanded: std::sync::OnceLock<Vec<u8>>,
    #[cfg(feature = "std")]
    recipe: Option<MaskRecipe>,
}

impl Clone for Mask {
    fn clone(&self) -> Self {
        Self {
            data: self.data.clone(), size: self.size, bounds: self.bounds,
            #[cfg(feature = "std")]
            expanded: Default::default(),
            #[cfg(feature = "std")]
            recipe: self.recipe.clone(),
        }
    }
}

impl PartialEq for Mask {
    fn eq(&self, other: &Self) -> bool {
        if self.size != other.size { return false; }
        if self.bounds == other.bounds {
            self.data == other.data
        } else {
            self.data() == other.data()
        }
    }
}

#[cfg(feature = "std")]
#[derive(Clone, Debug)]
pub struct MaskRecipe(Option<Arc<MaskOp>>);

#[cfg(feature = "std")]
impl PartialEq for MaskRecipe {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            _ => false,
        }
    }
}

#[cfg(feature = "std")]
#[derive(Debug, PartialEq)]
enum MaskOp {
    Path(MaskRecipe, Path, FillRule, bool, Transform, bool),
    Invert(MaskRecipe),
}

impl Mask {
    /// Creates an empty mask of the given size.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        let size = IntSize::from_wh(width, height)?;
        IntRect::from_xywh(0, 0, width, height)?;
        Some(Mask {
            #[cfg(feature = "std")]
            data: Vec::new(),
            #[cfg(feature = "std")]
            bounds: None,
            #[cfg(feature = "std")]
            expanded: Default::default(),
            #[cfg(not(feature = "std"))]
            data: vec![0; width as usize * height as usize],
            #[cfg(not(feature = "std"))]
            bounds: Some(size.to_int_rect(0, 0)),
            size,
            #[cfg(feature = "std")]
            recipe: Some(MaskRecipe(None)),
        })
    }

    /// Creates a new mask from a `PixmapRef`.
    pub fn from_pixmap(pixmap: PixmapRef, mask_type: MaskType) -> Self {
        let data_len = pixmap.width() as usize * pixmap.height() as usize;
        let mut mask = Mask {
            data: vec![0; data_len],
            size: pixmap.size(),
            bounds: Some(pixmap.size().to_int_rect(0, 0)),
            #[cfg(feature = "std")]
            expanded: Default::default(),
            #[cfg(feature = "std")]
            recipe: None,
        };

        // TODO: optimize
        match mask_type {
            MaskType::Alpha => {
                for (p, a) in pixmap.pixels().iter().zip(mask.data.as_mut_slice()) {
                    *a = p.alpha();
                }
            }
            MaskType::Luminance => {
                for (p, ma) in pixmap.pixels().iter().zip(mask.data.as_mut_slice()) {
                    // Normalize.
                    let mut r = f32::from(p.red()) / 255.0;
                    let mut g = f32::from(p.green()) / 255.0;
                    let mut b = f32::from(p.blue()) / 255.0;
                    let a = f32::from(p.alpha()) / 255.0;

                    // Demultiply.
                    if p.alpha() != 0 {
                        r /= a;
                        g /= a;
                        b /= a;
                    }

                    let luma = r * 0.2126 + g * 0.7152 + b * 0.0722;
                    *ma = ((luma * a) * 255.0).clamp(0.0, 255.0).ceil() as u8;
                }
            }
        }

        mask
    }

    /// Creates a new mask by taking ownership over a mask buffer.
    ///
    /// The size needs to match the data provided.
    pub fn from_vec(data: Vec<u8>, size: IntSize) -> Option<Self> {
        let data_len = size.width() as usize * size.height() as usize;
        if data.len() != data_len {
            return None;
        }

        Some(Mask {
            data,
            size,
            bounds: Some(IntRect::from_xywh(0, 0, size.width(), size.height())?),
            #[cfg(feature = "std")]
            expanded: Default::default(),
            #[cfg(feature = "std")]
            recipe: None,
        })
    }

    /// The packed coverage occupies the given rectangle in device coordinates.
    pub fn from_region(data: Vec<u8>, size: IntSize, bounds: IntRect) -> Option<Self> {
        if !IntRect::from_xywh(0, 0, size.width(), size.height())?.contains(&bounds) { return None; }
        let mut mask = Self::from_vec(data, bounds.size())?;
        mask.size = size;
        mask.bounds = Some(bounds);
        #[cfg(not(feature = "std"))]
        mask.make_dense();
        Some(mask)
    }

    /// Returns mask's width.
    #[inline]
    pub fn width(&self) -> u32 {
        self.size.width()
    }

    /// Returns mask's height.
    #[inline]
    pub fn height(&self) -> u32 {
        self.size.height()
    }

    /// Returns mask's size.
    #[allow(dead_code)]
    pub(crate) fn size(&self) -> IntSize {
        self.size
    }

    /// Returns the internal data.
    pub fn data(&self) -> &[u8] {
        #[cfg(feature = "std")]
        if self.bounds != Some(self.size.to_int_rect(0, 0)) {
            return self.expanded.get_or_init(|| self.copy_bounds(self.size.to_int_rect(0, 0)));
        }
        &self.data
    }

    /// Pixels outside these device bounds have zero coverage.
    pub fn storage_bounds(&self) -> Option<IntRect> {
        self.bounds
    }

    /// Rows are packed at the width of the storage bounds.
    pub fn storage_data(&self) -> &[u8] {
        &self.data
    }

    /// The slice starts at the returned device x coordinate.
    pub fn coverage_row(&self, y: i32) -> (usize, &[u8]) {
        if let Some(b) = self.bounds {
            if y >= b.top() && y < b.bottom() {
                return (b.left() as usize, &self.data[row_range(b, b, y)]);
            }
        }
        (0, &[])
    }

    fn copy_bounds(&self, rect: IntRect) -> Vec<u8> {
        let mut data = vec![0; rect.width() as usize * rect.height() as usize];
        if let Some(old) = self.bounds {
            if let Some(common) = old.intersect(&rect) {
                for y in common.top()..common.bottom() {
                    let src = row_range(old, common, y);
                    let dst = row_range(rect, common, y);
                    data[dst].copy_from_slice(&self.data[src]);
                }
            }
        }
        data
    }

    fn set_bounds(&mut self, bounds: Option<IntRect>) {
        #[cfg(feature = "std")]
        self.expanded.take();
        // The no-std representation exposes a contiguous slice without an initialization cell.
        let bounds = if cfg!(feature = "std") { bounds } else { Some(self.size.to_int_rect(0, 0)) };
        if self.bounds != bounds {
            self.data = bounds.map(|rect| self.copy_bounds(rect)).unwrap_or_default();
            self.bounds = bounds;
        }
    }

    fn make_dense(&mut self) {
        let full = self.size.to_int_rect(0, 0);
        #[cfg(feature = "std")]
        if let Some(data) = self.expanded.take() {
            self.data = data;
            self.bounds = Some(full);
            return;
        }
        self.set_bounds(Some(full));
    }

    /// Vector operations that reproduce the coverage, when available.
    #[cfg(feature = "std")]
    pub fn recipe(&self) -> Option<MaskRecipe> {
        self.recipe.clone()
    }

    #[cfg(feature = "std")]
    fn record(&mut self, operation: impl FnOnce(MaskRecipe) -> MaskOp) {
        let prior = self.recipe.take();
        if crate::draw_observer::active() {
            self.recipe = prior.map(|prior| MaskRecipe(Some(Arc::new(operation(prior)))));
        }
    }

    /// Returns the mutable internal data.
    pub fn data_mut(&mut self) -> &mut [u8] {
        #[cfg(feature = "std")]
        { self.recipe = None; }
        self.make_dense();
        self.data.as_mut_slice()
    }

    /// Consumes the mask and returns its owned internal data.
    pub fn take(mut self) -> Vec<u8> {
        self.make_dense();
        self.data
    }

    pub(crate) fn as_submask(&self) -> SubMaskRef<'_> {
        self.submask(self.size.to_int_rect(0, 0)).unwrap()
    }

    pub(crate) fn submask(&self, rect: IntRect) -> Option<SubMaskRef<'_>> {
        let rect = self.size.to_int_rect(0, 0).intersect(&rect)?;
        let bounds = self.bounds.and_then(|b| b.intersect(&rect));
        let (data, bounds) = if let (Some(b), Some(storage)) = (bounds, self.bounds) {
            let start = row_range(storage, b, b.top()).start;
            (&self.data[start..], IntRect::from_xywh(b.x() - rect.x(), b.y() - rect.y(), b.width(), b.height()))
        } else {
            (&[][..], None)
        };
        Some(SubMaskRef {
            size: rect.size(),
            ctx: crate::pipeline::MaskCtx { data, bounds, real_width: self.bounds.map_or(0, |b| b.width()) },
        })
    }

    /// Loads a PNG file into a `Mask`.
    ///
    /// Only grayscale images are supported.
    #[cfg(feature = "png-format")]
    pub fn decode_png(data: &[u8]) -> Result<Self, png::DecodingError> {
        fn make_custom_png_error(msg: &str) -> png::DecodingError {
            std::io::Error::new(std::io::ErrorKind::Other, msg).into()
        }

        let mut decoder = png::Decoder::new(std::io::BufReader::new(std::io::Cursor::new(data)));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info()?;
        let output_buffer_size = reader
            .output_buffer_size()
            .ok_or(png::DecodingError::LimitsExceeded)?;
        let mut img_data = vec![0; output_buffer_size];
        let info = reader.next_frame(&mut img_data)?;

        if info.bit_depth != png::BitDepth::Eight {
            return Err(make_custom_png_error("unsupported bit depth"));
        }

        if info.color_type != png::ColorType::Grayscale {
            return Err(make_custom_png_error("only grayscale masks are supported"));
        }

        let size = IntSize::from_wh(info.width, info.height)
            .ok_or_else(|| make_custom_png_error("invalid image size"))?;

        Mask::from_vec(img_data, size)
            .ok_or_else(|| make_custom_png_error("failed to create a mask"))
    }

    /// Loads a PNG file into a `Mask`.
    ///
    /// Only grayscale images are supported.
    #[cfg(feature = "png-format")]
    pub fn load_png<P: AsRef<std::path::Path>>(path: P) -> Result<Self, png::DecodingError> {
        // `png::Decoder` is generic over input, which means that it will instance
        // two copies: one for `&[]` and one for `File`. Which will simply bloat the code.
        // Therefore we're using only one type for input.
        let data = std::fs::read(path)?;
        Self::decode_png(&data)
    }

    /// Encodes mask into a PNG data.
    #[cfg(feature = "png-format")]
    pub fn encode_png(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut data = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut data, self.width(), self.height());
            encoder.set_color(png::ColorType::Grayscale);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header()?;
            writer.write_image_data(self.data())?;
        }

        Ok(data)
    }

    /// Saves mask as a PNG file.
    #[cfg(feature = "png-format")]
    pub fn save_png<P: AsRef<std::path::Path>>(&self, path: P) -> Result<(), png::EncodingError> {
        let data = self.encode_png()?;
        std::fs::write(path, data)?;
        Ok(())
    }

    // Almost a direct copy of PixmapMut::fill_path
    /// Draws a filled path onto the mask.
    ///
    /// In terms of RGB (no alpha) image, draws a white path on top of black mask.
    ///
    /// Doesn't reset the existing mask content and draws the path on top of existing data.
    ///
    /// If the above behavior is undesired, [`Mask::clear()`] should be called first.
    ///
    /// This method is intended to be used for simple cases. For more complex masks
    /// prefer [`Mask::from_pixmap()`].
    pub fn fill_path(
        &mut self,
        path: &Path,
        fill_rule: FillRule,
        anti_alias: bool,
        transform: Transform,
    ) {
        #[cfg(feature = "std")]
        self.record(|prior| MaskOp::Path(prior, path.clone(), fill_rule, anti_alias, transform, false));
        self.raster_path(path, fill_rule, anti_alias, transform, self.size.to_int_rect(0, 0));
    }

    fn raster_path(
        &mut self,
        path: &Path,
        fill_rule: FillRule,
        anti_alias: bool,
        transform: Transform,
        limit: IntRect,
    ) {
        if transform.is_identity() {
            // This is sort of similar to SkDraw::drawPath

            // Skip empty paths and horizontal/vertical lines.
            let path_bounds = path.bounds();
            if path_bounds.width().is_nearly_zero() || path_bounds.height().is_nearly_zero() {
                log::warn!("empty paths and horizontal/vertical lines cannot be filled");
                return;
            }

            if crate::painter::is_too_big_for_math(path) {
                log::warn!("path coordinates are too big");
                return;
            }

            let Some(rect) = path_bounds.intersect(&limit.to_rect()).and_then(|r| r.round_out()).and_then(|r| r.intersect(&limit)) else { return };
            let bounds = self.bounds.map_or(rect, |b| IntRect::from_ltrb(
                b.left().min(rect.left()), b.top().min(rect.top()),
                b.right().max(rect.right()), b.bottom().max(rect.bottom()),
            ).unwrap());
            self.set_bounds(Some(bounds));
            if integer_rect(path) {
                let storage = self.bounds.unwrap();
                for y in rect.top()..rect.bottom() {
                    self.data[row_range(storage, rect, y)].fill(255);
                }
                return;
            }

            if let Some(tiler) = DrawTiler::new(self.width(), self.height()) {
                let mut path = path.clone(); // TODO: avoid cloning

                for tile in tiler {
                    let ts = Transform::from_translate(-(tile.x() as f32), -(tile.y() as f32));
                    path = match path.transform(ts) {
                        Some(v) => v,
                        None => {
                            log::warn!("path transformation failed");
                            return;
                        }
                    };

                    let clip_rect = tile.size().to_screen_int_rect(0, 0);
                    self.raster_tile(&path, fill_rule, anti_alias, clip_rect, tile.x(), tile.y());

                    let ts = Transform::from_translate(tile.x() as f32, tile.y() as f32);
                    path = match path.transform(ts) {
                        Some(v) => v,
                        None => return, // technically unreachable
                    };
                }
            } else {
                let clip_rect = self.size().to_screen_int_rect(0, 0);
                self.raster_tile(path, fill_rule, anti_alias, clip_rect, 0, 0);
            }
        } else {
            let path = match path.clone().transform(transform) {
                Some(v) => v,
                None => {
                    log::warn!("path transformation failed");
                    return;
                }
            };

            self.raster_path(&path, fill_rule, anti_alias, Transform::identity(), limit);
        }
    }

    fn raster_tile(&mut self, path: &Path, rule: FillRule, aa: bool, clip: ScreenIntRect, x: u32, y: u32) {
        let Some(bounds) = self.bounds else { return };
        let mut pixels = SubPixmapMut { size: bounds.size(), real_width: bounds.width() as usize, data: &mut self.data };
        let Some(inner) = RasterPipelineBlitter::new_mask(&mut pixels) else { return };
        let mut blitter = WindowBlitter { inner, bounds, x: x as i32, y: y as i32 };
        if aa {
            scan::path_aa::fill_path(path, rule, &clip, &mut blitter);
        } else {
            scan::path::fill_path(path, rule, &clip, &mut blitter);
        }
    }

    /// Intersects the provided path with the current clipping path.

    pub fn intersect_path(
        &mut self,
        path: &Path,
        fill_rule: FillRule,
        anti_alias: bool,
        transform: Transform,
    ) {
        *self = self.intersected_path(path, fill_rule, anti_alias, transform);
    }

    /// Both masks retain the device coordinates of the original surface.
    pub fn intersected_path(&self, path: &Path, rule: FillRule, aa: bool, transform: Transform) -> Mask {
        let mut result = Mask::new(self.width(), self.height()).unwrap();
        #[cfg(feature = "std")]
        {
            result.recipe = self.recipe.clone();
            result.record(|prior| MaskOp::Path(prior, path.clone(), rule, aa, transform, true));
        }
        if let Some(bounds) = self.bounds {
            result.raster_path(path, rule, aa, transform, bounds);
            result.combine(self, true);
        }
        result
    }

    /// Both masks use the same device coordinate system.
    pub fn intersect_mask(&mut self, other: &Mask) {
        #[cfg(feature = "std")]
        { self.recipe = None; }
        self.combine(other, true);
    }

    /// Pixels outside the subtracted mask retain their original coverage.
    pub fn subtract_mask(&mut self, other: &Mask) {
        #[cfg(feature = "std")]
        { self.recipe = None; }
        self.combine(other, false);
    }

    fn combine(&mut self, other: &Mask, intersect: bool) {
        let common = self.bounds.and_then(|a| other.bounds.and_then(|b| a.intersect(&b)));
        if intersect {
            self.set_bounds(common);
        } else {
            self.set_bounds(self.bounds);
        }
        if let (Some(rect), Some(dst), Some(src)) = (common, self.bounds, other.bounds) {
            for y in rect.top()..rect.bottom() {
                let row = &mut self.data[row_range(dst, rect, y)];
                let coverage = &other.data[row_range(src, rect, y)];
                if intersect {
                    for (a, &b) in row.iter_mut().zip(coverage) { *a = crate::color::premultiply_u8(*a, b); }
                } else {
                    for (a, &b) in row.iter_mut().zip(coverage) { *a = a.saturating_sub(b); }
                }
            }
        }
    }

    /// Coverage uses the same rounding as drawing white onto the inverted mask.
    pub fn clear_path(&mut self, path: &Path, rule: FillRule, aa: bool, transform: Transform) {
        #[cfg(feature = "std")]
        {
            self.record(MaskOp::Invert);
            self.record(|prior| MaskOp::Path(prior, path.clone(), rule, aa, transform, false));
            self.record(MaskOp::Invert);
            self.expanded.take();
        }
        let Some(bounds) = self.bounds else { return };
        self.data.iter_mut().for_each(|a| *a = 255 - *a);
        self.raster_path(path, rule, aa, transform, bounds);
        self.data.iter_mut().for_each(|a| *a = 255 - *a);
    }

    /// Inverts the mask.
    pub fn invert(&mut self) {
        #[cfg(feature = "std")]
        self.record(MaskOp::Invert);
        self.make_dense();
        self.data.iter_mut().for_each(|a| *a = 255 - *a);
    }

    /// Clears the mask.
    ///
    /// Zero-fills the internal data buffer.
    pub fn clear(&mut self) {
        self.set_bounds(None);
        self.data.fill(0);
        #[cfg(feature = "std")]
        { self.recipe = Some(MaskRecipe(None)); }
    }
}

fn integer_rect(path: &Path) -> bool {
    use tiny_skia_path::PathVerb::{Close, Line, Move};
    if path.verbs() != [Move, Line, Line, Line, Close] { return false; }
    let [a, b, c, d] = path.points() else { return false };
    a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x
        && [a.x, a.y, c.x, c.y].iter().all(|&v| v == v.floor() && v.abs() < 8192.0)
}

fn row_range(bounds: IntRect, rect: IntRect, y: i32) -> core::ops::Range<usize> {
    let start = (y - bounds.top()) as usize * bounds.width() as usize + (rect.left() - bounds.left()) as usize;
    start..start + rect.width() as usize
}

struct WindowBlitter<'a, 'b> {
    inner: RasterPipelineBlitter<'a, 'b>,
    bounds: IntRect,
    x: i32,
    y: i32,
}

impl WindowBlitter<'_, '_> {
    fn span(&mut self, x: u32, y: u32, width: u32, alpha: u8) {
        let y = self.y + y as i32;
        if alpha == 0 || y < self.bounds.top() || y >= self.bounds.bottom() { return; }
        let x = self.x + x as i32;
        let left = x.max(self.bounds.left());
        let right = (x + width as i32).min(self.bounds.right());
        if right > left {
            self.inner.blit_coverage((left - self.bounds.left()) as u32, (y - self.bounds.top()) as u32,
                LengthU32::new((right - left) as u32).unwrap(), alpha);
        }
    }
}

impl Blitter for WindowBlitter<'_, '_> {
    fn blit_h(&mut self, x: u32, y: u32, width: LengthU32) {
        self.span(x, y, width.get(), 255);
    }

    fn blit_anti_h(&mut self, x: u32, y: u32, aa: &mut [u8], runs: &mut [crate::alpha_runs::AlphaRun]) {
        let mut i = 0;
        while let Some(run) = runs[i] {
            self.span(x + i as u32, y, u32::from(run.get()), aa[i]);
            i += usize::from(run.get());
        }
    }
}

impl core::fmt::Debug for Mask {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Mask")
            .field("data", &"...")
            .field("width", &self.size.width())
            .field("height", &self.size.height())
            .finish()
    }
}

#[derive(Clone, Copy)]
pub struct SubMaskRef<'a> {
    pub size: IntSize,
    ctx: crate::pipeline::MaskCtx<'a>,
}

impl<'a> SubMaskRef<'a> {
    pub(crate) fn mask_ctx(&self) -> crate::pipeline::MaskCtx<'a> {
        self.ctx
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use crate::{PathBuilder, Rect};

    #[test]
    fn clipping_keeps_mixed_source_blend_groups() {
        let size = IntSize::from_wh(101, 11).unwrap();
        let bounds = IntRect::from_xywh(29, 3, 23, 5).unwrap();
        let coverage = (0..115).map(|i| [0, 64, 255, 255][i % 4]).collect();
        let compact = Mask::from_region(coverage, size, bounds).unwrap();
        let dense = Mask::from_vec(compact.data().to_vec(), size).unwrap();
        for high_precision in [false, true] {
            let draw = |mask: &Mask| {
                let mut pixels = crate::Pixmap::new(size.width(), size.height()).unwrap();
                pixels.fill(crate::Color::from_rgba8(100, 80, 60, 255));
                let mut paint = crate::Paint::default();
                paint.set_color_rgba8(80, 14, 61, 140);
                paint.blend_mode = crate::BlendMode::Source;
                paint.force_hq_pipeline = high_precision;
                pixels.fill_rect(Rect::from_xywh(4., 1., 87., 9.).unwrap(), &paint,
                    Transform::identity(), Some(mask));
                pixels
            };
            assert_eq!(draw(&compact).data(), draw(&dense).data());
        }
    }

    #[test]
    fn bounded_curves_keep_device_coverage() {
        let size = IntSize::from_wh(113, 97).unwrap();
        let circle = PathBuilder::from_circle(71.375, 49.25, 17.875).unwrap();
        let rect = PathBuilder::from_rect(Rect::from_xywh(70.125, 30.75, 21.5, 38.25).unwrap());
        let mut mask = Mask::new(size.width(), size.height()).unwrap();
        mask.fill_path(&circle, FillRule::Winding, true, Transform::identity());
        let mut dense = vec![0; 113 * 97];
        let reference = |path: &Path, bytes: &mut [u8]| {
            let mut pixels = SubPixmapMut { size, real_width: 113, data: bytes };
            let mut blitter = RasterPipelineBlitter::new_mask(&mut pixels).unwrap();
            scan::path_aa::fill_path(path, FillRule::Winding, &size.to_screen_int_rect(0, 0), &mut blitter);
        };
        reference(&circle, &mut dense);
        assert!(mask.storage_data().len() <= 37 * 37);
        assert_eq!(mask.data(), dense);
        let mut values = vec![0; dense.len()];
        reference(&rect, &mut values);
        mask.intersect_path(&rect, FillRule::Winding, true, Transform::identity());
        for (a, b) in dense.iter_mut().zip(values) { *a = crate::color::premultiply_u8(*a, b); }
        assert_eq!(mask.data(), dense);
        let mut inverse = mask.clone();
        inverse.invert();
        inverse.fill_path(&circle, FillRule::Winding, true, Transform::identity());
        inverse.invert();
        mask.clear_path(&circle, FillRule::Winding, true, Transform::identity());
        assert_eq!(mask, inverse);
        assert!(mask.storage_data().len() < inverse.storage_data().len());
        mask.intersect_path(&circle, FillRule::Winding, true, Transform::from_translate(-100., 0.));
        assert!(mask.storage_bounds().is_none());
        assert!(mask.take().iter().all(|&a| a == 0));
    }
}
