//! Dashed and dotted borders as Blink's `BoxBorderPainter` and `StyledStrokeData` paint them.

use tiny_skia::{Color, FillRule, LineCap, Mask, Paint, PathBuilder, Pixmap, Stroke, StrokeDash};

use crate::raster::{self, Class};
use super::{raster_transform, rounded_rect_path_radii, Side};

struct DashPattern {
    intervals: [f32; 2],
    round_cap: bool,
}

fn can_expand_dashes(length: f32, [dash, gap]: [f32; 2]) -> bool {
    let period = dash + gap;
    // Keep the same one-million-segment limit as `tiny_skia::Path::dash`.
    dash >= 0. && gap >= 0. && period.is_finite() && length / period <= 1_000_000.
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

enum Piece {
    Line((f32, f32), (f32, f32)),
    Arc { conic: [(f32, f32); 3], center: (f32, f32), radius: (f32, f32), start: f32 },
}

impl Piece {
    fn point(&self, t: f32) -> (f32, f32) {
        match *self {
            Piece::Line(a, b) => (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t),
            Piece::Arc { conic, .. } => conic_point(conic, t),
        }
    }

    fn angle(&self, t: f32) -> f32 {
        let Piece::Arc { center, radius, start, .. } = *self else { return 0. };
        if t <= 0. || t >= 1. { return start + 90. * t.clamp(0., 1.); }
        let (x, y) = self.point(t);
        let degrees = ((y - center.1) / radius.1).atan2((x - center.0) / radius.0).to_degrees();
        let turned = (degrees - start).rem_euclid(360.);
        start + if turned > 225. { 0. } else { turned.min(90.) }
    }
}

/// Each segment stores its end distance in CSS pixels, piece index and end parameter.
struct CentreLine {
    pieces: Vec<Piece>,
    segments: Vec<(f32, usize, f32)>,
    length: f32,
}

/// Starts where Blink's `PathBuilder::AddRoundedRect` starts a rounded rectangle (Skia start index 0); corners are conics.
fn centre_line(rect: &crate::Rect, radii: crate::ResolvedBorderRadii) -> CentreLine {
    let (l, t, r, b) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
    let corners = [
        (radii.top_right, 270., (r, t), (-1., 1.)),
        (radii.bottom_right, 0., (r, b), (-1., -1.)),
        (radii.bottom_left, 90., (l, b), (1., -1.)),
        (radii.top_left, 180., (l, t), (1., 1.)),
    ];
    let mut line = CentreLine { pieces: Vec::new(), segments: Vec::new(), length: 0. };
    let mut previous = (l + radii.top_left.0, t);
    for (radius, angle, corner, inward) in corners {
        let center = (corner.0 + inward.0 * radius.0, corner.1 + inward.1 * radius.1);
        let entry = super::rounded_box::arc_point(center, radius, angle);
        let exit = super::rounded_box::arc_point(center, radius, angle + 90.);
        line.pieces.push(Piece::Line(previous, entry));
        if radius.0 > 0. && radius.1 > 0. {
            line.pieces.push(Piece::Arc { conic: [entry, corner, exit], center, radius, start: angle });
        }
        previous = exit;
    }
    line.measure(1.);
    line
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
}

fn conic_point(points: [(f32, f32); 3], t: f32) -> (f32, f32) {
    let weight = std::f32::consts::FRAC_1_SQRT_2;
    let (a, b, c) = ((1. - t) * (1. - t), 2. * weight * t * (1. - t), t * t);
    let d = a + b + c;
    ((a * points[0].0 + b * points[1].0 + c * points[2].0) / d, (a * points[0].1 + b * points[1].1 + c * points[2].1) / d)
}

impl CentreLine {
    fn measure(&mut self, scale: f32) {
        const MAX_T: u32 = (1 << 30) - 1;
        let tolerance = 0.5 / scale;
        self.length = 0.;
        self.segments.clear();
        for (index, piece) in self.pieces.iter().enumerate() {
            match *piece {
                Piece::Line(a, b) => {
                    let d = distance(a, b);
                    if d > 0. {
                        self.length += d;
                        self.segments.push((self.length, index, 1.));
                    }
                }
                // `SkContourMeasureIter::Impl::compute_conic_segs`: tolerance 0.5 device px, depth 8, 30-bit parameter.
                Piece::Arc { conic, .. } => {
                    let mut stack = vec![((0u32, conic[0]), (MAX_T, conic[2]), 0u32)];
                    while let Some((min, max, depth)) = stack.pop() {
                        let half_t = (min.0 + max.0) >> 1;
                        let half = conic_point(conic, half_t as f32 / MAX_T as f32);
                        let middle = ((min.1.0 + max.1.0) * 0.5, (min.1.1 + max.1.1) * 0.5);
                        let curvy = (half.0 - middle.0).abs().max((half.1 - middle.1).abs()) > tolerance;
                        if depth < 8 && (max.0 - min.0) >> 10 != 0 && curvy {
                            stack.push(((half_t, half), max, depth + 1));
                            stack.push((min, (half_t, half), depth + 1));
                        } else {
                            let d = distance(min.1, max.1);
                            if self.length + d > self.length {
                                self.length += d;
                                self.segments.push((self.length, index, max.0 as f32 / MAX_T as f32));
                            }
                        }
                    }
                }
            }
        }
    }

    /// `SkContourMeasure::distanceToSegment`: the parameter is linear in distance within a segment.
    fn locate(&self, d: f32) -> (usize, f32) {
        let index = self.segments.partition_point(|segment| segment.0 < d).min(self.segments.len() - 1);
        let (end, piece, end_t) = self.segments[index];
        let (start, start_t) = match index.checked_sub(1).map(|i| self.segments[i]) {
            Some((start, previous, t)) if previous == piece => (start, t),
            Some((start, ..)) => (start, 0.),
            None => (0., 0.),
        };
        (piece, start_t + (end_t - start_t) * (d - start) / (end - start))
    }

    /// `SkContourMeasure::getSegment` with a move to its start.
    fn append(&self, path: &mut PathBuilder, from: f32, to: f32) {
        let (from, to) = (from.max(0.), to.min(self.length));
        if !(from <= to) || self.segments.is_empty() { return; }
        let (first, start) = self.locate(from);
        let (last, stop) = self.locate(to);
        // An arc starts exactly where `append_arc` begins, so the stroker sees no degenerate first segment.
        let p = match self.pieces[first] {
            Piece::Arc { center, radius, .. } => super::rounded_box::arc_point(center, radius, self.pieces[first].angle(start)),
            ref piece => piece.point(start),
        };
        path.move_to(p.0, p.1);
        let mut piece_to = |index: usize, a: f32, b: f32| {
            let piece = &self.pieces[index];
            if a == b {
                if let Some(point) = path.last_point() { path.line_to(point.x, point.y); }
                return;
            }
            match *piece {
                Piece::Line(..) => { let (x, y) = piece.point(b); path.line_to(x, y); }
                Piece::Arc { center, radius, .. } => {
                    super::rounded_box::append_arc(path, center, radius, piece.angle(a), piece.angle(b));
                }
            }
        };
        if first == last {
            piece_to(first, start, stop);
        } else {
            piece_to(first, start, 1.);
            for index in first + 1..last { piece_to(index, 0., 1.); }
            piece_to(last, 0., stop);
        }
    }

    /// `SkDashPath::InternalFilter` on one closed contour with phase 0 (the first dash is drawn last).
    fn dashes(&self, [dash, gap]: [f32; 2]) -> Option<tiny_skia::Path> {
        if !can_expand_dashes(self.length, [dash, gap]) { return None; }
        let mut path = PathBuilder::new();
        let mut at = 0f64;
        let mut on = true;
        let mut first = true;
        while at < self.length as f64 {
            let span = if on { dash } else { gap } as f64;
            if on && !first {
                self.append(&mut path, at as f32, (at + span) as f32);
            }
            at += span;
            first = false;
            on = !on;
        }
        self.append(&mut path, 0., dash);
        path.finish()
    }

    fn whole(&self) -> Option<tiny_skia::Path> {
        let mut path = PathBuilder::new();
        self.append(&mut path, 0., self.length);
        path.close();
        path.finish()
    }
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
        // `BoxBorderPainter::CenterOutsets` truncates each half width in CSS pixels.
        let centre_insets = widths.map(|width| (width * 0.5).trunc());
        let mut line = centre_line(&super::inset_rect(outer, centre_insets), radii.inset(centre_insets));
        let fit_length = line.length.trunc();
        // Fitting uses CSS pixels. Cutting the path uses the rasterizer's device-pixel tolerance.
        if raster_scale != 1. { line.measure(raster_scale); }
        let groups: Vec<Vec<Side>> = if uniform { vec![curved_sides.clone()] } else { curved_sides.iter().map(|&side| vec![side]).collect() };
        for group in groups {
            let (width, style, color) = get(group[0]);
            let dotted = style == crate::BorderStyle::Dotted;
            let thickest = group.iter().flat_map(|&side| std::iter::once(side).chain(adjacent(side)))
                .map(|side| get(side).0).fold(0., f32::max);
            let pattern = dash_pattern(dotted, width, fit_length, true);
            // Blink doubles the clipped stroke (and adds 10 %) so the ring clip, not the stroke edge, bounds it.
            let thickness = if dotted && width > 3. { width } else { thickest * 2.2 };
            let side_clip = (!uniform).then(|| side_mask(pixmap, outer, widths, radii, group[0], clip, raster_scale)).flatten();
            let path = match &pattern { Some(pattern) => line.dashes(pattern.intervals), None => line.whole() };
            let Some(path) = path else { continue };
            let mut stroke = stroke(thickness, None);
            if pattern.as_ref().is_some_and(|pattern| pattern.round_cap) {
                stroke.line_cap = LineCap::Round;
            }
            raster::stroke_path(Class::Borders, &mut pixmap.as_mut(), &path, &ink(color), &stroke, raster_transform(raster_scale), side_clip.as_ref().or(clip));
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
    let transform = raster_transform(raster_scale);
    if let Some(clip) = mask {
        return Some(clip.intersected_path(&path, FillRule::EvenOdd, true, transform));
    }
    let mut result = Mask::new(pixmap.width(), pixmap.height())?;
    result.fill_path(&path, FillRule::EvenOdd, true, transform);
    Some(result)
}

fn side_mask(pixmap: &Pixmap, outer: &crate::Rect, widths: crate::Sides<f32>, radii: crate::ResolvedBorderRadii,
    side: Side, clip: Option<&Mask>, raster_scale: f32) -> Option<Mask> {
    let path = super::solid_border_side_path(outer, widths, radii, side)?;
    let transform = raster_transform(raster_scale);
    if let Some(clip) = clip {
        return Some(clip.intersected_path(&path, FillRule::Winding, false, transform));
    }
    let mut result = Mask::new(pixmap.width(), pixmap.height())?;
    result.fill_path(&path, FillRule::Winding, false, transform);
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
                raster::fill_rect(Class::Borders, &mut pixmap.as_mut(), rect, &paint, raster_transform(raster_scale), clip);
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
    // `SkDrawTreatAsHairline`: a stroke no wider than one device pixel is drawn as a hairline before dashing.
    if width * raster_scale <= 1. || pattern.as_ref().is_some_and(|pattern| pattern.round_cap) {
        let mut path = PathBuilder::new();
        path.move_to(start.0, start.1);
        path.line_to(end.0, end.1);
        let Some(path) = path.finish() else { return };
        raster::stroke_path(Class::Borders, &mut pixmap.as_mut(), &path, &paint, &stroke(width, pattern.as_ref()), raster_transform(raster_scale), clip);
        return;
    }
    butt_dashes(pixmap, start, end, width, pattern.as_ref(), &paint, clip, raster_scale);
}

/// `SkDashPath`'s `SpecialLineRec` rectangles; analytic coverage snaps edge y to quarter pixels (`SkAnalyticEdge::SnapY`).
fn butt_dashes(pixmap: &mut Pixmap, start: (f32, f32), end: (f32, f32), width: f32, pattern: Option<&DashPattern>,
    paint: &Paint, clip: Option<&Mask>, raster_scale: f32) {
    let (start, end) = ((start.0 * raster_scale, start.1 * raster_scale), (end.0 * raster_scale, end.1 * raster_scale));
    let vertical = start.0 == end.0;
    let length = if vertical { end.1 - start.1 } else { end.0 - start.0 };
    let half = width * raster_scale / 2.;
    let [dash, gap] = pattern.map_or([length, 0.], |pattern| pattern.intervals.map(|interval| interval * raster_scale));
    if length <= 0. || dash <= 0. || !can_expand_dashes(length, [dash, gap]) { return; }
    let mut at = 0.;
    while at < length {
        let stop = (at + dash).min(length);
        let snap = |y: f32| (y * 4. + 0.5).floor() / 4.;
        let rect = if vertical {
            tiny_skia::Rect::from_ltrb(start.0 - half, snap(start.1 + at), start.0 + half, snap(start.1 + stop))
        } else {
            tiny_skia::Rect::from_ltrb(start.0 + at, snap(start.1 - half), start.0 + stop, snap(start.1 + half))
        };
        if let Some(rect) = rect {
            raster::fill_rect(Class::Borders, &mut pixmap.as_mut(), rect, paint, tiny_skia::Transform::identity(), clip);
        }
        at += dash + gap;
    }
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

#[cfg(test)]
mod tests {
    use obscura_dom::tree_sink::parse_html;

    fn box_frame(border: &str, radius: u32, height: u32) -> tiny_skia::Pixmap {
        let tree = parse_html(&format!(r#"<style>body{{margin:0;background:#fff}}
            div{{position:absolute;left:8px;top:8px;width:206px;height:{height}px;box-sizing:border-box;
                border:{border} #627d98;border-radius:{radius}px}}</style><div></div>"#));
        super::super::paint_dom(&tree, (230., (height + 20) as f32), None).unwrap()
    }

    fn red(frame: &tiny_skia::Pixmap, x: u32, y: u32) -> u8 {
        frame.pixel(x + 8, y + 8).unwrap().red()
    }

    #[test]
    fn rounded_dash_expansion_respects_the_path_budget() {
        let mut line = super::CentreLine {
            pieces: vec![super::Piece::Line((0., 0.), (2_000_002., 0.))], segments: Vec::new(), length: 0.,
        };
        line.measure(1.);
        assert!(line.dashes([1., 1.]).is_none());
    }

    #[test]
    fn straight_dash_expansion_respects_the_path_budget() {
        let mut pixmap = tiny_skia::Pixmap::new(4, 4).unwrap();
        let pattern = super::DashPattern { intervals: [1., 1.], round_cap: false };
        let paint = super::ink([0, 0, 0, 255]);
        super::butt_dashes(&mut pixmap, (0., 1.), (2_000_002., 1.), 2., Some(&pattern), &paint, None, 1.);
        assert_eq!(pixmap.pixel(0, 0).unwrap().alpha(), 0);
    }

    #[test]
    fn rounded_dashes_and_dots_keep_their_css_size_at_double_density() {
        let rect = crate::Rect { x: 8., y: 8., width: 206., height: 100. };
        let radii = crate::ResolvedBorderRadii {
            top_left: (14., 14.), top_right: (14., 14.), bottom_right: (14., 14.), bottom_left: (14., 14.),
        };
        for (style, x, expected) in [(crate::BorderStyle::Dashed, 54, 98), (crate::BorderStyle::Dotted, 48, 255)] {
            let mut pixmap = tiny_skia::Pixmap::new(460, 240).unwrap();
            pixmap.fill(tiny_skia::Color::WHITE);
            super::paint(&mut pixmap, &rect, crate::Sides::all(2.), crate::Sides::all(style),
                crate::Sides::all([98, 125, 152, 255]), radii, None, 2.);
            assert_eq!(pixmap.pixel(x, 18).unwrap().red(), expected, "{style:?}");
        }
    }

    // Expected values are Chrome 152 pixels of the same boxes.
    #[test]
    fn straight_dash_ends_cover_pixels_as_chrome_does() {
        let frame = box_frame("3px dashed", 0, 100);
        assert!(red(&frame, 9, 0).abs_diff(111) <= 2, "{}", red(&frame, 9, 0));
        assert!(red(&frame, 0, 9).abs_diff(176) <= 2, "{}", red(&frame, 0, 9));
        let hairline = box_frame("1px dashed", 0, 100);
        assert!(red(&hairline, 0, 5).abs_diff(112) <= 2, "{}", red(&hairline, 0, 5));
    }

    // Chrome 152 ink or background at pixels it does not cover partly.
    #[test]
    fn rounded_dashes_follow_the_measured_centre_line_round_every_corner() {
        let cases: [(&str, u32, &[(u32, u32, bool)]); 4] = [
            ("4px dashed", 28, &[(183, 3, true)]),
            ("6px dashed", 50, &[(83, 94, true), (5, 30, true), (4, 48, true), (65, 99, true)]),
            ("3px dotted", 50, &[(117, 97, false), (96, 99, true), (12, 79, true), (22, 10, false), (200, 71, true)]),
            ("5px dotted", 14, &[(3, 34, false), (0, 58, true), (68, 99, true), (58, 99, true)]),
        ];
        for (border, radius, samples) in cases {
            let frame = box_frame(border, radius, 100);
            for &(x, y, ink) in samples {
                assert_eq!(red(&frame, x, y) < 176, ink, "{border} radius {radius} at ({x}, {y}): {}", red(&frame, x, y));
            }
        }
    }

    // Chrome 152 draws this top run as 6px dashes and 3px gaps from x=54.
    #[test]
    fn rounded_dashes_keep_the_fitted_gap_along_the_straight_run() {
        let tree = parse_html(r#"<style>body{margin:0;background:#fffdf8}
            div{position:absolute;left:40px;top:40px;width:206px;height:106px;box-sizing:border-box;
                border:3px dashed #7a8fa6;border-radius:14px}</style><div></div>"#);
        let frame = super::super::paint_dom(&tree, (280., 180.), None).unwrap();
        for x in 54..232 {
            let ink = frame.pixel(x, 41).unwrap().red() < 189;
            assert_eq!(ink, (x - 54) % 9 < 6, "top edge at {x}");
        }
    }
}
