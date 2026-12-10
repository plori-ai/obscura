use super::*;
use crate::style::image_values::{GradientImage, ImageSource};
use tiny_skia::Mask;

#[derive(Clone, Copy, Default)]
pub(super) struct Attachment<'a> {
    pub canvas: Option<CanvasArea>,
    pub canvas_root: Option<&'a crate::LayoutStyle>,
    pub fixed_containing_block: bool,
    pub surface_offset: (f32,f32),
    pub local: Option<((f32,f32),(f32,f32))>,
    pub dither_offset: (i32, i32),
    pub opacity: Option<f32>,
}

#[derive(Clone, Copy)]
pub(super) struct CanvasArea {
    pub bounds: crate::Rect,
    pub clip: crate::Rect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TileAxis {
    offset: f32,
    length: f32,
    step: f32,
    repeat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GradientSamples {
    axes: (TileAxis, TileAxis),
    origin: (usize, usize),
    scale: f32,
}

impl GradientSamples {
    pub(super) fn x(self, x: usize) -> Option<f32> {
        self.axes.0.sample_position(((x + self.origin.0) as f32 + 0.5) / self.scale)
    }

    pub(super) fn y(self, y: usize) -> Option<f32> {
        self.axes.1.sample_position(((y + self.origin.1) as f32 + 0.5) / self.scale)
    }
}

impl TileAxis {
    fn new(start: f32, area: f32, length: f32, offset: f32, mode: &str) -> Self {
        let count = (area / length).floor();
        if mode == "space" && count >= 2.0 {
            Self {
                offset: start,
                length,
                step: (area - length) / (count - 1.0),
                repeat: true,
            }
        } else {
            Self {
                offset: start + offset,
                length,
                step: length,
                repeat: matches!(mode, "repeat" | "round"),
            }
        }
    }
    fn sample(self, p: f32) -> Option<f32> {
        self.sample_position(p).map(|t| t / self.length)
    }
    fn needs_repetition(self, start: f32, extent: f32) -> bool {
        self.repeat && (start < self.offset || start + extent > self.offset + self.length)
    }
    fn sample_position(self, p: f32) -> Option<f32> {
        let mut t = p - self.offset;
        if self.repeat {
            t = t.rem_euclid(self.step)
        }
        (t >= 0.0 && t < self.length).then_some(t)
    }

    fn cache_sampling(self, first: i32, end: i32, scale: f32) -> Option<super::layers::GradientAxis> {
        let sample = |i| (i as f32 + 0.5) / scale - self.offset;
        let start = sample(first);
        let last = sample(end - 1);
        if !(start >= 0. && last < self.length && (!self.repeat || last < self.step)) {
            return None;
        }
        // Below 2^23, differences of integer origins and half-pixel centers are exact.
        if scale == 1. && self.offset.fract() == 0. && end < 1 << 23 && last < (1 << 23) as f32 {
            Some(super::layers::GradientAxis::PixelAligned(start))
        } else {
            Some(super::layers::GradientAxis::Device { first, offset: self.offset })
        }
    }
}

pub(super) fn bounds(box_name: &str, rect: &crate::Rect, style: &crate::LayoutStyle) -> crate::Rect {
    let b = style.border;
    let p = style.padding;
    let inset = match box_name {
        "content-box" | "fill-box" => crate::Sides {
            top: b.top + p.top,
            right: b.right + p.right,
            bottom: b.bottom + p.bottom,
            left: b.left + p.left,
        },
        "padding-box" => crate::Sides {
            top: b.top,
            right: b.right,
            bottom: b.bottom,
            left: b.left,
        },
        _ => return *rect,
    };
    inset_rect(rect, inset)
}

// Blink paints a border-box image layer only inside the border edges that fully obscure it (BackgroundImageGeometry::ComputeDestRectAdjustments).
fn unobscured_border_box(rect: &crate::Rect, style: &crate::LayoutStyle) -> crate::Rect {
    if style.border_image_css.as_deref().is_some_and(|value| !value.trim().eq_ignore_ascii_case("none"))
        || style.border_shape.is_some() || style.corner_shapes.is_some() || style.border_collapse == Some(true)
        || !style.used_border_radii(rect.width, rect.height).resolve(rect.width, rect.height).is_zero()
    {
        return *rect;
    }
    let model = style.border_model;
    let hidden_by = |width: f32, side: crate::BorderStyle, color: Option<crate::color::CssColor>| {
        let opaque = color.or(style.border_color).or(style.color).unwrap_or(crate::color::BLACK).to_rgba8()[3] == 255;
        if width > 0. && opaque && !matches!(side, crate::BorderStyle::None | crate::BorderStyle::Hidden
            | crate::BorderStyle::Dotted | crate::BorderStyle::Dashed | crate::BorderStyle::Double) { width } else { 0. }
    };
    let b = style.border;
    inset_rect(rect, crate::Sides {
        top: hidden_by(b.top, model.styles.top, model.colors.top),
        right: hidden_by(b.right, model.styles.right, model.colors.right),
        bottom: hidden_by(b.bottom, model.styles.bottom, model.colors.bottom),
        left: hidden_by(b.left, model.styles.left, model.colors.left),
    })
}

fn layer_value<'a>(
    style: &'a crate::LayoutStyle,
    key: &str,
    index: usize,
    initial: &'a str,
) -> &'a str {
    let Some(list) = style.image_longhands.as_ref().and_then(|map| map.get(key)) else {
        return initial;
    };
    if !list.contains(',') { return list; }
    let values = crate::style::split_top_level(list, ',');
    values[index % values.len()].trim()
}

pub(super) fn color_clip(style: &crate::LayoutStyle) -> crate::BackgroundClip {
    let Some(values) = style.image_longhands.as_deref() else { return style.background_clip; };
    let clip = values.get("background-clip");
    let attachment = values.get("background-attachment");
    if clip.is_none() && attachment.is_none() { return style.background_clip; }
    let bottom = crate::style::image_values::layer_count(style.background_image_css.as_deref()).saturating_sub(1);
    let value = layer_value(style, "background-clip", bottom, "border-box");
    match value {
        "border-box" if (style.clips_overflow_x() || style.clips_overflow_y()) &&
            layer_value(style, "background-attachment", bottom, "scroll") == "local" => crate::BackgroundClip::PaddingBox,
        "padding-box" => crate::BackgroundClip::PaddingBox,
        "content-box" => crate::BackgroundClip::ContentBox,
        "text" => crate::BackgroundClip::Text,
        _ => crate::BackgroundClip::BorderBox,
    }
}

pub(super) fn natural_size(source: &ImageSource, base: Option<&str>, cache: &mut RenderResourceCache) -> Option<(f32, f32)> {
    let ImageSource::Url(url, density) = source else { return None };
    let bytes = fetch_bytes(url, base, cache)?;
    let (width, height) = image_intrinsic_dimensions(&bytes)?;
    let density = if *density > 0.0 && !is_svg(&bytes) { *density } else { 1.0 };
    Some((width / density, height / density))
}

pub(crate) fn tile(
    source: &ImageSource,
    logical_size: (f32, f32),
    raster_size: (u32, u32),
    base: Option<&str>,
    cache: &mut RenderResourceCache,
    style: &crate::LayoutStyle,
    rem: f32,
    viewport: (f32, f32),
) -> Option<Arc<Pixmap>> {
    let (w, h) = bounded_raster_size(raster_size.0, raster_size.1);
    match source {
        ImageSource::None => None,
        ImageSource::CrossFade(parts) => {
            let mut image = Pixmap::new(w, h)?;
            for (part, weight) in parts {
                let Some(layer) = tile(part, logical_size, (w, h), base, cache, style, rem, viewport) else {
                    continue;
                };
                let options = tiny_skia::PixmapPaint {
                    opacity: *weight,
                    blend_mode: tiny_skia::BlendMode::Plus,
                    ..Default::default()
                };
                image.draw_pixmap(
                    0,
                    0,
                    layer.as_ref().as_ref(),
                    &options,
                    Transform::from_scale(
                        w as f32 / layer.width() as f32,
                        h as f32 / layer.height() as f32,
                    ),
                    None,
                );
            }
            Some(Arc::new(image))
        }
        ImageSource::Solid([r, g, b, a]) => {
            let mut image = Pixmap::new(1, 1)?;
            image.fill(Color::from_rgba8(*r, *g, *b, *a));
            Some(Arc::new(image))
        }
        ImageSource::Url(url, _) => {
            let bytes = fetch_bytes(url, base, cache)?;
            if is_svg(&bytes) {
                return render_svg(&bytes, w, h).map(Arc::new);
            }
            let key = cache.resolved_url(url, base)?;
            cache.raster_paint(&key, bytes, w, h)
        }
        ImageSource::Gradient(gradient) => {
            let key = super::layers::GradientTile {
                inputs: gradient_inputs(gradient, style, logical_size, rem, viewport),
                raster: (w, h),
                direct: None,
            };
            cache.layers.gradient(key, || {
                let gradient = gradient.with_container_lengths(style.image_container_bases);
                let mut image = Pixmap::new(w, h)?;
                let (width, height) = logical_size;
                let rect = crate::Rect { x: 0.0, y: 0.0, width, height };
                if let Some(center) = gradient_center(&gradient, &rect, style, rem, viewport) {
                    gradient_ramp::paint(&mut image, &gradient, &rect, center, style.font_size.unwrap_or(16.), rem, viewport);
                }
                Some(image)
            })
        }
    }
}

fn gradient_inputs(
    gradient: &GradientImage,
    style: &crate::LayoutStyle,
    logical: (f32, f32),
    rem: f32,
    viewport: (f32, f32),
) -> super::layers::GradientInputs {
    super::layers::GradientInputs {
        gradient: gradient.clone(),
        logical,
        font_size: style.font_size.unwrap_or(16.),
        dark: style.color_scheme_dark,
        line_height: (!gradient.center.is_empty()).then(|| crate::inline::used_line_height(style)),
        container_bases: style.image_container_bases,
        rem,
        viewport,
    }
}

fn opaque_gradient_tile(
    gradient: &GradientImage,
    style: &crate::LayoutStyle,
    logical: (f32, f32),
    center: (f32, f32),
    (x_axis, y_axis): (TileAxis, TileAxis),
    scale: f32,
    bounds: tiny_skia::IntRect,
    dither_offset: (i32, i32),
    rem: f32,
    viewport: (f32, f32),
    cache: &mut RenderResourceCache,
) -> Option<Arc<Pixmap>> {
    use super::layers::{GradientSampling, GradientTile};

    let phase = (
        bounds.x().wrapping_sub(dither_offset.0) as usize & 7,
        bounds.y().wrapping_sub(dither_offset.1) as usize & 7,
    );
    let direct = GradientSampling {
        x: x_axis.cache_sampling(bounds.x(), bounds.right(), scale)?,
        y: y_axis.cache_sampling(bounds.y(), bounds.bottom(), scale)?,
        scale,
        phase,
    };
    let raster = (bounds.width(), bounds.height());
    let em = style.font_size.unwrap_or(16.);
    let key = GradientTile {
        inputs: gradient_inputs(gradient, style, logical, rem, viewport),
        raster,
        direct: Some(direct),
    };
    cache.layers.gradient(key, || {
        let mut image = Pixmap::new(raster.0, raster.1)?;
        let rect = crate::Rect { x: 0., y: 0., width: logical.0, height: logical.1 };
        let tile_bounds = tiny_skia::IntRect::from_xywh(0, 0, raster.0, raster.1)?;
        gradient_ramp::composite(
            &mut image, gradient, &rect, center, em, rem, viewport, tile_bounds,
            None, (-(phase.0 as i32), -(phase.1 as i32)), 1.,
            GradientSamples { axes: (x_axis, y_axis), origin: (bounds.x() as usize, bounds.y() as usize), scale },
        ).then_some(image)
    })
}

fn copy_opaque_gradient(dest: &mut Pixmap, image: &Pixmap, bounds: tiny_skia::IntRect) {
    let width = dest.width() as usize;
    let start = bounds.y() as usize * width + bounds.x() as usize;
    let tile_width = image.width() as usize;
    let end = start + (image.height() as usize - 1) * width + tile_width;
    for (dest, source) in dest.pixels_mut()[start..end].chunks_mut(width)
        .zip(image.pixels().chunks_exact(tile_width))
    {
        dest[..tile_width].copy_from_slice(source);
    }
    crate::recording::opaque_copy(dest, image.as_ref(), bounds.x(), bounds.y(), bounds);
}

pub(super) fn separate_color(style: &crate::LayoutStyle) -> Option<[u8; 4]> {
    style.background_rgba().filter(|_| style.background_images.is_none() || !crate::style::image_values::blends_background(style))
}

pub(super) fn paint_blended(
    pixmap: &mut Pixmap, rect: &crate::Rect, attachment: Attachment, style: &crate::LayoutStyle,
    positioning: Option<(crate::Rect, &crate::LayoutStyle)>, sources: &[ImageSource],
    base: Option<&str>, cache: &mut RenderResourceCache, rem: f32,
    viewport: (f32, f32), external_clip: Option<&tiny_skia::Mask>, scale: f32,
) {
    let canvas = attachment.canvas;
    let bounds = canvas.map_or(*rect, |canvas| canvas.clip);
    let x = (bounds.x * scale).floor().max(0.) as i32;
    let y = (bounds.y * scale).floor().max(0.) as i32;
    let right = ((bounds.x + bounds.width) * scale).ceil().min(pixmap.width() as f32) as i32;
    let bottom = ((bounds.y + bounds.height) * scale).ceil().min(pixmap.height() as f32) as i32;
    let Some(crop) = tiny_skia::IntRect::from_ltrb(x, y, right, bottom) else { return; };
    let Some(mut group) = Pixmap::new(crop.width(), crop.height()) else { return; };
    let origin = (x as f32 / scale, y as f32 / scale);
    let local_rect = |rect: crate::Rect| crate::Rect { x: rect.x - origin.0, y: rect.y - origin.1, ..rect };
    let local = local_rect(*rect);
    if let Some([r, g, b, a]) = style.background_rgba() {
        let color = Color::from_rgba8(r, g, b, a);
        if canvas.is_some() {
            group.fill(color);
        } else {
            let geometry = background_geometry(&local, style);
            let mask = color_border_area_mask(&group, &local, style, None, scale, rem, viewport);
            let contours = border_shape::Contours::for_box(style, &local, rem, viewport);
            let path = match &contours {
                Some(shape) => shape.background_path(color_clip(style), mask.is_some(), style, scale),
                None => background_clip_path(geometry),
            };
            if let Some(path) = path {
                let mut paint = Paint::default();
                paint.set_color(color);
                paint.anti_alias = contours.is_some() || !geometry.clip_radii.is_zero();
                group.fill_path(&path, &paint, FillRule::Winding, raster_transform(scale), mask.as_ref());
            }
        }
    }
    let positioning = positioning.map(|(rect, owner)| (local_rect(rect), owner));
    let attachment = Attachment {
        canvas: canvas.map(|canvas| CanvasArea {
            bounds: local_rect(canvas.bounds),
            clip: paint_surface_rect(&group, scale),
        }),
        dither_offset: if canvas.is_some() {
            (attachment.dither_offset.0.wrapping_sub(x), attachment.dither_offset.1.wrapping_sub(y))
        } else {
            attachment.dither_offset
        },
        ..attachment
    };
    paint_layers(&mut group, &local, style, positioning, sources, false, base, cache, rem, viewport, None, scale, origin, true, attachment);
    raster::draw_pixmap(Class::Blend, &mut pixmap.as_mut(), (x, y), group.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), external_clip);
}

/// The style a text clip paints its fill layer with: a `border-area text` layer clips to the text alone.
pub(super) fn text_fill_style(style: &crate::LayoutStyle) -> std::borrow::Cow<'_, crate::LayoutStyle> {
    let Some(clips) = style.image_longhands.as_ref().and_then(|v| v.get("background-clip")).filter(|v| v.contains("border-area")) else {
        return std::borrow::Cow::Borrowed(style);
    };
    let clips = clips.split(',').map(|v| if v.trim() == "border-area text" { "text" } else { v.trim() }).collect::<Vec<_>>().join(", ");
    let mut fill = style.clone();
    if let Some(values) = fill.image_longhands.as_mut() {
        std::sync::Arc::make_mut(values).insert("background-clip", clips);
    }
    std::borrow::Cow::Owned(fill)
}

pub(super) fn border_area_mask(surface: &Pixmap, rect: &crate::Rect, style: &crate::LayoutStyle, layer: usize,
    clip: Option<&tiny_skia::Mask>, scale: f32, rem: f32, viewport: (f32, f32)) -> Option<tiny_skia::Mask> {
    let clips = style.image_longhands.as_ref()?.get("background-clip")?;
    if !clips.contains("border-area") || !layer_value(style,"background-clip",layer,"border-box").starts_with("border-area") { return None; }
    if let Some(shape) = border_shape::Contours::for_box(style, rect, rem, viewport) {
        return shape.border_mask(surface, clip, scale);
    }
    let size = tiny_skia::IntSize::from_wh(surface.width(), surface.height())?;
    let x = (rect.x*scale).floor().clamp(0.,surface.width() as f32) as u32;
    let y = (rect.y*scale).floor().clamp(0.,surface.height() as f32) as u32;
    let right = ((rect.x+rect.width)*scale).ceil().clamp(0.,surface.width() as f32) as u32;
    let bottom = ((rect.y+rect.height)*scale).ceil().clamp(0.,surface.height() as f32) as u32;
    if let Some(mut tile) = Pixmap::new(right.saturating_sub(x),bottom.saturating_sub(y)) {
        let mut border = style.clone();
        border.border_model.colors = crate::Sides::all(Some(crate::color::CssColor::Rgba([255;4])));
        border.set_box_shadows(&[]);
        let local = crate::Rect { x: rect.x-x as f32/scale, y: rect.y-y as f32/scale, ..*rect };
        paint_css_border(&mut tile, &local,&border,None,scale);
        let bounds = tiny_skia::IntRect::from_xywh(x as i32, y as i32, tile.width(), tile.height())?;
        let coverage = tiny_skia::Mask::from_pixmap(tile.as_ref(), tiny_skia::MaskType::Alpha);
        let mut mask = tiny_skia::Mask::from_region(coverage.take(), size, bounds)?;
        if let Some(clip) = clip { mask.intersect_mask(clip); }
        return Some(mask);
    }
    tiny_skia::Mask::new(size.width(), size.height())
}

pub(super) fn color_border_area_mask(surface: &Pixmap, rect: &crate::Rect, style: &crate::LayoutStyle,
    clip: Option<&tiny_skia::Mask>, scale: f32, rem: f32, viewport: (f32, f32)) -> Option<tiny_skia::Mask> {
    let count = style.background_images.as_deref().map_or_else(|| style.background_gradient_layers.len(), |v| v.len());
    border_area_mask(surface, rect, style, count.saturating_sub(1), clip, scale, rem, viewport)
}

fn image_clip_mask(dest: &Pixmap, external: Option<&Mask>, owner: &tiny_skia::Path, scale: f32) -> Option<ClipMask> {
    let mut mask = Mask::new(dest.width(), dest.height())?;
    mask.fill_path(owner, FillRule::Winding, true, raster_transform(scale));
    Some(match external {
        Some(outer) => intersect_clip_masks(outer, &mask),
        None => ClipMask::Owned(mask),
    })
}

pub(super) fn paint(
    pixmap: &mut Pixmap,
    rect: &crate::Rect,
    style: &crate::LayoutStyle,
    positioning: Option<(crate::Rect, &crate::LayoutStyle)>,
    sources: &[ImageSource],
    masking: bool,
    base: Option<&str>,
    cache: &mut RenderResourceCache,
    rem: f32,
    viewport: (f32, f32),
    external_clip: Option<&tiny_skia::Mask>,
    scale: f32,
) {
    paint_attached(pixmap, rect, style, positioning, sources, masking, base, cache, rem, viewport, external_clip, scale, Attachment::default());
}

pub(super) fn paint_attached(
    pixmap: &mut Pixmap, rect: &crate::Rect, style: &crate::LayoutStyle,
    positioning: Option<(crate::Rect, &crate::LayoutStyle)>, sources: &[ImageSource],
    masking: bool, base: Option<&str>, cache: &mut RenderResourceCache, rem: f32, viewport: (f32, f32),
    external_clip: Option<&tiny_skia::Mask>, scale: f32, attachment: Attachment,
) {
    if !masking && crate::style::image_values::blends_background(style) {
        paint_blended(pixmap, rect, attachment, style, positioning, sources, base, cache, rem, viewport, external_clip, scale);
    } else {
        paint_layers(pixmap, rect, style, positioning, sources, masking, base, cache, rem, viewport, external_clip, scale, (0., 0.), false, attachment);
    }
}

fn paint_layers(
    pixmap: &mut Pixmap,
    rect: &crate::Rect,
    style: &crate::LayoutStyle,
    positioning: Option<(crate::Rect, &crate::LayoutStyle)>,
    sources: &[ImageSource],
    masking: bool,
    base: Option<&str>,
    cache: &mut RenderResourceCache,
    rem: f32,
    viewport: (f32, f32),
    external_clip: Option<&tiny_skia::Mask>,
    scale: f32,
    surface_origin: (f32, f32),
    blended: bool,
    attachment: Attachment,
) {
    let em = style.font_size.unwrap_or(16.0);
    let ch = style.image_ch.unwrap_or(em * 0.5);
    let length = |text: &str, basis| crate::style::used_font_length(
        text, [em, rem, ch], [viewport.0 / 100., viewport.1 / 100.], basis,
    );
    let mut accumulated = if masking {
        tiny_skia::Mask::new(pixmap.width(), pixmap.height())
    } else {
        None
    };
    let (positioning_box, owner_style) = positioning.unwrap_or((*rect, style));
    let keys = if masking {
        [
            "mask-origin",
            "mask-clip",
            "mask-size",
            "mask-position",
            "mask-repeat",
        ]
    } else {
        [
            "background-origin",
            "background-clip",
            "background-size",
            "background-position",
            "background-repeat",
        ]
    };
    for (index, source) in sources.iter().enumerate().rev() {
        let border_mask = (!masking && attachment.canvas.is_none()).then(|| border_area_mask(pixmap,rect,style,index,external_clip,scale,rem,viewport)).flatten();
        let external_clip = border_mask.as_ref().or(external_clip);
        let mut origin = bounds(
            layer_value(
                style,
                keys[0],
                index,
                if masking { "border-box" } else { "padding-box" },
            ),
            &positioning_box,
            attachment.canvas_root.unwrap_or(owner_style),
        );
        let mode = if masking { "scroll" } else { layer_value(style, "background-attachment", index, "scroll") };
        if mode == "local" {
            if let Some((extent,offset)) = attachment.local {
                origin.width += (extent.0 - (rect.width-style.border.left-style.border.right)).max(0.);
                origin.height += (extent.1 - (rect.height-style.border.top-style.border.bottom)).max(0.);
                origin.x -= offset.0;
                origin.y -= offset.1;
            }
        }
        if mode == "fixed" && !attachment.fixed_containing_block {
            origin = crate::Rect {
                x: attachment.surface_offset.0 - surface_origin.0,
                y: attachment.surface_offset.1 - surface_origin.1,
                width: viewport.0,
                height: viewport.1,
            };
        }
        let clip_name = layer_value(style, keys[1], index, "border-box");
        let clip_name = if mode == "local" && clip_name == "border-box" && (style.clips_overflow_x() || style.clips_overflow_y()) { "padding-box" } else { clip_name };
        let clip = attachment.canvas.map_or_else(|| bounds(clip_name, rect, style), |canvas| canvas.clip);
        let clip = if !masking && attachment.canvas.is_none() && positioning.is_none()
            && matches!(clip_name, "border-box" | "stroke-box" | "view-box") { unobscured_border_box(&clip, style) } else { clip };
        let size = layer_value(style, keys[2], index, "auto");
        let components = split_background_size_components(size);
        let repeat = layer_value(style, keys[4], index, "repeat");
        let (xr, yr) = match repeat {
            "repeat-x" => ("repeat", "no-repeat"),
            "repeat-y" => ("no-repeat", "repeat"),
            s => s.split_once(' ').unwrap_or((s, s)),
        };
        let intrinsic = natural_size(source, base, cache);
        let (iw, ih) = intrinsic.unwrap_or((origin.width, origin.height));
        if iw <= 0.0 || ih <= 0.0 {
            continue;
        }
        let dim = |i: usize, basis| components.get(i).and_then(|v| length(v, basis));
        let (mut w, mut h) = match size {
            "cover" | "contain" => {
                let x = origin.width / iw;
                let y = origin.height / ih;
                let factor = if size == "cover" { x.max(y) } else { x.min(y) };
                (iw * factor, ih * factor)
            }
            _ => match (dim(0, origin.width), dim(1, origin.height)) {
                (Some(w), Some(h)) => (w, h),
                (Some(w), None) => (w, if intrinsic.is_some() { w * ih / iw } else { ih }),
                (None, Some(h)) => (if intrinsic.is_some() { h * iw / ih } else { iw }, h),
                _ => (iw, ih),
            },
        };
        if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
            continue;
        }
        if xr == "round" {
            let old = w;
            w = origin.width / (origin.width / w).round().max(1.0);
            if yr != "round" && dim(1, origin.height).is_none() && intrinsic.is_some() {
                h *= w / old
            }
        }
        if yr == "round" {
            let old = h;
            h = origin.height / (origin.height / h).round().max(1.0);
            if xr != "round" && dim(0, origin.width).is_none() && intrinsic.is_some() {
                w *= h / old
            }
        }
        let (dx, dy) = (origin.width - w, origin.height - h);
        let (x_offset, y_offset) = if masking {
            let p = crate::style::parse_background_position(layer_value(style, keys[3], index, "0% 0%"));
            (p.x.resolve(dx), p.y.resolve(dy))
        } else {
            let offset = |key, space: f32, fallback: crate::BackgroundPositionAxis| {
                let value = layer_value(style, key, index, "");
                match value {
                    "" => fallback.resolve(space),
                    "left" | "top" => 0.,
                    "right" | "bottom" => space,
                    "center" => space * 0.5,
                    v => if let Some(n) = v.strip_prefix("right ").or_else(|| v.strip_prefix("bottom ")) {
                        space - length(n, space).unwrap_or(0.)
                    } else { length(v.strip_prefix("left ").or_else(|| v.strip_prefix("top ")).unwrap_or(v), space).unwrap_or(0.) },
                }
            };
            (offset("background-position-x", dx, style.background_position.x), offset("background-position-y", dy, style.background_position.y))
        };
        let x_axis = TileAxis::new(
            origin.x,
            origin.width,
            w,
            x_offset,
            xr,
        );
        let y_axis = TileAxis::new(
            origin.y,
            origin.height,
            h,
            y_offset,
            yr,
        );
        let mode = layer_value(style, "mask-mode", index, "match-source");
        let composite = layer_value(style, "mask-composite", index, "add");
        let mut offscreen = if masking {
            Pixmap::new(pixmap.width(), pixmap.height())
        } else {
            None
        };
        if masking && offscreen.is_none() {
            return;
        }
        let record_mask = offscreen.as_ref().map(|layer| crate::recording::layer(layer, (0., 0.), scale));
        let dest = offscreen.as_mut().unwrap_or(pixmap);
        let blend = if blended {
            pixmap_blend_mode(Some(layer_value(style, "background-blend-mode", index, "normal")))
        } else { tiny_skia::BlendMode::SourceOver };
        let paint_area = attachment.canvas.map_or(clip, |canvas| canvas.bounds);
        let tiled = x_axis.needs_repetition(paint_area.x, paint_area.width)
            || y_axis.needs_repetition(paint_area.y, paint_area.height);
        let gradient_pattern = matches!(source, ImageSource::Gradient(_)) && tiled;
        let opacity = attachment.opacity.unwrap_or(1.);
        let gradient = match source {
            ImageSource::Gradient(g) if !masking && !tiled && blend == tiny_skia::BlendMode::SourceOver => Some(g),
            _ => None,
        };
        let image = if gradient.is_none() {
            tile(source, (w, h), ((w * scale).ceil() as u32, (h * scale).ceil() as u32),
                base, cache, style, rem, viewport)
        } else { None };
        if gradient.is_some() || image.is_some() {
            let radii = style.used_border_radii(rect.width, rect.height)
                .resolve(rect.width, rect.height)
                .inset(crate::Sides {
                    left: clip.x - rect.x,
                    top: clip.y - rect.y,
                    right: rect.x + rect.width - clip.x - clip.width,
                    bottom: rect.y + rect.height - clip.y - clip.height,
                });
            let radii = if attachment.canvas.is_some() { Default::default() } else { radii };
            let shaped = !masking && attachment.canvas.is_none() && (style.border_shape.is_some() || style.corner_shapes.is_some());
            let owner = if shaped {
                border_shape::Contours::for_box(style, rect, rem, viewport).and_then(|shape| shape.background_path(match clip_name {
                    "padding-box" => crate::BackgroundClip::PaddingBox, "content-box" => crate::BackgroundClip::ContentBox,
                    _ => crate::BackgroundClip::BorderBox,
                }, border_mask.is_some(), style, scale))
            } else { rounded_rect_path_radii(clip.x, clip.y, clip.width, clip.height, radii) };
            let Some(owner) = owner else {
                continue;
            };
            let antialias = shaped || !radii.is_zero() || scale > 1. && [clip.x, clip.y, clip.x + clip.width, clip.y + clip.height]
                .into_iter().any(|edge| (edge * scale).fract() != 0.);
            if let Some(gradient) = gradient {
                let gradient = gradient.with_container_lengths(style.image_container_bases);
                let gradient_rect = crate::Rect { x: 0., y: 0., width: w, height: h };
                let Some(center) = gradient_center(&gradient, &gradient_rect, style, rem, viewport) else { continue; };
                let surface = tiny_skia::IntRect::from_xywh(0, 0, dest.width(), dest.height()).unwrap();
                let owner_bounds = owner.bounds();
                let clip_bounds = Rect::from_xywh(
                    owner_bounds.x() * scale, owner_bounds.y() * scale,
                    owner_bounds.width() * scale, owner_bounds.height() * scale,
                );
                let Some(bounds) = clip_bounds.and_then(|bounds| {
                    if antialias { bounds.round_out() } else { bounds.round() }
                }).and_then(|bounds| bounds.intersect(&surface)) else { continue; };
                let shape_mask = if antialias {
                    let Some(mask) = image_clip_mask(dest, external_clip, &owner, scale) else { continue; };
                    Some(mask)
                } else {
                    None
                };
                let mask = shape_mask.as_ref().map(AsRef::as_ref).or(external_clip);
                #[cfg(feature = "skia")]
                if x_axis.cache_sampling(bounds.x(), bounds.right(), scale).is_some()
                    && y_axis.cache_sampling(bounds.y(), bounds.bottom(), scale).is_some()
                    && gradient_ramp::paint_native(dest, &gradient, &gradient_rect, center, em, rem, viewport, bounds,
                        Transform::from_row(scale, 0., 0., scale, x_axis.offset * scale, y_axis.offset * scale),
                        opacity, mask).is_some() { continue; }
                if mask.is_none() && opacity == 1.
                    && gradient.ramp.colors.iter().all(|color| color.channels().1[3] == Some(1.))
                {
                    if let Some(tile) = opaque_gradient_tile(
                        &gradient, style, (w, h), center, (x_axis, y_axis), scale, bounds,
                        attachment.dither_offset, rem, viewport, cache,
                    ) {
                        crate::recording::raster_resource(&tile);
                        copy_opaque_gradient(dest, &tile, bounds);
                        continue;
                    }
                }
                gradient_ramp::composite(
                    dest, &gradient, &gradient_rect, center, em, rem, viewport, bounds,
                    mask,
                    attachment.dither_offset,
                    opacity,
                    GradientSamples { axes: (x_axis, y_axis), origin: (0, 0), scale },
                );
                continue;
            }
            let Some(image) = image else { continue; };
            crate::recording::raster_resource(&image);
            let class = if blend == tiny_skia::BlendMode::SourceOver { Class::Patterns } else { Class::Blend };
            if x_axis.length == x_axis.step && y_axis.length == y_axis.step {
                let mut paint = Paint::default();
                paint.anti_alias = antialias;
                paint.blend_mode = blend;
                paint.force_hq_pipeline = gradient_pattern && !masking;
                paint.shader = Pattern::new(
                    image.as_ref().as_ref(),
                    SpreadMode::Repeat,
                    FilterQuality::Bilinear,
                    opacity,
                    Transform::from_row(
                        w / image.width() as f32,
                        0.0,
                        0.0,
                        h / image.height() as f32,
                        x_axis.offset,
                        y_axis.offset,
                    ),
                );
                let x = if x_axis.repeat {
                    clip.x
                } else {
                    x_axis.offset.max(clip.x)
                };
                let y = if y_axis.repeat {
                    clip.y
                } else {
                    y_axis.offset.max(clip.y)
                };
                let right = if x_axis.repeat {
                    clip.x + clip.width
                } else {
                    (x_axis.offset + w).min(clip.x + clip.width)
                };
                let bottom = if y_axis.repeat {
                    clip.y + clip.height
                } else {
                    (y_axis.offset + h).min(clip.y + clip.height)
                };
                if let Some(draw) = Rect::from_ltrb(x, y, right, bottom) {
                    let trim = !x_axis.repeat || !y_axis.repeat;
                    if trim && (shaped || !radii.is_zero()) {
                        if let Some(mask) = image_clip_mask(dest, external_clip, &owner, scale) {
                            raster::fill_rect(class, &mut dest.as_mut(), draw, &paint, raster_transform(scale), Some(mask.as_ref()));
                        }
                    } else if trim {
                        raster::fill_rect(class, &mut dest.as_mut(), draw, &paint, raster_transform(scale), external_clip);
                    } else {
                        raster::fill_path(class, &mut dest.as_mut(),
                            &owner,
                            &paint,
                            FillRule::Winding,
                            raster_transform(scale),
                            external_clip,
                        );
                    }
                }
            } else {
                let xmin = (clip.x * scale).floor().max(0.0) as u32;
                let ymin = (clip.y * scale).floor().max(0.0) as u32;
                let xmax = ((clip.x + clip.width) * scale)
                    .ceil()
                    .min(dest.width() as f32) as u32;
                let ymax = ((clip.y + clip.height) * scale)
                    .ceil()
                    .min(dest.height() as f32) as u32;
                let Some(mut strip) =
                    Pixmap::new(xmax.saturating_sub(xmin), ymax.saturating_sub(ymin))
                else {
                    continue;
                };
                let stride = strip.width() as usize;
                for y in ymin..ymax {
                    let Some(v) = y_axis.sample((y as f32 + 0.5) / scale) else {
                        continue;
                    };
                    let sy = ((v * image.height() as f32) as u32).min(image.height() - 1) as usize;
                    for x in xmin..xmax {
                        let Some(u) = x_axis.sample((x as f32 + 0.5) / scale) else {
                            continue;
                        };
                        let sx =
                            ((u * image.width() as f32) as u32).min(image.width() - 1) as usize;
                        strip.pixels_mut()[(y - ymin) as usize * stride + (x - xmin) as usize] =
                            image.pixels()[sy * image.width() as usize + sx];
                    }
                }
                let mut paint = Paint::default();
                paint.blend_mode = blend;
                paint.force_hq_pipeline = gradient_pattern && !masking;
                paint.shader = Pattern::new(
                    strip.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Nearest,
                    opacity,
                    Transform::from_row(
                        1.0 / scale,
                        0.0,
                        0.0,
                        1.0 / scale,
                        xmin as f32 / scale,
                        ymin as f32 / scale,
                    ),
                );
                raster::fill_path(class, &mut dest.as_mut(),
                    &owner,
                    &paint,
                    FillRule::Winding,
                    raster_transform(scale),
                    external_clip,
                );
            }
        }
        drop(record_mask);
        if let Some(mask) = accumulated.as_mut() {
            if crate::recording::active_for(pixmap) {
                use crate::recording::MaskOperation;
                let op = if index == sources.len() - 1 { MaskOperation::Replace } else {
                    match composite {
                        "subtract" => MaskOperation::Subtract,
                        "intersect" => MaskOperation::Intersect,
                        "exclude" => MaskOperation::Exclude,
                        _ => MaskOperation::Add,
                    }
                };
                crate::recording::mask_layer(pixmap, op, mode == "luminance");
            }
            let kind = if mode == "luminance" {
                tiny_skia::MaskType::Luminance
            } else {
                tiny_skia::MaskType::Alpha
            };
            let Some(layer) = offscreen else { return };
            let alpha = tiny_skia::Mask::from_pixmap(layer.as_ref(), kind);
            for (d, &s) in mask.data_mut().iter_mut().zip(alpha.data()) {
                let a = s as u32;
                let b = *d as u32;
                let cov = if index == sources.len() - 1 {
                    a * 255
                } else {
                    match composite {
                        "subtract" => a * (255 - b),
                        "intersect" => a * b,
                        "exclude" => a * (255 - b) + b * (255 - a),
                        _ => a * 255 + b * (255 - a),
                    }
                };
                *d = ((cov + 127) / 255) as u8;
            }
        }
    }
    if let Some(mask) = accumulated {
        if crate::recording::active_for(pixmap) {
            crate::recording::apply_recorded_mask(pixmap, &mask);
        } else {
            raster::apply_mask(&mut pixmap.as_mut(), &mask);
        }
    }
}

fn gradient_center(
    gradient: &crate::style::image_values::GradientImage,
    rect: &crate::Rect,
    style: &crate::LayoutStyle,
    rem: f32,
    viewport: (f32, f32),
) -> Option<(f32, f32)> {
    if gradient.center.is_empty() {
        return Some((rect.width * 0.5, rect.height * 0.5));
    }
    let (x, y) = crate::style::shape::center(&gradient.center, style, rem, viewport)?;
    let em = style.font_size.unwrap_or(16.0);
    let resolve = |value: &str, basis: f32| crate::style::resolve_contextual_length(
        value, em, rem, viewport.0 / 100.0, viewport.1 / 100.0, basis,
    );
    Some((resolve(&x, rect.width)?, resolve(&y, rect.height)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_gradients_reuse_the_device_phase_and_keep_one_tile_while_moving() {
        let style = crate::LayoutStyle::default();
        let ImageSource::Gradient(gradient) = crate::style::image_values::source(
            "linear-gradient(90deg, #38234e, #132839)", &style,
        ).unwrap() else { panic!() };
        let mut cache = RenderResourceCache::default();
        let draw = |x: i32, y: i32, offset: (i32, i32), cache: &mut RenderResourceCache| {
            let x_axis = TileAxis::new(x as f32, 256., 256., 0., "repeat");
            let y_axis = TileAxis::new(y as f32, 16., 16., 0., "repeat");
            let bounds = tiny_skia::IntRect::from_xywh(x, y, 256, 16).unwrap();
            opaque_gradient_tile(
                &gradient, &style, (256., 16.), (128., 8.), (x_axis, y_axis), 1.,
                bounds, offset, 16., (320., 100.), cache,
            )
        };
        assert!(draw(0, 0, (0, 0), &mut cache).is_none());
        let first = draw(0, 0, (0, 0), &mut cache).unwrap();
        assert!(Arc::ptr_eq(&first, &draw(8, 16, (0, 0), &mut cache).unwrap()));
        assert!(Arc::ptr_eq(&first, &draw(1, 2, (1, 2), &mut cache).unwrap()));
        for y in 0..8 {
            for x in 0..8 {
                if (x, y) == (0, 0) { continue; }
                assert!(draw(x, y, (0, 0), &mut cache).is_none());
                assert!(draw(x, y, (0, 0), &mut cache).is_none());
            }
        }
        let mut moved = RenderResourceCache::default();
        assert!(draw(1, 2, (0, 0), &mut moved).is_none());
        let shifted = draw(1, 2, (0, 0), &mut moved).unwrap();
        assert_ne!(first.data(), shifted.data());
        assert!(Arc::ptr_eq(&first, &draw(0, 0, (0, 0), &mut cache).unwrap()));
    }

    #[test]
    fn cached_gradients_distinguish_float_alphas_that_round_to_the_same_byte() {
        let style = crate::LayoutStyle::default();
        let mut cache = RenderResourceCache::default();
        let raster = |alpha: &str, cache: &mut RenderResourceCache| {
            let source = crate::style::image_values::source(
                &format!("linear-gradient(90deg, transparent, rgb(255 83 12 / {alpha}))"), &style,
            ).unwrap();
            tile(&source, (256., 8.), (256, 8), None, cache, &style, 16., (320., 180.)).unwrap()
        };
        let original = raster(".501", &mut cache);
        let revised = raster(".502", &mut cache);
        assert_ne!(original.data(), revised.data());
        let original = raster(".501", &mut cache);
        let revised = raster(".502", &mut cache);
        assert!(Arc::ptr_eq(&original, &raster(".501", &mut cache)));
        assert!(Arc::ptr_eq(&revised, &raster(".502", &mut cache)));
    }

    #[test]
    fn a_reused_gradient_image_matches_one_generated_from_its_current_inputs() {
        let base = crate::LayoutStyle::default();
        let source = crate::style::image_values::source(
            "radial-gradient(ellipse at 1lh 40%, rgba(200, 30, 60, .8) 1em, transparent 9vw, #0a4 6rem)", &base).unwrap();
        let mut cache = RenderResourceCache::default();
        let mut previous: Option<Arc<Pixmap>> = None;
        for (case, (font_size, line_height, rem, viewport, logical, raster, changes)) in [
            (16., 1.2, 16., (320., 180.), (61., 37.), (61, 37), true),
            (21., 1.2, 16., (320., 180.), (61., 37.), (61, 37), true),
            (21., 2.5, 16., (320., 180.), (61., 37.), (61, 37), true),
            (21., 2.5, 11., (320., 180.), (61., 37.), (61, 37), true),
            (21., 2.5, 11., (480., 180.), (61., 37.), (61, 37), true),
            (21., 2.5, 11., (480., 180.), (61., 37.), (92, 56), true),
            (21., 2.5, 11., (480., 180.), (47., 37.), (92, 56), false),
        ].into_iter().enumerate() {
            let mut style = base.clone();
            style.font_size = Some(font_size);
            style.line_height = Some(crate::LineHeight::Ratio(line_height));
            let expected = tile(&source, logical, raster, None, &mut RenderResourceCache::default(), &style, rem, viewport).unwrap();
            let images: Vec<_> = (0..3).map(|_| tile(&source, logical, raster, None, &mut cache, &style, rem, viewport).unwrap()).collect();
            assert!(Arc::ptr_eq(&images[1], &images[2]));
            for image in &images {
                assert_eq!(image.data(), expected.data());
            }
            if let Some(previous) = previous.replace(expected).filter(|_| changes) {
                assert_ne!(previous.data(), images[0].data(), "case {case}");
            }
        }
    }

    #[test]
    fn cached_gradients_follow_the_query_container_size() {
        let mut style = crate::LayoutStyle::default();
        let source = crate::style::image_values::source(
            "radial-gradient(circle at 35cqw 40%, red, blue 25cqi)",
            &style,
        ).unwrap();
        let raster = |cache: &mut RenderResourceCache, style: &crate::LayoutStyle| {
            tile(&source, (88., 40.), (88, 40), None, cache, style, 16., (320., 180.)).unwrap()
        };
        let mut cache = RenderResourceCache::default();
        for width in [100., 100., 160., 160., 100.] {
            style.image_container_bases = Some([width, 80., width, 80.]);
            let current = raster(&mut cache, &style);
            assert_eq!(current.data(), raster(&mut RenderResourceCache::default(), &style).data());
            let center = (width * 0.35) as u32;
            assert!(current.pixel(center, 16).unwrap().red() > 245);
        }
    }
}
