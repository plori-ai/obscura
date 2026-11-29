use std::collections::VecDeque;
use std::sync::Arc;
use tiny_skia::{Mask, Pixmap};

use super::{gaussian_blur_alpha, rounded_rect_coverage};
use crate::{Rect, ResolvedBorderRadii};

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 32;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Coverage {
    pub size: (u32, u32),
    pub rect: Rect,
    pub radii: ResolvedBorderRadii,
    pub sigma: f32,
}

impl Coverage {
    pub(super) fn raster(self) -> Option<Mask> {
        super::frame_stats::source_work(false);
        let (width, height) = self.size;
        let mut mask = rounded_rect_coverage(width, height, self.rect, self.radii)?;
        gaussian_blur_alpha(mask.data_mut(), width as usize, height as usize, self.sigma);
        Some(mask)
    }
}

#[derive(PartialEq)]
pub(super) struct GradientTile {
    pub gradient: crate::style::image_values::GradientImage,
    pub raster: (u32, u32),
    pub logical: (f32, f32),
    pub font_size: f32,
    pub dark: bool,
    pub line_height: Option<f32>,
    pub rem: f32,
    pub viewport: (f32, f32),
}

#[derive(Default)]
pub(super) struct RasterLayers {
    coverage: Cache<Coverage, Arc<Mask>>,
    gradients: Cache<GradientTile, Arc<Pixmap>>,
    pub disabled: bool,
}

impl RasterLayers {
    pub fn report_size(&self) {
        super::frame_stats::cache_size(false, self.coverage.bytes + self.gradients.bytes,
            self.coverage.entries.len() + self.gradients.entries.len());
    }

    pub fn gradient(&mut self, key: GradientTile, raster: impl FnOnce() -> Option<Pixmap>) -> Option<Arc<Pixmap>> {
        if let Some(image) = self.gradients.get(&key) {
            return Some(Arc::clone(image));
        }
        let image = Arc::new(raster()?);
        if !self.disabled && image.data().len() <= MAX_BYTES / 2 {
            self.gradients.put(key, Arc::clone(&image), image.data().len());
            self.report_size();
        }
        Some(image)
    }

    pub fn coverage(&mut self, key: Coverage) -> Option<Arc<Mask>> {
        if let Some(mask) = self.coverage.get(&key) {
            super::frame_stats::source_work(true);
            return Some(Arc::clone(mask));
        }
        let mask = Arc::new(key.raster()?);
        if !self.disabled && mask.data().len() <= MAX_BYTES / 2 {
            self.coverage.put(key, Arc::clone(&mask), mask.data().len());
            self.report_size();
        }
        Some(mask)
    }
}

struct Cache<K, V> {
    entries: VecDeque<(K, V, usize)>,
    candidates: VecDeque<K>,
    bytes: usize,
}

impl<K, V> Default for Cache<K, V> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            candidates: VecDeque::new(),
            bytes: 0,
        }
    }
}

impl<K: PartialEq, V> Cache<K, V> {
    fn get(&mut self, key: &K) -> Option<&V> {
        let index = self.entries.iter().position(|(k, _, _)| k == key)?;
        if index != 0 {
            let entry = self.entries.remove(index)?;
            self.entries.push_front(entry);
        }
        Some(&self.entries.front()?.1)
    }

    fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        self.candidates.retain(&keep);
        self.entries.retain(|(key, _, _)| keep(key));
        self.bytes = self.entries.iter().map(|(_, _, bytes)| bytes).sum();
    }

    fn put(&mut self, key: K, value: V, bytes: usize) {
        if let Some(index) = self.candidates.iter().position(|k| *k == key) {
            self.candidates.remove(index);
        } else {
            if self.candidates.len() == MAX_ENTRIES {
                self.candidates.pop_back();
            }
            self.candidates.push_front(key);
            return;
        }
        while self.bytes + bytes > MAX_BYTES / 2 || self.entries.len() >= MAX_ENTRIES {
            let Some((_, _, old)) = self.entries.pop_back() else {
                break;
            };
            self.bytes -= old;
        }
        self.entries.push_front((key, value, bytes));
        self.bytes += bytes;
    }
}

#[derive(PartialEq)]
struct Contributor {
    id: obscura_dom::NodeId,
    rect: Option<Rect>,
    movement: (f32, f32),
    box_clip: Option<crate::dom::OverflowClip>,
    text_clip: Option<crate::dom::OverflowClip>,
    opacity: Option<f32>,
    matrix: crate::Matrix4,
    blur: f32,
    filters: Option<Box<[crate::FilterOperation]>>,
}

#[derive(PartialEq)]
pub(super) struct SourceKey {
    root: obscura_dom::NodeId,
    transformed: bool,
    size: (u32, u32),
    origin: (f32, f32),
    scale: f32,
    scope: Option<obscura_dom::NodeId>,
    suppress_opacity: Option<obscura_dom::NodeId>,
    surface_offset: (f32, f32),
    extent: Option<(f32, f32)>,
    contributors: Vec<Contributor>,
    local_ancestors: Option<Vec<obscura_dom::NodeId>>,
    independent_geometry: bool,
}

impl SourceKey {
    pub(super) fn set_leaf_movement(&mut self, x: f32, y: f32) {
        self.contributors[0].movement = (x, y);
    }
}

pub(super) fn translated_blur_bounds(
    style: &crate::LayoutStyle,
    rect: &Rect,
    rem: f32,
    viewport: (f32, f32),
) -> Option<Rect> {
    if style.filter_blur.is_none()
        || style.filter_color_ops.is_some()
        || style.backdrop_filter.is_some()
        || style.has_css_mask_or_clip()
        || style.before_pseudo.is_some()
        || style.after_pseudo.is_some()
        || style.before_content.is_some()
        || style.after_content.is_some()
    {
        return None;
    }
    let sigma = super::filter_blur_radius(style, rem, viewport);
    if sigma < 1. {
        return None;
    }
    let padding = 2. + (3. * sigma).ceil();
    let mut ink = super::non_text_ink_bounds(rect, style);
    ink.x -= padding;
    ink.y -= padding;
    ink.width += 2. * padding;
    ink.height += 2. * padding;
    (ink.width.ceil() * ink.height.ceil() <= 4_000_000.).then_some(ink)
}

pub(super) fn source_key(
    tree: &obscura_dom::DomTree,
    layout: &crate::DomLayout,
    order: &super::PaintOrder,
    state: &super::ScrollPaintState<'_>,
    rem: f32,
    viewport: (f32, f32),
    root: obscura_dom::NodeId,
    size: (u32, u32),
    origin: (f32, f32),
    scale: f32,
    transformed: bool,
    suppress_opacity: Option<obscura_dom::NodeId>,
) -> Option<SourceKey> {
    if u64::from(size.0) * u64::from(size.1) > 4 * 1024 * 1024
        || order.backdrop_ancestors.contains(&root)
    {
        return None;
    }
    let mut pending = vec![root];
    let mut contributors = Vec::new();
    let mut local = true;
    let mut independent_geometry = true;
    while let Some(id) = pending.pop() {
        let children = crate::dom::rendered_children(tree, id);
        if pending.len() + contributors.len() + children.len() >= 64 {
            return None;
        }
        pending.extend(children.into_iter().rev());
        let rect = layout.rects.get(&id).copied();
        let style = layout.styles.get(&id);
        let node = tree.borrow_node(id)?;
        independent_geometry &= node.as_element().is_some() && !layout.inline_fragments.contains_key(&id)
            && !layout.ifc_items.contains_key(&id) && !layout.run_ifc_items.contains_key(&id)
            && !layout.word_ifc_items.contains_key(&id);
        local &= match &node.data {
            obscura_dom::NodeData::Text { .. } => true,
            obscura_dom::NodeData::Element { name, .. } => matches!(name.local.as_ref(),
                "div" | "span" | "p" | "main" | "section" | "aside" | "article" | "b" | "strong" | "em" | "i"),
            _ => false,
        } && style.is_none_or(|s| s.background_image.is_none() && s.content_image.is_none()
            && s.border_image.is_none() && s.background_images.as_deref().is_none_or(|images|
                images.iter().all(|source| matches!(source, crate::style::image_values::ImageSource::None
                    | crate::style::image_values::ImageSource::Solid(_) | crate::style::image_values::ImageSource::Gradient(_)))));
        if order.scene_planes.contains(&id)
            || style.is_some_and(|s| {
                s.backdrop_filter.is_some()
                    || s.has_css_mask_or_clip()
                    || s.backface_hidden
                    || s.perspective.is_some()
                    || s.before_pseudo.is_some()
                    || s.after_pseudo.is_some()
                    || s.before_content.is_some()
                    || s.after_content.is_some()
                    || s.filter_color_ops.as_ref().is_some_and(|v| v.len() > 16)
            })
        {
            return None;
        }
        let box_clip = state.overflow_clip_for(layout, id);
        let text_clip = state.shaped_text_overflow_clip_for(layout, id);
        for clip in [&box_clip, &text_clip].into_iter().flatten() {
            let mut chain = clip.rounded_chain();
            for _ in 0..16 {
                chain = chain.and_then(|node| node.parent.as_ref());
            }
            if chain.is_some() {
                return None;
            }
        }
        let matrix = if id == root {
            crate::Matrix4::IDENTITY
        } else {
            style.zip(rect).map_or(crate::Matrix4::IDENTITY, |(s, r)| {
                crate::dom::resolved_element_transform(tree, id, s, &r, &layout.rects, &layout.styles, rem, viewport)
            })
        };
        contributors.push(Contributor {
            id,
            rect,
            movement: state.translation_for(layout, id),
            box_clip,
            text_clip,
            matrix,
            opacity: style
                .filter(|_| id != root || transformed)
                .and_then(|s| s.opacity),
            blur: style.map_or(0., |s| super::filter_blur_radius(s, rem, viewport)),
            filters: style.and_then(|s| s.filter_color_ops.clone()),
        });
    }
    let mut ancestors = Vec::new();
    let mut parent = crate::dom::rendered_parent(tree, root);
    while let Some(id) = parent.filter(|_| local) {
        ancestors.push(id);
        local = ancestors.len() < 64;
        parent = crate::dom::rendered_parent(tree, id);
    }
    Some(SourceKey {
        local_ancestors: local.then_some(ancestors),
        independent_geometry,
        root,
        transformed,
        size,
        origin,
        scale,
        scope: state.clip_scope_root,
        suppress_opacity,
        surface_offset: state.surface_offset,
        extent: state.surface_extent,
        contributors,
    })
}

#[derive(Clone)]
pub(super) struct Source {
    pub image: Arc<Pixmap>,
    pub offset: (i32, i32),
}

pub(super) struct ReplayRegion {
    pub(super) regions: Vec<tiny_skia::IntRect>,
    pub(super) bounds: crate::Rect,
}

impl ReplayRegion {
    pub(super) fn new(mut regions: Vec<tiny_skia::IntRect>) -> Option<Self> {
        regions.sort_unstable_by_key(|r| r.left());
        let as_css = |r: tiny_skia::IntRect| crate::Rect { x: r.x() as f32, y: r.y() as f32, width: r.width() as f32, height: r.height() as f32 };
        let first = *regions.first()?;
        let mut bounds = as_css(first);
        for rect in &regions[1..] { bounds = bounds.union(&as_css(*rect)); }
        Some(Self { regions, bounds })
    }

    pub(super) fn finish(&self, target: &mut Pixmap, previous: &Pixmap) {
        let stride = target.width() as usize;
        for (y, (dst, src)) in target.pixels_mut().chunks_exact_mut(stride).zip(previous.pixels().chunks_exact(stride)).enumerate() {
            let mut x = 0;
            for rect in &self.regions {
                if (y as i32) < rect.top() || (y as i32) >= rect.bottom() { continue }
                let left = rect.left() as usize;
                dst[x..left].copy_from_slice(&src[x..left]);
                x = rect.right() as usize;
            }
            dst[x..].copy_from_slice(&src[x..]);
        }
    }
}

pub(super) fn draw_group(
    target: &mut Pixmap, x: i32, y: i32, source: tiny_skia::PixmapRef<'_>, paint: &tiny_skia::PixmapPaint,
    mask: Option<&tiny_skia::Mask>, replay: Option<&ReplayRegion>,
) {
    super::frame_stats::group_composite(u64::from(source.width()) * u64::from(source.height()));
    let Some(replay) = replay else {
        target.draw_pixmap(x, y, source, paint, tiny_skia::Transform::identity(), mask);
        return;
    };
    let Some(bounds) = tiny_skia::IntRect::from_xywh(x, y, source.width(), source.height()) else { return };
    let fill = tiny_skia::Paint {
        shader: tiny_skia::Pattern::new(source, tiny_skia::SpreadMode::Pad, paint.quality, paint.opacity,
            tiny_skia::Transform::from_translate(x as f32, y as f32)),
        blend_mode: paint.blend_mode, anti_alias: false, ..Default::default()
    };
    for rect in &replay.regions {
        if let Some(visible) = bounds.intersect(rect) {
            target.fill_rect(visible.to_rect(), &fill, tiny_skia::Transform::identity(), mask);
        }
    }
}

#[derive(Default)]
pub struct VideoLayers {
    pub(super) placements: crate::damage::Placements,
    pub(super) ink: std::collections::HashMap<obscura_dom::NodeId, tiny_skia::IntRect>,
    pub(super) partial: bool,
    pub(super) changed: Vec<obscura_dom::NodeId>,
    pub(super) full_paint: bool,
    pub(super) projection_viewport: Option<Rect>,
    sources: Cache<SourceKey, Source>,
}

impl VideoLayers {
    pub fn begin(&mut self, change: crate::frame_change::FrameChange, cacheable: bool, paint_nodes: Option<&[obscura_dom::NodeId]>) {
        use crate::frame_change::FrameChange;
        self.changed.clear();
        if let Some(nodes) = paint_nodes { self.changed.extend_from_slice(nodes); }
        self.partial = cacheable && (change == FrameChange::Composite || !self.changed.is_empty());
        if !cacheable || matches!(change, FrameChange::Layout | FrameChange::Paint) {
            if let Some(nodes) = paint_nodes.filter(|_| cacheable) {
                self.sources.retain(|key| (change == FrameChange::Paint || key.independent_geometry) && key.local_ancestors.as_ref().is_some_and(|ancestors|
                    !nodes.iter().any(|node| ancestors.contains(node) || key.contributors.iter().any(|c| c.id == *node))));
            } else {
                self.sources = Default::default();
            }
            if !self.partial {
                self.placements = Default::default();
                self.ink.clear();
            }
        }
    }

    pub(super) fn report_size(&self) {
        super::frame_stats::cache_size(true, self.sources.bytes, self.sources.entries.len());
    }

    pub(super) fn get(&mut self, key: &SourceKey) -> Option<Source> {
        let source = self.sources.get(key).cloned();
        if source.is_some() { super::frame_stats::source_work(true); }
        source
    }

    pub(super) fn remember(&mut self, key: SourceKey, source: Source) {
        let size = source.image.data().len();
        if size <= MAX_BYTES / 2 {
            self.sources.put(key, source, size);
            self.report_size();
        }
    }
}

pub(super) fn copy_opaque(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32) -> bool {
    let Some(bounds) = tiny_skia::IntRect::from_xywh(x, y, src.width(), src.height()) else {
        return false;
    };
    let Some(visible) = tiny_skia::IntRect::from_xywh(0, 0, dst.width(), dst.height())
        .unwrap()
        .intersect(&bounds)
    else {
        return true;
    };
    let left = (visible.x() - x) as usize;
    let top = (visible.y() - y) as usize;
    let width = visible.width() as usize;
    let height = visible.height() as usize;
    let rows = src
        .pixels()
        .chunks_exact(src.width() as usize)
        .skip(top)
        .take(height)
        .map(|row| &row[left..left + width]);
    if rows.clone().any(|row| row.iter().any(|p| !p.is_opaque())) {
        return false;
    }
    let stride = dst.width() as usize;
    let left = visible.x() as usize;
    for (dst, src) in dst
        .pixels_mut()
        .chunks_exact_mut(stride)
        .skip(visible.y() as usize)
        .zip(rows)
    {
        dst[left..left + width].copy_from_slice(src);
    }
    true
}

pub(super) fn draw_opaque_scale(
    dst: &mut Pixmap,
    src: &Pixmap,
    matrix: tiny_skia::Transform,
) -> bool {
    if matrix.is_translate() && matrix.tx.fract() == 0. && matrix.ty.fract() == 0. {
        return copy_opaque(dst, src, matrix.tx as i32, matrix.ty as i32);
    }
    if matrix.kx != 0.
        || matrix.ky != 0.
        || matrix.sx <= 0.
        || matrix.sy <= 0.
        || matrix.tx > 0.
        || matrix.ty > 0.
        || matrix.tx + src.width() as f32 * matrix.sx < dst.width() as f32
        || matrix.ty + src.height() as f32 * matrix.sy < dst.height() as f32
    {
        return false;
    }
    let Some(inverse) = matrix.invert() else {
        return false;
    };
    let index = |i: u32, scale: f32, offset: f32, size: u32| {
        (((i as f32 + 0.5) * scale + offset) as usize).min(size as usize - 1)
    };
    let columns: Vec<_> = (0..dst.width())
        .map(|x| index(x, inverse.sx, inverse.tx, src.width()))
        .collect();
    let first = columns[0];
    let end = columns[columns.len() - 1] + 1;
    let top = index(0, inverse.sy, inverse.ty, src.height());
    let bottom = index(dst.height() - 1, inverse.sy, inverse.ty, src.height());
    let stride = src.width() as usize;
    if src
        .pixels()
        .chunks_exact(stride)
        .skip(top)
        .take(bottom - top + 1)
        .any(|row| row[first..end].iter().any(|p| !p.is_opaque()))
    {
        return false;
    }
    for (y, row) in dst.pixels_mut().chunks_exact_mut(columns.len()).enumerate() {
        let start = index(y as u32, inverse.sy, inverse.ty, src.height()) * stride;
        let source = &src.pixels()[start..start + stride];
        if inverse.sx == 1. && columns.len() == end - first {
            row.copy_from_slice(&source[first..end]);
        } else {
            for (p, &x) in row.iter_mut().zip(&columns) {
                *p = source[x];
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_change::FrameChange;

    #[test]
    fn clipped_group_draws_use_the_same_samples_in_frame_coordinates() {
        let mut seed = 0x6279_1816_u32;
        let mut byte = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        };
        for (width, height) in [(33, 19), (67, 51)] {
            let mut src = Pixmap::new(23, 17).unwrap();
            let mut base = Pixmap::new(width, height).unwrap();
            for p in src.pixels_mut().iter_mut().chain(base.pixels_mut()) {
                let alpha = byte();
                *p = tiny_skia::PremultipliedColorU8::from_rgba(byte().min(alpha), byte().min(alpha), byte().min(alpha), alpha).unwrap();
            }
            let mut css_mask = Mask::new(width, height).unwrap();
            for alpha in css_mask.data_mut() { *alpha = byte(); }
            let regions = vec![tiny_skia::IntRect::from_xywh(7, 4, 9, 13).unwrap(), tiny_skia::IntRect::from_xywh(0, 0, 3, 7).unwrap()];
            let replay = ReplayRegion::new(regions).unwrap();
            for (x, y) in [(-4, -1), (3, 2), (15, 10), (40, 30)] {
                for opacity in [0.03, 0.4, 1.] {
                    let paint = tiny_skia::PixmapPaint { opacity, ..Default::default() };
                    for mask in [None, Some(&css_mask)] {
                        let mut full = base.clone();
                        full.draw_pixmap(x, y, src.as_ref(), &paint, tiny_skia::Transform::identity(), mask);
                        let mut actual = base.clone();
                        draw_group(&mut actual, x, y, src.as_ref(), &paint, mask, Some(&replay));
                        for j in 0..height {
                            for i in 0..width {
                                let dirty = replay.regions.iter().any(|r| r.x() <= i as i32 && (i as i32) < r.right() && r.y() <= j as i32 && (j as i32) < r.bottom());
                                let expected = if dirty { &full } else { &base };
                                assert_eq!(actual.pixel(i, j), expected.pixel(i, j));
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn blurred_coverage_requires_the_same_extent_silhouette_phase_and_kernel() {
        let key = Coverage {
            size: (32, 26),
            rect: Rect {
                x: 6.,
                y: 5.,
                width: 15.,
                height: 12.,
            },
            radii: ResolvedBorderRadii::default(),
            sigma: 2.,
        };
        let mut cache = RasterLayers::default();
        let a = cache.coverage(key).unwrap();
        let b = cache.coverage(key).unwrap();
        assert_eq!(a.data(), b.data());
        assert!(Arc::ptr_eq(&b, &cache.coverage(key).unwrap()));
        for changed in [
            Coverage {
                size: (33, 26),
                ..key
            },
            Coverage {
                size: (32, 27),
                ..key
            },
            Coverage {
                rect: Rect {
                    x: 6.25,
                    ..key.rect
                },
                ..key
            },
            Coverage {
                rect: Rect { y: 5.5, ..key.rect },
                ..key
            },
            Coverage {
                rect: Rect {
                    width: 17.,
                    ..key.rect
                },
                ..key
            },
            Coverage {
                rect: Rect {
                    height: 11.,
                    ..key.rect
                },
                ..key
            },
            Coverage {
                radii: ResolvedBorderRadii {
                    bottom_left: (5., 6.),
                    ..key.radii
                },
                ..key
            },
            Coverage { sigma: 4., ..key },
        ] {
            let fresh = changed.raster().unwrap();
            assert_ne!(b.data(), fresh.data());
            assert_eq!(cache.coverage(changed).unwrap().data(), fresh.data());
        }
    }

    #[test]
    fn paint_and_layout_discard_retained_video_sources() {
        let key = || SourceKey {
            root: obscura_dom::NodeId::new(1),
            transformed: true,
            size: (4, 4),
            origin: (0., 0.),
            scale: 1.,
            contributors: Vec::new(),
            local_ancestors: None,
            independent_geometry: false,
            extent: None,
            scope: None,
            suppress_opacity: None,
            surface_offset: (0., 0.),
        };
        let image = Source {
            image: Arc::new(Pixmap::new(4, 4).unwrap()),
            offset: (0, 0),
        };
        let mut layers = VideoLayers::default();
        for (change, cacheable) in [
            (FrameChange::Paint, true),
            (FrameChange::Layout, true),
            (FrameChange::Composite, false),
        ] {
            layers.remember(key(), image.clone());
            layers.remember(key(), image.clone());
            layers.begin(FrameChange::Composite, true, None);
            assert!(layers.get(&key()).is_some());
            layers.begin(change, cacheable, None);
            assert!(layers.get(&key()).is_none());
        }
    }

    #[test]
    fn raster_cache_caps_bytes_and_waits_for_a_second_use() {
        let mut cache = Cache::default();
        let bytes = MAX_BYTES / 4;
        cache.put(1, 'a', bytes);
        assert!(cache.get(&1).is_none());
        cache.put(1, 'a', bytes);
        cache.put(2, 'b', bytes);
        cache.put(2, 'b', bytes);
        assert_eq!(cache.get(&1), Some(&'a'));
        cache.put(3, 'c', bytes);
        cache.put(3, 'c', bytes);
        assert!(cache.get(&2).is_none());
        assert_eq!(cache.get(&1), Some(&'a'));
        assert_eq!(cache.get(&3), Some(&'c'));
        assert_eq!(cache.bytes, MAX_BYTES / 2);
    }

    #[test]
    fn opaque_copy_clips_integer_offsets_and_checks_the_visible_alpha() {
        let mut source = Pixmap::new(8, 6).unwrap();
        for (i, p) in source.data_mut().chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(&[i as u8, 0, 15, 255]);
        }
        source.data_mut()[..4].fill(0);
        let mut output = Pixmap::new(7, 8).unwrap();
        let mut expected = output.clone();
        expected.draw_pixmap(
            -1,
            3,
            source.as_ref(),
            &Default::default(),
            tiny_skia::Transform::identity(),
            None,
        );
        assert!(copy_opaque(&mut output, &source, -1, 3));
        assert_eq!(output, expected);
        assert!(!copy_opaque(&mut output, &source, 0, 0));
        assert_eq!(output, expected);
    }

    #[test]
    fn opaque_scaling_matches_the_affine_sampler() {
        let mut src = Pixmap::new(26, 22).unwrap();
        for (i, p) in src.data_mut().chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(&[i as u8, (i / 7) as u8, (i * 37) as u8, 255]);
        }
        for scale in [1., 1.02, 1.09375, 1.5] {
            let m = tiny_skia::Transform::from_row(scale, 0., 0., scale, -2.125, -1.25);
            let mut actual = Pixmap::new(21, 18).unwrap();
            let mut full = actual.clone();
            assert!(draw_opaque_scale(&mut actual, &src, m));
            full.draw_pixmap(0, 0, src.as_ref(), &Default::default(), m, None);
            assert_eq!(actual, full);
        }
        src.data_mut()[3] = 0;
        assert!(!draw_opaque_scale(
            &mut Pixmap::new(7, 5).unwrap(),
            &src,
            tiny_skia::Transform::identity()
        ));
    }
}
