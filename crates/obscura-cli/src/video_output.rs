use std::io::{self, BufRead, BufReader, IoSlice, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use anyhow::{ensure, Context, Result};
use tempfile::NamedTempFile;
use obscura_js::damage::DamageRect;
use yuv::{
    YuvChromaSubsampling, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
};

pub struct Planes {
    image: YuvPlanarImageMut<'static, u8>,
    opaque: Vec<u8>,
    candidate: Option<YuvPlanarImageMut<'static, u8>>,
}

impl Planes {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        let pixels = u64::from(width) * u64::from(height);
        ensure!(
            width > 0
                && height > 0
                && width <= obscura_js::MAX_CAPTURE_DIMENSION
                && height <= obscura_js::MAX_CAPTURE_DIMENSION
                && pixels <= obscura_js::MAX_CAPTURE_PIXELS,
            "invalid frame size {width} by {height}"
        );
        Ok(Self {
            image: YuvPlanarImageMut::alloc(width, height, YuvChromaSubsampling::Yuv420),
            opaque: Vec::new(),
            candidate: None,
        })
    }

    /// With `detect`, returns whether any plane byte changed; otherwise `true`.
    pub fn convert(&mut self, pixels: &[u8], damage: &[DamageRect], detect: bool) -> Result<bool> {
        let width = self.image.width;
        let height = self.image.height;
        let stride = width as usize * 4;
        ensure!(pixels.len() == stride * height as usize, "incomplete RGBA frame");
        let mut rows: Vec<_> = damage.iter().map(|rect| {
            let top = rect.top().clamp(0, height as i32) as u32 & !1;
            let bottom = (rect.bottom().clamp(0, height as i32) as u32).next_multiple_of(2).min(height);
            top..bottom
        }).filter(|range| !range.is_empty()).collect();
        rows.sort_unstable_by_key(|range| range.start);
        let mut rows = rows.into_iter().peekable();
        let mut changed = !detect;
        while let Some(mut band) = rows.next() {
            while let Some(next) = rows.next_if(|range| range.start <= band.end) {
                band.end = band.end.max(next.end);
            }
            let mut y = band.start;
            while !changed && y < band.end {
                let end = (y + 2).min(band.end);
                let scratch = self.candidate.get_or_insert_with(|| {
                    YuvPlanarImageMut::alloc(width, height.min(2), YuvChromaSubsampling::Yuv420)
                });
                let mut candidate = plane_rows(scratch, 0, end - y);
                let mut target = plane_rows(&mut self.image, y, end);
                Self::convert_band(&mut candidate, &mut self.opaque, &pixels[y as usize * stride..end as usize * stride])?;
                changed = planes_of(&candidate) != planes_of(&target);
                if changed {
                    target.y_plane.borrow_mut().copy_from_slice(candidate.y_plane.borrow());
                    target.u_plane.borrow_mut().copy_from_slice(candidate.u_plane.borrow());
                    target.v_plane.borrow_mut().copy_from_slice(candidate.v_plane.borrow());
                }
                y = end;
            }
            if y < band.end {
                let mut target = plane_rows(&mut self.image, y, band.end);
                Self::convert_band(&mut target, &mut self.opaque, &pixels[y as usize * stride..band.end as usize * stride])?;
            }
        }
        Ok(changed)
    }

    fn planes(&self) -> [&[u8]; 3] {
        planes_of(&self.image)
    }

    pub fn same_bytes(&self, other: &Self) -> bool {
        self.planes() == other.planes()
    }

    fn convert_band(image: &mut YuvPlanarImageMut<'_, u8>, opaque: &mut Vec<u8>, pixels: &[u8]) -> Result<()> {
        let (blocks, tail) = pixels.as_chunks::<64>();
        let all_opaque = blocks.iter().all(|block| {
            block.chunks_exact(4).fold(255, |mask, pixel| mask & pixel[3]) == 255
        }) && tail.chunks_exact(4).all(|pixel| pixel[3] == 255);
        let rgb = if !all_opaque {
            opaque.clear();
            opaque.extend_from_slice(pixels);
            for p in opaque.chunks_exact_mut(4) {
                let white = 255 - p[3];
                for channel in &mut p[..3] {
                    *channel = channel.saturating_add(white);
                }
            }
            opaque.as_slice()
        } else {
            pixels
        };
        yuv::rgba_to_yuv420(
            image,
            rgb,
            image.width * 4,
            YuvRange::Limited,
            YuvStandardMatrix::Bt601,
            YuvConversionMode::Balanced,
        )?;
        Ok(())
    }

    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let mut planes = self.planes().map(IoSlice::new);
        let mut pending = &mut planes[..];
        while !pending.is_empty() {
            match out.write_vectored(pending) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => IoSlice::advance_slices(&mut pending, n),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

fn plane_rows<'a>(image: &'a mut YuvPlanarImageMut<'_, u8>, start: u32, end: u32) -> YuvPlanarImageMut<'a, u8> {
    let rows = |stride: u32, first: u32, last: u32| first as usize * stride as usize..last as usize * stride as usize;
    let chroma = |stride| rows(stride, start / 2, end.div_ceil(2));
    YuvPlanarImageMut {
        width: image.width, height: end - start,
        y_stride: image.y_stride, u_stride: image.u_stride, v_stride: image.v_stride,
        y_plane: yuv::BufferStoreMut::Borrowed(&mut image.y_plane.borrow_mut()[rows(image.y_stride, start, end)]),
        u_plane: yuv::BufferStoreMut::Borrowed(&mut image.u_plane.borrow_mut()[chroma(image.u_stride)]),
        v_plane: yuv::BufferStoreMut::Borrowed(&mut image.v_plane.borrow_mut()[chroma(image.v_stride)]),
    }
}

fn planes_of<'a>(image: &'a YuvPlanarImageMut<'_, u8>) -> [&'a [u8]; 3] {
    [image.y_plane.borrow(), image.u_plane.borrow(), image.v_plane.borrow()]
}

pub fn ffmpeg() -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"]);
    cmd
}

pub fn destination() -> Result<NamedTempFile> {
    let work = std::env::var_os(crate::render_guard::WORK).map(PathBuf::from);
    Ok(NamedTempFile::new_in(work.unwrap_or_else(std::env::temp_dir))?)
}

/// Moves a finished file to `out` without `out` ever naming a partial file:
/// a rename on one file system, otherwise a copy to the staging path that the
/// supervisor reserved beside `out`, followed by a rename.
pub fn publish(file: NamedTempFile, out: &Path) -> Result<()> {
    let file = match file.persist(out) {
        Ok(_) => return Ok(()),
        Err(e) if e.error.kind() == std::io::ErrorKind::CrossesDevices => e.file,
        Err(e) => return Err(e.error.into()),
    };
    let stage = PathBuf::from(std::env::var_os(crate::render_guard::STAGE).context("missing staging path")?);
    let copied = (|| -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut copy = options.open(&stage)?;
        std::io::copy(&mut file.reopen()?, &mut copy)?;
        copy.sync_all()?;
        std::fs::rename(&stage, out)?;
        Ok(())
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(&stage);
    }
    copied
}

pub struct MediaChild {
    pub child: Child,
    stats_label: Option<String>,
    status: Option<std::process::ExitStatus>,
}

impl MediaChild {
    pub fn new(child: Child, stats_label: Option<String>) -> Self {
        Self { child, stats_label, status: None }
    }

    pub fn wait(&mut self) -> io::Result<std::process::ExitStatus> {
        if let Some(status) = self.status {
            return Ok(status);
        }
        #[cfg(target_os = "linux")]
        let status = if let Some(label) = self.stats_label.as_deref() {
            self.wait_with_stats(label)?
        } else {
            self.child.wait()?
        };
        #[cfg(not(target_os = "linux"))]
        let status = self.child.wait()?;
        self.status = Some(status);
        Ok(status)
    }

    #[cfg(target_os = "linux")]
    fn wait_with_stats(&self, label: &str) -> io::Result<std::process::ExitStatus> {
        use std::os::unix::process::ExitStatusExt;
        let mut status = 0;
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
        loop {
            let pid = unsafe { libc::wait4(self.child.id() as libc::pid_t, &mut status, 0, usage.as_mut_ptr()) };
            if pid >= 0 { break; }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted { return Err(error); }
        }
        eprintln!("child {label} pid {} {}", self.child.id(), usage_line(unsafe { &usage.assume_init() }));
        Ok(std::process::ExitStatus::from_raw(status))
    }
}

#[cfg(target_os = "linux")]
fn usage_line(usage: &libc::rusage) -> String {
    let seconds = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 * 1e-6;
    format!("user_s {:.6} system_s {:.6} voluntary_switches {} involuntary_switches {} minor_faults {} max_rss_kib {}",
        seconds(usage.ru_utime), seconds(usage.ru_stime), usage.ru_nvcsw, usage.ru_nivcsw, usage.ru_minflt, usage.ru_maxrss)
}

#[cfg(target_os = "linux")]
pub fn print_engine_usage() {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } == 0 {
        eprintln!("engine pid {} {}", std::process::id(), usage_line(unsafe { &usage.assume_init() }));
    }
}

impl Drop for MediaChild {
    fn drop(&mut self) {
        if self.status.is_some() {
            return;
        }
        let _ = self.child.kill();
        let _ = self.wait();
    }
}

#[cfg(unix)]
type EncoderInput = std::fs::File;
#[cfg(not(unix))]
type EncoderInput = std::process::ChildStdin;

pub enum Timing {
    Constant,
    Variable { first: u64, last: u64 },
}

// LinkedIn's lowest accepted frame rate (https://www.linkedin.com/help/linkedin/answer/a548372).
const MIN_WRITTEN_RATE: u64 = 10;

// x264's default maximum keyframe interval in frames, which constant-rate files use.
const KEYFRAME_TICKS: u64 = 250;

pub struct HoldSchedule {
    last: u64,
    max_gap: u64,
    written: Option<u64>,
}

impl HoldSchedule {
    pub fn new(last: u64, fps: (u32, u32)) -> Self {
        let max_gap = (u64::from(fps.0) / (u64::from(fps.1) * MIN_WRITTEN_RATE)).max(1);
        Self { last, max_gap, written: None }
    }

    pub fn keeps(&mut self, index: u64, changed: bool) -> bool {
        let keep = changed || index == self.last
            || self.written.is_none_or(|written| index - written >= self.max_gap);
        if keep {
            self.written = Some(index);
        }
        keep
    }
}

enum Input {
    Raw(EncoderInput),
    Nut { writer: crate::video_nut::NutWriter<EncoderInput>, schedule: HoldSchedule, first: u64 },
}

pub struct Encoder {
    input: Input,
    pub pipe_capacity: Option<usize>,
    pub written: u64,
    child: MediaChild,
    progress: std::fs::File,
}

impl Encoder {
    pub fn send(&mut self, planes: &Planes, index: u64, changed: bool) -> io::Result<bool> {
        match &mut self.input {
            Input::Raw(input) => planes.write(input)?,
            Input::Nut { writer, schedule, first } => {
                if !schedule.keeps(index, changed) {
                    return Ok(false);
                }
                writer.frame(index - *first, &planes.planes())?;
            }
        }
        self.written += 1;
        Ok(true)
    }

    pub fn finish(self) -> Result<()> {
        let Encoder {
            input,
            mut child,
            mut progress,
            written: expected, ..
        } = self;
        drop(input);
        let status = child.wait()?;
        ensure!(status.success(), "ffmpeg exited with {status}");
        progress.rewind()?;
        let mut frames = None;
        let mut ended = false;
        for line in BufReader::new(progress).lines() {
            let line = line?;
            if let Some(value) = line.strip_prefix("frame=") {
                frames = value.trim().parse::<u64>().ok();
            }
            ended = line == "progress=end";
        }
        ensure!(
            ended && frames == Some(expected),
            "ffmpeg did not confirm {expected} complete frames (reported {frames:?})"
        );
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn size_pipe(input: &std::fs::File, size: (u32, u32)) -> Option<usize> {
    let (w, h) = size;
    let bytes = w as usize * h as usize + 2 * w.div_ceil(2) as usize * h.div_ceil(2) as usize;
    grow_frame_pipe(input, bytes)
}

#[cfg(target_os = "linux")]
pub fn grow_frame_pipe(pipe: &impl std::os::fd::AsRawFd, bytes: usize) -> Option<usize> {
    let fd = pipe.as_raw_fd();
    let current = unsafe { libc::fcntl(fd, libc::F_GETPIPE_SZ) };
    if current < 0 { return None; }
    if bytes <= current as usize { return Some(current as usize); }
    let limit = std::fs::read_to_string("/proc/sys/fs/pipe-max-size").ok()
        .and_then(|value| value.trim().parse::<i32>().ok()).unwrap_or(current);
    let requested = bytes.min(limit.max(current) as usize);
    if requested == current as usize { return Some(current as usize); }
    let capacity = unsafe { libc::fcntl(fd, libc::F_SETPIPE_SZ, requested as libc::c_int) };
    Some(if capacity > 0 { capacity } else { current } as usize)
}

pub fn start_encoder(path: &Path, size: (u32, u32), fps: f64, draft: bool, stats: bool, timing: Timing) -> Result<Encoder> {
    let progress = tempfile::tempfile()?;
    let mut cmd = ffmpeg();
    cmd.args(["-progress", "pipe:1", "-stats_period", "86400"]);
    let ratio = match timing {
        Timing::Constant => None,
        Timing::Variable { .. } => Some(crate::video_nut::frame_rate_ratio(fps).context("unsupported frame rate")?),
    };
    match timing {
        Timing::Constant => {
            cmd.args([
                "-f",
                "rawvideo",
                "-pix_fmt",
                "yuv420p",
                "-video_size",
                &format!("{}x{}", size.0, size.1),
                "-framerate",
                &fps.to_string(),
            ]);
        }
        Timing::Variable { .. } => {
            cmd.args(["-f", "nut"]);
        }
    }
    let b_frames = if ratio.is_some() { 0 } else { 2 };
    cmd.args([
        "-threads", "1",
        "-probesize", "32",
        "-fpsprobesize", "0",
        "-analyzeduration", "1",
        "-i",
        "pipe:0",
        "-an",
        "-c:v",
        "libx264",
        "-preset",
        "superfast",
        "-crf",
        if draft { "27" } else { "24" },
        "-x264-params", &format!("threads=2:sliced-threads=1:sync-lookahead=0:rc-lookahead=0:bframes={b_frames}:ref=1"),
    ]);
    let format = if size.0 % 2 == 1 || size.1 % 2 == 1 {
        "yuv444p"
    } else {
        "yuv420p"
    };
    cmd.args([
        "-pix_fmt",
        format,
        "-colorspace",
        "smpte170m",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "iec61966-2-1",
        "-color_range",
        "tv",
        "-chroma_sample_location",
        "center",
        "-movflags",
        "+faststart",
    ]);
    if let Some(ratio) = ratio {
        let seconds = KEYFRAME_TICKS as f64 * f64::from(ratio.1) / f64::from(ratio.0);
        cmd.args(["-fps_mode", "passthrough", "-enc_time_base", "demux", "-force_key_frames"])
            .arg(format!("expr:gte(t,n_forced*{seconds})"));
    }
    cmd.args(["-f", "mp4"])
    .arg(path)
    .stdin(Stdio::piped())
    .stdout(progress.try_clone()?);
    let mut child = MediaChild::new(cmd.spawn().context("start ffmpeg")?, stats.then(|| "encoder".to_string()));
    let input = child.child.stdin.take().context("missing encoder input")?;
    #[cfg(unix)]
    let input = std::fs::File::from(std::os::fd::OwnedFd::from(input));
    #[cfg(target_os = "linux")]
    let pipe_capacity = size_pipe(&input, size);
    #[cfg(not(target_os = "linux"))]
    let pipe_capacity = None;
    let input = match (timing, ratio) {
        (Timing::Variable { first, last }, Some(ratio)) => {
            let (w, h) = size;
            let bytes = w as usize * h as usize + 2 * w.div_ceil(2) as usize * h.div_ceil(2) as usize;
            Input::Nut {
                writer: crate::video_nut::NutWriter::new(input, w, h, (ratio.1, ratio.0), bytes)?,
                schedule: HoldSchedule::new(last, ratio),
                first,
            }
        }
        _ => Input::Raw(input),
    };
    Ok(Encoder {
        input, pipe_capacity,
        written: 0,
        child,
        progress,
    })
}

pub struct Track {
    pub path: PathBuf,
    pub start: f64,
    pub volume: f64,
}

pub fn mix(
    tracks: &[Track], audio: Option<&obscura_js::VideoAudio>, video: &Path,
    out: &Path, start: f64, duration: f64,
) -> Result<()> {
    let mut cmd = ffmpeg();
    cmd.arg("-i").arg(video);
    let mut filters = Vec::new();
    let mut streams = String::new();
    let align = |index, position: f64, volume, padding: &str| {
        let delay = ((position - start) * 48000.0).round_ties_even();
        ensure!(delay.abs() < i64::MAX as f64, "audio start exceeds sample range");
        let delay = delay as i64;
        Ok(format!("[{index}:a:0]{padding}aresample=48000,atrim=start_sample={},asetpts=PTS-STARTPTS,volume={volume},adelay={}S:all=1[a{index}]",
            (-delay).max(0), delay.max(0)))
    };
    for (i, track) in (1..).zip(tracks) {
        cmd.args(["-protocol_whitelist", "file", "-i"])
            .arg(&track.path);
        filters.push(align(i, track.start, track.volume, "")?);
        streams.push_str(&format!("[a{i}]"));
    }
    if let Some(audio) = audio {
        let rate = audio.sample_rate();
        let channels = audio.number_of_channels();
        let frames = ((start + duration) * f64::from(rate)).ceil();
        ensure!(frames < i64::MAX as f64, "audio end exceeds sample range");
        let index = tracks.len() + 1;
        cmd.args(["-protocol_whitelist", "pipe", "-f", "f32le", "-ar"])
            .arg(rate.to_string()).arg("-ac").arg(channels.to_string())
            .args(["-i", "pipe:0"]).stdin(Stdio::piped());
        filters.push(align(index, 0.0, 1.0, &format!("apad=whole_len={frames:.0},"))?);
        streams.insert_str(0, &format!("[a{index}]"));
    }
    filters.push(format!(
        "{streams}amix=inputs={}:normalize=0,apad,atrim=end_sample={:.0}[mix]",
        tracks.len() + usize::from(audio.is_some()),
        (duration * 48000.0).round_ties_even()
    ));
    cmd.args([
        "-filter_complex",
        &filters.join(";"),
        "-map",
        "0:v:0",
        "-map",
        "[mix]",
        "-c:v",
        "copy",
        "-c:a",
        "aac",
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
    ]).arg(out);
    let status = if let Some(audio) = audio {
        let mut child = MediaChild::new(cmd.spawn().context("start audio mixer")?, None);
        let mut input = child.child.stdin.take().context("missing audio mixer input")?;
        let supplied = audio.write_pcm_f32le(&mut input);
        drop(input);
        let status = child.wait()?;
        if let Err(error) = supplied {
            if error.kind() != io::ErrorKind::BrokenPipe {
                return Err(error).context("write audio samples");
            }
        }
        status
    } else {
        cmd.status()?
    };
    ensure!(status.success(), "audio mix failed ({status})");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn change_detection_uses_at_most_one_chroma_row_for_any_band() {
        for (width, height) in [(1, 1), (19, 73), (64, 128)] {
            let mut pixels = [20, 70, 45, 128].repeat((width * height) as usize);
            let all = DamageRect::from_xywh(0, 0, width, height).unwrap();
            let mut detected = Planes::new(width, height).unwrap();
            let mut full = Planes::new(width, height).unwrap();
            detected.convert(&pixels, &[all], false).unwrap();
            for y in [height - 1, height / 2, 0] {
                assert!(!detected.convert(&pixels, &[all], true).unwrap());
                let i = (4 * y * width) as usize;
                pixels[i] ^= 127;
                assert!(detected.convert(&pixels, &[all], true).unwrap());
                full.convert(&pixels, &[all], false).unwrap();
                assert!(detected.same_bytes(&full));
            }
            let bytes: usize = planes_of(detected.candidate.as_ref().unwrap()).iter().map(|plane| plane.len()).sum();
            assert!(bytes <= (2 * width + 2 * width.div_ceil(2)) as usize);
        }
    }

    #[test]
    fn change_detection_reports_whether_any_encoder_byte_changed() {
        for (w, h) in [(9u32, 11u32), (2, 2), (1, 1), (16, 3)] {
            let all = DamageRect::from_xywh(0, 0, w, h).unwrap();
            let base = [65, 23, 30, 255].repeat((w * h) as usize);
            let mut planes = Planes::new(w, h).unwrap();
            assert!(planes.convert(&base, &[all], true).unwrap());
            assert!(!planes.convert(&base, &[all], true).unwrap());
            let mut tiny = base.clone();
            tiny[0] = 66;
            let mut probe = Planes::new(w, h).unwrap();
            probe.convert(&tiny, &[all], false).unwrap();
            let mut reference = Planes::new(w, h).unwrap();
            reference.convert(&base, &[all], false).unwrap();
            assert_eq!(planes.convert(&tiny, &[DamageRect::from_xywh(0, 0, 1, 1).unwrap()], true).unwrap(), !probe.same_bytes(&reference));
            let mut moved = tiny.clone();
            let last = moved.len() - 4;
            moved[last..].copy_from_slice(&[200, 10, 10, 255]);
            assert!(planes.convert(&moved, &[DamageRect::from_xywh(0, 0, w, h).unwrap()], true).unwrap());
            assert!(planes.convert(&moved, &[], true).is_ok_and(|changed| !changed));
        }
    }

    #[test]
    fn a_still_interval_only_writes_its_endpoints_and_expiring_holds() {
        for (rate, denominator) in [(24, 1), (30, 1), (60, 1), (30000, 1001)] {
            let gap = (rate / (denominator * 10)).max(1) as u64;
            for first in [0, 1, 19] {
                for length in 1..=2 * gap + 3 {
                    let last = first + length - 1;
                    let mut schedule = HoldSchedule::new(last, (rate, denominator));
                    let actual: Vec<_> = (first..=last).filter(|&tick| schedule.keeps(tick, false)).collect();
                    let expected: Vec<_> = (first..=last).filter(|tick| (tick - first) % gap == 0 || *tick == last).collect();
                    assert_eq!(actual, expected, "rate {rate}/{denominator}, interval {first}..={last}");
                }
            }
        }
    }

    #[test]
    fn hold_schedule_writes_changes_ends_and_bounded_holds() {
        let mut state = 0x9e37_79b9_u64;
        let mut next = || { state ^= state << 13; state ^= state >> 7; state ^= state << 17; state };
        for fps in [(30, 1), (24, 1), (60, 1), (2997, 100), (5, 1), (1, 3)] {
            for _ in 0..200 {
                let ticks = 1 + next() % 120;
                let mut pictures = Vec::new();
                let mut picture = 0u64;
                for _ in 0..ticks {
                    match next() % 5 { 0 => picture += 1, 1 => picture = next() % 3, _ => {} }
                    pictures.push(picture);
                }
                let mut schedule = HoldSchedule::new(ticks - 1, fps);
                let max_gap = schedule.max_gap;
                assert_eq!(max_gap, (fps.0 as u64 / (fps.1 as u64 * MIN_WRITTEN_RATE)).max(1));
                let mut written: Vec<(u64, u64)> = Vec::new();
                for (index, &picture) in pictures.iter().enumerate() {
                    let changed = written.last().is_none_or(|&(_, last)| last != picture);
                    if schedule.keeps(index as u64, changed) {
                        written.push((index as u64, picture));
                    }
                }
                assert_eq!(written.first().map(|w| w.0), Some(0));
                assert_eq!(written.last().map(|w| w.0), Some(ticks - 1));
                assert!(written.windows(2).all(|w| w[1].0 - w[0].0 <= max_gap));
                let expanded: Vec<u64> = (0..ticks).map(|tick| written.iter().rev().find(|w| w.0 <= tick).unwrap().1).collect();
                assert_eq!(expanded, pictures);
                for pair in written.windows(2) {
                    assert!(pair[1].1 != pair[0].1 || pair[1].0 - pair[0].0 == max_gap || pair[1].0 == ticks - 1);
                }
            }
        }
    }

    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn encoder_pipe_can_grow_for_frames_larger_than_the_kernel_limit() {
        use std::os::fd::{AsRawFd, OwnedFd};
        let limit: i32 = std::fs::read_to_string("/proc/sys/fs/pipe-max-size").unwrap().trim().parse().unwrap();
        let (probe, _probe_write) = std::io::pipe().unwrap();
        let fd = probe.as_raw_fd();
        let base = unsafe { libc::fcntl(fd, libc::F_GETPIPE_SZ) };
        let allowed = unsafe { libc::fcntl(fd, libc::F_SETPIPE_SZ, limit) };
        let (read, _write) = std::io::pipe().unwrap();
        let read = std::fs::File::from(OwnedFd::from(read));
        let width = (limit as u32).max(1);
        assert_eq!(size_pipe(&read, (width, 2)), Some(allowed.max(base) as usize));
    }

    #[test]
    fn disjoint_partial_updates_preserve_full_conversion_at_odd_edges() {
        let (w, h) = (9, 11);
        let all = DamageRect::from_xywh(0, 0, w, h).unwrap();
        let mut rgba = [65, 23, 30, 255].repeat((w * h) as usize);
        let mut partial = Planes::new(w, h).unwrap();
        partial.convert(&rgba, &[all], false).unwrap();
        for (x,y) in [(3, 1), (0, 8), (8, 10)] {
            let i = (y * w + x) as usize * 4;
            rgba[i..i+4].copy_from_slice(&[16, 28, 49, 80]);
        }
        partial.convert(&rgba, &[DamageRect::from_xywh(8, 10, 1, 1).unwrap(),
            DamageRect::from_xywh(3, 1, 1, 1).unwrap(), DamageRect::from_xywh(0, 8, 1, 1).unwrap()], false).unwrap();
        let mut complete = Planes::new(w, h).unwrap();
        complete.convert(&rgba, &[all], false).unwrap();
        let mut a = Vec::new();
        let mut b = Vec::new();
        partial.write(&mut a).unwrap();
        complete.write(&mut b).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn odd_i420_extents_and_premultiplied_alpha_over_white() {
        let mut planes = Planes::new(3, 1).unwrap();
        planes
            .convert(&[0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255], &[DamageRect::from_xywh(0,0,3,1).unwrap()], false)
            .unwrap();
        let mut bytes = Vec::new();
        planes.write(&mut bytes).unwrap();
        assert_eq!(bytes, [235, 16, 235, 128, 128, 128, 128]);
        assert!(planes.convert(&[255; 8], &[], false).is_err());
    }

    #[test]
    fn interrupted_and_partial_vectored_writes_preserve_the_three_planes() {
        struct PartialWriter {
            bytes: Vec<u8>,
            widths: Vec<usize>,
        }
        impl Write for PartialWriter {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> { unreachable!() }
            fn flush(&mut self) -> io::Result<()> { Ok(()) }
            fn write_vectored(&mut self, slices: &[IoSlice<'_>]) -> io::Result<usize> {
                self.widths.push(slices.len());
                if self.widths.len() == 1 { return Err(io::ErrorKind::Interrupted.into()); }
                let start = self.bytes.len();
                self.bytes.extend(slices.iter().flat_map(|s| s.iter().copied()).take(5));
                Ok(self.bytes.len() - start)
            }
        }
        let mut planes = Planes::new(2, 2).unwrap();
        planes.convert(&[255, 0, 0, 255].repeat(4), &[DamageRect::from_xywh(0, 0, 2, 2).unwrap()], false).unwrap();
        let mut expected = Vec::new();
        planes.write(&mut expected).unwrap();
        let mut output = PartialWriter { bytes: Vec::new(), widths: Vec::new() };
        planes.write(&mut output).unwrap();
        assert_eq!(output.widths, [3, 3, 1]);
        assert_eq!(output.bytes, expected);
    }

    #[test]
    fn incomplete_pipe_writes_fail() {
        struct Truncated(usize);
        impl Write for Truncated {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                let n = self.0.min(bytes.len()).min(1);
                self.0 -= n;
                Ok(n)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        assert_eq!(
            Planes::new(2, 2)
                .unwrap()
                .write(&mut Truncated(3))
                .unwrap_err()
                .kind(),
            io::ErrorKind::WriteZero
        );
    }
}
