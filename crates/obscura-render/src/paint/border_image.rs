use super::*;

fn steps(start: f32, span: f32, tile: f32, mode: &str) -> (f32, f32, f32) {
    if mode == "stretch" || tile <= 0.0 {
        return (start, span, span);
    }
    let ratio = span / tile;
    match mode {
        "round" => {
            let width = span / ratio.round().max(1.0);
            (start, width, width)
        }
        "space" => {
            let count = ratio.floor();
            if count < 1.0 {
                return (start, 0.0, span);
            }
            let gap = (span - count * tile) / (count + 1.0);
            (start + gap, tile, tile + gap)
        }
        _ => (start + (span - tile) * 0.5, tile, tile),
    }
}

pub(super) fn paint(
    pixmap: &mut Pixmap,
    rect: &crate::Rect,
    style: &crate::LayoutStyle,
    clip: Option<&tiny_skia::Mask>,
    scale: f32,
    base: Option<&str>,
    cache: &mut RenderResourceCache,
    rem: f32,
    viewport: (f32, f32),
) -> bool {
    let Some(source) = style.border_image.as_deref().and_then(|v| v.first()) else {
        return false;
    };
    let prop = |key, initial: &'static str| {
        style
            .image_longhands
            .as_ref()
            .and_then(|m| m.get(key))
            .map(String::as_str)
            .unwrap_or(initial)
    };
    let sides = |key, initial| {
        let words = crate::style::split_ws_paren(prop(key, initial));
        crate::border::expand_sides(
            &words
                .into_iter()
                .filter(|w| *w != "fill")
                .collect::<Vec<_>>(),
        )
        .map(|s| s.as_array())
    };
    let Some(outset) = sides("border-image-outset", "0") else {
        return false;
    };
    let Some(width) = sides("border-image-width", "1") else {
        return false;
    };
    let Some(slice) = sides("border-image-slice", "100%") else {
        return false;
    };
    let em = style.font_size.unwrap_or(16.0);
    let length = |s: &str, basis: f32| {
        crate::style::resolve_contextual_length(
            s,
            em,
            rem,
            viewport.0 / 100.0,
            viewport.1 / 100.0,
            basis,
        )
        .unwrap_or(0.0).max(0.0)
    };
    let border = [
        style.border.top,
        style.border.right,
        style.border.bottom,
        style.border.left,
    ];
    let outer: [f32; 4] = std::array::from_fn(|i| {
        crate::style::decoration::border_image_number(outset[i])
            .map_or_else(|| length(outset[i], 0.0), |n| n.max(0.) * border[i])
    });
    let area = crate::Rect {
        x: rect.x - outer[3],
        y: rect.y - outer[0],
        width: rect.width + outer[1] + outer[3],
        height: rect.height + outer[0] + outer[2],
    };
    if !rect_intersects_paint_surface(&area, pixmap, scale) {
        return true;
    }
    let intrinsic = image_layers::natural_size(source, base, cache).unwrap_or((area.width, area.height));
    let Some(image) = super::image_layers::tile(
        source,
        intrinsic,
        (intrinsic.0.ceil() as u32, intrinsic.1.ceil() as u32),
        base,
        cache,
        style,
        rem,
        viewport,
    ) else {
        return false;
    };
    let sw = image.width() as f32;
    let sh = image.height() as f32;
    let input: [f32; 4] = std::array::from_fn(|i| {
        let span = if i % 2 == 1 { intrinsic.0 } else { intrinsic.1 };
        crate::style::decoration::border_image_number(slice[i])
            .unwrap_or_else(|| length(slice[i], span))
            .clamp(0.0, span)
    });
    let dst: [f32; 4] = std::array::from_fn(|i| {
        if width[i] == "auto" {
            input[i]
        } else {
            crate::style::decoration::border_image_number(width[i]).map_or_else(
                || length(width[i], if i % 2 == 1 { area.width } else { area.height }),
                |n| n.max(0.) * border[i],
            )
        }
    });
    let factor = 1_f32
        .min(area.width / (dst[1] + dst[3]))
        .min(area.height / (dst[0] + dst[2]));
    let dx = [
        area.x,
        area.x + dst[3] * factor,
        area.x + area.width - dst[1] * factor,
        area.x + area.width,
    ];
    let dy = [
        area.y,
        area.y + dst[0] * factor,
        area.y + area.height - dst[2] * factor,
        area.y + area.height,
    ];
    let sx = [
        0.0,
        input[3] * sw / intrinsic.0,
        sw - input[1] * sw / intrinsic.0,
        sw,
    ];
    let sy = [
        0.0,
        input[0] * sh / intrinsic.1,
        sh - input[2] * sh / intrinsic.1,
        sh,
    ];
    let repeat = prop("border-image-repeat", "stretch");
    let (horizontal, vertical) = repeat.split_once(' ').unwrap_or((repeat, repeat));
    let filled = prop("border-image-slice", "100%").ends_with("fill");
    let quality = if RasterOptions::from_style(style).nearest { FilterQuality::Nearest } else { FilterQuality::Bilinear };
    for y in 0..3 {
        for x in 0..3 {
            if x == 1 && y == 1 && !filled {
                continue;
            }
            let Some(crop) = tiny_skia::IntRect::from_ltrb(
                sx[x].round() as i32,
                sy[y].round() as i32,
                sx[x + 1].round() as i32,
                sy[y + 1].round() as i32,
            ) else {
                continue;
            };
            let Some(draw) = Rect::from_ltrb(dx[x], dy[y], dx[x + 1], dy[y + 1]) else {
                continue;
            };
            let Some(image) = image.clone_rect(crop) else {
                continue;
            };
            let iw = image.width() as f32;
            let ih = image.height() as f32;
            let (tx, tw, xstep) = steps(
                draw.left(),
                draw.width(),
                iw * draw.height() / ih,
                if x == 1 { horizontal } else { "stretch" },
            );
            let (ty, th, ystep) = steps(
                draw.top(),
                draw.height(),
                ih * draw.width() / iw,
                if y == 1 { vertical } else { "stretch" },
            );
            if tw <= 0.0 || th <= 0.0 {
                continue;
            }
            let mut paint = Paint::default();
            paint.shader = Pattern::new(
                image.as_ref(),
                SpreadMode::Repeat,
                quality,
                1.0,
                Transform::from_row(tw / iw, 0.0, 0.0, th / ih, tx, ty),
            );
            if xstep == tw && ystep == th {
                pixmap.fill_rect(draw, &paint, raster_transform(scale), clip);
            } else {
                let surface = paint_surface_rect(pixmap, scale);
                let left = draw.left().max(surface.x);
                let top = draw.top().max(surface.y);
                let right = draw.right().min(surface.x + surface.width);
                let bottom = draw.bottom().min(surface.y + surface.height);
                let xmin = (left * scale).floor().max(0.0) as u32;
                let ymin = (top * scale).floor().max(0.0) as u32;
                let xmax = (right * scale).ceil().min(pixmap.width() as f32) as u32;
                let ymax = (bottom * scale).ceil().min(pixmap.height() as f32) as u32;
                let Some(mut strip) =
                    Pixmap::new(xmax.saturating_sub(xmin), ymax.saturating_sub(ymin))
                else {
                    continue;
                };
                let stride = strip.width() as usize;
                for py in ymin..ymax {
                    let v = ((py as f32 + 0.5) / scale - ty).rem_euclid(ystep);
                    if v >= th {
                        continue;
                    }
                    for px in xmin..xmax {
                        let u = ((px as f32 + 0.5) / scale - tx).rem_euclid(xstep);
                        if u >= tw {
                            continue;
                        }
                        let sx = ((u / tw * iw) as u32).min(image.width() - 1);
                        let sy = ((v / th * ih) as u32).min(image.height() - 1);
                        strip.pixels_mut()[(py - ymin) as usize * stride + (px - xmin) as usize] =
                            image.pixels()[(sy * image.width() + sx) as usize];
                    }
                }
                pixmap.draw_pixmap(
                    xmin as i32,
                    ymin as i32,
                    strip.as_ref(),
                    &Default::default(),
                    Transform::identity(),
                    clip,
                );
            }
        }
    }
    true
}
