//! Chromium's software raster at medium quality: `cc::SoftwareImageDecodeCache` mip level, then bilinear.

struct Level {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 4]>,
}

pub(super) fn mip_bilinear(pixels: &[u8], width: u32, height: u32, target_width: u32, target_height: u32) -> Vec<u8> {
    let mut level = Level {
        width,
        height,
        pixels: pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect(),
    };
    let index = mip_level_for_size(width, height, target_width, target_height);
    for _ in 0..index {
        level = halve(&level);
    }
    let staged = bilinear(level, mip_size(width, index), mip_size(height, index));
    bilinear(staged, target_width, target_height).pixels.into_iter().flatten().collect()
}

/// `cc::MipMapUtil::GetLevelForSize`.
fn mip_size(size: u32, level: u32) -> u32 {
    ((u64::from(size) + (1u64 << level) - 1) >> level).max(1) as u32
}

fn mip_level_for_size(width: u32, height: u32, target_width: u32, target_height: u32) -> u32 {
    let mut level = 0;
    while level < 31
        && (mip_size(width, level) > 1 || mip_size(height, level) > 1)
        && mip_size(width, level + 1) >= target_width
        && mip_size(height, level + 1) >= target_height
    {
        level += 1;
    }
    level
}

/// One level of Skia's `SkMipmapHQDownSampler`.
fn halve(source: &Level) -> Level {
    fn taps(length: u32) -> &'static [(u32, u32)] {
        match length {
            1 => &[(0, 1)],
            n if n % 2 == 1 => &[(0, 1), (1, 2), (2, 1)],
            _ => &[(0, 1), (1, 1)],
        }
    }
    let (width, height) = ((source.width / 2).max(1), (source.height / 2).max(1));
    let (columns, rows) = (taps(source.width), taps(source.height));
    let total: u32 = columns.iter().map(|t| t.1).sum::<u32>() * rows.iter().map(|t| t.1).sum::<u32>();
    let at = |x: u32, y: u32| source.pixels[(y.min(source.height - 1) * source.width + x.min(source.width - 1)) as usize];
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u32; 4];
            for &(dy, wy) in rows {
                for &(dx, wx) in columns {
                    let pixel = at(2 * x + dx, 2 * y + dy);
                    for (total, channel) in sum.iter_mut().zip(pixel) {
                        *total += u32::from(channel) * wx * wy;
                    }
                }
            }
            pixels.push(sum.map(|value| (value / total) as u8));
        }
    }
    Level { width, height, pixels }
}

fn bilinear(source: Level, width: u32, height: u32) -> Level {
    if (source.width, source.height) == (width, height) {
        return source;
    }
    let axis = |destination: u32, source_length: u32, destination_length: u32| {
        let position = ((destination as f32 + 0.5) * source_length as f32 / destination_length as f32 - 0.5)
            .clamp(0.0, (source_length - 1) as f32);
        let first = position.floor() as u32;
        (first, (first + 1).min(source_length - 1), position - first as f32)
    };
    let columns: Vec<_> = (0..width).map(|x| axis(x, source.width, width)).collect();
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        let (y0, y1, fy) = axis(y, source.height, height);
        let row = |y: u32| &source.pixels[(y * source.width) as usize..((y + 1) * source.width) as usize];
        let (top, bottom) = (row(y0), row(y1));
        for &(x0, x1, fx) in &columns {
            let (a, b, c, d) = (top[x0 as usize], top[x1 as usize], bottom[x0 as usize], bottom[x1 as usize]);
            pixels.push(std::array::from_fn(|k| {
                let upper = f32::from(a[k]) + (f32::from(b[k]) - f32::from(a[k])) * fx;
                let lower = f32::from(c[k]) + (f32::from(d[k]) - f32::from(c[k])) * fx;
                (upper + (lower - upper) * fy).round() as u8
            }));
        }
    }
    Level { width, height, pixels }
}

/// `(dx, dy)` is in -0.5..=0.5: the destination covers the device pixels whose centres fall inside it.
pub(super) fn shift(pixels: &[u8], width: u32, height: u32, dx: f32, dy: f32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let (ox, oy) = (dx.floor() as isize, dy.floor() as isize);
    let fx = ((dx - ox as f32) * 256.).round() as u32;
    let fy = ((dy - oy as f32) * 256.).round() as u32;
    let weights = [(256 - fx) * (256 - fy), fx * (256 - fy), (256 - fx) * fy, fx * fy];
    let clamp = |v: isize, n: usize| v.clamp(0, n as isize - 1) as usize;
    let columns: Vec<[usize; 2]> = (0..w as isize).map(|x| [clamp(x + ox, w) * 4, clamp(x + ox + 1, w) * 4]).collect();
    let mut out = vec![0u8; pixels.len()];
    for y in 0..h {
        let top = &pixels[clamp(y as isize + oy, h) * w * 4..][..w * 4];
        let bottom = &pixels[clamp(y as isize + oy + 1, h) * w * 4..][..w * 4];
        let row = &mut out[y * w * 4..][..w * 4];
        for (pixel, &[left, right]) in row.chunks_exact_mut(4).zip(&columns) {
            for k in 0..4 {
                let sum = u32::from(top[left + k]) * weights[0] + u32::from(top[right + k]) * weights[1]
                    + u32::from(bottom[left + k]) * weights[2] + u32::from(bottom[right + k]) * weights[3];
                pixel[k] = ((sum + 32768) >> 16) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mip_levels_follow_the_rounded_up_sizes() {
        assert_eq!(mip_level_for_size(480, 320, 480, 320), 0);
        assert_eq!(mip_level_for_size(480, 320, 241, 160), 0);
        assert_eq!(mip_level_for_size(480, 320, 240, 160), 1);
        assert_eq!(mip_level_for_size(480, 320, 119, 80), 2);
        assert_eq!(mip_level_for_size(900, 627, 603, 420), 0);
        assert_eq!(mip_level_for_size(901, 627, 226, 157), 2);
        assert_eq!(mip_level_for_size(4, 4, 1, 1), 2);
        assert_eq!(mip_level_for_size(10, 10, 20, 20), 0);
    }

    #[test]
    fn a_half_size_reduction_averages_each_two_by_two_block() {
        let pixels: Vec<u8> = [[0u8, 0, 0, 255], [255, 255, 255, 255], [255, 0, 0, 255], [0, 0, 255, 255]]
            .into_iter().cycle().take(16).flatten().collect();
        assert_eq!(mip_bilinear(&pixels, 4, 4, 2, 2), [[127, 127, 127, 255], [127, 0, 127, 255]].repeat(2).concat());
        let odd: Vec<u8> = (0..3).flat_map(|x| [x as u8 * 100, 0, 0, 255]).collect();
        assert_eq!(mip_bilinear(&odd, 3, 1, 1, 1), vec![100, 0, 0, 255]);
    }

    #[test]
    fn a_half_pixel_shift_blends_neighbouring_pixels() {
        let pixels: Vec<u8> = [0u8, 100, 200].iter().flat_map(|&v| [v, v, v, 255]).collect();
        let grey = |values: &[u8]| values.iter().flat_map(|&v| [v, v, v, 255]).collect::<Vec<u8>>();
        assert_eq!(shift(&pixels, 3, 1, -0.5, 0.), grey(&[0, 50, 150]));
        assert_eq!(shift(&pixels, 3, 1, 0.25, 0.), grey(&[25, 125, 200]));
    }

    #[test]
    fn bilinear_samples_destination_pixel_centres() {
        let pixels: Vec<u8> = [0u8, 60, 120, 180].iter().flat_map(|&v| [v, v, v, 255]).collect();
        let grey = |values: &[u8]| values.iter().flat_map(|&v| [v, v, v, 255]).collect::<Vec<u8>>();
        assert_eq!(mip_bilinear(&pixels, 4, 1, 3, 1), grey(&[10, 90, 170]));
        assert_eq!(mip_bilinear(&pixels[..8], 2, 1, 4, 1), grey(&[0, 15, 45, 60]));
    }
}
