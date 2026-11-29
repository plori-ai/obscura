use std::future::{poll_fn, Future};
use std::sync::Arc;
use std::time::Instant;
use obscura_js::frame_stats::StageClock;
pub use obscura_js::ops::FrameChange;
use obscura_js::ops::FrameKey;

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
}

#[derive(Debug)]
pub struct VideoFrame {
    surface: Arc<obscura_js::Pixmap>,
    pub change: FrameChange,
    pub damage: Vec<obscura_js::damage::DamageRect>,
    pub stats: Option<FrameStats>,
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
        Ok(Self {
            page,
            options,
            duration,
            fps,
            frames,
            failed: false,
            layers: Default::default(),
            buffers: Default::default(),
            previous: None,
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
        let seconds = index as f64 / self.fps;
        let result = self.capture(index, seconds, update).await;
        if result.is_ok() { self.failed = false; }
        result.with_context(|| {
            let time = format!("{seconds:.7}");
            format!("frame {index} at {} s", time.trim_end_matches('0').trim_end_matches('.'))
        })
    }

    async fn capture(
        &mut self, index: u64, seconds: f64,
        update: impl AsyncFnOnce(&mut VideoResources<'_>, f64) -> Result<()>,
    ) -> Result<VideoFrame> {
        ensure!(!self.failed, "render session has already failed");
        self.failed = true;
        ensure!(index < self.frames, "frame is outside the page duration");
        let mut stats = self.options.measure.then(FrameStats::default);
        let js = self
            .page
            .js
            .as_mut()
            .context("page has no execution context")?;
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
                ensure!(!self.page.has_pending_render_resources(), "frame resources did not settle before the deadline");
                Ok::<_, anyhow::Error>(())
            },
        )
        .await?;
        ensure!(
            !self.page.has_pending_navigation(),
            "page requested navigation"
        );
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
        let fresh = self
            .options
            .verify_repaint
            .then(|| self.page.video_surface(region, true, None))
            .transpose()
            .map_err(|err| anyhow!("fresh repaint failed: {err:?}"))?;
        let cacheable = key.is_some();
        if cacheable && change != FrameChange::Nothing {
            previous = previous.and_then(|frame| self.buffers.offer_previous(frame));
        }
        let paint_nodes = self.page.js.as_ref().and_then(|js| js.take_video_paint_nodes());
        let scoped = old_key.zip(key).is_some_and(|(old, new)| old.same_paint_context(new));
        self.layers.begin(change, cacheable, paint_nodes.as_deref().filter(|_| scoped));
        let mut paint = || self.page.video_surface(region, false, cacheable.then_some((&mut self.layers, previous.as_deref(), &mut self.buffers)));
        let surface = match retained {
            Some(pixels) => pixels,
            None => {
                let result = if let Some(totals) = &mut stats {
                    let (result, raster) = measure(FrameStage::Primitive, paint);
                    totals.accumulate(&raster);
                    result
                } else { paint() };
                Arc::new(result.map_err(|err| anyhow!("frame missing: {err:?}"))?)
            }
        };
        if let Some(fresh) = fresh {
            ensure!(
                fresh.width() == surface.width() && fresh.height() == surface.height(),
                "fresh repaint dimensions differ"
            );
            if let Some(i) = surface
                .pixels()
                .iter()
                .zip(fresh.pixels())
                .position(|(a, b)| a != b)
            {
                let width = surface.width() as usize;
                anyhow::bail!(
                    "fresh repaint differs at ({}, {}): {:?} versus {:?}",
                    i % width,
                    i / width,
                    surface.pixels()[i],
                    fresh.pixels()[i]
                );
            }
        }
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
            stats.damage_pixels = damage.iter().map(|r| u64::from(r.width()) * u64::from(r.height())).sum();
        }
        self.previous = Some((key, Arc::clone(&surface)));
        if let Some(pixmap) = previous.and_then(|previous| Arc::try_unwrap(previous).ok()) {
            self.buffers.recycle(pixmap);
        } else {
            self.buffers.recycle_previous();
        }
        Ok(VideoFrame { surface, change, damage, stats })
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
            ("window.FPS=23", "FPS from 24 through 60"),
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
