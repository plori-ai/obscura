use skia_safe as s;
use tiny_skia as t;

fn info(width: u32, height: u32, color_type: s::ColorType) -> Option<s::ImageInfo> {
    Some(s::ImageInfo::new(
        (width.try_into().ok()?, height.try_into().ok()?),
        color_type,
        s::AlphaType::Premul,
        None,
    ))
}

fn canvas(
    dest: &mut t::PixmapMut<'_>,
    transform: t::Transform,
    clip: Option<(&t::Mask, Option<s::Rect>)>,
    draw: impl FnOnce(&s::Canvas),
) -> Option<()> {
    if transform.invert().is_none() {
        return None;
    }
    let (width, height) = (dest.width(), dest.height());
    let clip = if let Some((mask, draw_bounds)) = clip {
        if (mask.width(), mask.height()) != (width, height) {
            return None;
        }
        let Some(bounds) = mask.storage_bounds() else { return Some(()) };
        let bounds = if let Some(draw) = draw_bounds {
            let draw = matrix(transform).map_rect(draw).0.with_outset((1., 1.));
            if draw.is_finite() {
                let Some(common) = t::IntRect::from_ltrb(
                    bounds.left().max(draw.left.floor() as i32), bounds.top().max(draw.top.floor() as i32),
                    bounds.right().min(draw.right.ceil() as i32), bounds.bottom().min(draw.bottom.ceil() as i32),
                ) else { return Some(()) };
                common
            } else { bounds }
        } else { bounds };
        Some(match active_clip_shader(mask) {
            Some(shader) => shader,
            None => mask_shader(mask, bounds)?,
        })
    } else {
        None
    };
    let info = info(width, height, s::ColorType::RGBA8888)?;
    let mut surface = s::surfaces::wrap_pixels(&info, dest.data_mut(), info.min_row_bytes(), None)?;
    let canvas = surface.canvas();
    if let Some(clip) = clip {
        canvas.clip_shader(clip, None);
    }
    canvas.concat(&matrix(transform));
    draw(canvas);
    Some(())
}

fn matrix(t: t::Transform) -> s::Matrix {
    s::Matrix::new_all(t.sx, t.kx, t.tx, t.ky, t.sy, t.ty, 0., 0., 1.)
}

fn point(p: t::Point) -> s::Point {
    s::Point::new(p.x, p.y)
}

fn path(path: &t::Path, fill: t::FillRule) -> s::Path {
    let fill = match fill {
        t::FillRule::Winding => s::PathFillType::Winding,
        t::FillRule::EvenOdd => s::PathFillType::EvenOdd,
    };
    let mut builder = s::PathBuilder::new_with_fill_type(fill);
    for segment in path.segments() {
        match segment {
            t::PathSegment::MoveTo(p) => builder.move_to(point(p)),
            t::PathSegment::LineTo(p) => builder.line_to(point(p)),
            t::PathSegment::QuadTo(a, b) => builder.quad_to(point(a), point(b)),
            t::PathSegment::CubicTo(a, b, c) => builder.cubic_to(point(a), point(b), point(c)),
            t::PathSegment::Close => builder.close(),
        };
    }
    builder.detach()
}

fn blend(mode: t::BlendMode) -> s::BlendMode {
    use s::BlendMode as S;
    use t::BlendMode as T;
    match mode {
        T::Clear => S::Clear,
        T::Source => S::Src,
        T::Destination => S::Dst,
        T::SourceOver => S::SrcOver,
        T::DestinationOver => S::DstOver,
        T::SourceIn => S::SrcIn,
        T::DestinationIn => S::DstIn,
        T::SourceOut => S::SrcOut,
        T::DestinationOut => S::DstOut,
        T::SourceAtop => S::SrcATop,
        T::DestinationAtop => S::DstATop,
        T::Xor => S::Xor,
        T::Plus => S::Plus,
        T::Modulate => S::Modulate,
        T::Screen => S::Screen,
        T::Overlay => S::Overlay,
        T::Darken => S::Darken,
        T::Lighten => S::Lighten,
        T::ColorDodge => S::ColorDodge,
        T::ColorBurn => S::ColorBurn,
        T::HardLight => S::HardLight,
        T::SoftLight => S::SoftLight,
        T::Difference => S::Difference,
        T::Exclusion => S::Exclusion,
        T::Multiply => S::Multiply,
        T::Hue => S::Hue,
        T::Saturation => S::Saturation,
        T::Color => S::Color,
        T::Luminosity => S::Luminosity,
    }
}

fn color(c: t::Color) -> s::Color4f {
    s::Color4f::new(c.red(), c.green(), c.blue(), c.alpha())
}

fn tile(spread: t::SpreadMode) -> s::TileMode {
    match spread {
        t::SpreadMode::Pad => s::TileMode::Clamp,
        t::SpreadMode::Reflect => s::TileMode::Mirror,
        t::SpreadMode::Repeat => s::TileMode::Repeat,
    }
}

fn sampling(quality: t::FilterQuality) -> s::SamplingOptions {
    match quality {
        t::FilterQuality::Nearest => s::FilterMode::Nearest.into(),
        t::FilterQuality::Bilinear | t::FilterQuality::BilinearSubpixel => s::FilterMode::Linear.into(),
        t::FilterQuality::Bicubic => s::CubicResampler::catmull_rom().into(),
    }
}

fn image(src: t::PixmapRef<'_>) -> Option<s::Image> {
    let info = info(src.width(), src.height(), s::ColorType::RGBA8888)?;
    s::images::raster_from_data(&info, s::Data::new_copy(src.data()), info.min_row_bytes())
}

pub(crate) fn resize_image(
    pixels: Vec<u8>,
    (width, height): (u32, u32),
    size: t::IntSize,
    nearest: bool,
    low_quality: bool,
) -> Option<t::Pixmap> {
    use crate::paint::image_resample::{mip_level_for_size, mip_size};

    let source_info = info(width, height, s::ColorType::RGBA8888)?;
    let mut image = s::images::raster_from_data(
        &source_info,
        s::Data::new_with_owner(pixels),
        source_info.min_row_bytes(),
    )?;
    if !nearest && !low_quality {
        let level = mip_level_for_size(width, height, size.width(), size.height());
        if level != 0 {
            let mip_width = mip_size(width, level);
            let mip_height = mip_size(height, level);
            let mip_info = info(mip_width, mip_height, s::ColorType::RGBA8888)?;
            let mut mip = t::Pixmap::new(mip_width, mip_height)?;
            let stride = mip_info.min_row_bytes();
            let mip_pixels = s::Pixmap::new(&mip_info, mip.data_mut(), stride)?;
            let sampling = s::SamplingOptions::new(s::FilterMode::Linear, s::MipmapMode::Nearest);
            image.scale_pixels(&mip_pixels, sampling, None).then_some(())?;
            image = s::images::raster_from_data(&mip_info, s::Data::new_with_owner(mip.take()), stride)?;
        }
    }
    let opt = if nearest { s::FilterMode::Nearest } else { s::FilterMode::Linear };
    let mut dest = t::Pixmap::new(size.width(), size.height())?;
    let bounds = s::Rect::from_wh(size.width() as f32, size.height() as f32);
    let mut paint = s::Paint::default();
    paint.set_blend_mode(s::BlendMode::Src);
    canvas(
        &mut dest.as_mut(),
        t::Transform::identity(),
        None,
        |canvas| {
            canvas.draw_image_rect_with_sampling_options(&image, None, bounds, opt, &paint);
        },
    )?;
    Some(dest)
}

fn mask_image(mask: &t::Mask, bounds: t::IntRect) -> Option<s::Image> {
    let info = info(bounds.width(), bounds.height(), s::ColorType::Alpha8)?;
    let storage = mask.storage_bounds()?;
    let data = if bounds.width() == storage.width() {
        let start = (bounds.y() - storage.y()) as usize * storage.width() as usize;
        let len = info.min_row_bytes() * bounds.height() as usize;
        s::Data::new_copy(&mask.storage_data()[start..start + len])
    } else {
        let mut rows = Vec::with_capacity(info.min_row_bytes() * bounds.height() as usize);
        for y in bounds.top()..bounds.bottom() {
            let (x, row) = mask.coverage_row(y);
            rows.extend_from_slice(&row[bounds.left() as usize - x..bounds.right() as usize - x]);
        }
        s::Data::new_with_owner(rows)
    };
    s::images::raster_from_data(&info, data, info.min_row_bytes())
}

pub(crate) struct ClipImage {
    origin: (i32, i32),
    image: s::Image,
}

impl ClipImage {
    pub(crate) fn new(mask: &t::Mask) -> Option<Self> {
        let bounds = mask.storage_bounds()?;
        Some(Self { origin: (bounds.x(), bounds.y()), image: mask_image(mask, bounds)? })
    }
}

thread_local! {
    static ACTIVE_CLIP: std::cell::RefCell<Option<(*const t::Mask, s::Image, (i32, i32))>> =
        const { std::cell::RefCell::new(None) };
}

pub(crate) struct ActiveClip;

impl ActiveClip {
    pub(crate) fn new(mask: &t::Mask, clip: &ClipImage) -> Self {
        ACTIVE_CLIP.with(|slot| *slot.borrow_mut() = Some((mask, clip.image.clone(), clip.origin)));
        Self
    }
}

impl Drop for ActiveClip {
    fn drop(&mut self) {
        ACTIVE_CLIP.with(|slot| *slot.borrow_mut() = None);
    }
}

fn active_clip_shader(mask: &t::Mask) -> Option<s::Shader> {
    ACTIVE_CLIP.with(|slot| {
        let slot = slot.borrow();
        let (owner, image, (x, y)) = slot.as_ref()?;
        if !std::ptr::eq(*owner, mask) {
            return None;
        }
        let origin = s::Matrix::translate((*x as f32, *y as f32));
        image.to_shader((s::TileMode::Decal, s::TileMode::Decal), s::FilterMode::Nearest, &origin)
    })
}

fn mask_shader(mask: &t::Mask, bounds: t::IntRect) -> Option<s::Shader> {
    let origin = s::Matrix::translate((bounds.x() as f32, bounds.y() as f32));
    mask_image(mask, bounds)?.to_shader((s::TileMode::Decal, s::TileMode::Decal), s::FilterMode::Nearest, &origin)
}

fn gradient_shader(
    geometry: t::GradientGeometry,
    colors: &[s::Color4f],
    positions: &[f32],
    spread: t::SpreadMode,
    transform: t::Transform,
    interpolation: s::gradient::Interpolation,
) -> Option<s::Shader> {
    use s::gradient::{shaders, Colors, Gradient};
    use t::GradientGeometry as Geometry;
    let gradient = Gradient::new(
        Colors::new(colors, Some(positions), tile(spread), None),
        interpolation,
    );
    let local = matrix(transform);
    match geometry {
        Geometry::Linear(a, b) => shaders::linear_gradient((point(a), point(b)), &gradient, &local),
        Geometry::Radial((a, 0.), (b, radius)) if a == b => {
            shaders::radial_gradient((point(b), radius), &gradient, &local)
        }
        Geometry::Radial((a, r0), (b, r1)) => {
            shaders::two_point_conical_gradient((point(a), r0), (point(b), r1), &gradient, &local)
        }
        Geometry::Sweep(center, a, b) => {
            shaders::sweep_gradient(point(center), (a, b), &gradient, &local)
        }
    }
}

fn paint(input: &t::Paint<'_>) -> Option<s::Paint> {
    if input.colorspace != t::ColorSpace::Linear {
        return None;
    }
    let mut paint = s::Paint::default();
    paint
        .set_anti_alias(input.anti_alias)
        .set_blend_mode(blend(input.blend_mode));
    match input.shader.input() {
        t::ShaderInput::Solid(c) => {
            paint.set_color4f(color(c), None);
        }
        t::ShaderInput::Pattern(source, quality, spread, alpha, transform) => {
            let tile = tile(spread);
            let shader =
                image(source)?.to_shader((tile, tile), sampling(quality), &matrix(transform))?;
            paint.set_shader(shader).set_alpha_f(alpha);
        }
        t::ShaderInput::Gradient(geometry, stops, spread, transform, _) => {
            let (positions, colors): (Vec<_>, Vec<_>) = stops
                .iter()
                .map(|stop| {
                    let (offset, c) = stop.components();
                    (offset, color(c))
                })
                .unzip();
            let shader = gradient_shader(
                geometry,
                &colors,
                &positions,
                spread,
                transform,
                Default::default(),
            )?;
            paint.set_shader(shader).set_dither(true);
        }
    }
    Some(paint)
}

pub(crate) fn css_gradient(
    dest: &mut t::Pixmap,
    bounds: t::Rect,
    geometry: t::GradientGeometry,
    colors: impl Iterator<Item = [f32; 4]>,
    positions: &[f32],
    local: t::Transform,
    opacity: f32,
    clip: Option<&t::Mask>,
) -> Option<()> {
    use s::gradient::interpolation::{ColorSpace, InPremul};
    let colors: Vec<_> = colors
        .map(|[r, g, b, a]| s::Color4f::new(r, g, b, a))
        .collect();
    let interpolation = s::gradient::Interpolation {
        in_premul: InPremul::Yes,
        color_space: ColorSpace::SRGB,
        ..Default::default()
    };
    let shader = gradient_shader(
        geometry,
        &colors,
        positions,
        t::SpreadMode::Pad,
        local,
        interpolation,
    )?;
    let mut paint = s::Paint::default();
    paint
        .set_shader(shader)
        .set_dither(true)
        .set_alpha_f(opacity);
    let rect = s::Rect::new(bounds.left(), bounds.top(), bounds.right(), bounds.bottom());
    canvas(
        &mut dest.as_mut(),
        t::Transform::identity(),
        clip.map(|mask| (mask, Some(rect))),
        |canvas| {
            canvas.draw_rect(rect, &paint);
        },
    )
}

pub(super) fn fill_rect(
    dest: &mut t::PixmapMut<'_>,
    rect: t::Rect,
    ink: &t::Paint<'_>,
    transform: t::Transform,
    clip: Option<&t::Mask>,
) -> Option<()> {
    let paint = paint(ink)?;
    let rect = s::Rect::new(rect.left(), rect.top(), rect.right(), rect.bottom());
    canvas(dest, transform, clip.map(|m| (m, Some(rect))), |canvas| {
        canvas.draw_rect(rect, &paint);
    })
}

pub(super) fn fill_path(
    dest: &mut t::PixmapMut<'_>,
    shape: &t::Path,
    ink: &t::Paint<'_>,
    rule: t::FillRule,
    transform: t::Transform,
    clip: Option<&t::Mask>,
) -> Option<()> {
    let paint = paint(ink)?;
    let shape = path(shape, rule);
    canvas(dest, transform, clip.map(|m| (m, Some(*shape.bounds()))), |canvas| {
        canvas.draw_path(&shape, &paint);
    })
}

fn stroke(
    shape: &t::Path,
    mut paint: s::Paint,
    stroke: &t::Stroke,
    transform: t::Transform,
) -> Option<(s::Paint, s::Path, f32)> {
    if !stroke.width.is_finite() || stroke.width < 0. {
        return None;
    }
    let cap = match stroke.line_cap {
        t::LineCap::Butt => s::PaintCap::Butt,
        t::LineCap::Round => s::PaintCap::Round,
        t::LineCap::Square => s::PaintCap::Square,
    };
    let join = match stroke.line_join {
        t::LineJoin::Miter => s::PaintJoin::Miter,
        t::LineJoin::Round => s::PaintJoin::Round,
        t::LineJoin::Bevel => s::PaintJoin::Bevel,
        t::LineJoin::MiterClip => return None,
    };
    paint
        .set_style(s::PaintStyle::Stroke)
        .set_stroke_width(stroke.width)
        .set_stroke_miter(stroke.miter_limit)
        .set_stroke_cap(cap)
        .set_stroke_join(join);
    let dashed;
    let shape = if let Some(dash) = &stroke.dash {
        dashed = shape.dash(dash, t::PathStroker::compute_resolution_scale(&transform))?;
        &dashed
    } else {
        shape
    };
    let pad = stroke.width * 0.5 * stroke.miter_limit.max(core::f32::consts::SQRT_2);
    Some((paint, path(shape, t::FillRule::Winding), pad))
}

pub(super) fn stroke_path(
    dest: &mut t::PixmapMut<'_>,
    shape: &t::Path,
    ink: &t::Paint<'_>,
    stroke: &t::Stroke,
    transform: t::Transform,
    clip: Option<&t::Mask>,
) -> Option<()> {
    let width = stroke.width;
    let (paint, shape, pad) = self::stroke(shape, paint(ink)?, stroke, transform)?;
    let clip = clip.map(|mask| (mask, (width > 0.).then(|| shape.bounds().with_outset((pad, pad)))));
    canvas(dest, transform, clip, |canvas| {
        canvas.draw_path(&shape, &paint);
    })
}

// Chrome's software raster tiles: 256 px textures, 512 px for small layers, one border pixel per side.
const RASTER_TILE: u32 = 256;
const RASTER_UNTILED: u32 = 512;

fn raster_tiles(length: u32, other: u32, start: u32, end: u32) -> impl Iterator<Item = (i32, i32)> + Clone {
    let size = if other < RASTER_TILE || (length < RASTER_UNTILED && other < RASTER_UNTILED) {
        RASTER_UNTILED
    } else {
        RASTER_TILE
    };
    let stride = size - 2;
    let last = length.saturating_sub(3) / stride;
    let first = (start.saturating_sub(1) / stride).min(last);
    let final_tile = (end.saturating_sub(2) / stride).min(last);
    (first..=final_tile).map(move |index| {
        let texture_end = (index * stride + size).min(length);
        let start = index * stride + u32::from(index > 0);
        (start as i32, (texture_end - u32::from(texture_end != length)) as i32)
    })
}

fn tiled(
    dest: &mut t::PixmapMut<'_>,
    transform: t::Transform,
    bounds: s::Rect,
    draw: impl Fn(&s::Canvas, Option<s::IRect>),
) -> Option<()> {
    let (width, height) = (dest.width(), dest.height());
    let device = matrix(transform).map_rect(bounds).0;
    let span = |low: f32, high: f32, length: u32| {
        (low.floor().clamp(0., length as f32) as u32, high.ceil().clamp(0., length as f32) as u32)
    };
    let ((left, right), (top, bottom)) = (span(device.left, device.right, width), span(device.top, device.bottom, height));
    let columns = raster_tiles(width, height, left, right);
    let rows = raster_tiles(height, width, top, bottom);
    canvas(dest, transform, None, |canvas| {
        if !device.is_finite() || right <= left || bottom <= top || columns.clone().count() * rows.clone().count() == 1 {
            draw(canvas, None);
            return;
        }
        let local = canvas.local_to_device();
        for (top, bottom) in rows.clone() {
            for (left, right) in columns.clone() {
                let tile = s::IRect::new(left, top, right, bottom);
                canvas.save();
                canvas.reset_matrix();
                canvas.clip_irect(tile, s::ClipOp::Intersect);
                canvas.set_matrix(&local);
                draw(canvas, Some(tile));
                canvas.restore();
            }
        }
    })
}

// Skia emits no edges for contours above, below or right of a clip in a concave fill, and the clip-edge verticals of a closed contour left of it cancel unless the previous edge is such a vertical; bounds, convexity, segment kinds and point count come from the whole path.
struct TileContours {
    segments: Vec<t::PathSegment>,
    contours: Vec<(core::ops::Range<usize>, [f32; 4])>,
    markers: Vec<t::Point>,
    points: usize,
    curves: bool,
    rows: (f32, f32),
}

impl TileContours {
    const MARGIN: f32 = 1. / 64.;

    fn new(shape: &t::Path, transform: t::Transform) -> Option<Self> {
        let segments: Vec<_> = shape.segments().collect();
        let map = |p: t::Point| (transform.sx * p.x + transform.kx * p.y + transform.tx, transform.ky * p.x + transform.sy * p.y + transform.ty);
        let empty = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let (mut contours, mut all, mut curves) = (Vec::<(core::ops::Range<usize>, [f32; 4])>::new(), empty, false);
        let mut device = Vec::with_capacity(shape.len());
        for (index, segment) in segments.iter().enumerate() {
            let (ends, count) = match *segment {
                t::PathSegment::MoveTo(p) => {
                    contours.push((index..index, empty));
                    ([p, p, p], 1)
                }
                t::PathSegment::LineTo(p) => ([p, p, p], 1),
                t::PathSegment::QuadTo(a, b) => ([a, b, b], 2),
                t::PathSegment::CubicTo(a, b, c) => ([a, b, c], 3),
                t::PathSegment::Close => ([t::Point::zero(); 3], 0),
            };
            curves |= count > 1;
            let (range, bounds) = contours.last_mut()?;
            range.end = index + 1;
            for &point in &ends[..count] {
                let (x, y) = map(point);
                *bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
                all = [all[0].min(x), all[1].min(y), all[2].max(x), all[3].max(y)];
                device.push((point, x, y));
            }
        }
        if contours.len() < 2 || !all.iter().all(|v| v.is_finite()) {
            return None;
        }
        let near = |a: f32, b: f32| (a - b).abs() <= Self::MARGIN;
        let markers = device
            .iter()
            .filter(|(_, x, y)| near(*x, all[0]) || near(*y, all[1]) || near(*x, all[2]) || near(*y, all[3]))
            .map(|(p, ..)| *p)
            .collect();
        Some(Self { segments, contours, markers, points: device.len(), curves, rows: (all[1].floor(), all[3].ceil()) })
    }

    fn select(&self, tile: s::IRect) -> Vec<usize> {
        let (left, top, right, bottom) = (tile.left as f32, tile.top as f32, tile.right as f32, tile.bottom as f32);
        let mut after_left_edge = false;
        let mut kept = Vec::with_capacity(self.contours.len());
        for (index, (_, [x0, y0, x1, y1])) in self.contours.iter().enumerate() {
            if *y1 <= top - Self::MARGIN || *y0 >= bottom + Self::MARGIN || *x0 >= right + Self::MARGIN {
                continue;
            }
            if *x1 <= left - Self::MARGIN {
                if after_left_edge {
                    kept.push(index);
                }
                continue;
            }
            after_left_edge = *x0 < left + Self::MARGIN;
            kept.push(index);
        }
        kept
    }

    fn path(&self, tile: s::IRect, fill: s::PathFillType) -> TilePath {
        let kept = self.select(tile);
        if kept.is_empty() {
            return TilePath::Empty;
        }
        if kept.len() == self.contours.len() {
            return TilePath::Whole;
        }
        let rows = (self.rows.1.min(tile.bottom as f32) - self.rows.0.max(tile.top as f32)).max(0.) as usize;
        let (low, high) = (rows.saturating_sub(2), rows + 2);
        let skips = match self.points {
            n if n > 2 * high => true,
            n if n <= 2 * low => false,
            _ => return TilePath::Whole,
        };
        let mut builder = s::PathBuilder::new_with_fill_type(fill);
        let (mut points, mut curves) = (0, false);
        for index in kept {
            for segment in &self.segments[self.contours[index].0.clone()] {
                match *segment {
                    t::PathSegment::MoveTo(p) => builder.move_to(point(p)),
                    t::PathSegment::LineTo(p) => builder.line_to(point(p)),
                    t::PathSegment::QuadTo(a, b) => builder.quad_to(point(a), point(b)),
                    t::PathSegment::CubicTo(a, b, c) => builder.cubic_to(point(a), point(b), point(c)),
                    t::PathSegment::Close => builder.close(),
                };
                points += match segment {
                    t::PathSegment::MoveTo(_) | t::PathSegment::LineTo(_) => 1,
                    t::PathSegment::QuadTo(..) => 2,
                    t::PathSegment::CubicTo(..) => 3,
                    t::PathSegment::Close => 0,
                };
                curves |= matches!(segment, t::PathSegment::QuadTo(..) | t::PathSegment::CubicTo(..));
            }
        }
        let Some(&first) = self.markers.first() else { return TilePath::Whole };
        for &marker in &self.markers {
            builder.move_to(point(marker)).line_to(point(marker));
            points += 2;
        }
        if self.curves && !curves {
            builder.move_to(point(first)).quad_to(point(first), point(first));
            points += 3;
        }
        while skips && points <= 2 * high {
            builder.move_to(point(first)).line_to(point(first));
            points += 2;
        }
        if !skips && points > 2 * low {
            return TilePath::Whole;
        }
        TilePath::Subset(builder.detach())
    }
}

enum TilePath {
    Whole,
    Empty,
    Subset(s::Path),
}

// tiny-skia samples a pattern whose device transform is a translation with nearest neighbour.
fn svg_paint(ink: &t::Paint<'_>, transform: t::Transform) -> Option<s::Paint> {
    let t::ShaderInput::Pattern(source, quality, spread, alpha, local) = ink.shader.input() else {
        return paint(ink);
    };
    let device = local.post_concat(transform);
    let whole = device.tx == device.tx.trunc() && device.ty == device.ty.trunc();
    if quality == t::FilterQuality::Nearest
        || !(device.is_identity() || (device.is_translate() && (quality != t::FilterQuality::BilinearSubpixel || whole)))
    {
        return paint(ink);
    }
    let mut nearest = ink.clone();
    nearest.shader = t::Pattern::new(source, spread, t::FilterQuality::Nearest, alpha, local);
    paint(&nearest)
}

pub(super) fn svg_fill_path(
    dest: &mut t::PixmapMut<'_>,
    shape: &t::Path,
    ink: &t::Paint<'_>,
    rule: t::FillRule,
    transform: t::Transform,
) -> Option<()> {
    let paint = svg_paint(ink, transform)?;
    let whole = path(shape, rule);
    let contours = core::cell::OnceCell::new();
    tiled(dest, transform, *whole.bounds(), |canvas, tile| {
        let part = tile.and_then(|tile| {
            contours.get_or_init(|| TileContours::new(shape, transform)).as_ref().map(|c| c.path(tile, whole.fill_type()))
        });
        match part {
            Some(TilePath::Empty) => {}
            Some(TilePath::Subset(part)) => {
                canvas.draw_path(&part, &paint);
            }
            Some(TilePath::Whole) | None => {
                canvas.draw_path(&whole, &paint);
            }
        }
    })
}

pub(super) fn svg_stroke_path(
    dest: &mut t::PixmapMut<'_>,
    shape: &t::Path,
    ink: &t::Paint<'_>,
    stroke: &t::Stroke,
    transform: t::Transform,
) -> Option<()> {
    let (paint, shape, pad) = self::stroke(shape, svg_paint(ink, transform)?, stroke, transform)?;
    tiled(dest, transform, shape.bounds().with_outset((pad + 1., pad + 1.)), |canvas, _| {
        canvas.draw_path(&shape, &paint);
    })
}

pub(super) fn draw_pixmap(
    dest: &mut t::PixmapMut<'_>,
    (x, y): (i32, i32),
    src: t::PixmapRef<'_>,
    ink: &t::PixmapPaint,
    transform: t::Transform,
    clip: Option<&t::Mask>,
) -> Option<()> {
    let image = image(src)?;
    let mut paint = s::Paint::default();
    paint
        .set_blend_mode(blend(ink.blend_mode))
        .set_alpha_f(ink.opacity.clamp(0., 1.));
    let clip = clip.map(|mask| (mask, Some(s::Rect::from_xywh(x as f32, y as f32, src.width() as f32, src.height() as f32))));
    canvas(dest, transform, clip, |canvas| {
        canvas.draw_image_with_sampling_options(
            &image,
            (x as f32, y as f32),
            sampling(ink.quality),
            Some(&paint),
        );
    })
}

pub(super) fn apply_mask(dest: &mut t::PixmapMut<'_>, mask: &t::Mask) -> Option<()> {
    if (mask.width(), mask.height()) != (dest.width(), dest.height()) {
        return None;
    }
    let Some(bounds) = mask.storage_bounds() else { dest.data_mut().fill(0); return Some(()) };
    let shader = mask_shader(mask, bounds)?;
    let mut paint = s::Paint::default();
    paint.set_blend_mode(s::BlendMode::DstIn);
    canvas(dest, t::Transform::identity(), None, |canvas| {
        paint.set_shader(shader);
        canvas.draw_paint(&paint);
    })
}

fn color_filter(rows: [[f32; 4]; 3], amount: f32, alpha: f32) -> s::ColorFilter {
    let mut matrix = [0.; 20];
    for (i, row) in rows.into_iter().enumerate() {
        for (j, value) in row[..3].iter().enumerate() {
            matrix[i * 5 + j] = amount * value + if i == j { 1. - amount } else { 0. };
        }
        matrix[i * 5 + 4] = amount * row[3];
    }
    matrix[18] = alpha;
    s::color_filters::matrix_row_major(&matrix, None)
}

const MAX_COLOR_FILTERS: usize = 32;

pub(crate) fn color_filters(
    pixmap: &mut t::Pixmap,
    filters: impl Iterator<Item = Option<([[f32; 4]; 3], f32, f32)>>,
) -> Option<()> {
    let mut composed = None;
    for (index, filter) in filters.enumerate() {
        if index == MAX_COLOR_FILTERS {
            return None;
        }
        let (rows, amount, alpha) = filter?;
        let filter = color_filter(rows, amount, alpha);
        composed = Some(match composed {
            Some(previous) => filter.composed(previous)?,
            None => filter,
        });
    }
    let mut paint = s::Paint::default();
    paint.set_color_filter(composed?);
    paint.set_blend_mode(s::BlendMode::Src);
    let source = image(pixmap.as_ref())?;
    canvas(
        &mut pixmap.as_mut(),
        t::Transform::identity(),
        None,
        |canvas| {
            canvas.draw_image(&source, (0., 0.), Some(&paint));
        },
    )
}

fn image_filter(pixmap: &mut t::Pixmap, filter: s::ImageFilter) -> Option<()> {
    let source = image(pixmap.as_ref())?;
    let mut paint = s::Paint::default();
    paint.set_image_filter(filter);
    canvas(
        &mut pixmap.as_mut(),
        t::Transform::identity(),
        None,
        |canvas| {
            canvas.clear(s::Color::TRANSPARENT);
            canvas.draw_image(&source, (0., 0.), Some(&paint));
        },
    )
}

pub(crate) fn blur(pixmap: &mut t::Pixmap, [x, y]: [f32; 2]) -> Option<()> {
    image_filter(
        pixmap,
        s::image_filters::blur((x, y), s::TileMode::Decal, None, None)?,
    )
}

pub(crate) fn drop_shadow(
    pixmap: &mut t::Pixmap,
    offset: (f32, f32),
    [x, y]: [f32; 2],
    [r, g, b, a]: [u8; 4],
) -> Option<()> {
    let color = s::Color::from_argb(a, r, g, b);
    image_filter(
        pixmap,
        s::image_filters::drop_shadow(offset, (x, y), s::Color4f::from(color), None, None, None)?,
    )
}

pub(crate) fn blur_mask(mask: &mut t::Mask, sigma: f32) -> Option<()> {
    let filter = s::image_filters::blur((sigma, sigma), s::TileMode::Decal, None, None)?;
    let Some(bounds) = mask.storage_bounds() else { return Some(()) };
    let source = mask_image(mask, bounds)?;
    let info = info(mask.width(), mask.height(), s::ColorType::Alpha8)?;
    let mut surface = s::surfaces::wrap_pixels(&info, mask.data_mut(), info.min_row_bytes(), None)?;
    let canvas = surface.canvas();
    let mut paint = s::Paint::default();
    paint.set_image_filter(filter);
    canvas.clear(s::Color::TRANSPARENT);
    canvas.draw_image(&source, (bounds.x() as f32, bounds.y() as f32), Some(&paint));
    Some(())
}

#[derive(Default)]
pub(crate) struct GlyphFaces {
    faces: std::collections::HashMap<cosmic_text::fontdb::ID, Option<s::Typeface>>,
    bytes: usize,
}

impl GlyphFaces {
    fn face(
        &mut self,
        fonts: &mut cosmic_text::FontSystem,
        id: cosmic_text::fontdb::ID,
    ) -> Option<s::Typeface> {
        if let Some(face) = self.faces.get(&id) {
            return face.clone();
        }
        let index = fonts.db().face(id)?.index;
        let font = fonts.get_font(id)?;
        let bytes = font.data().len();
        if self.faces.len() == 16 || bytes > (16 << 20) - self.bytes {
            return None;
        }
        let tables = font.rustybuzz().tables();
        let face = if tables.colr.is_some()
            || tables.svg.is_some()
            || tables.sbix.is_some()
            || tables.cbdt.is_some()
            || tables.bdat.is_some()
            || tables.ebdt.is_some()
        {
            None
        } else {
            let manager = s::FontMgr::custom_empty().unwrap_or_else(s::FontMgr::new);
            manager.new_from_data(s::Data::new_copy(font.data()), index)
        };
        if face.is_some() {
            self.bytes += bytes;
        }
        self.faces.insert(id, face.clone());
        face
    }

    pub(crate) fn draw<'a>(
        &mut self,
        pixmap: &mut t::Pixmap,
        fonts: &mut cosmic_text::FontSystem,
        glyphs: impl Iterator<Item = (&'a cosmic_text::LayoutGlyph, (f32, f32))>,
        scale: f32,
        default: cosmic_text::Color,
        clip: Option<(f32, f32, f32, f32)>,
    ) -> Option<()> {
        let mut glyphs = glyphs.peekable();
        let &(first, _) = glyphs.peek()?;
        let rgba = first.color_opt.unwrap_or(default);
        let mut ids = Vec::new();
        let mut positions = Vec::new();
        for (glyph, (x, y)) in glyphs {
            if glyph.font_id != first.font_id
                || glyph.font_size != first.font_size
                || glyph.font_is_variable
                || !glyph.cache_key_flags.is_empty()
                || glyph.color_opt.unwrap_or(default) != rgba
            {
                return None;
            }
            ids.push(glyph.glyph_id);
            positions.push(s::Point::new(x, y));
        }
        let face = self.face(fonts, first.font_id)?;
        let mut font = s::Font::new(face, first.font_size * scale);
        font.set_edging(s::font::Edging::AntiAlias)
            .set_hinting(s::FontHinting::Normal)
            .set_force_auto_hinting(true)
            .set_subpixel(true);
        let mut paint = s::Paint::default();
        paint.set_color(s::Color::from_argb(rgba.a(), rgba.r(), rgba.g(), rgba.b()));
        canvas(
            &mut pixmap.as_mut(),
            t::Transform::identity(),
            None,
            |canvas| {
                if let Some((left, top, right, bottom)) = clip {
                    canvas.clip_rect(s::Rect::new(left, top, right, bottom), None, false);
                }
                canvas.draw_glyphs_at(&ids, positions.as_slice(), (0., 0.), &font, &paint);
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" {
        #[link_name = "_ZN6SkOpts28raster_pipeline_highp_strideE"]
        static HIGHP_STRIDE: usize;
    }

    #[test]
    fn skia_selects_its_raster_pipeline_level_from_the_cpu() {
        let before = unsafe { HIGHP_STRIDE };
        assert_eq!(before, 4);
        assert!(crate::raster::Class::ColorFilters.backend() == crate::raster::Backend::Skia);
        let after = unsafe { HIGHP_STRIDE };
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        let level3 = is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
            && is_x86_feature_detected!("f16c") && is_x86_feature_detected!("bmi1")
            && is_x86_feature_detected!("bmi2");
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        let level3 = false;
        assert_eq!(after >= 8, level3);
    }

    #[test]
    fn image_minification_selects_a_decode_level_that_fits_both_axes() {
        let pixels: Vec<u8> = (0..48).flat_map(|n| {
            let gray = if (n / 6 + n % 6) % 2 == 0 { 255 } else { 0 };
            [gray, gray, gray, 255]
        }).collect();
        let anisotropic = t::IntSize::from_wh(4, 3).unwrap();
        let auto = resize_image(pixels.clone(), (6, 8), anisotropic, false, false).unwrap();
        let bilinear = resize_image(pixels.clone(), (6, 8), anisotropic, false, true).unwrap();
        assert_eq!(auto.data(), bilinear.data());

        let reduced = resize_image(pixels, (6, 8), t::IntSize::from_wh(2, 3).unwrap(), false, false).unwrap();
        assert!(reduced.data().chunks_exact(4).all(|p| p[0] == 127 && p[3] == 255));
    }

    #[test]
    fn draw_wraps_premultiplied_rgba_and_uses_destination_stride() {
        let mut pixmap = t::Pixmap::new(3, 2).unwrap();
        let mut paint = t::Paint::default();
        paint.set_color_rgba8(218, 40, 76, 128);
        paint.blend_mode = t::BlendMode::Source;
        let rect = t::Rect::from_xywh(1., 0., 1., 1.).unwrap();
        fill_rect(
            &mut pixmap.as_mut(),
            rect,
            &paint,
            t::Transform::from_translate(0., 1.),
            None,
        )
        .unwrap();
        assert_eq!(
            pixmap.data(),
            &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 109, 20, 38, 128, 0, 0, 0, 0]
        );
    }

    #[test]
    fn clip_coverage_stays_in_device_coordinates() {
        let mut pixmap = t::Pixmap::new(3, 1).unwrap();
        let mut mask = t::Mask::new(3, 1).unwrap();
        mask.data_mut().copy_from_slice(&[255, 128, 0]);
        let mut paint = t::Paint::default();
        paint.set_color_rgba8(255, 128, 64, 255);
        let rect = t::Rect::from_xywh(0., 0., 2., 1.).unwrap();
        fill_rect(
            &mut pixmap.as_mut(),
            rect,
            &paint,
            t::Transform::from_translate(1., 0.),
            Some(&mask),
        )
        .unwrap();
        assert_eq!(pixmap.data(), &[0, 0, 0, 0, 128, 64, 32, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn cropped_alpha_image_matches_full_device_image() {
        let size = t::IntSize::from_wh(29, 17).unwrap();
        let bounds = t::IntRect::from_xywh(9, 6, 3, 2).unwrap();
        let mask = t::Mask::from_region(vec![34, 255, 200, 0, 127, 60], size, bounds).unwrap();
        let dense = t::Mask::from_vec(mask.data().to_vec(), size).unwrap();
        let draw = |mask: &t::Mask| {
            let mut dst = t::Pixmap::new(size.width(), size.height()).unwrap();
            dst.fill(t::Color::from_rgba8(80, 36, 140, 208));
            let mut paint = t::Paint::default();
            paint.set_color_rgba8(255, 128, 64, 205);
            fill_rect(&mut dst.as_mut(), t::Rect::from_xywh(1.25, 2.5, 14., 13.).unwrap(),
                &paint, t::Transform::from_translate(1., -1.), Some(mask)).unwrap();
            apply_mask(&mut dst.as_mut(), mask).unwrap();
            dst
        };
        assert_eq!(draw(&mask).data(), draw(&dense).data());
    }

    #[test]
    fn clipped_diagonals_keep_full_device_antialiasing() {
        let size = t::IntSize::from_wh(128, 96).unwrap();
        let bounds = t::IntRect::from_xywh(15, 24, 93, 48).unwrap();
        let mask = t::Mask::from_region(vec![255; 93 * 48], size, bounds).unwrap();
        let dense = t::Mask::from_vec(mask.data().to_vec(), size).unwrap();
        let mut expected = t::Pixmap::new(size.width(), size.height()).unwrap();
        expected.fill(t::Color::from_rgba8(203, 181, 145, 255));
        let mut actual = expected.clone();
        let mut ink = t::Paint::default();
        ink.set_color_rgba8(120, 100, 70, 31);
        ink.anti_alias = true;
        for x in (-50..128).step_by(7) {
            let mut line = t::PathBuilder::new();
            line.move_to(x as f32, 24.);
            line.line_to(x as f32 + 48., 72.);
            let shape = line.finish().unwrap().stroke(&t::Stroke::default(), 1.).unwrap();
            let native = path(&shape, t::FillRule::Winding);
            let clip = mask_shader(&dense, size.to_int_rect(0, 0)).unwrap();
            canvas(&mut expected.as_mut(), t::Transform::identity(), None, |c| {
                c.clip_shader(clip, None);
                c.draw_path(&native, &paint(&ink).unwrap());
            }).unwrap();
            fill_path(&mut actual.as_mut(), &shape, &ink, t::FillRule::Winding,
                t::Transform::identity(), Some(&mask)).unwrap();
        }
        assert_eq!(actual.data(), expected.data());
    }

    #[test]
    fn raster_tiles_follow_the_chrome_tile_grid() {
        let full: Vec<_> = raster_tiles(1920, 1080, 0, 1920).collect();
        assert_eq!(full, [(0, 255), (255, 509), (509, 763), (763, 1017), (1017, 1271), (1271, 1525), (1525, 1779), (1779, 1920)]);
        assert_eq!(raster_tiles(1920, 1080, 600, 700).collect::<Vec<_>>(), [(509, 763)]);
        assert_eq!(raster_tiles(300, 200, 0, 300).collect::<Vec<_>>(), [(0, 300)]);
        assert_eq!(raster_tiles(960, 120, 0, 960).collect::<Vec<_>>(), [(0, 511), (511, 960)]);
    }

    #[test]
    fn long_svg_curves_are_cut_at_raster_tile_edges() {
        let mut builder = t::PathBuilder::new();
        builder.move_to(12., 30.);
        builder.quad_to(468., 22., 939., 32.);
        builder.line_to(934., 70.);
        builder.quad_to(474., 82., 17., 70.);
        builder.close();
        let shape = builder.finish().unwrap();
        let mut ink = t::Paint::default();
        ink.set_color_rgba8(214, 160, 94, 255);
        let mut tiled = t::Pixmap::new(960, 390).unwrap();
        svg_fill_path(&mut tiled.as_mut(), &shape, &ink, t::FillRule::Winding, t::Transform::identity()).unwrap();
        let mut whole = t::Pixmap::new(960, 390).unwrap();
        fill_path(&mut whole.as_mut(), &shape, &ink, t::FillRule::Winding, t::Transform::identity(), None).unwrap();
        assert_ne!(tiled.data(), whole.data());
        let mut reference = t::Pixmap::new(960, 390).unwrap();
        let info = info(960, 390, s::ColorType::RGBA8888).unwrap();
        let mut surface = s::surfaces::wrap_pixels(&info, reference.data_mut(), info.min_row_bytes(), None).unwrap();
        let (sk_paint, sk_path) = (paint(&ink).unwrap(), path(&shape, t::FillRule::Winding));
        for (left, right) in [(0, 255), (255, 509), (509, 763), (763, 960)] {
            let canvas = surface.canvas();
            canvas.save();
            canvas.clip_irect(s::IRect::new(left, 0, right, 255), s::ClipOp::Intersect);
            canvas.draw_path(&sk_path, &sk_paint);
            canvas.restore();
        }
        drop(surface);
        assert_eq!(tiled.data(), reference.data());
    }

    fn tile_reference(shape: &t::Path, ink: &t::Paint<'_>, rule: t::FillRule, transform: t::Transform, (width, height): (u32, u32)) -> t::Pixmap {
        let mut reference = t::Pixmap::new(width, height).unwrap();
        let info = info(width, height, s::ColorType::RGBA8888).unwrap();
        let mut surface = s::surfaces::wrap_pixels(&info, reference.data_mut(), info.min_row_bytes(), None).unwrap();
        let (sk_paint, sk_path) = (paint(ink).unwrap(), path(shape, rule));
        for (top, bottom) in raster_tiles(height, width, 0, height) {
            for (left, right) in raster_tiles(width, height, 0, width) {
                let canvas = surface.canvas();
                canvas.save();
                canvas.clip_irect(s::IRect::new(left, top, right, bottom), s::ClipOp::Intersect);
                canvas.set_matrix(&s::M44::from(matrix(transform)));
                canvas.draw_path(&sk_path, &sk_paint);
                canvas.restore();
            }
        }
        drop(surface);
        reference
    }

    #[test]
    fn tiles_receive_only_contours_that_can_emit_edges_in_them() {
        let mut builder = t::PathBuilder::new();
        for x in [20., 140., 240., 300., 420., 600.] {
            builder.push_rect(t::Rect::from_xywh(x, 40., 30., 20.).unwrap());
        }
        builder.push_rect(t::Rect::from_xywh(20., 400., 30., 20.).unwrap());
        let contours = TileContours::new(&builder.finish().unwrap(), t::Transform::identity()).unwrap();
        assert_eq!(contours.select(s::IRect::new(0, 0, 255, 255)), [0, 1, 2]);
        assert_eq!(contours.select(s::IRect::new(255, 0, 509, 255)), [2, 3, 4]);
        assert_eq!(contours.select(s::IRect::new(509, 0, 763, 255)), [5]);
        assert_eq!(contours.select(s::IRect::new(0, 255, 255, 509)), [6]);
        assert!(matches!(contours.path(s::IRect::new(509, 255, 763, 509), s::PathFillType::Winding), TilePath::Empty));
        let TilePath::Subset(part) = contours.path(s::IRect::new(509, 0, 763, 255), s::PathFillType::Winding) else { panic!() };
        assert_eq!(part.bounds(), &s::Rect::new(20., 40., 630., 420.));
    }

    #[test]
    fn svg_fills_give_each_tile_the_same_edges_as_the_whole_path() {
        let mut seed = 0x9e37_79b9_u32;
        let mut next = move |low: f32, high: f32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            low + (high - low) * (seed % 10_000) as f32 / 10_000.
        };
        let size = (800, 300);
        let mut ink = t::Paint::default();
        ink.set_color_rgba8(30, 60, 140, 230);
        ink.anti_alias = true;
        let mut checked = 0;
        for case in 0..48 {
            let mut builder = t::PathBuilder::new();
            let baseline = [next(10., 290.), next(10., 290.)];
            let height = next(6., 40.);
            for glyph in 0..(8 + case % 24) {
                let (x, y) = (next(-20., 800.), if glyph % 3 == 0 { baseline[0] } else { baseline[1] });
                let (top, wide) = (if glyph % 2 == 0 { y - height } else { y - next(2., height) }, next(4., 30.));
                builder.move_to(x, y);
                match glyph % 4 {
                    0 => {
                        builder.quad_to(x - wide * 0.3, (y + top) * 0.5, x, top);
                        builder.line_to(x + wide, top);
                        builder.cubic_to(x + wide * 1.4, top + 2., x + wide * 1.2, y + 3., x + wide, y);
                    }
                    1 => {
                        builder.line_to(x + wide * 0.5, top);
                        builder.line_to(x + wide, y);
                        builder.line_to(x + wide * 0.5, (y + top) * 0.5);
                    }
                    2 => {
                        builder.cubic_to(x + wide, y, x - wide * 0.5, top, x + wide * 0.5, top);
                        builder.quad_to(x + wide * 2., (y + top) * 0.5, x + wide * 0.2, y - 1.);
                    }
                    _ => {
                        builder.line_to(x, top);
                        builder.line_to(x + wide, top);
                        builder.line_to(x + wide, y);
                    }
                }
                builder.close();
            }
            if case % 5 == 0 {
                builder.push_rect(t::Rect::from_xywh(next(0., 200.), next(0., 100.), next(300., 600.), next(20., 200.)).unwrap());
            }
            let shape = builder.finish().unwrap();
            let transform = match case % 4 {
                0 => t::Transform::identity(),
                1 => t::Transform::from_translate(next(-3., 3.), next(-3., 3.)),
                2 => t::Transform::from_row(1.13, 0.07, -0.11, 0.92, next(-9., 9.), next(-9., 9.)),
                _ => t::Transform::from_scale(0.75, 1.25),
            };
            let rule = if case % 3 == 0 { t::FillRule::EvenOdd } else { t::FillRule::Winding };
            let mut actual = t::Pixmap::new(size.0, size.1).unwrap();
            svg_fill_path(&mut actual.as_mut(), &shape, &ink, rule, transform).unwrap();
            assert_eq!(actual.data(), tile_reference(&shape, &ink, rule, transform, size).data(), "case {case}");
            checked += 1;
        }
        assert_eq!(checked, 48);
    }

    #[test]
    fn translated_svg_patterns_sample_nearest_like_tiny_skia() {
        let mut tile = t::Pixmap::new(16, 16).unwrap();
        for (index, pixel) in tile.pixels_mut().iter_mut().enumerate() {
            let value = (index * 37 % 251) as u8;
            *pixel = t::ColorU8::from_rgba(value, 255 - value, value / 2, 255).premultiply();
        }
        let mut ink = t::Paint::default();
        ink.shader = t::Pattern::new(tile.as_ref(), t::SpreadMode::Repeat, t::FilterQuality::Bicubic, 1., t::Transform::from_translate(0.37, 0.61));
        let shape = t::PathBuilder::from_rect(t::Rect::from_xywh(0., 0., 32., 32.).unwrap());
        let mut expected = t::Pixmap::new(32, 32).unwrap();
        expected.fill_path(&shape, &ink, t::FillRule::Winding, t::Transform::identity(), None);
        let mut svg = t::Pixmap::new(32, 32).unwrap();
        svg_fill_path(&mut svg.as_mut(), &shape, &ink, t::FillRule::Winding, t::Transform::identity()).unwrap();
        assert_eq!(svg.data(), expected.data());
        let mut cubic = t::Pixmap::new(32, 32).unwrap();
        fill_path(&mut cubic.as_mut(), &shape, &ink, t::FillRule::Winding, t::Transform::identity(), None).unwrap();
        assert_ne!(cubic.data(), expected.data());
    }

    #[test]
    fn alpha_mask_modulates_existing_pixels() {
        let mut pixmap = t::Pixmap::new(3, 1).unwrap();
        pixmap.fill(t::Color::from_rgba8(255, 128, 64, 255));
        let mut mask = t::Mask::new(3, 1).unwrap();
        mask.data_mut().copy_from_slice(&[255, 128, 0]);
        apply_mask(&mut pixmap.as_mut(), &mask).unwrap();
        assert_eq!(
            pixmap.data(),
            &[255, 128, 64, 255, 128, 64, 32, 128, 0, 0, 0, 0]
        );
    }
}
