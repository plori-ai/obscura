use std::collections::{HashMap, HashSet, VecDeque};
use obscura_dom::NodeId;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tiny_skia::{Mask, Pixmap};

use super::{gaussian_blur_alpha, rounded_rect_coverage};
use crate::{Rect, ResolvedBorderRadii};

const GRADIENT_BYTES: usize = 48 * 1024 * 1024;
const SOURCE_BYTES: usize = 48 * 1024 * 1024;
pub(super) const MAX_SOURCE_PIXELS: usize = SOURCE_BYTES / 2 / 4;
const COVERAGE_BYTES: usize = 16 * 1024 * 1024;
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
        #[cfg(feature = "skia")]
        if crate::raster::Class::BoxShadow.backend() == crate::raster::Backend::Skia
            && crate::raster::skia::blur_mask(&mut mask, self.sigma).is_some() { return Some(mask); }
        gaussian_blur_alpha(mask.data_mut(), width as usize, height as usize, self.sigma);
        Some(mask)
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct GradientTile {
    pub inputs: GradientInputs,
    pub raster: (u32, u32),
    pub direct: Option<GradientSampling>,
}

#[derive(Clone, PartialEq)]
pub(super) struct GradientInputs {
    pub gradient: crate::style::image_values::GradientImage,
    pub logical: (f32, f32),
    pub font_size: f32,
    pub dark: bool,
    pub line_height: Option<f32>,
    pub container_bases: Option<[f32; 4]>,
    pub rem: f32,
    pub viewport: (f32, f32),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum GradientAxis {
    PixelAligned(f32),
    Device { first: i32, offset: f32 },
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct GradientSampling {
    pub x: GradientAxis,
    pub y: GradientAxis,
    pub scale: f32,
    pub phase: (usize, usize),
}

impl GradientTile {
    fn same_source(&self, other: &Self) -> bool {
        self.direct.is_some() && other.direct.is_some()
            && self.inputs == other.inputs && self.raster == other.raster
    }
}

#[derive(Default)]
pub(super) struct RasterLayers {
    coverage: Cache<Coverage, Arc<Mask>, COVERAGE_BYTES>,
    gradients: Cache<GradientTile, Arc<Pixmap>, GRADIENT_BYTES>,
    pub(super) svg: super::svg_retained::SvgRasters,
    pub disabled: bool,
}

impl RasterLayers {
    pub(super) fn begin_frame(&mut self) {
        self.svg.begin_frame();
    }

    pub fn report_size(&self) {
        super::frame_stats::cache_size(super::frame_stats::CacheBytes::Raster { gradients: self.gradients.bytes, coverage: self.coverage.bytes },
            self.coverage.entries.len() + self.gradients.entries.len());
    }

    pub fn gradient(&mut self, key: GradientTile, raster: impl FnOnce() -> Option<Pixmap>) -> Option<Arc<Pixmap>> {
        if let Some(image) = self.gradients.get(&key) {
            super::frame_stats::record_layers(|stats| stats.gradient_reused += 1);
            if crate::recording::is_active() {
                crate::recording::raster_recipe(image, key);
            }
            return Some(Arc::clone(image));
        }
        if key.direct.is_some() {
            let bytes = u64::from(key.raster.0) * u64::from(key.raster.1) * 4;
            if self.disabled || bytes > (GRADIENT_BYTES / 2) as u64
                || self.gradients.entries.iter().any(|entry| entry.key.same_source(&key))
            {
                return None;
            }
            self.gradients.candidates.retain(|k| !k.same_source(&key) || k == &key);
            if !self.gradients.is_candidate(&key) {
                self.gradients.nominate(key);
                super::frame_stats::record_layers(|stats| stats.gradient_first_use += 1);
                return None;
            }
        }
        let image = Arc::new(raster()?);
        if crate::recording::is_active() {
            crate::recording::raster_recipe(&image, key.clone());
        }
        let bytes = image.data().len();
        super::frame_stats::record_layers(|stats| {
            stats.gradient_generated += 1;
            stats.gradient_pixels += (bytes / 4) as u64;
        });
        if !self.disabled {
            let admission = self.gradients.put(key, Arc::clone(&image), bytes);
            super::frame_stats::record_layers(|stats| match admission {
                Admission::FirstUse => stats.gradient_first_use += 1,
                Admission::TooLarge => stats.gradient_oversize += 1,
                Admission::NoRoom => stats.gradient_no_room += 1,
                Admission::Stored { evicted, evicted_bytes } => {
                    stats.gradient_evicted += evicted;
                    stats.gradient_evicted_bytes += evicted_bytes as u64;
                }
            });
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
        if !self.disabled {
            self.coverage.put(key, Arc::clone(&mask), mask.data().len());
            self.report_size();
        }
        Some(mask)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Admission {
    FirstUse,
    TooLarge,
    NoRoom,
    Stored { evicted: u64, evicted_bytes: usize },
}

struct Entry<K, V> {
    key: K,
    value: V,
    bytes: usize,
    frame: u64,
}

struct Cache<K, V, const BUDGET: usize> {
    entries: VecDeque<Entry<K, V>>,
    candidates: VecDeque<K>,
    bytes: usize,
    frame: u64,
    in_frame: bool,
}

impl<K, V, const BUDGET: usize> Default for Cache<K, V, BUDGET> {
    fn default() -> Self {
        Self { entries: VecDeque::new(), candidates: VecDeque::new(), bytes: 0, frame: 0, in_frame: false }
    }
}

impl<K: PartialEq, V, const BUDGET: usize> Cache<K, V, BUDGET> {
    fn is_candidate(&self, key: &K) -> bool {
        self.candidates.contains(key)
    }

    fn nominate(&mut self, key: K) {
        if self.candidates.len() == MAX_ENTRIES {
            self.candidates.pop_back();
        }
        self.candidates.push_front(key);
    }

    fn begin_frame(&mut self) {
        if self.frame == u64::MAX {
            for entry in &mut self.entries { entry.frame = 0; }
            self.frame = 0;
        }
        self.frame += 1;
        self.in_frame = true;
    }

    fn get(&mut self, key: &K) -> Option<&V> {
        self.get_where(|entry| &entry.key == key)
    }

    fn get_where(&mut self, matches: impl Fn(&Entry<K, V>) -> bool) -> Option<&V> {
        let index = self.entries.iter().position(matches)?;
        if index != 0 {
            let entry = self.entries.remove(index)?;
            self.entries.push_front(entry);
        }
        let entry = self.entries.front_mut()?;
        entry.frame = self.frame;
        Some(&entry.value)
    }

    fn put(&mut self, key: K, value: V, bytes: usize) -> Admission {
        if bytes > BUDGET / 2 { return Admission::TooLarge; }
        let Some((candidate, key)) = self.consider(key) else { return Admission::FirstUse; };
        let admission = self.store(key, value, bytes);
        if matches!(admission, Admission::Stored { .. }) { self.candidates.remove(candidate); }
        admission
    }

    fn consider(&mut self, key: K) -> Option<(usize, K)> {
        if let Some(index) = self.candidates.iter().position(|old| *old == key) { return Some((index, key)); }
        self.nominate(key);
        None
    }

    fn store(&mut self, key: K, value: V, bytes: usize) -> Admission {
        debug_assert!(bytes <= BUDGET / 2);
        // Entries used during this frame form a protected prefix of the LRU.
        let mut keep = self.entries.len();
        let mut retained_bytes = self.bytes;
        while retained_bytes + bytes > BUDGET || keep >= MAX_ENTRIES {
            let oldest = &self.entries[keep - 1];
            if self.in_frame && oldest.frame == self.frame { return Admission::NoRoom; }
            retained_bytes -= oldest.bytes;
            keep -= 1;
        }
        let admission = Admission::Stored {
            evicted: (self.entries.len() - keep) as u64,
            evicted_bytes: self.bytes - retained_bytes,
        };
        self.entries.truncate(keep);
        self.entries.push_front(Entry { key, value, bytes, frame: self.frame });
        self.bytes = retained_bytes + bytes;
        admission
    }
}

impl super::RenderResourceCache {
    pub fn begin_video_raster_frame(&mut self) {
        self.layers.coverage.begin_frame();
        self.layers.gradients.begin_frame();
    }

    pub fn end_video_raster_frame(&mut self) {
        self.layers.coverage.in_frame = false;
        self.layers.gradients.in_frame = false;
    }
}

#[derive(PartialEq)]
struct Contributor {
    gradient_dither: Option<[u32; 2]>,
    image_version: Option<crate::paint::ImageSourceKey>,
    id: obscura_dom::NodeId,
    rect: Option<Rect>,
    movement: (f32, f32),
    box_clip: Option<crate::dom::OverflowClip>,
    text_clip: Option<crate::dom::OverflowClip>,
    opacity: Option<f32>,
    matrix: crate::Matrix4,
    blur: f32,
    filters: Option<Box<[crate::FilterOperation]>>,
    image_container_bases: Option<[f32; 4]>,
    image_ch: Option<f32>,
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
    svg_device_transforms: Vec<(obscura_dom::NodeId, [u32; 4])>,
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
    image_versions: &HashMap<NodeId, crate::paint::ImageSourceKey>,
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
    let refused = |reason| { super::frame_stats::no_group_key(reason); None };
    if u64::from(size.0) * u64::from(size.1) > 4 * 1024 * 1024 { return refused("more than 4 Mi pixels"); }
    if order.backdrop_ancestors.contains(&root) { return refused("backdrop"); }
    let mut pending = vec![root];
    let mut contributors = Vec::new();
    let mut svg_device_transforms = Vec::new();
    let mut local = true;
    let mut independent_geometry = true;
    while let Some(id) = pending.pop() {
        let children = crate::dom::rendered_children(tree, id);
        if pending.len() + contributors.len() + children.len() >= 64 {
            return refused("64 or more nodes");
        }
        pending.extend(children.into_iter().rev());
        let rect = layout.rects.get(&id).copied();
        let style = layout.styles.get(&id);
        let Some(node) = tree.borrow_node(id) else { return refused("missing node") };
        if node.as_element().is_some_and(|tag| tag.local.as_ref() == "img" && tag.ns.as_ref() == "http://www.w3.org/1999/xhtml")
            && !image_versions.contains_key(&id) { return refused("image without a stable decode"); }
        if rect.is_some() && node.as_element().is_some_and(|name|
            name.local.as_ref() == "svg" && name.ns.as_ref() == "http://www.w3.org/2000/svg")
        {
            let scale = style.map_or(1., |s| s.image_device_scale.0);
            if let Some(bits) = super::svg_text_device_key(layout, id, scale) {
                svg_device_transforms.push((id, bits));
            }
        }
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
        if order.scene_planes.contains(&id) { return refused("scene plane or 3D"); }
        if let Some(s) = style {
            if s.backdrop_filter.is_some() { return refused("backdrop"); }
            if s.has_css_mask_or_clip() { return refused("mask or clip-path"); }
            if s.backface_hidden || s.perspective.is_some() { return refused("scene plane or 3D"); }
            if s.before_pseudo.is_some() || s.after_pseudo.is_some() || s.before_content.is_some() || s.after_content.is_some() {
                return refused("pseudo-element or generated content");
            }
            if s.filter_color_ops.as_ref().is_some_and(|ops| ops.len() > 16) { return refused("filter chain longer than 16"); }
        }
        let box_clip = state.overflow_clip_for(layout, id);
        let text_clip = state.shaped_text_overflow_clip_for(layout, id);
        for clip in [&box_clip, &text_clip].into_iter().flatten() {
            let mut chain = clip.rounded_chain();
            for _ in 0..16 {
                chain = chain.and_then(|node| node.parent.as_ref());
            }
            if chain.is_some() {
                return refused("clip chain deeper than 16");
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
            gradient_dither: style.and_then(|s| super::gradient_dither_input(s, layout.translates.get(&id).copied().unwrap_or_default())),
            image_version: image_versions.get(&id).copied(),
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
            image_container_bases: style.and_then(|s| s.image_container_bases),
            image_ch: style.and_then(|s| s.image_ch),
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
        svg_device_transforms,
    })
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct GroupGeometry {
    pub size: (u32, u32),
    pub origin: (f32, f32),
    pub raster_scale: f32,
    pub surface_offset: (f32, f32),
    pub extent: Option<(f32, f32)>,
    pub clip_scope: Option<NodeId>,
    pub suppress_opacity: Option<NodeId>,
    pub suppress_transform: Option<NodeId>,
    pub local_position: (f32, f32),
    // Box primitives snap their edges, whereas glyphs and some generated boxes keep the layout origin.
    pub snap_offset: (f32, f32),
    pub base_projection_bounds: Option<crate::Rect>,
    pub projection_density: Option<f32>,
    pub baked_opacity: Option<f32>,
    pub filter_isolation: bool,
}

#[derive(Clone)]
pub(super) struct Source {
    pub node: NodeId,
    pub image: Arc<Pixmap>,
    pub offset: (i32, i32),
    pub projected: Option<Arc<Mutex<FadedLayer>>>,
    filtered: Option<Arc<Mutex<FilteredLayer>>>,
    pub version: u64,
}

struct FilteredLayer {
    operations: Box<[crate::FilterOperation]>,
    pixels: Arc<Pixmap>,
}

pub(super) struct FadedLayer {
    pub opacity: f32,
    pub pixels: Arc<Pixmap>,
    pub solid: Option<[u8; 4]>,
    pub filters: Box<[crate::FilterOperation]>,
}

impl Source {
    pub(super) fn new(node: NodeId, image: Pixmap, offset: (i32, i32), filterable: bool) -> Self {
        let image = Arc::new(image);
        let filtered = filterable.then(|| Arc::new(Mutex::new(FilteredLayer {
            operations: Box::default(), pixels: Arc::clone(&image),
        })));
        Self { node, image, offset, projected: None, filtered,
            version: super::next_raster_version() }
    }

    pub(super) fn filtered_image(&self, filters: &[crate::FilterOperation]) -> Arc<Pixmap> {
        if filters.is_empty() { return Arc::clone(&self.image); }
        let Some(stored) = &self.filtered else { return Arc::clone(&self.image) };
        let mut layer = stored.lock().unwrap_or_else(|e| e.into_inner());
        if layer.operations.as_ref() != filters {
            let mut pixels = (*self.image).clone();
            super::apply_point_filters(&mut pixels, filters);
            layer.pixels = Arc::new(pixels);
            layer.operations = filters.into();
        }
        Arc::clone(&layer.pixels)
    }

    pub(super) fn project(&self, opacity: f32, filters: &[crate::FilterOperation], composite: impl FnOnce(&Pixmap)) {
        let Some(stored) = &self.projected else { return composite(&self.image) };
        let mut layer = stored.lock().unwrap_or_else(|e| e.into_inner());
        if opacity != layer.opacity || filters != layer.filters.as_ref() {
            // Opacity quantizes premultiplied pixels before the projection samples them.
            super::frame_stats::measure_projection_opacity(|| {
                let paint = tiny_skia::PixmapPaint { opacity, ..Default::default() };
                let solid = layer.solid;
                let pixels = self.filtered_image(filters);
                let output = Arc::make_mut(&mut layer.pixels);
                output.data_mut().fill(0);
                draw_group(output, self.offset.0, self.offset.1, pixels.as_ref().as_ref(),
                    &paint, None, None, solid);
                layer.opacity = opacity;
                layer.filters = filters.into();
            });
        }
        crate::recording::with_faded_raster(&layer.pixels, &self.image, opacity, self.offset, layer.solid, filters,
            || composite(&layer.pixels));
    }
}

pub(super) struct ReplayRegion {
    pub(super) regions: Vec<tiny_skia::IntRect>,
}

impl ReplayRegion {
    pub(super) fn new(mut regions: Vec<tiny_skia::IntRect>) -> Option<Self> {
        regions.sort_unstable_by_key(|r| r.left());
        regions.first()?;
        Some(Self { regions })
    }

    pub(super) fn intersects(&self, ink: &crate::Rect) -> bool {
        self.regions.iter().any(|r| {
            let rect = crate::Rect { x: r.x() as f32, y: r.y() as f32,
                width: r.width() as f32, height: r.height() as f32 };
            rect.intersect(ink).is_some()
        })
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
    mask: Option<&tiny_skia::Mask>, replay: Option<&ReplayRegion>, solid: Option<[u8; 4]>,
) {
    let _record = crate::recording::phase(crate::recording::Phase::Composite);
    super::frame_stats::group_composite(u64::from(source.width()) * u64::from(source.height()));
    if mask.is_none() && paint.blend_mode == tiny_skia::BlendMode::SourceOver && paint.opacity < 1. {
        let opacity = paint.opacity.max(0.);
        if (opacity * 255.).round() == 0. { return; }
        let Some(bounds) = tiny_skia::IntRect::from_xywh(x, y, source.width(), source.height()) else { return; };
        let surface = tiny_skia::IntRect::from_xywh(0, 0, target.width(), target.height()).unwrap();
        let Some(visible) = bounds.intersect(&surface) else { return; };
        let solid = solid.map(|[r, g, b, a]| {
            let effective = (f32::from(a) * opacity).round() as u32;
            let premultiplied = [r, g, b].map(|v| (u32::from(v) * effective + 127) / 255);
            (a, [premultiplied[0], premultiplied[1], premultiplied[2], effective])
        });
        let src_scale = (opacity * 255.).round() as u32 + 1;
        if let Some(replay) = replay {
            for region in &replay.regions {
                if let Some(rect) = visible.intersect(region) {
                    blend_opacity(target, source, bounds, rect, src_scale, solid);
                }
            }
        } else {
            if !crate::recording::defer_raster(target, visible) {
                blend_opacity(target, source, bounds, visible, src_scale, solid);
            }
            crate::recording::opacity(target, source, bounds, visible, src_scale, solid);
        }
        return;
    }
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

fn blend_opacity(
    target: &mut Pixmap, source: tiny_skia::PixmapRef<'_>, bounds: tiny_skia::IntRect,
    rect: tiny_skia::IntRect, src_scale: u32, solid: Option<(u8, [u32; 4])>,
) {
    let src_stride = source.width() as usize * 4;
    let dst_stride = target.width() as usize * 4;
    let src_left = (rect.x() - bounds.x()) as usize * 4;
    let dst_left = rect.x() as usize * 4;
    let src_top = (rect.y() - bounds.y()) as usize;
    let dst_top = rect.y() as usize;
    let width = rect.width() as usize * 4;
    let source = source.data();
    let target = target.data_mut();
    for i in 0..rect.height() as usize {
        let src_start = (src_top + i) * src_stride + src_left;
        let dst_start = (dst_top + i) * dst_stride + dst_left;
        blend_opacity_row(&mut target[dst_start..dst_start + width], &source[src_start..src_start + width], src_scale, solid);
    }
}

fn blend_opacity_row(dst: &mut [u8], src: &[u8], src_scale: u32, solid: Option<(u8, [u32; 4])>) {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    // SAFETY: this build enables AVX2 for the whole program.
    let done = unsafe {
        match solid {
            Some(solid) => opacity_avx2::blend::<true>(dst, src, src_scale, solid),
            None => opacity_avx2::blend::<false>(dst, src, src_scale, (0, [0; 4])),
        }
    };
    #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
    let done = 0;
    for (dst, src) in dst[done..].as_chunks_mut::<4>().0.iter_mut().zip(src[done..].as_chunks::<4>().0) {
        blend_opacity_pixel(dst, src, src_scale, solid);
    }
}

fn blend_opacity_pixel(dst: &mut [u8; 4], src: &[u8; 4], src_scale: u32, solid: Option<(u8, [u32; 4])>) {
    if src[3] == 0 { return; }
    if let Some((_, color)) = solid.filter(|(a, _)| src[3] == *a) {
        let scale = 256 - color[3];
        for (d, s) in dst.iter_mut().zip(color) {
            *d = (s + ((u32::from(*d) * scale) >> 8)).min(255) as u8;
        }
    } else {
        let inv = 65_535 - u32::from(src[3]) * src_scale;
        let dst_scale = (inv + (inv >> 8)) >> 8;
        for (d, &s) in dst.iter_mut().zip(src) {
            *d = ((u32::from(s) * src_scale + u32::from(*d) * dst_scale) >> 8) as u8;
        }
    }
}

// 16-bit sums wrap before `>> 8`, which keeps the same bits as the scalar `as u8` of the 32-bit sum.
#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
mod opacity_avx2 {
    use std::arch::x86_64::*;

    #[target_feature(enable = "avx2")]
    pub(super) fn blend<const SOLID: bool>(dst: &mut [u8], src: &[u8], src_scale: u32, solid: (u8, [u32; 4])) -> usize {
        let len = dst.len().min(src.len()) / 32 * 32;
        let (solid_alpha, [r, g, b, a]) = solid;
        let lanes = Lanes {
            alpha: _mm256_setr_epi8(6, 7, 6, 7, 6, 7, 6, 7, 14, 15, 14, 15, 14, 15, 14, 15,
                6, 7, 6, 7, 6, 7, 6, 7, 14, 15, 14, 15, 14, 15, 14, 15),
            src_scale: _mm256_set1_epi16(src_scale as i16),
            solid_alpha: _mm256_set1_epi16(i16::from(solid_alpha)),
            solid_color: _mm256_setr_epi16(r as i16, g as i16, b as i16, a as i16, r as i16, g as i16, b as i16, a as i16,
                r as i16, g as i16, b as i16, a as i16, r as i16, g as i16, b as i16, a as i16),
            solid_scale: _mm256_set1_epi16(256_i16.wrapping_sub(a as i16)),
        };
        let zero = _mm256_setzero_si256();
        for (dst, src) in dst[..len].as_chunks_mut::<32>().0.iter_mut().zip(src[..len].as_chunks::<32>().0) {
            // SAFETY: both arrays hold 32 bytes, and the loads and the store are unaligned.
            unsafe {
                let s = _mm256_loadu_si256(src.as_ptr().cast());
                let d = _mm256_loadu_si256(dst.as_ptr().cast());
                let low = lanes.blend::<SOLID>(_mm256_unpacklo_epi8(s, zero), _mm256_unpacklo_epi8(d, zero));
                let high = lanes.blend::<SOLID>(_mm256_unpackhi_epi8(s, zero), _mm256_unpackhi_epi8(d, zero));
                _mm256_storeu_si256(dst.as_mut_ptr().cast(), _mm256_packus_epi16(low, high));
            }
        }
        len
    }

    struct Lanes {
        alpha: __m256i,
        src_scale: __m256i,
        solid_alpha: __m256i,
        solid_color: __m256i,
        solid_scale: __m256i,
    }

    impl Lanes {
        #[target_feature(enable = "avx2")]
        #[inline]
        fn blend<const SOLID: bool>(&self, s: __m256i, d: __m256i) -> __m256i {
            let alpha = _mm256_shuffle_epi8(s, self.alpha);
            let transparent = _mm256_cmpeq_epi16(alpha, _mm256_setzero_si256());
            let inv = _mm256_sub_epi16(_mm256_set1_epi16(-1), _mm256_mullo_epi16(alpha, self.src_scale));
            let high = _mm256_srli_epi16::<8>(inv);
            let low_sum = _mm256_add_epi16(_mm256_and_si256(inv, _mm256_set1_epi16(255)), high);
            let dst_scale = _mm256_add_epi16(high, _mm256_srli_epi16::<8>(low_sum));
            let src_scale = _mm256_andnot_si256(transparent, self.src_scale);
            let blended = _mm256_srli_epi16::<8>(_mm256_add_epi16(
                _mm256_mullo_epi16(s, src_scale), _mm256_mullo_epi16(d, dst_scale)));
            if !SOLID { return blended; }
            let scaled = _mm256_srli_epi16::<8>(_mm256_mullo_epi16(d, self.solid_scale));
            let fill = _mm256_min_epu16(_mm256_add_epi16(self.solid_color, scaled), _mm256_set1_epi16(255));
            let solid = _mm256_andnot_si256(transparent, _mm256_cmpeq_epi16(alpha, self.solid_alpha));
            _mm256_blendv_epi8(blended, fill, solid)
        }
    }
}

// The hash chooses a bucket. Full SourceKey equality, including clips, filters and
// SVG inputs, decides reuse. Normalize signed zero to match float equality.
#[derive(Clone)]
pub(super) struct IndexedSourceKey {
    key: Arc<SourceKey>,
    hash: u64,
}

impl PartialEq for IndexedSourceKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.key, &other.key) || self.key == other.key
    }
}
impl Eq for IndexedSourceKey {}
impl Hash for IndexedSourceKey {
    fn hash<H: Hasher>(&self, state: &mut H) { self.hash.hash(state); }
}

impl SourceKey {
    pub(super) fn indexed(self) -> IndexedSourceKey {
        fn bits(x: f32) -> u32 { if x == 0. { 0 } else { x.to_bits() } }
        let mut state = std::collections::hash_map::DefaultHasher::new();
        (self.root, self.transformed, self.size, self.scope, self.suppress_opacity).hash(&mut state);
        [self.origin.0, self.origin.1, self.scale, self.surface_offset.0, self.surface_offset.1].map(bits).hash(&mut state);
        self.extent.map(|(w,h)| [bits(w),bits(h)]).hash(&mut state);
        self.local_ancestors.hash(&mut state);
        self.svg_device_transforms.hash(&mut state);
        for contributor in &self.contributors {
            contributor.gradient_dither.hash(&mut state);
            contributor.image_version.hash(&mut state);
            contributor.id.hash(&mut state);
            contributor.rect.map(|r| [r.x,r.y,r.width,r.height].map(bits)).hash(&mut state);
            [contributor.movement.0, contributor.movement.1, contributor.blur].map(bits).hash(&mut state);
            contributor.matrix.0.map(bits).hash(&mut state);
            contributor.opacity.map(bits).hash(&mut state);
            for clip in [&contributor.box_clip, &contributor.text_clip] {
                clip.as_ref().map(|clip| {
                    let r = clip.viewport_rect((0., 0.));
                    [r.x,r.y,r.width,r.height].map(bits)
                }).hash(&mut state);
            }
        }
        IndexedSourceKey { hash: state.finish(), key: Arc::new(self) }
    }
}

#[derive(Clone, Copy)]
enum ContentSlot { Candidate(u32), Raster(u32) }

struct GroupEntry {
    source: Source,
    key: Option<IndexedSourceKey>,
    bytes: usize,
    frame: u64,
}

#[derive(Default)]
struct GroupSources {
    entries: lru_slab::LruSlab<GroupEntry>,
    retained: HashMap<NodeId, (GroupGeometry, u32)>,
    content: HashMap<IndexedSourceKey, ContentSlot>,
    candidates: lru_slab::LruSlab<IndexedSourceKey>,
    frame: u64,
    bytes: usize,
    protected_bytes: usize,
    protected_entries: usize,
}

impl GroupSources {
    fn begin_frame(&mut self) {
        if self.frame == u64::MAX {
            for (_, entry) in self.entries.iter_mut() { entry.frame = 0; }
            self.frame = 0;
        }
        self.frame += 1;
        self.protected_bytes = 0;
        self.protected_entries = 0;
    }

    fn hit(&mut self, slot: u32) -> Source {
        let entry = self.entries.get_mut(slot);
        if entry.frame != self.frame {
            self.protected_bytes += entry.bytes;
            self.protected_entries += 1;
            entry.frame = self.frame;
        }
        entry.source.clone()
    }

    fn remove(&mut self, slot: u32) {
        let entry = self.entries.remove(slot);
        self.bytes -= entry.bytes;
        if self.frame != 0 && entry.frame == self.frame {
            self.protected_bytes -= entry.bytes;
            self.protected_entries -= 1;
        }
        if let Some(key) = entry.key { self.content.remove(&key); }
        if self.retained.get(&entry.source.node).is_some_and(|&(_, s)| s == slot) {
            self.retained.remove(&entry.source.node);
        }
    }

    fn forget_node(&mut self, id: NodeId) {
        if let Some((_, slot)) = self.retained.remove(&id) {
            if self.entries.peek(slot).key.is_none() { self.remove(slot); }
        }
    }

    // R6 requires checking every retained node once per frame, including hidden groups.
    fn retain_nodes(&mut self, valid: impl Fn(&NodeId) -> bool) {
        let changed: Vec<_> = self.retained.keys().filter(|id| !valid(id)).copied().collect();
        for id in changed { self.forget_node(id); }
    }

    fn retain_keys(&mut self, valid: impl Fn(&SourceKey) -> bool) {
        let invalid: Vec<_> = self.content.iter().filter(|(k, _)| !valid(&k.key)).map(|(_, &s)| s).collect();
        for index in invalid {
            match index {
                ContentSlot::Candidate(slot) => { self.content.remove(&self.candidates.remove(slot)); }
                ContentSlot::Raster(slot) => {
                    let entry = self.entries.peek_mut(slot);
                    self.content.remove(&entry.key.take().unwrap());
                    if !self.retained.get(&entry.source.node).is_some_and(|&(_, s)| s == slot) {
                        self.remove(slot);
                    }
                }
            }
        }
    }

    fn store(&mut self, group: Option<(NodeId, GroupGeometry)>, key: Option<IndexedSourceKey>, source: Source, bytes: usize) -> bool {
        if bytes > SOURCE_BYTES / 2 { return false; }
        if let Some((id, _)) = group { self.forget_node(id); }
        // First observation admits only the node index. Preserve the content key's
        // existing second-observation rule and its bounded history of misses.
        let candidate = key.and_then(|key| {
            match self.content.get(&key) {
                Some(ContentSlot::Candidate(slot)) => Some((key, *slot)),
                Some(ContentSlot::Raster(_)) => None,
                None => {
                    if self.candidates.len() as usize == crate::damage::MAX_PLACED_BOXES {
                        let oldest = self.candidates.lru().unwrap();
                        self.content.remove(&self.candidates.remove(oldest));
                    }
                    let slot = self.candidates.insert(key.clone());
                    self.content.insert(key, ContentSlot::Candidate(slot));
                    None
                }
            }
        });
        if group.is_none() && candidate.is_none() { return false; }
        // Admission can fail without evicting anything. Every eviction below removes
        // one older raster and both reverse links in constant expected time.
        if self.protected_entries >= crate::damage::MAX_PLACED_BOXES || self.protected_bytes + bytes > SOURCE_BYTES {
            return false;
        }
        while self.entries.len() as usize >= crate::damage::MAX_PLACED_BOXES || self.bytes + bytes > SOURCE_BYTES {
            self.remove(self.entries.lru().unwrap());
        }
        let key = candidate.map(|(key, slot)| { self.candidates.remove(slot); key });
        let slot = self.entries.insert(GroupEntry { source, bytes, frame: self.frame, key: key.clone() });
        self.bytes += bytes;
        if self.frame != 0 {
            self.protected_bytes += bytes;
            self.protected_entries += 1;
        }
        if let Some(key) = key { self.content.insert(key, ContentSlot::Raster(slot)); }
        if let Some((id, geometry)) = group {
            self.retained.insert(id, (geometry, slot));
            super::frame_stats::record_layers(|stats| stats.retained_groups_stored += 1);
        }
        true
    }
}

#[derive(Default)]
pub(super) struct PreviewCost {
    elapsed: [Duration; 2],
    samples: u8,
}

impl PreviewCost {
    pub(super) fn choose(&self) -> (bool, bool) {
        if self.samples < 6 {
            (self.samples % 2 == 1, true)
        } else {
            (self.elapsed[1] < self.elapsed[0], false)
        }
    }

    pub(super) fn record(&mut self, elapsed: Duration) {
        self.elapsed[usize::from(self.samples % 2)] += elapsed;
        self.samples += 1;
    }
}

#[derive(Default)]
pub struct VideoLayers {
    pub(super) image_versions: HashMap<NodeId, crate::paint::ImageSourceKey>,
    pub(super) placements: crate::damage::Placements,
    pub(super) svg_ink: std::collections::HashMap<obscura_dom::NodeId, super::SavedSvgInk>,
    pub(super) ink: std::collections::HashMap<obscura_dom::NodeId, tiny_skia::IntRect>,
    pub(super) partial: bool,
    pub(super) changed: Vec<obscura_dom::NodeId>,
    pub(super) full_paint: bool,
    pub(super) projection_viewport: Option<Rect>,
    pub(super) composite_only: HashSet<NodeId>,
    pub(super) classified: bool,
    pub(super) change: crate::frame_change::FrameChange,
    pub(super) unchanged_output: bool,
    pub(super) recorded_damage: bool,
    pub(super) recorded_area: Option<u64>,
    pub(super) deferred_root_ink: bool,
    pub(super) preview_cost: PreviewCost,
    pub(super) replaying_recorded_groups: bool,
    pub(super) previous_recording: Option<crate::recording::Recording>,
    pub(super) recording_storage: crate::recording::Recording,
    sources: GroupSources,
    /// Check every group ink window on the whole surface (the repaint oracle).
    pub verify_windows: bool,
    /// The first ink window check that failed in this frame.
    pub window_failure: Option<String>,
}

impl VideoLayers {
    pub fn use_recorded_damage(&mut self, enabled: bool) {
        self.recorded_damage = enabled;
    }

    pub fn reset_recording(&mut self) {
        self.previous_recording = None;
        self.recorded_area = None;
        self.deferred_root_ink = false;
        self.preview_cost = PreviewCost::default();
    }

    pub fn begin(&mut self, change: crate::frame_change::FrameChange, cacheable: bool, paint_nodes: Option<&[obscura_dom::NodeId]>) {
        use crate::frame_change::FrameChange;
        self.composite_only.clear();
        self.classified = true;
        self.change = change;
        self.unchanged_output = false;
        self.sources.begin_frame();
        self.changed.clear();
        if let Some(nodes) = paint_nodes { self.changed.extend_from_slice(nodes); }
        self.partial = cacheable && paint_nodes.is_some() && (change == FrameChange::Composite || !self.changed.is_empty());
        // A repeated whole frame bypasses paint_video_region and its placement pass.
        if !self.partial { self.sources.retain_nodes(|_| false); }
        if !cacheable || matches!(change, FrameChange::Layout | FrameChange::Paint) {
            let valid = |key: &SourceKey| paint_nodes.filter(|_| cacheable).is_some_and(|nodes|
                (change == FrameChange::Paint || key.independent_geometry) && key.local_ancestors.as_ref().is_some_and(|ancestors|
                    !nodes.iter().any(|node| ancestors.contains(node) || key.contributors.iter().any(|c| c.id == *node))));
            self.sources.retain_keys(valid);
            if !self.partial {
                self.placements = Default::default();
                self.ink.clear();
            }
        }
    }

    pub fn reused_previous_frame(&self) -> bool {
        self.unchanged_output
    }

    pub fn set_raster_changes(&mut self, changes: &[(NodeId, crate::frame_change::RasterChange)], classified: bool) {
        self.classified = classified;
        self.composite_only.extend(changes.iter().filter_map(|&(id, change)|
            (change != crate::frame_change::RasterChange::Content).then_some(id)));
    }

    pub(super) fn invalidate_retained(&mut self) {
        self.sources.retain_nodes(|id| self.partial && self.classified && self.placements.unchanged_groups.contains(id));
    }

    pub(super) fn retained_source(&mut self, id: NodeId, geometry: GroupGeometry, backdrop: bool) -> Option<Source> {
        if self.partial && self.classified && self.placements.changed_roots.contains(&id) {
            super::frame_stats::visit_changed_group(id);
        }
        let current_source = self.replaying_recorded_groups && self.sources.retained.get(&id)
            .is_some_and(|&(_, slot)| self.sources.entries.peek(slot).frame == self.sources.frame);
        let refusal = if backdrop { Some("backdrop") }
            else if current_source { None }
            else if !self.partial || !self.classified { Some("list incomplete") }
            else { self.placements.retention_refusal(id) };
        let reason = if let Some(reason) = refusal { reason }
            else if let Some(&(old, slot)) = self.sources.retained.get(&id) {
                let mut lookup = geometry;
                if self.sources.entries.peek(slot).source.projected.is_some() { lookup.baked_opacity = None; }
                if old == lookup {
                    super::frame_stats::source_work(true);
                    super::frame_stats::record_layers(|stats| { stats.retained_groups += 1; stats.group_hits += 1; });
                    return Some(self.sources.hit(slot));
                }
                super::frame_stats::record_layers(|stats| {
                    for (field, differs) in [
                        ("size", old.size != lookup.size), ("origin", old.origin != lookup.origin),
                        ("raster scale", old.raster_scale != lookup.raster_scale),
                        ("surface offset", old.surface_offset != lookup.surface_offset), ("extent", old.extent != lookup.extent),
                        ("clip scope", old.clip_scope != lookup.clip_scope),
                        ("suppressed opacity", old.suppress_opacity != lookup.suppress_opacity),
                        ("suppressed transform", old.suppress_transform != lookup.suppress_transform),
                        ("local position", old.local_position != lookup.local_position), ("snap offset", old.snap_offset != lookup.snap_offset),
                        ("filter isolation", old.filter_isolation != lookup.filter_isolation),
                        ("projection bounds", old.base_projection_bounds != lookup.base_projection_bounds),
                        ("projection density", old.projection_density != lookup.projection_density), ("baked opacity", old.baked_opacity != lookup.baked_opacity),
                    ] {
                        if differs { *stats.group_geometry_changes.entry(field).or_default() += 1; }
                    }
                });
                "geometry changed"
            } else { "no entry" };
        super::frame_stats::refused_retention(id, reason);
        None
    }

    pub(super) fn report_size(&self) {
        super::frame_stats::cache_size(super::frame_stats::CacheBytes::Sources(self.sources.bytes), self.sources.entries.len() as usize);
    }

    pub(super) fn get(&mut self, key: &IndexedSourceKey) -> Option<Source> {
        let &ContentSlot::Raster(slot) = self.sources.content.get(key)? else { return None };
        super::frame_stats::source_work(true);
        super::frame_stats::record_layers(|stats| stats.group_hits += 1);
        Some(self.sources.hit(slot))
    }

    #[cfg(test)]
    fn remember(&mut self, key: IndexedSourceKey, source: Source) {
        self.remember_group(None, Some(key), source);
    }

    pub(super) fn remember_group(&mut self, group: Option<(NodeId, GroupGeometry)>, key: Option<IndexedSourceKey>, source: Source) {
        let group = group.filter(|(node, _)| {
            let volatile = self.placements.permanently_volatile_subtrees.contains(node);
            if volatile { super::frame_stats::record_layers(|stats| stats.volatile_groups_not_stored += 1); }
            !volatile
        });
        let size = source.image.data().len() * (1 + usize::from(source.filtered.is_some())) + source.projected.as_ref().map_or(0, |stored|
            stored.lock().unwrap_or_else(|e| e.into_inner()).pixels.data().len());
        if self.sources.store(group, key, source, size) { self.report_size(); }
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
    crate::recording::opaque_copy(dst, src.as_ref(), x, y, visible);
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
    crate::recording::opaque_scale(dst, src.as_ref(), matrix);
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn preview_cost_selects_the_faster_paint() {
        for (full, clipped) in [(30, 20), (20, 30), (20, 20)] {
            let mut cost = super::PreviewCost::default();
            for _ in 0..3 {
                assert_eq!(cost.choose(), (false, true));
                cost.record(std::time::Duration::from_millis(full));
                assert_eq!(cost.choose(), (true, true));
                cost.record(std::time::Duration::from_millis(clipped));
            }
            assert_eq!(cost.choose(), (clipped < full, false));
        }
    }
    use super::*;
    use crate::frame_change::FrameChange;

    #[test]
    fn opacity_rows_match_the_scalar_formula_for_every_alpha_and_opacity() {
        fn reference(dst: &mut [u8], src: &[u8], src_scale: u32, solid: Option<(u8, [u32; 4])>) {
            for (src, dst) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
                if src[3] == 0 { continue; }
                if let Some((_, color)) = solid.filter(|(a, _)| src[3] == *a) {
                    let scale = 256 - color[3];
                    for (d, s) in dst.iter_mut().zip(color) {
                        *d = (s + ((u32::from(*d) * scale) >> 8)).min(255) as u8;
                    }
                } else {
                    let inv = 65_535 - u32::from(src[3]) * src_scale;
                    let dst_scale = (inv + (inv >> 8)) >> 8;
                    for (d, &s) in dst.iter_mut().zip(src) {
                        *d = ((u32::from(s) * src_scale + u32::from(*d) * dst_scale) >> 8) as u8;
                    }
                }
            }
        }
        let mut seed = 0x2545_f491_u32;
        let mut byte = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        };
        let pixels = 256 * 8;
        for opacity in 0..=255_u32 {
            let src: Vec<u8> = (0..pixels).flat_map(|i| {
                let alpha = (i % 256) as u8;
                let rgb = |b: u8| if i % 61 == 0 { b } else { (u16::from(b) % (u16::from(alpha) + 1)) as u8 };
                [rgb(byte()), rgb(byte()), rgb(byte()), alpha]
            }).collect();
            let dst: Vec<u8> = (0..pixels * 4).map(|_| byte()).collect();
            let solid_alpha = byte();
            let effective = (f32::from(solid_alpha) * opacity as f32 / 255.).round() as u32;
            let premultiplied = [byte(), byte(), byte()].map(|v| (u32::from(v) * effective + 127) / 255);
            let solid = (solid_alpha, [premultiplied[0], premultiplied[1], premultiplied[2], effective]);
            for solid in [None, Some(solid), Some((0, [0; 4]))] {
                for (start, len) in [(0, pixels), (5, 1), (9, 7), (3, 8), (17, 9), (1, 31), (40, 33), (64, 255)] {
                    let range = start * 4..(start + len) * 4;
                    let mut expected = dst.clone();
                    reference(&mut expected[range.clone()], &src[range.clone()], opacity + 1, solid);
                    let mut actual = dst.clone();
                    blend_opacity_row(&mut actual[range.clone()], &src[range], opacity + 1, solid);
                    assert_eq!(actual, expected, "opacity {opacity}, solid {solid:?}, start {start}, len {len}");
                }
            }
        }
    }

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
                        draw_group(&mut full, x, y, src.as_ref(), &paint, mask, None, None);
                        let mut actual = base.clone();
                        draw_group(&mut actual, x, y, src.as_ref(), &paint, mask, Some(&replay), None);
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
    fn both_group_indices_share_one_frame_protected_raster_budget() {
        let mut layers = VideoLayers::default();
        let geometry = GroupGeometry {
            size: (4, 4), origin: (0., 0.), raster_scale: 1., surface_offset: (0., 0.),
            extent: None, clip_scope: None, suppress_opacity: None, suppress_transform: None,
            local_position: (0., 0.), snap_offset: (0., 0.), base_projection_bounds: None, projection_density: None, baked_opacity: None, filter_isolation: false,
        };
        let key = |root| SourceKey {
            root, transformed: false, size: geometry.size, origin: geometry.origin, scale: 1.,
            scope: None, suppress_opacity: None, surface_offset: geometry.surface_offset,
            extent: None, contributors: Vec::new(), svg_device_transforms: Vec::new(), local_ancestors: None, independent_geometry: false,
        }.indexed();
        layers.begin(FrameChange::Composite, true, Some(&[]));
        for index in 0..=crate::damage::MAX_PLACED_BOXES {
            let node = NodeId::new(index as u32);
            let source = Source::new(node, Pixmap::new(4, 4).unwrap(), (0, 0), false);
            for _ in 0..2 { layers.remember_group(Some((node, geometry)), Some(key(node)), source.clone()); }
            assert_eq!(layers.sources.retained.contains_key(&node), index < crate::damage::MAX_PLACED_BOXES);
            assert_eq!(layers.get(&key(node)).is_some(), index < crate::damage::MAX_PLACED_BOXES);
        }
        assert_eq!(layers.sources.bytes, crate::damage::MAX_PLACED_BOXES * 64);
        layers.begin(FrameChange::Composite, true, None);
        assert!(layers.sources.retained.is_empty());
        assert_eq!(layers.sources.bytes, crate::damage::MAX_PLACED_BOXES * 64);
        layers.begin(FrameChange::Layout, true, None);
        assert_eq!(layers.sources.bytes, 0);

        // Fill the byte budget, protect two slots, then reuse the oldest slot.
        // A rejected larger admission must leave both indices of the old raster intact.
        let insert = |cache: &mut GroupSources, index, bytes| {
            let node = NodeId::new(index);
            let source = Source::new(node, Pixmap::new(4, 4).unwrap(), (0, 0), false);
            cache.store(Some((node, geometry)), Some(key(node)), source, bytes)
        };
        let third = SOURCE_BYTES / 3;
        for index in 0..3 {
            for _ in 0..2 { assert!(insert(&mut layers.sources, index, third)); }
        }
        layers.begin(FrameChange::Composite, true, Some(&[]));
        for index in 0..2 { assert!(layers.get(&key(NodeId::new(index))).is_some()); }
        assert!(!insert(&mut layers.sources, 3, SOURCE_BYTES / 2));
        assert!(layers.sources.retained.contains_key(&NodeId::new(2)));
        assert!(insert(&mut layers.sources, 3, third));
        assert!(!layers.sources.retained.contains_key(&NodeId::new(2)));
        assert!(layers.get(&key(NodeId::new(2))).is_none());
        assert!(layers.get(&key(NodeId::new(3))).is_some());
        assert_eq!(layers.sources.bytes, SOURCE_BYTES);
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
            svg_device_transforms: Vec::new(),
            local_ancestors: None,
            independent_geometry: false,
            extent: None,
            scope: None,
            suppress_opacity: None,
            surface_offset: (0., 0.),
        }.indexed();
        let image = Source::new(obscura_dom::NodeId::new(1), Pixmap::new(4, 4).unwrap(), (0, 0), false);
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
            assert!(!layers.partial);
            layers.begin(FrameChange::Composite, true, Some(&[]));
            assert!(layers.partial);
            layers.begin(change, cacheable, None);
            assert!(layers.get(&key()).is_none());
        }
    }

    #[test]
    fn raster_cache_caps_bytes_and_waits_for_a_second_use() {
        let mut cache = Cache::<_, _, COVERAGE_BYTES>::default();
        let bytes = COVERAGE_BYTES / 2;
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
        assert_eq!(cache.bytes, COVERAGE_BYTES);
    }

    #[test]
    fn gradients_drawn_every_frame_hit_after_their_second_use() {
        let mut cache = Cache::<_, _, GRADIENT_BYTES>::default();
        for frame in 1..=4 {
            cache.begin_frame();
            for key in 0..3 {
                if frame <= 2 {
                    assert_eq!(cache.get(&key), None);
                    let admission = cache.put(key, key, 8_294_400);
                    assert_eq!(admission, if frame == 1 { Admission::FirstUse } else {
                        Admission::Stored { evicted: 0, evicted_bytes: 0 }
                    });
                } else {
                    assert_eq!(cache.get(&key), Some(&key));
                }
            }
        }
    }

    #[test]
    fn a_byte_limited_gradient_miss_preserves_every_image_used_this_frame() {
        use crate::style::image_values::{source, ImageSource};
        let ImageSource::Gradient(gradient) = source("linear-gradient(red,blue)", &Default::default()).unwrap() else { panic!() };
        let key = |i| GradientTile {
            inputs: GradientInputs {
                gradient: gradient.clone(), logical: (1920., 1080.), font_size: 12. + i as f32,
                dark: false, line_height: None, container_bases: None, rem: 16., viewport: (1920., 1080.),
            },
            raster: (1920, 1080),
            direct: None,
        };
        let raster = || Pixmap::new(1920, 1080);
        let mut layers = RasterLayers::default();
        layers.gradients.begin_frame();
        for i in 0..6 {
            layers.gradient(key(i), raster).unwrap();
            layers.gradient(key(i), raster).unwrap();
        }
        layers.gradients.begin_frame();
        for i in 0..6 { layers.gradient(key(i), || panic!("lost gradient {i}")).unwrap(); }
        layers.gradient(key(6), raster).unwrap();
        let (image, stats) = super::super::frame_stats::measure(super::super::FrameStage::Primitive, || {
            layers.gradient(key(6), || {
                let mut image = raster()?;
                image.data_mut()[..4].copy_from_slice(&[19, 52, 118, 255]);
                Some(image)
            }).unwrap()
        });
        assert_eq!(&image.data()[..4], &[19, 52, 118, 255]);
        assert_eq!(stats.gradient_no_room, 1);
        assert!(layers.gradients.get(&key(6)).is_none());
        for i in 0..6 { layers.gradient(key(i), || panic!("evicted gradient {i}")).unwrap(); }
        assert_eq!(layers.gradients.bytes, 49_766_400);
        layers.gradients.begin_frame();
        layers.gradient(key(6), raster).unwrap();
        assert!(layers.gradients.get(&key(6)).is_some());
    }

    #[test]
    fn the_entry_limit_preserves_images_used_this_frame() {
        let mut cache = Cache::<_, _, GRADIENT_BYTES>::default();
        cache.begin_frame();
        for key in 0..=MAX_ENTRIES {
            cache.put(key, key, 16);
            let admission = cache.put(key, key, 16);
            if key == MAX_ENTRIES { assert_eq!(admission, Admission::NoRoom); }
        }
        for key in 0..MAX_ENTRIES { assert_eq!(cache.get(&key), Some(&key)); }
        assert_eq!(cache.get(&MAX_ENTRIES), None);
        cache.in_frame = false;
        assert_eq!(cache.put(MAX_ENTRIES, MAX_ENTRIES, 16), Admission::Stored { evicted: 1, evicted_bytes: 16 });
        assert_eq!(cache.put(100, 100, GRADIENT_BYTES / 2 + 1), Admission::TooLarge);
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
