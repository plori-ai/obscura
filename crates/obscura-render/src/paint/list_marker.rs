use super::*;
use crate::style::image_values::ImageSource;

pub(super) fn paint_image_marker(
    surface: &mut Pixmap, source: &ImageSource, (start, baseline): (f32, f32), rtl: bool,
    style: &crate::LayoutStyle, base: Option<&str>, cache: &mut RenderResourceCache,
    root: f32, viewport: (f32, f32), clip: Option<crate::Rect>,
    mask: Option<&tiny_skia::Mask>, scale: f32,
) -> bool {
    let em = style.font_size.unwrap_or(16.);
    let (width, height) = match source {
        ImageSource::Url(..) => match image_layers::natural_size(source, base, cache) {
            Some(size) => size,
            None => return false,
        },
        ImageSource::None => return false,
        _ => (em, em),
    };
    let gap = 7.;
    let x = if rtl { start + gap } else { start - gap - width };
    let rect = crate::Rect { x, y: baseline - height, width, height };
    let visible = match clip {
        Some(clip) => match rect.intersect(&clip) { Some(r) => r, None => return true },
        None => rect,
    };
    if !rect_intersects_paint_surface(&visible, surface, scale) { return true; }
    let Some(tile) = image_layers::tile(source, (width, height), ((width * scale).ceil() as u32, (height * scale).ceil() as u32),
        base, cache, style, root, viewport) else { return false };
    let Some(bounds) = tiny_skia::Rect::from_xywh(visible.x, visible.y, visible.width, visible.height) else { return true };
    let mut paint = Paint::default();
    paint.shader = tiny_skia::Pattern::new(tile.as_ref().as_ref(), tiny_skia::SpreadMode::Pad,
        tiny_skia::FilterQuality::Bilinear, 1., Transform::from_scale(width / tile.width() as f32, height / tile.height() as f32)
            .post_translate(rect.x, rect.y));
    surface.fill_rect(bounds, &paint, raster_transform(scale), mask);
    true
}
