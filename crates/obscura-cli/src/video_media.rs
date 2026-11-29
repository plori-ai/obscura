use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;

use anyhow::{anyhow, ensure, Context, Result};
use obscura_browser::{Page, VideoResources};
use obscura_js::{ImageRequestProfile, Pixmap};
use serde::Deserialize;
use url::Url;

use crate::video_output::{ffmpeg, MediaChild, Track};

fn local_file(base: &Url, value: &str) -> Result<PathBuf> {
    let path = base
        .join(value)?
        .to_file_path()
        .map_err(|_| anyhow!("media must use a local file"))?;
    ensure!(
        !value.is_empty() && path.is_file(),
        "missing media file {}",
        path.display()
    );
    Ok(path)
}

#[derive(Deserialize)]
struct AudioSpec {
    src: String,
    start: f64,
    volume: f64,
}

pub fn tracks(page: &mut Page, base: &Url) -> Result<Vec<Track>> {
    let value = page.evaluate_script(r#"Array.from(document.querySelectorAll('audio[data-start]'), a => ({
        src: a.currentSrc || a.src || a.querySelector('source')?.src || '',
        start: Number(a.getAttribute('data-start')), volume: Number(a.getAttribute('data-volume') ?? 1)
    }))"#).map_err(anyhow::Error::msg)?;
    serde_json::from_value::<Vec<AudioSpec>>(value)?
        .into_iter()
        .map(|a| {
            ensure!(a.volume >= 0.0, "invalid audio volume");
            Ok(Track {
                path: local_file(base, &a.src)?,
                start: a.start,
                volume: a.volume,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct ClipSpec {
    src: String,
    base: String,
    original: Option<String>,
    start: f64,
    offset: f64,
    width: u32,
    height: u32,
    cors: Option<String>,
}

pub struct Clip {
    spec: ClipSpec,
    stats_label: Option<String>,
    path: PathBuf,
    src: String,
    url: String,
    object: String,
    decoder: Option<MediaChild>,
    next: u64,
    last: Option<u64>,
    end: Option<u64>,
    shown: Option<Arc<Pixmap>>,
    row: Vec<u8>,
}

pub fn clips(page: &mut Page, base: &Url, stats: bool) -> Result<Vec<Clip>> {
    let value = page.evaluate_script(r#"Array.from(document.querySelectorAll('img[data-clip]'), a => ({
        src: new URL(a.getAttribute('data-clip'), a.baseURI).href, base: a.baseURI, original: a.getAttribute('src'),
        start: Number(a.getAttribute('data-clip-start') || 0), offset: Number(a.getAttribute('data-clip-offset') || 0),
        width: Math.round(a.clientWidth || a.width || parseFloat(getComputedStyle(a).width)),
        height: Math.round(a.clientHeight || a.height || parseFloat(getComputedStyle(a).height)), cors: a.getAttribute('crossorigin')
    }))"#).map_err(anyhow::Error::msg)?;
    let specs: Vec<ClipSpec> = serde_json::from_value(value)?;
    let js = page.js.as_mut().context("missing page runtime")?;
    specs
        .into_iter()
        .enumerate()
        .map(|(i, spec)| {
            ensure!(
                spec.width > 0
                    && spec.height > 0
                    && spec.width <= obscura_js::MAX_CAPTURE_DIMENSION
                    && spec.height <= obscura_js::MAX_CAPTURE_DIMENSION
                    && u64::from(spec.width) * u64::from(spec.height)
                        <= obscura_js::MAX_CAPTURE_PIXELS
                    && spec.offset >= 0.0,
                "invalid clip dimensions or offset"
            );
            let path = local_file(base, &spec.src)?;
            let work = std::env::var_os(crate::render_guard::WORK).context("missing video work directory")?;
            let name = std::path::Path::new(&work).file_name().context("missing work directory name")?;
            let src = format!("{}/{i}.bmp", name.to_string_lossy());
            let url = Url::parse(&spec.base)?.join(&src)?.to_string();
            let object = js
                .store_object(&format!("document.querySelectorAll('img[data-clip]')[{i}]"))
                .map_err(anyhow::Error::msg)?;
            Ok(Clip {
                spec,
                stats_label: stats.then(|| format!("decoder-{i}")),
                path,
                src,
                url,
                object,
                decoder: None,
                next: 0,
                last: None,
                end: None,
                shown: None,
                row: Vec::new(),
            })
        })
        .collect()
}

impl Clip {
    fn start_decoder(&mut self, first: u64, fps: f64) -> Result<()> {
        self.decoder.take();
        let mut filter = format!(
            "fps={fps},trim=start_frame={first},scale={}:{}",
            self.spec.width, self.spec.height
        );
        if u64::from(self.spec.width) * u64::from(self.spec.height) * 3 > 1024 * 1024 {
            if let Some(strips) = (2..=8).rev().find(|rows| self.spec.height % rows == 0) {
                // Consecutive full-width BGR strips form one tightly packed picture on stdout.
                filter.push_str(&format!(",format=bgr24,untile=1x{strips}"));
            }
        }
        let child = ffmpeg()
            .args(["-protocol_whitelist", "file", "-threads", "1", "-filter_threads", "1", "-i"])
            .arg(&self.path)
            .args([
                "-map", "0:v:0", "-an", "-vf", &filter, "-threads", "1", "-f", "rawvideo",
                "-pix_fmt", "bgr24", "-thread_queue_size", "1", "-fps_mode", "passthrough", "pipe:1",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .context("start clip decoder")?;
        #[cfg(target_os = "linux")]
        if let Some(stdout) = child.stdout.as_ref() {
            let bytes = self.spec.width as usize * self.spec.height as usize * 3;
            let capacity = crate::video_output::grow_frame_pipe(stdout, bytes);
            if let (Some(label), Some(size)) = (&self.stats_label, capacity) {
                eprintln!("{label} pipe {size} bytes");
            }
        }
        self.decoder = Some(MediaChild::new(child, self.stats_label.clone()));
        self.next = first;
        Ok(())
    }

    fn read_picture(&mut self, resources: &mut VideoResources<'_>, profile: ImageRequestProfile) -> Result<Option<Arc<Pixmap>>> {
        let decoder = self.decoder.as_mut().context("missing decoder")?;
        let stdout = decoder.child.stdout.as_mut().context("missing decoder output")?;
        let width = self.spec.width as usize;
        self.row.resize(width * 4, 0);
        for y in 0..self.spec.height as usize {
            let bgr = &mut self.row[width..];
            let first = loop {
                match stdout.read(bgr) {
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    other => break other?,
                }
            };
            if first == 0 && y == 0 {
                let status = decoder.wait()?;
                ensure!(status.success(), "clip decoder exited with {status}");
                ensure!(self.next != 0, "clip contains no frames");
                self.end = Some(self.next);
                self.decoder = None;
                self.shown = None;
                return Ok(None);
            }
            ensure!(first > 0, "truncated clip frame");
            stdout.read_exact(&mut bgr[first..]).context("truncated clip frame")?;
            bgr_to_rgba_in_place(&mut self.row);
            let start = y * self.row.len();
            let end = start + self.row.len();
            if let Some(old) = &self.shown {
                if old.data()[start..end] == self.row { continue; }
                resources.release_image_raster(&self.url, profile, old)?;
            }
            let raster = match &mut self.shown {
                Some(raster) => raster,
                None => {
                    let pixels = Pixmap::new(self.spec.width, self.spec.height).context("invalid clip size")?;
                    self.shown.insert(Arc::new(pixels))
                }
            };
            let (prefix, rest) = Arc::make_mut(raster).data_mut().split_at_mut(end);
            prefix[start..].copy_from_slice(&self.row);
            let offset = rest.len() / 4;
            stdout.read_exact(&mut rest[offset..]).context("truncated clip frame")?;
            bgr_to_rgba_in_place(rest);
            break;
        }
        self.next += 1;
        Ok(self.shown.clone())
    }

    pub async fn update(&mut self, resources: &mut VideoResources<'_>, t: f64, fps: f64) -> Result<()> {
        let mut active = None;
        if t >= self.spec.start {
            let frame = ((t - self.spec.start + self.spec.offset) * fps + 1e-7).floor();
            ensure!(frame < (1u64 << 53) as f64, "clip time exceeds frame range");
            let frame = frame as u64;
            if self.end.is_none_or(|end| frame < end) {
                if self.last == Some(frame) {
                    active = Some(frame);
                } else {
                    if !resources.is_visible(&self.object).await? {
                        self.last = None;
                        return Ok(());
                    }
                    if self.decoder.is_none() || self.next != frame {
                        self.start_decoder(frame, fps)?;
                    }
                    let profile = match self.spec.cors.as_deref() {
                        None => ImageRequestProfile::NoCorsInclude,
                        Some("use-credentials") => ImageRequestProfile::CorsInclude,
                        Some(_) => ImageRequestProfile::CorsSameOrigin,
                    };
                    if let Some(raster) = self.read_picture(resources, profile)? {
                        resources.seed_image_raster(self.url.clone(), profile, raster)?;
                        active = Some(frame);
                    }
                }
            }
        }
        self.last = active;
        let src = if active.is_some() {
            Some(self.src.as_str())
        } else {
            self.spec.original.as_deref()
        };
        resources.set_image_source(&self.object, src).await
    }
}

/// BGR in the last three quarters of `pixels` to RGBA; output of pixel i ends before input of pixel i + 1.
fn bgr_to_rgba_in_place(pixels: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return unsafe { bgr_to_rgba_avx2(pixels, 0) };
        }
        if std::arch::is_x86_feature_detected!("ssse3") {
            return unsafe { bgr_to_rgba_ssse3(pixels, 0) };
        }
    }
    bgr_to_rgba_scalar(pixels, 0);
}

fn bgr_to_rgba_scalar(pixels: &mut [u8], first: usize) {
    let count = pixels.len() / 4;
    for i in first..count {
        let at = count + 3 * i;
        let (b, g, r) = (pixels[at], pixels[at + 1], pixels[at + 2]);
        pixels[4 * i..4 * i + 4].copy_from_slice(&[r, g, b, 255]);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn bgr_to_rgba_ssse3(pixels: &mut [u8], first: usize) {
    use std::arch::x86_64::*;
    let count = pixels.len() / 4;
    let order = _mm_setr_epi8(2, 1, 0, -1, 5, 4, 3, -1, 8, 7, 6, -1, 11, 10, 9, -1);
    let alpha = _mm_set1_epi32(0xff00_0000_u32 as i32);
    let base = pixels.as_mut_ptr();
    let mut i = first;
    while i + 4 <= count && count + 3 * i + 16 <= pixels.len() {
        unsafe {
            let src = _mm_loadu_si128(base.add(count + 3 * i).cast());
            _mm_storeu_si128(base.add(4 * i).cast(), _mm_or_si128(_mm_shuffle_epi8(src, order), alpha));
        }
        i += 4;
    }
    bgr_to_rgba_scalar(pixels, i);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn bgr_to_rgba_avx2(pixels: &mut [u8], first: usize) {
    use std::arch::x86_64::*;
    let count = pixels.len() / 4;
    let order = _mm256_setr_epi8(
        2, 1, 0, -1, 5, 4, 3, -1, 8, 7, 6, -1, 11, 10, 9, -1,
        2, 1, 0, -1, 5, 4, 3, -1, 8, 7, 6, -1, 11, 10, 9, -1,
    );
    let alpha = _mm256_set1_epi32(0xff00_0000_u32 as i32);
    let base = pixels.as_mut_ptr();
    let mut i = first;
    while i + 8 <= count && count + 3 * i + 28 <= pixels.len() {
        unsafe {
            let src = base.add(count + 3 * i);
            let both = _mm256_loadu2_m128i(src.add(12).cast(), src.cast());
            _mm256_storeu_si256(base.add(4 * i).cast(), _mm256_or_si256(_mm256_shuffle_epi8(both, order), alpha));
        }
        i += 8;
    }
    unsafe { bgr_to_rgba_ssse3(pixels, i) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn successive_clip_pictures_reuse_the_raster_and_preserve_snapshots() {
        use obscura_browser::{BrowserContext, FrameChange, RenderOptions, RenderSession};
        use std::process::Command;

        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("pictures.bgr");
        let document = dir.path().join("index.html");
        let url = Url::from_file_path(&document).unwrap();
        let (width, height) = (193, 129);
        let mut picture = [8, 19, 31].repeat(width * height);
        let mut stream = picture.clone();
        let last = picture.len() - 17 * width * 3;
        for pixel in picture[last..].chunks_exact_mut(3) { pixel.copy_from_slice(&[3, 5, 7]); }
        stream.extend_from_slice(&picture);
        stream.extend_from_slice(&picture);
        for pixel in picture[..width * 17 * 3].chunks_exact_mut(3) { pixel.copy_from_slice(&[11, 13, 17]); }
        stream.extend_from_slice(&picture);
        std::fs::write(&input, stream).unwrap();
        let preview_width = 31;
        let preview_height = 23;
        std::fs::write(&document, format!(r#"<style>*{{margin:0}}img{{position:absolute;top:0}}</style>
            <img style="left:0" width={width} height={height}>
            <img id=preview style="left:{width}px" width={preview_width} height={preview_height}>
            <script>window.FPS=30;window.DUR=1;window.seek=()=>{{}};window.READY=Promise.resolve()</script>"#)).unwrap();

        let mut context = BrowserContext::new("pictures".into());
        context.set_allow_file_access(true);
        let mut page = Page::new("pictures".into(), Arc::new(context));
        page.set_viewport(((width + preview_width) as f32, height as f32));
        page.navigate(url.as_str()).await.unwrap();
        let object = page.js.as_mut().unwrap().store_object("document.querySelector('img')").unwrap();
        let preview = page.js.as_mut().unwrap().store_object("document.getElementById('preview')").unwrap();
        let decoder = Command::new("cat").arg(&input).stdout(Stdio::piped()).spawn().unwrap();
        let mut clip = Clip {
            spec: ClipSpec { src: String::new(), base: url.to_string(), original: None,
                start: 0., offset: 0., width: width as u32, height: height as u32, cors: None },
            stats_label: None, path: input, object, src: "image.bmp".into(),
            url: url.join("image.bmp").unwrap().to_string(), decoder: Some(MediaChild::new(decoder, None)),
            next: 0, last: None, end: None, shown: None, row: Vec::new(),
        };
        let mut session = RenderSession::new(page, RenderOptions { measure: true, verify_repaint: true }).await.unwrap();
        let mut first = None;
        let mut snapshot = None;
        for index in 0..4 {
            let frame = session.frame_after_seek(index, async |resources, t| {
                clip.update(resources, t, 30.).await?;
                resources.set_image_source(&preview, Some(&clip.src)).await
            }).await.unwrap();
            let shown = clip.shown.as_ref().unwrap();
            if index == 0 { first = Some(shown.data().as_ptr()); }
            if index < 3 { assert_eq!(Some(shown.data().as_ptr()), first, "frame {index}"); }
            let rgba = frame.premultiplied_rgba();
            let pixel = |x, y| {
                let offset = (y * (width + preview_width) + x) * 4;
                &rgba[offset..offset + 4]
            };
            let bottom = if index == 0 { [31, 19, 8, 255] } else { [7, 5, 3, 255] };
            assert_eq!(pixel(width - 1, height - 1), bottom);
            assert_eq!(pixel(width + preview_width - 1, preview_height - 1), bottom);
            if index == 2 {
                assert_eq!(frame.change, FrameChange::Nothing);
                snapshot = Some(Arc::clone(shown));
            }
            if index == 3 {
                assert_eq!(pixel(0, 0), [17, 13, 11, 255]);
                assert_eq!(pixel(width, 0), [17, 13, 11, 255]);
                assert_eq!(&snapshot.as_ref().unwrap().data()[..4], &[31,19,8,255]);
            }
        }
    }

    #[test]
    fn every_in_place_bgr_expansion_matches_a_separate_shuffle() {
        let source: Vec<u8> = (0..3 * 1031u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        for count in [0, 1, 2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 31, 33, 1031] {
            let bgr = &source[..3 * count];
            let expected: Vec<u8> = bgr.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            let fill = |pixels: &mut Vec<u8>| {
                pixels.clear();
                pixels.resize(4 * count, 0x5a);
                pixels[count..].copy_from_slice(bgr);
            };
            let mut pixels = Vec::new();
            fill(&mut pixels);
            bgr_to_rgba_in_place(&mut pixels);
            assert_eq!(pixels, expected, "{count} pixels");
            fill(&mut pixels);
            bgr_to_rgba_scalar(&mut pixels, 0);
            assert_eq!(pixels, expected, "scalar, {count} pixels");
            #[cfg(target_arch = "x86_64")]
            {
                if std::arch::is_x86_feature_detected!("ssse3") {
                    fill(&mut pixels);
                    unsafe { bgr_to_rgba_ssse3(&mut pixels, 0) };
                    assert_eq!(pixels, expected, "SSSE3, {count} pixels");
                }
                if std::arch::is_x86_feature_detected!("avx2") {
                    fill(&mut pixels);
                    unsafe { bgr_to_rgba_avx2(&mut pixels, 0) };
                    assert_eq!(pixels, expected, "AVX2, {count} pixels");
                }
            }
        }
    }
}
