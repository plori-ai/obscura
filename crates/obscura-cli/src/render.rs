use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use obscura_js::frame_stats::StageClock;
use clap::{Args, ValueEnum};
use obscura_browser::{BrowserContext, CaptureRegion, FrameChange, FrameStage, FrameStats, Page, RenderOptions, RenderSession, VideoFrame};
use serde_json::{json, Value};
use url::Url;

use crate::{render_guard, video_check, video_media, video_output, video_stills, video_text};

#[derive(Clone, Copy, ValueEnum, PartialEq)]
pub enum Quality {
    Standard,
    Draft,
}

#[derive(Clone, Copy, ValueEnum, PartialEq)]
pub enum FrameRate {
    /// Encode every frame at the page frame rate.
    Constant,
    /// Omit a frame whose encoder input equals the last frame written; the
    /// earlier frame is shown longer.
    Variable,
}

const DEFAULT_FRAME_RATE: FrameRate = FrameRate::Constant;

#[derive(Args)]
#[command(
    about = "Render a local seekable HTML page to H.264 video at 1 to 60 fps",
    after_help = "Set window.AUDIO to an AudioBuffer or a promise of one. After READY, the renderer mixes the buffer from page time zero with any declared audio tracks.\n\nExample: obscura render render-repros/video-seek.html out.mp4 --width 1920 --height 1080"
)]
pub struct RenderArgs {
    #[arg(value_name = "INPUT")]
    input: PathBuf,
    #[arg(value_name="OUT.mp4", required_unless_present_any=["stills","check"], conflicts_with_all=["stills","check"])]
    output: Option<PathBuf>,
    #[arg(
        long,
        conflicts_with = "check",
        help = "Extract a JPEG contact sheet from INPUT video"
    )]
    stills: bool,
    #[arg(long, help = "Check the page contract and seek order")]
    check: bool,
    #[arg(long, requires = "check", help = "Inspect text layout on every frame, including one-frame changes")]
    all_frames: bool,
    #[arg(
        long,
        requires = "stills",
        value_delimiter = ',',
        help = "Still times in seconds"
    )]
    at: Vec<f64>,
    #[arg(
        long,
        requires = "stills",
        help = "Contact sheet path (default sheet.jpg)"
    )]
    out: Option<PathBuf>,
    #[arg(long, default_value_t = 1920, conflicts_with = "stills")]
    width: u32,
    #[arg(long, default_value_t = 1080, conflicts_with = "stills")]
    height: u32,
    #[arg(long, value_enum, default_value="standard", conflicts_with_all=["stills","check"])]
    quality: Quality,
    #[arg(
        long,
        value_enum,
        default_value_t = DEFAULT_FRAME_RATE,
        conflicts_with_all = ["stills", "check"],
        help = "Encode every frame (constant, the default), or omit a frame identical to the one before and show the earlier one longer (variable; long holds can bring the average rate below the 23 fps some upload services require)"
    )]
    frame_rate: FrameRate,
    #[arg(long, default_value_t=0.0, conflicts_with_all=["stills","check"], help="Inclusive page time in seconds")]
    from: f64,
    #[arg(long, conflicts_with_all=["stills","check"], help="Exclusive page time in seconds")]
    to: Option<f64>,
    #[arg(
        long,
        conflicts_with_all = ["check", "stills"],
        help = "Print mean stage times and reuse counts, plus thread and child CPU statistics on Linux"
    )]
    stats: bool,
    #[arg(
        long,
        conflicts_with = "stills",
        help = "Compare each delivered frame with a fresh repaint and its encoder input with a full conversion, and print each frame’s RGBA hash and paint damage comparison"
    )]
    oracle: bool,
    #[arg(
        long,
        conflicts_with = "stills",
        help = "Load fonts from this directory (repeatable)"
    )]
    font_dir: Vec<PathBuf>,
}

pub struct Failure {
    code: &'static str,
    message: String,
    fields: Value,
}

pub type Outcome = Result<Value, Failure>;

impl Failure {
    pub fn new(code: &'static str, message: impl std::fmt::Display) -> Self {
        Self {
            code,
            message: message.to_string(),
            fields: json!({}),
        }
    }
    pub fn usage(m: impl std::fmt::Display) -> Self {
        Self::new("usage", m)
    }
    pub fn encode(m: impl std::fmt::Display) -> Self {
        Self::new("encode_failed", m)
    }
    pub fn missing(m: impl std::fmt::Display) -> Self {
        Self::new("page_not_found", m)
    }
}

fn first_frame(time: f64, fps: f64) -> u64 {
    let candidate = (time * fps).floor() as u64;
    candidate + u64::from((candidate as f64 / fps) < time)
}

fn same_path(a: &Path, b: &Path) -> bool {
    fn resolved(p: &Path) -> Option<PathBuf> {
        p.canonicalize().ok().or_else(|| {
            let parent = p
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            Some(parent.canonicalize().ok()?.join(p.file_name()?))
        })
    }
    resolved(a).is_some_and(|left| Some(left) == resolved(b))
}

struct Capture {
    session: RenderSession,
    clips: Vec<video_media::Clip>,
}

impl Capture {
    async fn frame(&mut self, index: u64, require_delivery_match: bool) -> Result<VideoFrame, Failure> {
        let fps = self.session.fps();
        let clips = &mut self.clips;
        let update = async |page: &mut obscura_browser::VideoResources<'_>, seconds| {
            for clip in clips { clip.update(page, seconds, fps).await.map_err(|e| e.context("clip update"))?; }
            Ok(())
        };
        let result = if require_delivery_match {
            self.session.frame_after_seek(index, update).await
        } else {
            self.session.frame_report_after_seek(index, update).await
        };
        result.map_err(|error| {
            let code = if error.chain().any(|e| e.to_string() == "clip update") { "clip_failed" }
                else if error.chain().any(|e| {
                    let m = e.to_string();
                    m.starts_with("frame missing") || m.starts_with("fresh repaint")
                }) { "frame_missing" } else { "seek_failed" };
            Failure::new(code, format!("{error:#}"))
        })
    }
}

fn inspect_page(page: &mut Page, args: &RenderArgs, found: &mut Vec<Value>) {
    let size = page.evaluate(r#"(() => {
        const doc = document.scrollingElement;
        const style = getComputedStyle(doc);
        const clipped = v => v === 'hidden' || v === 'clip';
        const bounds = [clipped(style.overflowX || style.overflow) && !doc.scrollLeft ? innerWidth : doc.scrollWidth,
                        clipped(style.overflowY || style.overflow) && !doc.scrollTop ? innerHeight : doc.scrollHeight];
        for (const el of [doc, document.body]) {
            if (!el) continue;
            const css = getComputedStyle(el), box = el.getBoundingClientRect();
            for (const [i,axis,viewport] of [[0,'width',innerWidth],[1,'height',innerHeight]])
                if (bounds[i] === viewport && css[axis] && css[axis] !== 'auto') bounds[i] = Math.round(box[axis]);
        }
        return bounds;
    })()"#);
    if size != json!([args.width, args.height]) {
        video_check::add(
            found,
            "size_mismatch",
            format!(
                "The document measures {} by {} CSS pixels.",
                size[0], size[1]
            ),
            None,
        );
    }
    if page.evaluate("!!document.querySelector('video')") == true {
        video_check::add(
            found,
            "video_element",
            "The page contains a video element.".into(),
            None,
        );
    }
}

fn network_finding(page: &mut Page, found: &mut Vec<Value>) {
    page.sync_js_network_events();
    let mut urls: Vec<String> = page.network_events.iter().map(|e| e.url.clone()).collect();
    urls.extend(page.js.as_ref().map(|js| js.fetched_urls()).unwrap_or_default());
    for url in urls.iter().filter(|url| video_check::is_network(url)) {
        video_check::add_network(found, url, format!("The page requested {url}."), None);
    }
}

async fn page_command(
    args: &RenderArgs,
    path: &Path,
    fields: &mut Value,
    found: &mut Vec<Value>,
    started: Instant,
) -> Outcome {
    let url = Url::from_file_path(path).map_err(|_| Failure::missing("invalid page path"))?;
    let mut context = BrowserContext::new("video".into());
    context.set_allow_file_access(true);
    let mut page = Page::new("video".into(), Arc::new(context));
    page.set_viewport((args.width as f32, args.height as f32));
    let draft = args.quality == Quality::Draft;
    if draft {
        page.set_device_scale_factor(0.5);
    }
    page.set_network_offline(true);
    page.enable_video_webgl();
    page.set_network_reporting_enabled(args.check);
    page.navigate(url.as_str())
        .await
        .map_err(|e| Failure::new("engine_failed", format!("The page could not be loaded: {e:#}")))?;
    if args.check {
        network_finding(&mut page, found);
    }
    let options = RenderOptions { measure: args.stats, verify_repaint: args.oracle };
    let session = if args.check { RenderSession::new(page, options).await }
        else { RenderSession::new_sequential(page, options).await };
    let mut session = session.map_err(|e| {
            let message = e.to_string();
            let metadata = ["DUR must", "FPS must", "expected positive finite DUR", "seek must", "frame count"];
            Failure::new(if metadata.iter().any(|m| message.starts_with(m)) { "contract" } else { "not_ready" }, e)
        })?;
    let duration = session.duration();
    let fps = session.fps();
    let total = session.frame_count();
    let page = session.page_mut();
    let end = args.to.unwrap_or(duration);
    if args.from >= end || end > duration {
        return Err(Failure::usage("interval outside page duration"));
    }
    let first = first_frame(args.from, fps);
    let stop = first_frame(end, fps);
    if first >= stop {
        return Err(Failure::usage("selected interval contains no frames"));
    }
    if args.check {
        fields["duration_s"] = duration.into();
        fields["fps"] = fps.into();
        fields["frames"] = total.into();
        inspect_page(page, args, found);
        network_finding(page, found);
    }
    let clips = video_media::clips(page, &url, args.stats)
        .map_err(|e| Failure::new("clip_failed", format!("{e:#}")))?;
    let tracks = video_media::tracks(page, &url)
        .map_err(|e| Failure::new("audio_failed", format!("{e:#}")))?;
    let audio = page.js.as_mut().ok_or_else(|| Failure::new("audio_failed", "missing page runtime"))?
        .video_audio().await.map_err(|e| Failure::new("audio_failed", e))?;
    let has_audio = audio.is_some() || !tracks.is_empty();
    let size = if draft {
        (args.width.div_ceil(2), args.height.div_ceil(2))
    } else {
        (args.width, args.height)
    };
    let region = CaptureRegion::with_output_size(
        0.0,
        0.0,
        page.viewport.0,
        page.viewport.1,
        page.device_scale_factor,
        size.0,
        size.1,
    );
    obscura_js::validate_capture_region(region).map_err(|e| {
        Failure::new(
            "frame_missing",
            format!("frame {first}: invalid capture region ({e:?})"),
        )
    })?;
    let mut capture = Capture { session, clips };
    if args.check {
        let a = total / 4;
        let b = 3 * total / 4;
        let mut observed = std::collections::HashMap::new();
        for index in [a, b, b, a, a, b] {
            let frame = match capture.frame(index, true).await {
                Ok(frame) => frame,
                Err(error) => {
                    network_finding(capture.session.page_mut(), found);
                    return Err(error);
                }
            };
            let pixels = frame.premultiplied_rgba();
            if observed
                .entry(index)
                .or_insert_with(|| pixels.to_vec())
                .as_slice()
                != pixels
            {
                video_check::add(
                    found,
                    "nondeterministic",
                    format!(
                        "Repeated seeks to {} s gave different pictures.",
                        index as f64 / fps
                    ),
                    None,
                );
            }
        }
        let page = capture.session.page_mut();
        if let Some(js) = &mut page.js {
            js.run_event_loop_bounded(50).await.map_err(|e| Failure::new("seek_failed", e))?;
        }
        network_finding(page, found);
        if !found.is_empty() {
            return Err(Failure::new(
                "contract",
                format!("Page check found {} issue(s).", found.len()),
            ));
        }
        // The text layout does not depend on the pictures of the clips.
        capture.clips.clear();
        if args.all_frames {
            let mut check = video_text::FrameCheck::default();
            for index in 0..total {
                let page = capture.session.seek_for_layout(index).await
                    .map_err(|e| Failure::new("seek_failed", format!("frame {index}: {e:#}")))?;
                if !check.observe(index, page) { break; }
            }
            check.finish(fields, fps);
            fields["ok"] = true.into();
            return Ok(fields.clone());
        }
        let mut text = video_text::TextLayout::default();
        let started = Instant::now();
        for index in video_text::sample_frames(total, fps) {
            if started.elapsed() > video_text::BUDGET {
                text.stop(index as f64 / fps);
                break;
            }
            capture.frame(index, true).await?;
            text.observe(index as f64 / fps, capture.session.page_mut());
        }
        fields["warnings"] = text.warnings().into();
        fields["ok"] = true.into();
        return Ok(fields.clone());
    }

    let frames = stop - first;
    let duration = frames as f64 / fps;
    let out = args.output.as_ref().unwrap();
    let temp = video_output::destination().map_err(Failure::encode)?;
    let silent = has_audio
        .then(tempfile::NamedTempFile::new)
        .transpose()
        .map_err(Failure::encode)?;
    let video = silent.as_ref().unwrap_or(&temp);
    let frame_error = |i, msg: String| Failure::encode(format!("frame {i}: {msg}"));
    let timing = match args.frame_rate {
        FrameRate::Constant => video_output::Timing::Constant,
        FrameRate::Variable => video_output::Timing::Variable { first, last: stop - 1 },
    };
    let variable = args.frame_rate == FrameRate::Variable;
    let mut encoder = video_output::start_encoder(video.path(), size, fps, draft, args.stats, timing)
        .map_err(|e| frame_error(first, format!("{e:#}")))?;
    let mut planes = video_output::Planes::new(size.0, size.1).map_err(Failure::encode)?;
    let mut check = args.oracle.then(|| video_output::Planes::new(size.0, size.1)).transpose().map_err(Failure::encode)?;
    let whole = [obscura_js::damage::DamageRect::from_xywh(0, 0, size.0, size.1).ok_or_else(|| Failure::encode("invalid frame size"))?];
    let mut totals = FrameStats::default();
    let mut classes = [0u64; 4];
    let mut converted = 0;
    let mut recorded_misses = 0;
    let mut oracle_failure = None;
    for index in first..stop {
        let mut frame = capture.frame(index, false).await?;
        if args.oracle {
            use sha2::{Digest, Sha256};
            eprintln!("frame {index} rgba-sha256 {:x}", Sha256::digest(frame.premultiplied_rgba()));
        }
        if let Some(report) = frame.oracle {
            eprintln!("frame {index} paint damage {report}");
            recorded_misses += report.recorded_missed;
            if oracle_failure.is_none() {
                if let Err(error) = frame.verify_oracle_delivery() {
                    let time = format!("{:.7}", index as f64 / fps);
                    let time = time.trim_end_matches('0').trim_end_matches('.');
                    oracle_failure = Some(Failure::new("frame_missing", format!("frame {index} at {time} s: {error}")));
                }
            }
        }
        let mut times = frame.stats.take().unwrap_or_default();
        classes[frame.change as usize] += 1;
        let mut changed = false;
        if frame.change != FrameChange::Nothing {
            let start = args.stats.then(StageClock::now);
            changed = planes
                .convert(frame.premultiplied_rgba(), &frame.damage, variable)
                .map_err(|e| frame_error(index, e.to_string()))?;
            converted += 1;
            if let Some(start) = start {
                times.record_since(FrameStage::Convert, &start);
            }
        }
        if let Some(check) = &mut check {
            check.convert(frame.premultiplied_rgba(), &whole, false).map_err(|e| frame_error(index, e.to_string()))?;
            if !check.same_bytes(&planes) && oracle_failure.is_none() {
                oracle_failure = Some(frame_error(index, "encoder input differs from a full conversion of the frame".into()));
            }
        }
        let start = args.stats.then(StageClock::now);
        encoder
            .send(&planes, index, changed)
            .map_err(|e| frame_error(index, e.to_string()))?;
        if let Some(start) = start {
            times.record_since(FrameStage::Write, &start);
            totals.accumulate(&times);
        }
    }
    let capacity = encoder.pipe_capacity;
    let written = encoder.written;
    let drain = args.stats.then(StageClock::now);
    encoder
        .finish()
        .map_err(|e| frame_error(stop - 1, e.to_string()))?;
    if let Some(start) = drain {
        totals.record_since(FrameStage::EncoderDrain, &start);
    }
    if video.as_file().metadata().map_err(Failure::encode)?.len() == 0 {
        return Err(frame_error(
            stop - 1,
            "ffmpeg produced an empty video".into(),
        ));
    }
    if args.stats {
        if let Some(bytes) = capacity { eprintln!("encoder pipe {bytes} bytes"); }
        let [nothing, composite, paint, layout] = classes;
        eprintln!("frames {frames}, reused {nothing}, converted {converted}, written {written}");
        eprintln!("source rasters {} hits {} peak entries {} peak bytes {} damaged pixels {}",
            totals.source_rasters, totals.source_hits, totals.cached_layers, totals.cache_bytes, totals.damage_pixels);
        eprintln!("svg trees parsed {}", totals.svg_trees_parsed);
        eprintln!("svg rasters rendered {} pixels {} reused {} not stored {}",
            totals.svg_rasters_rendered, totals.svg_raster_pixels, totals.svg_rasters_reused, totals.svg_rasters_not_stored);
        eprintln!("{}", totals.svg_split_summary());
        eprintln!("replayed pixels {}", totals.replay_pixels);
        eprintln!("copied previous pixels {}", totals.copied_previous_pixels);
        if args.quality == Quality::Draft {
            eprintln!("directly scaled frames {}", totals.direct_scaled_frames);
        }
        eprintln!("unanchored damage pixels {}", totals.unanchored_damage_pixels);
        if totals.recording.frames > 0 { eprintln!("paint damage totals {}", totals.recording); }
        eprintln!("composited group pixels {}", totals.group_pixels);
        let reasons: Vec<_> = totals.full_repaints.iter().map(|(reason, count)| format!("{reason} {count}")).collect();
        eprintln!("full repaints by reason: {}", if reasons.is_empty() { "none".to_string() } else { reasons.join(", ") });
        for (label, map) in [("unscoped layout changes by reason", &totals.unscoped), ("style probe declines", &totals.probe_declines)] {
            let rows: Vec<_> = map.iter().map(|(reason, count)| format!("{reason} {count}")).collect();
            eprintln!("{label}: {}", if rows.is_empty() { "none".to_string() } else { rows.join(", ") });
        }
        eprintln!("change\tnothing {nothing}\tcomposite {composite}\tpaint {paint}\tlayout {layout}");
        eprint!("{}", totals.layer_totals());
        eprint!("{}", totals.mean_frame_times(frames));
        #[cfg(target_os = "linux")]
        video_output::print_engine_usage();
    }
    if let Some(error) = oracle_failure { return Err(error); }
    if recorded_misses > 0 {
        return Err(Failure::encode(format!("recorded damage missed {recorded_misses} changed pixels")));
    }
    if has_audio {
        video_output::mix(
            &tracks,
            audio.as_ref(),
            video.path(),
            temp.path(),
            first as f64 / fps,
            duration,
        )
        .map_err(|e| Failure::new("audio_failed", e))?;
    }
    let bytes = temp.as_file().metadata().map_err(Failure::encode)?.len();
    video_output::publish(temp, out).map_err(Failure::encode)?;
    Ok(
        json!({"ok":true,"frames":frames,"duration_s":duration,"width":size.0,"height":size.1,
        "wall_s":started.elapsed().as_secs_f64(),"out":out,"out_bytes":bytes,"audio":has_audio}),
    )
}

async fn execute(args: RenderArgs) -> Outcome {
    let started = Instant::now();
    if args.width == 0
        || args.height == 0
        || !args.from.is_finite()
        || args.from < 0.0
        || args.to.is_some_and(|t| !t.is_finite() || t <= args.from)
        || args.at.iter().any(|&t| !t.is_finite() || t < 0.0)
    {
        return Err(Failure::usage("invalid dimensions or time interval"));
    }
    let sheet = args
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("sheet.jpg"));
    let output = if args.stills {
        Some(&sheet)
    } else {
        args.output.as_ref()
    };
    if output.is_some_and(|out| same_path(&args.input, out)) {
        return Err(Failure::usage("choose a different output path"));
    }
    let timeout = std::env::var("OBSCURA_RENDER_TIMEOUT_S")
        .ok()
        .as_deref()
        .unwrap_or("1800")
        .parse::<f64>()
        .ok()
        .and_then(|s| Duration::try_from_secs_f64(s).ok())
        .filter(|t| !t.is_zero())
        .ok_or_else(|| Failure::usage("OBSCURA_RENDER_TIMEOUT_S must be positive and finite"))?;
    if let Some(status) = render_guard::supervise(output.map(PathBuf::as_path), timeout)? {
        std::process::exit(status.code().unwrap_or(1));
    }
    if args.stills {
        return video_stills::run(&args.input, &sheet, &args.at);
    }
    let mut fields = if args.check {
        json!({"duration_s":null,"fps":null,"frames":null,"findings":[],"warnings":[]})
    } else {
        json!({})
    };
    let mut found = Vec::new();
    let result = async {
        let path = args.input.canonicalize().map_err(Failure::missing)?;
        if !path.is_file() {
            return Err(Failure::missing("input is not a file"));
        }
        if args.check {
            found = video_check::static_findings(&path).map_err(|e| Failure::new("contract", e))?;
        }
        super::configure_font_directories(&args.font_dir)
            .map_err(|e| Failure::new("engine_failed", format!("The fonts in --font-dir could not be registered: {e:#}")))?;
        page_command(&args, &path, &mut fields, &mut found, started).await
    }
    .await;
    if args.check {
        fields["findings"] = found.into();
    }
    result.map_err(|mut e| {
        e.fields = fields;
        e
    })
}

pub async fn run(args: RenderArgs) {
    match execute(args).await {
        Ok(value) => println!("{value}"),
        Err(e) => {
            let mut fields = e.fields;
            fields["ok"] = false.into();
            fields["error"] = json!({"code":e.code,"message":e.message});
            println!("{fields}");
            std::process::exit(if e.code == "usage" { 2 } else { 1 });
        }
    }
}
