use super::*;
use crate::color::{ColorSpace, CssColor};
use crate::style::image_values::GradientImage;
use tiny_skia::{GradientBoundary, GradientLanes as Lanes, Mask};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Axis {
    Both,
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Geometry {
    Linear { direction: (f32, f32), basis: f32 },
    Radial { radii: (f32, f32) },
    Conic { sin: f32, cos: f32 },
}

#[derive(Debug, PartialEq)]
pub(crate) struct RecordedGradient {
    axis: Axis,
    center: (f32, f32),
    geometry: Geometry,
    repeating: bool,
    positions: Vec<f32>,
    weights: Vec<f32>,
    colors: Vec<CssColor>,
    space: crate::color::InterpolationSpace,
    hue: crate::color::HueDirection,
    samples: super::image_layers::GradientSamples,
    dither_offset: (i32, i32),
    opacity: f32,
}

impl RecordedGradient {
    pub(crate) fn heap_bytes(&self) -> usize {
        std::mem::size_of_val(self.positions.as_slice()) + std::mem::size_of_val(self.weights.as_slice())
            + std::mem::size_of_val(self.colors.as_slice())
    }
}

struct Ramp<C> {
    axis: Axis,
    constant: bool,
    center: (f32, f32),
    geometry: Geometry,
    repeating: bool,
    positions: Vec<f32>,
    weights: Vec<f32>,
    colors: Vec<[f32; 4]>,
    curves: Vec<C>,
    segments: Vec<Segment>,
}

struct Segment {
    low: Lanes,
    width: Lanes,
    has_width: bool,
    start: [Lanes; 4],
    delta: [Lanes; 4],
}

impl Segment {
    #[inline]
    fn sample(&self, t: Lanes) -> [Lanes; 4] {
        let u = if self.has_width {
            ((t - self.low) / self.width).normalize()
        } else {
            let one = Lanes::splat(1.);
            let zero = Lanes::default();
            match t.at_least(self.low) {
                GradientBoundary::Before => zero,
                GradientBoundary::After => one,
                GradientBoundary::Split(mask) => mask.select(one, zero),
            }
        };
        std::array::from_fn(|i| self.start[i] + self.delta[i] * u)
    }
}

fn prepare(
    g: &GradientImage,
    rect: &crate::Rect,
    center: (f32, f32),
    em: f32,
    rem: f32,
    viewport: (f32, f32),
) -> Option<Ramp<impl Fn(f32) -> CssColor + use<>>> {
    let ramp = &g.ramp;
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
            let (rx, _) = radii?;
            rx
        }
        crate::BackgroundGradientLayer::Conic { angle: from, .. } => {
            angle = *from;
            360.
        }
    };
    if !basis.is_finite() || basis <= 0. {
        return None;
    }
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
        let stop = positions.next()?;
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
    let srgb = ramp.space == ColorSpace::Srgb.into()
        && ramp.colors.iter().all(|c| c.channels().1.iter().all(Option::is_some));
    let mut colors = Vec::new();
    let mut curves = Vec::new();
    if srgb {
        colors.extend(ramp.colors.iter().map(|c| premultiply(c.srgb_components())));
    } else {
        curves.extend(ramp.colors.windows(2).map(|c| c[0].interpolator(c[1], ramp.space, ramp.hue)));
    }
    let repeating = g.repeating;
    let span = pos[last] - pos[0];
    let constant = (repeating && span < f32::EPSILON) || ramp.colors.windows(2).all(|c| c[0] == c[1]);
    let (sin, cos) = match angle.rem_euclid(360.) {
        0. => (0., 1.),
        90. => (1., 0.),
        180. => (0., -1.),
        270. => (-1., 0.),
        angle => angle.to_radians().sin_cos(),
    };
    let axis = if conic || radii.is_some() { Axis::Both }
        else if direction.1 == 0. { Axis::Horizontal }
        else if direction.0 == 0. { Axis::Vertical }
        else { Axis::Both };
    let geometry = if conic {
        Geometry::Conic { sin, cos }
    } else if let Some(radii) = radii {
        Geometry::Radial { radii }
    } else {
        Geometry::Linear { direction, basis }
    };
    let segments = if srgb && !repeating && !conic && weights.iter().all(|&weight| weight == 1.)
        && pos.iter().all(|v| v.is_finite())
    {
        pos.windows(2).zip(colors.windows(2)).map(|(pos, colors)| {
            let width = pos[1] - pos[0];
            Segment {
                low: Lanes::splat(pos[0]),
                width: Lanes::splat(width),
                has_width: width > 0.,
                start: colors[0].map(Lanes::splat),
                delta: std::array::from_fn(|i| Lanes::splat(colors[1][i] - colors[0][i])),
            }
        }).collect()
    } else {
        Vec::new()
    };
    Some(Ramp { axis, constant, center, geometry, repeating, positions: pos, weights, colors, curves, segments })
}

impl<C: Fn(f32) -> CssColor> Ramp<C> {
    fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let (cx, cy) = self.center;
        let (x, y) = (x - cx, y - cy);
        let mut t = match self.geometry {
            Geometry::Conic { sin, cos } => sweep_turn(x * sin - y * cos, x * cos + y * sin),
            Geometry::Radial { radii: (rx, ry) } => {
                let (x, y) = (x / rx, y / ry);
                (x * x + y * y).sqrt()
            }
            Geometry::Linear { direction, basis } => 0.5 + (x * direction.0 + y * direction.1) / basis,
        };
        let pos = &self.positions;
        let last = pos.len() - 1;
        if self.repeating {
            let span = pos[last] - pos[0];
            if span < f32::EPSILON {
                t = pos[last];
            } else {
                let periods = (t - pos[0]) * span.recip();
                t = (periods - periods.floor()) * span + pos[0];
            }
        }
        let end = if last == 1 { 1 } else { pos.partition_point(|&v| v <= t).clamp(1, last) };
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
        let exponent = self.weights[end - 1];
        let u = if u == 0. || u == 1. || exponent == 1. { u } else { u.powf(exponent) };
        if !self.colors.is_empty() {
            let (start, end) = (self.colors[end - 1], self.colors[end]);
            std::array::from_fn(|i| start[i] + (end[i] - start[i]) * u)
        } else {
            premultiply(self.curves[end - 1](u).srgb_components())
        }
    }

    fn span_x(&self, positions: Lanes) -> Lanes {
        if self.segments.is_empty() {
            return positions;
        }
        let x = positions - Lanes::splat(self.center.0);
        match self.geometry {
            Geometry::Linear { direction, .. } => x * Lanes::splat(direction.0),
            Geometry::Radial { radii: (rx, _) } => {
                let x = x / Lanes::splat(rx);
                x * x
            }
            Geometry::Conic { .. } => unreachable!(),
        }
    }

    fn span_y(&self, position: f32) -> f32 {
        if self.segments.is_empty() {
            return position;
        }
        let y = position - self.center.1;
        match self.geometry {
            Geometry::Linear { direction, .. } => y * direction.1,
            Geometry::Radial { radii: (_, ry) } => {
                let y = y / ry;
                y * y
            }
            Geometry::Conic { .. } => unreachable!(),
        }
    }

    #[inline]
    fn sample_span(&self, x: Lanes, y: f32) -> [Lanes; 4] {
        if self.segments.is_empty() {
            let x: [f32; 8] = x.into();
            let samples = x.map(|x| self.sample(x, y));
            return std::array::from_fn(|channel| Lanes::from(samples.map(|sample| sample[channel])));
        }
        let sum = x + Lanes::splat(y);
        let t = match self.geometry {
            Geometry::Linear { basis, .. } => Lanes::splat(0.5) + sum / Lanes::splat(basis),
            Geometry::Radial { .. } => sum.sqrt(),
            Geometry::Conic { .. } => unreachable!(),
        };
        let mut segment = &self.segments[0];
        let mut split = None;
        for next in &self.segments[1..] {
            match t.at_least(next.low) {
                GradientBoundary::Before => break,
                GradientBoundary::After => segment = next,
                GradientBoundary::Split(mask) => {
                    let before = split.unwrap_or_else(|| segment.sample(t));
                    let after = next.sample(t);
                    split = Some(std::array::from_fn(|i| mask.select(after[i], before[i])));
                }
            }
        }
        split.unwrap_or_else(|| segment.sample(t))
    }
}

fn premultiply([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    let a = a.clamp(0., 1.);
    [r * a, g * a, b * a, a]
}

fn sweep_turn(x: f32, y: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    if ax.max(ay) == 0. {
        return 0.;
    }
    let ratio = ax.min(ay) / ax.max(ay);
    let square = ratio * ratio;
    // Skia's sweep shader uses a degree-seven minimax approximation in turns.
    let octant = ratio * (0.159_121_17 + square * (-0.051_853_97 + square * (0.024_761_02 - square * 0.007_054_738)));
    let quadrant = if ax >= ay { octant } else { 0.25 - octant };
    match (x < 0., y < 0.) {
        (false, false) => quadrant,
        (true, false) => 0.5 - quadrant,
        (true, true) => 0.5 + quadrant,
        (false, true) => 1. - quadrant,
    }
}

pub(super) fn paint(
    image: &mut Pixmap,
    g: &GradientImage,
    rect: &crate::Rect,
    center: (f32, f32),
    em: f32,
    rem: f32,
    viewport: (f32, f32),
) -> bool {
    let Some(ramp) = prepare(g, rect, center, em, rem, viewport) else { return false };
    #[cfg(feature = "skia")]
    {
        let (width, height) = (image.width(), image.height());
        if let Some(bounds) = tiny_skia::IntRect::from_xywh(0, 0, width, height) {
            let local = Transform::from_scale(width as f32 / rect.width, height as f32 / rect.height);
            if ramp.draw_native(image, g, bounds, local, 1., None).is_some() { return true; }
        }
    }
    let pixel_width = rect.width / image.width() as f32;
    let pixel_height = rect.height / image.height() as f32;
    let Some(bounds) = tiny_skia::IntRect::from_xywh(0, 0, image.width(), image.height()) else { return true };
    composite_samples(image, g, &ramp, bounds, None, (0, 0), 1.,
        |x| Some((x as f32 + 0.5) * pixel_width), |y| Some((y as f32 + 0.5) * pixel_height));
    true
}

#[cfg(feature = "skia")]
impl<C> Ramp<C> {
    fn draw_native(&self, image: &mut Pixmap, g: &GradientImage, bounds: tiny_skia::IntRect,
        local: Transform, opacity: f32, clip: Option<&Mask>,
    ) -> Option<()> {
        use tiny_skia::GradientGeometry;
        let class = match self.geometry {
            Geometry::Linear { .. } => Class::LinearGradients,
            Geometry::Radial { .. } => Class::RadialGradients,
            Geometry::Conic { .. } => Class::ConicGradients,
        };
        if class.backend() != raster::Backend::Skia || self.repeating || self.colors.is_empty()
            || self.weights.iter().any(|&weight| weight != 1.)
            || self.positions.iter().any(|p| !(0. ..=1.).contains(p)) { return None; }
        let (x, y) = self.center;
        let center = Point::from_xy(x, y);
        let (geometry, local) = match self.geometry {
            Geometry::Linear { direction: (dx, dy), basis } => {
                let (u, v) = (dx * basis * 0.5, dy * basis * 0.5);
                (GradientGeometry::Linear(Point::from_xy(x - u, y - v), Point::from_xy(x + u, y + v)), local)
            }
            Geometry::Radial { radii: (rx, ry) } => {
                let ratio = ry / rx;
                let ellipse = Transform::from_row(1., 0., 0., ratio, 0., y * (1. - ratio));
                (GradientGeometry::Radial((center, 0.), (center, rx)), ellipse.post_concat(local))
            }
            Geometry::Conic { sin, cos } => {
                let rotation = Transform::from_rotate_at(sin.atan2(cos).to_degrees() - 90., x, y);
                (GradientGeometry::Sweep(center, 0., 360.), rotation.post_concat(local))
            }
        };
        raster::skia::css_gradient(image, bounds.to_rect(), geometry, g.ramp.colors.iter().map(|c| c.srgb_components()),
            &self.positions, local, opacity, clip)?;
        crate::recording::snapshot(image, Some(bounds), false);
        Some(())
    }
}

#[cfg(feature = "skia")]
pub(super) fn paint_native(image: &mut Pixmap, g: &GradientImage, rect: &crate::Rect, center: (f32, f32),
    em: f32, rem: f32, viewport: (f32, f32), bounds: tiny_skia::IntRect, local: Transform, opacity: f32,
    clip: Option<&Mask>,
) -> Option<()> {
    let class = match g.layer {
        crate::BackgroundGradientLayer::Linear { .. } => Class::LinearGradients,
        crate::BackgroundGradientLayer::Radial { .. } => Class::RadialGradients,
        crate::BackgroundGradientLayer::Conic { .. } => Class::ConicGradients,
    };
    if class.backend() != raster::Backend::Skia { return None; }
    prepare(g, rect, center, em, rem, viewport)?.draw_native(image, g, bounds, local, opacity, clip)
}

pub(super) fn composite(
    image: &mut Pixmap,
    g: &GradientImage,
    rect: &crate::Rect,
    center: (f32, f32),
    em: f32,
    rem: f32,
    viewport: (f32, f32),
    bounds: tiny_skia::IntRect,
    mask: Option<&Mask>,
    dither_offset: (i32, i32),
    opacity: f32,
    samples: super::image_layers::GradientSamples,
) -> bool {
    let Some(ramp) = prepare(g, rect, center, em, rem, viewport) else { return false };
    if crate::recording::gradient(image, bounds, mask, || RecordedGradient {
        axis: ramp.axis, center: ramp.center, geometry: ramp.geometry, repeating: ramp.repeating,
        positions: ramp.positions.clone(), weights: ramp.weights.clone(), colors: g.ramp.colors.clone(),
        space: g.ramp.space, hue: g.ramp.hue, samples, dither_offset, opacity,
    }) { return true; }
    composite_samples(image, g, &ramp, bounds, mask, dither_offset, opacity,
        |x| samples.x(x), |y| samples.y(y));
    true
}

fn composite_samples(
    image: &mut Pixmap,
    g: &GradientImage,
    ramp: &Ramp<impl Fn(f32) -> CssColor>,
    bounds: tiny_skia::IntRect,
    mask: Option<&Mask>,
    dither_offset: (i32, i32),
    opacity: f32,
    x_at: impl Fn(usize) -> Option<f32>,
    y_at: impl Fn(usize) -> Option<f32>,
) {
    let width = image.width() as usize;
    let left = bounds.x() as usize;
    let right = bounds.right() as usize;
    let top = bounds.y() as usize;
    let bottom = bounds.bottom() as usize;
    let columns: Vec<_> = (left..right).map(x_at).collect();
    let positions: Vec<_> = columns.chunks(8).map(|xs| {
        let mut positions = [0.; 8];
        for (position, x) in positions.iter_mut().zip(xs) { *position = x.unwrap_or(0.); }
        ramp.span_x(Lanes::from(positions))
    }).collect();
    let horizontal = matches!(ramp.axis, Axis::Horizontal).then(|| {
        let y = ramp.span_y(0.);
        positions.iter().map(|&x| ramp.sample_span(x, y)).collect::<Vec<_>>()
    });
    let columns_have_gaps = columns.iter().any(Option::is_none);
    let opaque = opacity == 1. && mask.is_none()
        && g.ramp.colors.iter().all(|color| color.channels().1[3] == Some(1.));
    let target = image.pixels_mut();
    let dither_x = left.wrapping_sub(dither_offset.0 as usize);
    let full = Lanes::splat(1.);
    for y in top..bottom {
        let Some(point_y) = y_at(y) else { continue };
        let row = mask.map(|mask| mask.coverage_row(y as i32));
        let alpha = |col: usize| row.map_or(255, |(start, data)| data.get((left + col).wrapping_sub(start)).copied().unwrap_or(0));
        let span_y = ramp.span_y(point_y);
        let row_span = matches!(ramp.axis, Axis::Vertical).then(|| ramp.sample(0., point_y).map(Lanes::splat));
        let offset = y * width + left;
        let dither_y = y.wrapping_sub(dither_offset.1 as usize);
        let dither = if ramp.constant { Lanes::default() } else { tiny_skia::ordered_dither_span(dither_x, dither_y) };
        let source = |i: usize| row_span.or_else(|| horizontal.as_ref().map(|colors| colors[i]))
            .unwrap_or_else(|| ramp.sample_span(positions[i], span_y));
        let covered = |col: usize| columns.get(col).is_some_and(Option::is_some);
        let coverage = |i: usize| {
            if mask.is_none() && !columns_have_gaps { return full; }
            let col = i * 8;
            let bytes = row.filter(|_| !columns_have_gaps).and_then(|(start, data)| {
                data.get((left + col).checked_sub(start)?..)?.first_chunk::<8>().copied()
            });
            Lanes::from(match bytes {
                Some(bytes) => bytes.map(|alpha| f32::from(alpha) / 255.),
                None => std::array::from_fn(|lane| if covered(col + lane) { f32::from(alpha(col + lane)) / 255. } else { 0. }),
            })
        };
        let (dst_spans, dst_tail) = target[offset..offset + columns.len()].as_chunks_mut::<8>();
        for (i, dst) in dst_spans.iter_mut().enumerate() {
            if opaque && !columns_have_gaps {
                tiny_skia::store_opaque_gradient_span(dst, source(i), dither);
            } else {
                tiny_skia::blend_gradient_span(dst, source(i), dither, coverage(i), opacity);
            }
        }
        if !dst_tail.is_empty() {
            let i = dst_spans.len();
            let mut span = [tiny_skia::PremultipliedColorU8::TRANSPARENT; 8];
            span[..dst_tail.len()].copy_from_slice(dst_tail);
            tiny_skia::blend_gradient_span(&mut span, source(i), dither, coverage(i), opacity);
            dst_tail.copy_from_slice(&span[..dst_tail.len()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quantize_byte(value: f32) -> u8 {
        // Nonnegative byte-valued samples round to even at binary32's unit spacing.
        let integer_spacing = 1. / f32::EPSILON;
        ((value + integer_spacing) - integer_spacing) as u8
    }

    fn pixel(source: [f32; 4], dst: tiny_skia::PremultipliedColorU8, noise: f32, coverage: f32)
        -> tiny_skia::PremultipliedColorU8
    {
        let alpha = source[3];
        let back = (1. - alpha * coverage) / 255.;
        let channel = |s: f32, d: u8| {
            quantize_byte(((s + noise).clamp(0., alpha) * coverage + f32::from(d) * back) * 255.)
        };
        let opacity = quantize_byte(alpha * coverage * 255. + f32::from(dst.alpha()) * (1. - alpha * coverage));
        tiny_skia::PremultipliedColorU8::from_rgba(
            channel(source[0], dst.red()).min(opacity),
            channel(source[1], dst.green()).min(opacity),
            channel(source[2], dst.blue()).min(opacity),
            opacity,
        ).unwrap()
    }

    #[test]
    fn gradient_colour_compositing_spans_match_scalar_samples_and_partial_coverage() {
        let style = crate::LayoutStyle::default();
        let cases = [
            "linear-gradient(90deg, #38234e, #132839)",
            "linear-gradient(0deg, rgb(60 45 30 / .28), rgb(8 10 14 / .9))",
            "linear-gradient(160deg in srgb, rgb(60 45 30 / .28), rgb(8 10 14 / .9))",
            "linear-gradient(140deg, red, transparent 35%, white 35%, #38234e 80%, #132839)",
            "radial-gradient(ellipse 23px 16px at 0 50%, transparent 27%, rgb(0 0 0 / .47), white)",
            "radial-gradient(ellipse 23px 16px at 50% 50%, transparent 27%, 45%, rgb(0 0 0 / .47))",
            "repeating-conic-gradient(white 0% .0001%, black 0% .0002%)",
            "linear-gradient(125deg in oklab, transparent, #829a39 54%, #34c54a)",
        ];
        let (w, h) = (53, 29);
        let rect = crate::Rect { x: 0., y: 0., width: 43.25, height: 31.75 };
        let center = (21.625, 15.875);
        let bounds = tiny_skia::IntRect::from_xywh(1, 1, w - 2, h - 2).unwrap();
        let make_backdrop = || {
            let mut image = Pixmap::new(w, h).unwrap();
            for (i, dst) in image.pixels_mut().iter_mut().enumerate() {
                let a = (i * 71) as u8;
                let channel = |seed| ((i * seed) as u8).min(a);
                *dst = tiny_skia::PremultipliedColorU8::from_rgba(channel(41), channel(13), channel(29), a).unwrap();
            }
            image
        };
        let mut coverage = Mask::new(w, h).unwrap();
        for (i, coverage) in coverage.data_mut().iter_mut().enumerate() {
            *coverage = [0, 255, 177, 1, 240, 83, 255, 128, 233][i % 9];
        }
        for css in cases {
            let crate::style::image_values::ImageSource::Gradient(g) =
                crate::style::image_values::source(css, &style).unwrap() else { panic!("{css}") };
            for (mask, opacity, clip) in [(None, 1., false), (Some(&coverage), 1., true),
                (None, 0.76, true), (Some(&coverage), 0.06, false)]
            {
                let x_at = |x| (!clip || x > 4).then_some(x as f32 * 0.72 - 0.315);
                let y_at = |y| (!clip || y != 7).then_some(y as f32 * 0.91 + 0.27);
                let mut got = make_backdrop();
                let ramp = prepare(&g, &rect, center, 16., 16., (320., 180.)).unwrap();
                composite_samples(&mut got, &g, &ramp, bounds, mask, (-3, 10), opacity, x_at, y_at);
                let mut expected = make_backdrop();
                for y in 1..h as usize - 1 {
                    for x in 1..w as usize - 1 {
                        let i = y * w as usize + x;
                        let hit = mask.map_or(255, |m| m.data()[i]);
                        if let (Some(sx), Some(sy), 1..=255) = (x_at(x), y_at(y), hit) {
                            let source = ramp.sample(sx, sy).map(|c| c * opacity);
                            let dither = if ramp.constant { 0. } else { tiny_skia::ordered_dither(x + 3, y.wrapping_sub(10)) };
                            let dst = &mut expected.pixels_mut()[i];
                            *dst = pixel(source, *dst, dither, f32::from(hit) / 255.);
                        }
                    }
                }
                assert_eq!(got.data(), expected.data(), "{css}, opacity {opacity}, clip {clip}");
            }
        }
    }

    #[test]
    fn gradient_tiles_and_span_tails_match_scalar_pixels_at_every_tail_length() {
        let style = crate::LayoutStyle::default();
        let cases = [
            "linear-gradient(90deg, #38234e, #132839)",
            "linear-gradient(0deg, rgb(60 45 30 / .28), rgb(8 10 14 / .9))",
            "linear-gradient(160deg, red, 30%, rgb(0 0 255 / .5))",
            "radial-gradient(ellipse 23px 16px at 0 50%, transparent 27%, rgb(0 0 0 / .47), white)",
            "repeating-conic-gradient(white 0% .0001%, black 0% .0002%)",
            "linear-gradient(125deg in oklab, transparent, #829a39 54%, #34c54a)",
        ];
        let height = 4;
        for css in cases {
            let crate::style::image_values::ImageSource::Gradient(g) =
                crate::style::image_values::source(css, &style).unwrap() else { panic!("{css}") };
            for width in 1..=19_u32 {
                let rect = crate::Rect { x: 0., y: 0., width: width as f32 * 1.37, height: 5.5 };
                let center = (rect.width * 0.5, rect.height * 0.5);
                let ramp = prepare(&g, &rect, center, 16., 16., (320., 180.)).unwrap();
                let (pixel_width, pixel_height) = (rect.width / width as f32, rect.height / height as f32);
                let mut tile = Pixmap::new(width, height).unwrap();
                assert!(paint(&mut tile, &g, &rect, center, 16., 16., (320., 180.)));
                let mut expected = Pixmap::new(width, height).unwrap();
                for (i, dst) in expected.pixels_mut().iter_mut().enumerate() {
                    let (x, y) = (i % width as usize, i / width as usize);
                    let (px, py) = ((x as f32 + 0.5) * pixel_width, (y as f32 + 0.5) * pixel_height);
                    let color = match ramp.axis {
                        Axis::Horizontal => ramp.sample(px, 0.),
                        Axis::Vertical => ramp.sample(0., py),
                        Axis::Both => ramp.sample(px, py),
                    };
                    let noise = if ramp.constant { 0. } else { tiny_skia::ordered_dither(x, y) };
                    *dst = pixel(color, tiny_skia::PremultipliedColorU8::TRANSPARENT, noise, 1.);
                }
                assert_eq!(tile.data(), expected.data(), "tile {css}, width {width}");

                let full = width + 14;
                let mut backdrop = Pixmap::new(full, height).unwrap();
                for (i, dst) in backdrop.pixels_mut().iter_mut().enumerate() {
                    let a = (i * 89) as u8;
                    *dst = tiny_skia::PremultipliedColorU8::from_rgba(((i * 37) as u8).min(a), ((i * 11) as u8).min(a), a / 2, a).unwrap();
                }
                let mut coverage = Mask::new(full, height).unwrap();
                for (i, alpha) in coverage.data_mut().iter_mut().enumerate() { *alpha = [0, 255, 91, 1, 254, 160][i % 6]; }
                let region = tiny_skia::IntRect::from_xywh(12, 1, width + 1, height - 1).unwrap();
                let region_data = (0..region.width() * region.height()).map(|i| (i * 53 + 7) as u8).collect();
                let sparse = Mask::from_region(region_data, tiny_skia::IntSize::from_wh(full, height).unwrap(), region).unwrap();
                let bounds = tiny_skia::IntRect::from_xywh(9, 0, width, height).unwrap();
                for (mask, opacity, gap) in [(None, 1., None), (None, 0.5, Some(10)), (Some(&coverage), 1., None),
                    (Some(&coverage), 0.3, Some(9 + width as usize - 1)), (Some(&sparse), 0.8, None)]
                {
                    let x_at = |x: usize| (Some(x) != gap).then_some(x as f32 * 0.81 - 6.);
                    let y_at = |y: usize| Some(y as f32 * 1.3 + 0.2);
                    let mut got = backdrop.clone();
                    composite_samples(&mut got, &g, &ramp, bounds, mask, (2, -5), opacity, x_at, y_at);
                    let mut expected = backdrop.clone();
                    for y in 0..height as usize {
                        for x in 9..9 + width as usize {
                            let hit = mask.map_or(255, |m| m.data()[y * full as usize + x]);
                            let (Some(sx), Some(sy), 1..=255) = (x_at(x), y_at(y), hit) else { continue };
                            let sy = if ramp.axis == Axis::Horizontal { 0. } else { sy };
                            let source = ramp.sample(sx, sy).map(|c| c * opacity);
                            let dither = if ramp.constant { 0. } else { tiny_skia::ordered_dither(x.wrapping_sub(2), y.wrapping_add(5)) };
                            let dst = &mut expected.pixels_mut()[y * full as usize + x];
                            *dst = pixel(source, *dst, dither, f32::from(hit) / 255.);
                        }
                    }
                    assert_eq!(got.data(), expected.data(), "composite {css}, width {width}, opacity {opacity}, gap {gap:?}");
                }
            }
        }
    }

    #[test]
    fn gradient_colour_compositing_quantizes_each_byte_tie_to_even() {
        for byte in 0..=u8::MAX {
            let center = f32::from(byte) + 0.5;
            for value in [center.next_down(), center, center.next_up(), f32::from(byte)] {
                assert_eq!(quantize_byte(value), value.round_ties_even() as u8, "{value}");
            }
        }
    }
}
