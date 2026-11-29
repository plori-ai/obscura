use std::collections::VecDeque;
use std::sync::Arc;
use tiny_skia::{FillRule, Mask, PathBuilder, Rect, Transform};

use super::rounded_rect_path_radii;

/// A full-pixmap clip mask admitting only the pixels inside `rect`, used to
/// crop an `object-fit: cover|none` image to its element box.
pub(super) fn box_clip_mask(pw: u32, ph: u32, rect: &crate::Rect) -> Option<Mask> {
    let mut mask = Mask::new(pw, ph)?;
    let r = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height)?;
    let path = PathBuilder::from_rect(r);
    mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
    Some(mask)
}

/// Rasterize the complete inherited overflow clip chain. Rectangular axis
/// bounds provide the cheap culling envelope; every rounded padding-box node
/// remains an independent path intersection so nested rounded scrollers do
/// not collapse to one bounding rectangle and leak through either corner.
pub(super) fn overflow_clip_mask(
    pw: u32,
    ph: u32,
    clip: &crate::dom::OverflowClip,
    viewport: (f32, f32),
) -> Option<Mask> {
    let bounds = clip.viewport_rect(viewport);
    let mut mask = box_clip_mask(pw, ph, &bounds)?;
    let Some(chain) = clip.rounded_chain() else {
        return Some(mask);
    };
    let left = bounds.x.floor().clamp(0.0, pw as f32) as usize;
    let top = bounds.y.floor().clamp(0.0, ph as f32) as usize;
    let right = (bounds.x + bounds.width).ceil().clamp(0.0, pw as f32) as usize;
    let bottom = (bounds.y + bounds.height).ceil().clamp(0.0, ph as f32) as usize;
    if left >= right || top >= bottom {
        return Some(mask);
    }
    let stride = pw as usize;
    let offset = clip.rounded_offset();
    // Rasterizing a cropped curve can change tiny-skia's antialiased coverage.
    let mut scratch = Mask::new(pw, ph)?;
    for node in std::iter::successors(Some(chain.as_ref()), |node| node.parent.as_deref()) {
        let rect = node.clip.rect;
        let (x, y) = (rect.x + offset.0, rect.y + offset.1);
        if let Some(shape) = &node.shape {
            shape.fill(&mut scratch, x, y);
        } else if let Some(path) = rounded_rect_path_radii(x, y, rect.width, rect.height, node.clip.radii) {
            scratch.fill_path(&path, FillRule::Winding, true, Transform::identity());
        } else {
            continue;
        }
        for y in top..bottom {
            let row = y * stride + left..y * stride + right;
            for (alpha, coverage) in mask.data_mut()[row.clone()]
                .iter_mut()
                .zip(&mut scratch.data_mut()[row])
            {
                *alpha = ((u16::from(*alpha) * u16::from(*coverage) + 127) / 255) as u8;
                *coverage = 0;
            }
        }
    }
    Some(mask)
}

#[derive(Default)]
pub(super) struct OverflowClipMaskCache {
    entries: VecDeque<CachedOverflowMask>,
    bytes: usize,
}

struct CachedOverflowMask {
    bounds: crate::Rect,
    offset: (f32, f32),
    chain: Option<Arc<crate::dom::RoundedOverflowClipChain>>,
    mask: Arc<Mask>,
}

fn same_rounded_chain(
    mut a: Option<&Arc<crate::dom::RoundedOverflowClipChain>>,
    mut b: Option<&Arc<crate::dom::RoundedOverflowClipChain>>,
) -> bool {
    while let (Some(left), Some(right)) = (a, b) {
        if Arc::ptr_eq(left, right) {
            return true;
        }
        if left.clip != right.clip || left.shape != right.shape {
            return false;
        }
        a = left.parent.as_ref();
        b = right.parent.as_ref();
    }
    a.is_none() && b.is_none()
}

pub(super) fn cached_overflow_clip_mask(
    cache: &mut OverflowClipMaskCache,
    pw: u32,
    ph: u32,
    clip: &crate::dom::OverflowClip,
    viewport: (f32, f32),
) -> Option<Arc<Mask>> {
    let bounds = clip.viewport_rect(viewport);
    let chain = clip.rounded_chain();
    if chain.is_none()
        && bounds.x <= 0.0
        && bounds.y <= 0.0
        && bounds.x + bounds.width >= pw as f32
        && bounds.y + bounds.height >= ph as f32
    {
        return None;
    }
    cached_raster_clip_mask(cache, pw, ph, clip, viewport)
}

pub(super) fn cached_box_overflow_clip_mask(
    cache: &mut OverflowClipMaskCache,
    pw: u32,
    ph: u32,
    clip: &crate::dom::OverflowClip,
    viewport: (f32, f32),
    radii: crate::BorderRadii,
) -> Option<Arc<Mask>> {
    // tiny-skia rounds antialiased SourceOver edges differently when mask coverage is supplied.
    if radii.is_zero() {
        cached_overflow_clip_mask(cache, pw, ph, clip, viewport)
    } else {
        cached_raster_clip_mask(cache, pw, ph, clip, viewport)
    }
}

fn cached_raster_clip_mask(
    cache: &mut OverflowClipMaskCache,
    pw: u32,
    ph: u32,
    clip: &crate::dom::OverflowClip,
    viewport: (f32, f32),
) -> Option<Arc<Mask>> {
    let bounds = clip.viewport_rect(viewport);
    let chain = clip.rounded_chain();
    let offset = clip.rounded_offset();
    if let Some(entry) = cache.entries.iter().rev().find(|entry| {
        entry.mask.width() == pw
            && entry.mask.height() == ph
            && entry.bounds == bounds
            && (chain.is_none() || entry.offset == offset)
            && same_rounded_chain(entry.chain.as_ref(), chain)
    }) {
        return Some(Arc::clone(&entry.mask));
    }
    let mask = Arc::new(overflow_clip_mask(pw, ph, clip, viewport)?);
    let bytes = mask.data().len();
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    const MAX_ENTRIES: usize = 8;
    if bytes <= MAX_BYTES {
        while cache.entries.len() >= MAX_ENTRIES || cache.bytes + bytes > MAX_BYTES {
            cache.bytes -= cache.entries.pop_front()?.mask.data().len();
        }
        cache.bytes += bytes;
        cache.entries.push_back(CachedOverflowMask {
            bounds,
            offset,
            chain: chain.cloned(),
            mask: Arc::clone(&mask),
        });
    }
    Some(mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_overflow_clip(x: f32, radius: f32) -> crate::dom::OverflowClip {
        let mut style = crate::LayoutStyle {
            overflow_hidden: true,
            ..Default::default()
        };
        style.border_model.radii = crate::BorderRadii::all(crate::CornerRadius::circular(
            crate::RadiusValue::pixels(radius),
        ));
        crate::dom::OverflowClip::for_box(
            &crate::Rect {
                x,
                y: 0.0,
                width: 48.0,
                height: 48.0,
            },
            &style,
            0.0,
            0.0,
        )
    }

    #[test]
    fn covering_rectangular_overflow_needs_no_mask() {
        let mut cache = OverflowClipMaskCache::default();
        let clip = test_overflow_clip(-4.0, 0.0);
        assert!(cached_overflow_clip_mask(&mut cache, 40, 48, &clip, (64.0, 64.0)).is_none());
        let narrower = test_overflow_clip(0.5, 0.0);
        let mask = cached_overflow_clip_mask(&mut cache, 40, 48, &narrower, (64.0, 64.0)).unwrap();
        assert!((1..255).contains(&mask.data()[0]));
    }

    #[test]
    fn overflow_mask_reuse_tracks_surface_and_rounded_geometry() {
        let mut cache = OverflowClipMaskCache::default();
        let mut mask_for = |w, x, radius| {
            let outer = test_overflow_clip(0.0, 4.0);
            let clip = outer.intersect(test_overflow_clip(x, radius));
            cached_overflow_clip_mask(&mut cache, w, 64, &clip, (64.0, 64.0)).unwrap()
        };
        let first = mask_for(64, 0.5, 16.0);
        let resized = mask_for(80, 0.5, 16.0);
        assert_eq!(resized.width(), 80);
        let repeated = mask_for(80, 0.5, 16.0);
        assert!(Arc::ptr_eq(&resized, &repeated));
        let smaller_radius = mask_for(64, 0.5, 2.0);
        assert_eq!(first.data()[3 * 64 + 3], 0);
        assert_eq!(smaller_radius.data()[3 * 64 + 3], 255);
        let shifted = mask_for(64, 8.5, 2.0);
        assert_eq!(shifted.data()[3 * 64 + 3], 0);
    }

    #[test]
    fn overflow_mask_size_changes_with_the_destination() {
        let mut cache = OverflowClipMaskCache::default();
        let clip = test_overflow_clip(0.5, 12.0);
        let a = cached_overflow_clip_mask(&mut cache, 70, 80, &clip, (64.0, 64.0)).unwrap();
        let b = cached_overflow_clip_mask(&mut cache, 80, 70, &clip, (64.0, 64.0)).unwrap();
        assert_eq!((a.width(), a.height()), (70, 80));
        assert_eq!((b.width(), b.height()), (80, 70));
    }
}
