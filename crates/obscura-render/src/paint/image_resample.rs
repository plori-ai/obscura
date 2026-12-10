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
pub(crate) fn mip_size(size: u32, level: u32) -> u32 {
    ((u64::from(size) + (1u64 << level) - 1) >> level).max(1) as u32
}

pub(crate) fn mip_level_for_size(width: u32, height: u32, target_width: u32, target_height: u32) -> u32 {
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

#[cfg(feature = "skia")]
pub(in crate::paint) mod decoded {
    use std::{collections::VecDeque, sync::Arc};

    use skia_safe as sk;
    use tiny_skia::{Mask, Pixmap, Transform};

    use super::{mip_level_for_size, mip_size};
    use crate::Rect;

    const MAX_BYTES: usize = 32 * 1024 * 1024;
    const MAX_ENTRIES: usize = 64;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) struct Key {
        pub(in crate::paint) generation: u64,
        pub(in crate::paint) ignore_orientation: bool,
        pub(in crate::paint) mip: Option<Mip>,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) struct Mip {
        bounds: [u32; 4],
        level: u32,
    }

    #[derive(Default)]
    pub(crate) struct Cache {
        images: VecDeque<(Key, Arc<Pixmap>)>,
        bytes: usize,
    }

    impl Cache {
        #[cfg(test)]
        pub(in crate::paint) fn len(&self) -> usize {
            self.images.len()
        }

        pub(in crate::paint) fn get(&mut self, key: Key) -> Option<Arc<Pixmap>> {
            let index = self.images.iter().position(|(cached, _)| *cached == key)?;
            let entry = self.images.remove(index)?;
            let pixels = Arc::clone(&entry.1);
            self.images.push_back(entry);
            Some(pixels)
        }

        pub(in crate::paint) fn insert(&mut self, key: Key, pixels: &Arc<Pixmap>) {
            let size = pixels.data().len();
            if size > MAX_BYTES {
                return;
            }
            while self.images.len() >= MAX_ENTRIES || self.bytes + size > MAX_BYTES {
                let Some((_, evicted)) = self.images.pop_front() else { return };
                self.bytes -= evicted.data().len();
            }
            self.bytes += size;
            self.images.push_back((key, Arc::clone(pixels)));
        }

        pub(in crate::paint) fn remove(&mut self, generation: u64) {
            self.images.retain(|(key, pixels)| {
                if key.generation == generation {
                    self.bytes -= pixels.data().len();
                    return false;
                }
                true
            });
        }

        pub(in crate::paint) fn mip(&mut self, key: Option<Key>, source: &Arc<Pixmap>, rect: &mut Rect,
                          scale: (f32, f32)) -> Option<Arc<Pixmap>> {
            let left = rect.x.floor().max(0.) as u32;
            let top = rect.y.floor().max(0.) as u32;
            let right = (rect.x + rect.width).ceil().min(source.width() as f32) as u32;
            let bottom = (rect.y + rect.height).ceil().min(source.height() as f32) as u32;
            let width = right.checked_sub(left)?;
            let height = bottom.checked_sub(top)?;
            if width == 0 || height == 0 {
                return None;
            }
            let target = ((width as f32 * scale.0).round() as u32, (height as f32 * scale.1).round() as u32);
            if target.0 == 0 || target.1 == 0 {
                return None;
            }
            let level = mip_level_for_size(width, height, target.0, target.1);
            if level == 0 {
                return None;
            }
            let key = key.map(|key| Key { mip: Some(Mip { bounds: [left, top, right, bottom], level }), ..key });
            let mip = match key.and_then(|key| self.get(key)) {
                Some(mip) => mip,
                None => {
                    let image = image(source)?;
                    let src = image.peek_pixels()?;
                    let subset = src.extract_subset(sk::IRect::new(left as i32, top as i32, right as i32, bottom as i32))?;
                    let mut mip = Pixmap::new(mip_size(width, level), mip_size(height, level))?;
                    let dst_info = info(mip.width(), mip.height(), sk::ColorType::RGBA8888)?;
                    let mut dst = sk::Pixmap::new(&dst_info, mip.data_mut(), dst_info.min_row_bytes())?;
                    let sampling = sk::SamplingOptions::new(sk::FilterMode::Linear, sk::MipmapMode::Nearest);
                    subset.scale_pixels(&mut dst, sampling).then_some(())?;
                    let mip = Arc::new(mip);
                    if let Some(key) = key {
                        self.insert(key, &mip);
                    }
                    mip
                }
            };
            let (sx, sy) = (mip.width() as f32 / width as f32, mip.height() as f32 / height as f32);
            *rect = Rect { x: (rect.x - left as f32) * sx, y: (rect.y - top as f32) * sy,
                width: rect.width * sx, height: rect.height * sy };
            Some(mip)
        }
    }

    fn info(width: u32, height: u32, color: sk::ColorType) -> Option<sk::ImageInfo> {
        Some(sk::ImageInfo::new((width.try_into().ok()?, height.try_into().ok()?), color, sk::AlphaType::Premul, None))
    }

    fn rect(rect: Rect) -> sk::Rect {
        sk::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height)
    }

    fn image(pixels: &Arc<Pixmap>) -> Option<sk::Image> {
        struct Pixels(Arc<Pixmap>);
        impl AsRef<[u8]> for Pixels {
            fn as_ref(&self) -> &[u8] { self.0.data() }
        }
        let image_info = info(pixels.width(), pixels.height(), sk::ColorType::RGBA8888)?;
        sk::images::raster_from_data(&image_info, sk::Data::new_with_owner(Pixels(Arc::clone(pixels))),
            image_info.min_row_bytes())
    }

    fn matrix(transform: Transform) -> sk::Matrix {
        sk::Matrix::new_all(transform.sx, transform.kx, transform.tx,
            transform.ky, transform.sy, transform.ty, 0., 0., 1.)
    }

    fn clip_mask(canvas: &sk::Canvas, mask: &Mask, filter: sk::FilterMode) -> Option<()> {
        let info = info(mask.width(), mask.height(), sk::ColorType::Alpha8)?;
        let mask = sk::images::raster_from_data(&info, sk::Data::new_copy(mask.data()), info.min_row_bytes())?;
        let shader = mask.to_shader((sk::TileMode::Decal, sk::TileMode::Decal), filter, None)?;
        canvas.clip_shader(shader, None);
        Some(())
    }

    pub(in crate::paint) fn draw(dest: &mut Pixmap, pixels: &Arc<Pixmap>, source: Rect, bounds: Rect,
                                 transform: Transform, clip: Rect, mask: Option<&Mask>,
                                 projection: Option<(Transform, Option<&Mask>)>, nearest: bool) -> Option<()> {
        let image = image(pixels)?;
        let target_info = info(dest.width(), dest.height(), sk::ColorType::RGBA8888)?;
        let mut surface = sk::surfaces::wrap_pixels(&target_info, dest.data_mut(), target_info.min_row_bytes(), None)?;
        let canvas = surface.canvas();
        if let Some((projection, outer)) = projection {
            if let Some(outer) = outer {
                clip_mask(canvas, outer, sk::FilterMode::Nearest)?;
            }
            canvas.concat(&matrix(projection));
        }
        if let Some(mask) = mask {
            let filter = if projection.is_some() { sk::FilterMode::Linear } else { sk::FilterMode::Nearest };
            clip_mask(canvas, mask, filter)?;
        }
        canvas.concat(&matrix(transform));
        if bounds.intersect(&clip) != Some(bounds) {
            canvas.clip_rect(rect(clip), None, false);
        }
        let mut paint = sk::Paint::default();
        paint.set_anti_alias(true);
        let sampling = if nearest { sk::FilterMode::Nearest } else { sk::FilterMode::Linear };
        canvas.draw_image_rect_with_sampling_options(&image,
            Some((&rect(source), sk::canvas::SrcRectConstraint::Strict)), rect(bounds), sampling, &paint);
        Some(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn key(generation: u64) -> Key {
            Key { generation, ignore_orientation: false, mip: None }
        }

        #[test]
        fn decoded_cache_bounds_large_sources_independently_of_draw_size() {
            let mut cache = Cache::default();
            let pixels = Arc::new(Pixmap::new(1024, 1024).unwrap());
            for generation in 1..=8 {
                cache.insert(key(generation), &pixels);
            }
            assert_eq!(cache.bytes, 32 * 1024 * 1024);
            assert!(Arc::ptr_eq(&cache.get(key(1)).unwrap(), &pixels));
            cache.insert(key(9), &pixels);
            assert_eq!(cache.bytes, 32 * 1024 * 1024);
            assert!(cache.get(key(2)).is_none());
            cache.remove(9);
            assert!(cache.get(key(9)).is_none());
            assert_eq!(cache.bytes, 28 * 1024 * 1024);
        }

        #[test]
        fn cropped_mips_follow_the_resource_generation_and_device_scale() {
            let mut cache = Cache::default();
            let mut source = Pixmap::new(17, 13).unwrap();
            source.fill(tiny_skia::Color::WHITE);
            let source = Arc::new(source);
            let crop = Rect { x: 1.25, y: 1.5, width: 13., height: 9. };
            let mut sample = crop;
            assert!(cache.mip(Some(key(1)), &source, &mut sample, (0.6, 0.5)).is_none());
            let mip = cache.mip(Some(key(1)), &source, &mut sample, (0.48, 0.5)).unwrap();
            assert_eq!((mip.width(), mip.height()), (7, 5));
            assert_eq!(sample, Rect { x: 0.125, y: 0.25, width: 6.5, height: 4.5 });
            assert!(mip.data().iter().all(|&value| value == 255));
            sample = crop;
            let hit = cache.mip(Some(key(1)), &source, &mut sample, (0.48, 0.5)).unwrap();
            assert!(Arc::ptr_eq(&hit, &mip));

            cache.remove(1);
            let black = Arc::new(Pixmap::new(17, 13).unwrap());
            sample = crop;
            let replacement = cache.mip(Some(key(2)), &black, &mut sample, (0.48, 0.5)).unwrap();
            assert!(replacement.data().iter().all(|&value| value == 0));
            assert_eq!(cache.bytes, 7 * 5 * 4);
        }
    }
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
