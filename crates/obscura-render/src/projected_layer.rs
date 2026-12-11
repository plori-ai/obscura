use crate::{Matrix4, Rect};
use tiny_skia::{Mask, Pixmap};

pub(super) fn raster_size(extent: [f32; 2], projection: impl FnOnce() -> Rect, outer: f32) -> Option<(f32, [u32; 2])> {
    let size = |density: f32| extent.map(|length| (length * density).ceil().max(1.) as u32);
    let fits = |[w, h]: [u32; 2]| w <= super::MAX_CAPTURE_DIMENSION && h <= super::MAX_CAPTURE_DIMENSION
        && u64::from(w) * u64::from(h) <= super::MAX_CAPTURE_PIXELS;
    if !outer.is_finite() || outer <= 0. || extent.iter().any(|v| !v.is_finite() || *v <= 0.) { return None; }
    let native = size(outer);
    if fits(native) { return Some((outer, native)); }
    let projected = projection();
    let ideal = (projected.width / extent[0]).max(projected.height / extent[1]) * outer;
    let mut density = ideal.min(outer);
    while density > 0. {
        let raster = size(density);
        if fits(raster) { return Some((density, raster)); }
        density *= 0.5;
    }
    None
}

pub(super) fn composite(
    source: &Pixmap, transform: Matrix4, target: Rect, dest: &mut Pixmap, paint: &tiny_skia::PixmapPaint,
    mask: Option<&Mask>, fragment: Option<(&[crate::projection::scene::Line], Matrix4)>, allow_opaque_scale: bool,
) {
    let clipped;
    let mask = if let Some((cuts, matrix)) = fragment {
        let Some(fragment_mask) = fragment_mask(cuts, matrix, dest, mask) else { return; };
        clipped = fragment_mask;
        Some(&clipped)
    } else { mask };
    if let Some(m) = transform.planar_affine() {
        let matrix = tiny_skia::Transform::from_row(m.a,m.b,m.c,m.d,m.e,m.f);
        if allow_opaque_scale && mask.is_none() && paint.blend_mode == tiny_skia::BlendMode::SourceOver
            && paint.quality == tiny_skia::FilterQuality::Nearest && paint.opacity == 1.
            && super::layers::draw_opaque_scale(dest, source, matrix) { return; }
        dest.draw_pixmap(0, 0, source.as_ref(), paint, matrix, mask);
    } else if paint.blend_mode == tiny_skia::BlendMode::SourceOver && paint.opacity == 1. {
        draw_over(source, transform, target, dest, mask);
    } else if let Some((projected,x,y)) = project(source,transform,target) {
        dest.draw_pixmap(x,y,projected.as_ref(),paint,tiny_skia::Transform::identity(),mask);
    }
}

fn fragment_mask(cuts: &[crate::projection::scene::Line], matrix: Matrix4, dest: &Pixmap, inherited: Option<&Mask>) -> Option<Mask> {
    let inverse = matrix.inverse()?;
    let (width,height) = (f64::from(dest.width()),f64::from(dest.height()));
    let mut polygon = vec![[0.,0.],[width,0.],[width,height],[0.,height]];
    for &cut in cuts {
        polygon = crate::projection::scene::clip(&polygon, crate::projection::scene::map_line(cut,inverse));
        if polygon.len() < 3 { return None; }
    }
    let mut path = tiny_skia::PathBuilder::new();
    path.move_to(polygon[0][0] as f32, polygon[0][1] as f32);
    for p in &polygon[1..] { path.line_to(p[0] as f32,p[1] as f32); }
    path.close();
    let path = path.finish()?;
    let mut mask = match inherited {
        Some(mask) => mask.clone(),
        None => Mask::new(dest.width(),dest.height())?,
    };
    if inherited.is_some() {
        mask.intersect_path(&path, tiny_skia::FillRule::Winding, false, tiny_skia::Transform::identity());
    } else {
        mask.fill_path(&path, tiny_skia::FillRule::Winding, false, tiny_skia::Transform::identity());
    }
    Some(mask)
}

struct Strip {
    top: f64,
    bottom: f64,
    left: [f64; 2],
    right: [f64; 2],
}

impl Strip {
    fn slice(&self, top: f64, bottom: f64) -> Self {
        let edge = |[a, b]: [f64; 2]| {
            let slope = (b - a) / (self.bottom - self.top);
            [
                a + (top - self.top) * slope,
                a + (bottom - self.top) * slope,
            ]
        };
        Self {
            top,
            bottom,
            left: edge(self.left),
            right: edge(self.right),
        }
    }

    fn coverage(&self, x: f64) -> f64 {
        let average = |edge: [f64; 2]| {
            let lo = edge[0].min(edge[1]) - x;
            let hi = edge[0].max(edge[1]) - x;
            if lo >= 1. {
                return 1.;
            }
            if hi <= 0. {
                return 0.;
            }
            if hi == lo {
                return lo;
            }
            let a = lo.max(0.);
            let b = hi.min(1.);
            ((b - a) * (a + b) * 0.5 + (hi - 1.).max(0.)) / (hi - lo)
        };
        (average(self.right) - average(self.left)) * (self.bottom - self.top)
    }
}

fn strips(points: &[[f64; 2]]) -> Vec<Strip> {
    let mut levels: Vec<_> = points.iter().map(|p| p[1]).collect();
    levels.sort_by(f64::total_cmp);
    levels.dedup();
    let mut result = Vec::new();
    for band in levels.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let mut left = [f64::INFINITY; 2];
        let mut right = [f64::NEG_INFINITY; 2];
        for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
            if a[1].min(b[1]) > top || a[1].max(b[1]) < bottom {
                continue;
            }
            let slope = (b[0] - a[0]) / (b[1] - a[1]);
            for (i, y) in [top, bottom].into_iter().enumerate() {
                let x = a[0] + (y - a[1]) * slope;
                left[i] = left[i].min(x);
                right[i] = right[i].max(x);
            }
        }
        if left[0].is_finite() {
            result.push(Strip {
                top,
                bottom,
                left,
                right,
            });
        }
    }
    result
}

const FIXED: f64 = 65536.;

struct Span {
    len: usize,
    coord: [i64; 2],
    step: [i64; 2],
}

fn span(start: [f64; 3], delta: [f64; 3], remaining: usize) -> Span {
    let mut len = remaining.min(16);
    let first = [start[0] / start[2] - 0.5, start[1] / start[2] - 0.5];
    let mut step = [0; 2];
    while len > 1 {
        let distance = (len - 1) as f64;
        let dw = delta[2] * distance;
        let w = start[2] + dw;
        if w > 0. {
            let change: [f64; 2] =
                std::array::from_fn(|i| (start[i] + delta[i] * distance) / w - 0.5 - first[i]);
            // The secant error of n/w is bounded by |Δ(n/w) Δw| / (4 min(w)).
            if change[0].abs().max(change[1].abs()) * dw.abs() <= start[2].min(w) / 32. {
                step = change.map(|v| (v * FIXED / distance).round() as i64);
                break;
            }
        }
        len /= 2;
    }
    Span {
        len,
        coord: first.map(|v| (v * FIXED).round() as i64),
        step,
    }
}

struct Sampler<'a> {
    pixels: &'a [[u8; 4]],
    stride: usize,
    max: [i64; 2],
}

impl Sampler<'_> {
    #[inline]
    fn sample(&self, coord: [i64; 2]) -> [u8; 4] {
        let x = coord[0].clamp(0, self.max[0]) as usize;
        let y = coord[1].clamp(0, self.max[1]) as usize;
        let first = (y >> 16) * self.stride + (x >> 16);
        let next = first + usize::from(x < self.max[0] as usize);
        let down = if y < self.max[1] as usize {
            self.stride
        } else {
            0
        };
        let (a, b) = (self.pixels[first], self.pixels[next]);
        let (c, d) = (self.pixels[first + down], self.pixels[next + down]);
        if a == b && a == c && a == d {
            return a;
        }
        let fx = ((x >> 8) & 255) as u16;
        let fy = ((y >> 8) & 255) as u16;
        let left = [a[0], a[1], a[2], a[3], c[0], c[1], c[2], c[3]];
        let right = [b[0], b[1], b[2], b[3], d[0], d[1], d[2], d[3]];
        let horizontal: [u16; 8] = std::array::from_fn(|i| {
            (u16::from(left[i]) * (256 - fx) + u16::from(right[i]) * fx + 128) >> 8
        });
        std::array::from_fn(|i| {
            ((horizontal[i] * (256 - fy) + horizontal[4 + i] * fy + 128) >> 8) as u8
        })
    }
}

struct Projection {
    strips: Vec<Strip>,
    inverse: Matrix4,
    bounds: [i32; 4],
}

impl Projection {
    fn new(source: &Pixmap, transform: Matrix4, target: Rect) -> Option<Self> {
        let rect = Rect {
            x: 0.,
            y: 0.,
            width: source.width() as f32,
            height: source.height() as f32,
        };
        let points: Vec<_> = transform
            .clip_to(rect, Matrix4::IDENTITY, target)
            .into_iter()
            .filter(|p| p[2] > 0.)
            .map(|[x, y, w]| [f64::from(x) / f64::from(w), f64::from(y) / f64::from(w)])
            .collect();
        let strips = strips(&points);
        let top = strips.first()?.top.max(f64::from(target.y)).floor() as i32;
        let bottom = strips
            .last()?
            .bottom
            .min(f64::from(target.y + target.height))
            .ceil() as i32;
        let left = points
            .iter()
            .map(|p| p[0])
            .fold(f64::INFINITY, f64::min)
            .max(f64::from(target.x))
            .floor() as i32;
        let right = points
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max)
            .min(f64::from(target.x + target.width))
            .ceil() as i32;
        (right > left && bottom > top).then_some(Self {
            strips,
            inverse: transform.inverse()?,
            bounds: [left, top, right, bottom],
        })
    }

    fn draw(&self, source: &Pixmap, dest: &mut Pixmap, origin: [i32; 2], mask: Option<&Mask>) {
        let (width, height) = (dest.width() as usize, dest.height() as i32);
        let sampler = Sampler {
            pixels: source.data().as_chunks::<4>().0,
            stride: source.width() as usize,
            max: [source.width(), source.height()].map(|n| i64::from(n - 1) << 16),
        };
        let top = self.bounds[1].max(origin[1]);
        let bottom = self.bounds[3].min(origin[1] + height);
        if top >= bottom {
            return;
        }
        let first = (top - origin[1]) as usize * width;
        let len = (bottom - top) as usize * width;
        let pixels = &mut dest.data_mut().as_chunks_mut::<4>().0[first..first + len];
        let split = (bottom - top) as usize / 2;
        if (bottom - top) as i64 * i64::from(self.bounds[2] - self.bounds[0]) >= 512 * 1024
            && split > 0
            && std::thread::available_parallelism().is_ok_and(|n| n.get() >= 2)
        {
            let (upper, lower) = pixels.split_at_mut(split * width);
            let mid = top + split as i32;
            let ran = std::thread::scope(|scope| {
                let worker = std::thread::Builder::new().spawn_scoped(scope, || {
                    self.draw_rows(&sampler, lower, width, origin, mid, mask)
                });
                self.draw_rows(&sampler, upper, width, origin, top, mask);
                worker.is_ok()
            });
            if !ran {
                self.draw_rows(&sampler, lower, width, origin, mid, mask);
            }
        } else {
            self.draw_rows(&sampler, pixels, width, origin, top, mask);
        }
    }

    fn draw_rows(
        &self,
        src: &Sampler,
        pixels: &mut [[u8; 4]],
        width: usize,
        origin: [i32; 2],
        top: i32,
        mask: Option<&Mask>,
    ) {
        let m = self.inverse.0.map(f64::from);
        let delta = [m[0], m[1], m[3]];
        let [left, _, right, _] = self.bounds;
        let mut parts = Vec::with_capacity(self.strips.len());
        for (row_index, pixels) in pixels.chunks_exact_mut(width).enumerate() {
            let y = top + row_index as i32;
            let y0 = f64::from(y);
            parts.clear();
            let mut outer = [f64::INFINITY, f64::NEG_INFINITY];
            let mut inner = [f64::NEG_INFINITY, f64::INFINITY];
            for s in &self.strips {
                let (a, b) = (s.top.max(y0), s.bottom.min(y0 + 1.));
                if b <= a {
                    continue;
                }
                let part = s.slice(a, b);
                for i in 0..2 {
                    outer[0] = outer[0].min(part.left[i]);
                    outer[1] = outer[1].max(part.right[i]);
                    inner[0] = inner[0].max(part.left[i]);
                    inner[1] = inner[1].min(part.right[i]);
                }
                parts.push(part);
            }
            if parts.is_empty() {
                continue;
            }
            let begin = (outer[0].floor() as i32).max(left).max(origin[0]);
            let end = (outer[1].ceil() as i32)
                .min(right)
                .min(origin[0] + width as i32);
            if end <= begin {
                continue;
            }
            let row = (y - origin[1]) as usize * width;
            let center = y0 + 0.5;
            let offset = [
                m[4] * center + m[12],
                m[5] * center + m[13],
                m[7] * center + m[15],
            ];
            let solid_left = if parts[0].top == y0 && parts.last().unwrap().bottom == y0 + 1. {
                (inner[0].ceil() as i32).clamp(begin, end)
            } else {
                end
            };
            let solid_right = (inner[1].floor() as i32).clamp(solid_left, end);
            for (from, to, edge) in [
                (begin, solid_left, true),
                (solid_left, solid_right, false),
                (solid_right, end, true),
            ] {
                let mut x = from;
                let mut start =
                    std::array::from_fn(|i| offset[i] + delta[i] * (f64::from(x) + 0.5));
                while x < to {
                    if start[2] <= 0. {
                        x += 1;
                        for i in 0..3 {
                            start[i] += delta[i];
                        }
                        continue;
                    }
                    let mut s = span(start, delta, (to - x) as usize);
                    let index = (x - origin[0]) as usize;
                    for (i, dst) in pixels[index..index + s.len].iter_mut().enumerate() {
                        let mut p = src.sample(s.coord);
                        s.coord[0] = s.coord[0].saturating_add(s.step[0]);
                        s.coord[1] = s.coord[1].saturating_add(s.step[1]);
                        let clip = mask.map_or(255, |m| m.data()[row + index + i]);
                        if edge || clip < 255 {
                            let coverage = if edge {
                                let area: f64 = parts
                                    .iter()
                                    .map(|part| part.coverage(f64::from(x) + i as f64))
                                    .sum();
                                (area.clamp(0., 1.) * f64::from(clip)).round() as u16
                            } else {
                                u16::from(clip)
                            };
                            p = p.map(|v| ((u16::from(v) * coverage + 127) / 255) as u8);
                        }
                        if p[3] == 255 || dst[3] == 0 {
                            *dst = p;
                        } else if p[3] != 0 {
                            let inv = u16::from(255 - p[3]);
                            for i in 0..4 {
                                dst[i] = p[i] + ((u16::from(dst[i]) * inv + 127) / 255) as u8;
                            }
                        }
                    }
                    for i in 0..3 {
                        start[i] += delta[i] * s.len as f64;
                    }
                    x += s.len as i32;
                }
            }
        }
    }
}

pub(super) fn draw_over(
    source: &Pixmap,
    transform: Matrix4,
    target: Rect,
    dest: &mut Pixmap,
    mask: Option<&Mask>,
) {
    if let Some(projection) = Projection::new(source, transform, target) {
        projection.draw(source, dest, [0, 0], mask);
        let [left, top, right, bottom] = projection.bounds;
        crate::recording::snapshot(dest, tiny_skia::IntRect::from_ltrb(left, top, right, bottom), true);
    }
}

pub(super) fn project(
    source: &Pixmap,
    transform: Matrix4,
    target: Rect,
) -> Option<(Pixmap, i32, i32)> {
    let projection = Projection::new(source, transform, target)?;
    let [left, top, right, bottom] = projection.bounds;
    let (w, h) = ((right - left) as u32, (bottom - top) as u32);
    if w > super::MAX_CAPTURE_DIMENSION
        || h > super::MAX_CAPTURE_DIMENSION
        || u64::from(w) * u64::from(h) > super::MAX_CAPTURE_PIXELS
    {
        return None;
    }
    let mut output = Pixmap::new(w, h)?;
    projection.draw(source, &mut output, [left, top], None);
    Some((output, left, top))
}

#[cfg(test)]
mod tests {
    use super::{span, FIXED};

    #[test]
    fn bilinear_projection_recomputes_both_axis_phases() {
        let mut source = tiny_skia::Pixmap::new(7, 5).unwrap();
        for (i, pixel) in source.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let alpha = (19 + i * 47) as u8;
            *pixel = [(i * 89) as u8 & alpha, (i * 67) as u8 & alpha, (i * 41) as u8 & alpha, alpha];
        }
        let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
        for (sx, sy, tx, ty) in [(2., 4., 0., 0.), (2., 4., -0.25, -0.5), (4., 2., -1.75, -0.25)] {
            let mut target = tiny_skia::Pixmap::new(12, 9).unwrap();
            let matrix = tiny_skia::Transform::from_row(sx, 0., 0., sy, tx, ty);
            target.draw_pixmap(0, 0, source.as_ref(), &paint, matrix, None);
            for y in 0..target.height() {
                for x in 0..target.width() {
                    let u = (x as f32 + 0.5 - tx) / sx - 0.5;
                    let v = (y as f32 + 0.5 - ty) / sy - 0.5;
                    let fx = u - u.floor();
                    let fy = v - v.floor();
                    let mut expected = [0.; 4];
                    for (dy, wy) in [1. - fy, fy].into_iter().enumerate() {
                        for (dx, wx) in [1. - fx, fx].into_iter().enumerate() {
                            let col = (u.floor() as i32 + dx as i32).clamp(0, 6);
                            let row = (v.floor() as i32 + dy as i32).clamp(0, 4);
                            let pixel = source.data().as_chunks::<4>().0[(row * 7 + col) as usize];
                            for (sum, value) in expected.iter_mut().zip(pixel) {
                                *sum += (wx * wy) * (f32::from(value) * (1. / 255.));
                            }
                        }
                    }
                    let pixel = target.data().as_chunks::<4>().0[(y * target.width() + x) as usize];
                    assert_eq!(pixel, expected.map(|c| (c * 255.).round_ties_even() as u8), "({x},{y}) {matrix:?}");
                }
            }
        }
    }

    #[test]
    fn fixed_point_bilinear_preserves_premultiplication_within_one_level() {
        let pixels = [
            [17, 63, 0, 63],
            [0, 0, 0, 0],
            [237, 33, 134, 255],
            [0, 122, 5, 139],
        ];
        let sampler = super::Sampler {
            pixels: &pixels,
            stride: 2,
            max: [65536; 2],
        };
        for x in 0..256 {
            for y in 0..256 {
                let p = sampler.sample([x << 8, y << 8]);
                let weights = [(256 - x) * (256 - y), x * (256 - y), (256 - x) * y, x * y];
                for c in 0..4 {
                    let sum: i64 = pixels
                        .iter()
                        .zip(weights)
                        .map(|(p, w)| i64::from(p[c]) * w)
                        .sum();
                    assert!(i64::from(p[c]).abs_diff((sum + 32768) / 65536) <= 1);
                    assert!(p[c] <= p[3]);
                }
            }
        }
    }

    #[test]
    fn affine_spans_bound_texture_error_under_perspective() {
        let mut longest = 0;
        let mut shortest = 16;
        for w in [0.0001, 0.01, 0.5, 2., 200.] {
            for dw in [-0.021, -0.0007, 0., 0.0007, 0.021] {
                for u in [-127., 0., 512., 10000.] {
                    let start = [u * w, (u + 71.) * w, w];
                    let delta = [1.3, -0.8, dw];
                    let s = span(start, delta, 16);
                    longest = longest.max(s.len);
                    shortest = shortest.min(s.len);
                    for i in 0..s.len {
                        let w = w + i as f64 * dw;
                        assert!(w > 0.);
                        for axis in 0..2 {
                            let exact = (start[axis] + delta[axis] * i as f64) / w - 0.5;
                            let sampled = (s.coord[axis] + s.step[axis] * i as i64) as f64 / FIXED;
                            assert!((sampled - exact).abs() < 0.008);
                        }
                    }
                }
            }
        }
        assert_eq!((shortest, longest), (1, 16));
    }
}
