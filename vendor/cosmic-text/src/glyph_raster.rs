#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use swash::scale::{image::Content, outline::Outline, Render, Scaler, Source, StrikeWith};
use swash::zeno::{Angle, Command, Mask, PathData, Point, Scratch, Transform, Vector};

use crate::{math::floorf, CacheKey, CacheKeyFlags, SwashImage};

/// Reusable outline and edge storage for grayscale mask cache misses.
#[derive(Default)]
pub struct GlyphRasterizer {
    outline: Outline,
    edges: Vec<Command>,
    scratch: Scratch,
}

impl core::fmt::Debug for GlyphRasterizer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("GlyphRasterizer").finish_non_exhaustive()
    }
}

impl GlyphRasterizer {
    /// The scaler must carry the size, hinting mode and variation coordinates for this glyph.
    pub fn render(&mut self, scaler: &mut Scaler, key: CacheKey) -> Option<SwashImage> {
        self.render_palette(scaler, key, 0)
    }

    pub fn render_palette(&mut self, scaler: &mut Scaler, key: CacheKey, palette: u16) -> Option<SwashImage> {
        if f32::from_bits(key.font_size_bits) <= 0.0 { return None; }
        let offset = Vector::new(key.x_bin.as_float(), key.y_bin.as_float());
        let transform = key
            .flags
            .contains(CacheKeyFlags::FAKE_ITALIC)
            .then(|| Transform::skew(Angle::from_degrees(14.0), Angle::ZERO));
        if scaler.has_color_outlines() || scaler.has_color_bitmaps() {
            if let Some(image) = Render::new(&[
                Source::ColorOutline(palette),
                Source::ColorBitmap(StrikeWith::BestFit),
            ])
            .offset(offset)
            .transform(transform)
            .render(scaler, key.glyph_id)
            {
                return Some(image);
            }
        }
        if !scaler.scale_outline_into(key.glyph_id, &mut self.outline) {
            return None;
        }
        if let Some(transform) = transform {
            self.outline.transform(&transform);
        }
        for p in self.outline.points_mut() {
            *p = Point::new(p.x + offset.x, -p.y - offset.y);
        }
        self.edges.clear();
        let mut current = Point::ZERO;
        for command in self.outline.path().commands() {
            use Command::*;
            current = match command {
                MoveTo(p) => {
                    self.edges.push(MoveTo(snap(p)));
                    p
                }
                LineTo(p) => {
                    self.edges.push(LineTo(snap(p)));
                    p
                }
                QuadTo(b, c) => {
                    flatten([current, b, c], &mut self.edges);
                    c
                }
                CurveTo(b, c, d) => {
                    flatten([current, b, c, d], &mut self.edges);
                    d
                }
                Close => {
                    self.edges.push(Close);
                    current
                }
            };
        }
        let (data, mut placement) = Mask::with_scratch(&self.edges, &mut self.scratch).render();
        placement.top = -placement.top;
        Some(SwashImage {
            source: Source::Outline,
            content: Content::Mask,
            placement,
            data,
        })
    }
}

fn snap(p: Point) -> Point {
    Point::new(p.x, floorf(p.y * 4.0 + 0.5) * 0.25)
}

fn split<const N: usize>(mut points: [Point; N], t: f32) -> ([Point; N], [Point; N]) {
    let mut left = points;
    let mut right = points;
    for level in 1..N {
        for i in 0..N - level {
            points[i] = points[i] + (points[i + 1] - points[i]) * t;
        }
        left[level] = points[0];
        right[N - 1 - level] = points[N - 1 - level];
    }
    (left, right)
}

fn flatten<const N: usize>(mut p: [Point; N], edges: &mut Vec<Command>) {
    if !p.windows(2).all(|v| v[0].y <= v[1].y) && !p.windows(2).all(|v| v[0].y >= v[1].y) {
        let d0 = p[1].y - p[0].y;
        let d1 = p[2].y - p[1].y;
        let mut roots = [d0 / (d0 - d1), 1.0];
        if N == 4 {
            let d2 = p[3].y - p[2].y;
            let a = d0 - 2.0 * d1 + d2;
            let b = d1 - d0;
            if a == 0.0 {
                roots[0] = -0.5 * d0 / b;
            } else {
                let discriminant = b * b - a * d0;
                if discriminant > 0.0 {
                    #[cfg(feature = "std")]
                    let s = discriminant.sqrt();
                    #[cfg(not(feature = "std"))]
                    let s = libm::sqrtf(discriminant);
                    roots = [(-b - s) / a, (-b + s) / a];
                    if roots[0] > roots[1] {
                        roots.swap(0, 1);
                    }
                } else {
                    roots[0] = 1.0;
                }
            }
        }
        let mut previous = 0.0;
        for t in roots {
            if t > previous && t < 1.0 {
                let (left, right) = split(p, (t - previous) / (1.0 - previous));
                monotone(left, edges);
                p = right;
                previous = t;
            }
        }
    }
    monotone(p, edges);
}

fn monotone<const N: usize>(mut p: [Point; N], edges: &mut Vec<Command>) {
    let reverse = p[0].y > p[N - 1].y;
    if reverse {
        p.reverse();
    }
    let [a, b, c] = [p[0], p[1], p[2]];
    let d = p[N - 1];
    let deviation = if N == 3 {
        (b * 2.0 - a - c) * 0.25
    } else {
        let first = (a * 8.0 - b * 15.0 + c * 6.0 + d) * (19.0 / 512.0);
        let last = (a + b * 6.0 - c * 15.0 + d * 8.0) * (19.0 / 512.0);
        Vector::new(
            first.x.abs().max(last.x.abs()),
            first.y.abs().max(last.y.abs()),
        )
    };
    let (dx, dy) = (deviation.x.abs(), deviation.y.abs());
    let eighths = (8.0 * (dx.max(dy) + 0.5 * dx.min(dy)) + 0.5) as u32;
    let exponent = (u32::BITS - eighths.leading_zeros()) / 2 + u32::from(N == 4);
    let steps = 1 << exponent.clamp(1, 6);
    let start = edges.len();
    let mut previous = snap(a);
    let bias = previous.y - a.y;
    let mut snapped = previous;
    if reverse {
        edges.push(Command::LineTo(previous));
    }
    for i in 1..steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let mut point = if N == 3 {
            a * (u * u) + b * (2.0 * u * t) + c * (t * t)
        } else {
            a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t)
        };
        point.y += bias;
        let delta = point - previous;
        let mut next = snap(point);
        next.y = next.y.min(snap(d).y);
        if N == 3 && delta.y >= 2.0 && delta.y * 64.0 > delta.x.abs() {
            next.y = floorf(point.y + 0.5).min(snap(d).y);
            next.x = point.x + (next.y - point.y) * (point.x - snapped.x) / (point.y - snapped.y);
        }
        edges.push(Command::LineTo(next));
        previous = point;
        snapped = next;
    }
    if reverse {
        edges[start..].reverse();
    } else {
        edges.push(Command::LineTo(snap(d)));
    }
}
