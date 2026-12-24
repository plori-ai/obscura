use std::path::Path;
use std::process::Command;

use anyhow::{anyhow, ensure, Context, Result};
use serde_json::{json, Value};

use super::render::{Failure, Outcome};
use super::video_output::{destination, ffmpeg, publish};

/// Vision models scale down an image above about 1.2 megapixels, so a larger sheet shows no more detail.
const SHEET_PIXELS: f64 = 1_150_000.0;

/// The columns and the cell size that show `count` frames as large as the sheet allows, never enlarged.
fn layout(count: usize, (width, height): (u32, u32)) -> (usize, u32, u32) {
    let (width, height) = (f64::from(width), f64::from(height));
    (1..=count)
        .map(|cols| {
            let rows = count.div_ceil(cols);
            let scale = (SHEET_PIXELS / ((cols * rows) as f64 * width * height)).sqrt().min(1.0);
            let (w, h) = ((width * scale) as u32 & !1, (height * scale) as u32 & !1);
            let (w, h) = (w.max(2), h.max(2));
            (w, std::cmp::Reverse((cols as u32 * w).abs_diff(rows as u32 * h)), cols, h)
        })
        .max()
        .map(|(w, _, cols, h)| (cols, w, h))
        .expect("at least one frame")
}

/// The duration, the frame size and the sorted presentation times of the first video stream.
fn probe(video: &Path) -> Result<(f64, (u32, u32), Vec<f64>)> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-select_streams",
            "v:0",
            "-show_entries",
            "format=duration:stream=time_base,width,height:packet=pts",
            "-of",
            "json",
        ])
        .arg(video)
        .output()
        .context("start ffprobe")?;
    ensure!(
        output.status.success(),
        "ffprobe failed ({})",
        output.status
    );
    let data: Value = serde_json::from_slice(&output.stdout)?;
    let duration: f64 = data["format"]["duration"]
        .as_str()
        .context("missing duration")?
        .parse()?;
    let (num, den) = data["streams"][0]["time_base"]
        .as_str()
        .and_then(|s| s.split_once('/'))
        .context("missing time base")?;
    let (num, den) = (num.parse::<f64>()?, den.parse::<f64>()?);
    let side = |name: &str| {
        let value = data["streams"][0][name].as_u64().and_then(|n| u32::try_from(n).ok());
        value.filter(|&n| n > 0).with_context(|| format!("missing video {name}"))
    };
    let size = (side("width")?, side("height")?);
    let mut times = data["packets"]
        .as_array()
        .context("missing packets")?
        .iter()
        .filter_map(|packet| packet["pts"].as_i64())
        .map(|pts| pts as f64 * num / den)
        .filter(|time| time.is_finite())
        .collect::<Vec<_>>();
    times.sort_by(f64::total_cmp);
    ensure!(
        duration.is_finite() && duration > 0.0 && !times.is_empty(),
        "invalid duration or no video frames"
    );
    Ok((duration, size, times))
}

pub fn run(input: &Path, out: &Path, at: &[f64]) -> Outcome {
    let video = input.canonicalize().map_err(Failure::missing)?;
    let (duration, size, frames) = probe(&video).map_err(Failure::encode)?;
    let times: Vec<_> = if at.is_empty() {
        (0..8).map(|n| n as f64 * duration / 8.0).collect()
    } else {
        at.to_vec()
    };
    if times.iter().any(|&t| t >= duration) {
        return Err(Failure::usage("still time outside the video"));
    }
    let (cols, width, height) = layout(times.len(), size);
    let work = tempfile::tempdir().map_err(Failure::encode)?;
    for (i, &time) in times.iter().enumerate() {
        let shown = frames.partition_point(|&pts| pts <= time + 1e-9).saturating_sub(1);
        let start = match shown.checked_sub(1) {
            Some(before) => (frames[before] + frames[shown]) / 2.0,
            None => frames[0].min(0.0),
        };
        let frame = work.path().join(format!("{i}.png"));
        let status = ffmpeg()
            .args([
                "-protocol_whitelist",
                "file",
                "-ss",
                &format!("{start:.9}"),
                "-i",
            ])
            .arg(&video)
            .args(["-map", "0:v:0", "-frames:v", "1", "-vf", &format!("scale={width}:{height}")])
            .arg(&frame)
            .status()
            .map_err(Failure::encode)?;
        if !status.success() || !frame.is_file() {
            return Err(Failure::encode(anyhow!(
                "no video frame at {time} s ({status})"
            )));
        }
    }
    let temp = destination().map_err(Failure::encode)?;
    let status = ffmpeg()
        .arg("-i")
        .arg(work.path().join("%d.png"))
        .args([
            "-vf",
            &format!("tile={cols}x{}", times.len().div_ceil(cols)),
            "-frames:v",
            "1",
            "-c:v",
            "mjpeg",
            "-q:v",
            "3",
            "-f",
            "image2",
        ])
        .arg(temp.path())
        .status()
        .map_err(Failure::encode)?;
    if !status.success() || temp.as_file().metadata().map_err(Failure::encode)?.len() == 0 {
        return Err(Failure::encode("could not assemble contact sheet"));
    }
    publish(temp, out).map_err(Failure::encode)?;
    Ok(json!({"ok":true,"out":out,"times":times}))
}

#[cfg(test)]
mod tests {
    use super::layout;

    #[test]
    fn cells_are_as_large_as_the_sheet_allows() {
        assert_eq!(layout(1, (1920, 1080)), (1, 1428, 804));
        assert_eq!(layout(4, (1920, 1080)), (2, 714, 402));
        assert_eq!(layout(8, (1920, 1080)), (2, 504, 284));
        assert_eq!(layout(8, (1080, 1920)), (4, 284, 504));
        assert_eq!(layout(8, (96, 64)), (2, 96, 64));
    }
}
