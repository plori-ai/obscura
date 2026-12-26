use std::future::{poll_fn, Future};
use std::sync::Arc;
use std::time::Instant;
use obscura_js::frame_stats::StageClock;
pub use obscura_js::ops::FrameChange;
use obscura_js::ops::FrameKey;
use obscura_js::recording::{self, FrameReport, Prediction, Recording};

use anyhow::{anyhow, ensure, Context, Result};
use obscura_js::frame_stats::measure;
pub use obscura_js::frame_stats::{FrameStage, FrameStats};

use crate::{CaptureRegion, Page};

#[derive(Clone, Copy, Debug, Default)]
pub struct RenderOptions {
    pub measure: bool,
    pub verify_repaint: bool,
}

pub struct VideoResources<'a> {
    page: &'a mut Page,
}

impl VideoResources<'_> {
    pub fn evaluate_script(&mut self, script: &str) -> Result<serde_json::Value> {
        self.page.evaluate_script(script).map_err(anyhow::Error::msg)
    }

    pub fn seed_image(&mut self, url: String, profile: obscura_js::ImageRequestProfile, bytes: Arc<[u8]>) -> Result<()> {
        let js = self.page.js.as_mut().context("page has no execution context")?;
        js.seed_shared_render_image_resource(url, profile, Some(bytes));
        Ok(())
    }

    pub fn release_image_raster(&mut self, url: &str, profile: obscura_js::ImageRequestProfile, raster: &Arc<obscura_js::Pixmap>) -> Result<()> {
        let js = self.page.js.as_mut().context("page has no execution context")?;
        js.release_render_image_raster(url, profile, raster);
        Ok(())
    }

    pub fn seed_image_raster(&mut self, url: String, profile: obscura_js::ImageRequestProfile, raster: Arc<obscura_js::Pixmap>) -> Result<()> {
        let js = self.page.js.as_mut().context("page has no execution context")?;
        js.seed_render_image_raster(url, profile, raster);
        Ok(())
    }

    /// `checkVisibility()` with opacity and `visibility` checks for the stored element.
    pub async fn is_visible(&mut self, object: &str) -> Result<bool> {
        let js = self.page.js.as_mut().context("page has no execution context")?;
        let result = js.call_function_on_for_cdp(
            "function(){return this.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})}",
            Some(object), &[], true, false,
        ).await.map_err(anyhow::Error::msg)?;
        ensure!(!result.thrown, "{}", result.description);
        Ok(result.value != Some(serde_json::Value::Bool(false)))
    }

    pub async fn set_image_source(&mut self, object: &str, src: Option<&str>) -> Result<()> {
        let js = self.page.js.as_mut().context("page has no execution context")?;
        let result = js.call_function_on_for_cdp(
            "async function(s){if(this.getAttribute('src')!==s){if(s===null)this.removeAttribute('src');else{this.src=s;await this.decode()}}}",
            Some(object), &[serde_json::json!({"value": src})], false, true,
        ).await.map_err(anyhow::Error::msg)?;
        ensure!(!result.thrown, "{}", result.description);
        Ok(())
    }
}

pub struct RenderSession {
    page: Page,
    options: RenderOptions,
    duration: f64,
    fps: f64,
    frames: u64,
    failed: bool,
    layers: obscura_js::VideoLayers,
    buffers: obscura_js::damage::FrameBuffers,
    previous: Option<(Option<FrameKey>, Arc<obscura_js::Pixmap>)>,
    previous_oracle: Option<(Recording, obscura_js::Pixmap, obscura_js::Pixmap)>,
    oracle_storage: Recording,
}

#[derive(Debug)]
pub struct VideoFrame {
    surface: Arc<obscura_js::Pixmap>,
    pub change: FrameChange,
    pub damage: Vec<obscura_js::damage::DamageRect>,
    pub stats: Option<FrameStats>,
    pub oracle: Option<FrameReport>,
}

impl VideoFrame {
    pub fn width(&self) -> u32 {
        self.surface.width()
    }

    pub fn height(&self) -> u32 {
        self.surface.height()
    }

    pub fn stride(&self) -> usize {
        self.width() as usize * 4
    }

    pub fn premultiplied_rgba(&self) -> &[u8] {
        self.surface.data()
    }

    pub fn verify_oracle_delivery(&self) -> Result<()> {
        if let Some(report) = self.oracle {
            if let Some((x, y, actual, expected)) = report.first_delivered_miss {
                anyhow::bail!("fresh repaint differs at ({x}, {y}): {actual:?} versus {expected:?}; {report}");
            }
        }
        Ok(())
    }
}

async fn measure_task<F: Future>(
    stats: &mut Option<FrameStats>,
    stage: FrameStage,
    future: F,
) -> F::Output {
    let Some(stats) = stats else {
        return future.await;
    };
    let start = Instant::now();
    let mut active = std::time::Duration::ZERO;
    let mut future = std::pin::pin!(future);
    let result = poll_fn(|cx| {
        let (poll, turn) = measure(stage, || future.as_mut().poll(cx));
        active += turn
            .rows()
            .map(|(_, duration)| duration)
            .sum::<std::time::Duration>();
        stats.accumulate(&turn);
        poll
    })
    .await;
    stats.record(stage, start.elapsed().saturating_sub(active));
    result
}

impl RenderSession {
    pub async fn new_sequential(page: Page, options: RenderOptions) -> Result<Self> {
        Self::bind(page, options, true).await
    }

    pub async fn new(page: Page, options: RenderOptions) -> Result<Self> {
        Self::bind(page, options, false).await
    }

    async fn bind(mut page: Page, options: RenderOptions, forward_only: bool) -> Result<Self> {
        let js = page.js.as_mut().context("page has no execution context")?;
        let (duration, fps) = js.bind_video_page_with_order(forward_only).await.map_err(anyhow::Error::msg)?;
        let product = duration * fps;
        ensure!(
            product < (1u64 << 53) as f64,
            "frame count exceeds exact timestamp range"
        );
        let last = product.floor() as u64;
        let frames = last + u64::from((last as f64 / fps) < duration);
        let mut layers = obscura_js::VideoLayers::default();
        layers.verify_windows = options.verify_repaint;
        layers.use_recorded_damage(std::env::var_os("OBSCURA_RECORDED_DAMAGE").is_some_and(|value| value == "1"));
        Ok(Self {
            page,
            options,
            duration,
            fps,
            frames,
            failed: false,
            layers,
            buffers: Default::default(),
            previous: None,
            previous_oracle: None,
            oracle_storage: Default::default(),
        })
    }

    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn fps(&self) -> f64 {
        self.fps
    }

    pub fn frame_count(&self) -> u64 {
        self.frames
    }

    pub fn page_mut(&mut self) -> &mut Page {
        self.previous = None;
        self.previous_oracle = None;
        self.layers.reset_recording();
        &mut self.page
    }

    pub async fn frame(&mut self, index: u64) -> Result<VideoFrame> {
        self.frame_after_seek(index, async |_, _| Ok(())).await
    }

    pub async fn frame_after_seek(
        &mut self,
        index: u64,
        update: impl AsyncFnOnce(&mut VideoResources<'_>, f64) -> Result<()>,
    ) -> Result<VideoFrame> {
        self.sample_after_seek(index, update, true).await
    }

    pub async fn frame_report_after_seek(
        &mut self,
        index: u64,
        update: impl AsyncFnOnce(&mut VideoResources<'_>, f64) -> Result<()>,
    ) -> Result<VideoFrame> {
        self.sample_after_seek(index, update, false).await
    }

    async fn sample_after_seek(
        &mut self,
        index: u64,
        update: impl AsyncFnOnce(&mut VideoResources<'_>, f64) -> Result<()>,
        require_delivery_match: bool,
    ) -> Result<VideoFrame> {
        let seconds = index as f64 / self.fps;
        let result = self.capture(index, seconds, update).await.and_then(|frame| {
            if require_delivery_match { frame.verify_oracle_delivery()?; }
            Ok(frame)
        });
        if result.is_ok() { self.failed = false; }
        result.with_context(|| {
            let time = format!("{seconds:.7}");
            format!("frame {index} at {} s", time.trim_end_matches('0').trim_end_matches('.'))
        })
    }

    async fn prepare(
        &mut self, index: u64, seconds: f64,
        update: impl AsyncFnOnce(&mut VideoResources<'_>, f64) -> Result<()>,
    ) -> Result<Option<FrameStats>> {
        ensure!(!self.failed, "render session has already failed");
        self.failed = true;
        ensure!(index < self.frames, "frame is outside the page duration");
        let mut stats = self.options.measure.then(FrameStats::default);
        let js = self
            .page
            .js
            .as_mut()
            .context("page has no execution context")?;
        if self.options.measure { js.measure_video_changes(true); }
        measure_task(&mut stats, FrameStage::Seek, js.seek_video(seconds))
            .await
            .map_err(anyhow::Error::msg)?;
        measure_task(
            &mut stats,
            FrameStage::Resources,
            async {
                update(&mut VideoResources { page: &mut self.page }, seconds).await?;
                self.page.js.as_mut().context("page has no execution context")?
                    .settle_video_images().await.map_err(anyhow::Error::msg)?;
                self.page.prepare_screenshot_resources(30_000).await;
                self.page.js.as_mut().context("page has no execution context")?
                    .present_video_webgl().map_err(anyhow::Error::msg)?;
                ensure!(!self.page.has_pending_render_resources(), "frame resources did not settle before the deadline");
                Ok::<_, anyhow::Error>(())
            },
        )
        .await?;
        ensure!(
            !self.page.has_pending_navigation(),
            "page requested navigation"
        );
        Ok(stats)
    }

    /// Resolve the same seek and page resources as a frame, without rasterizing it.
    /// This is for layout queries that do not use decoded clip pixels.
    pub async fn seek_for_layout(&mut self, index: u64) -> Result<&mut Page> {
        self.prepare(index, index as f64 / self.fps, async |_, _| Ok(())).await?;
        self.failed = false;
        Ok(self.page_mut())
    }

    async fn capture(
        &mut self, index: u64, seconds: f64,
        update: impl AsyncFnOnce(&mut VideoResources<'_>, f64) -> Result<()>,
    ) -> Result<VideoFrame> {
        let mut stats = self.prepare(index, seconds, update).await?;
        let sample_key = || -> Result<_> {
            let js = self.page.js.as_ref().context("page has no execution context")?;
            let (x, y) = self.page.screenshot_scroll_offset();
            let (width, height) = self.page.viewport;
            let region = CaptureRegion::new(x, y, width, height, self.page.device_scale_factor);
            let key = if self.page.frames.is_empty() && !self.page.has_pending_render_resources() {
                js.video_frame_key(region, self.page.capture_surface_color())
            } else {
                None
            };
            Ok((region, key))
        };
        let (region, key) = if let Some(totals) = &mut stats {
            let (result, timing) = measure(FrameStage::LayoutAndCascade, sample_key);
            totals.accumulate(&timing);
            result?
        } else {
            sample_key()?
        };
        let old_key = self.previous.as_ref().and_then(|(old, _)| *old);
        let change = FrameKey::change(old_key, key);
        let mut previous = self.previous.take().map(|(_, surface)| surface);
        let retained = previous.as_ref().filter(|_| change == FrameChange::Nothing).cloned();
        let cacheable = key.is_some();
        if cacheable && change != FrameChange::Nothing {
            previous = previous.and_then(|frame| self.buffers.offer_previous(frame));
        } else if !cacheable {
            self.buffers.forget_replay();
            self.layers.reset_recording();
        }
        let js = self.page.js.as_ref().context("page has no execution context")?;
        let scoped = old_key.zip(key).is_some_and(|(old, new)| old.same_paint_context(new));
        let raster_changes = js.take_video_frame_raster_changes(change, scoped, Some(&self.layers));
        let paint_nodes = raster_changes.as_ref().map(|(changes, _)| changes.iter().map(|(id, _)| *id).collect::<Vec<_>>());
        let fresh = self
            .options
            .verify_repaint
            .then(|| {
                let (fresh, recording) = recording::capture_reusing(
                    || self.page.video_surface(region, true, None),
                    &mut self.oracle_storage, self.previous_oracle.as_ref().map(|old| &old.0),
                );
                fresh.map(|pixels| (pixels, recording))
            })
            .transpose()
            .map_err(|err| anyhow!("fresh repaint failed: {err:?}"))?;
        if let Some(stats) = &mut stats {
            let (command, dropped) = self.page.js.as_ref().map(|js| js.take_video_change_reasons()).unwrap_or_default();
            if change == FrameChange::Layout && cacheable {
                let reason = match old_key.zip(key) {
                    None => Some("no previous frame key".to_owned()),
                    Some((old, new)) => match old.context_difference(new) {
                        Some("unclassified DOM mutation") => Some(format!("unclassified DOM mutation: {}",
                            command.as_deref().unwrap_or("activity outside op_dom_inner"))),
                        Some(reason) => Some(reason.to_owned()),
                        None if paint_nodes.is_none() => Some(format!("node list dropped by the script runtime: {}",
                            dropped.as_deref().unwrap_or("before frame measurement"))),
                        None if paint_nodes.as_ref().is_some_and(Vec::is_empty) => Some("no changed nodes reported".to_owned()),
                        None => None,
                    },
                };
                if let Some(reason) = reason { *stats.unscoped.entry(reason).or_default() += 1; }
            }
        }
        let reused = retained.is_some();
        let paint_frame = || js.with_video_raster_frame(|| {
            self.layers.begin(change, cacheable, paint_nodes.as_deref().filter(|_| scoped));
            if let Some((changes, classified)) = &raster_changes {
                self.layers.set_raster_changes(changes, *classified);
            }
            let mut paint = || obscura_js::frame_stats::trace_video_layers(index, ||
                self.page.video_surface(region, false, cacheable.then_some((&mut self.layers, previous.as_deref(), &mut self.buffers))));
            match retained {
                Some(pixels) => Ok(pixels),
                None => {
                    let result = if let Some(totals) = &mut stats {
                        let (result, raster) = measure(FrameStage::Primitive, paint);
                        totals.accumulate(&raster);
                        result
                    } else { paint() };
                    if let Some(failure) = self.layers.window_failure.take() {
                        return Err(anyhow!(failure));
                    }
                    result.map(Arc::new).map_err(|err| anyhow!("frame missing: {err:?}"))
                }
            }
        });
        let (surface, predicted) = if self.options.verify_repaint {
            recording::predict(paint_frame)
        } else {
            (paint_frame(), Prediction::default())
        };
        let surface = surface?;
        let change = if self.layers.reused_previous_frame() { FrameChange::Nothing } else { change };
        if let Some(stats) = stats.as_mut().filter(|_| change == FrameChange::Nothing) { stats.frames_without_damage += 1; }
        let oracle = if let Some((fresh, recording)) = fresh {
            ensure!(
                fresh.width() == surface.width() && fresh.height() == surface.height(),
                "fresh repaint dimensions differ"
            );
            let old = self.previous_oracle.as_ref();
            let predicted = if reused { Prediction { regions: Some(Vec::new()) } } else { predicted };
            let report = recording::compare(&recording, old.map(|old| &old.0), &predicted,
                &fresh, old.map(|old| &old.1), &surface, old.map(|old| &old.2));
            if let Some((old, ..)) = self.previous_oracle.replace((recording, fresh, (*surface).clone())) {
                self.oracle_storage = old;
            }
            if let Some(stats) = stats.as_mut() { stats.recording.accumulate(&report); }
            Some(report)
        } else { None };
        let damage_start = self.options.measure.then(StageClock::now);
        let damage = if change == FrameChange::Nothing {
            Vec::new()
        } else if cacheable {
            self.buffers.changed_rows(previous.as_deref(), &surface)
        } else {
            obscura_js::damage::changed_rows(previous.as_deref(), &surface)
        };
        if let (Some(stats), Some(start)) = (&mut stats, damage_start) {
            stats.record_since(FrameStage::Composite, &start);
            stats.gradient_eviction_frames = u64::from(stats.gradient_evicted > 0);
            stats.damage_pixels = damage.iter().map(|r| u64::from(r.width()) * u64::from(r.height())).sum();
        }
        self.previous = Some((key, Arc::clone(&surface)));
        if let Some(pixmap) = previous.and_then(|previous| Arc::try_unwrap(previous).ok()) {
            self.buffers.recycle(pixmap);
        } else {
            self.buffers.recycle_previous();
        }
        Ok(VideoFrame { surface, change, damage, stats, oracle })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BrowserContext;
    use std::sync::Arc;

    async fn page(script: &str) -> Page {
        let mut page = Page::new(
            "video-test".into(),
            Arc::new(BrowserContext::new("test".into())),
        );
        page.set_viewport((8.0, 8.0));
        page.navigate(
            "data:text/html,<style>*{margin:0}div{width:8px;height:8px}</style><div id=tile></div>",
        )
        .await
        .unwrap();
        let js = page.js.as_mut().unwrap();
        js.execute_script(
            "contract",
            "window.DUR=1; window.FPS=30; window.READY=Promise.resolve(); window.seek=()=>{};",
        )
        .unwrap();
        js.execute_script("fixture", script).unwrap();
        page
    }

    async fn session(script: &str) -> RenderSession {
        RenderSession::new(
            page(script).await,
            RenderOptions {
                measure: true,
                verify_repaint: true,
            },
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn a_translucent_pseudo_element_composites_over_its_host_in_every_frame() {
        let mut page = page(r#"
            document.body.innerHTML = `<style>#host{position:absolute;left:0;top:0;width:40px;height:30px}
                #host::after{content:"";position:absolute;inset:0;opacity:.2;background:white}</style><div id=host></div>`;
            window.seek = t => document.getElementById('host').style.background = ['black', 'blue', 'black'][Math.round(t * 30)];
        "#).await;
        page.set_viewport((60., 40.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for (index, expected) in [(0, [51, 51, 51]), (1, [51, 51, 255]), (2, [51, 51, 51])] {
            let frame = session.frame(index).await.unwrap();
            let pixel = (15 * 60 + 20) * 4;
            let actual = &frame.premultiplied_rgba()[pixel..pixel + 3];
            assert!(actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 1), "frame {index}: {actual:?}");
        }
    }

    #[tokio::test]
    async fn inline_svg_raster_is_reused_across_full_video_repaints() {
        let mut page = page(r##"
            document.body.innerHTML = `
                <svg width="60" height="60" style="position:absolute;left:0;top:0">
                    <defs><filter id="soft"><feGaussianBlur stdDeviation="2"/></filter></defs>
                    <g filter="url(#soft)"><circle cx="30" cy="30" r="20" fill="#257b91"/></g>
                </svg>
                <aside id="backdrop" style="position:absolute;inset:0;z-index:-1"></aside>`;
            window.seek = t => {
                document.querySelector('aside').style.backgroundColor = t < .05 ? 'pink' : 'linen';
                document.querySelector('circle').setAttribute('fill', t < .1 ? '#257b91' : '#833467');
            };
        "##).await;
        page.set_viewport((120., 90.));
        page.set_device_scale_factor(1.25);
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for (index, rendered, reused) in [(0, 1, 0), (2, 0, 1), (3, 1, 0)] {
            let frame = session.frame(index).await.unwrap();
            let area = u64::from(frame.width()) * u64::from(frame.height());
            let stats = frame.stats.unwrap();
            assert_eq!(stats.replay_pixels, area, "frame {index}");
            assert_eq!(stats.svg_rasters_rendered, rendered, "frame {index}");
            assert_eq!(stats.svg_rasters_reused, reused, "frame {index}");
            assert_eq!(stats.svg_rasters_not_stored, 0, "frame {index}");
        }
    }

    #[tokio::test]
    async fn changing_an_svg_line_repaints_only_its_segment() {
        let mut page = page(r##"
            document.body.innerHTML = `
                <svg width="90" height="75" viewBox="0 0 92 75" style="position:absolute;left:0;top:0">
                    <defs><filter id="soft"><feGaussianBlur stdDeviation="2"/></filter></defs>
                    <rect width="92" height="75" fill="#e7ebef"/>
                    <g filter="url(#soft)"><circle cx="38" cy="31" r="23" fill="#257b91"/></g>
                    <line x1="8" y1="10" x2="12" y2="65" stroke="#873153" stroke-width="3"/>
                </svg>`;
            window.seek = t => document.querySelector('line').setAttribute('x2', 12 + Math.round(30*t)*4);
        "##).await;
        page.set_viewport((100., 90.));
        page.set_device_scale_factor(1.25);
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for index in 0..6 {
            let frame = session.frame(index).await.unwrap();
            let area = u64::from(frame.width()) * u64::from(frame.height());
            let stats = frame.stats.unwrap();
            assert_eq!(stats.replay_pixels, area, "frame {index}");
            assert_eq!(stats.svg_rasters_rendered, if index == 0 { 3 } else { 1 }, "frame {index}");
            assert_eq!(stats.svg_rasters_reused, u64::from(index != 0), "frame {index}");
            assert_eq!(stats.svg_rasters_not_stored, 0, "frame {index}");
        }
    }

    #[tokio::test]
    async fn foreign_subtree_changes_replay_the_owning_svg() {
        for (markup, edit) in [
            (
                r#"<svg><line id="part" x1="4" y1="4" x2="8" y2="28" stroke="red" stroke-width="3"/></svg>"#,
                "part.setAttribute('x2', 8 + step * 5); part.setAttributeNS(null, 'y2', 28 + step)",
            ),
            (
                r#"<svg><text id="part" x="2" y="29">ABC</text></svg>"#,
                "part.firstChild.data = ['ABC', 'DEF', 'GHI', 'JKL'][step]",
            ),
            (
                r#"<svg><text id="part" x="2" y="29">ABC</text></svg>"#,
                "part.textContent = ['ABC', 'DEF', 'GHI', 'JKL'][step]",
            ),
            (
                r##"<svg style="display:none"><defs><rect id="part" width="30" height="30" fill="red"/></defs></svg>
                    <svg><use href="#part"/></svg><svg style="left:80px"><use href="#part"/></svg>"##,
                "part.setAttribute('fill', ['red', 'lime', 'blue', 'orange'][step])",
            ),
            (
                r##"<svg><defs><linearGradient id="gradient"><stop id="part" stop-color="red"/>
                    <stop offset="1" stop-color="blue"/></linearGradient></defs>
                    <rect width="30" height="30" fill="url(#gradient)"/></svg>"##,
                "part.setAttribute('stop-color', ['red', 'lime', 'blue', 'orange'][step])",
            ),
            (
                r#"<svg><foreignObject width="34" height="34"><div id="part"
                    style="width:30px;height:30px;background:red"></div></foreignObject></svg>"#,
                "part.style.background = ['red', 'lime', 'blue', 'orange'][step]",
            ),
        ] {
            let mut page = page(&format!(r#"
                const sheet = document.createElement('style');
                sheet.textContent = 'svg {{position:absolute;top:4px;left:4px;width:40px;height:36px}}';
                document.head.append(sheet);
                document.body.innerHTML = `{markup}
                    <div id="sibling" style="position:absolute;left:151px;top:91px;background:red"></div>`;
                const part = document.getElementById('part');
                window.seek = t => {{
                    const step = Math.round(30 * t);
                    {edit};
                    document.getElementById('sibling').style.background = step % 2 ? 'purple' : 'red';
                }};
            "#)).await;
            page.set_viewport((180., 120.));
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            let first = video.frame(0).await.unwrap();
            let mut previous = first.premultiplied_rgba().to_vec();
            let mut partial = 0;
            let mut repaints = Vec::new();
            for index in 1..4 {
                let frame = video.frame(index).await.unwrap_or_else(|error| panic!("{edit}, frame {index}: {error:#}"));
                assert!(frame.premultiplied_rgba()[..180 * 60 * 4] != previous[..180 * 60 * 4], "{edit}, frame {index}");
                previous.copy_from_slice(frame.premultiplied_rgba());
                let stats = frame.stats.unwrap();
                partial += usize::from(stats.replay_pixels > 0 && stats.replay_pixels < 180 * 120);
                repaints.push((stats.unanchored_damage_pixels, stats.full_repaints));
            }
            assert!(partial > 0, "{edit}: {repaints:?}");
        }
    }

    #[tokio::test]
    async fn replay_includes_visible_svg_overflow() {
        use base64::Engine;
        let fixture = include_str!("../../../render-repros/video-svg-overflow.html");
        let encoded = base64::engine::general_purpose::STANDARD.encode(fixture);
        let mut page = page("").await;
        page.set_viewport((180., 120.));
        page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for (index, first_pixel, second_pixel, area, parsed) in [
            (0, [0, 0, 0, 255], [255; 4], 180 * 120, 1),
            (1, [255, 0, 0, 255], [255; 4], 16 * 16, 0),
            (2, [0, 0, 255, 255], [255; 4], 85 * 40, 1),
            (3, [255; 4], [0, 0, 255, 255], 120 * 40, 1),
        ] {
            let frame = video.frame(index).await.unwrap();
            let pixels = frame.premultiplied_rgba();
            let first = (13 * 180 + 66) * 4;
            let second = (13 * 180 + 98) * 4;
            assert_eq!(&pixels[first..first + 4], &first_pixel, "frame {index}");
            assert_eq!(&pixels[second..second + 4], &second_pixel, "frame {index}");
            let stats = frame.stats.unwrap();
            assert_eq!(stats.replay_pixels, area, "frame {index}");
            assert_eq!(stats.svg_trees_parsed, parsed, "frame {index}");
            if index > 0 {
                assert!(stats.full_repaints.is_empty(), "frame {index}");
                assert_eq!(stats.unanchored_damage_pixels, area, "frame {index}");
            }
        }
    }

    #[tokio::test]
    async fn visible_svg_overflow_in_a_rotated_layer_requires_a_full_repaint() {
        let mut page = page(r#"
            document.body.innerHTML = `<section style="position:absolute;left:27px;top:24px;width:36px;height:36px;
                transform:rotate(14deg)"><svg style="width:36px;height:36px;overflow:visible">
                <rect width="48" height="24" stroke-width="4" stroke="black" fill="red"/></svg></section>`;
            const ink = document.querySelector('rect');
            window.seek = t => ink.setAttribute('fill', t ? 'lime' : 'red');
        "#).await;
        page.set_viewport((180., 120.));
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        video.frame(0).await.unwrap();
        let stats = video.frame(1).await.unwrap().stats.unwrap();
        assert_eq!(stats.full_repaints.get("visible SVG overflow ink unavailable before paint"), Some(&1));
        assert_eq!(stats.replay_pixels, 180 * 120);
    }

    async fn large_style_scope_page(count: usize) -> Page {
        let seek = r#"
            document.body.innerHTML = '<section style="position:absolute;left:20px;top:20px"></section>';
            const cluster = document.querySelector('section');
            const dots = Array.from({length: count}, (_, i) => {
                const dot = document.createElement('div');
                dot.style.cssText = `position:absolute;left:${(i % 30) * 3}px;top:${Math.floor(i / 30) * 3}px;
                    width:2px;height:2px;background:seagreen`;
                cluster.append(dot);
                return dot;
            });
            window.seek = time => {
                const step = Math.round(time * 30);
                for (const dot of dots) {
                    dot.style.transform = `translateX(${step % 3}px)`;
                    dot.style.opacity = String(0.5 + (step % 5) / 10);
                }
            };
        "#;
        let mut page = page(&format!("const count = {count};\n{seek}")).await;
        page.set_viewport((380., 200.));
        page
    }

    #[tokio::test]
    async fn large_style_scope_keeps_composite_changes_scoped() {
        let page = large_style_scope_page(300).await;
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        video.frame(0).await.unwrap();
        for index in 1..6 {
            let frame = video.frame(index).await.unwrap();
            let stats = frame.stats.unwrap();
            assert!(stats.unscoped.is_empty(), "frame {index}: {:?}", stats.unscoped);
            assert!(!stats.full_repaints.contains_key("unscoped layout change"), "frame {index}: {:?}", stats.full_repaints);
            let partial = stats.replay_pixels > 0 && stats.replay_pixels < 380 * 200;
            assert!(frame.change == FrameChange::Composite || partial,
                "frame {index}: {:?}, {:?}", frame.change, stats.full_repaints);
        }
    }

    #[tokio::test]
    async fn large_style_scope_over_budget_repaints_the_full_frame() {
        let page = large_style_scope_page(600).await;
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        video.frame(0).await.unwrap();
        for index in 1..6 {
            let frame = video.frame(index).await.unwrap();
            let stats = frame.stats.unwrap();
            assert_eq!(stats.probe_declines.get("more than 512 dirty nodes (604)"), Some(&1),
                "frame {index}: {:?}", stats.probe_declines);
            assert_eq!(stats.full_repaints.get("unscoped layout change"), Some(&1));
            assert_eq!(stats.replay_pixels, 380 * 200);
        }
    }

    async fn read_only_dom_page(change: &str) -> RenderSession {
        let mut page = page(&format!(r#"
            document.body.innerHTML = `<div id="dot" style="position:absolute;left:10px;top:10px;width:12px;height:12px;background:red"></div>
                <x-field></x-field><p style="position:absolute;left:100px;top:60px;margin:0">Fixed</p>`;
            const dot = document.getElementById('dot');
            new MutationObserver(() => {{}}).observe(document.body, {{subtree: true, attributes: true}});
            window.seek = t => {{
                const step = Math.round(t * 30);
                const walker = document.createTreeWalker(document.body);
                while (walker.nextNode()) {{}}
                dot.style.left = `${{10 + step * 4}}px`;
                if (step === 2) {{ {change}; }}
            }};
        "#)).await;
        page.set_viewport((180., 120.));
        RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap()
    }

    #[tokio::test]
    async fn read_only_dom_calls_keep_video_damage_scoped() {
        let mut video = read_only_dom_page("dot.contains(dot)").await;
        video.frame(0).await.unwrap();
        for index in 1..4 {
            let stats = video.frame(index).await.unwrap().stats.unwrap();
            assert!(stats.unscoped.is_empty(), "frame {index}: {:?}", stats.unscoped);
            assert!(stats.replay_pixels > 0 && stats.replay_pixels < 180 * 120, "frame {index}: {}", stats.replay_pixels);
        }
    }

    #[tokio::test]
    async fn an_unreported_live_dom_change_drops_the_video_node_list() {
        let mut video = read_only_dom_page("customElements.define('x-field', class extends HTMLElement { static formAssociated = true; })").await;
        video.frame(0).await.unwrap();
        for index in 1..4 {
            let stats = video.frame(index).await.unwrap().stats.unwrap();
            let dropped = stats.unscoped.contains_key("node list dropped by the script runtime: op_dom_inner set_form_associated");
            assert_eq!(dropped, index == 2, "frame {index}: {:?}", stats.unscoped);
        }
    }

    #[tokio::test]
    async fn replacing_subtree_contents_keeps_video_damage_scoped() {
        for (initial, edit) in [
            ("AB", "part.innerHTML = words[step]"),
            ("<span>AB</span>", "part.textContent = words[step]"),
            ("<span>AB</span>", "part.replaceChildren(words[step][0], words[step][1])"),
            ("<span>AB</span>", r#"part.replaceChildren(...Array.from(words[step], (letter, index) => {
                const child = index === 0 ? document.createElement("span")
                    : document.createElementNS("http://www.w3.org/1999/xhtml", "test:span");
                child.textContent = letter;
                return child;
            }))"#),
        ] {
            let mut page = page(&format!(r#"
                document.body.innerHTML = `
                    <aside style="position:absolute;left:4px;top:4px;background:#ffe">
                        <p id="part" style="position:absolute;left:20px;top:10px;width:48px;height:24px;font:16px monospace">
                            {initial}
                        </p>
                        <span style="position:absolute;left:80px;top:10px">Fixed</span>
                    </aside>
                    <div id="sibling" style="position:absolute;left:155px;top:90px;width:16px;height:16px;background:red"></div>`;
                const part = document.getElementById('part');
                const sibling = document.getElementById('sibling');
                const words = ['AB', 'CD', 'EF', 'GH'];
                window.seek = t => {{
                    const step = Math.round(t * 30);
                    if (step) {{ {edit}; }}
                    sibling.style.background = step % 2 ? 'purple' : 'red';
                }};
            "#)).await;
            page.set_viewport((180., 120.));
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            let first = video.frame(0).await.unwrap();
            let mut previous = first.premultiplied_rgba().to_vec();
            for index in 1..4 {
                let frame = video.frame(index).await.unwrap_or_else(|error| panic!("{edit}, frame {index}: {error:#}"));
                assert!(frame.premultiplied_rgba()[..180 * 55 * 4] != previous[..180 * 55 * 4], "{edit}, frame {index}");
                previous.copy_from_slice(frame.premultiplied_rgba());
                let stats = frame.stats.unwrap();
                assert!(stats.unscoped.is_empty(), "{edit}, frame {index}: {:?}", stats.unscoped);
            }
        }
    }

    #[tokio::test]
    async fn a_new_session_can_rewind_a_previously_sequential_page() {
        let page = page("window.seek=t=>tile.style.opacity=String(t)").await;
        let mut forward = RenderSession::new_sequential(page, RenderOptions::default()).await.unwrap();
        forward.frame(8).await.unwrap();
        let mut editor = RenderSession::new(forward.page, RenderOptions::default()).await.unwrap();
        let first = editor.frame(1).await.unwrap();
        editor.frame(8).await.unwrap();
        assert_eq!(editor.frame(1).await.unwrap().premultiplied_rgba(), first.premultiplied_rgba());
    }

    #[tokio::test]
    async fn sequential_video_releases_finished_transitions_before_capturing_the_next() {
        let mut page = page(r#"
            document.documentElement.style.background = 'navy';
            document.querySelector('#tile').style.viewTransitionName = 'label';
            const sheet = document.createElement('style');
            sheet.textContent = '::view-transition-group(*) { animation-duration: 0.12s }';
            document.head.append(sheet);
            window.DUR = 2;
            let started = 0;
            window.seek = async t => {
                if ([2, 20, 40].includes(Math.round(t * 30))) {
                    const colors = ['red', 'green', 'blue'];
                    const transition = document.startViewTransition(() => {
                        document.documentElement.style.background = colors[started];
                        document.querySelector('#tile').textContent = String(++started);
                    });
                    await transition.ready;
                }
            };
        "#).await;
        page.set_viewport((1920., 1080.));
        let mut video = RenderSession::new_sequential(page, RenderOptions::default()).await.unwrap();
        for i in 0..60 {
            let frame = video.frame(i).await.unwrap();
            if i == 59 {
                assert_eq!(frame.premultiplied_rgba().chunks_exact(4).last().unwrap(), &[0, 0, 255, 255]);
            }
        }
        let error = video.frame(40).await.err().unwrap();
        assert!(format!("{error:#}").contains("cannot rewind a forward-only video clock"));
    }

    #[tokio::test]
    async fn retained_transform_reads_the_new_opacity_and_text_after_a_source_hit() {
        let mut page = page(r#"
            const tile = document.getElementById('tile');
            tile.textContent = 'AB';
            tile.style.cssText = 'background:navy;color:white;font:14px sans-serif;width:42px;height:24px;position:absolute;top:10px;left:9px';
            window.seek = t => {
                const i = Math.round(30*t);
                tile.style.transform = 'rotate('+(2+i%3)+'deg)';
                tile.style.opacity = i < 7 ? .8 : .4;
                if (i === 11) tile.textContent = 'CD';
            };
        "#).await;
        page.set_viewport((96.,64.));
        let mut session = RenderSession::new(page, RenderOptions { measure:true, verify_repaint:true }).await.unwrap();
        let mut hits = 0;
        for i in 0..15 {
            let frame = session.frame(i).await.unwrap();
            hits += frame.stats.unwrap().source_hits;
        }
        assert!(hits > 0);
    }

    #[tokio::test]
    async fn retained_projection_preserves_single_fill_opacity_rounding() {
        let mut page = page(r#"
            tile.style.cssText = 'background:rgba(19,35,67,.53);width:42px;height:24px;position:absolute;top:10px;left:9px;transform:rotate(3deg)';
            window.seek = t => {
                const i = Math.round(t * 30);
                tile.style.opacity = [.5, .87, .76][i % 3];
            };
        "#).await;
        page.set_viewport((96., 64.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut retained = 0;
        for i in 0..12 {
            let frame = session.frame(i).await.unwrap();
            retained += frame.stats.unwrap().retained_groups;
        }
        assert!(retained > 0);
    }

    #[tokio::test]
    async fn moving_along_a_path_updates_the_pixels_inside_a_retained_group() {
        let mut page = page(r#"
            tile.style.cssText='position:absolute;left:18px;top:12px;width:72px;height:40px;background:navy';
            const child = document.createElement('div');
            child.style.cssText='position:absolute;width:8px;height:8px;background:orange;offset-path:path("M 8 18 H 58");offset-anchor:0 0';
            tile.appendChild(child);
            window.seek=t=>{
                const frame = Math.round(30*t);
                tile.style.transform='rotate('+(3+frame%2)+'deg)';
                child.style.offsetDistance=frame<8?'0%':'100%';
            };
        "#).await;
        page.set_viewport((112., 72.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut hits = 0;
        let mut before = Vec::new();
        for i in 0..12 {
            let frame = session.frame(i).await.unwrap();
            if i == 7 { before.extend_from_slice(frame.premultiplied_rgba()); }
            if i == 9 { assert_ne!(frame.premultiplied_rgba(), before); }
            hits += frame.stats.unwrap().source_hits;
        }
        assert!(hits > 0);
    }

    #[tokio::test]
    async fn frame_changes_include_cascade_dependencies_and_group_boundaries() {
        for (sheet, before, after, expected) in [
            ("", "transform:none", "transform:translateX(0)", FrameChange::Layout),
            ("", "opacity:.8", "opacity:1", FrameChange::Layout),
            ("#tile[style*='red'] + aside{width:2px}", "color:tan", "color:red", FrameChange::Layout),
            ("body:has(#tile[style*='red']) aside{width:2px}", "color:tan", "color:red", FrameChange::Layout),
            ("", "filter:blur(1px)", "filter:blur(2px)", FrameChange::Composite),
            ("", "transform:translateX(1px)", "transform:translateX(2px)", FrameChange::Composite),
            ("", "opacity:.6", "opacity:.8", FrameChange::Composite),
            ("", "background-color:tan", "background-color:red", FrameChange::Paint),
        ] {
            let script = format!(r#"const tile=document.getElementById('tile'), sheet=document.createElement('style');
                sheet.textContent="{sheet}"; document.head.appendChild(sheet);
                tile.after(document.createElement('aside'));
                const fixed=document.createElement('b');fixed.style.position='fixed';tile.appendChild(fixed);
                window.seek=t=>{{tile.setAttribute('style',t===0?'{before}':'{after}');tile.getBoundingClientRect()}}"#);
            let mut session = session(&script).await;
            assert_eq!(session.frame(0).await.unwrap().change, FrameChange::Layout);
            assert_eq!(session.frame(1).await.unwrap().change, expected, "{sheet} {before} to {after}");
            assert_eq!(session.frame(2).await.unwrap().change, FrameChange::Nothing);
        }
    }

    #[tokio::test]
    async fn moving_web_animation_reuses_its_local_source() {
        let mut page = page(r#"
            tile.style.cssText = 'position:absolute;left:18px;top:10px;width:30px;height:20px;background:navy';
            tile.animate({transform:['rotate(5deg)','rotate(35deg)']}, {duration:1000,fill:'both'});
        "#).await;
        page.set_viewport((72., 48.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut hits = 0;
        for i in 0..24 {
            let frame = session.frame(i).await.unwrap();
            assert_ne!(frame.change, FrameChange::Nothing);
            hits += frame.stats.unwrap().source_hits;
        }
        assert!(hits > 0);
    }

    #[tokio::test]
    async fn painting_a_sibling_preserves_the_unchanged_transformed_source() {
        let mut page = page(r#"
            tile.style.cssText='position:absolute;width:24px;height:12px;background:navy;transform:rotate(5deg)';
            const sibling=document.createElement('aside');
            sibling.style.cssText='position:absolute;top:24px;width:10px;height:10px;background:blue';
            document.body.appendChild(sibling);
            window.seek=t=>{
                const frame=Math.round(t*30);
                sibling.style.backgroundColor=frame%2?'red':'blue';
                if(frame===5) tile.style.backgroundColor='orange';
            };
        "#).await;
        page.set_viewport((48., 48.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut hits = 0;
        for i in 0..10 {
            let frame = session.frame(i).await.unwrap();
            if frame.change == FrameChange::Paint { hits += frame.stats.unwrap().source_hits; }
        }
        assert!(hits > 0);
    }

    #[tokio::test]
    async fn reflow_of_a_sibling_keeps_an_independently_sized_gradient() {
        let mut page = page(r#"
            tile.style.cssText='position:absolute;left:4px;top:4px;width:16px;height:16px;background:linear-gradient(red,blue);transform:rotate(12deg)';
            const sibling=document.createElement('div'); document.body.appendChild(sibling);
            sibling.style.cssText='position:absolute;top:32px;height:2px;background:green';
            window.seek=t=>{
                const n=Math.round(t*30);
                sibling.style.width=(5+n)+'px';
                if(n===5) tile.style.width='22px';
            };
        "#).await;
        page.set_viewport((48., 48.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut hits = 0;
        for i in 0..10 {
            let frame = session.frame(i).await.unwrap();
            if frame.change == FrameChange::Layout { hits += frame.stats.unwrap().source_hits; }
        }
        assert!(hits > 0);
    }

    #[tokio::test]
    async fn distant_rounded_boxes_replay_only_their_separate_paint_bounds() {
        let mut page = page(r#"
            tile.style.cssText='position:absolute;left:3px;top:3px;width:8px;height:8px;border-radius:2px';
            const other=tile.cloneNode(false);other.id='other';other.style.left='110px';document.body.appendChild(other);
            window.seek=t=>{tile.style.backgroundColor=t?'red':'navy';other.style.backgroundColor=t?'orange':'gray'};
        "#).await;
        page.set_viewport((128., 64.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        session.frame(0).await.unwrap();
        let frame = session.frame(1).await.unwrap();
        assert_eq!(frame.change, FrameChange::Paint);
        assert!((128..512).contains(&frame.stats.unwrap().replay_pixels));
    }

    #[tokio::test]
    async fn a_released_frame_accepts_local_updates_and_held_frames_keep_their_pixels() {
        for (width, height) in [(217, 137), (309, 191)] {
            let mut page = page(r#"
                document.body.style.cssText='margin:0;background:navy';
                tile.style.cssText='position:absolute;left:17px;top:24px;width:19px;height:15px;background:orange';
                const label=document.createElement('p');
                label.textContent='Stationary type';
                label.style.cssText='position:absolute;left:12px;top:37px;font:16px sans-serif;color:white';
                document.body.append(label);
                window.seek=t=>tile.style.transform='translate('+((Math.round(t*30)%4)*13.25+.5)+'px,1.25px)';
            "#).await;
            page.set_viewport((width as f32, height as f32));
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            let snapshot = |frame: &VideoFrame| {
                let mut pixels = obscura_js::Pixmap::new(width, height).unwrap();
                pixels.data_mut().copy_from_slice(frame.premultiplied_rgba());
                pixels
            };
            let first = video.frame(0).await.unwrap();
            let mut before = snapshot(&first);
            let mut held = Some(first);
            for index in 1..9 {
                let frame = video.frame(index).await.unwrap();
                let after = snapshot(&frame);
                assert_eq!(frame.damage, obscura_js::damage::changed_rows(Some(&before), &after));
                let stats = frame.stats.as_ref().unwrap();
                assert!(stats.replay_pixels > 0 && stats.replay_pixels < u64::from(width) * u64::from(height));
                if let Some(saved) = held.take() {
                    assert_eq!(saved.premultiplied_rgba(), before.data());
                    assert!(stats.copied_previous_pixels > 0);
                } else {
                    assert_eq!(stats.copied_previous_pixels, 0);
                }
                before = after;
                if index % 3 == 0 { held = Some(frame); }
            }
        }
    }

    #[tokio::test]
    async fn appearing_and_disappearing_boxes_replay_their_visible_extents() {
        let mut page = page(r#"
            tile.style.cssText='position:absolute;left:-8px;top:13px;width:25px;height:36px;background:#963;border-radius:25%';
            const other=document.createElement('div');
            other.style.cssText='position:absolute;top:69px;left:111px;width:31px;height:28px;background:#3a9';
            document.body.append(other);
            window.seek=t=>{
                const i=Math.round(t*30);
                tile.style.opacity=i%3===0?0:.7;
                other.style.opacity=i%2===0?1:0;
            };
        "#).await;
        page.set_viewport((227., 131.));
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        video.frame(0).await.unwrap();
        for i in 1..8 {
            let frame = video.frame(i).await.unwrap();
            let area = frame.stats.unwrap().replay_pixels;
            assert!(area > 0 && area < 227 * 131, "replayed {area} pixels");
        }
    }

    #[tokio::test]
    async fn a_moving_label_replays_the_old_and_new_glyph_ink() {
        for (width, height) in [(259., 175.), (359., 201.)] {
            let mut page = page(r#"
                document.body.style.cssText='margin:0;background:#173344';
                tile.style.cssText='position:absolute;left:-18.25px;top:34.75px;width:8px;height:7px;white-space:nowrap;font:italic 19px serif;opacity:.7';
                tile.textContent='flying';
                window.seek=t=>{
                    const i=Math.round(t*30);
                    const step=Math.min(9,i);
                    tile.style.transform='translate('+step*3.75+'px,'+(step%4)*1.25+'px)';
                    tile.style.opacity=String(.4+(i%5)/10);
                };
            "#).await;
            page.set_viewport((width, height));
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            video.frame(0).await.unwrap();
            for index in 1..15 {
                let frame = video.frame(index).await.unwrap();
                let area = frame.stats.unwrap().replay_pixels;
                assert!(area > 0 && area < (width * height) as u64, "replayed {area} pixels");
            }
        }
    }

    const RETAINED_GROUP_SETUP: &str = r#"
        document.body.style.cssText='margin:0;background:#203044';
        tile.remove();
        function box(parent, css) {
            const item=document.createElement('div');
            item.style.cssText='position:absolute;'+css;
            parent.append(item);
            return item;
        }
        function sheet(css) {
            const rule=document.createElement('style');
            rule.textContent=css;
            document.head.append(rule);
            return rule;
        }
    "#;

    async fn retained_group_session(script: &str) -> RenderSession {
        let mut page = page(&format!("{RETAINED_GROUP_SETUP}\n{script}")).await;
        page.set_viewport((240., 144.));
        RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap()
    }

    #[tokio::test]
    async fn isolated_group_between_two_damaged_boxes_is_not_painted() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:90px;top:42px;width:18px;height:16px;filter:blur(1.5px)');
            box(group,'left:-3.5px;top:-1px;width:14px;height:10px;background:coral');
            const left=box(document.body,'left:8px;top:42px;width:12px;height:16px;background:gold');
            const right=box(document.body,'left:205px;top:42px;width:12px;height:16px;background:teal');
            window.seek=t=>{
                const i=Math.round(t*30);
                left.style.left=(8+i)+'px';
                right.style.left=(205-i)+'px';
            };
        "#).await;
        let first = video.frame(0).await.unwrap().stats.unwrap();
        assert_eq!(first.allocated_groups, 1);
        for index in 1..5 {
            let stats = video.frame(index).await.unwrap().stats.unwrap();
            assert!(stats.replay_pixels > 0 && stats.replay_pixels < 240 * 144);
            assert_eq!(stats.skipped_groups, 1);
        }
    }

    #[tokio::test]
    async fn inner_blur_reaching_past_its_outer_group_stays_inside_the_outer_ink_window() {
        // The inner blur spreads its overflowing child 3 x 8 px, much farther than the
        // outer group's own blur reach; the outer group's ink window must still hold it.
        let mut video = retained_group_session(r#"
            const outer=box(document.body,'left:100px;top:50px;width:10px;height:10px;filter:blur(.5px)');
            const inner=box(outer,'left:2px;top:2px;width:6px;height:6px;filter:blur(8px)');
            box(inner,'left:30px;top:-10px;width:20px;height:30px;background:white');
            const mover=box(document.body,'left:8px;top:120px;width:12px;height:12px;background:gold');
            window.seek=t=>{ mover.style.left=(8+Math.round(t*30))+'px'; };
        "#).await;
        let mut checked = 0;
        for index in 0..4 {
            checked += video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap().group_windows_checked;
        }
        assert!(checked > 0, "the outer group's ink window was never used");
    }

    #[tokio::test]
    async fn inline_group_text_and_its_shadow_stay_inside_the_ink_window() {
        // The span's glyphs belong to its paragraph's line boxes, and their shadow reaches past them.
        let mut video = retained_group_session(r#"
            const p=box(document.body,'left:20px;top:30px;width:150px;font:16px sans-serif;color:white');
            p.innerHTML='Some <span style="opacity:.7;text-shadow:3px 4px 5px red">shadowed words</span> here';
            const mover=box(document.body,'left:8px;top:120px;width:12px;height:12px;background:gold');
            window.seek=t=>{ mover.style.left=(8+Math.round(t*30))+'px'; };
        "#).await;
        let mut checked = 0;
        for index in 0..4 {
            checked += video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap().group_windows_checked;
        }
        assert!(checked > 0, "the span's ink window was never used");
    }

    #[tokio::test]
    async fn generated_text_and_its_shadow_stay_inside_the_ink_window() {
        // An in-flow inline-block ::before with text on a host without text of its own, and an
        // absolutely positioned ::after whose text shadow lands far below it; both hosts are
        // opacity groups.
        let mut video = retained_group_session(r#"
            sheet('.chip::before{content:"12 long tag";display:inline-block;padding:1px 3px;border:1px solid #9cf;background:#456}'
                + '.far::after{content:"far";position:absolute;left:2px;top:0;width:30px;height:16px;text-shadow:0 70px 0 red}');
            const chip=document.createElement('p');
            chip.className='chip';
            chip.textContent='';
            chip.style.cssText='position:absolute;left:30px;top:20px;width:90px;height:15px;margin:0;font:13px sans-serif;color:#eee;text-shadow:0 3px 6px rgba(0,0,0,.8);opacity:.8';
            document.body.append(chip);
            const far=box(document.body,'left:150px;top:10px;width:40px;height:16px;font:13px sans-serif;color:#eee;opacity:.8');
            far.className='far';
            const mover=box(document.body,'left:8px;top:120px;width:12px;height:12px;background:gold');
            window.seek=t=>{ mover.style.left=(8+Math.round(t*30))+'px'; };
        "#).await;
        let mut checked = 0;
        for index in 0..4 {
            checked += video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap().group_windows_checked;
        }
        assert!(checked >= 2, "the hosts' ink windows were not used ({checked} checks)");
    }

    #[tokio::test]
    async fn static_masked_and_generated_groups_keep_their_pixels_while_a_sibling_moves() {
        use base64::Engine;
        let fixture = include_str!("../../../render-repros/video-static-masked-groups.html");
        let encoded = base64::engine::general_purpose::STANDARD.encode(fixture);
        let mut page = page("").await;
        page.set_viewport((240., 144.));
        page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for index in 0..12 {
            let stats = video.frame(index).await.unwrap().stats.unwrap();
            if index == 0 {
                assert_eq!(stats.allocated_groups, 2);
            } else {
                assert_eq!(stats.allocated_groups, 0, "frame {index}");
                // A static group outside every damaged rectangle is skipped instead of drawn.
                assert_eq!(stats.retained_groups + stats.skipped_groups, 2, "frame {index}");
            }
        }
    }

    #[tokio::test]
    async fn an_opaque_transformed_group_rebuilds_when_it_starts_to_fade() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:11px;top:9px;width:49px;height:27px;transform:rotate(4deg);background:#789');
            box(group,'left:3px;top:4px;width:32px;height:13px;background:#c56');
            window.seek=t=>{group.style.opacity=[1,.61,.72,1,.36][Math.round(t*30)]};
        "#).await;
        for index in 0..5 {
            let stats = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap();
            if index == 1 { assert!(stats.allocated_groups > 0); }
        }
    }

    #[tokio::test]
    async fn a_composited_rotated_group_entering_the_frame_keeps_its_raster() {
        for start in [20.3, -70.3] {
            let mut video = retained_group_session(&format!(r#"
                const group=box(document.body,'left:0;top:30px;width:90px;height:60px;background:#789;box-shadow:0 4px 8px rgba(0,0,0,.4)');
                group.textContent='Crossing';
                group.style.font='20px sans-serif';
                window.seek=t=>{{group.style.transform=`translate3d(${{{start}+Math.round(t*30)*9.1}}px,0,0) rotate(-2.5deg) scale(1.07)`}};
            "#)).await;
            let mut allocated = Vec::new();
            for index in 0..10 {
                allocated.push(video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap().allocated_groups);
            }
            assert!(allocated[2..].iter().all(|&count| count == 0), "start {start}: {allocated:?}");
        }
    }

    #[tokio::test]
    async fn changing_point_filters_reuses_the_filtered_source() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:10px;top:7px;width:43px;height:28px;transform:rotate(5deg);background:#c66');
            box(group,'left:8px;top:3px;width:13px;height:18px;background:#473');
            window.seek=t=>{
                const index=Math.round(t*30);
                group.style.filter=['none','invert(1)','brightness(.6)','none','invert(.7)'][index];
                group.style.opacity=[1,.6,.8,.4,1][index];
            };
        "#).await;
        for index in 0..5 {
            let stats = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap();
            if index == 1 { assert!(stats.allocated_groups > 0); }
            if index == 2 {
                assert_eq!(stats.allocated_groups, 0);
                assert!(stats.retained_groups > 0);
            }
        }
    }

    #[tokio::test]
    async fn translated_gradients_repaint_with_the_destination_dither_phase() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:11px;top:9px;width:23px;height:36px;background:linear-gradient(transparent,#a7b);border-radius:3px;opacity:.61');
            window.seek=t=>{
                const turn = Math.round(t*30) % 3 === 1 ? ' rotate(90deg)' : '';
                group.style.transform='translate('+(t*43+.25)+'px,'+(t*132+.75)+'px)'+turn;
            };
        "#).await;
        for index in 0..8 {
            let stats = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap();
            if index == 1 { assert_eq!(stats.retained_groups, 0); }
        }
    }

    #[tokio::test]
    async fn a_filtered_gradient_repaints_when_translation_changes_its_dither_phase() {
        use base64::Engine;
        let fixture = include_str!("../../../render-repros/video-filtered-gradient-translation.html");
        let mut page = page("").await;
        page.set_viewport((211., 137.));
        let encoded = base64::engine::general_purpose::STANDARD.encode(fixture);
        page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
        let mut video = RenderSession::new(page, RenderOptions { measure: false, verify_repaint: true }).await.unwrap();
        for index in 0..6 { video.frame(index).await.unwrap(); }
    }

    #[tokio::test]
    async fn will_change_text_keeps_its_raster_when_the_draw_scale_decreases() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:12px;top:11px;width:54px;height:20px;font:12px sans-serif;transform-origin:0 0;opacity:.8;will-change:transform');
            group.textContent='Scaled text';
            const scales=[1.5,2,1.25,1.75,3,2,1.25,1.75,1.5];
            window.seek=t=>{
                const index=Math.round(t*30);
                group.style.transform='scale('+scales[index]+')';
                if(index===6) group.textContent='Changed text';
            };
        "#).await;
        for index in 0..9 {
            let stats = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap();
            if matches!(index, 0 | 6) {
                assert!(stats.allocated_groups > 0, "frame {index}");
            } else {
                assert_eq!(stats.allocated_groups, 0, "frame {index}");
                assert!(stats.retained_groups > 0, "frame {index}");
            }
        }
    }

    fn edge_energy(frame: &VideoFrame) -> (u64, u64) {
        let (width, height, data) = (frame.width() as usize, frame.height() as usize, frame.premultiplied_rgba());
        let luma = |x: usize, y: usize| {
            let pixel = &data[(y * width + x) * 4..];
            (u64::from(pixel[0]) * 2126 + u64::from(pixel[1]) * 7152 + u64::from(pixel[2]) * 722) / 10000
        };
        let (mut horizontal, mut vertical) = (0, 0);
        for y in 0..height {
            for x in 0..width {
                if x + 1 < width { horizontal += luma(x + 1, y).abs_diff(luma(x, y)); }
                if y + 1 < height { vertical += luma(x, y + 1).abs_diff(luma(x, y)); }
            }
        }
        (horizontal, vertical)
    }

    async fn sequential_and_fresh_frame(script: &str, index: u64) -> (VideoFrame, VideoFrame) {
        let mut video = retained_group_session(script).await;
        for earlier in 0..index {
            video.frame(earlier).await.unwrap_or_else(|e| panic!("frame {earlier}: {e:#}"));
        }
        let sequential = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}"));
        let fresh = retained_group_session(script).await.frame(index).await
            .unwrap_or_else(|e| panic!("fresh frame {index}: {e:#}"));
        (sequential, fresh)
    }

    fn raster_difference(case: &str, sequential: &VideoFrame, fresh: &VideoFrame) -> Option<String> {
        let changed = sequential.premultiplied_rgba().chunks(4).zip(fresh.premultiplied_rgba().chunks(4))
            .filter(|(a, b)| a != b).count();
        (changed > 0).then(|| format!("{case:?}: {changed} pixels differ; edge energy (x, y) sequential {:?}, fresh {:?}",
            edge_energy(sequential), edge_energy(fresh)))
    }

    #[tokio::test]
    async fn text_in_a_scaled_layer_is_rastered_at_its_current_scale() {
        let mut differences = Vec::new();
        for effect in ["", "opacity:.8"] {
            let (sequential, fresh) = sequential_and_fresh_frame(&format!(r#"
                const group=box(document.body,'left:12px;top:11px;width:90px;height:20px;font:12px sans-serif;color:#fff;transform-origin:0 0;{effect}');
                group.textContent='Scaled text';
                const poses=[[2,0,0],[1.25,3.3,2.6],[1.5,5.7,4.1]];
                window.seek=t=>{{const [s,x,y]=poses[Math.round(t*30)];group.style.transform='translate('+x+'px,'+y+'px) scale('+s+')'}};
            "#), 1).await;
            differences.extend(raster_difference(effect, &sequential, &fresh));
        }
        assert!(differences.is_empty(), "{differences:#?}");
    }

    #[tokio::test]
    async fn text_in_a_layer_moved_by_a_fraction_of_a_pixel_stays_aligned() {
        let mut differences = Vec::new();
        for effect in ["", "opacity:.8"] {
            let (sequential, fresh) = sequential_and_fresh_frame(&format!(r#"
                const group=box(document.body,'left:12px;top:11px;width:90px;height:20px;font:12px sans-serif;color:#fff;{effect}');
                group.textContent='Moving text';
                window.seek=t=>{{const i=Math.round(t*30);group.style.transform='translate('+(i*7.3+.2)+'px,'+(i*3.45+.1)+'px)'}};
            "#), 2).await;
            differences.extend(raster_difference(effect, &sequential, &fresh));
        }
        assert!(differences.is_empty(), "{differences:#?}");
    }

    #[tokio::test]
    async fn text_in_an_unchanged_scaled_layer_keeps_its_raster() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:12px;top:11px;width:90px;height:20px;font:12px sans-serif;color:#fff;opacity:.8;transform-origin:0 0;transform:translate(3.3px,2.6px) scale(1.25)');
            group.textContent='Still text';
            const mover=box(document.body,'left:8px;top:90px;width:12px;height:12px;background:gold');
            window.seek=t=>{mover.style.left=(8+Math.round(t*30)*3)+'px'};
        "#).await;
        for index in 0..4 {
            let stats = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap();
            if index > 0 {
                assert_eq!(stats.allocated_groups, 0, "frame {index}");
                assert!(stats.retained_groups > 0, "frame {index}");
            }
        }
    }

    #[tokio::test]
    async fn moving_image_keeps_its_source_until_the_image_changes() {
        use base64::Engine;
        let fixture = include_str!("../../../render-repros/video-moving-image-filter.html");
        let encoded = base64::engine::general_purpose::STANDARD.encode(fixture);
        let mut page = page("").await;
        page.set_viewport((240., 144.));
        page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut before = None;
        for index in 0..12 {
            let frame = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}"));
            let pixel = frame.surface.pixel(44, 41).unwrap();
            if index == 4 { before = Some(pixel); }
            if index == 5 { assert_ne!(Some(pixel), before, "stale image at (44,41)"); }
            let stats = frame.stats.unwrap();
            if matches!(index, 0 | 5) { assert!(stats.allocated_groups > 0, "frame {index}"); }
            if matches!(index, 2..=4 | 6..=7 | 10..=11) {
                assert_eq!(stats.allocated_groups, 0, "frame {index}");
                assert!(stats.retained_groups > 0, "frame {index}");
            }
        }
    }

    async fn check_animated_image_cache(transform: &str, legacy_group_reuse: bool) {
        let script = format!(r#"
            const img=document.createElement('img');
            img.style.cssText='position:absolute;left:48px;top:32px;width:80px;height:56px';
            img.src='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAHCAIAAAC6O5sJAAAAGUlEQVR4nGNgkbvzwUEIk2TAKgokGQZSBwCJej8BjD4adwAAAABJRU5ErkJggg==';
            document.body.append(img);
            window.READY=img.decode();
            window.seek=t=>{{img.style.transform={transform}}};
        "#);
        let mut video = retained_group_session(&script).await;
        let mut hits = 0;
        for index in 0..7 {
            let stats = video.frame(index).await.unwrap().stats.unwrap();
            if FrameStats::DECODED_SOURCE_CACHE_ENABLED {
                assert_eq!(stats.decoded_source_misses, u64::from(index == 0), "frame {index}");
                assert_eq!(stats.decoded_source_hits, u64::from(index != 0), "frame {index}");
            } else {
                assert_eq!(stats.retained_groups, 0, "frame {index}");
                hits += stats.group_hits;
            }
        }
        if !FrameStats::DECODED_SOURCE_CACHE_ENABLED {
            assert_eq!(hits > 0, legacy_group_reuse);
        }
    }

    #[tokio::test]
    async fn a_scaled_image_reuses_its_decoded_source() {
        check_animated_image_cache("'scale('+(1.01+t*.01)+')'", true).await;
    }

    #[tokio::test]
    async fn a_translated_image_reuses_its_decoded_source() {
        check_animated_image_cache("'translateX('+(2+Math.round(t*30)*3)+'px)'", false).await;
    }

    #[tokio::test]
    async fn moving_large_group_reuses_its_raster_when_source_geometry_matches() {
        let mut video = retained_group_session(r#"
            sheet('.large::after{content:"";position:absolute;left:8px;top:11px;width:9px;height:7px;background:gold}');
            const group=box(document.body,'left:75px;top:40px;width:66px;height:40px;background:#398;opacity:.72;transform-origin:50% 50%');
            group.className='large';
            const child=box(group,'left:4px;top:4px;width:24px;height:16px;background:coral;mask-image:linear-gradient(black,transparent)');
            for(let i=0;i<80;i++) box(group,'left:'+(i%16)*3+'px;top:'+Math.floor(i/16)*4+'px;width:2px;height:2px;background:#369');
            window.seek=t=>{
                const i=Math.round(t*30);
                group.style.opacity=String(.54+(i%5)*.065);
                group.style.transform=i<3?'translateX('+i+'px)':i<7?'scale('+(1+i*.015)+')':'rotate('+(i*2)+'deg)';
                if(i===10) child.style.background='lime';
            }
        "#).await;
        for index in 0..13 {
            let stats = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap();
            // The fully visible scale and rotation share the same local source extent and raster density.
            if matches!(index, 4..=6 | 8..=9 | 11..=12) {
                assert_eq!(stats.allocated_groups, 0, "frame {index}");
                assert!(stats.retained_groups > 0);
            }
        }
    }

    #[tokio::test]
    async fn moving_child_invalidates_the_source_of_its_moving_parent() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:55px;top:38px;width:66px;height:40px;background:teal;mask-image:linear-gradient(black,#aaa)');
            const child=box(group,'left:4px;top:4px;width:17px;height:13px;background:coral');
            window.seek=t=>{
                const i=Math.round(t*30);
                group.style.transform='rotate('+(4+i)+'deg)';
                if(i===4) child.style.transform='translateX(15px)';
            };
        "#).await;
        for index in 0..8 {
            let stats = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap();
            if index == 4 { assert!(stats.allocated_groups > 0); }
            if index == 3 || index == 5 { assert!(stats.retained_groups > 0); }
        }
    }

    #[tokio::test]
    async fn retained_group_observes_device_space_svg_text_strokes() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:58px;top:30px;width:92px;height:52px;transform-origin:0 0;mask-image:linear-gradient(black,#bbb)');
            group.innerHTML='<svg width="92" height="52" viewBox="0 0 92 52"><text x="4" y="34" font-size="32" fill="gold" stroke="navy" stroke-width="3" vector-effect="non-scaling-stroke">Aa</text></svg>';
            window.seek=t=>{group.style.transform='scale('+(1+Math.round(t*30)*.08)+')'};
        "#).await;
        for index in 0..6 {
            let frame = video.frame(index).await.unwrap_or_else(|e| panic!("SVG text frame {index}: {e:#}"));
            assert!(frame.stats.unwrap().allocated_groups > 0);
        }
    }

    #[tokio::test]
    async fn removing_the_last_volatile_descendant_allows_group_retention() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:12px;top:16px;width:62px;height:38px;background:teal;mask-image:linear-gradient(black,#aaa)');
            const inside=box(group,'left:5px;top:3px;width:25px;height:18px;background:coral');
            const image=document.createElement('img');
            image.style.cssText='width:9px;height:7px';
            inside.append(image);
            const mover=box(document.body,'left:20px;top:20px;width:12px;height:12px;background:gold');
            window.seek=t=>{
                const i=Math.round(t*30);
                if(i===4) image.remove();
                mover.style.left=(20+i*2)+'px';
            };
        "#).await;
        for index in 0..8 {
            let stats = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")).stats.unwrap();
            if index < 4 {
                assert!(stats.volatile_groups_not_stored > 0, "frame {index}");
                assert_eq!(stats.retained_groups, 0);
            } else {
                assert_eq!(stats.volatile_groups_not_stored, 0);
                if index >= 6 { assert!(stats.retained_groups > 0, "frame {index}"); }
            }
        }
    }

    #[tokio::test]
    async fn retained_group_observes_changes_to_its_ancestor_clip() {
        let mut video = retained_group_session(r#"
            const clip=box(document.body,'left:18px;top:18px;width:52px;height:32px;overflow:hidden;border-radius:7px');
            const group=box(clip,'left:3px;top:3px;width:49px;height:25px;background:coral;mask-image:linear-gradient(black,#777)');
            const mover=box(document.body,'left:100px;top:10px;width:5px;height:6px;background:white');
            window.seek=t=>{
                const i=Math.round(t*30);
                if(i===3 || i===5) clip.style.width=(i===3?22:52)+'px';
                mover.style.top=(10+i)+'px';
            };
        "#).await;
        for index in 0..8 { video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")); }
    }

    #[tokio::test]
    async fn retained_group_observes_a_custom_property_used_by_a_descendant_mask() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:16px;top:18px;width:60px;height:36px;opacity:.73');
            const inside=box(group,'left:2px;top:1px;width:53px;height:28px;--stop:18%');
            box(inside,'left:0;top:0;width:50px;height:24px;background:coral;mask-image:linear-gradient(to right,black var(--stop),transparent)');
            const mover=box(document.body,'left:96px;top:5px;width:4px;height:4px;background:#ff0');
            window.seek=t=>{
                const i=Math.round(t*30);
                if(i===3) inside.style.setProperty('--stop','79%');
                mover.style.left=(96+i)+'px';
            };
        "#).await;
        for index in 0..7 { video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")); }
    }

    #[tokio::test]
    async fn retained_group_observes_a_replaced_background_image() {
        let mut video = retained_group_session(r##"
            const image=color=>'url("data:image/svg+xml,'+encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect width="20" height="20" fill="'+color+'"/></svg>')+'")';
            const css=color=>'.photo{background-image:'+image(color)+'}';
            const rule=sheet(css('gold'));
            const group=box(document.body,'left:12px;top:15px;width:35px;height:31px;opacity:.8');
            box(group,'left:2px;top:4px;width:28px;height:24px').className='photo';
            const mover=box(document.body,'left:64px;top:4px;width:4px;height:6px;background:white');
            window.seek=t=>{
                const i=Math.round(t*30);
                if(i===3) rule.textContent=css('blue');
                mover.style.top=(4+i)+'px';
            };
        "##).await;
        for index in 0..7 { video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")); }
    }

    const RETAINED_GROUP_SVG: &str = r##"
        const group=box(document.body,'left:16px;top:15px;width:54px;height:38px;mask-image:linear-gradient(45deg,black,#aaa)');
        group.innerHTML='<svg width="54" height="38" xmlns="http://www.w3.org/2000/svg"><line x1="2" y1="3" x2="12" y2="29" stroke="gold" stroke-width="5"/></svg>';
        const line=group.querySelector('line');
        const mover=box(document.body,'left:90px;top:8px;width:7px;height:6px;background:#7f4');
        window.seek=t=>{
            const i=Math.round(t*30);
            if(i===3 || i===5) line.setAttribute('x2',i===3?'45':'17');
            mover.style.left=(90+i)+'px';
        };
    "##;

    #[tokio::test]
    async fn retained_group_observes_ink_changes_inside_an_inline_svg() {
        let mut video = retained_group_session(RETAINED_GROUP_SVG).await;
        for index in 0..8 { video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")); }
    }

    #[tokio::test]
    async fn retained_group_drops_an_entry_if_content_changes_while_hidden() {
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:17px;top:14px;width:51px;height:36px;opacity:.78;mask-image:linear-gradient(black,#888)');
            const child=box(group,'left:2px;top:4px;width:37px;height:23px;background:coral');
            const mover=box(document.body,'left:90px;top:9px;width:5px;height:5px;background:gold');
            window.seek=t=>{
                const i=Math.round(t*30);
                if(i===2) group.style.opacity='0';
                if(i===3) child.style.background='lime';
                if(i===4) group.style.opacity='.78';
                mover.style.left=(90+i)+'px';
            };
        "#).await;
        for index in 0..7 { video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}")); }

        // A singular transform hides this leaf without changing the computed visibility of any content.
        // When it can be projected again its local raster geometry exactly matches the first frame.
        let mut video = retained_group_session(r#"
            const group=box(document.body,'left:17px;top:14px;width:51px;height:36px;transform:scale(1.05);background:coral;mask-image:linear-gradient(black,#888)');
            const mover=box(document.body,'left:90px;top:9px;width:5px;height:5px;background:gold');
            window.seek=t=>{
                const i=Math.round(t*30);
                if(i===2) group.style.transform='scale(0)';
                if(i===3) group.style.background='lime';
                if(i===4) group.style.transform='scale(1.05)';
                mover.style.left=(90+i)+'px';
            };
        "#).await;
        for index in 0..7 {
            let frame = video.frame(index).await.unwrap_or_else(|e| panic!("singular transform frame {index}: {e:#}"));
            let stats = frame.stats.unwrap();
            if index == 1 { assert!(stats.retained_groups > 0); }
            if matches!(index, 2 | 3) { assert_eq!(stats.allocated_groups, 0); }
            if index == 4 { assert!(stats.allocated_groups > 0); }
        }
    }

    const GENERATED_PAGE: &str = r#"
        let state = SEED >>> 0;
        const random = () => { state = (state + 0x6d2b79f5) >>> 0; let t = state; t = Math.imul(t ^ t >>> 15, t | 1);
            t ^= t + Math.imul(t ^ t >>> 7, t | 61); return ((t ^ t >>> 14) >>> 0) / 4294967296; };
        const pick = list => list[Math.floor(random() * list.length)];
        const px = (low, high) => (low + random() * (high - low)).toFixed(2) + 'px';
        const rule = document.createElement('style');
        rule.textContent = `body{margin:0;background:linear-gradient(140deg,#102030,#304050);color:#eee;font:13px sans-serif}
            .before::before{content:"> ";color:#fd7}.after::after{content:" !";position:relative;left:3px;text-shadow:0 0 2px red}
            .chip::before{content:counter(item) attr(data-tag);counter-increment:item;display:inline-block;padding:1px 3px;background:var(--chip,#456);border:1px solid #9cf}
            .pin::after{content:"";position:absolute;right:-4px;top:-4px;width:7px;height:7px;background:#f5a;box-shadow:0 0 4px #f5a}
            section{counter-reset:item}.fixed{background:linear-gradient(#123,#456) fixed}
            .ring{outline:2px solid #8af;outline-offset:3px}.edge{border:3px dashed #e95}.clip{overflow:hidden}
            .bright{filter:brightness(1.4)}.lift{box-shadow:0 4px 9px rgba(0,0,0,.6)}`;
        document.head.append(rule);
        const words = ['', 'a', 'Wave', 'Two words', 'Longer label text', '12'];
        const features = [
            e => e.style.boxShadow = `${px(-4, 4)} ${px(-4, 4)} ${px(0, 14)} rgba(${Math.floor(random() * 255)},90,200,.7)`,
            e => e.style.textShadow = `0 ${px(0, 3)} ${px(0, 6)} rgba(0,0,0,.8)`,
            e => e.style.filter = `blur(${px(0.5, 4)})`,
            e => e.style.maskImage = 'linear-gradient(to bottom, black, transparent)',
            e => e.style.background = `radial-gradient(circle at 30% 40%, #e63, transparent ${Math.floor(30 + random() * 50)}%)`,
            e => e.style.background = `linear-gradient(${Math.floor(random() * 360)}deg, #2a8, #a28)`,
            e => e.style.backgroundColor = pick(['#335', '#a33', 'transparent', 'rgba(20,200,120,.5)']),
            e => e.style.opacity = String((0.2 + random() * 0.8).toFixed(2)),
            e => e.style.transform = pick([`translate(${px(-9, 9)},${px(-9, 9)})`, `rotate(${Math.floor(random() * 40) - 20}deg)`, `scale(${(0.7 + random() * 0.6).toFixed(2)})`]),
            e => e.style.zIndex = String(Math.floor(random() * 5) - 2),
            e => e.style.borderRadius = px(0, 14),
            e => e.className = Array.from({length: 3}, () => pick(['before', 'after', 'chip', 'pin', 'ring', 'edge', 'clip', 'bright', 'lift', 'fixed', ''])).join(' '),
            e => e.style.setProperty('--chip', pick(['#456', '#a50', 'rgba(90,200,90,.6)'])),
            e => e.dataset.tag = pick(['', 'x', 'long tag']),
            e => e.style.visibility = pick(['visible', 'hidden']),
            e => e.style.mixBlendMode = pick(['normal', 'multiply', 'screen']),
            e => e.style.backdropFilter = pick(['none', 'blur(2px)']),
        ];
        const nodes = [];
        const build = (parent, depth) => {
            for (let i = 0, n = 1 + Math.floor(random() * 3); i < n && nodes.length < 14; i++) {
                const e = document.createElement(pick(['div', 'span', 'p', 'h1', 'section']));
                e.style.position = pick(['absolute', 'relative', 'static']);
                e.style.left = px(0, 150); e.style.top = px(0, 90);
                e.style.width = pick(['auto', px(10, 90)]); e.style.height = pick(['auto', px(8, 60)]);
                e.style.fontSize = pick(['11px', '14px', '1.4em']);
                e.append(pick(words));
                for (let f = 0, k = Math.floor(random() * 4); f < k; f++) pick(features)(e);
                parent.append(e); nodes.push(e);
                if (depth < 2 && random() < 0.5) build(e, depth + 1);
            }
        };
        build(document.body, 0);
        // These siblings stay static while the original DOM mutations run.
        for (const [index, extra] of ['mask-image:linear-gradient(black,transparent)', 'opacity:.68'].entries()) {
            const group = document.createElement('div');
            group.style.cssText = 'position:absolute;width:18px;height:13px;background:#879;left:'
                + ((SEED * 7 + index * 31) % 175) + 'px;top:' + ((SEED * 11 + 9) % 110) + 'px;' + extra;
            if (index) group.className = 'pin';
            document.body.append(group);
        }
        // A second generator decides whether a page has filter lists (one seed in three), so the choices above keep their sequence.
        let filterState = (SEED * 2654435761 + 12345) >>> 0;
        const filterRand = n => { filterState = (Math.imul(filterState, 1664525) + 1013904223) >>> 0; return Math.floor(filterState / 4294967296 * n); };
        const filterFunctions = [
            n => `drop-shadow(${n % 13 - 6}px ${n % 7 - 3}px ${1 + n % 3}px #fd6)`,
            n => `brightness(${.6 + n % 7 * .2})`, n => `contrast(${.6 + n % 11 * .1})`, n => `saturate(${.4 + n % 9 * .2})`,
            n => `grayscale(${n % 7 / 6})`, n => `sepia(${n % 11 / 10})`, n => `invert(${n % 9 / 8})`,
            n => `hue-rotate(${n % 17 * 23}deg)`, n => `opacity(${.4 + n % 7 / 10})`,
            () => 'url(#tone)', n => `blur(${.5 + n % 5 * .5}px)`,
        ];
        const filterLists = filterRand(3) ? [] : Array.from({length: 1 + filterRand(2)}, (_, k) => {
            const list = [(SEED + k) % filterFunctions.length];
            for (let i = filterRand(3); i > 0; i--) list.push(filterRand(filterFunctions.length));
            return list;
        });
        const filterNodes = filterLists.map(() => {
            let at = filterRand(nodes.length);
            if (filterRand(2)) for (let i = 0; i < nodes.length && !nodes[at].firstElementChild; i++) at = (at + 1) % nodes.length;
            const node = nodes[at];
            if (filterRand(3) === 0) node.style.opacity = '.67';
            return node;
        });
        const applyFilters = n => filterNodes.forEach((node, k) =>
            node.style.filter = filterLists[k].map((index, i) => filterFunctions[index](n + 3 * i + k)).join(' '));
        if (filterLists.some(list => list.includes(9)))
            document.body.insertAdjacentHTML('beforeend', '<svg width=0 height=0 style=position:absolute><filter id=tone><feGaussianBlur stdDeviation=2 /></filter></svg>');
        applyFilters(SEED);
        const mutations = [
            e => e.style.left = px(0, 150), e => e.style.top = px(0, 90), e => e.style.width = pick(['auto', px(10, 90)]),
            e => e.style.height = pick(['auto', px(8, 60)]), e => { if (!e.firstElementChild) e.textContent = pick(words); },
            e => e.style.color = pick(['#eee', '#fa0', '#0cf']),
            e => e.style.display = pick(['block', 'inline', 'none', 'inline-block']), e => e.style.fontSize = pick(['11px', '14px', '1.4em']),
            ...features,
        ];
        // A second stream drives the writes below, so the first stream's choices stay those of the original grammar.
        let extraState = Math.imul(SEED, 0x9e3779b1) >>> 0;
        const extra = () => { extraState = (extraState + 0x6d2b79f5) >>> 0; let t = extraState; t = Math.imul(t ^ t >>> 15, t | 1);
            t ^= t + Math.imul(t ^ t >>> 7, t | 61); return ((t ^ t >>> 14) >>> 0) / 4294967296; };
        const choose = list => list[Math.floor(extra() * list.length)];
        const place = (e, css) => { e.style.cssText = 'position:absolute;' + css; document.body.append(e); return e; };
        const ghost = place(document.createElement('div'), `left:${Math.floor(extra() * 160)}px;top:${Math.floor(extra() * 100)}px;`
            + 'opacity:0;padding:2px;background:#4a6;color:#fff');
        ghost.textContent = 'ghost';
        const drawer = place(document.createElement('div'), `left:${Math.floor(extra() * 150)}px;top:${Math.floor(extra() * 95)}px;`
            + 'display:none;background:#a47;padding:3px');
        drawer.innerHTML = '<span class="before">tray</span><svg width="12" height="12"><path d="M2 6h8" stroke="yellow"/></svg>';
        const label = place(document.createElement('p'), `margin:0;left:${Math.floor(extra() * 150)}px;top:${Math.floor(extra() * 110)}px`);
        label.textContent = 'label';
        const reveal = 3 + Math.floor(extra() * 16), show = 3 + Math.floor(extra() * 16), relabel = 2 + Math.floor(extra() * 18);
        const equalWrites = [
            e => e.className = e.className,
            e => { const name = choose(e.getAttributeNames()); if (name) e.setAttribute(name, e.getAttribute(name)); },
            e => { if (e.classList.length) e.classList.add(e.classList.item(Math.floor(extra() * e.classList.length))); },
            e => { const token = choose(['before', 'chip', 'pin', 'ring']); e.classList.toggle(token, e.classList.contains(token)); },
            e => { const name = choose(Array.from({length: e.style.length}, (_, i) => e.style.item(i))); if (name) e.style.setProperty(name, e.style.getPropertyValue(name), e.style.getPropertyPriority(name)); },
            e => { const name = choose(['left', 'top', 'opacity', 'transform', 'display', 'color']); e.style[name] = e.style[name]; },
            e => e.style.cssText = e.style.cssText,
            e => { if (e.dataset.tag !== undefined) e.dataset.tag = e.dataset.tag; },
            e => e.hidden = e.hidden,
            e => { if (e.childNodes.length === 1 && e.firstChild.nodeType === 3) e.textContent = e.firstChild.data; },
        ];
        const ghostChanges = [
            () => ghost.style.color = choose(['#fff', '#ff0', '#0ff']), () => ghost.style.background = choose(['#4a6', '#64a']),
            () => ghost.textContent = choose(['ghost', 'shade', 'ghost two']), () => ghost.style.left = Math.floor(extra() * 160) + 'px',
        ];
        const drawerChanges = [
            () => drawer.innerHTML = drawer.innerHTML, () => drawer.firstChild.textContent = choose(['tray', 'tray open', 'box']),
            () => drawer.firstChild.className = choose(['before', 'after', '']), () => drawer.querySelector('path')?.setAttribute('stroke', choose(['#ff0', '#0f0'])),
        ];
        let lineState = Math.imul(SEED ^ 0x85ebca6b, 0xc2b2ae35) >>> 0;
        const lineRand = n => {
            lineState = (Math.imul(lineState, 1664525) + 1013904223) >>> 0;
            return Math.floor(lineState / 4294967296 * n);
        };
        if (lineRand(3) === 0)
            new MutationObserver(() => {}).observe(document.createElement('div'), {childList: true});
        const lineChanges = [];
        if (lineRand(3) === 0) {
            const owner = place(document.createElement('div'), `left:${lineRand(104)}px;top:${lineRand(78)}px;width:102px;height:30px;font-size:11px`);
            const inline = document.createElement(lineRand(2) ? 'span' : 'section');
            inline.style.display = lineRand(2) ? 'inline' : 'contents';
            inline.textContent = 'inline';
            const space = document.createElement('span');
            space.style.cssText = 'display:inline-block;width:4px;height:7px;opacity:0';
            owner.append(space, 'Before ', inline, ' after');
            const mover = place(document.createElement('div'), 'left:20px;top:116px;width:10px;height:6px;background:#578');
            const growth = 4 + lineRand(9);
            const fade = lineRand(2);
            let fill;
            if (lineRand(2)) {
                inline.append(document.createElement('aside'));
                inline.lastChild.textContent = 'nested';
                mover.innerHTML = '<svg width="10" height="6"><rect width="10" height="6" fill="white"/></svg>';
                fill = mover.querySelector('rect');
            }
            lineChanges.push(frame => {
                if (fade) inline.style.opacity = frame % 2 ? '.5' : '1';
                else inline.style.color = frame % 2 ? '#fa0' : '#0cf';
                space.style.width = (4 + frame % 4 * growth) + 'px';
                if (fill) fill.setAttribute('fill', frame % 2 ? '#97f' : '#f97');
                else mover.style.left = (20 + frame * 2) + 'px';
            });
        }
        if (lineRand(3) === 0) {
            const x = 12 + lineRand(100), y = 25 + lineRand(68), radius = 2 + lineRand(4);
            document.body.insertAdjacentHTML('beforeend', `<svg width=0 height=0 style=position:absolute><filter id=backdrop-ink><feGaussianBlur stdDeviation=${radius} /></filter></svg>`);
            place(document.createElement('aside'), `left:${x}px;top:${y}px;width:64px;height:18px;backdrop-filter:blur(2px);filter:url(#backdrop-ink) hue-rotate(${lineRand(360)}deg)`);
            const reveal = place(document.createElement('div'), `left:${x + 4}px;top:${y - 11}px;width:12px;height:6px;background:#4a6;opacity:0`);
            const revealFrame = 2 + lineRand(18);
            lineChanges.push(frame => {
                reveal.style.opacity = frame >= revealFrame ? '1' : '0';
            });
        }
        if (lineRand(3) === 0) {
            const owner = place(document.createElement('div'), `left:${lineRand(104)}px;top:${lineRand(60)}px;width:102px;height:40px;font-size:11px;background:#eef`);
            const box = document.createElement('div');
            const kind = lineRand(5);
            box.style.cssText = ['height:4px;opacity:0', 'height:4px;background:#f88', 'display:none;height:12px;background:#8c8', 'height:4px;opacity:0', 'display:inline-block;width:4px;height:8px;opacity:0'][kind];
            let words = 'Text after a block in flow';
            if (lineRand(2)) {
                words = document.createElement('span');
                words.style.display = 'inline';
                words.textContent = 'Text after a block in flow';
            }
            owner.append(box, words);
            const mover = place(document.createElement('div'), 'left:20px;top:122px;width:10px;height:6px;background:#578');
            const growth = 2 + lineRand(6);
            lineChanges.push(frame => {
                if (kind === 2) box.style.display = frame % 4 < 2 ? 'none' : 'block';
                else if (kind === 3) box.style.marginBottom = (frame % 5 * growth) + 'px';
                else if (kind === 4) box.style.width = (4 + frame % 5 * growth * 3) + 'px';
                else box.style.height = (4 + frame % 5 * growth) + 'px';
                mover.style.left = (20 + frame * 2) + 'px';
            });
        }
        window.seek = t => {
            const frame = Math.round(t * 30);
            if (SEED <= 1000 || extra() < 0.5) {
                for (let i = 0, n = 1 + Math.floor(random() * 3); i < n; i++) pick(mutations)(pick(nodes));
            }
            if (filterRand(3) === 0) applyFilters(SEED + Math.round(t * 30));
            if (frame < reveal) { if (extra() < 0.5) choose(ghostChanges)(); }
            else if (frame === reveal) { ghost.style.opacity = choose(['0.5', '1']); if (extra() < 0.5) choose(ghostChanges)(); }
            if (frame < show) { if (extra() < 0.5) choose(drawerChanges)(); }
            else if (frame === show) drawer.style.display = 'block';
            label.textContent = frame === relabel ? 'label ' + frame : label.textContent;
            for (let i = 0; i < 3; i++) choose(equalWrites)(choose([...nodes, ghost, drawer, label, drawer.firstChild]));
            for (const change of lineChanges) change(frame);
        };
        // Inline SVGs with visible overflow draw from their own random stream, so the choices above are unchanged.
        (() => {
            let svgState = Math.imul(SEED ^ 0x9e3779b9, 0x85ebca6b) >>> 0;
            const next = n => { svgState = (Math.imul(svgState, 1664525) + 1013904223) >>> 0; return Math.floor(svgState / 4294967296 * n); };
            if (next(3) !== 0) return;
            const overflow = ['visible', 'visible clip', 'clip visible'][next(3)];
            const left = 30 + next(90), top = 22 + next(50), width = 28 + next(34), height = 22 + next(24);
            const svg = document.createElement('div');
            svg.innerHTML = `<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 ${width} ${height}'
                style='position:absolute;left:${left}px;top:${top}px;width:${width}px;height:${height}px;overflow:${overflow}'>
              <defs>
                <marker id='tip' markerWidth='8' markerHeight='8' refX='2' refY='4' orient='auto' markerUnits='userSpaceOnUse'>
                  <path d='M0 0L8 4L0 8Z' fill='#e95'/></marker>
                <filter id='haze'><feGaussianBlur stdDeviation='${1 + next(3)}'/></filter>
                <path id='stamp' d='M0 0h10v8H0z' fill='#c49'/>
              </defs>
              <rect id='left-top' x='-${6 + next(8)}' y='-${5 + next(8)}' width='10' height='13' fill='#5ec'/>
              <rect id='wide-stroke' x='${width - 8}' y='${height - 6}' width='6' height='4' fill='#fa4' stroke='#35c' stroke-width='${8 + next(6)}'/>
              <line id='arrow' x1='-3' y1='${next(height)}' x2='${width + 4 + next(10)}' y2='${next(height)}' stroke='#fe9'
                stroke-width='${5 + next(5)}' marker-end='url(#tip)'/>
              <text id='label' x='${next(width)}' y='${height + 8 + next(8)}' fill='#cef'>ab</text>
              <g filter='url(#haze)'><circle id='dot' cx='${width}' cy='-2' r='${4 + next(4)}' fill='#f76'/></g>
              <use id='copy' href='#stamp' x='-${4 + next(6)}' y='${height - 4}'/>
            </svg>`;
            const element = svg.firstElementChild;
            document.body.append(element);
            const sibling = document.createElement('div');
            sibling.style.cssText = `position:absolute;left:${left + width + 2}px;top:${top + height - 6}px;width:9px;height:11px;background:purple`;
            document.body.append(sibling);
            const part = id => element.querySelector('#' + id);
            const changes = [
                i => part('arrow').setAttribute('stroke-width', String(5 + (i + next(3)) % 6 * 2)),
                i => part('arrow').setAttribute('x2', String(width + 2 + (i * 3 + next(5)) % 14)),
                i => part('label').setAttribute('x', String((i * 5 + next(7)) % (width + 6) - 3)),
                i => part('copy').setAttribute('x', String(-3 - (i + next(5)) % 8)),
                i => part('wide-stroke').setAttribute('stroke-width', String(6 + (i + next(4)) % 9)),
                i => part('dot').setAttribute('r', String(3 + (i + next(4)) % 6)),
                i => part('left-top').setAttribute('fill', 'hsl(' + (i * 37 + next(60)) % 360 + ',70%,55%)'),
                i => { element.style.left = left + (i + next(4)) % 9 + .25 + 'px'; },
                i => { element.style.top = top + (i + next(3)) % 7 + 'px'; },
                i => { element.style.width = width + (i + next(5)) % 9 + .5 + 'px'; },
                i => { element.style.height = height + (i + next(4)) % 7 + 'px'; },
                i => { sibling.style.background = 'hsl(' + (i * 53 + next(40)) % 360 + ',60%,50%)'; },
                i => { sibling.style.left = left + width + (i + next(3)) % 12 + 'px'; },
            ];
            const seek = window.seek;
            window.seek = t => {
                seek(t);
                const i = Math.round(t * 30);
                for (let k = 0, n = 1 + next(2); k < n; k++) changes[next(changes.length)](i);
            };
        })();
        let layerState = Math.imul(SEED ^ 0x75bcd15, 2246822519) >>> 0;
        const layerRand = n => {
            layerState = (Math.imul(1664525, layerState) + 1013904223) >>> 0;
            return Math.floor(layerState / 4294967296 * n);
        };
        if (layerRand(3) === 0) {
            const clip = document.createElement('div');
            clip.style.cssText = `position:absolute;overflow:hidden;left:${layerRand(70)}px;top:${layerRand(50)}px;width:84px;height:66px`;
            document.body.append(clip);
            const sources = ['iVBORw0KGgoAAAANSUhEUgAAAAgAAAAHCAIAAAC6O5sJAAAAGUlEQVR4nGNgkbvzwUEIk2TAKgokGQZSBwCJej8BjD4adwAAAABJRU5ErkJggg==', 'iVBORw0KGgoAAAANSUhEUgAAAAgAAAAHCAIAAAC6O5sJAAAAGUlEQVR4nGP44CDEIncHk2TAKgokGQZSBwCMqj8Bq5A1ggAAAABJRU5ErkJggg=='].map(s => 'data:image/png;base64,' + s);
            const sprites = Array.from({length:2}, (_, n) => {
                const group = document.createElement('div'), image = document.createElement('img'), label = document.createElement('span');
                group.style.cssText = `position:absolute;left:${6 + n * 10}px;top:${4 + n * 3}px;background:#174`;
                image.src = sources[n];
                image.style.cssText = 'display:block;width:41px;height:23px;object-fit:cover';
                label.textContent = n ? 'Cross' : 'Fade';
                group.append(image, label);
                clip.append(group);
                return {group, image, label};
            });
            const phase = layerRand(17), speed = 1 + layerRand(3);
            const clipWidths = Array.from({length: 5}, () => 58 + layerRand(24));
            const seekOriginal = window.seek;
            window.seek = t => {
                seekOriginal(t);
                const frame = Math.round(t * 30), wave = (Math.sin((phase + frame) * .37) + 1) / 2;
                sprites.forEach(({group, image, label}, n) => {
                    group.style.opacity = .12 + .76 * (n ? wave : 1 - wave);
                    group.style.transform = `translate(${frame * .37}px,${n * 2.25}px) scale(${.76 + wave}) rotate(${n + frame * speed}deg)`;
                    image.style.transform = `scale(${1.14 - wave * .36})`;
                    image.style.filter = `brightness(${.8 + wave}) contrast(${.5 + n * .4})`;
                    const text = (n ? 'Cross' : 'Fade') + (frame >= 8 + n ? '!' : '');
                    if (label.textContent !== text) label.textContent = text;
                    const source = sources[frame >= 14 + n ? 1 - n : n];
                    if (image.getAttribute('src') !== source) image.src = source;
                });
                const width = (frame < 2 ? 84 : clipWidths[Math.floor((frame - 2) / 5) % clipWidths.length]) + 'px';
                if (clip.style.width !== width) clip.style.width = width;
            };
        }
    "#;

    // Separate grammar so the original sequence of random choices stays reproducible.
    const GENERATED_SVG_AND_GROUP_PAGE: &str = r##"
        const seed = SEED;
        let state = seed;
        const rand = n => {
            state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
            return Math.floor(state / 4294967296 * n);
        };
        const hue = rand(360), offset = rand(17), size = 34 + rand(22);
        const color = n => 'hsl(' + ((hue + n) % 360) + ',65%,53%)';
        const rule = document.createElement('style');
        rule.textContent = `body{background:#182a32;color:#fb9;font:12px sans-serif}
          .mask{mask-image:linear-gradient(45deg,black,transparent)}
          .before::before,.after::after{content:"";position:absolute;width:11px;height:14px;left:-3px;top:8px;background:#fc8}
          .before,.after{opacity:.74}`;
        document.head.append(rule);
        function box(parent, x, y, w, h, fill) {
            const element = document.createElement('div');
            element.style.cssText = `position:absolute;left:${x}px;top:${y}px;width:${w}px;height:${h}px;background:${fill}`;
            parent.append(element);
            return element;
        }
        const variant = rand(3), slope = 1 + rand(5);
        function transform(i) {
            const x = (i * slope + offset) % 17 - 8;
            if (variant === 0) return `translate(${x}px,${i % 6}px)`;
            if (variant === 1) return `scale(${.78 + (i + offset) % 7 * .09})`;
            return `rotate(${x * 2.4}deg)`;
        }
        switch (seed % 4) {
        case 0: {
            const host = box(document.body, offset, 7, 160, 114, 'transparent');
            const filter = rand(2) ? '<feGaussianBlur stdDeviation="1.2"/>' :
                '<feDropShadow dx="2" dy="2" stdDeviation="1.1"/>';
            host.innerHTML = `<svg width="160" height="114" viewBox="0 0 160 114" xmlns="http://www.w3.org/2000/svg">
              <defs><filter id="soft">${filter}</filter><linearGradient id="ink">
                <stop stop-color="${color(30)}"/><stop offset="1" stop-color="${color(150)}"/></linearGradient></defs>
              <g filter="url(#soft)"><line x1="7" y1="9" x2="100" y2="44" stroke="#ece" stroke-width="4" stroke-dasharray="8 3"/>
              <path d="M12 64 Q38 9 85 58 L40 74Z" fill="url(#ink)" stroke="#3df"/>
              <circle cx="${40+offset}" cy="56" r="${10+rand(11)}" fill="#e95"/></g>
              <text x="14" y="94" fill="#aff">ab</text></svg>`;
            const line = host.querySelector('line'), path = host.querySelector('path');
            const circle = host.querySelector('circle'), label = host.querySelector('text');
            window.seek = t => {
                const i = Math.round(30 * t);
                switch ((i + offset) % 7) {
                case 0: circle.setAttribute('fill', color(17 * i)); break;
                case 1: path.setAttribute('stroke', color(23 * i)); break;
                case 2: circle.setAttribute('opacity', String(.35 + i % 7 / 12)); break;
                case 3: line.setAttribute('stroke-dashoffset', String(i + offset)); break;
                case 4: line.setAttribute('x2', String(70 + i * 2)); break;
                case 5: path.setAttribute('transform', `translate(${i % 9} ${i % 5})`); break;
                case 6: label.textContent = 'n' + (i + seed); break;
                }
            };
            break;
        }
        case 1: {
            const small = box(document.body, 16 + offset, 12, size, 40, color(0));
            const child = box(small, -2, 8, 29, 31, color(60));
            if (rand(2)) child.className = 'mask';
            else child.style.filter = `blur(${1 + rand(3)}px)`;
            const large = box(document.body, 87, 42 + offset, 62, 51, 'transparent');
            for (let i = 0, n = 65 + rand(9); i < n; i++) {
                box(large, (i % 9) * 6, Math.floor(i / 9) * 5, 5, 4, color(4 * i));
            }
            window.seek = t => {
                const i = Math.round(30 * t);
                small.style.transform = transform(i);
                large.style.opacity = String(.42 + ((i + offset) % 7) * .08);
                if (seed % 8 === 1) large.style.transform = transform(i + 5);
                else small.style.opacity = String(.59 + (i % 5) * .08);
            };
            break;
        }
        case 2: {
            const parent = box(document.body, 23 + offset, 14, 88, 84, color(70));
            parent.style.filter = `saturate(${.7 + rand(6) / 5}) brightness(${.8 + rand(5) / 10})`;
            const image = document.createElement('img');
            image.width = image.height = 64;
            image.src = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAAh0lEQVR42u3XsQ3AMAgEwNQZJzN5cTfMkQWgsKDzSV9+wVUvnm/tNFHkvL/SRJHT/gMAAAAA0ALMHVr1Zw6t+gAAAAAAPYAlBgAAAPAPWGIAAACAi/+Bd6eJIuf9lSaKnPYBAAAAAHqAuUOr/syhVR8AAAAAoAewxAAAAAD+AUsMAAAAcC3gB+edWUuOoJsdAAAAAElFTkSuQmCC';
            parent.append(image);
            window.seek = t => {
                const i = Math.round(30 * t);
                image.style.transform = `scale(${.7 + ((i * slope + offset) % 13) * .055})`;
            };
            break;
        }
        case 3: {
            const masked = box(document.body, 11, 19 + offset, size, 54, color(110));
            masked.className = 'mask';
            const generated = box(document.body, 58 + offset, 41, size, 32, color(210));
            generated.className = rand(2) ? 'before' : 'after';
            const sibling = box(document.body, 64, 22, 27, 29, color(0));
            window.seek = t => {
                const i = Math.round(30 * t);
                sibling.style.transform = transform(i);
                sibling.style.opacity = String(.47 + (i % 6) * .08);
            };
            break;
        }
        }
    "##;

    #[tokio::test]
    async fn generated_svg_and_group_animations_match_a_fresh_repaint() {
        for seed in 1001..=1008 {
            let mut page = page(&GENERATED_SVG_AND_GROUP_PAGE.replace("SEED", &seed.to_string())).await;
            page.set_viewport((211., 137.));
            let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            for index in 0..24 {
                session.frame(index).await.unwrap_or_else(|e| panic!("seed {seed} frame {index}: {e:#}"));
            }
        }
    }

    #[tokio::test]
    async fn canvas_background_changes_repaint_the_canvas_and_body_box_at_their_painted_extents() {
        let mut page = page(r#"
            const root = document.documentElement, body = document.body;
            root.style.cssText = body.style.cssText = 'width:48px;height:17px';
            window.seek = t => {
                switch (Math.round(30*t)) {
                    case 0: body.style.backgroundColor = '#367'; break;
                    case 1: body.style.backgroundColor = '#af3'; break;
                    case 2: root.style.backgroundColor = '#253'; break;
                    case 3: body.style.backgroundColor = '#58a'; break;
                    case 4: root.style.backgroundColor = 'transparent'; break;
                }
            };
        "#).await;
        page.set_viewport((311., 193.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for (index, rgb) in [[51,102,119], [170,255,51], [34,85,51], [34,85,51], [85,136,170]].into_iter().enumerate() {
            let frame = session.frame(index as u64).await.unwrap();
            let pixels = frame.premultiplied_rgba();
            assert_eq!(&pixels[pixels.len()-4..], &[rgb[0], rgb[1], rgb[2], 255]);
            if index == 3 {
                let area = frame.stats.unwrap().replay_pixels;
                assert!(area > 0 && area < 311 * 193);
            }
        }
    }

    #[tokio::test]
    async fn composite_changes_damage_each_filter_and_moving_box() {
        let mut page = page(r#"
            tile.style.cssText='position:absolute;left:12px;top:18px;width:24px;height:14px;background:purple;filter:blur(1px)';
            const other = document.createElement('aside');
            other.style.cssText='position:absolute;left:120px;top:32px;width:12px;height:20px;background:green';
            document.body.append(other);
            window.seek=t=>{
                const frame=Math.round(t*30);
                tile.style.filter='blur('+(1+frame%3*.4)+'px)';
                other.style.transform='translateX('+frame+'px)';
            };
        "#).await;
        page.set_viewport((277., 173.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for index in 0..6 {
            let frame = session.frame(index).await.unwrap();
            if index > 0 {
                assert_eq!(frame.change, FrameChange::Composite);
                assert!(frame.stats.unwrap().replay_pixels < 277 * 173);
            }
        }
    }

    #[tokio::test]
    async fn moving_ink_on_a_projected_plane_replays_only_its_output_region() {
        use base64::Engine;
        let fixture = include_str!("../../../render-repros/video-projected-damage.html");
        for seed in [1, 2, 3, 4, 37, 82, 109, 454] {
            let mut page = page("").await;
            page.set_viewport((211., 137.));
            let html = fixture.replace("data-seed=\"1\"", &format!("data-seed=\"{seed}\""));
            let encoded = base64::engine::general_purpose::STANDARD.encode(html);
            page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
            let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            let mut partial = 0;
            for index in 0..24 {
                let frame = session.frame(index).await.unwrap_or_else(|error| panic!("seed {seed} frame {index}: {error:#}"));
                let stats = frame.stats.unwrap();
                if stats.replay_pixels > 0 && stats.replay_pixels < 211 * 137 { partial += 1; }
            }
            assert!(partial > 0, "seed {seed} never replayed a partial frame");
        }
    }

    #[tokio::test]
    async fn transformed_descendants_and_blend_groups_repaint_their_output_ink() {
        let mut page = page("").await;
        let fixture = include_str!("../../../render-repros/video-transformed-damage.html");
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(fixture);
        page.set_viewport((491., 307.));
        page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for index in 0..10 {
            let frame = session.frame(index).await.unwrap();
            if index > 0 {
                let area = frame.stats.unwrap().replay_pixels;
                assert!(area > 0 && area < 491 * 307, "frame {index} repainted {area} pixels");
            }
        }
    }

    #[tokio::test]
    async fn scaled_replay_keeps_filter_neighbors_and_reports_output_rows() {
        use base64::Engine;
        let fixture = include_str!("../../../render-repros/video-scaled-damage.html");
        let encoded = base64::engine::general_purpose::STANDARD.encode(fixture);
        for scale in [0.5, 0.75] {
            let mut page = page("").await;
            page.set_viewport((151., 103.));
            page.set_device_scale_factor(scale);
            page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
            let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            let mut previous = None;
            let mut borrowed: Option<VideoFrame> = None;
            for index in 0..9 {
                let frame = session.frame(index).await.unwrap_or_else(|error| panic!("scale {scale}, frame {index}: {error}"));
                let pixels = frame.surface.as_ref().clone();
                assert_eq!(frame.damage, obscura_js::damage::changed_rows(previous.as_ref(), &pixels));
                if let Some(held) = borrowed.take() {
                    assert_eq!(held.premultiplied_rgba(), previous.as_ref().unwrap().data());
                }
                if index > 0 {
                    let stats = frame.stats.as_ref().unwrap();
                    if matches!(index, 5 | 6) {
                        assert_eq!(stats.partial_frames, 0, "scale {scale}, frame {index}");
                        assert_eq!(stats.replay_pixels, u64::from(pixels.width()) * u64::from(pixels.height()));
                    } else {
                        assert_eq!(stats.partial_frames, 1, "scale {scale}, frame {index}: {:?}", stats.full_repaints);
                    }
                }
                previous = Some(pixels);
                if index % 2 == 0 { borrowed = Some(frame); }
            }
        }
    }

    async fn shadow_reports(page: Page, frames: u64) -> Vec<FrameReport> {
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut results = Vec::new();
        for index in 0..frames {
            let frame = session.frame_report_after_seek(index, async |_, _| Ok(())).await.unwrap();
            let report = frame.oracle.unwrap();
            assert_eq!(report.recorded_missed, 0, "frame {index}: {report}");
            results.push(report);
        }
        results
    }

    async fn shadow_fixture(html: &str) -> Page {
        use base64::Engine;
        let mut page = Page::new("paint-records".into(), Arc::new(BrowserContext::new("test".into())));
        page.set_viewport((211., 137.));
        let encoded = base64::engine::general_purpose::STANDARD.encode(html);
        page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
        page
    }

    #[tokio::test]
    async fn recording_covers_boxless_inline_opacity_beside_overflowing_svg() {
        let page = shadow_fixture(include_str!("../../../render-repros/video-recorded-svg-overflow.html")).await;
        let frames = shadow_reports(page, 10).await;
        assert!(frames[9].changed > 0, "{}", frames[9]);
    }

    #[tokio::test]
    async fn recording_covers_generated_counter_text_and_its_shadow() {
        let mut page = page(&GENERATED_PAGE.replace("SEED", "1883")).await;
        page.set_viewport((211., 137.));
        let frames = shadow_reports(page, 14).await;
        assert!(frames[13].changed > 0, "{}", frames[13]);
    }

    async fn assert_recorded_reflow(move_sibling: bool) {
        let fixture = include_str!("../../../render-repros/video-recorded-reflow.html");
        let fixture = fixture.replace("location.hash === '#mover'", if move_sibling { "true" } else { "false" });
        let page = shadow_fixture(&fixture).await;
        let frames = shadow_reports(page, 4).await;
        for frame in &frames[1..] {
            assert!(frame.changed > 0 && frame.recorded_area < 211 * 137, "{frame}");
        }
    }

    #[tokio::test]
    async fn recording_covers_text_moved_by_in_flow_width() {
        assert_recorded_reflow(false).await;
    }

    #[tokio::test]
    async fn recording_covers_reflow_text_when_a_second_box_moves() {
        assert_recorded_reflow(true).await;
    }

    #[tokio::test]
    async fn recorded_replay_updates_reflow_text_and_the_moving_box() {
        let fixture = include_str!("../../../render-repros/video-recorded-reflow.html")
            .replace("location.hash === '#mover'", "true");
        let page = shadow_fixture(&fixture).await;
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        session.layers.use_recorded_damage(true);
        let held = session.frame(0).await.unwrap();
        let prior = held.premultiplied_rgba().to_vec();
        for index in 1..4 {
            let frame = session.frame(index).await.unwrap();
            let report = frame.oracle.unwrap();
            assert!(report.changed > 0, "frame {index}: {report}");
            assert_eq!(report.recorded_missed, 0, "frame {index}: {report}");
            assert_eq!(frame.stats.unwrap().partial_frames, 1, "frame {index}: {report}");
        }
        assert_eq!(held.premultiplied_rgba(), prior);
    }

    #[tokio::test]
    async fn recording_covers_an_untouched_following_flex_item() {
        let mut page = page(r#"
            document.body.innerHTML = '<main style="display:flex"><span></span><b>After</b></main>';
            const [first, second] = document.querySelector('main').children;
            first.style.cssText = 'width:10px;height:20px;background:blue';
            second.style.cssText = 'width:60px;background:orange';
            window.seek = t => { first.style.width = t ? '38px' : '10px'; };
        "#).await;
        page.set_viewport((211., 137.));
        let frames = shadow_reports(page, 2).await;
        assert!(frames[1].changed > 600 && frames[1].recorded_area < 211 * 137, "{}", frames[1]);
    }

    #[tokio::test]
    async fn recording_is_empty_when_an_effect_frame_repeats() {
        let mut page = page(r#"
            document.body.innerHTML = '<p style="opacity:.6;transform:rotate(2deg)">Still</p>';
        "#).await;
        page.set_viewport((211., 137.));
        let frames = shadow_reports(page, 2).await;
        assert_eq!(frames[1].recorded_area, 0, "{}", frames[1]);
    }

    #[tokio::test]
    async fn recording_damages_both_overlapping_boxes_when_they_reorder() {
        let mut page = page(r#"
            document.body.innerHTML = '<div style="position:absolute;width:40px;height:20px;left:10px;top:10px;background:red"></div>'
                + '<div style="position:absolute;width:40px;height:20px;left:30px;top:10px;background:blue"></div>';
            const first = document.body.firstElementChild;
            window.seek = t => { first.style.zIndex = t ? '1' : '0'; };
        "#).await;
        page.set_viewport((211., 137.));
        let frames = shadow_reports(page, 2).await;
        assert_eq!(frames[1].changed, 400, "{}", frames[1]);
        assert!((1_200..2_000).contains(&frames[1].recorded_area), "{}", frames[1]);
    }

    #[tokio::test]
    async fn recording_matches_equal_text_replaced_under_a_mutation_observer() {
        let mut page = page(r#"
            document.body.innerHTML = '<p>Replace me</p>';
            const label = document.querySelector('p'), child = label.firstChild;
            let removed = false;
            new MutationObserver(records => { removed ||= records.some(record => record.removedNodes[0] === child); })
                .observe(label, {childList:true});
            window.seek = async t => {
                if (!t) return;
                label.textContent = 'Replace me';
                await Promise.resolve();
                if (child === label.firstChild || !removed) throw Error('expected an observed replacement');
            };
        "#).await;
        page.set_viewport((211., 137.));
        let frames = shadow_reports(page, 2).await;
        assert_eq!(frames[1].changed, 0, "{}", frames[1]);
        assert_eq!(frames[1].recorded_area, 0, "{}", frames[1]);
    }

    #[tokio::test]
    async fn recording_tracks_the_mask_source_and_composite_operation() {
        let mut page = page(r#"
            document.body.innerHTML = '<div style="width:58px;height:40px;background:#048;position:absolute;left:18px;top:24px"></div>';
            const box = document.body.firstElementChild;
            box.style.maskImage = 'linear-gradient(to right, black, transparent), linear-gradient(to bottom, black, transparent)';
            window.seek = t => {
                if (t >= 2/30) box.style.maskImage = 'linear-gradient(to left, black, transparent), linear-gradient(to bottom, black, transparent)';
                box.style.maskComposite = t >= 1/30 ? 'subtract' : 'add';
            };
        "#).await;
        page.set_viewport((211., 137.));
        let frames = shadow_reports(page, 4).await;
        for frame in &frames[1..3] {
            assert!(frame.changed > 0 && frame.recorded_area < 211 * 137, "{frame}");
        }
        assert_eq!(frames[3].recorded_area, 0, "{}", frames[3]);
    }

    #[tokio::test]
    async fn recording_bounds_ellipsis_ink_when_the_text_changes() {
        let mut page = page(r#"
            document.body.innerHTML = '<p style="width:52px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">An overflowing label</p>';
            const line = document.body.firstElementChild;
            window.seek = t => { line.style.color = t ? 'blue' : 'maroon'; };
        "#).await;
        page.set_viewport((211., 137.));
        let frames = shadow_reports(page, 3).await;
        assert!(frames[1].changed > 0 && frames[1].recorded_area < 211 * 137, "{}", frames[1]);
        assert_eq!(frames[2].recorded_area, 0, "{}", frames[2]);
    }

    #[tokio::test]
    async fn recording_covers_fractionally_transformed_ink() {
        let mut page = page(r#"
            document.body.innerHTML = '<p style="position:absolute;top:12px;left:16px;margin:0;background:orange">Fractional</p>';
            const label = document.querySelector('p');
            window.seek = t => { label.style.transform = t ? 'translate(2.875px, 1.25px)' : 'translate(.125px, .25px)'; };
        "#).await;
        page.set_viewport((211., 137.));
        let frames = shadow_reports(page, 2).await;
        assert!(frames[1].changed > 0 && frames[1].recorded_area < 211 * 137, "{}", frames[1]);
    }

    #[tokio::test]
    async fn generated_pages_and_mutations_match_a_fresh_repaint() {
        let (mut hits, mut partial) = (0, 0);
        for seed in [1u32, 7, 13, 15, 16, 19, 42, 47, 77, 101, 120, 178, 2024, 31337] {
            let mut page = page(&GENERATED_PAGE.replace("SEED", &seed.to_string())).await;
            page.set_viewport((211., 137.));
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            for index in 0..24 {
                let frame = video.frame(index).await.unwrap_or_else(|e| panic!("seed {seed} frame {index}: {e:#}"));
                let shadow = frame.oracle.unwrap();
                assert_eq!(shadow.recorded_missed, 0, "seed {seed} frame {index}: {shadow}");
                let stats = frame.stats.unwrap();
                hits += stats.source_hits;
                partial += u64::from(stats.replay_pixels > 0 && stats.replay_pixels < 211 * 137);
            }
        }
        assert!(hits > 0 && partial > 0, "reused group rasters {hits}, partial frames {partial}");
    }

    #[tokio::test]
    async fn generated_pages_with_an_observer_match_a_fresh_repaint() {
        let observer = "new MutationObserver(() => {}).observe(document.createElement('div'), {childList: true});\n";
        for seed in [262, 463, 726, 1061, 1484, 1487, 1805] {
            let script = observer.to_owned() + &GENERATED_PAGE.replace("SEED", &seed.to_string());
            let mut video = sized_session(&script, 211., 137.).await;
            for index in 0..24 {
                video.frame(index).await.unwrap_or_else(|e| panic!("seed {seed} frame {index}: {e:#}"));
            }
        }
    }

    #[tokio::test]
    async fn replay_includes_the_input_of_a_filtered_backdrop() {
        verify_repaint_fixture(include_str!("../../../render-repros/video-backdrop-filter-damage.html"), 12).await;
    }

    #[tokio::test]
    async fn replay_includes_text_moved_by_a_transparent_inline_box() {
        verify_repaint_fixture(include_str!("../../../render-repros/video-inline-reflow-damage.html"), 6).await;
    }

    #[tokio::test]
    async fn replay_includes_text_moved_by_a_block_in_flow() {
        verify_repaint_fixture(include_str!("../../../render-repros/video-block-reflow-damage.html"), 8).await;
    }

    #[tokio::test]
    async fn replay_includes_text_that_only_boxless_elements_hold() {
        verify_repaint_fixture(include_str!("../../../render-repros/video-boxless-text-flow-damage.html"), 8).await;
    }

    #[tokio::test]
    async fn replay_includes_text_owned_by_a_boxless_inline() {
        verify_repaint_fixture(include_str!("../../../render-repros/video-inline-owner-damage.html"), 6).await;
    }

    async fn verify_repaint_fixture(fixture: &str, frames: u64) {
        use base64::Engine;
        let mut page = page("").await;
        page.set_viewport((211., 137.));
        let encoded = base64::engine::general_purpose::STANDARD.encode(fixture);
        page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for index in 0..frames {
            video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}"));
        }
    }

    async fn sized_session(script: &str, width: f32, height: f32) -> RenderSession {
        let mut page = page(script).await;
        page.set_viewport((width, height));
        RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap()
    }

    #[tokio::test]
    async fn equal_text_class_and_style_writes_leave_every_later_frame_without_damage() {
        let mut video = sized_session(r#"
            document.body.innerHTML = `<section id="card" style="position:absolute;left:4px;top:4px;transform:scale(1.5);transform-origin:0 0">
                <h1 id="title" class="big" style="margin:0;font-size:14px">Booked</h1><p id="count" style="margin:0">14</p></section>`;
            window.seek = t => {
                title.textContent = 'Booked';
                count.textContent = 14;
                card.className = 'card';
                title.className = 'big';
                card.style.opacity = '1';
                card.style.transform = 'scale(1.5)';
                card.style.display = 'block';
            };
        "#, 96., 64.).await;
        for index in 0..30 {
            let frame = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}"));
            let stats = frame.stats.unwrap();
            if index == 0 { continue; }
            assert_eq!(frame.change, FrameChange::Nothing, "frame {index}");
            assert!(stats.full_repaints.is_empty(), "frame {index}: {:?}", stats.full_repaints);
            assert_eq!(stats.frames_without_damage, 1, "frame {index}");
        }
    }

    #[tokio::test]
    async fn each_equal_value_write_leaves_the_frame_unchanged() {
        for (markup, write) in [
            (r#"<p id="e" class="a b">x</p>"#, "e.className = 'a b'"),
            (r#"<p id="e" title="t">x</p>"#, "e.setAttribute('title', 't')"),
            (r#"<p id="e" class="a b">x</p>"#, "e.classList.add('a')"),
            (r#"<p id="e" class="a b">x</p>"#, "e.classList.toggle('a', true); e.classList.toggle('c', false)"),
            (r#"<p id="e" style="color: red;">x</p>"#, "e.style.setProperty('color', 'red')"),
            (r#"<p id="e" style="color: red !important;">x</p>"#, "e.style.setProperty('color', 'red', 'important')"),
            (r#"<p id="e" style="opacity: 0.5;">x</p>"#, "e.style.opacity = '0.5'"),
            (r#"<p id="e" style="color: red; left: 3px;">x</p>"#, "e.style.cssText = 'color: red; left: 3px;'"),
            (r#"<p id="e" data-x="1">x</p>"#, "e.dataset.x = '1'"),
            (r#"<p id="e" hidden="">x</p><p>y</p>"#, "e.hidden = true"),
            (r#"<p id="e">x</p>"#, "e.hidden = false"),
            (r#"<input id="e" value="v">"#, "e.value = 'v'"),
            (r#"<textarea id="e">v</textarea>"#, "e.value = 'v'"),
            (r#"<p id="e">x</p>"#, "e.textContent = 'x'"),
        ] {
            let mut video = sized_session(&format!(
                "document.body.innerHTML = `{markup}`; const e = document.getElementById('e'); window.seek = t => {{ {write}; }};"
            ), 48., 32.).await;
            for index in 0..3 {
                let frame = video.frame(index).await.unwrap_or_else(|e| panic!("{write}, frame {index}: {e:#}"));
                if index > 0 { assert_eq!(frame.change, FrameChange::Nothing, "{write}, frame {index}"); }
            }
        }
    }

    #[tokio::test]
    async fn markup_rewritten_inside_a_hidden_subtree_leaves_frames_without_damage() {
        for (scale, keep) in [(1.0, false), (0.5, false), (1.0, true), (0.5, true)] {
            let mut page = page(r#"
            document.body.innerHTML = `<section style="position:absolute;left:2px;top:2px;transform:scale(1.25);transform-origin:0 0;background:#dfe">
                <b id="state">Booked</b><div id="choice" style="display:none"><button><svg id="icon" width="15" height="15" viewBox="0 0 24 24">
                <path d="m5 12 4.5 4.5L19 7" stroke="currentColor" stroke-width="2"/></svg></button></div></section>`;
            window.seek = t => {
                icon.innerHTML = '<path d="m5 12 4.5 4.5L19 7" stroke="currentColor" stroke-width="2"/>';
                choice.style.display = t >= 0.3 ? 'block' : 'none';
                choice.style.opacity = t >= 0.3 ? '1' : '0';
            };
            "#).await;
            page.set_viewport((96., 64.));
            page.set_device_scale_factor(scale);
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            let mut kept = Vec::new();
            for index in 0..12 {
                let frame = video.frame(index).await.unwrap_or_else(|e| panic!("scale {scale}, frame {index}: {e:#}"));
                let stats = frame.stats.as_ref().unwrap();
                match index {
                    0 => {}
                    9 => assert_ne!(frame.change, FrameChange::Nothing, "scale {scale}"),
                    _ if index < 9 => {
                        assert_eq!(frame.change, FrameChange::Nothing, "scale {scale}, frame {index}: {:?}", stats.full_repaints);
                        assert_eq!(stats.frames_without_damage, 1, "scale {scale}, frame {index}");
                    }
                    _ => {}
                }
                if keep { kept.push(frame); }
            }
        }
    }

    #[tokio::test]
    async fn paint_changes_at_zero_opacity_reuse_the_frame_until_the_element_shows() {
        let mut video = sized_session(r#"
            document.body.innerHTML = '<div id="g" style="position:absolute;left:3px;top:3px;width:20px;height:12px;opacity:0;background:#4a6"></div>'
                + '<p style="position:absolute;left:30px;top:2px;margin:0">x</p>';
            window.seek = t => {
                const i = Math.round(t * 30);
                g.style.background = ['#4a6', '#64a', '#a64', '#46a', '#6a4'][i % 5];
                if (i === 4) g.style.opacity = '0.5';
            };
        "#, 64., 32.).await;
        for index in 0..7 {
            let frame = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}"));
            let stats = frame.stats.unwrap();
            if (1..4).contains(&index) {
                assert_eq!(frame.change, FrameChange::Nothing, "frame {index}: {:?}", stats.full_repaints);
            } else if index >= 4 {
                assert_ne!(frame.change, FrameChange::Nothing, "frame {index}");
            }
        }
    }

    #[tokio::test]
    async fn an_animation_outside_the_node_list_is_repainted() {
        let mut video = sized_session(r#"
            const rule = document.createElement('style');
            rule.textContent = '@keyframes pulse{from{background-color:#c33}to{background-color:#33c}}'
                + '#a{position:absolute;left:2px;top:2px;width:20px;height:12px;animation:pulse 1s linear infinite}';
            document.head.append(rule);
            document.body.innerHTML = '<div id="a"></div>';
        "#, 32., 16.).await;
        for index in 0..6 {
            let frame = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}"));
            if index > 0 { assert_ne!(frame.change, FrameChange::Nothing, "frame {index}"); }
        }
    }

    #[tokio::test]
    async fn a_style_sheet_edit_without_a_node_list_is_repainted() {
        let mut video = sized_session(r#"
            const rule = document.createElement('style');
            document.head.append(rule);
            document.body.innerHTML = '<div style="position:absolute;left:2px;top:2px;width:20px;height:12px" class="tone"></div>';
            window.seek = t => rule.textContent = `.tone{background:${['#c33', '#3c3', '#33c'][Math.round(t * 30) % 3]}}`;
        "#, 32., 16.).await;
        for index in 0..5 {
            let frame = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}"));
            if index > 0 { assert_ne!(frame.change, FrameChange::Nothing, "frame {index}"); }
        }
    }

    #[tokio::test]
    async fn layout_changes_of_a_transparent_positioned_element_reuse_the_frame() {
        let mut video = sized_session(r#"
            document.body.innerHTML = '<p style="margin:0">Hello</p><div id="g" style="position:absolute;left:3px;top:3px;opacity:0;background:#4a6">x</div>';
            window.seek = t => {
                const i = Math.round(t * 30);
                g.textContent = ['x', 'wide text', 'y'][i % 3];
                g.style.left = (3 + i) + 'px';
                if (i === 4) g.style.opacity = '1';
            };
        "#, 64., 32.).await;
        for index in 0..6 {
            let frame = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}"));
            let stats = frame.stats.unwrap();
            if (1..4).contains(&index) {
                assert_eq!(frame.change, FrameChange::Nothing, "frame {index}: {:?}", stats.full_repaints);
            } else if index >= 4 {
                assert_ne!(frame.change, FrameChange::Nothing, "frame {index}");
            }
        }
    }

    #[tokio::test]
    async fn a_transparent_element_that_enters_or_leaves_the_flow_is_repainted() {
        for (from, to) in [("absolute", "static"), ("static", "absolute")] {
            let mut video = sized_session(&format!(r#"
                document.body.innerHTML = '<div style="width:60px;height:20px;background:#eef"><span id="g" style="display:inline-block;'
                    + 'position:{from};width:4px;height:6px;opacity:0;background:red"></span>Hello</div>';
                window.seek = t => {{ if (Math.round(t * 30) >= 2) {{ g.style.position = '{to}'; g.style.width = '20px'; }} }};
            "#), 64., 24.).await;
            for index in 0..4 {
                let frame = video.frame(index).await.unwrap_or_else(|e| panic!("{from} to {to}, frame {index}: {e:#}"));
                if index == 2 { assert_ne!(frame.change, FrameChange::Nothing, "{from} to {to}"); }
            }
        }
    }

    #[tokio::test]
    async fn hidden_growth_that_moves_text_is_repainted() {
        let mut video = sized_session(r#"
            document.body.innerHTML = '<div style="position:absolute;left:2px;top:2px;width:90px;height:20px;background:#eef">'
                + '<span id="s" style="display:inline-block;width:4px;height:6px;opacity:0;background:red"></span>Hello</div>';
            window.seek = t => s.style.width = (4 + Math.round(t * 30) * 5) + 'px';
        "#, 96., 24.).await;
        for index in 0..6 {
            let frame = video.frame(index).await.unwrap_or_else(|e| panic!("frame {index}: {e:#}"));
            if index > 0 { assert_ne!(frame.change, FrameChange::Nothing, "frame {index}"); }
        }
    }

    #[tokio::test]
    async fn an_equal_text_write_compares_the_whole_value() {
        let script = |initial: &str, written: &str| format!(r#"
            document.body.innerHTML = '<span id="s" style="white-space:pre;background:#258;color:#fff;font-size:12px">{initial}</span>';
            window.seek = t => {{ if (t > 0) s.textContent = '{written}'; }};
        "#);
        let mut edited = sized_session(&script("ab", "ab  "), 48., 16.).await;
        let mut written = sized_session(&script("ab  ", "ab  "), 48., 16.).await;
        edited.frame(0).await.unwrap();
        let after = edited.frame(1).await.unwrap();
        let expected = written.frame(0).await.unwrap();
        let width = after.surface.width() as usize;
        if let Some(i) = after.surface.pixels().iter().zip(expected.surface.pixels()).position(|(a, b)| a != b) {
            panic!("pixel ({}, {}) differs: {:?} versus {:?}", i % width, i / width, after.surface.pixels()[i], expected.surface.pixels()[i]);
        }
    }

    #[tokio::test]
    async fn scaled_generated_pages_and_mutations_match_a_fresh_repaint() {
        let seeds = if let Ok(range) = std::env::var("OBSCURA_VIDEO_SEED_RANGE") {
            let (first, last) = range.split_once("..").unwrap();
            (first.parse().unwrap()..=last.parse().unwrap()).collect::<Vec<u32>>()
        } else {
            vec![1, 7, 8, 13, 19, 42, 47, 77, 101, 120, 178, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008]
        };
        let mut totals = [0; 3];
        for seed in seeds {
            let template = if seed <= 1000 { GENERATED_PAGE } else { GENERATED_SVG_AND_GROUP_PAGE };
            let source = template.replace("SEED", &seed.to_string());
            let mut partial = [0; 3];
            let mut native_pairs = [0; 3];
            let mut direct = [0; 3];
            let mut standard_replayed = [false; 24];
            for (slot, scale) in [1.0, 0.5, 0.75].into_iter().enumerate() {
                let mut page = page(&source).await;
                page.set_viewport((211., 137.));
                page.set_device_scale_factor(scale);
                let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
                let mut previous_native = false;
                for (index, standard_partial) in standard_replayed.iter_mut().enumerate() {
                    let frame = session.frame(index as u64).await.unwrap_or_else(|error| panic!("seed {seed}, scale {scale}, frame {index}: {error:#}"));
                    let shadow = frame.oracle.unwrap();
                    assert_eq!(shadow.recorded_missed, 0, "seed {seed} scale {scale} frame {index}: {shadow}");
                    let stats = frame.stats.unwrap();
                    partial[slot] += stats.partial_frames;
                    direct[slot] += stats.direct_scaled_frames;
                    if slot == 0 { *standard_partial = stats.partial_frames > 0; }
                    if stats.replay_pixels > 0 {
                        let native = stats.direct_scaled_frames == 0;
                        native_pairs[slot] += u64::from(native && previous_native && *standard_partial);
                        previous_native = native;
                    }
                }
                if native_pairs[slot] > 0 {
                    assert!(partial[slot] > 0, "seed {seed}, scale {scale}: partial {partial:?}, native pairs {native_pairs:?}, direct {direct:?}");
                }
            }
            for (total, count) in totals.iter_mut().zip(partial) { *total += count; }
            println!("seed {seed} partial {partial:?}, native pairs {native_pairs:?}, direct {direct:?}");
        }
        println!("total partial {totals:?}");
        assert!(totals.iter().all(|&count| count > 0), "partial frames {totals:?}");
    }

    #[tokio::test]
    async fn unscoped_layout_frames_record_why_the_style_probe_declined() {
        let mut page = page(r#"
            document.body.style.cssText='margin:0;background:#123';
            tile.style.cssText='position:absolute;left:4px;top:4px;width:12px;height:12px;background:#e63';
            const rule=document.createElement('style');
            rule.textContent='div[style*="left"]{outline:1px solid #9cf}';
            document.head.append(rule);
            window.seek=t=>{tile.style.left=(4+Math.round(t*90))+'px'};
        "#).await;
        page.set_viewport((128., 64.));
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let (mut declined, mut unscoped) = (0, 0);
        let mut seen = Vec::new();
        for index in 0..5 {
            let stats = video.frame(index).await.unwrap().stats.unwrap();
            declined += stats.probe_declines.get("[style] selector").copied().unwrap_or(0);
            unscoped += stats.unscoped.get("node list dropped by the script runtime: layout preparation: no scoped layout").copied().unwrap_or(0);
            seen.push((stats.probe_declines, stats.unscoped));
        }
        assert!(declined >= 3 && unscoped >= 3, "declined {declined}, unscoped {unscoped}: {seen:?}");
    }

    #[tokio::test]
    async fn filter_argument_changes_replay_the_old_and_new_whole_output() {
        for (filters, area) in [
            (["brightness(1)", "brightness(1.3)"], 16 * 16),
            (["drop-shadow(-8px 0 2px blue)", "drop-shadow(12px 0 2px blue)"], 96 * 96),
        ] {
            let mut page = page(&format!(r#"
                document.body.style.cssText='margin:0;background:#123';
                tile.style.cssText='position:absolute;left:70px;top:70px;width:12px;height:12px;background:#e63';
                const filters = {filters:?};
                window.seek=t=>{{tile.style.filter=filters[Math.round(t*30)%2]}};
            "#)).await;
            page.set_viewport((220., 180.));
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            let mut previous = Vec::new();
            for index in 0..5 {
                let frame = video.frame(index).await.unwrap();
                if index > 0 {
                    assert_eq!(frame.change, FrameChange::Composite);
                    assert_ne!(frame.premultiplied_rgba(), previous.as_slice());
                    assert_eq!(frame.stats.as_ref().unwrap().replay_pixels, area, "{filters:?} frame {index}");
                }
                previous = frame.premultiplied_rgba().to_vec();
            }
        }
    }

    #[tokio::test]
    async fn non_finite_filter_damage_bounds_require_a_full_repaint() {
        let mut page = page(r#"
            document.body.style.cssText='margin:0;background:#123';
            tile.style.cssText='position:absolute;left:90px;top:50px;width:30px;height:30px;background:#acf;'
                + 'filter:drop-shadow(3e38px 0 #005) drop-shadow(-3e38px 0 #500)';
            window.seek=t=>{tile.style.left=(90+Math.round(t*30)*10)+'px'};
        "#).await;
        page.set_viewport((320., 240.));
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for index in 0..3 {
            let stats = video.frame(index).await.unwrap().stats.unwrap();
            if index > 0 {
                assert_eq!(stats.full_repaints.get("non-finite damage bounds"), Some(&1));
                assert_eq!(stats.replay_pixels, 320 * 240);
            }
        }
    }

    #[tokio::test]
    async fn a_group_gaining_a_filter_redraws_the_shadow_of_a_static_descendant() {
        use base64::Engine;
        let mut page = page("").await;
        page.set_viewport((211., 137.));
        let fixture = include_str!("../../../render-repros/video-nested-shadow-damage.html");
        let encoded = base64::engine::general_purpose::STANDARD.encode(fixture);
        page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for index in 0..12 {
            video.frame(index).await.unwrap_or_else(|error| panic!("nested shadow frame {index}: {error:#}"));
        }
    }

    async fn shadowed_card_replays(seek: &str) -> Vec<u64> {
        let mut page = page(&format!(r##"
            document.body.innerHTML = `
                <main id="card" style="position:absolute;left:20px;top:20px;width:160px;height:80px;border-radius:9px;
                    background:linear-gradient(#f4f7f6,#dfe8e4);box-shadow:0 6px 18px rgba(20,40,40,.45)">
                    <p style="position:absolute;left:60px;top:40px;margin:0;font:14px sans-serif;text-shadow:0 2px 6px #345">Room</p>
                    <b id="dot" style="position:absolute;left:10px;top:8px;width:6px;height:6px;background:#168e73"></b>
                    <i style="position:absolute;left:104px;top:44px;width:16px;height:16px;background:#6683bd;filter:drop-shadow(0 2px 3px #000)"></i>
                    <s style="position:absolute;left:130px;top:52px;width:20px;height:12px;background:#c54;filter:blur(2px)"></s>
                </main>`;
            window.seek = {seek};
        "##)).await;
        page.set_viewport((200., 120.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut replayed = Vec::new();
        for index in 0..6 {
            let frame = session.frame(index).await.unwrap_or_else(|error| panic!("shadowed card frame {index}: {error:#}"));
            replayed.push(frame.stats.unwrap().replay_pixels);
        }
        replayed
    }

    #[tokio::test]
    async fn a_small_change_over_unchanged_shadows_replays_only_its_own_ink() {
        let replayed = shadowed_card_replays("t => { const step = Math.round(t * 30), dot = document.getElementById('dot').style; \
            dot.left = (10 + step * 24) + 'px'; dot.top = (8 + step * 10) + 'px'; }").await;
        for (index, &area) in replayed.iter().enumerate().skip(1) {
            assert!(area > 0 && area < 200 * 120 / 20, "frame {index} replayed {area} pixels");
        }
    }

    #[tokio::test]
    async fn changing_the_shadowed_box_replays_its_whole_shadow() {
        let replayed = shadowed_card_replays("t => document.getElementById('card').style.borderRadius = (9 + Math.round(t * 30)) + 'px'").await;
        for (index, &area) in replayed.iter().enumerate().skip(1) {
            assert!(area >= 160 * 80, "frame {index} replayed {area} pixels");
        }
    }

    async fn backdrop_canvas_replays(draw: &str, restyle: &str, frames: u64) -> Vec<(u64, u64)> {
        let mut page = page(&format!(r##"
            document.body.innerHTML = `
                <canvas id="bg" style="position:absolute;left:0;top:0;width:196px;height:116px;border:2px solid #345"></canvas>
                <b id="dot" style="position:absolute;left:10px;top:8px;width:6px;height:6px;background:#168e73"></b>`;
            const canvas = document.getElementById('bg');
            window.seek = t => {{
                const step = Math.round(t * 30);
                canvas.width = 98; canvas.height = 58;
                const ctx = canvas.getContext('2d');
                ctx.fillStyle = '#123'; ctx.fillRect(0, 0, 98, 58);
                {draw}
                {restyle}
            }};
        "##)).await;
        page.set_viewport((200., 120.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut replayed = Vec::new();
        for index in 0..frames {
            let frame = session.frame(index).await.unwrap_or_else(|error| panic!("backdrop canvas frame {index}: {error:#}"));
            let stats = frame.stats.unwrap();
            replayed.push((stats.replay_pixels, stats.full_repaints.values().sum()));
        }
        replayed
    }

    const MOVE_DOT: &str = "document.getElementById('dot').style.left = (10 + step * 24) + 'px';";

    #[tokio::test]
    async fn a_redrawn_canvas_replays_only_its_changed_pixels() {
        let replayed = backdrop_canvas_replays("ctx.fillStyle = '#e83'; ctx.fillRect(10 + step * 4, 30, 6, 6);", MOVE_DOT, 6).await;
        for (index, &(area, _)) in replayed.iter().enumerate().skip(1) {
            assert!(area > 0 && area < 200 * 120 / 10, "frame {index} replayed {area} pixels");
        }
    }

    #[tokio::test]
    async fn a_canvas_whose_pixels_all_change_replays_its_whole_box() {
        let replayed = backdrop_canvas_replays("ctx.fillStyle = step % 2 ? '#e83' : '#38e'; ctx.fillRect(0, 0, 98, 58);", MOVE_DOT, 6).await;
        for (index, &(area, _)) in replayed.iter().enumerate().skip(1) {
            assert!(area >= 200 * 120, "frame {index} replayed {area} pixels");
        }
    }

    #[tokio::test]
    async fn a_restyled_canvas_with_the_same_pixels_replays_its_whole_box() {
        let replayed = backdrop_canvas_replays("", "canvas.style.borderColor = step % 2 ? '#345' : '#c54';", 6).await;
        for (index, &(area, _)) in replayed.iter().enumerate().skip(1) {
            assert!(area >= 200 * 120, "frame {index} replayed {area} pixels");
        }
    }

    #[tokio::test]
    async fn a_canvas_replays_its_changed_pixels_again_after_a_run_of_whole_changes() {
        let replayed = backdrop_canvas_replays("if (step <= 10) { ctx.fillStyle = step % 2 ? '#e83' : '#38e'; ctx.fillRect(0, 0, 98, 58); }
            ctx.fillStyle = '#e83'; ctx.fillRect(10 + step, 30, 6, 6);", MOVE_DOT, 30).await;
        assert!(replayed[2..=10].iter().all(|&(area, _)| area >= 200 * 120), "{replayed:?}");
        for (index, &(area, _)) in replayed.iter().enumerate().skip(28) {
            assert!(area > 0 && area < 200 * 120 / 10, "frame {index} replayed {area} pixels");
        }
    }

    async fn canvas_frames_in(markup: &str, bw: u32, bh: u32) -> Vec<u64> {
        let mut page = page(&format!(r##"
            document.body.innerHTML = `{markup}`;
            const canvas = document.getElementById('bg');
            window.seek = t => {{
                const step = Math.round(t * 30);
                canvas.width = {bw}; canvas.height = {bh};
                const ctx = canvas.getContext('2d');
                ctx.fillStyle = '#123'; ctx.fillRect(0, 0, {bw}, {bh});
                ctx.fillStyle = '#e83'; ctx.fillRect(10 + step * 3, 20, 5, 5);
                document.getElementById('dot').style.left = (10 + step * 24) + 'px';
            }};
        "##)).await;
        page.set_viewport((200., 120.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut out = Vec::new();
        for index in 0..8 {
            let frame = session.frame(index).await.unwrap_or_else(|error| panic!("canvas frame {index}: {error:#}"));
            let stats = frame.stats.unwrap();
            out.push(stats.replay_pixels);
        }
        out
    }

    #[tokio::test]
    async fn canvas_damage_matches_a_full_repaint_under_filters_transforms_and_blends() {
        let dot = r#"<b id="dot" style="position:absolute;left:10px;top:90px;width:6px;height:6px;background:#168e73"></b>"#;
        let cases = [
            ("ancestor blur", format!(r#"<div style="filter:blur(6px);position:absolute;left:0;top:0"><canvas id="bg" style="width:160px;height:80px;display:block"></canvas></div>{dot}"#), 80, 40),
            ("own blur", format!(r#"<canvas id="bg" style="position:absolute;left:4px;top:4px;width:160px;height:80px;filter:blur(5px) drop-shadow(4px 4px 3px red)"></canvas>{dot}"#), 80, 40),
            ("transform cover", format!(r#"<canvas id="bg" style="position:absolute;left:10px;top:10px;width:150px;height:70px;object-fit:cover;object-position:20% 30%;transform:rotate(7deg) scale(1.2)"></canvas>{dot}"#), 80, 50),
            ("backdrop over", format!(r#"<canvas id="bg" style="position:absolute;left:0;top:0;width:160px;height:80px"></canvas><i style="position:absolute;left:20px;top:10px;width:60px;height:40px;backdrop-filter:blur(8px) invert(1)"></i>{dot}"#), 80, 40),
            ("upscaled pixelated", format!(r#"<canvas id="bg" style="position:absolute;left:3px;top:3px;width:190px;height:95px;image-rendering:pixelated"></canvas>{dot}"#), 38, 19),
            ("blend sibling", format!(r#"<canvas id="bg" style="position:absolute;left:0;top:0;width:160px;height:80px"></canvas><i style="position:absolute;left:30px;top:15px;width:70px;height:30px;background:#7af;mix-blend-mode:difference"></i>{dot}"#), 80, 40),
            ("contain small box", format!(r#"<canvas id="bg" style="position:absolute;left:0;top:0;width:60px;height:100px;object-fit:contain;opacity:.6;border-radius:12px"></canvas>{dot}"#), 80, 40),
        ];
        // Each frame is checked against a fresh repaint; a transformed canvas repaints its layer in full.
        for (name, markup, bw, bh) in cases {
            let replayed = canvas_frames_in(&markup, bw, bh).await;
            let last = *replayed.last().unwrap();
            assert!(name == "transform cover" || last < 200 * 120, "{name}: {replayed:?}");
        }
    }

    #[tokio::test]
    async fn a_canvas_redrawn_with_the_same_pixels_needs_no_repaint() {
        let replayed = backdrop_canvas_replays("", "", 6).await;
        for (index, &(area, full)) in replayed.iter().enumerate().skip(1) {
            assert_eq!((area, full), (0, 0), "frame {index}");
        }
    }

    #[tokio::test]
    async fn moving_a_child_replays_both_of_its_shadows() {
        use base64::Engine;
        let mut page = page("").await;
        page.set_viewport((1280., 720.));
        let fixture = include_str!("../../../render-repros/video-filter-damage.html");
        let encoded = base64::engine::general_purpose::STANDARD.encode(fixture);
        page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
        let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for index in 0..24 {
            let frame = video.frame(index).await.unwrap_or_else(|error| panic!("filter fixture frame {index}: {error:#}"));
            if index > 0 {
                let area = frame.stats.unwrap().replay_pixels;
                assert!(area > 0 && area < 1280 * 720, "filter fixture frame {index} replayed {area} pixels");
            }
        }
    }

    #[tokio::test]
    async fn full_repaints_are_counted_under_the_property_that_required_them() {
        for (rule, moved, reason) in [
            ("#tile{filter:url(#tone)}", "tile", "filter that references an SVG filter element"),
            ("#tile{filter:url(#tone)}", "child", "filter that references an SVG filter element"),
            ("#tile{transform:scale(1.1)}#child{filter:url(#tone)}", "child", "filter that references an SVG filter element"),
            ("#tile::after{content:'label';position:absolute;left:2px;top:14px;color:#fff}", "tile", "positioned pseudo-element sized by its text"),
        ] {
            let mut page = page(&format!(r#"
                document.body.style.cssText='margin:0;background:#123';
                const style=document.createElement('style');
                style.textContent="{rule}";
                document.head.append(style);
                document.body.insertAdjacentHTML('beforeend', '<svg width="0" height="0"><filter id="tone"><feGaussianBlur stdDeviation="3 0"/></filter></svg>');
                tile.style.cssText='position:absolute;left:4px;top:30px;width:12px;height:12px;background:#e63';
                const child=document.createElement('div');
                child.id='child';
                child.style.cssText='position:absolute;left:4px;top:2px;width:8px;height:8px;background:#ccc';
                tile.append(child);
                const still=document.createElement('div');
                still.style.cssText='position:absolute;left:70px;top:8px;width:30px;height:20px;background:#ccc;box-shadow:0 2px 6px #000';
                document.body.append(still);
                window.seek=t=>{{{moved}.style.left=(4+Math.round(t*30)*3)+'px'}};
            "#)).await;
            page.set_viewport((128., 64.));
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            let mut counted = 0;
            for index in 0..5 {
                let frame = video.frame(index).await.unwrap();
                counted += frame.stats.unwrap().full_repaints.get(reason).copied().unwrap_or(0);
            }
            assert!(counted >= 3, "{reason}: {counted} full repaints counted");
        }
    }

    #[tokio::test]
    async fn generated_content_does_not_discard_unrelated_cached_groups() {
        for (kind, decl) in [("before", "content:\"\";display:inline-block;width:6px;height:6px;background:#fd7;margin-right:3px"),
            ("after", "content:\"!\";display:inline-block;padding:0 2px;background:#a33")] {
            let mut page = page(&format!(r#"
                document.body.style.cssText='margin:0;background:#222';
                const rule=document.createElement('style');
                rule.textContent='#tile::{kind}{{{decl}}}';
                document.head.append(rule);
                tile.style.cssText='position:absolute;left:4px;top:4px;width:auto;height:20px;font:14px sans-serif;color:white;white-space:nowrap';
                const group=document.createElement('div');
                group.style.cssText='position:absolute;left:83px;top:31px;width:41px;height:29px;background:#3a9;opacity:.6';
                document.body.append(group);
                window.seek=t=>{{tile.textContent='n'.repeat(1+Math.round(t*30)%4)}};
            "#)).await;
            page.set_viewport((160., 96.));
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            let mut hits = 0;
            for index in 0..8 {
                let frame = video.frame(index).await.unwrap();
                if index >= 3 { hits += frame.stats.unwrap().source_hits; }
            }
            assert!(hits > 0, "{kind}: the unchanged group was rasterised again on every frame");
        }
    }

    #[tokio::test]
    async fn a_fading_group_composites_only_its_occupied_pixels() {
        for (width, height, left, top) in [(240u32, 160u32, 30.5, 20.25), (331, 197, 250.75, 151.5)] {
            let mut page = page(&format!(r#"
                document.body.style.cssText='margin:0;background:#123';
                const rule=document.createElement('style');
                rule.textContent='#tile::before{{content:"> ";color:#8ef}}';
                document.head.append(rule);
                tile.style.cssText='position:absolute;left:{left}px;top:{top}px;width:46px;height:18px;font:14px sans-serif;color:#fe8;white-space:nowrap';
                tile.textContent='fade';
                window.seek=t=>{{tile.style.opacity=String(.2+(Math.round(t*30)%5)/8)}};
            "#)).await;
            page.set_viewport((width as f32, height as f32));
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            for index in 0..6 {
                let frame = video.frame(index).await.unwrap();
                let composited = frame.stats.unwrap().group_pixels;
                assert!(composited > 0 && composited < u64::from(width * height) / 8, "frame {index} composited {composited} pixels");
            }
        }
    }

    #[tokio::test]
    async fn moving_vertical_text_matches_a_fresh_repaint() {
        for (mode, orientation) in [("vertical-rl", "mixed"), ("vertical-lr", "upright"), ("sideways-rl", "mixed")] {
            let mut page = page(&format!(r#"
                document.body.style.cssText='margin:0;background:#202a33';
                tile.style.cssText='position:absolute;left:21.5px;top:-6.25px;width:9px;height:11px;white-space:nowrap;font:23px serif;color:#fd7;writing-mode:{mode};text-orientation:{orientation}';
                tile.textContent='Wavy 縦書き';
                window.seek=t=>{{
                    const i=Math.round(t*30);
                    tile.style.transform='translate('+(i%5)*6.5+'px,'+i*4.75+'px)';
                    tile.style.opacity=String(.5+(i%4)/8);
                }};
            "#)).await;
            page.set_viewport((143., 211.));
            let mut video = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            for index in 0..12 {
                video.frame(index).await.unwrap_or_else(|e| panic!("{mode} frame {index}: {e:#}"));
            }
        }
    }

    #[tokio::test]
    async fn fading_centered_glyphs_match_the_full_viewport() {
        let mut page = page(r#"
            document.body.style.cssText='margin:0;background:#0f172a';
            tile.style.cssText="position:absolute;left:96px;right:96px;width:auto;top:930px;height:auto;text-align:center;color:#fbbf24;font:bold 72px 'DejaVu Sans',sans-serif";
            tile.textContent='May was the best month';
            window.seek=t=>{
                const i=Math.round(30*t);
                if(i===4) Object.assign(tile.style,{left:'710px',width:'500px',whiteSpace:'nowrap'});
                tile.style.opacity=Math.min(1,t/.8);
            };
        "#).await;
        page.set_viewport((1920., 1080.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for i in 0..9 { session.frame(i).await.unwrap(); }
    }

    #[tokio::test]
    async fn partial_frames_preserve_rounded_edges_and_held_pictures() {
        for (width, height) in [(257., 191.), (421., 307.)] {
            let mut page = page(r#"
                document.body.style.cssText='margin:0;background:#1e7828;color:#abc';
                tile.style.cssText='position:absolute;left:73.25px;top:49.5px;width:33px;height:29px;background:#174d98;border-radius:50%';
                const label=document.createElement('p');
                label.style.cssText='position:absolute;left:28.5px;top:39.5px;margin:0;font:21px sans-serif';
                label.textContent='overlap';
                const moving=document.createElement('aside');
                moving.style.cssText='position:absolute;left:67px;top:41px;width:8px;height:47px;background:rgba(210,50,27,.65)';
                document.body.append(label,moving);
                window.seek=t=>moving.style.transform='translateX('+Math.round(30*t)*2.5+'px)';
            "#).await;
            page.set_viewport((width, height));
            let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            let held = session.frame(0).await.unwrap();
            let original = held.premultiplied_rgba().to_vec();
            for index in 1..9 {
                let frame = session.frame(index).await.unwrap();
                let stats = frame.stats.unwrap();
                assert!(stats.unanchored_damage_pixels > 0 && stats.replay_pixels < (width * height) as u64 / 3);
                assert_eq!(stats.replay_pixels, stats.unanchored_damage_pixels);
                let expected_copy = if index == 1 { (width * height) as u64 - stats.replay_pixels } else { 0 };
                assert_eq!(stats.copied_previous_pixels, expected_copy);
                assert_eq!(held.premultiplied_rgba(), original);
            }
        }
    }

    #[tokio::test]
    async fn partial_frames_above_clipped_and_rotated_content_match_a_full_repaint() {
        for (width, height, top) in [(263., 211., 6.), (389., 293., 57.)] {
            let mut page = page(&format!(r#"
                document.body.style.cssText='margin:0;background:#20304a;color:#f5e9c8';
                tile.style.cssText='position:absolute;inset:5px 9px 7px 4px;width:auto;height:auto;overflow:hidden;border-radius:23px;background:#3b5d2e';
                const label=document.createElement('p');
                label.style.cssText='position:absolute;left:31.5px;top:{top}px;margin:0;font:19px sans-serif';
                label.textContent='clipped';
                const turned=document.createElement('section');
                turned.style.cssText='position:absolute;left:52px;top:{turned}px;width:61px;height:118px;background:#c0392b;transform:rotate(17deg)';
                const moving=document.createElement('aside');
                moving.style.cssText='position:absolute;left:27px;top:{top}px;width:9px;height:31px;background:rgba(240,200,40,.7)';
                tile.append(label,turned,moving);
                window.seek=t=>moving.style.transform='translateX('+Math.round(30*t)*3.5+'px)';
            "#, turned = top + 12.)).await;
            page.set_viewport((width, height));
            let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            session.frame(0).await.unwrap();
            for index in 1..9 {
                let stats = session.frame(index).await.unwrap().stats.unwrap();
                assert!(stats.replay_pixels > 0 && stats.replay_pixels < (width * height) as u64,
                    "{width}x{height} frame {index}");
                assert_eq!(stats.copied_previous_pixels, 0);
            }
        }
    }

    #[tokio::test]
    async fn partial_frames_keep_overflowing_glyphs_in_separate_damaged_rectangles() {
        for (width, height) in [(277., 203.), (433., 311.)] {
            let mut page = page(r#"
                document.body.style.cssText='margin:0;background:#16213e;color:#e8e1c4';
                tile.style.cssText='position:absolute;left:14px;top:9px;width:41px;height:23px;background:#7a4f9e;border-radius:9px';
                const label=document.createElement('p');
                label.style.cssText='position:absolute;left:6px;top:40px;width:30px;margin:0;font:17px sans-serif;white-space:nowrap';
                label.textContent='overflowing label';
                const first=document.createElement('aside');
                const second=document.createElement('aside');
                first.style.cssText='position:absolute;left:61px;top:44px;width:7px;height:27px;background:rgba(240,90,60,.75)';
                second.style.cssText='position:absolute;left:170px;top:52px;width:11px;height:19px;background:rgba(80,160,250,.75)';
                document.body.append(label,first,second);
                window.seek=t=>{
                    const i=Math.round(30*t);
                    first.style.transform='translateX('+i*2.5+'px)';
                    second.style.transform='translateX('+i*3+'px)';
                };
            "#).await;
            page.set_viewport((width, height));
            let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
            session.frame(0).await.unwrap();
            for index in 1..9 {
                let stats = session.frame(index).await.unwrap().stats.unwrap();
                assert!(stats.replay_pixels > 0 && stats.replay_pixels < (width * height) as u64,
                    "{width}x{height} frame {index}");
                assert_eq!(stats.copied_previous_pixels, 0);
            }
        }
    }

    #[tokio::test]
    async fn moving_a_box_across_stationary_glyphs_preserves_their_position() {
        let mut page = page(r#"
            tile.style.cssText='position:absolute;left:465px;top:100px;width:5px;height:64px;background:#555';
            const label=document.createElement('div');
            label.style.cssText="position:absolute;left:96px;right:96px;width:auto;top:90px;height:auto;text-align:center;font:bold 72px 'DejaVu Sans',sans-serif";
            label.textContent='May was the best month';
            document.body.appendChild(label);
            window.seek=t=>tile.style.transform='translateX('+Math.round(t*90)+'px)';
        "#).await;
        page.set_viewport((1920.,1080.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        session.frame(0).await.unwrap();
        for i in 1..5 {
            let stats = session.frame(i).await.unwrap().stats.unwrap();
            assert!(stats.replay_pixels < 1920 * 1080 / 3);
            assert!(stats.unanchored_damage_pixels > 0 && stats.unanchored_damage_pixels == stats.replay_pixels);
        }
    }

    #[tokio::test]
    async fn a_changed_backdrop_replays_the_intersecting_filter_and_blend_groups() {
        let mut page = page(r#"
            tile.style.cssText='position:absolute;left:16px;top:8px;width:6px;height:16px;background:red';
            const pane=document.createElement('aside');pane.style.cssText='position:absolute;left:20px;top:8px;width:24px;height:16px;backdrop-filter:blur(3px)';
            const blend=document.createElement('aside');blend.style.cssText='position:absolute;left:38px;top:8px;width:12px;height:16px;mix-blend-mode:multiply;background:tan';
            document.body.append(pane,blend);
            window.seek=t=>tile.style.transform='translateX('+(2+Math.round(t*30))+'px)';
        "#).await;
        page.set_viewport((160., 80.));
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        for i in 0..8 {
            let frame = session.frame(i).await.unwrap();
            if i > 0 {
                let area = frame.stats.unwrap().replay_pixels;
                assert!((34*20..160*80/3).contains(&area), "{area}");
            }
        }
    }

    #[tokio::test]
    async fn moved_boxes_damage_both_positions_after_layout() {
        let mut session = session(r#"
            tile.style.cssText = 'position:absolute;width:2px;height:1px;background:red';
            window.seek = t => { tile.style.top = t ? '6px' : '0px'; };
        "#).await;
        session.frame(0).await.unwrap();
        let frame = session.frame(1).await.unwrap();
        assert_eq!(frame.change, FrameChange::Layout);
        let rows: Vec<_> = frame.damage.iter().map(|r| (r.top(), r.bottom())).collect();
        assert_eq!(rows, [(0, 2), (6, 8)]);
    }

    #[tokio::test]
    async fn canvas_changes_survive_an_intervening_geometry_read() {
        let mut session = session(r#"const c=document.createElement('canvas');
            c.width=c.height=8;document.body.replaceChildren(c);
            const ctx=c.getContext('2d');window.seek=t=>{
                ctx.fillStyle=t?'red':'blue';ctx.fillRect(0,0,8,8);c.getBoundingClientRect()
            }"#).await;
        session.frame(0).await.unwrap();
        assert_eq!(session.frame(1).await.unwrap().change, FrameChange::Paint);
    }

    #[tokio::test]
    async fn clip_hook_runs_once_after_the_seek_even_when_pixels_are_reused() {
        let mut session = session("let seeks=0;window.seek=()=>{seeks++}").await;
        for index in 0..3 {
            let frame = session.frame_after_seek(index, async |page, seconds| {
                assert_eq!(seconds, index as f64 / 30.0);
                assert_eq!(page.evaluate_script("seeks")?.as_f64(), Some((index + 1) as f64));
                Ok(())
            }).await.unwrap();
            assert_eq!(frame.change, if index == 0 { FrameChange::Layout } else { FrameChange::Nothing });
        }
    }

    #[tokio::test]
    async fn delayed_seek_uses_the_window_receiver_and_finishes_before_paint() {
        let mut session = session("window.seek=function(t){if(this!==window)throw Error('receiver'); return new Promise(done=>setTimeout(()=>{document.body.style.background=t===0.5?'red':'blue';done()},5))}").await;
        let frame = session.frame(15).await.unwrap();
        assert_eq!(&frame.premultiplied_rgba()[..4], &[255, 0, 0, 255]);
        assert!(
            frame.stats.unwrap().elapsed(FrameStage::Seek) >= std::time::Duration::from_millis(5)
        );
    }

    #[tokio::test]
    async fn rejected_seek_reports_frame_index_and_time() {
        let mut session =
            session("window.seek=t=>t===0.5?Promise.reject(Error('bad timestamp')):undefined")
                .await;
        session.frame(0).await.unwrap();
        let error = format!("{:#}", session.frame(15).await.unwrap_err());
        assert!(
            error.contains("frame 15 at 0.5 s") && error.contains("bad timestamp"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn replacing_dom_and_seeking_out_of_order_preserves_each_picture() {
        let mut session = session("window.seek=t=>{const n=document.createElement('div'); n.style.background=t===0?'red':'blue'; document.body.firstElementChild.replaceWith(n);}").await;
        let first = session.frame(0).await.unwrap();
        let second = session.frame(1).await.unwrap();
        assert_ne!(first.premultiplied_rgba(), second.premultiplied_rgba());
        for i in [1, 0, 0, 1] {
            let expected = if i == 0 { &first } else { &second };
            assert_eq!(
                session.frame(i).await.unwrap().premultiplied_rgba(),
                expected.premultiplied_rgba()
            );
        }
    }

    #[tokio::test]
    async fn ready_is_read_once_and_may_resolve_to_undefined() {
        let mut session = session("let reads=0; Object.defineProperty(window,'READY',{get(){if(++reads>1)throw Error('second read'); return Promise.resolve(undefined)}}); window.seek=t=>{if(reads!==1)throw Error('not ready')}").await;
        session.frame(0).await.unwrap();
        session.frame(1).await.unwrap();
    }

    #[tokio::test]
    async fn ready_can_wait_for_a_font() {
        use base64::Engine;
        let bytes = include_bytes!("../../obscura-render/assets/liberation-sans.ttf");
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        let script = format!(
            r#"
            const face = new FontFace("VideoFixture", "url(data:font/ttf;base64,{encoded})");
            document.fonts.add(face);
            window.READY = new Promise(resolve => setTimeout(resolve, 5))
                .then(() => face.load()).then(() => document.fonts.ready);
            window.seek = () => {{ if (face.status !== 'loaded') throw Error('font pending') }};
        "#
        );
        let mut session = session(&script).await;
        session.frame(0).await.unwrap();
    }

    #[tokio::test]
    async fn invalid_metadata_and_rejected_ready_prevent_capture() {
        for (script, expected) in [
            ("window.DUR=Infinity", "positive finite DUR"),
            ("window.FPS=0", "FPS from 1 through 60"),
            ("window.FPS=61", "FPS from 1 through 60"),
            ("window.seek=0", "seek must be a function"),
            (
                "window.READY=Promise.reject(Error('font unavailable'))",
                "font unavailable",
            ),
        ] {
            let result = RenderSession::new(page(script).await, RenderOptions::default()).await;
            assert!(
                result.err().unwrap().to_string().contains(expected),
                "{script}"
            );
        }
        for fps in [1.0, 15.0] {
            let script = format!("window.FPS={fps}");
            let session = RenderSession::new(page(&script).await, RenderOptions::default()).await.unwrap();
            assert_eq!(session.fps(), fps);
        }
    }

    #[tokio::test]
    async fn failed_capture_after_success_returns_an_error() {
        let mut session = session("").await;
        session.frame(0).await.unwrap();
        session.options.verify_repaint = false;
        session.page.device_scale_factor = 0.0;
        let error = format!("{:#}", session.frame(1).await.unwrap_err());
        assert!(
            error.contains("frame 1 at") && error.contains("frame missing"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn fresh_repaint_detects_stale_style_without_seeking_twice() {
        let mut session =
            session("let seeks=0; window.seek=()=>{if(++seeks>2)throw Error('duplicate seek')}")
                .await;
        session.frame(0).await.unwrap();
        session
            .page
            .with_dom(|dom| {
                let tile = dom.get_element_by_id("tile").unwrap();
                dom.with_node_mut(tile, |node| {
                    node.set_attribute("style", "background:red".into())
                })
                .unwrap();
            })
            .unwrap();
        let error = format!("{:#}", session.frame(1).await.unwrap_err());
        assert!(error.contains("fresh repaint differs at (0, 0)"), "{error}");
    }

    #[tokio::test]
    async fn transparent_capture_returns_premultiplied_rgba() {
        let mut page = page("document.body.style.background='rgba(255,0,0,0.5)'").await;
        page.set_default_background_color_override(Some([0; 4]));
        let mut session = RenderSession::new(page, RenderOptions::default())
            .await
            .unwrap();
        let frame = session.frame(0).await.unwrap();
        assert_eq!((frame.width(), frame.height(), frame.stride()), (8, 8, 32));
        assert_eq!(&frame.premultiplied_rgba()[..4], &[128, 0, 0, 128]);
        assert!(frame.stats.is_none());
    }

    #[tokio::test]
    async fn navigation_during_seek_aborts_the_render() {
        let mut session =
            session("window.seek=()=>{location.href='about:blank';return new Promise(()=>{})}")
                .await;
        let error = format!("{:#}", session.frame(3).await.unwrap_err());
        assert!(
            error.contains("frame 3 at 0.1 s") && error.contains("navigation"),
            "{error}"
        );
    }
}
