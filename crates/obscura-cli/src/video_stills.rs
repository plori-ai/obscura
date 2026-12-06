use std::path::Path;
use std::process::Command;

use anyhow::{anyhow, ensure, Context, Result};
use serde_json::{json, Value};

use super::render::{Failure, Outcome};
use super::video_output::{destination, ffmpeg, publish};

/// The duration and the sorted presentation times of the first video stream.
fn probe(video: &Path) -> Result<(f64, Vec<f64>)> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-select_streams",
            "v:0",
            "-show_entries",
            "format=duration:stream=time_base:packet=pts",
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
    Ok((duration, times))
}

pub fn run(input: &Path, out: &Path, at: &[f64]) -> Outcome {
    let video = input.canonicalize().map_err(Failure::missing)?;
    let (duration, frames) = probe(&video).map_err(Failure::encode)?;
    let times: Vec<_> = if at.is_empty() {
        (0..8).map(|n| n as f64 * duration / 8.0).collect()
    } else {
        at.to_vec()
    };
    if times.iter().any(|&t| t >= duration) {
        return Err(Failure::usage("still time outside the video"));
    }
    let work = tempfile::tempdir().map_err(Failure::encode)?;
    for (i, &time) in times.iter().enumerate() {
        let shown = frames.partition_point(|&pts| pts <= time + 1e-9).saturating_sub(1);
        let start = match shown.checked_sub(1) {
            Some(before) => (frames[before] + frames[shown]) / 2.0,
            None => frames[0].min(0.0),
        };
        let frame = work.path().join(format!("{i}.jpg"));
        let status = ffmpeg()
            .args([
                "-protocol_whitelist",
                "file",
                "-ss",
                &format!("{start:.9}"),
                "-i",
            ])
            .arg(&video)
            .args(["-map", "0:v:0", "-frames:v", "1", "-vf", "scale=320:-2"])
            .arg(&frame)
            .status()
            .map_err(Failure::encode)?;
        if !status.success() || !frame.is_file() {
            return Err(Failure::encode(anyhow!(
                "no video frame at {time} s ({status})"
            )));
        }
    }
    let cols = times.len().min(4);
    let temp = destination().map_err(Failure::encode)?;
    let status = ffmpeg()
        .arg("-i")
        .arg(work.path().join("%d.jpg"))
        .args([
            "-vf",
            &format!("tile={cols}x{}", times.len().div_ceil(cols)),
            "-frames:v",
            "1",
            "-c:v",
            "mjpeg",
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
