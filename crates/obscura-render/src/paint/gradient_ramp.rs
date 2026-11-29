use super::*;
use crate::style::image_values::{ColorRamp, GradientImage};

pub(super) fn paint(
    image: &mut Pixmap,
    g: &GradientImage,
    ramp: &ColorRamp,
    rect: &crate::Rect,
    center: (f32, f32),
    em: f32,
    rem: f32,
    viewport: (f32, f32),
) -> bool {
    let (cx, cy) = center;
    let mut direction = (0., 0.);
    let mut radii = None;
    let mut angle = 0.;
    let basis = match &g.layer {
        crate::BackgroundGradientLayer::Linear { angle, .. } => {
            let degrees = if let Some(corner) = &g.corner {
                let x = if corner.contains("left") {
                    -rect.height
                } else {
                    rect.height
                };
                let y = if corner.contains("top") {
                    rect.width
                } else {
                    -rect.width
                };
                x.atan2(y).to_degrees()
            } else {
                *angle
            };
            direction = match degrees.rem_euclid(360.) {
                0. => (0., -1.),
                90. => (1., 0.),
                180. => (0., 1.),
                270. => (-1., 0.),
                _ => (degrees.to_radians().sin(), -degrees.to_radians().cos()),
            };
            direction.0.abs() * rect.width + direction.1.abs() * rect.height
        }
        crate::BackgroundGradientLayer::Radial { .. } => {
            radii = resolve_radial_gradient_radii(
                rect,
                Point::from_xy(cx, cy),
                g.radial.as_ref(),
                em,
                rem,
                viewport,
            );
            let Some((rx, _)) = radii else {
                return false;
            };
            rx
        }
        crate::BackgroundGradientLayer::Conic { angle: from, .. } => {
            angle = *from;
            360.
        }
    };
    let conic = matches!(g.layer, crate::BackgroundGradientLayer::Conic { .. });
    let length = |v: &str| {
        if conic {
            crate::style::gradient_fraction(v)
        } else {
            crate::style::resolve_contextual_length(
                v,
                em,
                rem,
                viewport.0 * 0.01,
                viewport.1 * 0.01,
                basis,
            )
            .map(|p| p / basis)
        }
    };
    let stops = match &g.layer {
        crate::BackgroundGradientLayer::Linear { stop_positions, .. } => stop_positions,
        _ => &g.positions,
    };
    let mut positions = Vec::with_capacity(stops.len() + ramp.hints.len());
    let mut hints = ramp.hints.iter().peekable();
    for (i, stop) in stops.iter().enumerate() {
        if let Some((_, hint)) = hints.next_if(|(end, _)| *end == i) {
            positions.push(length(hint));
        }
        positions.push(stop.as_deref().and_then(length));
    }
    fixup_stop_positions(&mut positions);
    let last = stops.len() - 1;
    let mut pos = Vec::with_capacity(stops.len());
    let mut weights = vec![1.0; last];
    let mut hints = ramp.hints.iter().peekable();
    let mut positions = positions.into_iter().flatten();
    for i in 0..stops.len() {
        let hint = hints.next_if(|(end, _)| *end == i).and_then(|_| positions.next());
        let Some(stop) = positions.next() else { return false };
        if let Some(hint) = hint {
            let start = pos[i - 1];
            if stop > start {
                let midpoint: f32 = (hint - start) / (stop - start);
                weights[i - 1] = 0.5_f32.ln() / midpoint.ln();
                if midpoint == 1.0 {
                    weights[i - 1] = f32::INFINITY;
                }
            }
        }
        pos.push(stop);
    }
    let curves: Vec<_> = ramp
        .colors
        .windows(2)
        .map(|c| c[0].interpolator(c[1], ramp.space, ramp.hue))
        .collect();
    let pixel_width = rect.width / image.width() as f32;
    let pixel_height = rect.height / image.height() as f32;
    let sample = |x: f32, y: f32| {
        let (x, y) = (x * pixel_width - cx, y * pixel_height - cy);
        let mut t = if conic {
            (x.atan2(-y).to_degrees() - angle).rem_euclid(360.) / 360.
        } else if let Some((rx, ry)) = radii {
            (x / rx).hypot(y / ry)
        } else {
            0.5 + (x * direction.0 + y * direction.1) / basis
        };
        if g.repeating && pos[last] > pos[0] {
            t = (t - pos[0]).rem_euclid(pos[last] - pos[0]) + pos[0];
        }
        let end = pos.partition_point(|&v| v <= t).clamp(1, last);
        let width = pos[end] - pos[end - 1];
        let u = if width > 0. {
            ((t - pos[end - 1]) / width).clamp(0., 1.)
        } else {
            if t >= pos[end] {
                1.
            } else {
                0.
            }
        };
        let exponent = weights[end - 1];
        let u = if u == 0. || u == 1. || exponent == 1. { u } else { u.powf(exponent) };
        premultiplied(curves[end - 1](u).to_rgba8())
    };
    let w = image.width() as usize;
    let data = image.pixels_mut();
    if !conic && radii.is_none() && direction.1 == 0. {
        let (first, rest) = data.split_at_mut(w);
        for (x, p) in first.iter_mut().enumerate() {
            *p = sample(x as f32 + 0.5, 0.5);
        }
        for row in rest.chunks_exact_mut(w) {
            row.copy_from_slice(first);
        }
    } else {
        for (y, row) in data.chunks_exact_mut(w).enumerate() {
            if !conic && radii.is_none() && direction.0 == 0. {
                row.fill(sample(0.5, y as f32 + 0.5));
            } else {
                for (x, p) in row.iter_mut().enumerate() {
                    *p = sample(x as f32 + 0.5, y as f32 + 0.5);
                }
            }
        }
    }
    true
}
