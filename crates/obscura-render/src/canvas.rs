use serde::Deserialize;
pub use tiny_skia::PathSegment;
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient,
    Mask, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapMut, PixmapPaint, PixmapRef, Point,
    RadialGradient, Shader, SpreadMode, Stroke, StrokeDash, Transform,
};

#[derive(Deserialize)]
pub struct Drawing {
    path: Vec<f32>,
    pub text: Option<Text>,
    matrix: [f32; 6],
    stroke: Option<Pen>,
    clips: Vec<(Vec<f32>, bool)>,
    evenodd: bool,
    style: Brush,
    alpha: f32,
    composite: String,
    filter: Option<String>,
    shadow: Option<([u8; 4], f32, f32, f32)>,
}

#[derive(Deserialize)]
pub struct Pen {
    width: f32,
    cap: String,
    join: String,
    miter: f32,
    dash: Vec<f32>,
    offset: f32,
}

#[derive(Deserialize)]
#[serde(tag = "kind")]
enum Brush {
    Solid {
        color: [u8; 4],
    },
    Gradient {
        coords: Vec<f32>,
        stops: Vec<(f32, [u8; 4])>,
        matrix: [f32; 6],
    },
    Image {
        matrix: [f32; 6],
        smooth: bool,
        repeat: bool,
    },
}

fn transform([a, b, c, d, e, f]: [f32; 6]) -> Transform {
    Transform::from_row(a, b, c, d, e, f)
}
fn color([r, g, b, a]: [u8; 4]) -> Color {
    Color::from_rgba8(r, g, b, a)
}
fn rule(evenodd: bool) -> FillRule {
    if evenodd {
        FillRule::EvenOdd
    } else {
        FillRule::Winding
    }
}

fn path(mut values: &[f32]) -> Option<Path> {
    let mut builder = PathBuilder::new();
    while let Some((verb, rest)) = values.split_first() {
        match (*verb, rest) {
            (0., [x, y, tail @ ..]) => {
                builder.move_to(*x, *y);
                values = tail;
            }
            (1., [x, y, tail @ ..]) => {
                builder.line_to(*x, *y);
                values = tail;
            }
            (2., [ax, ay, x, y, tail @ ..]) => {
                builder.quad_to(*ax, *ay, *x, *y);
                values = tail;
            }
            (3., [ax, ay, bx, by, x, y, tail @ ..]) => {
                builder.cubic_to(*ax, *ay, *bx, *by, *x, *y);
                values = tail;
            }
            (4., tail) => {
                builder.close();
                values = tail;
            }
            _ => return None,
        }
    }
    builder.finish()
}

fn blend(name: &str) -> BlendMode {
    match name {
        "clear" => BlendMode::Clear,
        "copy" => BlendMode::Source,
        "source-in" => BlendMode::SourceIn,
        "source-out" => BlendMode::SourceOut,
        "source-atop" => BlendMode::SourceAtop,
        "destination-over" => BlendMode::DestinationOver,
        "destination-in" => BlendMode::DestinationIn,
        "destination-out" => BlendMode::DestinationOut,
        "destination-atop" => BlendMode::DestinationAtop,
        "xor" => BlendMode::Xor,
        "lighter" => BlendMode::Plus,
        "multiply" => BlendMode::Multiply,
        "screen" => BlendMode::Screen,
        "overlay" => BlendMode::Overlay,
        "darken" => BlendMode::Darken,
        "lighten" => BlendMode::Lighten,
        "color-dodge" => BlendMode::ColorDodge,
        "color-burn" => BlendMode::ColorBurn,
        "hard-light" => BlendMode::HardLight,
        "soft-light" => BlendMode::SoftLight,
        "difference" => BlendMode::Difference,
        "exclusion" => BlendMode::Exclusion,
        "hue" => BlendMode::Hue,
        "saturation" => BlendMode::Saturation,
        "color" => BlendMode::Color,
        "luminosity" => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}

impl Brush {
    fn conic(
        &self,
        bounds: tiny_skia::Rect,
        width: u32,
        height: u32,
    ) -> Option<(Pixmap, Transform)> {
        let Self::Gradient {
            coords,
            stops,
            matrix,
        } = self
        else {
            return None;
        };
        let &[angle, cx, cy] = coords.as_slice() else {
            return None;
        };
        let inverse = transform(*matrix).invert()?;
        let left = bounds.left().floor().max(0.) as u32;
        let top = bounds.top().floor().max(0.) as u32;
        let right = (bounds.right().ceil() as u32).min(width);
        let bottom = (bounds.bottom().ceil() as u32).min(height);
        let mut tile = Pixmap::new(right.checked_sub(left)?, bottom.checked_sub(top)?)?;
        let stride = tile.width() as usize;
        for (index, pixel) in tile.pixels_mut().iter_mut().enumerate() {
            let mut point = Point::from_xy(
                left as f32 + (index % stride) as f32 + 0.5,
                top as f32 + (index / stride) as f32 + 0.5,
            );
            inverse.map_point(&mut point);
            let turn = ((point.y - cy).atan2(point.x - cx) - angle)
                .rem_euclid(std::f32::consts::TAU)
                / std::f32::consts::TAU;
            let [r, g, b, a] = crate::paint::sample_normalized_stops(stops, turn);
            *pixel = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
        }
        Some((tile, Transform::from_translate(left as f32, top as f32)))
    }

    fn shader<'a>(&self, image: Option<PixmapRef<'a>>) -> Option<Shader<'a>> {
        match self {
            Self::Solid { color: rgba } => Some(Shader::SolidColor(color(*rgba))),
            Self::Gradient {
                coords,
                stops,
                matrix,
            } => {
                let stops = stops
                    .iter()
                    .map(|(p, c)| GradientStop::new(*p, color(*c)))
                    .collect();
                match coords.as_slice() {
                    [x, y, u, v] if (x, y) != (u, v) => LinearGradient::new(
                        Point::from_xy(*x, *y),
                        Point::from_xy(*u, *v),
                        stops,
                        SpreadMode::Pad,
                        transform(*matrix),
                    ),
                    [x, y, r, u, v, s] if (x, y, r) != (u, v, s) => RadialGradient::new(
                        Point::from_xy(*x, *y),
                        *r,
                        Point::from_xy(*u, *v),
                        *s,
                        stops,
                        SpreadMode::Pad,
                        transform(*matrix),
                    ),
                    _ => None,
                }
            }
            Self::Image {
                matrix,
                smooth,
                repeat,
            } => Some(Pattern::new(
                image?,
                if *repeat {
                    SpreadMode::Repeat
                } else {
                    SpreadMode::Pad
                },
                if *smooth {
                    FilterQuality::Bilinear
                } else {
                    FilterQuality::Nearest
                },
                1.,
                transform(*matrix),
            )),
        }
    }
}

impl Pen {
    fn outline(self, shape: Path, matrix: Transform) -> Option<Path> {
        let stroke = Stroke {
            width: self.width,
            miter_limit: self.miter,
            line_cap: match self.cap.as_str() {
                "round" => LineCap::Round,
                "square" => LineCap::Square,
                _ => LineCap::Butt,
            },
            line_join: match self.join.as_str() {
                "round" => LineJoin::Round,
                "bevel" => LineJoin::Bevel,
                _ => LineJoin::Miter,
            },
            dash: StrokeDash::new(self.dash, self.offset),
        };
        let local = shape.transform(matrix.invert()?)?;
        let scale = matrix
            .sx
            .hypot(matrix.ky)
            .max(matrix.kx.hypot(matrix.sy))
            .max(1.);
        let dashed = if let Some(dash) = &stroke.dash {
            local.dash(dash, scale)?
        } else {
            local
        };
        dashed.stroke(&stroke, scale)?.transform(matrix)
    }

    pub fn stroke_outline(self, values: &[f32], matrix: [f32; 6]) -> Option<Path> {
        self.outline(path(values)?, transform(matrix))
    }
}

impl Drawing {
    pub fn text_raster(&self) -> Option<([u8; 4], f32, f32)> {
        let Brush::Solid { color } = self.style else {
            return None;
        };
        let [1., 0., 0., 1., dx, dy] = self.matrix else {
            return None;
        };
        (self.stroke.is_none()
            && self.filter.is_none()
            && self.clips.is_empty()
            && self.shadow.is_none()
            && self.composite == "source-over"
            && self.alpha == 1.
            && color[3] == 255
            && self.text.as_ref()?.max_width.is_none())
        .then_some((color, dx, dy))
    }

    pub fn paint(
        self,
        bytes: &mut [u8],
        w: u32,
        h: u32,
        source: Option<(&[u8], u32, u32)>,
        text: Option<&TextRun>,
    ) -> Option<()> {
        let mut destination = PixmapMut::from_bytes(bytes, w, h)?;
        if let Some(tiles) = text.and_then(|run| run.tiles.as_deref()) {
            for (x, y, tile) in tiles {
                destination.draw_pixmap(
                    *x,
                    *y,
                    tile.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
            return Some(());
        }
        let mut shape = match &self.text {
            Some(spec) => spec.place(text?, transform(self.matrix))?,
            None => path(&self.path)?,
        };
        if let Some(pen) = self.stroke {
            shape = pen.outline(shape, transform(self.matrix))?;
        }
        let image = source.and_then(|(bytes, w, h)| PixmapRef::from_bytes(bytes, w, h));
        let conic = self.style.conic(shape.bounds(), w, h);
        let mut shader = match conic.as_ref() {
            Some((tile, matrix)) => Pattern::new(
                tile.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Nearest,
                1.,
                *matrix,
            ),
            None => self
                .style
                .shader(image)
                .unwrap_or(Shader::SolidColor(Color::TRANSPARENT)),
        };
        shader.apply_opacity(self.alpha);
        let mut paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        let mut clip = None;
        for (data, evenodd) in self.clips {
            let Some(shape) = path(&data) else {
                return Some(());
            };
            match clip {
                None => {
                    let mut mask = Mask::new(w, h)?;
                    mask.fill_path(&shape, rule(evenodd), true, Transform::identity());
                    clip = Some(mask);
                }
                Some(ref mut mask) => {
                    mask.intersect_path(&shape, rule(evenodd), true, Transform::identity())
                }
            }
        }
        let mode = blend(&self.composite);
        let full = matches!(
            mode,
            BlendMode::Source
                | BlendMode::SourceIn
                | BlendMode::SourceOut
                | BlendMode::DestinationIn
                | BlendMode::DestinationAtop
        );
        if let Some((rgba, dx, dy, blur)) = self.shadow {
            let bounds = shape.bounds();
            let pad = (blur * 1.5).ceil().min(2048.) + 2.;
            let left = (bounds.left() + dx - pad).floor().max(-pad);
            let top = (bounds.top() + dy - pad).floor().max(-pad);
            let width = (bounds.right() + dx + pad).ceil().min(w as f32 + pad) - left;
            let height = (bounds.bottom() + dy + pad).ceil().min(h as f32 + pad) - top;
            if width > 0. && height > 0. && width * height <= 67_108_864. {
                let mut shadow = Pixmap::new(width as u32, height as u32)?;
                shadow.fill_path(
                    &shape,
                    &paint,
                    rule(self.evenodd),
                    Transform::from_translate(dx - left, dy - top),
                    None,
                );
                for pixel in shadow.pixels_mut() {
                    let a = ((u32::from(pixel.alpha()) * u32::from(rgba[3]) + 127) / 255) as u8;
                    *pixel =
                        tiny_skia::ColorU8::from_rgba(rgba[0], rgba[1], rgba[2], a).premultiply();
                }
                if blur > 0. {
                    crate::paint::gaussian_blur_pixmap(&mut shadow, blur / 2.);
                }
                destination.draw_pixmap(
                    left as i32,
                    top as i32,
                    shadow.as_ref(),
                    &PixmapPaint {
                        blend_mode: mode,
                        ..PixmapPaint::default()
                    },
                    Transform::identity(),
                    clip.as_ref(),
                );
            }
        }
        if let Some((radii, operations)) = self
            .filter
            .as_deref()
            .and_then(|value| crate::style::parse_filter_list(value, false))
        {
            use crate::FilterOperation as Op;
            let length = |v| crate::paint::filter_length(v, 16., 16., (w as f32, h as f32));
            let ops = operations.unwrap_or_else(|| {
                radii
                    .into_iter()
                    .flat_map(Vec::from)
                    .map(Op::Blur)
                    .collect()
            });
            let padding: f32 = ops
                .iter()
                .map(|op| match *op {
                    Op::Blur(v) => 3. * length(v),
                    Op::DropShadow(v) => {
                        3. * length(v.blur) + length(v.offset_x).abs().max(length(v.offset_y).abs())
                    }
                    _ => 0.,
                })
                .sum();
            let pad = padding.ceil().min(2048.) + 1.;
            let bounds = shape.bounds();
            let mut left = (bounds.left() - pad).floor().max(-pad);
            let mut top = (bounds.top() - pad).floor().max(-pad);
            let mut right = (bounds.right() + pad).ceil().min(w as f32 + pad);
            let mut bottom = (bounds.bottom() + pad).ceil().min(h as f32 + pad);
            if full {
                left = left.min(0.);
                top = top.min(0.);
                right = right.max(w as f32);
                bottom = bottom.max(h as f32);
            }
            if right <= left || bottom <= top || (right - left) * (bottom - top) > 67_108_864. {
                return None;
            }
            let mut layer = Pixmap::new((right - left) as u32, (bottom - top) as u32)?;
            layer.fill_path(
                &shape,
                &paint,
                rule(self.evenodd),
                Transform::from_translate(-left, -top),
                None,
            );
            for op in Vec::from(ops) {
                match op {
                    Op::Blur(radius) => {
                        crate::paint::gaussian_blur_pixmap(&mut layer, length(radius))
                    }
                    Op::DropShadow(v) => crate::paint::apply_drop_shadow(
                        &mut layer,
                        length(v.offset_x),
                        length(v.offset_y),
                        length(v.blur),
                        v.color.unwrap_or(crate::color::BLACK).to_rgba8(),
                    ),
                    color => crate::paint::apply_filter_color(&mut layer, color),
                }
            }
            destination.draw_pixmap(
                left as i32,
                top as i32,
                layer.as_ref(),
                &PixmapPaint {
                    blend_mode: mode,
                    ..PixmapPaint::default()
                },
                Transform::identity(),
                clip.as_ref(),
            );
            return Some(());
        }
        if full {
            let mut layer = Pixmap::new(w, h)?;
            layer.fill_path(
                &shape,
                &paint,
                rule(self.evenodd),
                Transform::identity(),
                None,
            );
            destination.draw_pixmap(
                0,
                0,
                layer.as_ref(),
                &PixmapPaint {
                    blend_mode: mode,
                    ..PixmapPaint::default()
                },
                Transform::identity(),
                clip.as_ref(),
            );
        } else {
            paint.blend_mode = mode;
            destination.fill_path(
                &shape,
                &paint,
                rule(self.evenodd),
                Transform::identity(),
                clip.as_ref(),
            );
        }
        Some(())
    }
}

pub fn parse_color(value: &str) -> Option<[u8; 4]> {
    crate::style::parse_color(value)
}

#[derive(Deserialize)]
pub struct Text {
    pub content: String,
    pub family: String,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    align: String,
    baseline: String,
    pub(crate) x: f32,
    pub(crate) y: f32,
    max_width: Option<f32>,
}

pub struct TextRun {
    pub(crate) path: Option<Path>,
    pub(crate) tiles: Option<Vec<(i32, i32, Pixmap)>>,
    pub(crate) width: f32,
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
}

impl Text {
    pub(crate) fn offset(&self, run: &TextRun) -> (f32, f32) {
        let x = match self.align.as_str() {
            "center" => -run.width / 2.,
            "right" => -run.width,
            _ => 0.,
        };
        let y = match self.baseline.as_str() {
            "top" => run.ascent,
            "hanging" => run.ascent * 0.8,
            "middle" => (run.ascent - run.descent) / 2.,
            "bottom" | "ideographic" => -run.descent,
            _ => 0.,
        };
        (x, y)
    }

    pub fn metrics(&self, run: &TextRun) -> Vec<f32> {
        let (x, y) = self.offset(run);
        let bounds = run.path.as_ref().and_then(Path::compute_tight_bounds);
        vec![
            run.width,
            bounds.map_or(0., |b| -(b.left() + x).floor()),
            bounds.map_or(0., |b| (b.right() + x).ceil()),
            bounds.map_or(0., |b| -(b.top() + y).floor()),
            bounds.map_or(0., |b| (b.bottom() + y).ceil()),
            run.ascent - y,
            run.descent + y,
        ]
    }

    fn place(&self, run: &TextRun, matrix: Transform) -> Option<Path> {
        let (x, y) = self.offset(run);
        let scale = self
            .max_width
            .filter(|w| *w < run.width)
            .map_or(1., |w| w / run.width);
        if scale <= 0. {
            return None;
        }
        run.path.clone()?.transform(
            matrix
                .pre_translate(self.x, self.y)
                .pre_scale(scale, 1.)
                .pre_translate(x, y),
        )
    }
}

pub(crate) struct GlyphPath {
    pub builder: PathBuilder,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

impl cosmic_text::ttf_parser::OutlineBuilder for GlyphPath {
    fn move_to(&mut self, x: f32, y: f32) {
        self.builder
            .move_to(self.x + x * self.scale, self.y - y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.builder
            .line_to(self.x + x * self.scale, self.y - y * self.scale);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.builder.quad_to(
            self.x + x1 * self.scale,
            self.y - y1 * self.scale,
            self.x + x * self.scale,
            self.y - y * self.scale,
        );
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.builder.cubic_to(
            self.x + x1 * self.scale,
            self.y - y1 * self.scale,
            self.x + x2 * self.scale,
            self.y - y2 * self.scale,
            self.x + x * self.scale,
            self.y - y * self.scale,
        );
    }
    fn close(&mut self) {
        self.builder.close();
    }
}
