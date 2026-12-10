use std::collections::HashMap;
use std::sync::{Arc, Weak};

use obscura_dom::NodeId;
use tiny_skia::{Pixmap, PixmapPaint, Transform};
use usvg::fontdb::Database;

use super::frame_stats::{record_layers, svg_raster_work, svg_retained_bytes, svg_split_outcome, SvgRasterWork, SvgSplitOutcome};
use super::{crop_isolated_layer, layers::RasterLayers, parse_svg_tree, prepare_svg_region,
    svg_with_root_viewport, InlineSvgViewport, ParsedSvg, PreparedInlineSvg, PreparedSvgRegion, SvgLayerBounds};

use crate::Rect;

#[path = "svg_split.rs"]
mod split;

const MAX_BYTES: usize = 50_331_648;
const MAX_OVERFLOW_BYTES: usize = 33_554_432;
const MAX_HISTORY_BYTES: usize = 524_288;

type Raster = (Arc<Pixmap>, i32, i32);
type Markup = Arc<Vec<u8>>;

#[derive(PartialEq)]
enum RasterSource {
    Document(Markup),
    Segment(Markup),
    Prefix { context: Arc<split::Context>, children: Vec<Markup> },
}

#[derive(Clone, Copy, PartialEq)]
struct RasterBounds {
    width: u32,
    height: u32,
    x: i32,
    y: i32,
}

#[derive(Clone, Copy)]
struct RasterTarget {
    bounds: RasterBounds,
    transform: Option<Transform>,
}

impl RasterTarget {
    fn canvas(self) -> Option<Pixmap> {
        Pixmap::new(self.bounds.width, self.bounds.height)
    }
}

struct RasterInputs {
    width: u32,
    height: u32,
    fonts: Arc<Database>,
    inline_viewport: bool,
    images: Vec<(String, Arc<[u8]>)>,
    overflow: Option<[u32; 4]>,
    viewport: [u32; 2],
    zoom: u32,
    text_device_transform: Option<[u32; 4]>,
    target: Option<RasterBounds>,
}

impl PartialEq for RasterInputs {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && Arc::as_ptr(&self.fonts) == Arc::as_ptr(&other.fonts)
            && self.inline_viewport == other.inline_viewport
            && self.overflow == other.overflow
            && self.viewport == other.viewport
            && self.zoom == other.zoom
            && self.text_device_transform == other.text_device_transform
            && self.target == other.target
            && self.images == other.images
    }
}

#[derive(PartialEq)]
struct SvgKey {
    source: RasterSource,
    inputs: Arc<RasterInputs>,
}

impl SvgKey {
    #[cfg(test)]
    fn new(
        markup: Vec<u8>,
        width: u32,
        height: u32,
        fonts: &Arc<Database>,
        inline_viewport: bool,
        images: &HashMap<String, Arc<[u8]>>,
        overflow: Option<Rect>,
        viewport: (f32, f32),
        zoom: f32,
    ) -> Self {
        let inputs = RasterInput::new(width, height, fonts, inline_viewport, images, overflow, viewport, zoom);
        Self { source: RasterSource::Document(Arc::new(markup)), inputs: inputs.key(None) }
    }

    fn entry_bytes(&self, raster: &Pixmap) -> usize {
        let markup_bytes = match &self.source {
            RasterSource::Document(markup) | RasterSource::Segment(markup) => markup.capacity(),
            RasterSource::Prefix { context, children } => context.bytes()
                + children.iter().map(|child| child.capacity() + size_of::<Markup>()).sum::<usize>(),
        };
        let bytes = size_of::<(Self, Arc<Pixmap>, i32, i32, Option<SvgLayerBounds>)>() + size_of::<Pixmap>() + size_of::<RasterInputs>()
            + raster.data().len() + markup_bytes
            + self.inputs.images.capacity() * size_of::<(String, Arc<[u8]>)>();
        self.inputs.images.iter().fold(bytes, |size, (href, data)| {
            size.saturating_add(href.capacity()).saturating_add(data.len())
        })
    }
}

struct RasterInput<'a> {
    width: u32,
    height: u32,
    fonts: &'a Arc<Database>,
    inline_viewport: bool,
    images: &'a HashMap<String, Arc<[u8]>>,
    overflow: Option<Rect>,
    viewport: (f32, f32),
    zoom: f32,
    text_device_transform: Option<Transform>,
}

impl<'a> RasterInput<'a> {
    fn new(
        width: u32,
        height: u32,
        fonts: &'a Arc<Database>,
        inline_viewport: bool,
        images: &'a HashMap<String, Arc<[u8]>>,
        overflow: Option<Rect>,
        viewport: (f32, f32),
        zoom: f32,
    ) -> Self {
        Self { width, height, fonts, inline_viewport, images, overflow, viewport, zoom, text_device_transform: None }
    }

    fn key(&self, target: Option<RasterBounds>) -> Arc<RasterInputs> {
        let mut images: Vec<_> = self.images.iter().map(|(href, bytes)| (href.clone(), bytes.clone())).collect();
        images.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Arc::new(RasterInputs {
            width: self.width,
            height: self.height,
            fonts: self.fonts.clone(),
            inline_viewport: self.inline_viewport,
            images,
            overflow: self.overflow.map(|r| [r.x, r.y, r.width, r.height].map(f32::to_bits)),
            viewport: [self.viewport.0, self.viewport.1].map(f32::to_bits),
            zoom: self.zoom.to_bits(),
            text_device_transform: self.text_device_transform.map(super::svg_transform_bits),
            target,
        })
    }

    fn parse(&self, viewport_svg: &[u8]) -> Option<ParsedSvg> {
        let tree = parse_svg_tree(viewport_svg, self.width, self.height, self.fonts, self.inline_viewport,
            self.images, self.zoom, self.text_device_transform)?;
        record_layers(|stats| stats.svg_trees_parsed += 1);
        Some(tree)
    }

    fn document<'b>(&self, bytes: &[u8], normalized: &'b mut Option<Option<Vec<u8>>>) -> Option<&'b [u8]> {
        if self.width == 0 || self.height == 0 { return None; }
        normalized.get_or_insert_with(|| {
            svg_with_root_viewport(bytes, self.viewport.0, self.viewport.1, self.inline_viewport)
        }).as_deref()
    }

    fn render(&self, tree: ParsedSvg) -> Option<Raster> {
        let (pixmap, x, y) = tree.region(self.width, self.height, self.overflow)?.raster()?;
        svg_raster_work(SvgRasterWork::Rendered(u64::from(pixmap.width()) * u64::from(pixmap.height())));
        Some((Arc::new(pixmap), x, y))
    }

    fn split_target(&self, bytes: &[u8], parsed: &mut Option<Option<ParsedSvg>>) -> Option<RasterTarget> {
        if self.overflow.is_none() {
            return Some(RasterTarget {
                bounds: RasterBounds { width: self.width, height: self.height, x: 0, y: 0 },
                transform: None,
            });
        }
        let tree = parsed.get_or_insert_with(|| self.parse(bytes)).as_ref()?;
        let size = tree.tree.size();
        let (x, y, width, height, transform) = tree.geometry(self.width, self.height, self.overflow)?;
        ((size.width(), size.height()) == self.viewport).then_some(RasterTarget {
            bounds: RasterBounds { width, height, x, y },
            transform: Some(transform),
        })
    }

    fn prepare_segment(&self, bytes: &[u8], target: RasterTarget) -> Option<PreparedSvgRegion> {
        let mut region = prepare_svg_region(bytes, self.width, self.height, self.fonts, self.inline_viewport,
            self.images, None, self.zoom, self.text_device_transform)?;
        let size = region.tree.size();
        if let Some(transform) = target.transform {
            region.width = target.bounds.width;
            region.height = target.bounds.height;
            region.x = target.bounds.x;
            region.y = target.bounds.y;
            region.transform = transform;
        }
        ((size.width(), size.height()) == self.viewport).then_some(region)
    }

    fn draw_segment(&self, region: &PreparedSvgRegion, canvas: &mut Pixmap) -> Option<()> {
        region.draw(canvas)?;
        svg_raster_work(SvgRasterWork::Rendered(u64::from(canvas.width()) * u64::from(canvas.height())));
        Some(())
    }
}

struct History {
    frame: u64,
    context: Arc<split::Context>,
    children: Vec<Markup>,
    whole: Weak<Vec<u8>>,
    bytes: usize,
}

#[derive(Default)]
pub(super) struct WholeSvg {
    normalized: Option<Option<Vec<u8>>>,
    parsed: Option<Option<ParsedSvg>>,
}

#[derive(Default)]
pub(super) struct SvgRasters {
    entries: Vec<(SvgKey, Arc<Pixmap>, i32, i32, Option<SvgLayerBounds>)>,
    pub(super) prepared: HashMap<NodeId, (InlineSvgViewport, PreparedInlineSvg, WholeSvg)>,
    bytes: usize,
    frame: u64,
    used_this_frame: usize,
    history: HashMap<NodeId, History>,
    history_bytes: usize,
}

impl SvgRasters {
    pub(super) fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.used_this_frame = 0;
        self.prepared.clear();
        self.history.retain(|_, entry| self.frame.wrapping_sub(entry.frame) <= 1);
        self.history_bytes = self.history.values().map(|entry| entry.bytes).sum();
    }

    pub(super) fn query_bounds(
        &mut self, owner: NodeId, source: PreparedInlineSvg, geometry: InlineSvgViewport,
        fonts: &Arc<Database>, zoom: f32,
    ) -> Option<SvgLayerBounds> {
        let mut inputs = RasterInput::new(geometry.snapped.width as u32, geometry.snapped.height as u32,
            fonts, true, &source.images, geometry.overflow, geometry.css_size, zoom);
        inputs.text_device_transform = source.text_device_transform;
        let key = SvgKey { source: RasterSource::Document(source.markup.clone()), inputs: inputs.key(None) };
        let mut whole = WholeSvg::default();
        let bounds = self.entries.iter().rev().find(|entry| entry.0 == key).and_then(|entry| entry.4)
            .or_else(|| {
                let tree = inputs.document(&source.markup, &mut whole.normalized).and_then(|svg| inputs.parse(svg));
                let bounds = tree.as_ref().map(ParsedSvg::layer_bounds);
                whole.parsed = Some(tree);
                bounds
            });
        self.prepared.insert(owner, (geometry, source, whole));
        bounds
    }

    pub(super) fn take_prepared(
        &mut self, owner: NodeId, geometry: InlineSvgViewport,
    ) -> Option<(PreparedInlineSvg, WholeSvg)> {
        let (recorded, source, whole) = self.prepared.remove(&owner)?;
        (recorded == geometry).then_some((source, whole))
    }

    fn get(&mut self, key: &SvgKey) -> Option<Raster> {
        let index = self.entries.iter().rposition(|entry| entry.0 == *key)?;
        Some(self.touch(index))
    }

    fn touch(&mut self, index: usize) -> Raster {
        if index < self.entries.len() - self.used_this_frame {
            self.used_this_frame += 1;
        }
        self.entries[index..].rotate_left(1);
        let (_, pixmap, x, y, _) = self.entries.last().unwrap();
        (pixmap.clone(), *x, *y)
    }

    fn make_room(&mut self, bytes: usize, limit: usize) -> bool {
        let mut total = self.bytes + bytes;
        let mut evict = 0;
        for (old_key, old_raster, ..) in &self.entries[..self.entries.len() - self.used_this_frame] {
            if total <= limit {
                break;
            }
            total -= old_key.entry_bytes(old_raster);
            evict += 1;
        }
        if total > limit {
            return false;
        }
        self.entries.drain(..evict);
        self.bytes = total;
        true
    }

    fn insert(&mut self, key: SvgKey, (pixmap, x, y): &Raster, limit: usize, bounds: Option<SvgLayerBounds>) -> bool {
        let bytes = key.entry_bytes(pixmap);
        if bytes > MAX_BYTES / 2 || !self.make_room(bytes, limit) {
            return false;
        }
        self.entries.push((key, pixmap.clone(), *x, *y, bounds));
        self.used_this_frame += 1;
        svg_retained_bytes(self.bytes);
        true
    }

    fn longest_prefix(&mut self, args: &RasterInputs, scene: &split::Scene) -> Option<(usize, Raster)> {
        let mut best = None;
        let mut length = 0;
        for (index, (key, ..)) in self.entries.iter().enumerate().rev() {
            let RasterSource::Prefix { context, children } = &key.source else { continue; };
            if children.len() <= length || children.len() > scene.children.len()
                || key.inputs.as_ref() != args || *context != scene.context
            {
                continue;
            }
            if children.iter().zip(&scene.children).all(|(before, child)| *before == child.markup) {
                length = children.len();
                best = Some(index);
            }
        }
        best.map(|index| (length, self.touch(index)))
    }

    fn snapshot_boundary(&self, owner: NodeId, scene: &split::Scene) -> Option<(usize, usize)> {
        let bytes = size_of::<(NodeId, History)>() + scene.context.bytes()
            + scene.children.iter().map(|child| child.markup.capacity() + size_of::<Markup>()).sum::<usize>();
        let previous = self.history.get(&owner);
        if previous.is_some_and(|entry| entry.frame == self.frame)
            || self.history_bytes + bytes - previous.map_or(0, |entry| entry.bytes) > MAX_HISTORY_BYTES
        {
            return None;
        }
        let boundary = previous.map_or_else(|| scene.priming_boundary(), |entry| {
            if entry.context != scene.context {
                return 0;
            }
            entry.children.iter().zip(&scene.children).take_while(|(before, child)| **before == child.markup).count()
        });
        Some((boundary, bytes))
    }

    fn remember(&mut self, owner: NodeId, scene: split::Scene, bytes: usize) {
        let record = History {
            frame: self.frame, context: scene.context,
            children: scene.children.into_iter().map(|child| child.markup).collect(),
            whole: Weak::new(), bytes,
        };
        if let Some(old) = self.history.insert(owner, record) {
            self.history_bytes -= old.bytes;
        }
        self.history_bytes += bytes;
    }

    fn refresh_whole_history(&mut self, owner: NodeId, markup: &Markup) {
        let Some(entry) = self.history.get_mut(&owner) else { return; };
        if entry.whole.upgrade().as_ref() == Some(markup) {
            entry.frame = self.frame;
        } else {
            self.history_bytes -= self.history.remove(&owner).unwrap().bytes;
        }
    }
}

fn is_isolated_source(mut group: &usvg::Group) -> bool {
    loop {
        match group.children() {
            [] => return true,
            [usvg::Node::Group(child)] => {
                if child.should_isolate() {
                    return (!child.filters().is_empty() || child.clip_path().is_some() || child.mask().is_some())
                        && child.opacity().get() == 1. && child.blend_mode() == usvg::BlendMode::Normal && !child.isolate();
                }
                group = child;
            }
            _ => return false,
        }
    }
}

fn alone_segment(
    cache: &mut SvgRasters,
    inputs: &RasterInput<'_>,
    args: Arc<RasterInputs>,
    markup: Markup,
    target: RasterTarget,
    limit: usize,
) -> Option<(Raster, bool)> {
    let key = SvgKey { source: RasterSource::Segment(markup.clone()), inputs: args };
    if let Some(raster) = cache.get(&key) {
        svg_raster_work(SvgRasterWork::Reused);
        return Some((raster, true));
    }
    let region = inputs.prepare_segment(&markup, target)?;
    if !is_isolated_source(region.tree.root()) {
        return None;
    }
    let mut surface = target.canvas()?;
    inputs.draw_segment(&region, &mut surface)?;
    let (surface, x, y) = crop_isolated_layer(surface, 0)
        .or_else(|| Some((Pixmap::new(1, 1)?, 0, 0)))?;
    let raster = (Arc::new(surface), x as i32, y as i32);
    let stored = cache.insert(key, &raster, limit, None);
    if !stored {
        svg_raster_work(SvgRasterWork::NotStored);
    }
    Some((raster, stored))
}

fn snapshot(
    cache: &mut SvgRasters, args: &Arc<RasterInputs>, scene: &split::Scene, count: usize,
    pixels: Arc<Pixmap>, target: RasterTarget, limit: usize,
) {
    let key = SvgKey {
        source: RasterSource::Prefix {
            context: scene.context.clone(),
            children: scene.children[..count].iter().map(|child| child.markup.clone()).collect(),
        },
        inputs: args.clone(),
    };
    if !cache.insert(key, &(pixels, target.bounds.x, target.bounds.y), limit, None) {
        svg_raster_work(SvgRasterWork::NotStored);
    }
}

fn split_raster(
    cache: &mut SvgRasters, owner: NodeId, inputs: &RasterInput<'_>, scene: split::Scene, target: RasterTarget,
) -> Option<Raster> {
    let bounds = target.bounds;
    let count = scene.children.len();
    let canvas_bytes = (u64::from(bounds.width) * u64::from(bounds.height)).saturating_mul(4);
    if count < 2 || canvas_bytes > (MAX_BYTES / 4) as u64 {
        return None;
    }
    let args = inputs.key(Some(bounds));
    let boundary = cache.snapshot_boundary(owner, &scene);
    let store_at = boundary.map_or(0, |(index, _)| index);
    let prefix = cache.longest_prefix(&args, &scene);
    if prefix.is_none() && (store_at == 0 || store_at == count)
        && !scene.children.iter().any(|child| child.alone)
    {
        if let Some((_, bytes)) = boundary {
            cache.remember(owner, scene, bytes);
        }
        return None;
    }
    let budget = if inputs.overflow.is_some() { MAX_OVERFLOW_BYTES } else { MAX_BYTES };
    let limit = budget - canvas_bytes as usize;
    if !cache.make_room(0, limit) {
        return None;
    }

    let (mut index, mut canvas) = if let Some((length, raster)) = prefix {
        svg_raster_work(SvgRasterWork::Reused);
        if length == count {
            if let Some((_, bytes)) = boundary {
                cache.remember(owner, scene, bytes);
            }
            return Some(raster);
        }
        (length, (*raster.0).clone())
    } else {
        (0, target.canvas()?)
    };

    let mut all_resident = true;
    while index < count {
        let end = if scene.children[index].alone {
            let end = index + 1;
            let markup = Arc::new(scene.markup(index..end));
            let ((image, x, y), stored) = alone_segment(cache, inputs, args.clone(), markup, target, limit)?;
            all_resident &= stored;
            canvas.draw_pixmap(x, y, image.as_ref().as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            end
        } else {
            let run_end = scene.children[index..].iter().position(|child| child.alone)
                .map_or(count, |offset| index + offset);
            let end = if all_resident && index < store_at { run_end.min(store_at) } else { run_end };
            let region = inputs.prepare_segment(&scene.markup(index..end), target)?;
            inputs.draw_segment(&region, &mut canvas)?;
            end
        };
        if all_resident && end == store_at && end < count {
            snapshot(cache, &args, &scene, end, Arc::new(canvas.clone()), target, limit);
        }
        index = end;
    }
    let canvas = Arc::new(canvas);
    if all_resident && store_at == count {
        snapshot(cache, &args, &scene, count, canvas.clone(), target, limit);
    }
    if let Some((_, bytes)) = boundary {
        cache.remember(owner, scene, bytes);
    }
    Some((canvas, bounds.x, bounds.y))
}

fn eligible_scene(inputs: &RasterInput<'_>, source: &[u8], whole: &mut WholeSvg) -> Result<(split::Scene, RasterTarget), SvgSplitOutcome> {
    use SvgSplitOutcome as Outcome;
    if !inputs.inline_viewport {
        return Err(Outcome::Viewport);
    }
    if source.len() > MAX_HISTORY_BYTES {
        return Err(Outcome::Unavailable);
    }
    let viewport_svg = inputs.document(source, &mut whole.normalized).ok_or(Outcome::Viewport)?;
    let source = std::str::from_utf8(viewport_svg).map_err(|_| Outcome::Context)?;
    let doc = split::Document::parse(source).ok_or(Outcome::Context)?;
    if !doc.root_independent() { return Err(Outcome::Root); }
    if !doc.fixed_viewport_without_background() { return Err(Outcome::Viewport); }
    if doc.child_count() < 2 { return Err(Outcome::Children); }
    if !doc.styles_independent() { return Err(Outcome::Style); }
    if !doc.references_independent() { return Err(Outcome::References); }
    if !doc.context_independent() { return Err(Outcome::Context); }
    let scene = doc.scene().ok_or(Outcome::Unavailable)?;
    let target = inputs.split_target(viewport_svg, &mut whole.parsed).ok_or(Outcome::Viewport)?;
    Ok((scene, target))
}

pub(super) fn raster(
    layers: &mut RasterLayers,
    owner: NodeId,
    markup: impl Into<Markup>,
    width: u32,
    height: u32,
    fonts: &Arc<Database>,
    inline_viewport: bool,
    images: &HashMap<String, Arc<[u8]>>,
    overflow: Option<Rect>,
    viewport: (f32, f32),
    zoom: f32,
    text_device_transform: Option<Transform>,
    mut whole: WholeSvg,
) -> Option<Raster> {
    let mut inputs = RasterInput::new(width, height, fonts, inline_viewport, images, overflow, viewport, zoom);
    inputs.text_device_transform = text_device_transform;
    let markup = markup.into();
    if layers.disabled {
        let raster = inputs.render(inputs.parse(inputs.document(&markup, &mut whole.normalized)?)?)?;
        if crate::recording::is_active() {
            let key = SvgKey { source: RasterSource::Document(markup), inputs: inputs.key(None) };
            crate::recording::raster_recipe(&raster.0, key);
        }
        return Some(raster);
    }
    svg_retained_bytes(layers.svg.bytes);
    let key = SvgKey { source: RasterSource::Document(markup.clone()), inputs: inputs.key(None) };
    if let Some(raster) = layers.svg.get(&key) {
        layers.svg.refresh_whole_history(owner, &markup);
        svg_raster_work(SvgRasterWork::Reused);
        return Some(raster);
    }
    match eligible_scene(&inputs, &markup, &mut whole) {
        Ok((scene, target)) => {
            let single_run = scene.children.iter().all(|child| !child.alone);
            if let Some(raster) = split_raster(&mut layers.svg, owner, &inputs, scene, target) {
                svg_split_outcome(SvgSplitOutcome::Split);
                return Some(raster);
            }
            svg_split_outcome(if single_run { SvgSplitOutcome::SingleRun } else { SvgSplitOutcome::Unavailable });
        }
        Err(reason) => svg_split_outcome(reason),
    }
    let tree = whole.parsed.unwrap_or_else(||
        inputs.document(&markup, &mut whole.normalized).and_then(|svg| inputs.parse(svg)))?;
    let bounds = overflow.is_some().then(|| tree.layer_bounds());
    let raster = inputs.render(tree)?;
    let limit = if overflow.is_some() { MAX_OVERFLOW_BYTES } else { MAX_BYTES };
    if !layers.svg.insert(key, &raster, limit, bounds) {
        svg_raster_work(SvgRasterWork::NotStored);
    } else if let Some(entry) = layers.svg.history.get_mut(&owner).filter(|entry| entry.frame == layers.svg.frame) {
        entry.whole = Arc::downgrade(&markup);
    }
    Some(raster)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::render_svg_region;
    use crate::paint::frame_stats::{measure, FrameStage};

    const ROOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="128" height="96""#;
    const DEFS: &str = r##"<defs>
        <clipPath id="clip"><circle cx="40" cy="40" r="32"/></clipPath>
        <filter id="blur"><feGaussianBlur stdDeviation="1.7"/></filter>
        <linearGradient id="gradient"><stop stop-color="tomato"/><stop offset="1" stop-color="navy"/></linearGradient>
        <pattern id="pattern" patternUnits="userSpaceOnUse" width="9" height="7"><rect width="5" height="6" fill="#125839"/></pattern>
        <symbol id="symbol" viewBox="0 0 10 10"><path d="M0 0 L10 2 L5 10 Z" fill="gold"/></symbol>
    </defs>"##;

    fn document(root: &str, children: &str) -> String {
        format!("{ROOT} {root}>{children}</svg>")
    }

    fn render_whole_document(inputs: &RasterInput<'_>, source: &[u8]) -> Raster {
        let (pixels, x, y) = render_svg_region(source, inputs.width, inputs.height, inputs.fonts,
            inputs.inline_viewport, inputs.images, inputs.overflow, inputs.viewport, inputs.zoom,
            inputs.text_device_transform).unwrap();
        (Arc::new(pixels), x, y)
    }

    #[test]
    fn svg_split_guards_check_the_root_context_and_sibling_relationships() {
        let renderable = r#"<rect width="23" height="41"/><circle r="4"/>"#;
        for name in ["opacity", "filter", "mask", "clip-path", "mix-blend-mode", "isolation"] {
            for root in [format!(r#"{name}="inherit""#), format!(r#"style=" {name}: inherit ""#)] {
                let source = document(&root, renderable);
                assert!(!split::Document::parse(&source).unwrap().root_independent(), "{root}");
            }
        }
        for (children, independent) in [
            (r##"<defs><path id="shape" d="M0 0H4"/></defs><use xlink:href=" #shape "/><rect/>"##, true),
            (r##"<defs><linearGradient id="fill"/></defs><rect fill="url( '#fill' )"/><rect/>"##, true),
            (r##"<rect id="sibling"/><use href="&#35;sibling"/>"##, false),
            (r##"<defs><linearGradient id="fill"/></defs><rect id="fill"/><rect fill="url(#fill)"/>"##, false),
            (r##"<rect fill="url(#absent)"/><circle/>"##, false),
            (r##"<filter id="sibling"/><g filter="url (#sibling)"/>"##, false),
        ] {
            let source = document("", children);
            assert_eq!(split::Document::parse(&source).unwrap().references_independent(), independent, "{children}");
        }
        for (children, independent) in [
            ("<style>svg > g .c {fill: red}</style><rect/><g/>", true),
            ("<defs><g><style>g {fill: red}</style><defs/></g></defs><rect/><g/>", true),
            ("<rect/><g><style>g {fill: red}</style></g>", false),
            ("<rect/><g><defs/></g>", false),
        ] {
            let source = document("", children);
            assert_eq!(split::Document::parse(&source).unwrap().styles_independent(), independent, "{children}");
        }
        for selector in ["g + g", "g ~ g", "g:nth-child(2)", "g:first-child", "g:last-child",
            "g:only-of-type", "svg:has(g)", "g:empty"]
        {
            let source = document("", &format!("<style>{selector} {{fill: red}}</style><rect/><g/>"));
            assert!(!split::Document::parse(&source).unwrap().styles_independent(), "{selector}");
        }
        for (children, sufficient) in [
            ("<defs/><style>rect{fill:red}</style><rect/>", false),
            ("<defs/><rect/><circle/>", true),
        ] {
            let source = document("", children);
            assert_eq!(split::Document::parse(&source).unwrap().child_count() >= 2, sufficient, "{children}");
        }
    }

    #[test]
    fn svg_split_rejects_synthetic_root_background_and_unfixed_viewport() {
        let scene = format!(r##"{DEFS}<rect width="90" height="65" fill="navy"/>
            <g clip-path="url(#clip)"><rect width="75" height="75" fill="gold"/></g>"##);
        let source = document(r#"background-color="red" viewBox="0 0 110 80""#, &scene);
        let doc = split::Document::parse(&source).unwrap();
        assert!(!doc.fixed_viewport_without_background());
        let relative = source.replace(r#"width="128""#, r#"width="100%""#);
        assert!(!split::Document::parse(&relative).unwrap().fixed_viewport_without_background());
        let relative = document("", &scene).replace(r#"width="128""#, r#"width="100%""#);
        assert!(!split::Document::parse(&relative).unwrap().fixed_viewport_without_background());
        let fixed = document(r#"viewBox="0 0 110 80""#, &scene);
        assert!(split::Document::parse(&fixed).unwrap().fixed_viewport_without_background());
        let fonts = super::super::svg_font_database();
        let images = HashMap::new();
        let inputs = RasterInput::new(128, 96, &fonts, true, &images, None, (128., 96.), 1.);
        let whole = render_whole_document(&inputs, source.as_bytes()).0;
        let mut layers = RasterLayers::default();
        let guarded = raster(&mut layers, NodeId::new(0), source.as_bytes().to_vec(),
            128, 96, &fonts, true, &images, None, (128., 96.), 1., None, WholeSvg::default()).unwrap().0;
        assert_eq!(first_difference(&whole, &guarded), None);
        let mut repeated = Pixmap::new(128, 96).unwrap();
        let scene = doc.scene().unwrap();
        let target = inputs.split_target(source.as_bytes(), &mut None).unwrap();
        for index in 0..scene.children.len() {
            inputs.prepare_segment(&scene.markup(index..index + 1), target).unwrap().draw(&mut repeated).unwrap();
        }
        assert!(first_difference(&whole, &repeated).is_some());
    }

    #[test]
    fn svg_split_uses_whole_tree_bounds_for_visible_overflow() {
        let source = document("", &format!(r##"{DEFS}
            <rect x="-12" width="84" height="25" fill="blue"/>
            <g filter="url(#blur)"><circle cx="110" cy="60" r="40" fill="purple"/></g>"##));
        let fonts = super::super::svg_font_database();
        let images = HashMap::new();
        let overflow = Some(Rect { x: -20., y: -10., width: 180., height: 120. });
        let inputs = RasterInput::new(128, 96, &fonts, true, &images, overflow, (128., 96.), 1.);
        let (whole, x, y) = render_whole_document(&inputs, source.as_bytes());
        assert_eq!(x, -12);
        let mut layers = RasterLayers::default();
        let ((guarded, gx, gy), stats) = measure(FrameStage::Primitive, || {
            raster(&mut layers, NodeId::new(0), source.into_bytes(),
                128, 96, &fonts, true, &images, overflow, (128., 96.), 1., None, WholeSvg::default()).unwrap()
        });
        assert_eq!((gx, gy), (x, y));
        assert_eq!(first_difference(&whole, &guarded), None);
        assert_eq!(stats.svg_rasters_rendered, 2);
    }

    #[test]
    fn svg_split_rejects_viewports_that_share_a_contextual_paint_server() {
        let source = document("", r##"
            <defs>
                <clipPath id="clip"><rect width="120" height="90"/></clipPath>
                <linearGradient id="ink" gradientUnits="userSpaceOnUse" x2="100%">
                    <stop stop-color="blue"/><stop offset="1" stop-color="red"/>
                </linearGradient>
            </defs>
            <svg width="30" height="30" viewBox="0 0 30 30"><rect width="30" height="30" fill="url(#ink)"/></svg>
            <g clip-path="url(#clip)"><rect y="34" width="120" height="54" fill="url(#ink)"/></g>"##);
        let doc = split::Document::parse(&source).unwrap();
        assert!(!doc.context_independent());
        let fonts = super::super::svg_font_database();
        let images = HashMap::new();
        let inputs = RasterInput::new(128, 96, &fonts, true, &images, None, (128., 96.), 1.);
        let whole = render_whole_document(&inputs, source.as_bytes()).0;
        let target = inputs.split_target(source.as_bytes(), &mut None).unwrap();
        let unguarded = split_raster(&mut SvgRasters::default(), NodeId::new(0), &inputs, doc.scene().unwrap(), target).unwrap().0;
        let diff = first_difference(&whole, &unguarded).expect("the second viewport resolves a different gradient");
        println!("Nested viewport first differing pixel ({}, {}): {:?} versus {:?}", diff.0, diff.1, diff.2, diff.3);
        let mut layers = RasterLayers::default();
        let guarded = raster(&mut layers, NodeId::new(0), source.into_bytes(),
            128, 96, &fonts, true, &images, None, (128., 96.), 1., None, WholeSvg::default()).unwrap().0;
        assert_eq!(first_difference(&whole, &guarded), None);
    }

    #[test]
    fn svg_split_does_not_retain_a_blended_ancestor_of_an_isolated_group() {
        let source = document("", &format!(r##"{DEFS}<rect width="100" height="60" fill="red"/>
            <g filter="none"><g style="mix-blend-mode:multiply">
                <g clip-path="url(#clip)"><rect x="13" y="12" width="54" height="51" fill="blue"/></g>
            </g></g>"##));
        let fonts = super::super::svg_font_database();
        let images = HashMap::new();
        let inputs = RasterInput::new(128, 96, &fonts, true, &images, None, (128., 96.), 1.);
        let Ok((scene, target)) = eligible_scene(&inputs, source.as_bytes(), &mut WholeSvg::default()) else {
            panic!("the markup should qualify before tree conversion");
        };
        assert_eq!(scene.children.len(), 2);
        assert!(scene.children[1].alone);
        let whole = render_whole_document(&inputs, source.as_bytes()).0;
        let mut split = Pixmap::new(128, 96).unwrap();
        inputs.prepare_segment(&scene.markup(0..1), target).unwrap().draw(&mut split).unwrap();
        let isolated = inputs.prepare_segment(&scene.markup(1..2), target).unwrap().raster().unwrap().0;
        split.draw_pixmap(0, 0, isolated.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        let diff = first_difference(&whole, &split).expect("multiply must see the background pixels");
        println!("Blended ancestor first differing pixel ({}, {}): {:?} versus {:?}", diff.0, diff.1, diff.2, diff.3);
        let mut layers = RasterLayers::default();
        let retained = raster(&mut layers, NodeId::new(0), source.into_bytes(),
            128, 96, &fonts, true, &images, None, (128., 96.), 1., None, WholeSvg::default()).unwrap().0;
        assert_eq!(first_difference(&whole, &retained), None);
    }

    fn first_difference(a: &Pixmap, b: &Pixmap) -> Option<(usize, usize, [u8; 4], [u8; 4])> {
        assert_eq!((a.width(), a.height()), (b.width(), b.height()));
        let i = a.data().chunks_exact(4).zip(b.data().chunks_exact(4)).position(|(a, b)| a != b)?;
        let width = a.width() as usize;
        Some((i % width, i / width, a.data()[i * 4..i * 4 + 4].try_into().unwrap(),
            b.data()[i * 4..i * 4 + 4].try_into().unwrap()))
    }

    #[test]
    fn split_svg_negative_controls_change_pixels_without_each_guard() {
        let filters = r##"<g clip-path="url(#clip)"><rect x="13" y="12" width="54" height="51" fill="blue"/></g>"##;
        let sources = [
            document(r#"filter="opacity(0.5)""#, &format!(r#"{DEFS}<rect width="70" height="50" fill="red"/>{filters}"#)),
            document("", &format!(r##"{DEFS}<rect id="sibling" width="16" height="30" fill="red"/>
                {filters}<use href="#sibling" x="20" y="15"/>"##)),
            document("", &format!(r##"{DEFS}<style>rect + g rect {{ fill: red }}</style>
                <rect width="70" height="50" fill="white"/>{filters}"##)),
        ];
        let fonts = super::super::svg_font_database();
        let images = HashMap::new();
        let inputs = RasterInput::new(128, 96, &fonts, true, &images, None, (128., 96.), 1.);
        for (index, source) in sources.iter().enumerate() {
            let doc = split::Document::parse(source).unwrap();
            assert_eq!([doc.root_independent(), doc.references_independent(), doc.styles_independent()],
                [0 != index, 1 != index, 2 != index]);
            assert!(doc.fixed_viewport_without_background() && doc.context_independent() && doc.child_count() >= 2);
            let whole = render_whole_document(&inputs, source.as_bytes()).0;
            let mut layers = RasterLayers::default();
            let guarded = raster(&mut layers, NodeId::new(0), source.as_bytes().to_vec(),
                128, 96, &fonts, true, &images, None, (128., 96.), 1., None, WholeSvg::default()).unwrap().0;
            assert_eq!(first_difference(&whole, &guarded), None);
            let target = inputs.split_target(source.as_bytes(), &mut None).unwrap();
            let unguarded = split_raster(&mut SvgRasters::default(), NodeId::new(0), &inputs, doc.scene().unwrap(), target).unwrap().0;
            let diff = first_difference(&whole, &unguarded).expect("guard must prevent pixel differences");
            println!("C{} first differing pixel ({} , {}): {:?} versus {:?}", index + 1, diff.0, diff.1, diff.2, diff.3);
        }
    }

    #[test]
    fn svg_single_run_reuses_its_unchanged_children() {
        let fonts = super::super::svg_font_database();
        let images = HashMap::new();
        let inputs = RasterInput::new(128, 96, &fonts, true, &images, None, (128., 96.), 1.);
        let mut layers = RasterLayers::default();
        let frames = [(40, 1, 0), (40, 0, 1), (40, 0, 1), (42, 2, 0), (44, 1, 1), (46, 1, 0), (48, 2, 0), (50, 1, 1)];
        for (frame, (x, rendered, reused)) in frames.into_iter().enumerate() {
            let fill = if frame < 5 { "gold" } else { "teal" };
            let source = document("", &format!(r##"{DEFS}<rect width="128" height="96" fill="{fill}"/>
                <rect x="10" width="80" height="40" fill="url(#pattern)"/>
                <circle cx="{x}" cy="34" r="18" fill="navy" opacity=".6"/>"##));
            layers.svg.begin_frame();
            let whole = render_whole_document(&inputs, source.as_bytes()).0;
            let (result, stats) = measure(FrameStage::Primitive, || {
                raster(&mut layers, NodeId::new(0), source.into_bytes(),
                    128, 96, &fonts, true, &images, None, (128., 96.), 1., None, WholeSvg::default()).unwrap()
            });
            assert_eq!(first_difference(&whole, &result.0), None);
            assert_eq!(stats.svg_rasters_rendered, rendered);
            assert_eq!(stats.svg_rasters_reused, reused);
        }
    }

    #[test]
    fn svg_run_boundaries_match_whole_renders_for_cold_and_warm_cache() {
        fn next(state: &mut u64, upper: u64) -> u64 {
            *state ^= *state << 13;
            *state ^= *state >> 7;
            *state ^= *state << 17;
            *state % upper
        }

        let shapes = [
            r##"<rect x="2" y="5" width="57" height="31" fill="url(#gradient)"/>"##,
            r##"<circle cx="28" cy="30" r="20" fill="#123456" opacity=".43"/>"##,
            r##"<path d="M1 12 L30 1 L49 37Z" fill="url(#pattern)" stroke="orange"/>"##,
            r##"<text x="4" y="40" font-size="25">SVG</text>"##,
            r##"<g fill="purple"><path d="M22 42L48 6L55 62Z"/><circle cx="18" cy="27" r="11"/></g>"##,
            r##"<g filter="url(#blur)"><circle cx="37" cy="23" r="17" fill="teal"/></g>"##,
            r##"<g opacity=".64"><rect x="8" y="19" width="74" height="51" fill="orange"/></g>"##,
            r##"<g clip-path="url(#clip)"><rect x="7" y="7" width="72" height="61" fill="salmon"/></g>"##,
            r##"<use href="#symbol" x="17" y="13" width="30" height="30"/>"##,
            r##"<switch ><circle cx="20" cy="30" r="11" fill="green"/></switch>"##,
        ];
        let fonts = super::super::svg_font_database();
        let images = HashMap::new();
        let id = NodeId::new(0);
        let mut cuts = 0;
        let mut warm_hits = 0;
        for seed in 1..=300 {
            let mut state = seed as u64;
            let count = (3 + next(&mut state, 10)) as usize;
            let changed = next(&mut state, count as u64) as usize;
            let isolate = 1 + next(&mut state, (count - 2) as u64) as usize;
            let mut children = String::from(DEFS);
            let mut children_changed = String::from(DEFS);
            if seed % 3 == 0 {
                let style = "<style>svg > g > circle {stroke: olive; stroke-width: 1.2}</style>";
                children.push_str(style);
                children_changed.push_str(style);
            }
            for index in 0..count {
                let shape = if index == isolate { 5 + (seed % 2) * 2 } else { next(&mut state, shapes.len() as u64) as usize };
                let x = next(&mut state, 133) as f64 * 0.25 - 6.;
                let y = next(&mut state, 131) as f64 * 0.5 - 8.;
                let angle = next(&mut state, 29) as i32 - 14;
                let (tag, tail) = shapes[shape].split_once(' ').unwrap();
                let child = |dx: f64| format!(r#"{tag} transform="translate({} {y}) rotate({angle})" {tail}"#, x + dx);
                children.push_str(&child(0.));
                children_changed.push_str(&child(if index == changed { 3.125 } else { 0. }));
            }
            let root = match seed % 3 {
                0 => "",
                1 => r#"viewBox="0 0 110 80""#,
                _ => r#"viewBox="-8 -4 115 95" preserveAspectRatio="none""#,
            };
            let zoom = if seed % 5 == 0 { 1.125 } else { 1. };
            let overflow = (seed % 4 == 0).then_some(Rect { x: -21., y: -19., width: 166., height: 131. });
            let inputs = RasterInput::new(128, 96, &fonts, true, &images, overflow, (128., 96.), zoom);
            let mut cache = SvgRasters::default();
            let mut prefixes = Vec::new();
            for (frame, source) in [document(root, &children), document(root, &children_changed)].iter().enumerate() {
                cache.begin_frame();
                let source = if seed % 7 == 0 {
                    source.replace(r#"width="128" height="96""#, r#"width="100%""#)
                } else {
                    source.clone()
                };
                let normalized = svg_with_root_viewport(source.as_bytes(), 128., 96., true).unwrap();
                let doc = split::Document::parse(std::str::from_utf8(&normalized).unwrap()).unwrap();
                assert!(doc.root_independent() && doc.references_independent() && doc.styles_independent()
                    && doc.fixed_viewport_without_background() && doc.context_independent());
                let scene = doc.scene().unwrap();
                let target = inputs.split_target(&normalized, &mut None).unwrap();
                let (whole, x, y) = render_whole_document(&inputs, source.as_bytes());
                let (split, sx, sy) = split_raster(&mut cache, id, &inputs, scene.clone(), target)
                    .expect("expected a split render");
                assert_eq!((sx, sy), (x, y));
                assert_eq!(first_difference(&whole, &split), None, "seed {seed}, frame {frame}");
                let args = inputs.key(Some(target.bounds));
                for cut in 1..scene.children.len() {
                    if scene.children[cut - 1].alone || scene.children[cut].alone {
                        continue;
                    }
                    let mut canvas = target.canvas().unwrap();
                    let prefix = scene.markup(0..cut);
                    inputs.prepare_segment(&prefix, target).unwrap().draw(&mut canvas).unwrap();
                    let prefix = Arc::new(canvas.clone());
                    let suffix = scene.markup(cut..scene.children.len());
                    inputs.prepare_segment(&suffix, target).unwrap().draw(&mut canvas).unwrap();
                    assert_eq!(first_difference(&whole, &canvas), None, "seed {seed}, frame {frame}, cut {cut}");

                    if frame == 0 {
                        let mut cache = SvgRasters::default();
                        snapshot(&mut cache, &args, &scene, cut, prefix, target, MAX_BYTES);
                        prefixes.push((cut, target.bounds, cache));
                        cuts += 1;
                    } else {
                        let (_, old_bounds, cache) = prefixes.iter_mut().find(|(index, _, _)| *index == cut).unwrap();
                        cache.begin_frame();
                        let hit = cache.longest_prefix(&args, &scene);
                        assert_eq!(hit.as_ref().map(|(n, _)| *n),
                            (changed >= cut && *old_bounds == target.bounds).then_some(cut),
                            "seed {seed}, cut {cut}");
                        warm_hits += usize::from(hit.is_some());
                        let warm = split_raster(cache, id, &inputs, scene.clone(), target).unwrap().0;
                        assert_eq!(first_difference(&whole, &warm), None, "seed {seed}, warm cut {cut}");
                    }
                }
            }
        }
        assert!(cuts > 0 && warm_hits > 0);
        println!("{cuts} run boundaries checked cold and warm, with {warm_hits} exact prefix hits");
    }

    #[test]
    fn cache_keys_track_raster_inputs_by_value_and_font_database_by_identity() {
        let fonts = Arc::new(Database::new());
        let other_fonts = Arc::new(Database::new());
        let first = HashMap::from([("b".into(), Arc::from([2])), ("a".into(), Arc::from([1]))]);
        let same = HashMap::from([("a".into(), Arc::from([1])), ("b".into(), Arc::from([2]))]);
        let different = HashMap::from([("a".into(), Arc::from([3])), ("b".into(), Arc::from([2]))]);
        let key = |markup: &str, width, height, fonts, inline, images, overflow, viewport, zoom| {
            SvgKey::new(markup.as_bytes().to_vec(), width, height, fonts, inline, images, overflow, viewport, zoom)
        };
        let base = key("one", 40, 30, &fonts, true, &first, None, (40., 30.), 1.);
        assert!(base == key("one", 40, 30, &fonts, true, &same, None, (40., 30.), 1.));
        for different in [
            key("two", 40, 30, &fonts, true, &first, None, (40., 30.), 1.),
            key("one", 39, 30, &fonts, true, &first, None, (40., 30.), 1.),
            key("one", 40, 29, &fonts, true, &first, None, (40., 30.), 1.),
            key("one", 40, 30, &other_fonts, true, &first, None, (40., 30.), 1.),
            key("one", 40, 30, &fonts, false, &first, None, (40., 30.), 1.),
            key("one", 40, 30, &fonts, true, &different, None, (40., 30.), 1.),
            key("one", 40, 30, &fonts, true, &first, Some(Rect::default()), (40., 30.), 1.),
            key("one", 40, 30, &fonts, true, &first, None, (40.5, 30.), 1.),
            key("one", 40, 30, &fonts, true, &first, None, (40., 30.), 2.),
        ] {
            assert!(base != different);
        }
    }

    #[test]
    fn stroked_text_raster_changes_when_the_device_transform_changes() {
        let markup = br##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="300">
            <text x="16" y="270" font-family="sans-serif" font-size="246" font-weight="900"
                  stroke="#a94d39" stroke-width="3" stroke-linejoin="round"
                  paint-order="stroke" fill="#ef7652">4</text></svg>"##;
        let fonts = super::super::svg_font_database();
        let images = HashMap::new();
        let render = |layers: &mut RasterLayers, device| {
            raster(layers, NodeId::new(0), markup.to_vec(), 240, 300, &fonts,
                true, &images, None, (240., 300.), 1., Some(device), WholeSvg::default()).unwrap().0
        };
        let mut layers = RasterLayers::default();
        let original = render(&mut layers, Transform::identity());
        let enlarged = render(&mut layers, Transform::from_scale(2., 2.));
        let fresh = render(&mut RasterLayers::default(), Transform::from_scale(2., 2.));
        assert_ne!(original.data(), enlarged.data());
        assert_eq!(enlarged.data(), fresh.data());
    }

    #[test]
    fn raster_budget_evicts_oldest_unused_entries_and_preserves_current_frame_entries() {
        let mut cache = SvgRasters::default();
        let fonts = Arc::new(Database::new());
        let images = HashMap::new();
        let key = |id| SvgKey::new(vec![id], 2048, 2048, &fonts, true, &images, None, (2048., 2048.), 1.);
        let image = (Arc::new(Pixmap::new(2048, 2048).unwrap()), -3, 4);
        let oversized = (Arc::new(Pixmap::new(4096, 2048).unwrap()), 0, 0);
        assert!(!cache.insert(key(0), &oversized, MAX_BYTES, None));
        assert!(cache.insert(key(1), &image, MAX_BYTES, None));
        assert!(cache.insert(key(2), &image, MAX_BYTES, None));
        assert!(!cache.insert(key(3), &image, MAX_BYTES, None));
        cache.begin_frame();
        assert!(cache.get(&key(1)).is_some());
        assert!(cache.insert(key(3), &image, MAX_BYTES, None));
        assert!(cache.get(&key(2)).is_none());
        let (reused, x, y) = cache.get(&key(1)).unwrap();
        assert!(Arc::ptr_eq(&image.0, &reused));
        assert_eq!((x, y), (-3, 4));
        assert!(!cache.insert(key(4), &image, MAX_BYTES, None));
        cache.begin_frame();
        assert!(cache.insert(key(4), &image, MAX_BYTES, None));
        assert!(cache.get(&key(3)).is_none());
        assert!(cache.bytes <= MAX_BYTES);
    }

    #[test]
    fn raster_cache_refreshes_changed_pixels_and_bypasses_hits_when_disabled() {
        let mut layers = RasterLayers::default();
        let fonts = Arc::new(Database::new());
        let images = HashMap::new();
        let render = |layers: &mut RasterLayers, fill| {
            let markup = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="3" height="3">
                <rect width="3" height="3" fill="{fill}"/></svg>"#);
            let ((image, _, _), stats) = measure(FrameStage::Primitive, || {
                raster(layers, NodeId::new(0), markup.into_bytes(), 3, 3, &fonts, true, &images, None, (3., 3.), 1., None, WholeSvg::default()).unwrap()
            });
            (image, (stats.svg_rasters_rendered, stats.svg_raster_pixels, stats.svg_rasters_reused, stats.svg_rasters_not_stored))
        };
        let (red, counters) = render(&mut layers, "red");
        assert_eq!(counters, (1, 9, 0, 0));
        layers.begin_frame();
        let (hit, counters) = render(&mut layers, "red");
        assert!(Arc::ptr_eq(&red, &hit));
        assert_eq!(counters, (0, 0, 1, 0));
        let (blue, counters) = render(&mut layers, "blue");
        assert_ne!(blue.data(), red.data());
        assert_eq!(counters, (1, 9, 0, 0));
        layers.disabled = true;
        let (fresh, counters) = render(&mut layers, "red");
        assert!(!Arc::ptr_eq(&red, &fresh));
        assert_eq!(red.data(), fresh.data());
        assert_eq!(counters, (1, 9, 0, 0));
        render(&mut layers, "green");
        layers.disabled = false;
        assert_eq!(render(&mut layers, "green").1, (1, 9, 0, 0));
    }
}
