use super::*;
use crate::style::image_values::ImageSource;

#[derive(Clone, Copy, Default)]
pub(super) struct Attachment<'a> {
    pub canvas: Option<crate::Rect>,
    pub canvas_root: Option<&'a crate::LayoutStyle>,
    pub fixed_containing_block: bool,
    pub surface_offset: (f32,f32),
    pub local: Option<((f32,f32),(f32,f32))>,
}

#[derive(Clone, Copy)]
struct TileAxis {
    offset: f32,
    length: f32,
    step: f32,
    repeat: bool,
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
        let mut t = p - self.offset;
        if self.repeat {
            t = t.rem_euclid(self.step)
        }
        (t >= 0.0 && t < self.length).then_some(t / self.length)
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
                gradient: gradient.clone(),
                raster: (w, h),
                logical: logical_size,
                font_size: style.font_size.unwrap_or(16.0),
                dark: style.color_scheme_dark,
                line_height: (!gradient.center.is_empty()).then(|| crate::inline::used_line_height(style)),
                rem,
                viewport,
            };
            cache.layers.gradient(key, || {
                let mut image = Pixmap::new(w, h)?;
                let (width, height) = if gradient.ramp.is_some() { logical_size } else { (w as f32, h as f32) };
                let rect = crate::Rect { x: 0.0, y: 0.0, width, height };
                let path = PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, rect.width, rect.height)?);
                if paint_sized_gradient(&mut image, gradient, &rect, &path, style, rem, viewport) {
                    return Some(image);
                }
                paint_gradient_layer_stack(
                    &mut image,
                    &path,
                    &rect,
                    &rect,
                    Default::default(),
                    std::slice::from_ref(&gradient.layer),
                    std::slice::from_ref(&gradient.radial),
                    style.font_size.unwrap_or(16.0),
                    rem,
                    viewport,
                    None,
                    1.0,
                );
                Some(image)
            })
        }
    }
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
    let canvas = attachment.canvas.as_ref();
    let bounds = canvas.unwrap_or(rect);
    let x = (bounds.x * scale).floor().max(0.) as i32;
    let y = (bounds.y * scale).floor().max(0.) as i32;
    let right = ((bounds.x + bounds.width) * scale).ceil().min(pixmap.width() as f32) as i32;
    let bottom = ((bounds.y + bounds.height) * scale).ceil().min(pixmap.height() as f32) as i32;
    let Some(crop) = tiny_skia::IntRect::from_ltrb(x, y, right, bottom) else { return; };
    let Some(mut group) = Pixmap::new(crop.width(), crop.height()) else { return; };
    let origin = (x as f32 / scale, y as f32 / scale);
    let local = crate::Rect { x: rect.x - origin.0, y: rect.y - origin.1, ..*rect };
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
    let positioning = positioning.map(|(rect, owner)| {
        (crate::Rect { x: rect.x - origin.0, y: rect.y - origin.1, ..rect }, owner)
    });
    paint_layers(&mut group, &local, style, positioning, sources, false, base, cache, rem, viewport, None, scale, origin, true, Attachment { canvas: canvas.map(|_| crate::Rect { x: 0., y: 0., width: crop.width() as f32 / scale, height: crop.height() as f32 / scale }), ..attachment });
    pixmap.draw_pixmap(x, y, group.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), external_clip);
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
    let mut mask = tiny_skia::Mask::new(surface.width(),surface.height())?;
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
        let stride = surface.width() as usize;
        for (dy,row) in tile.pixels().chunks_exact(tile.width() as usize).enumerate() {
            let start = (y as usize+dy)*stride+x as usize;
            for (dx,pixel) in row.iter().enumerate() {
                let alpha = clip.map_or(255,|c| c.data()[start+dx]);
                mask.data_mut()[start+dx] = ((u16::from(pixel.alpha())*u16::from(alpha)+127)/255) as u8;
            }
        }
    }
    Some(mask)
}

pub(super) fn color_border_area_mask(surface: &Pixmap, rect: &crate::Rect, style: &crate::LayoutStyle,
    clip: Option<&tiny_skia::Mask>, scale: f32, rem: f32, viewport: (f32, f32)) -> Option<tiny_skia::Mask> {
    let count = style.background_images.as_deref().map_or_else(|| style.background_gradient_layers.len(), |v| v.len());
    border_area_mask(surface, rect, style, count.saturating_sub(1), clip, scale, rem, viewport)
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
        let clip = attachment.canvas.unwrap_or_else(|| bounds(clip_name, rect, style));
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
        let dim = |i: usize, basis: f32| {
            components.get(i).and_then(|v| {
                crate::style::resolve_contextual_length(
                    v,
                    em,
                    rem,
                    viewport.0 / 100.0,
                    viewport.1 / 100.0,
                    basis,
                )
            })
        };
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
                let length = |text| crate::style::resolve_contextual_length(text, em, rem, viewport.0 / 100., viewport.1 / 100., space);
                match value {
                    "" => fallback.resolve(space),
                    "left" | "top" => 0.,
                    "right" | "bottom" => space,
                    "center" => space * 0.5,
                    v => if let Some(n) = v.strip_prefix("right ").or_else(|| v.strip_prefix("bottom ")) {
                        space - length(n).unwrap_or(0.)
                    } else { length(v.strip_prefix("left ").or_else(|| v.strip_prefix("top ")).unwrap_or(v)).unwrap_or(0.) },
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
        let image = tile(
            source,
            (w, h),
            ((w * scale).ceil() as u32, (h * scale).ceil() as u32),
            base,
            cache,
            style,
            rem,
            viewport,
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
        let dest = offscreen.as_mut().unwrap_or(pixmap);
        if let Some(image) = image {
            let blend = if blended {
                pixmap_blend_mode(Some(layer_value(style, "background-blend-mode", index, "normal")))
            } else { tiny_skia::BlendMode::SourceOver };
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
            if x_axis.length == x_axis.step && y_axis.length == y_axis.step {
                let mut paint = Paint::default();
                paint.anti_alias = shaped || !radii.is_zero();
                paint.blend_mode = blend;
                paint.shader = Pattern::new(
                    image.as_ref().as_ref(),
                    SpreadMode::Repeat,
                    FilterQuality::Bilinear,
                    1.0,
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
                        if let Some(mut mask) = external_clip
                            .cloned()
                            .or_else(|| tiny_skia::Mask::new(dest.width(), dest.height()))
                        {
                            if external_clip.is_none() {
                                mask.fill_path(
                                    &owner,
                                    FillRule::Winding,
                                    true,
                                    raster_transform(scale),
                                );
                            } else {
                                mask.intersect_path(
                                    &owner,
                                    FillRule::Winding,
                                    true,
                                    raster_transform(scale),
                                );
                            }
                            dest.fill_rect(draw, &paint, raster_transform(scale), Some(&mask));
                        }
                    } else if trim {
                        dest.fill_rect(draw, &paint, raster_transform(scale), external_clip);
                    } else {
                        dest.fill_path(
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
                paint.shader = Pattern::new(
                    strip.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Nearest,
                    1.0,
                    Transform::from_row(
                        1.0 / scale,
                        0.0,
                        0.0,
                        1.0 / scale,
                        xmin as f32 / scale,
                        ymin as f32 / scale,
                    ),
                );
                dest.fill_path(
                    &owner,
                    &paint,
                    FillRule::Winding,
                    raster_transform(scale),
                    external_clip,
                );
            }
        }
        if let Some(mask) = accumulated.as_mut() {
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
        pixmap.apply_mask(&mask)
    }
}

fn paint_sized_gradient(
    image: &mut Pixmap,
    g: &crate::style::image_values::GradientImage,
    rect: &crate::Rect,
    path: &tiny_skia::Path,
    style: &crate::LayoutStyle,
    rem: f32,
    viewport: (f32, f32),
) -> bool {
    let em = style.font_size.unwrap_or(16.0);
    let (cx, cy) = if g.center.is_empty() {
        (rect.width * 0.5, rect.height * 0.5)
    } else {
        let Some((x, y)) = crate::style::shape::center(&g.center, style, rem, viewport) else { return false };
        let resolve = |value: &str, basis| crate::style::resolve_contextual_length(
            value, em, rem, viewport.0 / 100.0, viewport.1 / 100.0, basis,
        );
        let (Some(x), Some(y)) = (resolve(&x, rect.width), resolve(&y, rect.height)) else { return false };
        (x, y)
    };
    if let Some(ramp) = &g.ramp { return gradient_ramp::paint(image,g,ramp,rect,(cx,cy),em,rem,viewport); }
    let (stops, radii, angle) = match &g.layer {
        crate::BackgroundGradientLayer::Linear {
            stops,
            stop_positions,
            repeating,
            ..
        } => {
            let Some(corner) = &g.corner else {
                return false;
            };
            let x = if corner.contains("left") {
                -rect.height
            } else {
                rect.height
            };
            let y = if corner.contains("top") {
                rect.width
            } else {
                -rect.width
            };
            paint_linear_gradient_layer(
                image,
                path,
                rect,
                x.atan2(y).to_degrees(),
                stops,
                stop_positions,
                *repeating,
                em,
                rem,
                viewport,
                None,
                1.0,
            );
            return true;
        }
        crate::BackgroundGradientLayer::Radial { stops, .. } => {
            let Some(r) = resolve_radial_gradient_radii(
                rect,
                Point::from_xy(cx, cy),
                g.radial.as_ref(),
                em,
                rem,
                viewport,
            ) else {
                return true;
            };
            (stops, Some(r), 0.0)
        }
        crate::BackgroundGradientLayer::Conic { stops, angle, .. } => (stops, None, *angle),
    };
    let mut positions = stops
        .iter()
        .enumerate()
        .map(|(i, (_, fraction))| {
            radii
                .and_then(|(r, _)| {
                    g.positions
                        .get(i)
                        .and_then(Option::as_deref)
                        .and_then(|v| {
                            crate::style::resolve_contextual_length(
                                v,
                                em,
                                rem,
                                viewport.0 / 100.0,
                                viewport.1 / 100.0,
                                r,
                            )
                        })
                        .map(|v| v / r)
                })
                .or(*fraction)
        })
        .collect::<Vec<_>>();
    let last = positions.len() - 1;
    fixup_stop_positions(&mut positions);
    let colors = positions
        .into_iter()
        .enumerate()
        .map(|(i, v)| (v.unwrap_or(0.0), gradient_stop_color(stops, i)))
        .collect::<Vec<_>>();
    let (lo, hi) = (colors[0].0, colors[last].0);
    let stride = image.width() as usize;
    for (i, pixel) in image.pixels_mut().iter_mut().enumerate() {
        let x = (i % stride) as f32 + 0.5 - cx;
        let y = (i / stride) as f32 + 0.5 - cy;
        let t = if let Some((rx, ry)) = radii {
            (x / rx).hypot(y / ry)
        } else {
            (x.atan2(-y).to_degrees() - angle).rem_euclid(360.0) / 360.0
        };
        let t = if g.repeating && hi > lo {
            (t - lo).rem_euclid(hi - lo) + lo
        } else {
            t
        };
        let right = colors.partition_point(|(v, _)| *v <= t);
        let color = if right == 0 {
            colors[0].1
        } else if right > last || hi == lo {
            colors[last].1
        } else {
            let (a, ca) = colors[right - 1];
            let (b, cb) = colors[right];
            let u = (t - a) / (b - a);
            let alpha = ca[3] as f32 * (1.0 - u) + cb[3] as f32 * u;
            std::array::from_fn(|k| {
                if k == 3 {
                    alpha.round() as u8
                } else if alpha <= 0.0 {
                    0
                } else {
                    ((ca[k] as f32 * ca[3] as f32 * (1.0 - u) + cb[k] as f32 * cb[3] as f32 * u)
                        / alpha)
                        .round() as u8
                }
            })
        };
        *pixel = premultiplied(color);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
