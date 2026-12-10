use crate::capture_resample::Lanczos3;
use crate::frame_stats::StageClock;
use cosmic_text::PhysicalGlyph;
use obscura_dom::NodeId;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::mem::{size_of, size_of_val};
use std::time::Duration;
use std::sync::Arc;
use tiny_skia::draw_observer::{self, Draw};
pub(crate) use tiny_skia::draw_observer::without_observer as without_observation;
use tiny_skia::{BlendMode, ColorSpace, FillRule, FilterQuality, IntRect, Mask, MaskRecipe, Paint, Path, Pixmap, PixmapPaint, PixmapRef, Rect, Shader, SpreadMode, Stroke, Transform};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) enum Phase {
    #[default]
    Surface,
    Box,
    Inline,
    Glyph,
    Shadow,
    Decoration,
    Image,
    Svg,
    Canvas,
    Composite,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
struct Client {
    owner: u32,
    generated: u8,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Slot {
    client: Client,
    phase: Phase,
    fragment: u32,
    line: u32,
    run: u32,
}

struct Resource<T: ?Sized>(Arc<T>);

impl<T: ?Sized> Clone for Resource<T> {
    fn clone(&self) -> Self { Self(Arc::clone(&self.0)) }
}

impl<T: ?Sized> PartialEq for Resource<T> {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}

impl<T: ?Sized> std::fmt::Debug for Resource<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Resource").field(&Arc::as_ptr(&self.0)).finish()
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Bitmap {
    Resource(Resource<dyn std::any::Any + Send + Sync>),
    Version(Resource<[u8]>),
    Group(Client, u32, u32, f32),
    Recipe(Recipe),
}

trait RasterRecipe: Send + Sync {
    fn as_any(&self) -> &dyn std::any::Any;
    fn equals(&self, other: &dyn RasterRecipe) -> bool;
}

impl<T: PartialEq + Send + Sync + 'static> RasterRecipe for T {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn equals(&self, other: &dyn RasterRecipe) -> bool {
        other.as_any().downcast_ref::<T>() == Some(self)
    }
}

#[derive(Clone)]
struct Recipe(Arc<dyn RasterRecipe>);

impl PartialEq for Recipe {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.equals(other.0.as_ref())
    }
}

impl std::fmt::Debug for Recipe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Recipe").field(&Arc::as_ptr(&self.0)).finish()
    }
}
type FontBlob = dyn AsRef<[u8]> + Send + Sync;
type FontData = Resource<FontBlob>;

#[derive(Debug, PartialEq)]
enum Source {
    Shader(Shader<'static>),
    Pattern(Option<Bitmap>, SpreadMode, FilterQuality, f32, Transform),
}

#[derive(Debug, PartialEq)]
struct Brush {
    source: Source,
    blend: BlendMode,
    antialias: bool,
    colorspace: ColorSpace,
    high_precision: bool,
}

impl Brush {
    fn new(paint: &Paint<'_>, raster: impl FnOnce(PixmapRef<'_>) -> Option<Bitmap>) -> Self {
        let source = match &paint.shader {
            Shader::SolidColor(c) => Source::Shader(Shader::SolidColor(*c)),
            Shader::LinearGradient(g) => Source::Shader(Shader::LinearGradient(g.clone())),
            Shader::RadialGradient(g) => Source::Shader(Shader::RadialGradient(g.clone())),
            Shader::SweepGradient(g) => Source::Shader(Shader::SweepGradient(g.clone())),
            Shader::Pattern(pattern) => {
                let (source, spread, quality, opacity, transform) = pattern.inputs();
                Source::Pattern(raster(source), spread, quality, opacity, transform)
            }
        };
        Self { source, blend: paint.blend_mode, antialias: paint.anti_alias,
            colorspace: paint.colorspace, high_precision: paint.force_hq_pipeline }
    }
}

fn font_source(db: &cosmic_text::fontdb::Database, key: cosmic_text::CacheKey) -> Option<(&Arc<FontBlob>, u32)> {
    let face = db.face(key.font_id)?;
    let data = match &face.source {
        cosmic_text::fontdb::Source::Binary(data)
        | cosmic_text::fontdb::Source::SharedFile(_, data) => data,
        cosmic_text::fontdb::Source::File(_) => return None,
    };
    Some((data, face.index))
}

#[derive(Debug, PartialEq)]
struct Glyph {
    key: cosmic_text::CacheKey,
    origin: (i32, i32),
    color: u32,
    font: Option<Arc<GlyphFace>>,
    rotation: i8,
    horizontal_scale: f32,
    bold_offset: i32,
}

#[derive(Debug, PartialEq)]
struct GlyphFace {
    font: FontData,
    index: u32,
    variations: Option<Arc<cosmic_text::FontVariations>>,
    palette: Option<Arc<crate::font_palette::Palette>>,
}

#[derive(Debug, PartialEq)]
enum Command {
    Clear(tiny_skia::Color),
    Rect(Rect, Arc<Brush>),
    Fill(Arc<Path>, FillRule, Arc<Brush>),
    Stroke(Box<(Arc<Path>, Stroke, Arc<Brush>)>),
    Image(Option<Bitmap>, (i32, i32), PixmapPaint),
    Mask,
    MaskLayer(MaskOperation, bool),
    Glyph(Glyph),
    Ellipsis(Glyph),
    Gradient(IntRect, Box<crate::paint::RecordedGradient>),
    Shadow(IntRect, Box<Shadow>),
    TextShadow(Box<TextShadow>),
    Opacity(Box<Opacity>),
    OpaqueScale(Option<Bitmap>),
    Untracked,
}

#[derive(Debug, PartialEq)]
struct Opacity {
    source: Option<Bitmap>,
    bounds: IntRect,
    scale: u32,
    solid: Option<(u8, [u32; 4])>,
}

#[derive(Debug, PartialEq)]
enum ClipRecipe {
    Mask(Recipe),
    Vector(MaskRecipe),
}

#[derive(Debug, PartialEq)]
struct Properties {
    transform: Transform,
    clip: Option<(u32, u32, ClipRecipe)>,
    text_clip: Option<(f32, f32, f32, f32)>,
    effect_chain: Option<Arc<Layer>>,
}

#[derive(Debug)]
struct Item {
    command: Command,
    properties: Arc<Properties>,
}

impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        self.command == other.command
            && (Arc::ptr_eq(&self.properties, &other.properties) || self.properties == other.properties)
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Shadow {
    pub color: [u8; 4],
    pub inset: bool,
    pub size: (u32, u32),
    pub rect: crate::Rect,
    pub shape_radii: crate::ResolvedBorderRadii,
    pub sigma: f32,
    pub clip: crate::Rect,
    pub radii: crate::ResolvedBorderRadii,
    pub origin: (f32, f32),
}

#[derive(Debug, PartialEq)]
pub(crate) struct ShadowGlyph {
    key: cosmic_text::CacheKey,
    font: Option<(FontData, u32)>,
    variations: Option<Arc<cosmic_text::FontVariations>>,
    origin: (i32, i32),
    axes: (i8, f32),
    color: [u8; 4],
    bold: bool,
}

impl ShadowGlyph {
    pub(crate) fn new(position: &PhysicalGlyph, font_db: &cosmic_text::fontdb::Database,
        variations: Option<Arc<cosmic_text::FontVariations>>, axes: (i8, f32),
        color: [u8; 4], bold: bool) -> Self {
        let font = font_source(font_db, position.cache_key).map(|(data, index)| (Resource(Arc::clone(data)), index));
        Self { key: position.cache_key, font, variations, origin: (position.x, position.y), axes, color, bold }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct TextShadow {
    pub glyphs: Vec<ShadowGlyph>,
    pub sigma: f32,
    pub offset: (f32, f32),
    pub layer: Option<IntRect>,
    pub fixed_color: Option<[u8; 4]>,
    pub scale: f32,
}

pub(crate) fn measures_cpu() -> bool {
    COLLECTOR.with_borrow(|collector| collector.as_ref().is_some_and(|collector| collector.measure_cpu))
}

pub(crate) fn glyph_batch(mask: Option<&Mask>, clip: Option<(f32, f32, f32, f32)>, collect: impl FnOnce()) {
    struct Restore(Option<Duration>, Option<GlyphBatch>);
    impl Drop for Restore {
        fn drop(&mut self) {
            COLLECTOR.with_borrow_mut(|collector| {
                let collector = collector.as_mut().unwrap();
                collector.glyph_batch = self.1.take();
                if let Some(start) = self.0 {
                    collector.measure_cpu = true;
                    collector.cpu += StageClock::thread_cpu_now().saturating_sub(start);
                }
            });
        }
    }
    let _restore = COLLECTOR.with_borrow_mut(|collector| {
        let collector = collector.as_mut()?;
        let start = std::mem::replace(&mut collector.measure_cpu, false).then(StageClock::thread_cpu_now);
        let (properties, missing_clip) = collector.properties(Transform::identity(), mask, clip);
        let properties = collector.intern_properties(properties);
        let previous = collector.glyph_batch.replace(GlyphBatch { properties, missing_clip, font: None });
        Some(Restore(start, previous))
    });
    collect();
}

pub(crate) fn active_for(target: &Pixmap) -> bool {
    COLLECTOR.with_borrow(|collector| collector.as_ref().filter(|c| !c.full_damage).and_then(|c| c.target.as_ref())
        .is_some_and(|t| t.address == target.data().as_ptr() as usize))
}

pub(crate) fn text_shadow(target: &Pixmap, shadow: TextShadow, mask: Option<&Mask>, clip: Option<crate::Rect>,
    sharp_ink: Option<IntRect>,
) {
    for_target(target.data().as_ptr() as usize, |collector, surface| {
        let area = if let Some(layer) = shadow.layer {
            let Some(rect) = Rect::from_xywh(layer.x() as f32, layer.y() as f32, layer.width() as f32, layer.height() as f32) else { return };
            let Some(area) = device_rect(rect, Transform::from_translate(shadow.offset.0, shadow.offset.1), 1, surface) else { return };
            area
        } else {
            let Some(area) = sharp_ink else { return };
            area
        };
        let _phase = Scope(Some(OWNER.replace((OWNER.get().0, Phase::Shadow))));
        collector.emit(area, false, Command::TextShadow(Box::new(shadow)), Transform::identity(),
            mask, clip.map(|r| (r.x, r.y, r.width, r.height)), None);
    });
}

impl Command {
    fn untracked(&self) -> bool {
        let pattern_is_untracked = |brush: &Brush| matches!(&brush.source, Source::Pattern(None, ..));
        match self {
            Self::Glyph(glyph) | Self::Ellipsis(glyph) => glyph.font.is_none(),
            Self::TextShadow(shadow) => shadow.glyphs.iter().any(|glyph| glyph.font.is_none()),
            Self::Image(image, ..) | Self::OpaqueScale(image) => image.is_none(),
            Self::Opacity(opacity) => opacity.source.is_none(),
            Self::Rect(_, brush) | Self::Fill(_, _, brush) => pattern_is_untracked(brush),
            Self::Stroke(stroke) => pattern_is_untracked(&stroke.2),
            Self::Untracked => true,
            _ => false,
        }
    }
}

#[derive(Debug)]
struct Record {
    slot: Slot,
    visual: IntRect,
    conservative: bool,
    untracked: bool,
    item: Arc<Item>,
}

impl PartialEq for Record {
    fn eq(&self, other: &Self) -> bool {
        self.slot == other.slot && self.visual == other.visual
            && self.conservative == other.conservative && self.untracked == other.untracked
            && (Arc::ptr_eq(&self.item, &other.item) || self.item == other.item)
    }
}

#[derive(Debug, Default)]
pub struct Recording {
    records: Arc<Vec<Record>>,
    fragments: HashMap<(Client, Phase), u32>,
    surface: Option<IntRect>,
    output: Option<IntRect>,
    full_damage: bool,
    cpu: Duration,
}

#[derive(Debug, PartialEq)]
struct Layer {
    parent: Option<Arc<Layer>>,
    client: Client,
    offset: (f32, f32),
    scale: f32,
    bounds: IntRect,
}

struct Target {
    address: usize,
    bounds: IntRect,
    layer: Option<Arc<Layer>>,
}

struct Group {
    first: usize,
    output: Option<IntRect>,
}

struct FragmentRun {
    key: (Client, Phase),
    next: u32,
    advanced: bool,
}

struct GlyphBatch {
    properties: Arc<Properties>,
    missing_clip: bool,
    font: Option<(*const cosmic_text::fontdb::Database, cosmic_text::fontdb::ID, Arc<GlyphFace>)>,
}

#[derive(Default)]
struct Collector {
    target: Option<Target>,
    surface: Option<IntRect>,
    output: Option<IntRect>,
    group: Option<Group>,
    records: Vec<Record>,
    next: HashMap<(Client, Phase), u32>,
    fragment_run: Option<FragmentRun>,
    rasters: HashMap<usize, Bitmap>,
    temporary_rasters: Vec<Arc<Pixmap>>,
    masks: HashMap<usize, (Arc<Mask>, Recipe)>,
    prior: Option<Arc<Vec<Record>>>,
    last_properties: Option<Arc<Properties>>,
    last_face: Option<Arc<GlyphFace>>,
    glyph_batch: Option<GlyphBatch>,
    measure_cpu: bool,
    keep_fallback_records: bool,
    full_damage: bool,
    defer_raster_above: Option<u64>,
    deferred_raster: bool,
    cpu: Duration,
}

thread_local! {
    static COLLECTOR: RefCell<Option<Collector>> = const { RefCell::new(None) };
    static OWNER: Cell<(Client, Phase)> = Cell::new((Client::default(), Phase::Surface));
    static PREDICTION: RefCell<Option<Prediction>> = const { RefCell::new(None) };
}

pub fn capture<T>(paint: impl FnOnce() -> T) -> (T, Recording) {
    capture_reusing(paint, &mut Recording::default(), None)
}

pub fn capture_reusing<T>(paint: impl FnOnce() -> T, storage: &mut Recording, previous: Option<&Recording>) -> (T, Recording) {
    capture_into(paint, storage, previous, true, None).0
}

pub(crate) fn capture_for_replay<T>(paint: impl FnOnce() -> T, storage: &mut Recording,
    previous: Option<&Recording>, defer_raster_above: Option<u64>) -> ((T, Recording), bool) {
    capture_into(paint, storage, previous, false, defer_raster_above)
}

fn capture_into<T>(paint: impl FnOnce() -> T, storage: &mut Recording, previous: Option<&Recording>,
    measure_cpu: bool, defer_raster_above: Option<u64>) -> ((T, Recording), bool) {
    struct Restore(Option<Collector>);
    impl Drop for Restore {
        fn drop(&mut self) { COLLECTOR.replace(self.0.take()); }
    }
    let mut records = Arc::try_unwrap(std::mem::take(&mut storage.records)).unwrap_or_default();
    records.clear();
    let mut fragments = std::mem::take(&mut storage.fragments);
    fragments.clear();
    let _restore = Restore(COLLECTOR.replace(Some(Collector {
        records, next: fragments, prior: previous.map(|prior| prior.records.clone()), measure_cpu, defer_raster_above,
        keep_fallback_records: measure_cpu, ..Default::default()
    })));
    let result = draw_observer::with_observer(observe, paint);
    let mut collector = COLLECTOR.take().unwrap();
    let recording = Recording { records: Arc::new(collector.records), fragments: std::mem::take(&mut collector.next),
        surface: collector.surface, output: collector.output, full_damage: collector.full_damage, cpu: collector.cpu };
    ((result, recording), collector.deferred_raster)
}

pub(crate) fn defers_root_ink(target: &Pixmap) -> bool {
    let address = target.data().as_ptr() as usize;
    COLLECTOR.with_borrow_mut(|collector| {
        let Some(collector) = collector.as_mut().filter(|collector| !collector.full_damage) else { return false };
        if !collector.target.as_ref().is_some_and(|current|
            current.address == address && current.layer.is_none()) { return false; }
        collector.deferred_raster |= collector.defer_raster_above == Some(0);
        collector.deferred_raster
    })
}

pub(crate) fn defer_raster(target: &Pixmap, bounds: IntRect) -> bool {
    let mut defer = false;
    for_target(target.data().as_ptr() as usize, |collector, _| defer = collector.defer_raster(bounds));
    defer
}

pub(crate) fn begin(target: &Pixmap, clear: tiny_skia::Color) {
    COLLECTOR.with_borrow_mut(|collector| {
        let Some(collector) = collector.as_mut() else { return };
        let bounds = frame_rect(target.width(), target.height());
        if collector.target.is_some() { return; }
        collector.target = Some(Target { address: target.data().as_ptr() as usize, bounds, layer: None });
        collector.surface = Some(bounds);
        collector.emit(bounds, false, Command::Clear(clear), Transform::identity(), None, None, None);
    });
}

pub fn reset_capture() {
    COLLECTOR.with_borrow_mut(|collector| {
        if let Some(collector) = collector {
            collector.target = None;
            collector.surface = None;
            collector.output = None;
            collector.group = None;
            collector.full_damage = false;
            collector.records.clear();
            collector.next.clear();
            collector.fragment_run = None;
            collector.rasters.clear();
            collector.temporary_rasters.clear();
            collector.masks.clear();
            collector.last_properties = None;
            collector.last_face = None;
            collector.glyph_batch = None;
            collector.cpu = Duration::ZERO;
        }
    });
}

pub fn overlay(target: &mut Pixmap, paint: impl FnOnce(&mut Pixmap)) {
    let mode = COLLECTOR.with_borrow(|collector| collector.as_ref().map(|collector|
        collector.target.as_ref().is_some_and(|current| current.address == target.data().as_ptr() as usize)));
    let _phase = phase(Phase::Composite);
    if mode == Some(false) {
        let _layer = layer(target, (0., 0.), 1.);
        paint(target);
        snapshot(target, None, true);
    } else {
        paint(target);
    }
}

pub(crate) fn resampled(output: (u32, u32)) {
    COLLECTOR.with_borrow_mut(|collector| {
        if let Some(collector) = collector { collector.output = Some(frame_rect(output.0, output.1)); }
    });
}

pub(crate) struct GroupScope(bool);

impl Drop for GroupScope {
    fn drop(&mut self) {
        if !self.0 { return; }
        COLLECTOR.with_borrow_mut(|collector| {
            let collector = collector.as_mut().unwrap();
            let Group { first, output } = collector.group.take().unwrap();
            if let Some(output) = output {
                if Some(output) == collector.surface
                    && collector.records[first..].iter().any(|item| item.untracked) {
                    collector.finish_with_full_damage();
                    return;
                }
                for item in &mut collector.records[first..] {
                    if item.conservative { item.visual = output; }
                }
            }
        });
    }
}

pub(crate) fn group() -> GroupScope {
    COLLECTOR.with_borrow_mut(|collector| {
        let Some(collector) = collector.as_mut() else { return GroupScope(false) };
        if collector.full_damage || collector.group.is_some()
            || collector.target.as_ref().is_none_or(|target| target.layer.is_some()) {
            return GroupScope(false);
        }
        collector.group = Some(Group { first: collector.records.len(), output: None });
        GroupScope(true)
    })
}

pub(crate) struct SurfaceScope(Option<Target>);

impl Drop for SurfaceScope {
    fn drop(&mut self) {
        if let Some(parent) = self.0.take() {
            COLLECTOR.with_borrow_mut(|collector| collector.as_mut().unwrap().target = Some(parent));
        }
    }
}

pub(crate) fn layer(target: &Pixmap, offset: (f32, f32), scale: f32) -> SurfaceScope {
    COLLECTOR.with_borrow_mut(|collector| {
        let Some(collector) = collector.as_mut() else { return SurfaceScope(None) };
        let address = target.data().as_ptr() as usize;
        let Some(parent) = collector.target.as_ref().filter(|parent| parent.address != address) else {
            return SurfaceScope(None);
        };
        let bounds = frame_rect(target.width(), target.height());
        let layer = Some(Arc::new(Layer { parent: parent.layer.clone(), client: OWNER.get().0, offset, scale, bounds }));
        SurfaceScope(collector.target.replace(Target { address, bounds, layer }))
    })
}

pub(crate) struct Scope(Option<(Client, Phase)>);

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(owner) = self.0 { OWNER.set(owner); }
    }
}

pub(crate) fn step(client: impl FnOnce() -> (NodeId, Phase)) -> Scope {
    if COLLECTOR.with_borrow(Option::is_none) { return Scope(None); }
    let (owner, phase) = client();
    Scope(Some(OWNER.replace((Client { owner: owner.raw(), generated: 0 }, phase))))
}

pub(crate) fn client(owner: NodeId, generated: u8, phase: Phase) -> Scope {
    if COLLECTOR.with_borrow(Option::is_none) { return Scope(None); }
    Scope(Some(OWNER.replace((Client { owner: owner.raw(), generated }, phase))))
}

pub(crate) fn phase(phase: Phase) -> Scope {
    if COLLECTOR.with_borrow(Option::is_none) { return Scope(None); }
    Scope(Some(OWNER.replace((OWNER.get().0, phase))))
}

fn frame_rect(width: u32, height: u32) -> IntRect {
    IntRect::from_xywh(0, 0, width, height).unwrap()
}

pub(crate) fn union(a: IntRect, b: IntRect) -> IntRect {
    IntRect::from_ltrb(a.left().min(b.left()), a.top().min(b.top()),
        a.right().max(b.right()), a.bottom().max(b.bottom())).unwrap()
}

fn device_rect(rect: Rect, transform: Transform, outset: i32, surface: IntRect) -> Option<IntRect> {
    let rect = rect.transform(transform)?;
    IntRect::from_ltrb(
        (rect.left().floor() as i32).saturating_sub(outset).max(surface.left()),
        (rect.top().floor() as i32).saturating_sub(outset).max(surface.top()),
        (rect.right().ceil() as i32).saturating_add(outset).min(surface.right()),
        (rect.bottom().ceil() as i32).saturating_add(outset).min(surface.bottom()),
    )
}

pub(crate) fn raster_resource(raster: &Arc<Pixmap>) {
    COLLECTOR.with_borrow_mut(|collector| {
        if let Some(collector) = collector.as_mut().filter(|collector| !collector.full_damage) {
            collector.rasters.entry(raster.data().as_ptr() as usize)
                .or_insert_with(|| Bitmap::Resource(Resource(Arc::clone(raster) as Arc<dyn std::any::Any + Send + Sync>)));
        }
    });
}

pub(crate) fn raster_version(raster: &Arc<Pixmap>, version: &Arc<[u8]>) {
    COLLECTOR.with_borrow_mut(|collector| {
        if let Some(collector) = collector.as_mut().filter(|collector| !collector.full_damage) {
            if let std::collections::hash_map::Entry::Vacant(entry) = collector.rasters.entry(raster.data().as_ptr() as usize) {
                entry.insert(Bitmap::Version(Resource(Arc::clone(version))));
                collector.temporary_rasters.push(Arc::clone(raster));
            }
        }
    });
}

pub(crate) fn mask_resource<T: PartialEq + Send + Sync + 'static>(mask: &Arc<Mask>, recipe: &Arc<T>) {
    COLLECTOR.with_borrow_mut(|collector| {
        if let Some(collector) = collector.as_mut().filter(|collector| !collector.full_damage) {
            collector.masks.entry(Arc::as_ptr(mask) as usize).or_insert_with(||
                (Arc::clone(mask), Recipe(Arc::clone(recipe) as Arc<dyn RasterRecipe>)));
        }
    });
}

pub(crate) fn mask_intersection(first: &Mask, second: &Mask, mask: &Arc<Mask>) {
    COLLECTOR.with_borrow_mut(|collector| {
        let Some(collector) = collector.as_mut().filter(|collector| !collector.full_damage) else { return };
        let (Some(first), Some(second)) = (collector.clip_recipe(first), collector.clip_recipe(second)) else { return };
        let recipe = Recipe(Arc::new((first, second)));
        collector.masks.insert(Arc::as_ptr(mask) as usize, (Arc::clone(mask), recipe));
    });
}

pub(crate) fn is_active() -> bool {
    COLLECTOR.with_borrow(|collector| collector.as_ref().is_some_and(|collector| !collector.full_damage))
}

pub(crate) fn raster_recipe<T: PartialEq + Send + Sync + 'static>(raster: &Arc<Pixmap>, recipe: T) {
    COLLECTOR.with_borrow_mut(|collector| {
        if let Some(collector) = collector.as_mut().filter(|collector| !collector.full_damage) {
            collector.rasters.insert(raster.data().as_ptr() as usize, Bitmap::Recipe(Recipe(Arc::new(recipe))));
            collector.temporary_rasters.push(Arc::clone(raster));
        }
    });
}

pub(crate) fn with_group_raster<T>(raster: &Pixmap, recorded_blur: Option<f32>, draw: impl FnOnce() -> T) -> T {
    let Some(blur) = recorded_blur else { return draw() };
    let source = raster.as_ref();
    with_raster(source, || Bitmap::Group(OWNER.get().0, source.width(), source.height(), blur), draw)
}

pub(crate) fn with_faded_raster<T>(raster: &Pixmap, source: &Arc<Pixmap>, opacity: f32, offset: (i32, i32),
    solid: Option<[u8; 4]>, filters: &[crate::FilterOperation], draw: impl FnOnce() -> T,
) -> T {
    with_raster(raster.as_ref(), || {
        let identity = Resource(Arc::clone(source) as Arc<dyn std::any::Any + Send + Sync>);
        Bitmap::Recipe(Recipe(Arc::new((identity, opacity, offset, solid, Box::<[_]>::from(filters)))))
    }, draw)
}

fn with_raster<T>(source: PixmapRef<'_>, bitmap: impl FnOnce() -> Bitmap, draw: impl FnOnce() -> T) -> T {
    struct Restore(usize, Option<Bitmap>);
    impl Drop for Restore {
        fn drop(&mut self) {
            COLLECTOR.with_borrow_mut(|collector| {
                let rasters = &mut collector.as_mut().unwrap().rasters;
                if let Some(previous) = self.1.take() { rasters.insert(self.0, previous); }
                else { rasters.remove(&self.0); }
            });
        }
    }
    let address = source.data().as_ptr() as usize;
    let _restore = COLLECTOR.with_borrow_mut(|collector| {
        let collector = collector.as_mut().filter(|collector| !collector.full_damage)?;
        Some(Restore(address, collector.rasters.insert(address, bitmap())))
    });
    draw()
}

impl Collector {
    fn next_fragment(&mut self, key: (Client, Phase)) -> u32 {
        if let Some(run) = self.fragment_run.as_mut().filter(|run| run.key == key) {
            let fragment = run.next;
            run.next += 1;
            run.advanced = true;
            return fragment;
        }
        if let Some(run) = self.fragment_run.take().filter(|run| run.advanced) {
            self.next.insert(run.key, run.next);
        }
        let next = self.next.entry(key).or_default();
        let fragment = *next;
        *next += 1;
        self.fragment_run = Some(FragmentRun { key, next: *next, advanced: false });
        fragment
    }

    fn finish_with_full_damage(&mut self) {
        self.full_damage = true;
        if !self.keep_fallback_records { self.records.clear(); }
    }

    fn defer_raster(&mut self, bounds: IntRect) -> bool {
        let Some(threshold) = self.defer_raster_above else { return false };
        let Some(target) = self.target.as_ref().filter(|target| target.layer.is_none()) else { return false };
        let Some(visible) = target.bounds.intersect(&bounds) else { return false };
        let defer = self.deferred_raster || u64::from(visible.width()) * u64::from(visible.height()) > threshold;
        self.deferred_raster |= defer;
        defer
    }

    fn raster(&self, source: PixmapRef<'_>) -> Option<Bitmap> {
        self.rasters.get(&(source.data().as_ptr() as usize)).cloned()
    }

    fn prior_item(&self) -> Option<&Item> {
        self.prior.as_ref()?.get(self.records.len()).map(|record| record.item.as_ref())
    }

    fn brush(&self, paint: &Paint<'_>) -> Arc<Brush> {
        let brush = Brush::new(paint, |source| self.raster(source));
        let previous = self.prior_item().and_then(|item| match &item.command {
            Command::Rect(_, brush) | Command::Fill(_, _, brush) => Some(brush),
            Command::Stroke(stroke) => Some(&stroke.2),
            _ => None,
        });
        previous.filter(|previous| ***previous == brush).cloned().unwrap_or_else(|| Arc::new(brush))
    }

    fn path(&self, path: &Path) -> Arc<Path> {
        let previous = self.prior_item().and_then(|item| match &item.command {
            Command::Fill(path, ..) => Some(path),
            Command::Stroke(stroke) => Some(&stroke.0),
            _ => None,
        });
        previous.filter(|previous| previous.as_ref() == path).cloned().unwrap_or_else(|| Arc::new(path.clone()))
    }

    fn clip_recipe(&self, mask: &Mask) -> Option<(u32, u32, ClipRecipe)> {
        let recipe = self.masks.get(&(std::ptr::from_ref(mask) as usize))
            .map(|(_, recipe)| ClipRecipe::Mask(recipe.clone()))
            .or_else(|| mask.recipe().map(ClipRecipe::Vector))?;
        Some((mask.width(), mask.height(), recipe))
    }

    fn properties(&self, transform: Transform, mask: Option<&Mask>,
        text_clip: Option<(f32, f32, f32, f32)>) -> (Properties, bool) {
        let clip = mask.and_then(|mask| self.clip_recipe(mask));
        let missing_clip = mask.is_some() && clip.is_none();
        let effect_chain = self.target.as_ref().unwrap().layer.clone();
        (Properties { transform, clip, text_clip, effect_chain }, missing_clip)
    }

    fn intern_properties(&mut self, properties: Properties) -> Arc<Properties> {
        if let Some(previous) = self.last_properties.as_ref().filter(|p| ***p == properties) {
            return previous.clone();
        }
        let previous = self.prior.as_ref().and_then(|prior| prior.get(self.records.len()))
            .map(|record| &record.item.properties).filter(|p| ***p == properties);
        let properties = previous.cloned().unwrap_or_else(|| Arc::new(properties));
        self.last_properties = Some(properties.clone());
        properties
    }

    fn emit(&mut self, area: IntRect, conservative: bool, command: Command, transform: Transform,
        mask: Option<&Mask>, text_clip: Option<(f32, f32, f32, f32)>, glyph_slot: Option<(u32, u32)>) {
        let (properties, missing_clip) = self.properties(transform, mask, text_clip);
        let properties = self.intern_properties(properties);
        self.emit_item(area, conservative, command, properties, missing_clip, glyph_slot);
    }

    fn emit_item(&mut self, area: IntRect, conservative: bool, command: Command,
        properties: Arc<Properties>, missing_clip: bool, glyph_slot: Option<(u32, u32)>) {
        let (client, phase) = OWNER.get();
        let phase = if glyph_slot.is_some() { Phase::Glyph } else { phase };
        let (line, run) = glyph_slot.unwrap_or_default();
        let slot = Slot { client, phase, fragment: self.next_fragment((client, phase)), line, run };
        let in_layer = properties.effect_chain.is_some();
        if !in_layer {
            if let Some(group) = self.group.as_mut() {
                group.output = Some(group.output.map_or(area, |previous| union(previous, area)));
            }
        }
        let untracked = command.untracked() || missing_clip;
        let root_fallback = untracked && self.group.is_none() && !in_layer;
        if root_fallback && !self.keep_fallback_records {
            self.finish_with_full_damage();
            return;
        }
        let conservative = conservative || untracked || in_layer;
        let item = Item { command, properties };
        let visual = if conservative { self.surface.unwrap() } else { area };
        let item = self.prior.as_ref().and_then(|prior| prior.get(self.records.len()))
            .filter(|old| old.slot == slot && *old.item == item)
            .map_or_else(|| Arc::new(item), |old| Arc::clone(&old.item));
        self.records.push(Record { slot, visual, conservative, untracked, item });
        if root_fallback { self.finish_with_full_damage(); }
    }

    fn glyph_face(&mut self, font_db: &cosmic_text::fontdb::Database, key: cosmic_text::CacheKey,
        variations: Option<Arc<cosmic_text::FontVariations>>, palette: Option<&Arc<crate::font_palette::Palette>>,
    ) -> Option<Arc<GlyphFace>> {
        if let Some((_, _, face)) = self.glyph_batch.as_ref().and_then(|batch| batch.font.as_ref())
            .filter(|(db, id, face)| std::ptr::eq(*db, font_db) && *id == key.font_id
                && face.variations == variations && face.palette.as_ref() == palette) {
            return Some(Arc::clone(face));
        }
        let (font, index) = font_source(font_db, key)?;
        let face = if let Some(old) = self.last_face.as_ref().filter(|old|
            Arc::ptr_eq(&old.font.0, font) && old.index == index
            && old.variations == variations && old.palette.as_ref() == palette) {
            Arc::clone(old)
        } else {
            let face = Arc::new(GlyphFace { font: Resource(Arc::clone(font)), index, variations, palette: palette.cloned() });
            self.last_face = Some(Arc::clone(&face));
            face
        };
        if let Some(batch) = &mut self.glyph_batch {
            batch.font = Some((font_db, key.font_id, Arc::clone(&face)));
        }
        Some(face)
    }
}

fn for_target(address: usize, emit: impl FnOnce(&mut Collector, IntRect)) {
    COLLECTOR.with_borrow_mut(|collector| {
        let Some(collector) = collector.as_mut().filter(|collector| !collector.full_damage) else { return };
        let Some(target) = collector.target.as_ref().filter(|target| target.address == address) else { return };
        let start = collector.measure_cpu.then(StageClock::thread_cpu_now);
        emit(collector, target.bounds);
        if let Some(start) = start {
            collector.cpu += StageClock::thread_cpu_now().saturating_sub(start);
        }
    });
}

fn observe(target: &Pixmap, draw: Draw<'_>) -> bool {
    observe_raster(target.as_ref(), draw)
}

pub(crate) fn observe_raster(target: PixmapRef<'_>, draw: Draw<'_>) -> bool {
    let mut defer = false;
    for_target(target.data().as_ptr() as usize, |collector, surface| {
        let (area, conservative, command, transform, mask) = match draw {
            Draw::Rect(rect, paint, transform, mask) => {
                let Some(area) = device_rect(rect, transform, 1, surface) else { return };
                (area, false, Command::Rect(rect, collector.brush(paint)), transform, mask)
            }
            Draw::Path(path, paint, rule, transform, mask) => {
                let Some(area) = device_rect(path.bounds(), transform, 1, surface) else { return };
                (area, false, Command::Fill(collector.path(path), rule, collector.brush(paint)), transform, mask)
            }
            Draw::Stroke(path, paint, stroke, transform, mask) =>
                (surface, true, Command::Stroke(Box::new((collector.path(path), stroke.clone(), collector.brush(paint)))), transform, mask),
            Draw::Image(x, y, source, paint, transform, mask) => {
                let Some(rect) = Rect::from_xywh(x as f32, y as f32, source.width() as f32, source.height() as f32) else { return };
                let Some(area) = device_rect(rect, transform, 1, surface) else { return };
                (area, false, Command::Image(collector.raster(source), (x, y), *paint), transform, mask)
            }
            Draw::Mask(mask) => (surface, true, Command::Mask, Transform::identity(), Some(mask)),
        };
        collector.emit(area, conservative, command, transform, mask, None, None);
        defer = !conservative && !collector.full_damage && collector.defer_raster(area);
    });
    defer
}

pub(crate) fn clear(target: &Pixmap, color: tiny_skia::Color) {
    for_target(target.data().as_ptr() as usize, |collector, bounds| {
        collector.emit(bounds, false, Command::Clear(color), Transform::identity(), None, None, None);
    });
}

pub(crate) fn gradient(target: &Pixmap, area: IntRect, mask: Option<&Mask>, gradient: impl FnOnce() -> crate::paint::RecordedGradient) -> bool {
    let mut defer = false;
    for_target(target.data().as_ptr() as usize, |collector, _| {
        collector.emit(area, false, Command::Gradient(area, Box::new(gradient())), Transform::identity(), mask, None, None);
        defer = !collector.full_damage && collector.defer_raster(area);
    });
    defer
}

pub(crate) fn shadow(target: &Pixmap, area: IntRect, mask: Option<&Mask>, inputs: impl FnOnce() -> Shadow) {
    for_target(target.data().as_ptr() as usize, |collector, _| {
        let _phase = Scope(Some(OWNER.replace((OWNER.get().0, Phase::Shadow))));
        collector.emit(area, false, Command::Shadow(area, Box::new(inputs())), Transform::identity(), mask, None, None);
    });
}

pub(crate) fn opacity(target: &Pixmap, source: PixmapRef<'_>, bounds: IntRect, visible: IntRect, scale: u32, solid: Option<(u8, [u32; 4])>) {
    for_target(target.data().as_ptr() as usize, |collector, _| {
        collector.emit(visible, false, Command::Opacity(Box::new(Opacity { source: collector.raster(source), bounds, scale, solid })),
            Transform::identity(), None, None, None);
    });
}

pub(crate) fn opaque_copy(target: &Pixmap, source: PixmapRef<'_>, x: i32, y: i32, area: IntRect) {
    for_target(target.data().as_ptr() as usize, |collector, _| {
        let paint = PixmapPaint { blend_mode: BlendMode::Source, ..Default::default() };
        collector.emit(area, false, Command::Image(collector.raster(source), (x, y), paint),
            Transform::identity(), None, None, None);
    });
}

#[derive(Debug, PartialEq)]
pub(crate) enum MaskOperation {
    Replace,
    Subtract,
    Intersect,
    Exclude,
    Add,
}

pub(crate) fn mask_layer(target: &Pixmap, operation: MaskOperation, luminance: bool) {
    for_target(target.data().as_ptr() as usize, |collector, surface| {
        collector.emit(surface, true, Command::MaskLayer(operation, luminance), Transform::identity(), None, None, None);
    });
}

pub(crate) fn apply_recorded_mask(target: &mut Pixmap, mask: &Mask) {
    for_target(target.data().as_ptr() as usize, |collector, surface| {
        collector.emit(surface, true, Command::Mask, Transform::identity(), None, None, None);
    });
    crate::raster::apply_mask_pixels(&mut target.as_mut(), mask);
}

pub(crate) fn opaque_scale(target: &Pixmap, source: PixmapRef<'_>, matrix: Transform) {
    for_target(target.data().as_ptr() as usize, |collector, surface| {
        collector.emit(surface, false, Command::OpaqueScale(collector.raster(source)), matrix, None, None, None);
    });
}

pub(crate) fn snapshot(target: &Pixmap, area: Option<IntRect>, conservative: bool) {
    for_target(target.data().as_ptr() as usize, |collector, surface| {
        let Some(area) = area.unwrap_or(surface).intersect(&surface) else { return };
        collector.emit(area, conservative, Command::Untracked, Transform::identity(), None, None, None);
    });
}

pub(crate) fn replace_surface(before: &Pixmap, after: &Pixmap) {
    for_target(before.data().as_ptr() as usize, |collector, surface| {
        collector.target.as_mut().unwrap().address = after.data().as_ptr() as usize;
        collector.emit(surface, true, Command::Untracked, Transform::identity(), None, None, None);
    });
}

pub(crate) fn glyph_bounds(position: &PhysicalGlyph, p: swash::zeno::Placement, axes: (i8, f32),
    bold_offset: i32, displacement: (i32, i32), surface: (u32, u32),
) -> Option<IntRect> {
    if p.width == 0 || p.height == 0 { return None; }
    let x0 = p.left;
    let x1 = x0.saturating_add(p.width as i32 - 1).saturating_add(bold_offset);
    let y0 = p.top.saturating_neg();
    let y1 = y0.saturating_add(p.height as i32 - 1);
    let (x0, y0) = crate::inline::glyph_offset(x0, y0, axes.0, axes.1);
    let (x1, y1) = crate::inline::glyph_offset(x1, y1, axes.0, axes.1);
    let ox = i64::from(position.x) + i64::from(displacement.0);
    let oy = i64::from(position.y) + i64::from(displacement.1);
    let horizontal = |x: i64| (ox + x).clamp(0, i64::from(surface.0)) as i32;
    let vertical = |y: i64| (oy + y).clamp(0, i64::from(surface.1)) as i32;
    IntRect::from_ltrb(horizontal(i64::from(x0.min(x1))), vertical(i64::from(y0.min(y1))),
        horizontal(i64::from(x0.max(x1)) + 1), vertical(i64::from(y0.max(y1)) + 1))
}

pub(crate) fn glyph<const ROTATE: i8>(
    pixels: &[tiny_skia::PremultipliedColorU8], position: &PhysicalGlyph, image: &swash::scale::image::Image,
    color: u32, scale_x: f32, bold_offset: i32, mask: Option<&Mask>, clip: Option<(f32, f32, f32, f32)>,
    slot: (u32, u32), sampled: bool, ellipsis: bool, font_db: &cosmic_text::fontdb::Database,
    variations: Option<Arc<cosmic_text::FontVariations>>, palette: Option<&Arc<crate::font_palette::Palette>>,
) {
    for_target(pixels.as_ptr() as usize, |collector, surface| {
        let Some(bounds) = glyph_bounds(position, image.placement, (ROTATE, scale_x), bold_offset, (0, 0),
            (surface.width(), surface.height())) else { return };
        let (l, t, r, b) = (bounds.left(), bounds.top(), bounds.right(), bounds.bottom());
        let (mut l, mut t, mut r, mut b) = (l, t, r, b);
        if let Some((x0, y0, x1, y1)) = clip {
            l = l.max(x0.ceil() as i32); t = t.max(y0.ceil() as i32);
            r = r.min(x1.ceil() as i32); b = b.min(y1.ceil() as i32);
        }
        let Some(area) = IntRect::from_ltrb(l, t, r, b) else { return };
        let command = if sampled {
            Command::Untracked
        } else {
            let font = collector.glyph_face(font_db, position.cache_key, variations, palette);
            let glyph = Glyph { key: position.cache_key, origin: (position.x, position.y),
                color, font, rotation: ROTATE, horizontal_scale: scale_x, bold_offset };
            if ellipsis { Command::Ellipsis(glyph) } else { Command::Glyph(glyph) }
        };
        if let Some(batch) = &collector.glyph_batch {
            collector.emit_item(area, sampled, command, Arc::clone(&batch.properties), batch.missing_clip, Some(slot));
        } else {
            collector.emit(area, sampled, command, Transform::identity(), mask, clip, Some(slot));
        }
    });
}

impl Recording {
    /// Old paint order precedes new paint order, with rectangles in frame device pixels.
    pub fn damage(&self, previous: Option<&Self>) -> Vec<IntRect> {
        let Some(surface) = self.surface else { return Vec::new() };
        let Some(previous) = previous.filter(|old| old.surface == self.surface && old.output == self.output) else {
            return vec![surface];
        };
        if self.full_damage || previous.full_damage { return vec![surface]; }
        let old = &previous.records;
        let new = &self.records;
        if new.iter().any(|item| item.untracked && item.visual == surface) {
            return vec![surface];
        }
        if old.iter().map(|item| item.slot).eq(new.iter().map(|item| item.slot)) {
            let mut dirty = Vec::new();
            let mut current = Vec::new();
            for (old, new) in old.iter().zip(new.iter()).filter(|(old, new)| new.untracked || old != new) {
                dirty.push(old.visual);
                current.push(new.visual);
            }
            dirty.append(&mut current);
            return dirty;
        }
        let old_indices: HashMap<_, _> = old.iter().enumerate().map(|(i, item)| (item.slot, i)).collect();
        let mut changed_old = vec![true; old.len()];
        let mut changed_new = vec![true; new.len()];
        let mut matched: Vec<(usize, usize)> = Vec::new();
        for (new_index, item) in new.iter().enumerate() {
            let Some(&old_index) = old_indices.get(&item.slot) else { continue };
            let changed = item.untracked || &old[old_index] != item;
            changed_old[old_index] = changed;
            changed_new[new_index] = changed;
            matched.push((old_index, new_index));
        }
        let mut max_index = None;
        for (index, &(old_index, new_index)) in matched.iter().enumerate() {
            if max_index.is_some_and(|max| max > old_index) {
                for &(prior_old, prior_new) in &matched[..index] {
                    if prior_old > old_index && (old[old_index].visual.intersect(&old[prior_old].visual).is_some()
                        || new[new_index].visual.intersect(&new[prior_new].visual).is_some()) {
                        changed_old[old_index] = true;
                        changed_old[prior_old] = true;
                        changed_new[new_index] = true;
                        changed_new[prior_new] = true;
                    }
                }
            }
            max_index = Some(max_index.map_or(old_index, |max: usize| max.max(old_index)));
        }
        old.iter().zip(changed_old).chain(new.iter().zip(changed_new))
            .filter_map(|(item, changed)| changed.then_some(item.visual)).collect()
    }

    pub(crate) fn replay_regions(&self, previous: Option<&Self>) -> Vec<IntRect> {
        let rects = self.damage(previous);
        let Some(surface) = self.surface else { return rects };
        if rects.contains(&surface) { return vec![surface]; }

        let mut edges: Vec<_> = rects.iter().flat_map(|r| {
            let span = (r.left(), r.right());
            [(r.top(), span, true), (r.bottom(), span, false)]
        }).collect();
        edges.sort_unstable();
        let mut active = BTreeMap::<(i32, i32), usize>::new();
        let mut result = Vec::new();
        let mut bands = edges.chunk_by(|a, b| a.0 == b.0).peekable();
        while let Some(events) = bands.next() {
            let top = events[0].0;
            let Some(next) = bands.peek() else { break };
            let bottom = next[0].0;
            for &(_, span, start) in events {
                if start {
                    *active.entry(span).or_default() += 1;
                } else if let std::collections::btree_map::Entry::Occupied(mut entry) = active.entry(span) {
                    if *entry.get() == 1 { entry.remove(); }
                    else { *entry.get_mut() -= 1; }
                }
            }
            let mut merged: Option<(i32, i32)> = None;
            for &(left, right) in active.keys() {
                if let Some((old_left, old_right)) = merged {
                    if left <= old_right {
                        merged = Some((old_left, old_right.max(right)));
                        continue;
                    }
                    result.push(IntRect::from_ltrb(old_left, top, old_right, bottom).unwrap());
                }
                merged = Some((left, right));
            }
            if let Some((left, right)) = merged {
                result.push(IntRect::from_ltrb(left, top, right, bottom).unwrap());
            }
        }
        result
    }

    fn output_damage(&self, previous: Option<&Self>) -> Vec<IntRect> {
        let regions = self.damage(previous);
        match self.surface.zip(self.output) {
            Some((native, output)) => {
                let scale = Lanczos3::new((native.width(), native.height()), (output.width(), output.height()));
                regions.iter().filter_map(|region| scale.affected_region(region)).collect()
            }
            None => regions,
        }
    }

    fn bytes(&self) -> usize {
        let mut layers = std::collections::HashSet::new();
        let mut properties = std::collections::HashSet::new();
        let mut faces = std::collections::HashSet::new();
        let records: usize = self.records.iter().map(|record| {
            properties.insert(Arc::as_ptr(&record.item.properties));
            let mut layer = record.item.properties.effect_chain.as_ref();
            while let Some(effect) = layer {
                if !layers.insert(Arc::as_ptr(effect)) { break; }
                layer = effect.parent.as_ref();
            }
            size_of::<Record>() + size_of::<Item>() + match &record.item.command {
                Command::Gradient(_, gradient) => size_of::<crate::paint::RecordedGradient>() + gradient.heap_bytes(),
                Command::Shadow(..) => size_of::<Shadow>(),
                Command::TextShadow(shadow) => size_of::<TextShadow>() + size_of_val(shadow.glyphs.as_slice()),
                Command::Glyph(glyph) | Command::Ellipsis(glyph) => {
                    if let Some(face) = &glyph.font { faces.insert(Arc::as_ptr(face)); }
                    0
                }
                Command::Opacity(_) => size_of::<Opacity>(),
                Command::Rect(_, brush) => size_of::<Brush>() + brush.heap_bytes(),
                Command::Fill(path, _, brush) => size_of::<Brush>() + size_of::<Path>() + size_of_val(path.verbs())
                    + size_of_val(path.points()) + brush.heap_bytes(),
                Command::Stroke(stroke) => size_of_val(stroke.as_ref()) + size_of::<Brush>() + size_of::<Path>()
                    + size_of_val(stroke.0.verbs())
                    + size_of_val(stroke.0.points()) + stroke.2.heap_bytes(),
                _ => 0,
            }
        }).sum();
        records + layers.len() * size_of::<Layer>() + properties.len() * size_of::<Properties>()
            + faces.len() * size_of::<GlyphFace>()
    }
}

impl Brush {
    fn heap_bytes(&self) -> usize {
        match &self.source {
            Source::Pattern(..) => 0,
            Source::Shader(shader) => shader.gradient_heap_bytes(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Prediction {
    pub regions: Option<Vec<IntRect>>,
}

pub fn predict<T>(paint: impl FnOnce() -> T) -> (T, Prediction) {
    struct Restore(Option<Prediction>);
    impl Drop for Restore {
        fn drop(&mut self) { PREDICTION.replace(self.0.take()); }
    }
    let _restore = Restore(PREDICTION.replace(Some(Prediction::default())));
    let result = paint();
    (result, PREDICTION.take().unwrap())
}

pub(crate) fn prediction_requested() -> bool {
    PREDICTION.with_borrow(Option::is_some)
}

pub(crate) fn predicted(regions: &[IntRect], native: (u32, u32), resample: Option<(u32, u32)>) {
    PREDICTION.with_borrow_mut(|prediction| {
        if let Some(prediction) = prediction {
            let output = if let Some(size) = resample {
                let sampler = Lanczos3::new(native, size);
                let native = frame_rect(native.0, native.1);
                regions.iter().filter_map(|region| sampler.affected_region(&region.intersect(&native)?)).collect()
            } else {
                regions.to_vec()
            };
            prediction.regions = Some(output);
        }
    });
}

#[derive(Clone, Copy, Debug, Default)]
struct RootFallbacks {
    raster: u64,
    clip: u64,
    font: u64,
    output: u64,
}

impl Recording {
    fn root_fallbacks(&self) -> RootFallbacks {
        let mut fallbacks = RootFallbacks::default();
        for record in self.records.iter().filter(|r| r.untracked && Some(r.visual) == self.surface) {
            let command = &record.item.command;
            if !command.untracked() {
                fallbacks.clip += 1;
                continue;
            }
            match command {
                Command::Glyph(_) | Command::Ellipsis(_) | Command::TextShadow(_) => fallbacks.font += 1,
                Command::Untracked => fallbacks.output += 1,
                _ => fallbacks.raster += 1,
            }
        }
        fallbacks
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameReport {
    pub changed: u64,
    pub delivered_changed: u64,
    pub delivered_mismatch: u64,
    pub recorded_missed: u64,
    pub predicted_missed: u64,
    pub predicted_full: bool,
    pub recorded_area: u64,
    pub predicted_area: u64,
    pub recorded_excess: u64,
    pub predicted_excess: u64,
    pub untracked: u64,
    root_fallbacks: RootFallbacks,
    pub bytes: u64,
    pub records: u64,
    pub conservative: u64,
    pub record_cpu_ns: u64,
    pub diff_cpu_ns: u64,
    pub first_recorded_miss: Option<(u32, u32)>,
    pub first_delivered_miss: Option<(u32, u32, tiny_skia::PremultipliedColorU8, tiny_skia::PremultipliedColorU8)>,
}

fn coverage(width: u32, height: u32, rects: &[IntRect]) -> Vec<bool> {
    let surface = frame_rect(width, height);
    let stride = width as usize;
    let mut pixels = vec![false; stride * height as usize];
    for rect in rects.iter().filter_map(|r| r.intersect(&surface)) {
        for y in rect.top() as usize..rect.bottom() as usize {
            pixels[y * stride + rect.left() as usize..y * stride + rect.right() as usize].fill(true);
        }
    }
    pixels
}

pub fn compare(current: &Recording, previous: Option<&Recording>, predicted: &Prediction,
    fresh: &Pixmap, previous_fresh: Option<&Pixmap>, delivered: &Pixmap, previous_delivered: Option<&Pixmap>) -> FrameReport {
    let start = StageClock::thread_cpu_now();
    let damage = current.output_damage(previous);
    let diff_cpu_ns = StageClock::thread_cpu_now().saturating_sub(start).as_nanos() as u64;
    let width = fresh.width();
    let height = fresh.height();
    let full = [frame_rect(width, height)];
    let prediction = predicted.regions.as_deref().unwrap_or(&full);
    let recorded = coverage(width, height, &damage);
    let predicted_full = predicted.regions.is_none();
    let predicted = coverage(width, height, prediction);
    let before = previous_fresh.filter(|p| (p.width(), p.height()) == (width, height));
    let delivered_before = previous_delivered.filter(|p| (p.width(), p.height()) == (width, height));
    let mut report = FrameReport { records: current.records.len() as u64, bytes: current.bytes() as u64,
        record_cpu_ns: current.cpu.as_nanos() as u64, diff_cpu_ns, predicted_full,
        conservative: current.records.iter().filter(|r| r.conservative).count() as u64,
        untracked: current.records.iter().filter(|r| r.untracked).count() as u64,
        root_fallbacks: current.root_fallbacks(), ..Default::default() };
    for (i, ((after, recorded), predicted)) in fresh.pixels().iter().zip(recorded).zip(predicted).enumerate() {
        let changed = before.is_none_or(|p| p.pixels()[i] != *after);
        report.changed += u64::from(changed);
        let actual = delivered.pixels()[i];
        let position = || (i as u32 % width, i as u32 / width);
        report.delivered_changed += u64::from(delivered_before.is_none_or(|p| p.pixels()[i] != actual));
        if actual != *after {
            report.delivered_mismatch += 1;
            report.first_delivered_miss.get_or_insert_with(|| {
                let (x, y) = position();
                (x, y, actual, *after)
            });
        }
        report.recorded_missed += u64::from(changed && !recorded);
        report.predicted_missed += u64::from(changed && !predicted);
        report.recorded_area += u64::from(recorded);
        report.predicted_area += u64::from(predicted);
        report.recorded_excess += u64::from(recorded && !changed);
        report.predicted_excess += u64::from(predicted && !changed);
        if changed && !recorded {
            report.first_recorded_miss.get_or_insert_with(position);
        }
    }
    report
}


impl std::fmt::Display for FrameReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "changed={} delivered_changed={} delivered_mismatch={} recorded_missed={} predicted_missed={} predicted_full={} recorded_area={} predicted_area={} recorded_excess={} predicted_excess={} bytes={} records={} conservative={} record_cpu_ns={} diff_cpu_ns={} untracked={}",
            self.changed, self.delivered_changed, self.delivered_mismatch, self.recorded_missed,
            self.predicted_missed, self.predicted_full, self.recorded_area, self.predicted_area, self.recorded_excess,
            self.predicted_excess, self.bytes, self.records, self.conservative, self.record_cpu_ns,
            self.diff_cpu_ns, self.untracked)?;
        let root = self.root_fallbacks;
        write!(f, " root_raster_fallbacks={} root_clip_fallbacks={} root_font_fallbacks={} root_output_fallbacks={}",
            root.raster, root.clip, root.font, root.output)?;
        if let Some((x, y)) = self.first_recorded_miss { write!(f, " first_recorded_miss={x},{y}")?; }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Totals {
    pub frames: u64,
    pub recorded_missed: u64,
    pub predicted_missed: u64,
    pub predicted_only_miss_frames: u64,
    pub recorded_area: u64,
    pub predicted_area: u64,
    pub recorded_excess: u64,
    pub predicted_excess: u64,
    pub untracked: u64,
    pub bytes: u64,
    pub records: u64,
    pub conservative: u64,
    pub record_cpu_ns: u64,
    pub diff_cpu_ns: u64,
}

impl Totals {
    pub fn accumulate(&mut self, frame: &FrameReport) {
        self.frames += 1;
        self.recorded_missed += frame.recorded_missed;
        self.predicted_missed += frame.predicted_missed;
        self.predicted_only_miss_frames += u64::from(frame.predicted_missed > 0 && frame.recorded_missed == 0);
        self.recorded_area += frame.recorded_area;
        self.predicted_area += frame.predicted_area;
        self.recorded_excess += frame.recorded_excess;
        self.untracked += frame.untracked;
        self.predicted_excess += frame.predicted_excess;
        self.bytes += frame.bytes;
        self.records += frame.records;
        self.conservative += frame.conservative;
        self.record_cpu_ns += frame.record_cpu_ns;
        self.diff_cpu_ns += frame.diff_cpu_ns;
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        self.frames += other.frames;
        self.recorded_missed += other.recorded_missed;
        self.predicted_missed += other.predicted_missed;
        self.predicted_only_miss_frames += other.predicted_only_miss_frames;
        self.recorded_area += other.recorded_area;
        self.predicted_area += other.predicted_area;
        self.recorded_excess += other.recorded_excess;
        self.untracked += other.untracked;
        self.predicted_excess += other.predicted_excess;
        self.bytes += other.bytes;
        self.records += other.records;
        self.conservative += other.conservative;
        self.record_cpu_ns += other.record_cpu_ns;
        self.diff_cpu_ns += other.diff_cpu_ns;
    }
}

impl std::fmt::Display for Totals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "frames={} recorded_missed={} predicted_missed={} predicted_only_miss_frames={} recorded_area={} predicted_area={} recorded_excess={} predicted_excess={} bytes={} records={} conservative={} record_cpu_ns={} diff_cpu_ns={} untracked={}",
            self.frames, self.recorded_missed, self.predicted_missed, self.predicted_only_miss_frames,
            self.recorded_area, self.predicted_area, self.recorded_excess, self.predicted_excess, self.bytes,
            self.records, self.conservative, self.record_cpu_ns, self.diff_cpu_ns, self.untracked)?;
        write!(f, " record_header_bytes={} item_header_bytes={} property_header_bytes={} layer_header_bytes={}",
            size_of::<Record>(), size_of::<Item>(), size_of::<Properties>(), size_of::<Layer>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obscura_dom::NodeId;
    use tiny_skia::Color;

    #[test]
    fn fragment_numbers_resume_after_another_paint_run() {
        let mut collector = Collector::default();
        let client = Client { owner: 1, generated: 0 };
        let glyphs = (client, Phase::Glyph);
        let decoration = (client, Phase::Decoration);
        assert_eq!(collector.next_fragment(glyphs), 0);
        assert_eq!(collector.next_fragment(glyphs), 1);
        assert_eq!(collector.next_fragment(decoration), 0);
        assert_eq!(collector.next_fragment(glyphs), 2);
        assert_eq!(collector.next_fragment(decoration), 1);
    }

    fn rects(order: &[(u32, i32)], paint_slot: bool, translation: f32) -> (Pixmap, Recording) {
        capture(|| {
            let mut target = Pixmap::new(64, 24).unwrap();
            begin(&target, Color::TRANSPARENT);
            let mut paint = Paint::default();
            for &(owner, x) in order {
                let _client = client(NodeId::new(owner), 0, Phase::Box);
                paint.set_color_rgba8(owner as u8, 0, 96, 255);
                let rect = Rect::from_xywh(x as f32, 8., 10., 8.).unwrap();
                let transform = Transform::from_translate(translation, 0.);
                if paint_slot {
                    target.fill_rect(rect, &paint, transform, None);
                } else {
                    target.as_mut().fill_rect(rect, &paint, transform, None);
                }
            }
            target
        })
    }

    #[test]
    fn raster_record_changes_when_the_cached_source_is_replaced() {
        let mut image = Arc::new(Pixmap::new(8, 8).unwrap());
        Arc::get_mut(&mut image).unwrap().fill(Color::WHITE);
        let draw = |image: &Arc<Pixmap>| capture(|| {
            let mut target = Pixmap::new(64, 32).unwrap();
            begin(&target, Color::TRANSPARENT);
            raster_resource(image);
            target.draw_pixmap(5, 5, image.as_ref().as_ref(), &Default::default(), Transform::identity(), None);
            target
        });
        let (_, prior) = draw(&image);
        let (_, repeated) = draw(&image);
        assert!(repeated.damage(Some(&prior)).is_empty());

        Arc::make_mut(&mut image).fill(Color::BLACK);
        let (after, changed) = draw(&image);
        let damage = changed.replay_regions(Some(&prior));
        assert_eq!(damage, [IntRect::from_xywh(4, 4, 10, 10).unwrap()]);
        assert_eq!(after.pixel(5, 5).unwrap().red(), 0);
    }

    #[test]
    fn translated_path_keeps_shared_geometry_and_brush() {
        let rect = Rect::from_xywh(3., 4., 8., 5.).unwrap();
        let path = tiny_skia::PathBuilder::from_rect(rect);
        let draw = |x, previous| capture_reusing(|| {
            let mut target = Pixmap::new(32, 32).unwrap();
            begin(&target, Color::TRANSPARENT);
            target.fill_path(&path, &Paint::default(), FillRule::Winding, Transform::from_translate(x, 0.), None);
        }, &mut Recording::default(), previous).1;
        let old = draw(0., None);
        let new = draw(3., Some(&old));
        let geometry = |record: &Recording| match &record.records[1].item.command {
            Command::Fill(path, _, brush) => (Arc::clone(path), Arc::clone(brush)),
            command => panic!("expected a path fill, got {command:?}"),
        };
        let (old_path, old_brush) = geometry(&old);
        let (new_path, new_brush) = geometry(&new);
        assert!(Arc::ptr_eq(&old_path, &new_path));
        assert!(Arc::ptr_eq(&old_brush, &new_brush));
        assert_eq!(new.damage(Some(&old)).len(), 2);
    }

    #[test]
    fn mutable_coverage_damages_the_context_without_a_recipe() {
        let draw = |alpha| capture(|| {
            let mut target = Pixmap::new(64, 32).unwrap();
            begin(&target, Color::TRANSPARENT);
            let mut mask = Mask::new(64, 32).unwrap();
            mask.data_mut().fill(alpha);
            target.fill_rect(Rect::from_xywh(10., 10., 8., 8.).unwrap(), &Paint::default(),
                Transform::identity(), Some(&mask));
        }).1;
        let before = draw(0);
        let after = draw(255);
        assert_eq!(after.damage(Some(&before)), [frame_rect(64, 32)]);
        assert_eq!(after.records.iter().filter(|record| record.untracked).count(), 1);
    }

    #[test]
    fn damage_from_a_reorder_requires_overlapping_visual_rects() {
        let (_, prior) = rects(&[(1, 8), (2, 16), (3, 40)], true, 0.);
        let (_, current) = rects(&[(3, 40), (2, 16), (1, 8)], true, 0.);
        let damage = current.damage(Some(&prior));
        assert_eq!(damage, [prior.records[1].visual, prior.records[2].visual, current.records[2].visual, current.records[3].visual]);
    }

    #[test]
    fn fractional_property_change_damages_both_command_footprints() {
        let (_, prior) = rects(&[(1, 8)], true, 0.125);
        let (_, current) = rects(&[(1, 8)], true, 0.75);
        assert_eq!(current.damage(Some(&prior)), [prior.records[1].visual, current.records[1].visual]);
    }

    #[test]
    fn root_fallback_preserves_full_damage_when_collection_resumes() {
        let (target, prior) = capture(|| {
            let target = Pixmap::new(16, 16).unwrap();
            begin(&target, Color::TRANSPARENT);
            target
        });
        let (((), unknown), deferred) = capture_for_replay(|| {
            begin(&target, Color::TRANSPARENT);
            snapshot(&target, None, true);
            clear(&target, Color::WHITE);
        }, &mut Recording::default(), Some(&prior), None);
        assert!(!deferred);
        assert!(unknown.records.is_empty());
        let full = vec![frame_rect(16, 16)];
        assert_eq!(unknown.damage(Some(&prior)), full);
        assert_eq!(prior.damage(Some(&unknown)), full);
    }

    #[test]
    fn root_fallback_preserves_shadow_diagnostics_and_continues_painting() {
        let (target, recorded) = capture(|| {
            let mut target = Pixmap::new(16, 16).unwrap();
            begin(&target, Color::TRANSPARENT);
            snapshot(&target, None, true);
            let mut paint = Paint::default();
            paint.set_color(Color::WHITE);
            target.fill_rect(Rect::from_xywh(1., 1., 8., 8.).unwrap(), &paint, Transform::identity(), None);
            target
        });
        assert_eq!(target.pixel(2, 2).unwrap().red(), 255);
        assert_eq!(recorded.records.len(), 2);
        assert_eq!(recorded.root_fallbacks().output, 1);
        assert_eq!(recorded.replay_regions(Some(&recorded)), [frame_rect(16, 16)]);
    }

    #[test]
    fn deferred_raster_keeps_root_draws_without_writing_pixels() {
        let rect = Rect::from_xywh(3., 4., 8., 5.).unwrap();
        let small = Rect::from_xywh(13., 13., 1., 1.).unwrap();
        let ((target, recorded), deferred) = capture_for_replay(|| {
            let mut target = Pixmap::new(16, 16).unwrap();
            begin(&target, Color::TRANSPARENT);
            let mut paint = Paint::default();
            paint.set_color(Color::WHITE);
            target.fill_rect(rect, &paint, Transform::identity(), None);
            crate::raster::fill_rect(crate::raster::Class::Fills, &mut target.as_mut(), small,
                &paint, Transform::identity(), None);
            target
        }, &mut Recording::default(), None, Some(32));
        assert!(deferred);
        assert_eq!(target.pixel(4, 5).unwrap().alpha(), 0);
        assert_eq!(target.pixel(13, 13).unwrap().alpha(), 0);
        assert_eq!(recorded.records.len(), 3);
        for (item, expected) in recorded.records[1..].iter().zip([rect, small]) {
            assert!(matches!(&item.item.command, Command::Rect(saved, _) if *saved == expected));
        }
    }

    #[test]
    fn raster_adapter_records_the_destination_draw_once() {
        let rect = Rect::from_xywh(3., 4., 8., 5.).unwrap();
        let (target, recorded) = capture(|| {
            let mut target = Pixmap::new(16, 16).unwrap();
            begin(&target, Color::TRANSPARENT);
            let mut paint = Paint::default();
            paint.set_color(Color::WHITE);
            crate::raster::fill_rect(crate::raster::Class::Fills, &mut target.as_mut(), rect,
                &paint, Transform::identity(), None);
            target
        });
        assert_eq!(target.pixel(4, 5).unwrap().alpha(), 255);
        assert_eq!(recorded.records.len(), 2);
        assert!(matches!(&recorded.records[1].item.command, Command::Rect(saved, _) if *saved == rect));
    }

    #[test]
    fn recorded_damage_includes_the_resampler_tap_support() {
        let resize = |x| capture(|| {
            let mut native = Pixmap::new(64, 32).unwrap();
            begin(&native, Color::TRANSPARENT);
            let mut paint = Paint::default();
            paint.set_color(Color::WHITE);
            native.fill_rect(Rect::from_xywh(x, 8., 4., 4.).unwrap(), &paint, Transform::identity(), None);
            resampled((32, 16));
            let source = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(64, 32, native.data()).unwrap();
            let output = image::imageops::resize(&source, 32, 16, image::imageops::FilterType::Lanczos3);
            Pixmap::from_vec(output.into_raw(), tiny_skia::IntSize::from_wh(32, 16).unwrap()).unwrap()
        });
        let (before, prior) = resize(6.25);
        let (after, current) = resize(18.25);
        let report = compare(&current, Some(&prior), &Prediction::default(), &after, Some(&before), &after, Some(&before));
        assert!(report.changed > 0 && report.recorded_area < 32 * 16, "{report}");
        assert_eq!(report.recorded_missed, 0, "{report}");
    }

    #[test]
    fn pixel_oracle_exposes_an_omitted_draw() {
        let (before, prior) = rects(&[(1, 8)], false, 0.);
        let (after, current) = rects(&[(1, 28)], false, 0.);
        let report = compare(&current, Some(&prior), &Prediction::default(), &after, Some(&before), &after, Some(&before));
        assert_eq!(report.changed, 160);
        assert_eq!(report.recorded_missed, 160);
        assert_eq!(report.first_recorded_miss, Some((8, 8)));
    }
}
