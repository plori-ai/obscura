use super::*;

pub(super) fn paint(
    tree: &DomTree, target: &mut Pixmap, generated: crate::dom::GeneratedBox, host: &crate::LayoutStyle,
    text: &mut crate::inline::TextEngine, matrix: crate::Matrix4, offset: (f32, f32),
    clip: Option<crate::dom::OverflowClip>, clip_extent: (f32, f32), viewport: (f32, f32),
    rem: f32, base_url: Option<&str>, resources: &mut RenderResourceCache, outer: f32, cuts: Option<&[crate::projection::scene::Line]>,
) {
    let Some(style) = generated.style(host) else { return };
    let _record_group = recording::group();
    let matrix = crate::Matrix4::translate(offset.0, offset.1, 0.).then(matrix);
    let Some(inverse) = matrix.inverse() else { return };
    let target_bounds = paint_surface_rect(target, outer);
    let visible = match &clip {
        Some(clip) => match clip.intersect_rect(&target_bounds) { Some(r) => r, None => return },
        None => target_bounds,
    };
    let ink = non_text_ink_bounds(&generated.rect, style);
    let Some(source) = ink.intersect(&inverse.visible_bounds(visible)) else { return };
    let left = source.x.floor();
    let top = source.y.floor();
    let extent = [(source.x + source.width).ceil() - left, (source.y + source.height).ceil() - top];
    let Some((density, [w,h])) = projected_layer::raster_size(extent, || matrix.visible_bounds(source), outer) else { return };
    let Some(mut layer) = Pixmap::new(w,h) else { return };
    {
        let _record = recording::layer(&layer, (-left, -top), density);
        paint_in_flow_generated_box(tree, &mut layer, &generated, (-left,-top), None, Some(host), text,
            (extent[0],extent[1]), viewport, rem, base_url, resources, density, (-left,-top), false);
    }
    let transform = crate::Matrix4::scale(outer,outer,1.).then(matrix)
        .then(crate::Matrix4::translate(left,top,0.)).then(crate::Matrix4::scale(1./density,1./density,1.));
    let mask = clip.as_ref().and_then(|c| cached_overflow_clip_mask(&mut resources.overflow_masks,
        target.width(),target.height(),c,clip_extent,outer));
    let target_bounds = crate::Rect {
        x: visible.x * outer, y: visible.y * outer, width: visible.width * outer, height: visible.height * outer,
    };
    let paint = tiny_skia::PixmapPaint {
        opacity: style.opacity.unwrap_or(1.).clamp(0.,1.),
        blend_mode: pixmap_blend_mode(style.mix_blend_mode),
        quality: tiny_skia::FilterQuality::Bilinear,
    };
    let fragment = cuts.map(|cuts| (cuts, crate::Matrix4::scale(outer,outer,1.).then(matrix)));
    projected_layer::composite(&layer, transform, target_bounds, target, &paint, mask.as_deref(), fragment, false);
}
