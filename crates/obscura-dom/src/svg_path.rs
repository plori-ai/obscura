//! Geometry of SVG path data, shared by the SVG DOM interfaces and by SMIL
//! motion so both measure a path the same way.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kurbo::{BezPath, ParamCurve, ParamCurveArclen, ParamCurveDeriv, PathEl, PathSeg, Point, Shape, SvgArc, Vec2};
use svgtypes::{PathParser, PathSegment};

// Browsers store path coordinates as single-precision floats; one that does not fit ends the path.
fn coordinate(value: f64) -> Option<f64> {
    let value = value as f32;
    value.is_finite().then_some(f64::from(value))
}

fn point(current: Point, absolute: bool, x: f64, y: f64) -> Option<Point> {
    let (x, y) = (coordinate(x)?, coordinate(y)?);
    let p = if absolute { Point::new(x, y) } else { current + Vec2::new(x, y) };
    Some(Point::new(coordinate(p.x)?, coordinate(p.y)?))
}

/// Parse path data into absolute segments and its first point. As SVG 2 path
/// error handling requires, the segments before the first error are kept.
pub fn parse(data: &str) -> Option<(BezPath, Point)> {
    let mut path = BezPath::new();
    let mut current = Point::ORIGIN;
    let mut start = Point::ORIGIN;
    let mut first = None;
    let mut cubic_control: Option<Point> = None;
    let mut quad_control: Option<Point> = None;
    for parsed in PathParser::from(data) {
        let Ok(segment) = parsed else { break };
        if first.is_none() && !matches!(segment, PathSegment::MoveTo { .. }) {
            break;
        }
        let step = (|| {
            match segment {
                PathSegment::MoveTo { abs, x, y } => {
                    let p = point(current, abs, x, y)?;
                    path.move_to(p);
                    start = p;
                    first.get_or_insert(p);
                    current = p;
                    cubic_control = None;
                    quad_control = None;
                }
                PathSegment::LineTo { abs, x, y } => {
                    let p = point(current, abs, x, y)?;
                    path.line_to(p);
                    current = p;
                    cubic_control = None;
                    quad_control = None;
                }
                PathSegment::HorizontalLineTo { abs, x } => {
                    let p = point(current, abs, x, if abs { current.y } else { 0. })?;
                    path.line_to(p);
                    current = p;
                    cubic_control = None;
                    quad_control = None;
                }
                PathSegment::VerticalLineTo { abs, y } => {
                    let p = point(current, abs, if abs { current.x } else { 0. }, y)?;
                    path.line_to(p);
                    current = p;
                    cubic_control = None;
                    quad_control = None;
                }
                PathSegment::CurveTo { abs, x1, y1, x2, y2, x, y } => {
                    let (a, b, p) = (point(current, abs, x1, y1)?, point(current, abs, x2, y2)?, point(current, abs, x, y)?);
                    path.curve_to(a, b, p);
                    current = p;
                    cubic_control = Some(b);
                    quad_control = None;
                }
                PathSegment::SmoothCurveTo { abs, x2, y2, x, y } => {
                    let a = cubic_control.map_or(current, |c| current + (current - c));
                    let (b, p) = (point(current, abs, x2, y2)?, point(current, abs, x, y)?);
                    path.curve_to(a, b, p);
                    current = p;
                    cubic_control = Some(b);
                    quad_control = None;
                }
                PathSegment::Quadratic { abs, x1, y1, x, y } => {
                    let (a, p) = (point(current, abs, x1, y1)?, point(current, abs, x, y)?);
                    path.quad_to(a, p);
                    current = p;
                    quad_control = Some(a);
                    cubic_control = None;
                }
                PathSegment::SmoothQuadratic { abs, x, y } => {
                    let a = quad_control.map_or(current, |c| current + (current - c));
                    let p = point(current, abs, x, y)?;
                    path.quad_to(a, p);
                    current = p;
                    quad_control = Some(a);
                    cubic_control = None;
                }
                PathSegment::EllipticalArc { abs, rx, ry, x_axis_rotation, large_arc, sweep, x, y } => {
                    let p = point(current, abs, x, y)?;
                    let (rx, ry) = (coordinate(rx)?.abs(), coordinate(ry)?.abs());
                    let rotation = coordinate(x_axis_rotation)?;
                    if current != p {
                        let arc = SvgArc { from: current, to: p, radii: Vec2::new(rx, ry),
                            x_rotation: (rotation % 360.0).to_radians(), large_arc, sweep };
                        match kurbo::Arc::from_svg_arc(&arc) {
                            Some(arc) if rx > 0. && ry > 0. => {
                                let tolerance = arc.radii.x.max(arc.radii.y).max(1.0) * 1e-6;
                                arc.to_cubic_beziers(tolerance, |a, b, p| path.curve_to(a, b, p));
                            }
                            _ => path.line_to(p),
                        }
                    }
                    current = p;
                    cubic_control = None;
                    quad_control = None;
                }
                PathSegment::ClosePath { .. } => {
                    path.close_path();
                    current = start;
                    cubic_control = None;
                    quad_control = None;
                }
            }
            Some(())
        })();
        if step.is_none() {
            break;
        }
    }
    Some((path, first?))
}

/// Distances along a path (SVG 2, "Distance along a path"): each segment's
/// length and the cumulative length at its end.
#[derive(Debug)]
pub struct PathMetrics {
    first: Point,
    vertices: Vec<Point>,
    segments: Vec<(PathSeg, f64, f64)>,
    total: f64,
}

fn accuracy(segment: &PathSeg) -> f64 {
    let bounds = segment.bounding_box();
    (bounds.width().abs().max(bounds.height().abs()) * 1e-7).max(1e-12)
}

impl PathMetrics {
    pub fn new(path: &BezPath, first: Point) -> Option<Self> {
        let mut total = 0.;
        let segments = path
            .segments()
            .map(|segment| {
                total += segment.arclen(accuracy(&segment));
                (segment, total, accuracy(&segment))
            })
            .collect();
        let mut start = first;
        let vertices = path
            .elements()
            .iter()
            .map(|element| match *element {
                PathEl::MoveTo(p) => {
                    start = p;
                    p
                }
                PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => p,
                PathEl::ClosePath => start,
            })
            .collect();
        total.is_finite().then_some(Self { first, vertices, segments, total })
    }

    /// Metrics of path data, computed once per distinct data string on this
    /// thread so that per-frame sampling costs one search.
    pub fn of(data: &str) -> Option<Rc<Self>> {
        thread_local! {
            static CACHE: RefCell<HashMap<String, Option<Rc<PathMetrics>>>> = RefCell::new(HashMap::new());
        }
        CACHE.with(|cache| {
            if let Some(found) = cache.borrow().get(data) {
                return found.clone();
            }
            let metrics = parse(data).and_then(|(path, first)| Self::new(&path, first)).map(Rc::new);
            let mut cache = cache.borrow_mut();
            // Bounds memory, not results: a cleared entry is recomputed.
            if cache.len() >= 256 {
                cache.clear();
            }
            cache.insert(data.to_owned(), metrics.clone());
            metrics
        })
    }

    pub fn total(&self) -> f64 {
        self.total
    }

    pub fn first(&self) -> Point {
        self.first
    }

    /// The end point of every path command, a close command ending at its subpath start.
    pub fn vertices(&self) -> &[Point] {
        &self.vertices
    }

    pub fn end(&self) -> Point {
        self.segments.last().map_or(self.first, |(segment, _, _)| segment.end())
    }

    /// The point at `distance`, clamped to the path, and the direction of the
    /// path there in degrees.
    pub fn at(&self, distance: f64) -> (Point, f64) {
        let distance = distance.clamp(0., self.total);
        let index = self.segments.partition_point(|(_, end, _)| *end < distance);
        let Some(&(segment, end, accuracy)) = self.segments.get(index) else {
            return (self.end(), self.segments.last().map_or(0., |(s, _, _)| direction(s, 1.)));
        };
        let length = end - index.checked_sub(1).map_or(0., |i| self.segments[i].1);
        let t = if length > 0. { segment.inv_arclen((distance - (end - length)).clamp(0., length), accuracy) } else { 0. };
        (segment.eval(t), direction(&segment, t))
    }
}

fn direction(segment: &PathSeg, t: f64) -> f64 {
    let tangent = match *segment {
        PathSeg::Line(line) => line.p1 - line.p0,
        PathSeg::Quad(quad) => quad.deriv().eval(t).to_vec2(),
        PathSeg::Cubic(cubic) => cubic.deriv().eval(t).to_vec2(),
    };
    let tangent = if tangent.hypot2() > 0. {
        tangent
    } else {
        segment.eval((t + 1e-5).min(1.)) - segment.eval((t - 1e-5).max(0.))
    };
    tangent.atan2().to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(data: &str) -> PathMetrics {
        let (path, first) = parse(data).unwrap();
        PathMetrics::new(&path, first).unwrap()
    }

    #[test]
    fn line_close_and_smooth_curves_have_expected_geometry() {
        let m = metrics("M10 20 h80 v30 h-80 z");
        assert!((m.total() - 220.0).abs() < 1e-6);
        let (p, angle) = m.at(120.0);
        assert!((p.x - 80.0).abs() < 1e-6 && (p.y - 50.0).abs() < 1e-6);
        assert_eq!(angle, 180.);
        assert_eq!(metrics("M1 2 Q20 50 40 0 S70 20 90 0").at(1e9).0, Point::new(90.0, 0.0));
        assert!(parse("").is_none());
    }

    #[test]
    fn curves_arcs_and_mixed_smooth_commands_match_chromium_fixture() {
        for (data, chrome_length) in [
            ("M0 0 C10 100 80 -40 100 20 S160 90 190 0", 295.1578369140625),
            ("M0 0 Q40 100 80 0 T160 0", 268.11798095703125),
            ("M5 20 A45 20 37 1 1 100 70 a20 35 -25 0 0 40 20", 188.1867218017578),
            ("M1 2 Q20 50 40 0 S70 20 90 0", 119.69662475585938),
        ] {
            let length = metrics(data).total();
            assert!((length - chrome_length).abs() < 0.04, "{data}: {length} vs {chrome_length}");
        }
        let (point, _) = metrics("M5 20 A45 20 37 1 1 100 70 a20 35 -25 0 0 40 20").at(188.1867218017578 / 2.0);
        assert!((point.x - 81.27568817138672).hypot(point.y - 36.945762634277344) < 0.04);
    }

    #[test]
    fn segment_count_is_unbounded_and_coordinates_are_single_precision() {
        for n in [9_999, 10_000, 10_001, 40_000] {
            let m = metrics(&format!("M0 0{}", "h1".repeat(n)));
            assert_eq!(m.total(), n as f64);
            assert_eq!(m.at(n as f64 / 2.).0, Point::new(n as f64 / 2., 0.));
        }
        assert_eq!(metrics("M0 0 H2e12").total(), f64::from(2e12_f32));
        assert_eq!(metrics("M0 0 H10 H1e39 V5").total(), 10.);
        assert_eq!(metrics("M0 0 L10 0 L10 Q").total(), 10.);
    }

    #[test]
    fn changed_path_data_is_measured_again() {
        assert_eq!(PathMetrics::of("M0 0 h7").unwrap().total(), 7.);
        assert_eq!(PathMetrics::of("M0 0 h9").unwrap().total(), 9.);
        assert_eq!(PathMetrics::of("M0 0 h7").unwrap().total(), 7.);
    }
}
