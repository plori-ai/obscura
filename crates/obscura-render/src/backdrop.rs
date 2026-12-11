use super::{apply_filter_color, blur, rounded_rect_coverage};
use crate::{Dimension, FilterOperation, Rect, ResolvedBorderRadii};
use tiny_skia::{IntRect, Mask, Pixmap, PixmapPaint, Transform};

fn blur_mirrored_xy(image: &mut Pixmap, sigma: [f32; 2]) {
    if sigma[0] == sigma[1] {
        return blur_mirrored(image, sigma[0]);
    }
    let (width, height) = (image.width() as usize, image.height() as usize);
    blur::mirrored_xy(image.data_mut(), width, height, sigma);
}

fn blur_mirrored(image: &mut Pixmap, sigma: f32) {
    if !sigma.is_finite() || sigma < 0.25 {
        return;
    }
    let (width, height) = (image.width() as usize, image.height() as usize);
    let sigma = sigma.min(4. * width.max(height) as f32);
    let stride = width * 4;
    let data = image.data_mut();
    if data[stride..] == data[..data.len() - stride] {
        blur::mirrored(&mut data[..stride], width, 1, sigma);
        let (first, rest) = data.split_at_mut(stride);
        for row in rest.chunks_exact_mut(stride) {
            row.copy_from_slice(first);
        }
        return;
    }
    let factor = if sigma >= 10. {
        4
    } else if sigma >= 5. {
        2
    } else {
        1
    };
    if factor == 1 || width.min(height) < 16 * factor {
        blur::mirrored(data, width, height, sigma);
        return;
    }
    let (w, h) = (width.div_ceil(factor), height.div_ceil(factor));
    let mut reduced = vec![0; w * h * 4];
    if factor == 2 {
        downsample::<2>(data, width, &mut reduced, w);
    } else {
        downsample::<4>(data, width, &mut reduced, w);
    }
    blur::mirrored(&mut reduced, w, h, sigma / factor as f32);
    let position = |i: usize, size: usize| {
        let fixed = ((2 * i + 1) * (128 / factor))
            .saturating_sub(128)
            .min((size - 1) * 256);
        (fixed >> 8, (fixed & 255) as u16)
    };
    let mut cache = [vec![0u8; stride], vec![0u8; stride]];
    let mut indices = [usize::MAX; 2];
    for (y, row) in data.chunks_exact_mut(stride).enumerate() {
        let (a, frac) = position(y, h);
        let b = (a + 1).min(h - 1);
        for k in [a, b] {
            if indices[k % 2] == k {
                continue;
            }
            let src = reduced[k * w * 4..(k + 1) * w * 4].as_chunks::<4>().0;
            let dest = cache[k % 2].as_chunks_mut::<4>().0;
            if factor == 2 {
                expand_row::<2>(src, dest);
            } else {
                expand_row::<4>(src, dest);
            }
            indices[k % 2] = k;
        }
        for ((dst, &l), &r) in row.iter_mut().zip(&cache[a % 2]).zip(&cache[b % 2]) {
            *dst = ((u16::from(l) * (256 - frac) + u16::from(r) * frac + 128) >> 8) as u8;
        }
    }
}

fn expand_row<const N: usize>(source: &[[u8; 4]], dest: &mut [[u8; 4]]) {
    let (first, rest) = dest.split_at_mut(N / 2);
    first.fill(source[0]);
    let mut written = 0;
    for (pair, group) in source.windows(2).zip(rest.chunks_mut(N)) {
        for (i, pixel) in group.iter_mut().enumerate() {
            let right = ((2 * i + 1) * (128 / N)) as u16;
            *pixel = std::array::from_fn(|c| {
                ((u16::from(pair[0][c]) * (256 - right) + u16::from(pair[1][c]) * right + 128) >> 8)
                    as u8
            });
        }
        written += group.len();
    }
    rest[written..].fill(source[source.len() - 1]);
}

fn downsample<const N: usize>(input: &[u8], width: usize, output: &mut [u8], reduced_width: usize) {
    let mut sums = vec![[0u16; 4]; reduced_width];
    for (rows, dest) in input
        .chunks(width * 4 * N)
        .zip(output.chunks_mut(reduced_width * 4))
    {
        sums.fill([0; 4]);
        for row in rows.chunks_exact(width * 4) {
            let mut blocks = row.as_chunks::<4>().0.chunks_exact(N);
            for (sum, block) in sums.iter_mut().zip(&mut blocks) {
                for pixel in block {
                    for c in 0..4 {
                        sum[c] += u16::from(pixel[c]);
                    }
                }
            }
            for pixel in blocks.remainder() {
                for c in 0..4 {
                    sums[reduced_width - 1][c] += u16::from(pixel[c]);
                }
            }
        }
        let height = rows.len() / (width * 4);
        for (x, (sum, pixel)) in sums.iter().zip(dest.as_chunks_mut::<4>().0).enumerate() {
            if height == N && x < width / N {
                *pixel = sum.map(|v| ((usize::from(v) + N * N / 2) / (N * N)) as u8);
            } else {
                let count = height * N.min(width - x * N);
                *pixel = sum.map(|v| ((usize::from(v) + count / 2) / count) as u8);
            }
        }
    }
}

fn shadow_mirrored(image: &mut Pixmap, dx: f32, dy: f32, sigma: [f32; 2], color: [u8; 4]) {
    if color[3] == 0 {
        return;
    }
    let mut shadow = image.clone();
    let palette: [_; 256] = std::array::from_fn(|alpha| {
        let a = ((alpha as u16 * u16::from(color[3]) + 127) / 255) as u8;
        tiny_skia::ColorU8::from_rgba(color[0], color[1], color[2], a).premultiply()
    });
    for pixel in shadow.pixels_mut() {
        *pixel = palette[usize::from(pixel.alpha())];
    }
    blur_mirrored_xy(&mut shadow, sigma);
    let paint = tiny_skia::Paint {
        shader: tiny_skia::Pattern::new(
            shadow.as_ref(),
            tiny_skia::SpreadMode::Reflect,
            tiny_skia::FilterQuality::Bilinear,
            1.,
            Transform::from_translate(dx, dy),
        ),
        blend_mode: tiny_skia::BlendMode::DestinationOver,
        ..Default::default()
    };
    if let Some(bounds) =
        tiny_skia::Rect::from_xywh(0., 0., image.width() as f32, image.height() as f32)
    {
        image.fill_rect(bounds, &paint, Transform::identity(), None);
    }
}

pub(super) fn clip_covers_surface(
    clip: &crate::dom::OverflowClip,
    viewport: (f32, f32),
    surface: &Pixmap,
    scale: f32,
) -> bool {
    let r = super::raster_rect(clip.viewport_rect(viewport), scale);
    clip.rounded_chain().is_none()
        && r.x <= 0.
        && r.y <= 0.
        && r.x + r.width >= surface.width() as f32
        && r.y + r.height >= surface.height() as f32
}

pub(super) fn mapped(
    source: &Pixmap,
    inherited: Option<&Pixmap>,
    width: u32,
    height: u32,
    transform: crate::Matrix4,
) -> Option<Pixmap> {
    let mut result = Pixmap::new(width, height)?;
    for source in inherited.into_iter().chain(std::iter::once(source)) {
        if let Some(m) = transform.planar_affine() {
            // Past the surface edge the backdrop is mirrored, the edge mode of the backdrop blur.
            let paint = tiny_skia::Paint {
                shader: tiny_skia::Pattern::new(
                    source.as_ref(),
                    tiny_skia::SpreadMode::Reflect,
                    tiny_skia::FilterQuality::Bilinear,
                    1.0,
                    Transform::from_row(m.a, m.b, m.c, m.d, m.e, m.f),
                ),
                ..Default::default()
            };
            result.fill_rect(tiny_skia::Rect::from_xywh(0., 0., width as f32, height as f32)?, &paint, Transform::identity(), None);
        } else {
            let target = Rect {
                x: 0.,
                y: 0.,
                width: width as f32,
                height: height as f32,
            };
            super::projected_layer::draw_over(source, transform, target, &mut result, None);
        }
    }
    Some(result)
}

pub(super) fn paint(
    source: &Pixmap,
    inherited: Option<&Pixmap>,
    group: &mut Pixmap,
    group_origin: (i32, i32),
    rect: Rect,
    radii: ResolvedBorderRadii,
    contours: Option<(&super::border_shape::Contours, f32)>,
    operations: &super::svg_filter::Pipeline,
    length: impl Fn(Dimension) -> f32,
    color: [u8; 4],
    clip: Option<&Mask>,
) {
    let left = rect.x.floor().max(0.) as i32;
    let top = rect.y.floor().max(0.) as i32;
    let right = (rect.x + rect.width).ceil().min(source.width() as f32) as i32;
    let bottom = (rect.y + rect.height).ceil().min(source.height() as f32) as i32;
    if right <= left || bottom <= top {
        return;
    }
    let Some(crop) = IntRect::from_ltrb(left, top, right, bottom) else {
        return;
    };
    let fits_group = group_origin == (left, top)
        && crop.width() == group.width()
        && crop.height() == group.height();
    let mut cropped = if fits_group {
        None
    } else {
        Pixmap::new(crop.width(), crop.height())
    };
    let image = if fits_group {
        &mut *group
    } else if let Some(p) = cropped.as_mut() {
        p
    } else {
        return;
    };
    let base = inherited.unwrap_or(source);
    let stride = base.width() as usize * 4;
    let row_bytes = crop.width() as usize * 4;
    for (y, dst) in image.data_mut().chunks_exact_mut(row_bytes).enumerate() {
        let offset = (top as usize + y) * stride + left as usize * 4;
        dst.copy_from_slice(&base.data()[offset..offset + row_bytes]);
    }
    if inherited.is_some() {
        image.draw_pixmap(
            -left,
            -top,
            source.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    for pass in operations.passes() {
        let operation = match pass {
            super::svg_filter::Pass::Css(op) => op.clone(),
            super::svg_filter::Pass::Color(kernel) => { kernel.apply(image); continue; }
            super::svg_filter::Pass::Blur(sigma) => {
                blur_mirrored_xy(image, sigma.map(|s| length(Dimension::Px(s))));
                continue;
            }
            super::svg_filter::Pass::Shadow { offset, sigma, color } => {
                shadow_mirrored(image, length(Dimension::Px(offset[0])), length(Dimension::Px(offset[1])),
                    sigma.map(|s| length(Dimension::Px(s))), color);
                continue;
            }
        };
        match operation {
            FilterOperation::Blur(radius) => blur_mirrored(image, length(radius)),
            FilterOperation::DropShadow(shadow) => shadow_mirrored(
                image,
                length(shadow.offset_x),
                length(shadow.offset_y),
                [length(shadow.blur); 2],
                shadow.color.map(crate::color::CssColor::to_rgba8).unwrap_or(color),
            ),
            color => apply_filter_color(image, color),
        }
    }
    let local = Rect {
        x: rect.x - left as f32,
        y: rect.y - top as f32,
        ..rect
    };
    if let Some((shape, scale)) = contours {
        if let Some(mask) = shape.backdrop_mask(image.width(), image.height(), (local.x, local.y), scale) {
            image.apply_mask(&mask);
        }
    } else if !radii.is_zero()
        || local.x != 0.
        || local.y != 0.
        || rect.width != image.width() as f32
        || rect.height != image.height() as f32
    {
        if let Some(mask) = rounded_rect_coverage(image.width(), image.height(), local, radii) {
            image.apply_mask(&mask);
        }
    }
    if let Some(mask) = clip {
        for (y, row) in image
            .data_mut()
            .chunks_exact_mut(crop.width() as usize * 4)
            .enumerate()
        {
            let (start, coverage) = mask.coverage_row(top + y as i32);
            for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
                let coverage = coverage.get((left as usize + x).wrapping_sub(start)).copied().unwrap_or(0);
                for v in pixel {
                    *v = ((u16::from(*v) * u16::from(coverage) + 127) / 255) as u8;
                }
            }
        }
    }
    let Some(image) = cropped else { return };
    group.draw_pixmap(
        left - group_origin.0,
        top - group_origin.1,
        image.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::{blur, blur_mirrored, Pixmap};

    #[test]
    fn moving_samples_stay_close_to_full_resolution_backdrop_blur() {
        let (width, height) = (139, 97);
        for sigma in [5., 10., 30.] {
            for shift in [0, 1, 2, 3, 11] {
                let mut image = Pixmap::new(width, height).unwrap();
                for (i, p) in image
                    .data_mut()
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .enumerate()
                {
                    let x = i % width as usize + shift;
                    let y = i / width as usize;
                    *p = if (x + 2 * y) % 37 < 11 {
                        [0, 32, 128, 128]
                    } else if x > y + 23 {
                        [255, 201, 0, 255]
                    } else {
                        [0; 4]
                    };
                }
                let mut reference = image.clone();
                blur::mirrored(reference.data_mut(), width as usize, height as usize, sigma);
                blur_mirrored(&mut image, sigma);
                let changed = image
                    .data()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(reference.data().as_chunks::<4>().0)
                    .filter(|(a, b)| a.iter().zip(b.iter()).any(|(&x, &y)| x.abs_diff(y) > 12))
                    .count();
                assert!(
                    changed * 100 <= (width * height) as usize,
                    "sigma {sigma}, shift {shift}, {changed} pixels"
                );
            }
        }
    }
}
