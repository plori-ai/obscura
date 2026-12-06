use super::*;

pub(super) fn overlapping(r: crate::ResolvedBorderRadii, w: f32, h: f32) -> bool {
    r.top_left.0 + r.top_right.0 > w
        || r.bottom_left.0 + r.bottom_right.0 > w
        || r.top_left.1 + r.bottom_left.1 > h
        || r.top_right.1 + r.bottom_right.1 > h
}

pub(super) fn clipped(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: crate::ResolvedBorderRadii,
) -> Option<tiny_skia::Path> {
    let mut points = vec![(0., 0.), (w, 0.), (w, h), (0., h)];
    let mut scratch = Vec::new();
    for (corner, (rx, ry)) in [r.top_right, r.bottom_right, r.bottom_left, r.top_left]
        .into_iter()
        .enumerate()
    {
        if rx <= 0. || ry <= 0. {
            continue;
        }
        let steps = ((rx.max(ry).sqrt() * 3.).ceil() as usize).clamp(4, 256);
        let point = |t: f32| {
            let (sin, cos) = t.sin_cos();
            match corner {
                0 => (w - rx + rx * sin, ry * (1. - cos)),
                1 => (w - rx + rx * cos, h - ry + ry * sin),
                2 => (rx * (1. - sin), h - ry + ry * cos),
                _ => (rx * (1. - cos), ry * (1. - sin)),
            }
        };
        let mut a = point(0.);
        for step in 1..=steps {
            let b = point(std::f32::consts::FRAC_PI_2 * step as f32 / steps as f32);
            let distance = |p: (f32, f32)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
            let mut last = *points.last()?;
            let mut dl = distance(last);
            for &current in &points {
                let dc = distance(current);
                if (dl >= 0.) != (dc >= 0.) {
                    let t = dl / (dl - dc);
                    scratch.push((
                        last.0 + (current.0 - last.0) * t,
                        last.1 + (current.1 - last.1) * t,
                    ));
                }
                if dc >= 0. {
                    scratch.push(current);
                }
                last = current;
                dl = dc;
            }
            points.clear();
            std::mem::swap(&mut points, &mut scratch);
            a = b;
        }
    }
    let mut path = PathBuilder::new();
    let (start, rest) = points.split_first()?;
    path.move_to(x + start.0, y + start.1);
    for (px, py) in rest {
        path.line_to(x + px, y + py);
    }
    path.close();
    path.finish()
}

fn normal(degrees: f32) -> (f32, f32) {
    match degrees {
        0. | 360. => (1., 0.),
        90. => (0., 1.),
        180. => (-1., 0.),
        270. => (0., -1.),
        _ => {
            let (sin, cos) = degrees.to_radians().sin_cos();
            (cos, sin)
        }
    }
}

pub(super) fn arc_point(center: (f32, f32), radius: (f32, f32), angle: f32) -> (f32, f32) {
    let (x, y) = normal(angle);
    (center.0 + x * radius.0, center.1 + y * radius.1)
}

pub(super) fn append_arc(path: &mut PathBuilder, (cx, cy): (f32, f32), (rx, ry): (f32, f32), start: f32, end: f32) {
    let (ax, ay) = normal(start);
    path.line_to(cx + rx * ax, cy + ry * ay);
    let sweep = end - start;
    if sweep == 0. || rx == 0. || ry == 0. { return; }
    let (bx, by) = normal(end);
    const QUARTER_TANGENT: f32 = (4. / 3. * (std::f64::consts::SQRT_2 - 1.)) as f32;
    let tangent = if sweep.abs() == 90. { QUARTER_TANGENT.copysign(sweep) }
        else { 4. / 3. * (sweep.to_radians() * 0.25).tan() };
    path.cubic_to(cx + rx * (ax - tangent * ay), cy + ry * (ay + tangent * ax),
        cx + rx * (bx + tangent * by), cy + ry * (by - tangent * bx),
        cx + rx * bx, cy + ry * by);
}
