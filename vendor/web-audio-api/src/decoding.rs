use std::error::Error;
use std::io::{ErrorKind, Read};

use crate::buffer::AudioBuffer;

pub(crate) fn decode_media_data<R: Read + Send + Sync>(
    input: R,
    target_sample_rate: f32,
) -> Result<AudioBuffer, Box<dyn Error + Send + Sync>> {
    let mut reader = hound::WavReader::new(input)?;
    let spec = reader.spec();
    let channels = usize::from(spec.channels);
    let rate = spec.sample_rate as f32;
    if !(1..=crate::MAX_CHANNELS).contains(&channels) || !crate::is_valid_sample_rate(rate) {
        return Err(std::io::Error::new(ErrorKind::InvalidData, "Unsupported audio format").into());
    }
    let frames = reader.duration() as usize;
    let resampled_frames = (frames as f64 * f64::from(target_sample_rate) / f64::from(rate)).ceil();
    if frames == 0 || frames.max(resampled_frames as usize) > crate::MAX_AUDIO_SAMPLES / channels {
        return Err(std::io::Error::new(ErrorKind::InvalidData, "Unsupported audio length").into());
    }
    let mut data: Vec<_> = (0..channels).map(|_| Vec::with_capacity(frames)).collect();
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for (index, sample) in reader.samples::<f32>().enumerate() {
                data[index % channels].push(sample?);
            }
        }
        hound::SampleFormat::Int => {
            let scale = 2_f32.powi(i32::from(spec.bits_per_sample) - 1);
            for (index, sample) in reader.samples::<i32>().enumerate() {
                data[index % channels].push(sample? as f32 / scale);
            }
        }
    }
    let mut buffer = AudioBuffer::from(data, rate);
    buffer.resample(target_sample_rate);
    Ok(buffer)
}
