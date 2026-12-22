use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameStage {
    Seek,
    Resources,
    LayoutAndCascade,
    Order,
    Primitive,
    Text,
    Effect,
    Composite,
    Convert,
    Write,
    EncoderDrain,
    Resample,
}

const STAGES: [FrameStage; 12] = [
    FrameStage::Seek,
    FrameStage::Resources,
    FrameStage::LayoutAndCascade,
    FrameStage::Order,
    FrameStage::Primitive,
    FrameStage::Text,
    FrameStage::Effect,
    FrameStage::Composite,
    FrameStage::Convert,
    FrameStage::Write,
    FrameStage::EncoderDrain,
    FrameStage::Resample,
];

#[derive(Default, Clone, Debug)]
pub struct FrameStats {
    pub recording: crate::recording::Totals,
    times: [Duration; STAGES.len()],
    cpu_times: [Duration; STAGES.len()],
    pub gradient_generated: u64,
    pub gradient_pixels: u64,
    pub gradient_reused: u64,
    pub gradient_first_use: u64,
    pub gradient_oversize: u64,
    pub gradient_no_room: u64,
    pub gradient_evicted: u64,
    pub gradient_evicted_bytes: u64,
    pub gradient_eviction_frames: u64,
    pub allocated_groups: u64,
    pub allocated_pixels: u64,
    pub group_hits: u64,
    pub skipped_groups: u64,
    pub group_surfaces_taken: u64,
    pub group_surface_pool_hits: u64,
    pub group_surfaces_cleared_whole: u64,
    pub group_surface_pool_peak_bytes: u64,
    pub group_windows_checked: u64,
    group_window_check_frames: u64,
    pub retained_groups: u64,
    pub retained_groups_stored: u64,
    pub group_geometry_changes: BTreeMap<&'static str, u64>,
    pub volatile_groups_not_stored: u64,
    projection_opacity_passes: u64,
    projection_opacity_cpu: Duration,
    pub partial_frames: u64,
    pub frames_without_damage: u64,
    damage_pass_frames_without_damage: u64,
    partial_allocations: u64,
    partial_changed_groups: u64,
    partial_invalid_groups: u64,
    partial_over_changed: u64,
    pub group_key_refusals: BTreeMap<&'static str, u64>,
    pub retention_refusals: BTreeMap<&'static str, u64>,
    pub source_rasters: u64,
    pub source_hits: u64,
    pub decoded_source_hits: u64,
    pub decoded_source_misses: u64,
    pub svg_trees_parsed: u64,
    pub svg_rasters_rendered: u64,
    pub svg_raster_pixels: u64,
    pub svg_rasters_reused: u64,
    pub svg_rasters_not_stored: u64,
    svg_splits: [u64; 9],
    svg_retained_bytes: usize,
    pub cache_bytes: usize,
    gradient_cache_bytes: usize,
    coverage_cache_bytes: usize,
    source_cache_bytes: usize,
    pub cached_layers: usize,
    pub damage_pixels: u64,
    pub replay_pixels: u64,
    pub copied_previous_pixels: u64,
    pub direct_scaled_frames: u64,
    pub unanchored_damage_pixels: u64,
    pub group_pixels: u64,
    pub full_repaints: std::collections::BTreeMap<&'static str, u64>,
    pub unscoped: BTreeMap<String, u64>,
    pub probe_declines: BTreeMap<String, u64>,
}

impl FrameStats {
    pub const DECODED_SOURCE_CACHE_ENABLED: bool = cfg!(feature = "skia");

    pub fn elapsed(&self, stage: FrameStage) -> Duration {
        self.times[stage as usize]
    }

    pub fn thread_cpu(&self, stage: FrameStage) -> Duration {
        self.cpu_times[stage as usize]
    }

    pub fn record_since(&mut self, stage: FrameStage, start: &StageClock) {
        let end = StageClock::now();
        self.record_interval(stage, start, &end);
    }

    fn record_interval(&mut self, stage: FrameStage, start: &StageClock, end: &StageClock) {
        self.record(stage, end.wall.saturating_duration_since(start.wall));
        self.cpu_times[stage as usize] += end.cpu.saturating_sub(start.cpu);
    }

    pub fn record(&mut self, stage: FrameStage, elapsed: Duration) {
        self.times[stage as usize] += elapsed;
    }

    pub fn accumulate(&mut self, frame: &Self) {
        self.recording.merge(&frame.recording);
        self.gradient_generated += frame.gradient_generated;
        self.gradient_pixels += frame.gradient_pixels;
        self.gradient_reused += frame.gradient_reused;
        self.gradient_first_use += frame.gradient_first_use;
        self.gradient_oversize += frame.gradient_oversize;
        self.gradient_no_room += frame.gradient_no_room;
        self.gradient_evicted += frame.gradient_evicted;
        self.gradient_evicted_bytes += frame.gradient_evicted_bytes;
        self.gradient_eviction_frames += frame.gradient_eviction_frames;
        self.allocated_groups += frame.allocated_groups;
        self.allocated_pixels += frame.allocated_pixels;
        self.group_hits += frame.group_hits;
        self.skipped_groups += frame.skipped_groups;
        self.group_surfaces_taken += frame.group_surfaces_taken;
        self.group_surface_pool_hits += frame.group_surface_pool_hits;
        self.group_surfaces_cleared_whole += frame.group_surfaces_cleared_whole;
        self.group_surface_pool_peak_bytes = self.group_surface_pool_peak_bytes.max(frame.group_surface_pool_peak_bytes);
        self.group_windows_checked += frame.group_windows_checked;
        // Counted once per accumulated frame: a session total adds frames, never their parts twice.
        self.group_window_check_frames += u64::from(frame.group_windows_checked > 0);
        self.retained_groups += frame.retained_groups;
        self.retained_groups_stored += frame.retained_groups_stored;
        for (field, count) in &frame.group_geometry_changes {
            *self.group_geometry_changes.entry(field).or_default() += count;
        }
        self.volatile_groups_not_stored += frame.volatile_groups_not_stored;
        self.projection_opacity_passes += frame.projection_opacity_passes;
        self.projection_opacity_cpu += frame.projection_opacity_cpu;
        self.partial_frames += frame.partial_frames;
        self.frames_without_damage += frame.frames_without_damage;
        self.damage_pass_frames_without_damage += frame.damage_pass_frames_without_damage;
        self.partial_allocations += frame.partial_allocations;
        self.partial_changed_groups += frame.partial_changed_groups;
        self.partial_invalid_groups += frame.partial_invalid_groups;
        self.partial_over_changed += frame.partial_over_changed;
        for (reason, count) in &frame.group_key_refusals {
            *self.group_key_refusals.entry(reason).or_default() += count;
        }
        for (reason, count) in &frame.retention_refusals {
            *self.retention_refusals.entry(reason).or_default() += count;
        }
        self.source_rasters += frame.source_rasters;
        self.source_hits += frame.source_hits;
        self.decoded_source_hits += frame.decoded_source_hits;
        self.decoded_source_misses += frame.decoded_source_misses;
        self.svg_trees_parsed += frame.svg_trees_parsed;
        self.svg_rasters_rendered += frame.svg_rasters_rendered;
        self.svg_raster_pixels += frame.svg_raster_pixels;
        self.svg_rasters_reused += frame.svg_rasters_reused;
        self.svg_rasters_not_stored += frame.svg_rasters_not_stored;
        for (total, frame) in self.svg_splits.iter_mut().zip(frame.svg_splits) {
            *total += frame;
        }
        self.svg_retained_bytes = self.svg_retained_bytes.max(frame.svg_retained_bytes);
        self.damage_pixels += frame.damage_pixels;
        self.replay_pixels += frame.replay_pixels;
        self.copied_previous_pixels += frame.copied_previous_pixels;
        self.direct_scaled_frames += frame.direct_scaled_frames;
        self.unanchored_damage_pixels += frame.unanchored_damage_pixels;
        self.group_pixels += frame.group_pixels;
        for (reason, count) in &frame.full_repaints {
            *self.full_repaints.entry(reason).or_default() += count;
        }
        for (reason, count) in &frame.unscoped {
            *self.unscoped.entry(reason.clone()).or_default() += count;
        }
        for (reason, count) in &frame.probe_declines {
            *self.probe_declines.entry(reason.clone()).or_default() += count;
        }
        self.cache_bytes = self.cache_bytes.max(frame.cache_bytes);
        self.gradient_cache_bytes = self.gradient_cache_bytes.max(frame.gradient_cache_bytes);
        self.coverage_cache_bytes = self.coverage_cache_bytes.max(frame.coverage_cache_bytes);
        self.source_cache_bytes = self.source_cache_bytes.max(frame.source_cache_bytes);
        self.cached_layers = self.cached_layers.max(frame.cached_layers);
        for stage in STAGES {
            self.record(stage, frame.elapsed(stage));
            self.cpu_times[stage as usize] += frame.thread_cpu(stage);
        }
    }

    pub fn layer_totals(&self) -> impl fmt::Display + '_ {
        fmt::from_fn(move |f| {
            writeln!(f, "peak charged cache bytes: gradients {}, sources {}, coverage {}",
                self.gradient_cache_bytes, self.source_cache_bytes, self.coverage_cache_bytes)?;
            writeln!(f, "gradient images generated {} pixels {} reused {} evicted {} bytes {} frames with evictions {}",
                self.gradient_generated, self.gradient_pixels, self.gradient_reused, self.gradient_evicted,
                self.gradient_evicted_bytes, self.gradient_eviction_frames)?;
            writeln!(f, "gradient images not stored: first use {}, larger than half the budget {}, no room among entries used this frame {}",
                self.gradient_first_use, self.gradient_oversize, self.gradient_no_room)?;
            writeln!(f, "group layers allocated {} pixels {} reused from a retained source {}",
                self.allocated_groups, self.allocated_pixels, self.group_hits)?;
            if Self::DECODED_SOURCE_CACHE_ENABLED {
                writeln!(f, "decoded source hits {} misses {}",
                    self.decoded_source_hits, self.decoded_source_misses)?;
            }
            for (reason, count) in &self.group_key_refusals { writeln!(f, "group layer no key: {reason} {count}")?; }
            writeln!(f, "groups skipped outside the damage {}", self.skipped_groups)?;
            writeln!(f, "group surfaces taken {} from the pool {} cleared whole {} pool peak bytes {}", self.group_surfaces_taken,
                self.group_surface_pool_hits, self.group_surfaces_cleared_whole, self.group_surface_pool_peak_bytes)?;
            writeln!(f, "group ink windows checked {} on frames {}", self.group_windows_checked, self.group_window_check_frames)?;
            writeln!(f, "retained groups used {}", self.retained_groups)?;
            writeln!(f, "retained groups stored {}", self.retained_groups_stored)?;
            for (field, count) in &self.group_geometry_changes {
                writeln!(f, "group geometry changed: {field} {count}")?;
            }
            writeln!(f, "group entries not stored: permanently volatile subtree {}", self.volatile_groups_not_stored)?;
            writeln!(f, "projected opacity passes {} thread CPU ms {:.4}", self.projection_opacity_passes,
                self.projection_opacity_cpu.as_secs_f64() * 1000.)?;
            writeln!(f, "partial frames {} group allocations {} changed groups visited {} groups with changed contents or ancestors {} frames allocating more than changed {}",
                self.partial_frames, self.partial_allocations, self.partial_changed_groups, self.partial_invalid_groups, self.partial_over_changed)?;
            writeln!(f, "frames without damage {} found by the damage pass {}",
                self.frames_without_damage, self.damage_pass_frames_without_damage)?;
            for reason in ["list incomplete", "subtree changed", "ancestor changed", "geometry changed", "backdrop", "no entry"] {
                writeln!(f, "retained groups refused: {reason} {}", self.retention_refusals.get(reason).copied().unwrap_or(0))?;
            }
            Ok(())
        })
    }

    pub fn mean_frame_times(&self, frames: u64) -> impl fmt::Display + '_ {
        fmt::from_fn(move |f| self.write_times(f, "ms/frame", frames.max(1)))
    }

    pub fn svg_split_summary(&self) -> impl fmt::Display + '_ {
        fmt::from_fn(|f| {
            let [split, root, references, style, children, viewport, context, runs, unavailable] = self.svg_splits;
            write!(f, "svg splits {split} whole root {root} references {references} style {style} children {children} viewport {viewport} context {context} single run {runs} unavailable {unavailable} retained peak bytes {}", self.svg_retained_bytes)
        })
    }

    fn write_times(&self, f: &mut fmt::Formatter<'_>, unit: &str, count: u64) -> fmt::Result {
        write!(f, "stage\t{unit}")?;
        #[cfg(target_os = "linux")]
        write!(f, "\tthread CPU {unit}")?;
        writeln!(f)?;
        let milliseconds = |d: Duration| d.as_secs_f64() * 1000.0 / count as f64;
        for (stage, time) in self.rows() {
            if matches!(stage, FrameStage::EncoderDrain | FrameStage::Resample) && time.is_zero() {
                continue;
            }
            write!(f, "{stage:?}\t{:.4}", milliseconds(time))?;
            #[cfg(target_os = "linux")]
            write!(f, "\t{:.4}", milliseconds(self.thread_cpu(stage)))?;
            writeln!(f)?;
        }
        Ok(())
    }

    pub fn rows(&self) -> impl Iterator<Item = (FrameStage, Duration)> + '_ {
        STAGES.into_iter().map(|stage| (stage, self.elapsed(stage)))
    }
}

pub struct StageClock {
    wall: Instant,
    cpu: Duration,
}

impl StageClock {
    pub(crate) fn thread_cpu_now() -> Duration {
        #[cfg(target_os = "linux")]
        {
            let mut time = std::mem::MaybeUninit::uninit();
            let result = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, time.as_mut_ptr()) };
            if result == 0 {
                let time = unsafe { time.assume_init() };
                Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
            } else {
                Duration::ZERO
            }
        }
        #[cfg(not(target_os = "linux"))]
        { Duration::ZERO }
    }

    pub fn now() -> Self {
        let cpu = Self::thread_cpu_now();
        Self { wall: Instant::now(), cpu }
    }
}

impl fmt::Display for FrameStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write_times(f, "milliseconds", 1)
    }
}

struct Recording {
    stats: FrameStats,
    caches: [(usize, usize); 2],
    changed_groups: HashSet<obscura_dom::NodeId>,
    invalid_groups: HashSet<obscura_dom::NodeId>,
    stage: FrameStage,
    since: StageClock,
}

thread_local! {
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

pub(super) fn record_layers(update: impl FnOnce(&mut FrameStats)) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot { update(&mut active.stats); }
    });
}

pub(super) fn measure_projection_opacity(draw: impl FnOnce()) {
    let start = RECORDING.with_borrow(|slot| slot.is_some().then(StageClock::now));
    draw();
    if let Some(start) = start {
        let elapsed = StageClock::now().cpu.saturating_sub(start.cpu);
        record_layers(|stats| {
            stats.projection_opacity_passes += 1;
            stats.projection_opacity_cpu += elapsed;
        });
    }
}

pub(super) fn visit_changed_group(node: obscura_dom::NodeId) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot { active.changed_groups.insert(node); }
    });
}

pub(super) fn refused_retention(node: obscura_dom::NodeId, reason: &'static str) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot {
            *active.stats.retention_refusals.entry(reason).or_default() += 1;
            if matches!(reason, "subtree changed" | "ancestor changed") {
                active.changed_groups.insert(node);
                active.invalid_groups.insert(node);
            }
        }
    });
}

pub(super) fn partial_groups() {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot {
            let changed = active.changed_groups.len() as u64;
            active.stats.partial_frames += 1;
            active.stats.partial_changed_groups += changed;
            active.stats.partial_invalid_groups += active.invalid_groups.len() as u64;
            active.stats.partial_allocations += active.stats.allocated_groups;
            active.stats.partial_over_changed += u64::from(active.stats.allocated_groups > changed);
        }
    });
}

pub(super) fn frame_without_damage() {
    record_layers(|stats| stats.damage_pass_frames_without_damage += 1);
}

pub(super) fn skipped_group() {
    record_layers(|stats| stats.skipped_groups += 1);
}

pub(super) fn no_group_key(reason: &'static str) {
    record_layers(|stats| *stats.group_key_refusals.entry(reason).or_default() += 1);
}

thread_local! {
    static TRACE: Cell<Option<(u64, u32)>> = const { Cell::new(None) };
}

pub fn trace_video_layers<T>(index: u64, paint: impl FnOnce() -> T) -> T {
    static FRAMES: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    if index >= *FRAMES.get_or_init(|| match std::env::var("OBSCURA_RENDER_TIMING").as_deref() {
        Ok("layers") => 3,
        Ok("sources") => u64::MAX,
        _ => 0,
    }) {
        return paint();
    }
    let _restore = LayerTrace(TRACE.replace(Some((index + 1, 0))));
    paint()
}

pub(super) struct LayerTrace(Option<(u64, u32)>);

impl Drop for LayerTrace {
    fn drop(&mut self) { TRACE.set(self.0); }
}

pub(super) fn allocated_group(
    tree: &obscura_dom::DomTree, node: obscura_dom::NodeId, width: u32, height: u32,
    scale: f32, path: &str,
) -> Option<LayerTrace> {
    record_layers(|stats| {
        stats.allocated_groups += 1;
        stats.allocated_pixels += u64::from(width) * u64::from(height);
    });
    let (frame, depth) = TRACE.get()?;
    tree.with_node(node, |data| {
        let tag = data.as_element().map_or("", |element| element.local.as_ref());
        let id = data.get_attribute("id").unwrap_or("");
        eprintln!("group layer frame {frame} tag {tag} id {id:?} width {width} height {height} scale {scale} path {path} depth {}", depth + 1);
    });
    Some(LayerTrace(TRACE.replace(Some((frame, depth + 1)))))
}

pub(super) fn projected_source(tree: &obscura_dom::DomTree, node: obscura_dom::NodeId, version: u64) {
    if let Some((frame, _)) = TRACE.get() {
        tree.with_node(node, |data| {
            let id = data.get_attribute("id").unwrap_or("");
            eprintln!("projected source frame {frame} node {} id {id:?} version {version}", node.index());
        });
    }
}

pub(super) fn source_work(hit: bool) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot {
            active.stats.source_rasters += u64::from(!hit);
            active.stats.source_hits += u64::from(hit);
        }
    });
}

#[cfg(feature = "skia")]
pub(super) fn decoded_source(hit: bool) {
    record_layers(|stats| {
        stats.decoded_source_hits += u64::from(hit);
        stats.decoded_source_misses += u64::from(!hit);
    });
}

pub(super) fn replay_area(pixels: u64, copied: u64) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot {
            active.stats.replay_pixels += pixels;
            active.stats.copied_previous_pixels += copied;
        }
    });
}

pub(super) fn direct_scaled_frame() {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot { active.stats.direct_scaled_frames += 1; }
    });
}

pub(super) enum SvgRasterWork {
    Rendered(u64),
    Reused,
    NotStored,
}

pub(super) enum SvgSplitOutcome {
    Split,
    Root,
    References,
    Style,
    Children,
    Viewport,
    Context,
    SingleRun,
    Unavailable,
}

pub(super) fn svg_split_outcome(outcome: SvgSplitOutcome) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot {
            active.stats.svg_splits[outcome as usize] += 1;
        }
    });
}

pub(super) fn svg_retained_bytes(bytes: usize) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot {
            active.stats.svg_retained_bytes = active.stats.svg_retained_bytes.max(bytes);
        }
    });
}

pub(super) fn svg_raster_work(work: SvgRasterWork) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot {
            match work {
                SvgRasterWork::Rendered(pixels) => {
                    active.stats.svg_rasters_rendered += 1;
                    active.stats.svg_raster_pixels += pixels;
                }
                SvgRasterWork::Reused => active.stats.svg_rasters_reused += 1,
                SvgRasterWork::NotStored => active.stats.svg_rasters_not_stored += 1,
            }
        }
    });
}

pub(super) fn unanchored_damage(pixels: u64) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot { active.stats.unanchored_damage_pixels += pixels; }
    });
}

pub(crate) fn probe_declined(reason: impl fmt::Display) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot { *active.stats.probe_declines.entry(reason.to_string()).or_default() += 1; }
    });
}

pub(super) fn full_repaint(reason: &'static str) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot { *active.stats.full_repaints.entry(reason).or_default() += 1; }
    });
}

pub(super) fn group_composite(pixels: u64) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot { active.stats.group_pixels += pixels; }
    });
}

pub(super) enum CacheBytes {
    Raster { gradients: usize, coverage: usize },
    Sources(usize),
}

pub(super) fn cache_size(charge: CacheBytes, entries: usize) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot {
            match charge {
                CacheBytes::Raster { gradients, coverage } => {
                    active.stats.gradient_cache_bytes = active.stats.gradient_cache_bytes.max(gradients);
                    active.stats.coverage_cache_bytes = active.stats.coverage_cache_bytes.max(coverage);
                    active.caches[0] = (gradients + coverage, entries);
                }
                CacheBytes::Sources(bytes) => {
                    active.stats.source_cache_bytes = active.stats.source_cache_bytes.max(bytes);
                    active.caches[1] = (bytes, entries);
                }
            }
            let [masks, groups] = active.caches;
            active.stats.cache_bytes = active.stats.cache_bytes.max(masks.0 + groups.0);
            active.stats.cached_layers = active.stats.cached_layers.max(masks.1 + groups.1);
        }
    });
}

fn switch(stage: FrameStage) -> Option<FrameStage> {
    RECORDING.with_borrow_mut(|slot| {
        let active = slot.as_mut()?;
        let now = StageClock::now();
        active.stats.record_interval(active.stage, &active.since, &now);
        active.since = now;
        Some(std::mem::replace(&mut active.stage, stage))
    })
}

pub struct StageGuard(Option<FrameStage>);

pub fn stage(stage: FrameStage) -> StageGuard {
    StageGuard(switch(stage))
}

impl Drop for StageGuard {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            switch(previous);
        }
    }
}

pub fn measure<T>(stage: FrameStage, operation: impl FnOnce() -> T) -> (T, FrameStats) {
    struct Restore(Option<Recording>);
    impl Drop for Restore {
        fn drop(&mut self) {
            RECORDING.replace(self.0.take());
        }
    }
    let _restore = Restore(RECORDING.replace(Some(Recording {
        stats: FrameStats::default(),
        caches: [(0, 0); 2],
        changed_groups: HashSet::new(),
        invalid_groups: HashSet::new(),
        stage,
        since: StageClock::now(),
    })));
    let result = operation();
    switch(stage);
    (result, RECORDING.take().unwrap().stats)
}

impl super::RenderResourceCache {
    pub fn repaint_inputs(&self) -> Self {
        use super::CachedResource;
        let mut fresh = Self::with_loader_and_limits(
            super::HttpResourceLoader,
            self.max_entries,
            self.max_bytes,
        );
        fresh.layers.disabled = true;
        fresh.replay_density = true;
        fresh.raster_densities.clone_from(&self.raster_densities);
        fresh.set_sync_loading_enabled(false);
        fresh.set_document_scoped(self.document_scoped);
        fresh.stopped.clone_from(&self.stopped);
        for key in &self.order {
            if let Some(entry) = self.entries.get(key) {
                let input = match entry {
                    CachedResource::Bytes { bytes, decoded, version, font_response, decoded_font, .. } => CachedResource::Bytes {
                        version: *version,
                        bytes: bytes.clone(),
                        font_response: *font_response,
                        decoded_font: decoded_font.clone(),
                        intrinsic: Default::default(),
                        static_raster: Default::default(),
                        decoded: decoded.clone(),
                    },
                    CachedResource::Missing { since, font_response } => CachedResource::Missing {
                        since: *since,
                        font_response: *font_response,
                    },
                };
                fresh.entries.insert(key.clone(), input);
                fresh.order.push_back(key.clone());
            }
        }
        fresh.retained_bytes = self.retained_bytes;
        let requests = fresh.html_image_requests.get_mut();
        for (&node, (key, failed, allocation, _, intrinsic)) in
            &self.html_image_requests.borrow().nodes
        {
            if *failed {
                requests.observe(node, key, true, *allocation);
            } else if !fresh.entries.contains_key(key.as_ref()) {
                if let Some(intrinsic) = intrinsic {
                    requests.observe_success(node, key, *allocation, *intrinsic);
                }
            }
        }
        fresh
    }
}

#[cfg(all(test, target_os = "linux"))]
mod clock_tests {
    use super::*;

    #[test]
    fn stage_statistics_report_thread_work_separately_from_waits() {
        let (_, stats) = measure(FrameStage::Resources, || {
            std::thread::sleep(Duration::from_millis(30));
            let _paint = stage(FrameStage::Primitive);
            let mut value = 1u64;
            for _ in 0..100_000 {
                value = std::hint::black_box(value.wrapping_mul(3));
            }
        });
        let report = stats.to_string();
        let times = |stage: &str| {
            report.lines().find(|line| line.starts_with(stage)).unwrap().split('\t')
                .skip(1).map(|cell| cell.parse::<f64>().unwrap()).collect::<Vec<_>>()
        };
        let wait = times("Resources");
        assert_eq!(wait.len(), 2, "{report}");
        assert!(wait[0] - wait[1] >= 20., "{report}");
        assert!(times("Primitive")[1] > 0., "{report}");
    }
}
