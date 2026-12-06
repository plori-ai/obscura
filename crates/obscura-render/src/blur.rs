pub(super) fn gaussian<const CHANNELS: usize>(pixels: &mut [u8], width: usize, height: usize, sigma: f32) {
    filter::<CHANNELS, false>(pixels, width, height, [sigma; 2]);
}

/// A Gaussian blur with separate horizontal and vertical standard deviations.
pub(super) fn gaussian_xy<const CHANNELS: usize>(pixels: &mut [u8], width: usize, height: usize, sigma: [f32; 2]) {
    filter::<CHANNELS, false>(pixels, width, height, sigma);
}

pub(super) fn mirrored(pixels: &mut [u8], width: usize, height: usize, sigma: f32) {
    filter::<4, true>(pixels, width, height, [sigma; 2]);
}

pub(super) fn mirrored_xy(pixels: &mut [u8], width: usize, height: usize, sigma: [f32; 2]) {
    filter::<4, true>(pixels, width, height, sigma);
}

fn filter<const CHANNELS: usize, const MIRROR: bool>(pixels: &mut [u8], width: usize, height: usize, sigma: [f32; 2]) {
    let [x, y] = sigma.map(|s| if s.is_finite() && s >= 0.25 { s } else { 0. });
    if (x == 0. && y == 0.) || width == 0 || height == 0
        || width.checked_mul(height).and_then(|n| n.checked_mul(CHANNELS)) != Some(pixels.len()) {
        return;
    }
    let stride = width * CHANNELS;
    let mut scratch = vec![0; pixels.len()];
    if x > 0. {
        transpose::<CHANNELS>(pixels, &mut scratch, width, height);
        axis::<MIRROR>(&mut scratch, pixels, height * CHANNELS, x);
        transpose::<CHANNELS>(pixels, &mut scratch, height, width);
    } else {
        scratch.copy_from_slice(pixels);
    }
    if y > 0. {
        axis::<MIRROR>(&mut scratch, pixels, stride, y);
    } else {
        pixels.copy_from_slice(&scratch);
    }
}

/// Blur the rows of `src` (each `stride` bytes) along the row index into `dst`; `src` is scratch afterwards.
fn axis<const MIRROR: bool>(src: &mut [u8], dst: &mut [u8], stride: usize, sigma: f32) {
    if sigma < 2.0 {
        let radius = (3.0 * sigma).ceil() as usize;
        let mut weights = [0.0; 13];
        let kernel = &mut weights[..2 * radius + 1];
        for (i, weight) in kernel.iter_mut().enumerate() {
            let offset = (i as f32 - radius as f32) / sigma;
            *weight = (-0.5 * offset * offset).exp();
        }
        let sum = kernel.iter().sum::<f32>();
        for weight in kernel.iter_mut() { *weight /= sum; }
        convolve::<MIRROR>(src, dst, stride, src.len() / stride, kernel);
        return;
    }
    let sigma = f64::from(sigma);
    let ideal = (4.0 * sigma * sigma + 1.0).sqrt();
    let lower_radius = ((ideal.floor() as u32).saturating_sub(1) / 2) as usize;
    let lower_width = (2 * lower_radius + 1) as f64;
    let lower_count = ((12.0 * sigma * sigma - 3.0 * lower_width * lower_width - 12.0 * lower_width - 9.0)
        / (-4.0 * lower_width - 4.0)).round().clamp(0.0, 3.0) as usize;
    let radii = std::array::from_fn(|i| lower_radius + usize::from(i >= lower_count));
    box_passes::<MIRROR>(src, dst, stride, radii);
}

fn transpose<const CHANNELS: usize>(src: &[u8], dst: &mut [u8], width: usize, height: usize) {
    for top in (0..height).step_by(16) {
        for x in 0..width {
            let column = &mut dst[(x * height + top) * CHANNELS..];
            for (y, pixel) in column.chunks_exact_mut(CHANNELS).take((height - top).min(16)).enumerate() {
                let offset = ((top + y) * width + x) * CHANNELS;
                pixel.copy_from_slice(&src[offset..offset + CHANNELS]);
            }
        }
    }
}

fn box_passes<'a, const MIRROR: bool>(mut src: &'a mut [u8], mut dst: &'a mut [u8], stride: usize, radii: [usize; 3]) {
    let height = src.len() / stride;
    let zeros = vec![0u8; stride];
    let mut sums = vec![0u32; stride];
    for radius in radii {
        let divisor = 2 * radius as u64 + 1;
        let reciprocal_q24 = (((1 << 24) + divisor / 2) / divisor) as u32;
        sums.fill(0);
        if MIRROR {
            let period = 2 * height;
            let cycles = divisor as usize / period;
            if cycles > 0 {
                for row in src.chunks_exact(stride) {
                    for (sum, &v) in sums.iter_mut().zip(row) { *sum += 2 * cycles as u32 * u32::from(v); }
                }
            }
            for n in 0..divisor as usize % period {
                let row = reflected(n as isize - radius as isize, height) * stride;
                for (sum, &v) in sums.iter_mut().zip(&src[row..row + stride]) { *sum += u32::from(v); }
            }
        } else {
            for row in src.chunks_exact(stride).take(radius + 1) {
                for (sum, &v) in sums.iter_mut().zip(row) { *sum += u32::from(v); }
            }
        }
        for (y, out) in dst.chunks_exact_mut(stride).enumerate() {
            let outgoing = if y >= radius { &src[(y - radius) * stride..][..stride] }
                else if MIRROR { &src[reflected(y as isize - radius as isize, height) * stride..][..stride] } else { &zeros };
            let incoming = if y < height.saturating_sub(radius + 1) { &src[(y + radius + 1) * stride..][..stride] }
                else if MIRROR { &src[reflected((y + radius + 1) as isize, height) * stride..][..stride] } else { &zeros };
            if MIRROR && divisor > 512 {
                for i in 0..stride {
                    out[i] = ((u64::from(sums[i]) + divisor/2) / divisor) as u8;
                    sums[i] = sums[i] - u32::from(outgoing[i]) + u32::from(incoming[i]);
                }
                continue;
            }
            for i in 0..stride {
                out[i] = ((sums[i] * reciprocal_q24 + (1 << 23)) >> 24) as u8;
                sums[i] = sums[i] - u32::from(outgoing[i]) + u32::from(incoming[i]);
            }
        }
        std::mem::swap(&mut src, &mut dst);
    }
}

fn reflected(n: isize, size: usize) -> usize {
    let period = 2 * size;
    let i = n.rem_euclid(period as isize) as usize;
    i.min(period - 1 - i)
}

fn convolve<const MIRROR: bool>(src: &[u8], dst: &mut [u8], stride: usize, length: usize, weights: &[f32]) {
    let radius = weights.len() / 2;
    let mut sums = vec![0.0; stride];
    for (i, out) in dst.chunks_exact_mut(stride).enumerate() {
        sums.fill(0.0);
        if MIRROR && (i < radius || i + radius >= length) {
            for (k, &weight) in weights.iter().enumerate() {
                let row = reflected((i + k) as isize - radius as isize, length) * stride;
                for (sum, &v) in sums.iter_mut().zip(&src[row..row + stride]) { *sum += f32::from(v) * weight; }
            }
            for (v, &sum) in out.iter_mut().zip(&sums) { *v = (sum + 0.5) as u8; }
            continue;
        }
        let start = i.saturating_sub(radius);
        let end = (i + radius + 1).min(length);
        for (row, &weight) in src[start * stride..end * stride].chunks_exact(stride)
            .zip(&weights[radius.saturating_sub(i)..]) {
            for (sum, &v) in sums.iter_mut().zip(row) { *sum += f32::from(v) * weight; }
        }
        for (v, &sum) in out.iter_mut().zip(&sums) { *v = (sum + 0.5) as u8; }
    }
}
