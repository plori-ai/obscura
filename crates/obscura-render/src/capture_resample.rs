use std::ops::Range;
use tiny_skia::IntRect;

const LANCZOS_RADIUS: f32 = 3.0;

pub(crate) struct Lanczos3 {
    source: (u32, u32),
    output: (u32, u32),
    x: Vec<Sample>,
    y: Vec<Sample>,
    vertical: Vec<[f32; 4]>,
    row: Vec<u8>,
}

struct Sample {
    start: usize,
    weights: Box<[f32]>,
}

impl Sample {
    fn end(&self) -> usize {
        self.start + self.weights.len()
    }
}

impl Lanczos3 {
    pub(crate) fn new(source: (u32, u32), output: (u32, u32)) -> Self {
        Self {
            source,
            output,
            x: samples(source.0, output.0),
            y: samples(source.1, output.1),
            vertical: Vec::new(),
            row: Vec::new(),
        }
    }

    pub(crate) fn matches(&self, source: (u32, u32), output: (u32, u32)) -> bool {
        self.source == source && self.output == output
    }

    pub(crate) fn affected_region(&self, rect: &IntRect) -> Option<IntRect> {
        let x = affected_samples(&self.x, rect.left() as usize..rect.right() as usize);
        let y = affected_samples(&self.y, rect.top() as usize..rect.bottom() as usize);
        IntRect::from_ltrb(x.start as i32, y.start as i32, x.end as i32, y.end as i32)
    }

    pub(crate) fn patch(&mut self, source: &[u8], output: &mut [u8], damage: &[IntRect], changed: &mut [bool]) -> u64 {
        let mut regions: Vec<_> = damage.iter().filter_map(|rect| {
            let x = affected_samples(&self.x, rect.left() as usize..rect.right() as usize);
            let y = affected_samples(&self.y, rect.top() as usize..rect.bottom() as usize);
            (!x.is_empty() && !y.is_empty()).then_some((x, y))
        }).collect();
        regions.sort_unstable_by_key(|(_, y)| y.start);
        let Some((_, first)) = regions.first() else { return 0 };
        let bottom = regions.iter().map(|(_, y)| y.end).max().unwrap();
        let stride = self.output.0 as usize * 4;
        let mut pixels = 0;
        let mut upcoming = regions.iter().peekable();
        let mut active: Vec<&(Range<usize>, Range<usize>)> = Vec::new();
        for y in first.start..bottom {
            active.retain(|(_, rows)| rows.end > y);
            while upcoming.peek().is_some_and(|(_, rows)| rows.start == y) {
                active.push(upcoming.next().unwrap());
            }
            active.sort_unstable_by_key(|(x, _)| x.start);
            let target = &mut output[y * stride..(y + 1) * stride];
            let mut spans = active.iter().map(|(x, _)| x.clone());
            let Some(mut span) = spans.next() else { continue };
            for next in spans {
                if span.end >= next.start {
                    span.end = span.end.max(next.end);
                } else {
                    pixels += span.len() as u64;
                    changed[y / 2] |= self.patch_span(source, target, y, span);
                    span = next;
                }
            }
            pixels += span.len() as u64;
            changed[y / 2] |= self.patch_span(source, target, y, span);
        }
        pixels
    }

    pub(crate) fn resize_all(&mut self, source: &[u8], output: &mut [u8], changed: &mut [bool]) {
        let width = self.output.0 as usize;
        for (y, row) in output.chunks_exact_mut(width * 4).enumerate() {
            changed[y / 2] |= self.patch_span(source, row, y, 0..width);
        }
    }

    fn patch_span(&mut self, source: &[u8], target: &mut [u8], y: usize, x: Range<usize>) -> bool {
        let cols = &self.x[x.clone()];
        let left = cols[0].start;
        let right = cols[cols.len() - 1].end();
        self.vertical.resize(right - left, [0.0; 4]);
        self.vertical.fill([0.0; 4]);
        let row = &self.y[y];
        let width = self.source.0 as usize;
        for (i, &weight) in row.weights.iter().enumerate() {
            let start = ((row.start + i) * width + left) * 4;
            let pixels = &source[start..start + (right - left) * 4];
            for (sum, pixel) in self.vertical.iter_mut().zip(pixels.chunks_exact(4)) {
                for c in 0..4 {
                    sum[c] += f32::from(pixel[c]) * weight;
                }
            }
        }
        self.row.resize(cols.len() * 4, 0);
        for (col, dest) in cols.iter().zip(self.row.chunks_exact_mut(4)) {
            let mut sum = [0.0; 4];
            let pixels = &self.vertical[col.start - left..col.end() - left];
            for (pixel, &weight) in pixels.iter().zip(col.weights.iter()) {
                for c in 0..4 {
                    sum[c] += pixel[c] * weight;
                }
            }
            for c in 0..4 {
                dest[c] = round_channel(sum[c]);
            }
        }
        let target = &mut target[x.start * 4..x.end * 4];
        let changed = &*target != self.row.as_slice();
        target.copy_from_slice(&self.row);
        changed
    }
}

fn round_channel(value: f32) -> u8 {
    let value = value.clamp(0.0, 255.0);
    let integer = value as i32;
    (integer + i32::from(value - integer as f32 >= 0.5)) as u8
}

fn affected_samples(axis: &[Sample], damage: Range<usize>) -> Range<usize> {
    axis.partition_point(|sample| sample.end() <= damage.start)
        ..axis.partition_point(|sample| sample.start < damage.end)
}

// The tap bounds and f32 operations match image 0.25's vertical and horizontal samplers.
fn samples(source: u32, output: u32) -> Vec<Sample> {
    let ratio = source as f32 / output as f32;
    let step = ratio.max(1.0);
    let support = LANCZOS_RADIUS * step;
    (0..output).map(|i| {
        let center = (i as f32 + 0.5) * ratio;
        let start = ((center - support).floor() as i64).clamp(0, i64::from(source) - 1);
        let end = ((center + support).ceil() as i64).clamp(start + 1, i64::from(source));
        let center = center - 0.5;
        let mut sum = 0.0;
        let mut weights: Box<[_]> = (start..end).map(|j| {
            let offset = (j as f32 - center) / step;
            let weight = if offset.abs() < LANCZOS_RADIUS {
                sinc(offset) * sinc(offset / LANCZOS_RADIUS)
            } else {
                0.0
            };
            sum += weight;
            weight
        }).collect();
        for weight in &mut weights { *weight /= sum; }
        Sample { start: start as usize, weights }
    }).collect()
}

fn sinc(x: f32) -> f32 {
    let radians = x * std::f32::consts::PI;
    if x == 0.0 { 1.0 } else { radians.sin() / radians }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage, imageops::{FilterType, resize}};

    #[test]
    fn resample_output_rounding_matches_both_sides_of_every_half_tie() {
        for integer in 0..255 {
            let tie = (integer as f32 + 0.5).to_bits();
            for bits in [tie - 1, tie, tie + 1] {
                let value = f32::from_bits(bits);
                assert_eq!(round_channel(value), value.round() as u8, "{value}");
            }
        }
        assert_eq!(round_channel(-1.0), 0);
        assert_eq!(round_channel(256.0), 255);
    }

    #[test]
    fn damaged_lanczos_pixels_match_the_whole_image() {
        let mut state = 0xa7d9_0f23_u32;
        let mut random = |limit| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state % limit
        };
        for scale in [0.5_f64, 0.75, 1.0 / 3.0, 1.5] {
            for case in 0..50 {
                let (width, height) = match case {
                    0 => (37, 23),
                    1 => (1920, 1080),
                    _ => (37 + random(1884), 23 + random(1058)),
                };
                let (out_width, out_height) = ((f64::from(width) * scale).ceil() as u32,
                    (f64::from(height) * scale).ceil() as u32);
                let mut source = RgbaImage::from_fn(width, height, |_, _| {
                    Rgba(random(u32::MAX).to_le_bytes())
                });
                let mut sampler = Lanczos3::new((width, height), (out_width, out_height));
                let mut rows = vec![false; out_height.div_ceil(2) as usize];
                let mut output = resize(&source, out_width, out_height, FilterType::Lanczos3).into_raw();
                let mut streamed = vec![0; output.len()];
                sampler.resize_all(source.as_raw(), &mut streamed, &mut rows);
                assert!(streamed == output, "full resize differs for {width}x{height} at scale {scale}");
                rows.fill(false);
                let mut rects = Vec::new();
                for index in 0..20 {
                    let w = 1 + random(width / 3);
                    let h = 1 + random(height / 3);
                    let x = match index { 0 => 0, 1 => width - w, _ => random(width - w + 1) };
                    let y = match index { 2 => 0, 3 => height - h, _ => random(height - h + 1) };
                    rects.push(IntRect::from_xywh(x as i32, y as i32, w, h).unwrap());
                    for row in y..y+h {
                        for col in x..x+w {
                            source.put_pixel(col, row, Rgba(random(u32::MAX).to_le_bytes()));
                        }
                    }
                }
                sampler.patch(source.as_raw(), &mut output, &rects, &mut rows);
                let expected = resize(&source, out_width, out_height, FilterType::Lanczos3);
                if let Some(i) = output.iter().zip(expected.as_raw()).position(|(a, b)| a != b) {
                    panic!("{width}x{height} at scale {scale}: pixel ({}, {}), channel {}: {} versus {}",
                        i / 4 % out_width as usize, i / 4 / out_width as usize, i % 4, output[i], expected.as_raw()[i]);
                }
            }
        }
    }
}
