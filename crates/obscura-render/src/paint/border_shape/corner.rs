use crate::{Rect, ResolvedBorderRadii, Sides};
use kurbo::{Line, Vec2};
use tiny_skia::{Path, PathBuilder};

pub(super) struct Corners {
    pub rect: Rect,
    pub radii: ResolvedBorderRadii,
    pub exponents: [f32; 4],
    pub border: Sides<f32>,
    pub padding: Sides<f32>,
}

fn adjusted_inset(radius: f64, inset: f64, coverage: f64) -> f64 {
    let outset = -inset;
    if outset <= radius || coverage >= 1. {
        return inset;
    }
    inset * (1. - (1. - radius / outset).powi(3) * (1. - coverage.powi(3)))
}

fn cross_point(p: Vec2, direction: Vec2, q: Vec2, other: Vec2) -> Option<Vec2> {
    Line::new(p.to_point(), (p + direction).to_point())
        .crossing_point(Line::new(q.to_point(), (q + other).to_point()))
        .filter(|point| point.is_finite())
        .map(|point| point.to_vec2())
}

fn corner_points(radius: Vec2, inset: Vec2, coverage: f64, k: f64, mut emit: impl FnMut(Vec2)) {
    if radius.x <= 0. || radius.y <= 0. || k == f64::INFINITY {
        emit(inset);
        return;
    }
    let offset = Vec2::new(
        adjusted_inset(radius.x, inset.x, coverage),
        adjusted_inset(radius.y, inset.y, coverage),
    );
    let delta = (offset.x - offset.y).clamp(-radius.y, radius.x);
    if k <= 0. && (delta == -radius.y || delta == radius.x) {
        emit(inset);
        return;
    }
    let half = crate::style::border_shape::half_corner(k);
    let control =
        (half / (std::f64::consts::SQRT_2 - 1.) - std::f64::consts::FRAC_1_SQRT_2).clamp(0., 1.);
    let start_control = if delta == 0. {
        control
    } else {
        let diagonal = (radius.hypot2() - delta * delta).max(0.).sqrt();
        let bevel = Vec2::new(
            radius.x * delta + radius.y * diagonal,
            radius.x * diagonal - radius.y * delta,
        );
        let weight = radius.y * bevel.y / (radius.y * bevel.y + radius.x * bevel.x);
        if k < 0. {
            weight * 2. * control
        } else {
            1. - (1. - weight) * 2. * (1. - control)
        }
    };
    let end_control = 2. * control - start_control;
    let start_normal =
        Vec2::new((1. - start_control) * radius.y, start_control * radius.x).normalize();
    let end_normal = Vec2::new(end_control * radius.y, (1. - end_control) * radius.x).normalize();
    let origin = inset - offset;
    let mut start = origin + Vec2::new(radius.x, 0.) + start_normal * offset.y;
    let mut end = origin + Vec2::new(0., radius.y) + end_normal * offset.x;
    let start_tangent = Vec2::new(start_normal.y, -start_normal.x);
    let end_tangent = Vec2::new(-end_normal.y, end_normal.x);
    let start_miter = if offset.y < 0. {
        cross_point(start, start_tangent, inset, Vec2::new(1., 0.)).unwrap_or(start)
    } else {
        start
    };
    let end_miter = if offset.x < 0. {
        cross_point(end, end_tangent, inset, Vec2::new(0., 1.)).unwrap_or(end)
    } else {
        end
    };
    emit(start_miter);
    if k >= 0. {
        start = start_miter;
        end = end_miter;
    } else if -offset.x >= radius.y || -offset.y >= radius.x {
        let a = start - start_miter;
        let b = end - end_miter;
        if let Some(p) = cross_point(start_miter, a, end_miter, b) {
            if (p - start_miter).dot(p - start) <= 0. && (p - end_miter).dot(p - end) <= 0. {
                emit(p);
                emit(end_miter);
                return;
            }
        }
    }
    emit(start);
    let center = Vec2::new(start.x, end.y);
    if k == f64::NEG_INFINITY {
        emit(center);
    } else if k != 0. {
        let power = (1. - k.abs()).exp2();
        let tangent = if k > -1. && k < 0. {
            cross_point(start, start_tangent, end, end_tangent)
        } else {
            None
        };
        let steps = ((end - start).hypot().sqrt() * 2.5).ceil().clamp(4., 256.) as u32;
        for i in 1..steps {
            let angle = std::f64::consts::FRAC_PI_2 * f64::from(i) / f64::from(steps);
            let (sin, cos) = angle.sin_cos();
            let point = if let Some(tangent) = tangent {
                tangent + (end - tangent) * (1. - cos) + (start - tangent) * (1. - sin)
            } else {
                let a = sin.powf(power);
                let b = 1. - cos.powf(power);
                let (u, v) = if k < 0. { (b, a) } else { (a, b) };
                Vec2::new(
                    start.x + (end.x - start.x) * u,
                    start.y + (end.y - start.y) * v,
                )
            };
            emit(point);
        }
    }
    emit(end);
    emit(end_miter);
}

fn corner_intersection(incoming: &[Vec2], outgoing: &[Vec2], axis: Vec2) -> Option<(usize, usize, Vec2)> {
    if (*outgoing.first()? - *incoming.last()?).dot(axis) >= 0. { return None; }
    for (i, first) in incoming.windows(2).enumerate() {
        let a = first[0];
        let u = first[1] - a;
        for (j, second) in outgoing.windows(2).enumerate().rev() {
            let b = second[0];
            let v = second[1] - b;
            let cross = u.cross(v);
            if cross.abs() <= f64::EPSILON { continue; }
            let t = (b - a).cross(v) / cross;
            let other_t = (b - a).cross(u) / cross;
            if (0. ..=1.).contains(&t) && (0. ..=1.).contains(&other_t) {
                return Some((i + 1, j + 1, a + u * t));
            }
        }
    }
    None
}

impl Corners {
    pub(super) fn path(&self, inset: Sides<f32>) -> Option<Path> {
        let (l, t) = (f64::from(self.rect.x), f64::from(self.rect.y));
        let (w, h) = (f64::from(self.rect.width), f64::from(self.rect.height));
        let [top, right, bottom, left] = inset.as_array().map(f64::from);
        if w <= left + right || h <= top + bottom {
            return None;
        }
        let r = self.radii;
        let mut points = Vec::new();
        let mut ranges = [0..0, 0..0, 0..0, 0..0];
        for (i, ((rx, ry), a, b)) in [
            (r.top_left, left, top),
            (r.top_right, right, top),
            (r.bottom_right, right, bottom),
            (r.bottom_left, left, bottom),
        ]
        .into_iter()
        .enumerate()
        {
            let (rx, ry) = (f64::from(rx), f64::from(ry));
            let coverage = 2. * (rx / w).min(ry / h);
            let (radius, offset) = if i % 2 == 1 {
                (Vec2::new(rx, ry), Vec2::new(a, b))
            } else {
                (Vec2::new(ry, rx), Vec2::new(b, a))
            };
            let start = points.len();
            corner_points(
                radius,
                offset,
                coverage,
                f64::from(self.exponents[i]),
                |p| {
                    points.push(match i {
                        0 => Vec2::new(p.y, p.x),
                        1 => Vec2::new(w - p.x, p.y),
                        2 => Vec2::new(w - p.y, h - p.x),
                        _ => Vec2::new(p.x, h - p.y),
                    });
                },
            );
            ranges[i] = start..points.len();
        }
        let mut trimmed = false;
        for (i, axis) in [Vec2::new(1., 0.), Vec2::new(0., 1.), Vec2::new(-1., 0.), Vec2::new(0., -1.)].into_iter().enumerate() {
            let j = (i + 1) % 4;
            if let Some((end, start, intersection)) = corner_intersection(
                &points[ranges[i].clone()], &points[ranges[j].clone()], axis,
            ) {
                let end = ranges[i].start + end;
                points[end] = intersection;
                ranges[i].end = end + 1;
                ranges[j].start += start;
                trimmed = true;
            }
        }
        if trimmed {
            let mut index = 0;
            points.retain(|_| {
                let keep = ranges.iter().any(|r| r.contains(&index));
                index += 1;
                keep
            });
        }
        let mut scratch = Vec::new();
        for (normal, limit) in [
            (Vec2::new(1., 0.), left),
            (Vec2::new(-1., 0.), right - w),
            (Vec2::new(0., 1.), top),
            (Vec2::new(0., -1.), bottom - h),
        ] {
            if points.iter().all(|p| p.dot(normal) >= limit) {
                continue;
            }
            let mut last = *points.last()?;
            let mut prior = last.dot(normal) - limit;
            for &p in &points {
                let d = p.dot(normal) - limit;
                if (d >= 0.) != (prior >= 0.) {
                    scratch.push(last + (p - last) * (prior / (prior - d)));
                }
                if d >= 0. {
                    scratch.push(p);
                }
                last = p;
                prior = d;
            }
            points.clear();
            std::mem::swap(&mut points, &mut scratch);
        }
        let (start, rest) = points.split_first()?;
        let mut path = PathBuilder::new();
        path.move_to((l + start.x) as f32, (t + start.y) as f32);
        for p in rest {
            path.line_to((l + p.x) as f32, (t + p.y) as f32);
        }
        path.close();
        path.finish()
    }

    pub(super) fn inset(&self, inner: bool, amount: f32) -> Sides<f32> {
        if inner {
            self.border.map(|v| v + amount)
        } else {
            Sides::all(amount)
        }
    }
}
