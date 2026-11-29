use std::cell::RefCell;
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
}

const STAGES: [FrameStage; 11] = [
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
];

#[derive(Default, Clone, Debug)]
pub struct FrameStats {
    times: [Duration; STAGES.len()],
    cpu_times: [Duration; STAGES.len()],
    pub source_rasters: u64,
    pub source_hits: u64,
    pub cache_bytes: usize,
    pub cached_layers: usize,
    pub damage_pixels: u64,
    pub replay_pixels: u64,
    pub copied_previous_pixels: u64,
    pub unanchored_damage_pixels: u64,
    pub anchor_full_paints: u64,
    pub group_pixels: u64,
}

impl FrameStats {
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
        self.source_rasters += frame.source_rasters;
        self.source_hits += frame.source_hits;
        self.damage_pixels += frame.damage_pixels;
        self.replay_pixels += frame.replay_pixels;
        self.copied_previous_pixels += frame.copied_previous_pixels;
        self.unanchored_damage_pixels += frame.unanchored_damage_pixels;
        self.anchor_full_paints += frame.anchor_full_paints;
        self.group_pixels += frame.group_pixels;
        self.cache_bytes = self.cache_bytes.max(frame.cache_bytes);
        self.cached_layers = self.cached_layers.max(frame.cached_layers);
        for stage in STAGES {
            self.record(stage, frame.elapsed(stage));
            self.cpu_times[stage as usize] += frame.thread_cpu(stage);
        }
    }

    pub fn mean_frame_times(&self, frames: u64) -> impl fmt::Display + '_ {
        fmt::from_fn(move |f| self.write_times(f, "ms/frame", frames.max(1)))
    }

    fn write_times(&self, f: &mut fmt::Formatter<'_>, unit: &str, count: u64) -> fmt::Result {
        write!(f, "stage\t{unit}")?;
        #[cfg(target_os = "linux")]
        write!(f, "\tthread CPU {unit}")?;
        writeln!(f)?;
        let milliseconds = |d: Duration| d.as_secs_f64() * 1000.0 / count as f64;
        for (stage, time) in self.rows() {
            if stage == FrameStage::EncoderDrain && time.is_zero() {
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
    pub fn now() -> Self {
        #[cfg(target_os = "linux")]
        let cpu = {
            let mut time = std::mem::MaybeUninit::uninit();
            let result = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, time.as_mut_ptr()) };
            if result == 0 {
                let time = unsafe { time.assume_init() };
                Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
            } else {
                Duration::ZERO
            }
        };
        #[cfg(not(target_os = "linux"))]
        let cpu = Duration::ZERO;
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
    stage: FrameStage,
    since: StageClock,
}

thread_local! {
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

pub(super) fn source_work(hit: bool) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot {
            active.stats.source_rasters += u64::from(!hit);
            active.stats.source_hits += u64::from(hit);
        }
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

pub(super) fn unanchored_damage(pixels: u64) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot { active.stats.unanchored_damage_pixels += pixels; }
    });
}

pub(super) fn group_composite(pixels: u64) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot { active.stats.group_pixels += pixels; }
    });
}

pub(super) fn anchor_full_paint() {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot { active.stats.anchor_full_paints += 1; }
    });
}

pub(super) fn cache_size(group: bool, bytes: usize, entries: usize) {
    RECORDING.with_borrow_mut(|slot| {
        if let Some(active) = slot {
            active.caches[usize::from(group)] = (bytes, entries);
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
        fresh.set_sync_loading_enabled(false);
        fresh.set_document_scoped(self.document_scoped);
        fresh.stopped.clone_from(&self.stopped);
        for key in &self.order {
            if let Some(entry) = self.entries.get(key) {
                let input = match entry {
                    CachedResource::Bytes { bytes, decoded, .. } => CachedResource::Bytes {
                        bytes: bytes.clone(),
                        intrinsic: Default::default(),
                        static_raster: Default::default(),
                        decoded: decoded.clone(),
                    },
                    CachedResource::Missing(at) => CachedResource::Missing(*at),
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
