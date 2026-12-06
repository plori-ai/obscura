use crate::{LayoutStyle, Rect, WritingMode};
use kurbo::{BezPath, PathEl, Point};

#[derive(Clone, Copy)]
pub(crate) struct Axes(pub WritingMode);

impl Axes {
    pub(crate) fn vertical(self) -> bool {
        self.0 != WritingMode::HorizontalTb
    }

    pub(crate) fn reversed(self) -> bool {
        matches!(self.0, WritingMode::VerticalRl | WritingMode::SidewaysRl)
    }

    pub(crate) fn float_side(self, side: crate::Float) -> crate::Float {
        match (self.0, side) {
            (WritingMode::SidewaysLr, crate::Float::Left) => crate::Float::Right,
            (WritingMode::SidewaysLr, crate::Float::Right) => crate::Float::Left,
            _ => side,
        }
    }

    pub(crate) fn logical(self, x: f32, y: f32, block_size: f32) -> Point {
        if self.vertical() {
            Point::new(
                y.into(),
                if self.reversed() { block_size - x } else { x }.into(),
            )
        } else {
            Point::new(x.into(), y.into())
        }
    }

    pub(crate) fn sizes(self, width: f32, height: f32) -> (f32, f32) {
        if self.vertical() {
            (height, width)
        } else {
            (width, height)
        }
    }
}

enum Boundaries {
    Edges(Vec<(Point, Point)>),
    PixelRuns(Vec<(Point, Point)>),
}

pub(crate) struct Contour {
    boundaries: Boundaries,
    margin: f64,
    box_extent: Option<(f64, f64)>,
}

impl Contour {
    pub(crate) fn new(path: &tiny_skia::Path, axes: Axes, block_size: f32, margin: f32, corner_box: bool) -> Self {
        let point = |p: tiny_skia::Point| axes.logical(p.x, p.y, block_size);
        let mut curve = BezPath::new();
        for segment in path.segments() {
            use tiny_skia::PathSegment::*;
            match segment {
                MoveTo(p) => curve.move_to(point(p)),
                LineTo(p) => curve.line_to(point(p)),
                QuadTo(p, end) => curve.quad_to(point(p), point(end)),
                CubicTo(p, q, end) => curve.curve_to(point(p), point(q), point(end)),
                Close => curve.close_path(),
            }
        }
        let mut segments = Vec::new();
        let mut start = Point::ZERO;
        let mut last = Point::ZERO;
        kurbo::flatten(curve, 0.01, |el| match el {
            PathEl::MoveTo(p) => {
                if last != start { segments.push((last, start)); }
                last = p;
                start = p;
            }
            PathEl::LineTo(p) => {
                segments.push((last, p));
                last = p;
            }
            PathEl::ClosePath => {
                segments.push((last, start));
                last = start;
            }
            _ => {}
        });
        if last != start { segments.push((last, start)); }
        let box_extent = corner_box.then(|| {
            let r = path.bounds();
            let a = axes.logical(r.left(), r.top(), block_size).y;
            let b = axes.logical(r.right(), r.bottom(), block_size).y;
            (a.min(b) - f64::from(margin), a.max(b) + f64::from(margin))
        });
        Self {
            boundaries: Boundaries::Edges(segments),
            box_extent,
            margin: f64::from(margin),
        }
    }

    pub(crate) fn events(&self, offset: f32, height: f32, events: &mut Vec<f32>) {
        let spans = match &self.boundaries {
            Boundaries::Edges(edges) | Boundaries::PixelRuns(edges) => edges,
        };
        for &(a, b) in spans {
            for y in [a.y, b.y] {
                for extremum in [y - self.margin, y, y + self.margin] {
                    let edge = offset + extremum as f32;
                    events.extend([edge, edge - height]);
                }
            }
        }
    }

    pub(crate) fn span(&self, top: f32, bottom: f32) -> Option<(f32, f32)> {
        let (lo, hi) = (f64::from(top), f64::from(bottom));
        if self.box_extent.is_some_and(|(start, end)| lo >= end || hi <= start) {
            return None;
        }
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        let segments = match &self.boundaries {
            Boundaries::PixelRuns(runs) => {
                let first = lo.floor();
                let last = (hi.floor() - 1.0).max(first);
                for &(start, end) in runs {
                    let distance = (start.y - last).max(first - (end.y - 1.0)).max(0.0);
                    if distance <= self.margin {
                        let extra = ((self.margin - distance) * (self.margin + distance)).sqrt().floor();
                        min = min.min(start.x - extra);
                        max = max.max(end.x + extra);
                    }
                }
                return (min <= max).then_some((min as f32, max as f32));
            }
            Boundaries::Edges(segments) => segments,
        };
        for &(mut a, mut b) in segments {
            if a.y > b.y {
                std::mem::swap(&mut a, &mut b);
            }
            let radius = self.margin;
            let low = a.y - radius;
            let high = b.y + radius;
            if high < lo || low > hi || (self.box_extent.is_none() && (high == lo || low == hi)) {
                continue;
            }
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let incline = dx / dx.hypot(dy).max(f64::MIN_POSITIVE);
            for y in [
                a.y,
                b.y,
                lo,
                hi,
                lo - incline * radius,
                hi + incline * radius,
                lo + incline * radius,
                hi - incline * radius,
            ] {
                let y = y.clamp(a.y, b.y);
                let dist = (lo - y).max(y - hi).max(0.0);
                if dist > radius {
                    continue;
                }
                let extra = ((radius - dist) * (radius + dist)).sqrt();
                if dy == 0.0 {
                    min = min.min(a.x.min(b.x) - extra);
                    max = max.max(a.x.max(b.x) + extra);
                } else {
                    let x = a.x + dx * ((y - a.y) / dy);
                    min = min.min(x - extra);
                    max = max.max(x + extra);
                }
            }
        }
        (min <= max).then_some((min as f32, max as f32))
    }
}

pub(crate) fn property<'a>(style: &'a LayoutStyle, name: &str) -> Option<&'a str> {
    style
        .image_longhands
        .as_ref()?
        .get(name)
        .map(String::as_str)
}

pub(crate) fn for_float(
    style: &LayoutStyle,
    rect: Rect,
    margin_size: (f32, f32),
    axes: Axes,
    block_size: f32,
    rem: f32,
    viewport: (f32, f32),
    inline_size: f32,
    images: Option<&mut crate::dom::ShapeImages>,
) -> Option<Contour> {
    let value = property(style, "shape-outside")?;
    let margin = property(style, "shape-margin")
        .and_then(|v| {
            crate::style::resolve_contextual_length(
                v,
                style.font_size.unwrap_or(rem),
                rem,
                viewport.0 * 0.01,
                viewport.1 * 0.01,
                inline_size,
            )
        })
        .unwrap_or(0.0);
    if let Some(shape) = crate::style::shape::Shape::specified_outside(value) {
        let corner_box = style.corner_shapes.is_some() && matches!(shape.outline, crate::style::shape::Outline::Box);
        return Some(
            crate::paint::shape::path(&shape, style, &rect, rem, viewport)
                .map(|(path, _)| Contour::new(&path, axes, block_size, margin.max(0.0), corner_box))
                .unwrap_or(Contour {
                    boundaries: Boundaries::Edges(Vec::new()),
                    box_extent: None,
                    margin: 0.0,
                }),
        );
    }
    let source = crate::style::image_values::source(value, style)?;
    let rect = Rect { x: 0., y: 0., width: margin_size.0, height: margin_size.1 };
    let size = (rect.width.round() as u32, rect.height.round() as u32);
    if size.0 == 0 || size.1 == 0 {
        return None;
    }
    let mut local;
    let (base, cache) = if let Some(images) = images {
        (images.base, &mut *images.cache)
    } else {
        local = crate::paint::RenderResourceCache::default();
        local.set_sync_loading_enabled(false);
        (None, &mut local)
    };
    let image = crate::paint::image_layers::tile(&source, margin_size, size, base, cache, style, rem, viewport)?;
    let threshold = property(style, "shape-image-threshold")
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(0.0)
        .clamp(0.0, 1.0)
        * 255.0;
    let (ni, nb) = if axes.vertical() {
        (image.height(), image.width())
    } else {
        (image.width(), image.height())
    };
    let origin = axes.logical(
        if axes.reversed() {
            rect.x + rect.width
        } else {
            rect.x
        },
        rect.y,
        block_size,
    );
    let mut runs: Vec<(Point, Point)> = Vec::new();
    let mut previous = None;
    for b in 0..nb {
        let covered = |i| {
            let (x, y) = if axes.vertical() {
                (if axes.reversed() { nb - 1 - b } else { b }, i)
            } else {
                (i, b)
            };
            f32::from(image.pixels()[(y * image.width() + x) as usize].alpha()) > threshold
        };
        let Some(first) = (0..ni).find(|&i| covered(i)) else {
            previous = None;
            continue;
        };
        let last = (first..ni).rfind(|&i| covered(i)).unwrap_or(first);
        let y1 = origin.y.round() + f64::from(b + 1);
        if previous == Some((first, last)) {
            if let Some((_, end)) = runs.last_mut() {
                end.y = y1;
                continue;
            }
        }
        previous = Some((first, last));
        runs.push((
            Point::new(origin.x.round() + f64::from(first), y1 - 1.0),
            Point::new(origin.x.round() + f64::from(last + 1), y1),
        ));
    }
    Some(Contour {
        boundaries: Boundaries::PixelRuns(runs),
        box_extent: None,
        margin: f64::from(margin.max(0.0).ceil()),
    })
}
