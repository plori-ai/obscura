// Copyright 2020 the Resvg Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Based on https://github.com/fschutt/fastblur

#![allow(clippy::needless_range_loop)]

use super::ImageRefMut;
use rgb::{ComponentBytes, RGBA8};
use std::ops::Range;
use std::cmp;

const STEPS: usize = 5;

/// Applies a box blur.
///
/// Input image pixels should have a **premultiplied alpha**.
///
/// A negative or zero `sigma_x`/`sigma_y` will disable the blur along that axis.
pub fn apply(sigma_x: f64, sigma_y: f64, src: ImageRefMut) {
    let boxes_horz = create_box_gauss(sigma_x as f32);
    let boxes_vert = create_box_gauss(sigma_y as f32);
    if let Some((x, y)) = constant_interiors(&src, &boxes_horz, &boxes_vert) {
        let width = src.width as usize;
        let compact_width = width - x.len();
        let compact_height = src.height as usize - y.len();
        let mut compact = Vec::with_capacity(compact_width * compact_height);
        for row in (0..y.start).chain(y.end..src.height as usize) {
            let line = &src.data[row * width..(row + 1) * width];
            compact.extend_from_slice(&line[..x.start]);
            compact.extend_from_slice(&line[x.end..]);
        }
        let compact_image = ImageRefMut::new(compact_width as u32, compact_height as u32, &mut compact);
        blur_passes(&boxes_horz, &boxes_vert, compact_image);
        for (row, line) in src.data.chunks_exact_mut(width).enumerate() {
            let sy = row - row.saturating_sub(y.start).min(y.len());
            let input = &compact[sy * compact_width..(sy + 1) * compact_width];
            line[..x.start].copy_from_slice(&input[..x.start]);
            if !x.is_empty() {
                line[x.clone()].fill(input[x.start]);
            }
            line[x.end..].copy_from_slice(&input[x.start..]);
        }
    } else {
        blur_passes(&boxes_horz, &boxes_vert, src);
    }
}

/// Applies the box blur of `apply` to a single 8-bit channel, row-major with `width` columns.
pub fn apply_alpha(sigma_x: f64, sigma_y: f64, width: usize, plane: &mut [u8]) {
    let height = plane.len() / width;
    let mut back = vec![0u8; plane.len()];
    let boxes_horz = create_box_gauss(sigma_x as f32);
    let boxes_vert = create_box_gauss(sigma_y as f32);
    for (horz, vert) in boxes_horz.iter().zip(boxes_vert.iter()) {
        vertical_plane(((vert - 1) / 2) as usize, plane, &mut back, width, height);
        horizontal_plane(((horz - 1) / 2) as usize, &back, plane, width);
    }
}

fn vertical_plane(radius: usize, src: &[u8], dst: &mut [u8], width: usize, height: usize) {
    if radius == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let scale = 1.0 / (radius * 2 + 1) as f32;
    let row = |y: usize| &src[y * width..(y + 1) * width];
    let mut sums = vec![0u32; width];
    for y in 0..radius.min(height) {
        for (sum, v) in sums.iter_mut().zip(row(y)) {
            *sum += u32::from(*v);
        }
    }
    for (y, out) in dst.chunks_exact_mut(width).enumerate() {
        if y + radius < height {
            for (sum, v) in sums.iter_mut().zip(row(y + radius)) {
                *sum += u32::from(*v);
            }
        }
        if let Some(leaving) = y.checked_sub(radius + 1) {
            for (sum, v) in sums.iter_mut().zip(row(leaving)) {
                *sum -= u32::from(*v);
            }
        }
        for (o, sum) in out.iter_mut().zip(&sums) {
            *o = round(*sum as f32 * scale) as u8;
        }
    }
}

fn horizontal_plane(radius: usize, src: &[u8], dst: &mut [u8], width: usize) {
    if radius == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let scale = 1.0 / (radius * 2 + 1) as f32;
    for (line, out) in src.chunks_exact(width).zip(dst.chunks_exact_mut(width)) {
        let mut sum: u32 = line[..radius.min(width)].iter().map(|v| u32::from(*v)).sum();
        for (x, o) in out.iter_mut().enumerate() {
            if x + radius < width {
                sum += u32::from(line[x + radius]);
            }
            if let Some(leaving) = x.checked_sub(radius + 1) {
                sum -= u32::from(line[leaving]);
            }
            *o = round(sum as f32 * scale) as u8;
        }
    }
}

/// How far from its source a pixel can change, in pixels, along one axis.
pub fn reach(sigma: f64) -> usize {
    create_box_gauss(sigma as f32).iter().fold(0, |sum, size| sum + ((size - 1) / 2) as usize)
}

fn constant_interiors(image: &ImageRefMut, horizontal: &[i32; STEPS], vertical: &[i32; STEPS]) -> Option<(Range<usize>, Range<usize>)> {
    fn interior(longest: Range<usize>, boxes: &[i32; STEPS]) -> Range<usize> {
        let reach = boxes.iter().fold(0usize, |sum, size| sum.saturating_add(((size - 1) / 2) as usize));
        // Each edge needs the sum of the box radii, plus one sample for the constant interior.
        if longest.len() > reach.saturating_mul(2).saturating_add(1) {
            longest.start + reach..longest.end - reach - 1
        } else {
            0..0
        }
    }
    let width = image.width as usize;
    let height = image.height as usize;
    if width < 2 || height < 2 {
        return None;
    }
    let mut equal = vec![true; width];
    let mut longest = 0..0;
    let mut start = 0;
    let mut previous: &[RGBA8] = &[];
    for (i, row) in image.data.chunks_exact(width).enumerate() {
        if row.as_bytes() != previous.as_bytes() {
            start = i;
            for (same, pair) in equal[1..].iter_mut().zip(row.windows(2)) {
                *same &= pair[0] == pair[1];
            }
            previous = row;
        }
        if i + 1 - start > longest.len() {
            longest = start..i + 1;
        }
    }
    let y = interior(longest, vertical);
    longest = 0..0;
    start = 0;
    for (i, same) in equal.into_iter().enumerate() {
        if !same { start = i; }
        if i + 1 - start > longest.len() {
            longest = start..i + 1;
        }
    }
    let x = interior(longest, horizontal);
    (x.len() >= width.div_ceil(4) || y.len() >= height.div_ceil(4)).then_some((x, y))
}

fn blur_passes(boxes_horz: &[i32; STEPS], boxes_vert: &[i32; STEPS], mut src: ImageRefMut) {
    let mut backbuf = src.data.to_vec();
    let mut backbuf = ImageRefMut::new(src.width, src.height, &mut backbuf);

    for (box_size_horz, box_size_vert) in boxes_horz.iter().zip(boxes_vert.iter()) {
        let radius_horz = ((box_size_horz - 1) / 2) as usize;
        let radius_vert = ((box_size_vert - 1) / 2) as usize;
        box_blur_impl(radius_horz, radius_vert, &mut backbuf, &mut src);
    }
}

#[inline(never)]
fn create_box_gauss(sigma: f32) -> [i32; STEPS] {
    if sigma > 0.0 {
        let n_float = STEPS as f32;

        // Ideal averaging filter width
        let w_ideal = (12.0 * sigma * sigma / n_float).sqrt() + 1.0;
        let mut wl = w_ideal.floor() as i32;
        if wl % 2 == 0 {
            wl -= 1;
        }

        let wu = wl + 2;

        let wl_float = wl as f32;
        let m_ideal = (12.0 * sigma * sigma
            - n_float * wl_float * wl_float
            - 4.0 * n_float * wl_float
            - 3.0 * n_float)
            / (-4.0 * wl_float - 4.0);
        let m = m_ideal.round() as usize;

        let mut sizes = [0; STEPS];
        for i in 0..STEPS {
            if i < m {
                sizes[i] = wl;
            } else {
                sizes[i] = wu;
            }
        }

        sizes
    } else {
        [1; STEPS]
    }
}

#[inline]
fn box_blur_impl(
    blur_radius_horz: usize,
    blur_radius_vert: usize,
    backbuf: &mut ImageRefMut,
    frontbuf: &mut ImageRefMut,
) {
    box_blur_vert(blur_radius_vert, frontbuf, backbuf);
    box_blur_horz(blur_radius_horz, backbuf, frontbuf);
}

#[inline]
fn box_blur_vert(blur_radius: usize, backbuf: &ImageRefMut, frontbuf: &mut ImageRefMut) {
    if blur_radius == 0 {
        frontbuf.data.copy_from_slice(backbuf.data);
        return;
    }

    let width = backbuf.width as usize;
    let height = backbuf.height as usize;

    let scale = 1.0 / (blur_radius * 2 + 1) as f32;
    let strip = width.min(1024);
    let blank = vec![RGBA8::default(); strip];
    let mut sums = vec![[0u64; 4]; strip];
    for x in (0..width).step_by(strip) {
        let count = strip.min(width - x);
        sums.fill([0; 4]);
        let row = |y: usize| &backbuf.data[y * width + x..y * width + x + count];
        for y in 0..blur_radius.min(height) {
            for (sum, p) in sums.iter_mut().zip(row(y)) {
                for (s, v) in sum.iter_mut().zip([p.r, p.g, p.b, p.a]) {
                    *s += u64::from(v);
                }
            }
        }
        for y in 0..height {
            let entering = y + blur_radius;
            let added = if entering < height { row(entering) } else { &blank[..count] };
            let removed = y.checked_sub(blur_radius + 1).map_or(&blank[..count], row);
            if y > 0 && added.as_bytes() == removed.as_bytes() {
                let start = (y - 1) * width + x;
                frontbuf.data.copy_within(start..start + count, start + width);
                continue;
            }
            let start = y * width + x;
            let output = &mut frontbuf.data[start..start + count];
            for (((sum, dst), a), b) in sums.iter_mut().zip(output).zip(added).zip(removed) {
                let update = |sum: &mut u64, add, remove| {
                    *sum = *sum + u64::from(add) - u64::from(remove);
                    round(*sum as f32 * scale) as u8
                };
                *dst = RGBA8::new(update(&mut sum[0], a.r, b.r), update(&mut sum[1], a.g, b.g),
                    update(&mut sum[2], a.b, b.b), update(&mut sum[3], a.a, b.a));
            }
        }
    }
}

#[inline]
fn box_blur_horz(blur_radius: usize, backbuf: &ImageRefMut, frontbuf: &mut ImageRefMut) {
    if blur_radius == 0 {
        frontbuf.data.copy_from_slice(backbuf.data);
        return;
    }

    let width = backbuf.width as usize;
    let height = backbuf.height as usize;

    let iarr = 1.0 / (blur_radius + blur_radius + 1) as f32;
    let blur_radius_prev = blur_radius as isize - width as isize;
    let blur_radius_next = blur_radius as isize + 1;

    for i in 0..height {
        let row_start = i * width; // inclusive
        let row_end = (i + 1) * width - 1; // inclusive
        if i > 0 && backbuf.data[row_start..=row_end].as_bytes() == backbuf.data[row_start - width..row_start].as_bytes() {
            frontbuf.data.copy_within(row_start - width..row_start, row_start);
            continue;
        }
        let mut ti = i * width; // VERTICAL: $i;
        let mut li = ti;
        let mut ri = ti + blur_radius;

        let fv = RGBA8::default();
        let lv = RGBA8::default();

        let mut val_r = blur_radius_next * (fv.r as isize);
        let mut val_g = blur_radius_next * (fv.g as isize);
        let mut val_b = blur_radius_next * (fv.b as isize);
        let mut val_a = blur_radius_next * (fv.a as isize);

        // Get the pixel at the specified index, or the first pixel of the row
        // if the index is beyond the left edge of the image
        let get_left = |i| {
            if i < row_start { fv } else { backbuf.data[i] }
        };

        // Get the pixel at the specified index, or the last pixel of the row
        // if the index is beyond the right edge of the image
        let get_right = |i| {
            if i > row_end { lv } else { backbuf.data[i] }
        };

        for j in 0..cmp::min(blur_radius, width) {
            let bb = backbuf.data[ti + j]; // VERTICAL: ti + j * width
            val_r += bb.r as isize;
            val_g += bb.g as isize;
            val_b += bb.b as isize;
            val_a += bb.a as isize;
        }
        if blur_radius > width {
            val_r += blur_radius_prev * (lv.r as isize);
            val_g += blur_radius_prev * (lv.g as isize);
            val_b += blur_radius_prev * (lv.b as isize);
            val_a += blur_radius_prev * (lv.a as isize);
        }

        // Process the left side where we need pixels from beyond the left edge
        for _ in 0..cmp::min(width, blur_radius + 1) {
            let bb = get_right(ri);
            ri += 1;
            val_r += sub(bb.r, fv.r);
            val_g += sub(bb.g, fv.g);
            val_b += sub(bb.b, fv.b);
            val_a += sub(bb.a, fv.a);

            frontbuf.data[ti] = RGBA8 {
                r: round(val_r as f32 * iarr) as u8,
                g: round(val_g as f32 * iarr) as u8,
                b: round(val_b as f32 * iarr) as u8,
                a: round(val_a as f32 * iarr) as u8,
            };
            ti += 1; // VERTICAL : ti += width, same with the other areas
        }

        if width <= blur_radius {
            // otherwise `(width - blur_radius)` will underflow
            continue;
        }

        // Process the middle where we know we won't bump into borders
        // without the extra indirection of get_left/get_right. This is faster.
        for _ in (blur_radius + 1)..(width - blur_radius) {
            let bb1 = backbuf.data[ri];
            ri += 1;
            let bb2 = backbuf.data[li];
            li += 1;

            val_r += sub(bb1.r, bb2.r);
            val_g += sub(bb1.g, bb2.g);
            val_b += sub(bb1.b, bb2.b);
            val_a += sub(bb1.a, bb2.a);

            frontbuf.data[ti] = RGBA8 {
                r: round(val_r as f32 * iarr) as u8,
                g: round(val_g as f32 * iarr) as u8,
                b: round(val_b as f32 * iarr) as u8,
                a: round(val_a as f32 * iarr) as u8,
            };
            ti += 1;
        }

        // Process the right side where we need pixels from beyond the right edge
        for _ in 0..cmp::min(width - blur_radius - 1, blur_radius) {
            let bb = get_left(li);
            li += 1;

            val_r += sub(lv.r, bb.r);
            val_g += sub(lv.g, bb.g);
            val_b += sub(lv.b, bb.b);
            val_a += sub(lv.a, bb.a);

            frontbuf.data[ti] = RGBA8 {
                r: round(val_r as f32 * iarr) as u8,
                g: round(val_g as f32 * iarr) as u8,
                b: round(val_b as f32 * iarr) as u8,
                a: round(val_a as f32 * iarr) as u8,
            };
            ti += 1;
        }
    }
}

/// Fast rounding for x <= 2^23.
/// This is orders of magnitude faster than built-in rounding intrinsic.
///
/// Source: https://stackoverflow.com/a/42386149/585725
#[inline]
fn round(mut x: f32) -> f32 {
    x += 12582912.0;
    x -= 12582912.0;
    x
}

#[inline]
fn sub(c1: u8, c2: u8) -> isize {
    c1 as isize - c2 as isize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_plane_blur_matches_the_alpha_channel_of_the_color_blur() {
        for (width, height) in [(1usize, 1usize), (3, 9), (17, 5), (64, 41), (127, 33)] {
            let plane: Vec<u8> = (0..width * height)
                .map(|i| ((i * 37 + (i / width) * 11) % 251) as u8)
                .collect();
            for (sx, sy) in [(0., 3.), (7., 0.), (3.1, 2.2), (17., 31.), (2., 2.)] {
                let mut color: Vec<_> = plane.iter().map(|a| RGBA8::new(0, 0, 0, *a)).collect();
                apply(sx, sy, ImageRefMut::new(width as u32, height as u32, &mut color));
                let mut actual = plane.clone();
                apply_alpha(sx, sy, width, &mut actual);
                let expected: Vec<u8> = color.iter().map(|p| p.a).collect();
                assert_eq!(actual, expected, "{width}x{height} sigma {sx},{sy}");
            }
        }
    }

    #[test]
    fn constant_interiors_preserve_all_box_passes() {
        let (width, height) = (149u32, 91u32);
        let input: Vec<_> = (0..width * height).map(|i| {
            let x = (i % width).clamp(8, 133);
            let y = (i / width).clamp(13, 70);
            let c = if (15..125).contains(&x) && (17..65).contains(&y) { 118 } else { 47 };
            RGBA8::new(c, 9, c / 2, c + 7)
        }).collect();
        for (sx, sy) in [(0., 3.), (5., 0.), (2., 4.)] {
            let mut expected = input.clone();
            let mut actual = input.clone();
            let horizontal = create_box_gauss(sx);
            let vertical = create_box_gauss(sy);
            let full = ImageRefMut::new(width, height, &mut expected);
            let (x, y) = constant_interiors(&full, &horizontal, &vertical).unwrap();
            assert!(!x.is_empty() && !y.is_empty());
            blur_passes(&horizontal, &vertical, full);
            apply(sx.into(), sy.into(), ImageRefMut::new(width, height, &mut actual));
            assert_eq!(actual, expected);
        }
    }
}
