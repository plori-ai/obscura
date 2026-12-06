//! Dashed and dotted borders as Blink's `BoxBorderPainter` and `StyledStrokeData` paint them.

use tiny_skia::{Color, FillRule, LineCap, Mask, Paint, PathBuilder, Pixmap, Stroke, StrokeDash};

use super::{raster_transform, rounded_rect_path_radii, Side};

struct DashPattern {
    intervals: [f32; 2],
    round_cap: bool,
}

/// `StyledStrokeData::SelectBestDashGap`.
fn best_gap(length: f32, dash: f32, gap: f32, closed: bool) -> f32 {
    let available = if closed { length } else { length + gap };
    let fewer = (available / (dash + gap)).floor();
    let more = fewer + 1.;
    let gaps = |dashes: f32| if closed { dashes } else { dashes - 1. };
    let fewer_gap = (length - fewer * dash) / gaps(fewer);
    let more_gap = (length - more * dash) / gaps(more);
    if more_gap <= 0. || (fewer_gap - gap).abs() < (more_gap - gap).abs() { fewer_gap } else { more_gap }
}

/// `DashEffectFromStrokeStyle`; `None` draws a continuous line.
fn dash_pattern(dotted: bool, thickness: f32, length: f32, closed: bool) -> Option<DashPattern> {
    if !dotted || thickness <= 3. {
        let (dash, gap) = match (dotted, thickness >= 3.) {
            (true, _) => (thickness, thickness),
            (false, true) => (thickness * 2., thickness),
            (false, false) => (thickness * 3., thickness * 2.),
        };
        if length <= dash * 2. {
            return None;
        }
        let pair = 2. * dash + gap + if closed { gap } else { 0. };
        if length <= pair {
            let scale = length / pair;
            return Some(DashPattern { intervals: [dash * scale, gap * scale], round_cap: false });
        }
        let gap = if dotted { gap } else { best_gap(length, dash, gap, closed) };
        return Some(DashPattern { intervals: [dash, gap], round_cap: false });
    }
    let per_dot = thickness * 2.;
    if length < per_dot {
        return Some(DashPattern { intervals: [0., per_dot], round_cap: true });
    }
    // Blink's epsilon keeps the last dot from being dropped by rounding along the line.
    let gap = best_gap(length, thickness, thickness, closed);
    Some(DashPattern { intervals: [0., gap + thickness - 0.01], round_cap: true })
}

fn ink(color: [u8; 4]) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(color[0], color[1], color[2], color[3]));
    paint.anti_alias = true;
    paint
}

fn stroke(width: f32, pattern: Option<&DashPattern>) -> Stroke {
    let mut stroke = Stroke { width, ..Default::default() };
    if let Some(pattern) = pattern {
        stroke.dash = StrokeDash::new(pattern.intervals.to_vec(), 0.);
        if pattern.round_cap {
            stroke.line_cap = LineCap::Round;
        }
    }
    stroke
}

/// Starts where Blink's `PathBuilder::AddRoundedRect` starts a rounded rectangle (Skia start index 0).
fn centre_line(rect: &crate::Rect, radii: crate::ResolvedBorderRadii) -> (Option<tiny_skia::Path>, f32) {
    let (l, t, r, b) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
    let corners = [
        ((r - radii.top_right.0, t + radii.top_right.1), radii.top_right, 270.),
        ((r - radii.bottom_right.0, b - radii.bottom_right.1), radii.bottom_right, 0.),
        ((l + radii.bottom_left.0, b - radii.bottom_left.1), radii.bottom_left, 90.),
        ((l + radii.top_left.0, t + radii.top_left.1), radii.top_left, 180.),
    ];
    let start = (l + radii.top_left.0, t);
    let mut path = PathBuilder::new();
    path.move_to(start.0, start.1);
    let mut length = 0.;
    let mut previous = start;
    for (center, radius, angle) in corners {
        let entry = super::rounded_box::arc_point(center, radius, angle);
        length += ((entry.0 - previous.0).powi(2) + (entry.1 - previous.1).powi(2)).sqrt();
        super::rounded_box::append_arc(&mut path, center, radius, angle, angle + 90.);
        length += quarter_ellipse_length(radius);
        previous = super::rounded_box::arc_point(center, radius, angle + 90.);
    }
    path.close();
    (path.finish(), length)
}

fn quarter_ellipse_length((rx, ry): (f32, f32)) -> f32 {
    const STEPS: usize = 64;
    let point = |i: usize| {
        let angle = std::f32::consts::FRAC_PI_2 * i as f32 / STEPS as f32;
        (rx * angle.cos(), ry * angle.sin())
    };
    (0..STEPS).map(|i| {
        let (a, b) = (point(i), point(i + 1));
        ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
    }).sum()
}

/// `outer` is the pixel-snapped border box.
pub(super) fn paint(
    pixmap: &mut Pixmap,
    outer: &crate::Rect,
    widths: crate::Sides<f32>,
    styles: crate::Sides<crate::BorderStyle>,
    colors: crate::Sides<[u8; 4]>,
    radii: crate::ResolvedBorderRadii,
    mask: Option<&Mask>,
    raster_scale: f32,
) {
    let sides = [Side::Top, Side::Right, Side::Bottom, Side::Left];
    let get = |side: Side| match side {
        Side::Top => (widths.top, styles.top, colors.top),
        Side::Right => (widths.right, styles.right, colors.right),
        Side::Bottom => (widths.bottom, styles.bottom, colors.bottom),
        Side::Left => (widths.left, styles.left, colors.left),
    };
    let patterned = |side: Side| {
        let (width, style, _) = get(side);
        width > 0. && matches!(style, crate::BorderStyle::Dashed | crate::BorderStyle::Dotted)
    };
    let inner_radii = radii.inset(widths);
    let rounded = !radii.is_zero();
    let ring = rounded.then(|| ring_mask(pixmap, outer, widths, radii, mask, raster_scale)).flatten();
    let clip = ring.as_ref().or(mask);
    let curved = |side: Side| rounded && {
        let corners = match side {
            Side::Top => [inner_radii.top_left, inner_radii.top_right],
            Side::Right => [inner_radii.top_right, inner_radii.bottom_right],
            Side::Bottom => [inner_radii.bottom_right, inner_radii.bottom_left],
            Side::Left => [inner_radii.bottom_left, inner_radii.top_left],
        };
        corners.iter().any(|&(x, y)| x > 0. || y > 0.)
    };
    let adjacent = |side: Side| match side {
        Side::Top | Side::Bottom => [Side::Left, Side::Right],
        Side::Left | Side::Right => [Side::Top, Side::Bottom],
    };
    let curved_sides: Vec<Side> = sides.into_iter().filter(|&side| patterned(side) && curved(side)).collect();
    let uniform = curved_sides.windows(2).all(|pair| get(pair[0]) == get(pair[1]));
    if !curved_sides.is_empty() {
        let centre_insets = widths.map(|width| width / 2.);
        let (path, length) = centre_line(&super::inset_rect(outer, centre_insets), radii.inset(centre_insets));
        if let Some(path) = path {
            let groups: Vec<Vec<Side>> = if uniform { vec![curved_sides.clone()] } else { curved_sides.iter().map(|&side| vec![side]).collect() };
            for group in groups {
                let (width, style, color) = get(group[0]);
                let dotted = style == crate::BorderStyle::Dotted;
                let thickest = group.iter().flat_map(|&side| std::iter::once(side).chain(adjacent(side)))
                    .map(|side| get(side).0).fold(0., f32::max);
                let pattern = dash_pattern(dotted, width, length.trunc(), true);
                // Blink doubles the clipped stroke (and adds 10 %) so the ring clip, not the stroke edge, bounds it.
                let thickness = if dotted && width > 3. { width } else { thickest * 2.2 };
                let side_clip = (!uniform).then(|| side_mask(pixmap, outer, widths, radii, group[0], clip, raster_scale)).flatten();
                pixmap.stroke_path(&path, &ink(color), &stroke(thickness, pattern.as_ref()), raster_transform(raster_scale),
                    side_clip.as_ref().or(clip));
            }
        }
    }
    for side in sides.into_iter().filter(|&side| patterned(side) && !curved(side)) {
        let (width, style, color) = get(side);
        // A side that fills its band is painted later and overdraws the corner, so no miter is needed.
        let needs_miter = adjacent(side).into_iter().any(|other| {
            let (other_width, other_style, other_color) = get(other);
            let fills = !matches!(other_style, crate::BorderStyle::Dashed | crate::BorderStyle::Dotted | crate::BorderStyle::Double);
            other_width > 0. && !fills && (other_color != color || other_style != style)
        });
        let side_clip = needs_miter.then(|| side_mask(pixmap, outer, widths, crate::ResolvedBorderRadii::default(), side, clip, raster_scale)).flatten();
        straight_side(pixmap, outer, side, width, style == crate::BorderStyle::Dotted, color, side_clip.as_ref().or(clip), raster_scale);
    }
}

fn ring_mask(pixmap: &Pixmap, outer: &crate::Rect, widths: crate::Sides<f32>, radii: crate::ResolvedBorderRadii,
    mask: Option<&Mask>, raster_scale: f32) -> Option<Mask> {
    let outer_path = rounded_rect_path_radii(outer.x, outer.y, outer.width, outer.height, radii)?;
    let inner = super::inset_rect(outer, widths);
    let mut ring = PathBuilder::new();
    ring.push_path(&outer_path);
    if let Some(inner_path) = rounded_rect_path_radii(inner.x, inner.y, inner.width, inner.height, radii.inset(widths)) {
        ring.push_path(&inner_path);
    }
    let path = ring.finish()?;
    let mut result = match mask { Some(mask) => mask.clone(), None => Mask::new(pixmap.width(), pixmap.height())? };
    if mask.is_some() {
        result.intersect_path(&path, FillRule::EvenOdd, true, raster_transform(raster_scale));
    } else {
        result.fill_path(&path, FillRule::EvenOdd, true, raster_transform(raster_scale));
    }
    Some(result)
}

fn side_mask(pixmap: &Pixmap, outer: &crate::Rect, widths: crate::Sides<f32>, radii: crate::ResolvedBorderRadii,
    side: Side, clip: Option<&Mask>, raster_scale: f32) -> Option<Mask> {
    let path = super::solid_border_side_path(outer, widths, radii, side)?;
    let mut result = match clip { Some(mask) => mask.clone(), None => Mask::new(pixmap.width(), pixmap.height())? };
    if clip.is_some() {
        result.intersect_path(&path, FillRule::Winding, false, raster_transform(raster_scale));
    } else {
        result.fill_path(&path, FillRule::Winding, false, raster_transform(raster_scale));
    }
    Some(result)
}

/// `DrawDashedOrDottedBoxSide`.
fn straight_side(pixmap: &mut Pixmap, outer: &crate::Rect, side: Side, width: f32, dotted: bool, color: [u8; 4],
    clip: Option<&Mask>, raster_scale: f32) {
    let (x0, y0, x1, y1) = (outer.x, outer.y, outer.x + outer.width, outer.y + outer.height);
    let half = width / 2.;
    let (mut start, mut end, vertical) = match side {
        Side::Top => ((x0, y0 + half), (x1, y0 + half), false),
        Side::Bottom => ((x0, y1 - half), (x1, y1 - half), false),
        Side::Left => ((x0 + half, y0), (x0 + half, y1), true),
        Side::Right => ((x1 - half, y0), (x1 - half, y1), true),
    };
    let length = if vertical { outer.height } else { outer.width };
    if length <= 0. { return; }
    let pattern = dash_pattern(dotted, width, length, false);
    let paint = ink(color);
    let along = |point: &mut (f32, f32), delta: f32| if vertical { point.1 += delta } else { point.0 += delta };
    if dotted && width <= 3. && pattern.is_some() {
        let (start_dot, end_dot) = endpoint_dots(length.round() as i32, width.round() as i32);
        let mut dot = |position: (f32, f32), size: f32| {
            let (w, h) = if vertical { (width, size) } else { (size, width) };
            let rect = if vertical {
                tiny_skia::Rect::from_xywh(position.0 - half, position.1, w, h)
            } else {
                tiny_skia::Rect::from_xywh(position.0, position.1 - half, w, h)
            };
            if let Some(rect) = rect {
                pixmap.fill_rect(rect, &paint, raster_transform(raster_scale), clip);
            }
        };
        if let Some((growth, offset)) = start_dot {
            dot(start, width + growth);
            along(&mut start, 2. * width + offset);
        }
        if let Some(growth) = end_dot {
            let mut corner = end;
            along(&mut corner, -(width + growth));
            dot(corner, width + growth);
            along(&mut end, -(width + growth + 1.));
        }
    } else if dotted {
        along(&mut start, half);
        along(&mut end, -half);
    }
    let mut path = PathBuilder::new();
    path.move_to(start.0, start.1);
    path.line_to(end.0, end.1);
    let Some(path) = path.finish() else { return };
    pixmap.stroke_path(&path, &paint, &stroke(width, pattern.as_ref()), raster_transform(raster_scale), clip);
}

/// `EnforceDotsAtEndpoints`: the start dot's (growth, line offset) and the end dot's growth.
fn endpoint_dots(length: i32, width: i32) -> (Option<(f32, f32)>, Option<f32>) {
    let (mod4, mod6) = (length.rem_euclid(4), length.rem_euclid(6));
    let mut start = None;
    if (width == 1 && length % 2 == 0) || (width == 3 && mod6 == 0) { start = Some((1., 1.)); }
    if (width == 2 && (mod4 == 0 || mod4 == 1)) || (width == 3 && (mod6 == 1 || mod6 == 2)) { start = Some((0., -1.)); }
    if (width == 2 && mod4 == 3) || (width == 3 && (mod6 == 4 || mod6 == 5)) { start = Some((0., 1.)); }
    let end = if (width == 2 && mod4 == 0) || (width == 3 && (mod6 == 1 || mod6 == 5)) {
        Some(0.)
    } else if width == 3 && mod6 == 0 {
        Some(1.)
    } else {
        None
    };
    (start, end)
}
