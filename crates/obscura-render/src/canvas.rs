use crate::raster::{self, Class};
use serde::Deserialize;
use std::{cell::RefCell, rc::Rc};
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

struct ClipEntry {
    clips: Vec<(Vec<f32>, bool)>,
    size: (u32, u32),
    mask: Rc<Mask>,
    #[cfg(feature = "skia")]
    image: Option<raster::skia::ClipImage>,
}

enum Clip {
    Open,
    Skip,
    Shared(Rc<ClipEntry>),
}

const CLIP_CACHE_ENTRIES: usize = 4;

thread_local! {
    static CLIP_CACHE: RefCell<Vec<Rc<ClipEntry>>> = const { RefCell::new(Vec::new()) };
}

fn build_clip(clips: &[(Vec<f32>, bool)], w: u32, h: u32) -> Option<Clip> {
    let mut clip: Option<Mask> = None;
    for (data, evenodd) in clips {
        let Some(shape) = path(data) else {
            return Some(Clip::Skip);
        };
        match clip {
            None => {
                let mut mask = Mask::new(w, h)?;
                mask.fill_path(&shape, rule(*evenodd), true, Transform::identity());
                clip = Some(mask);
            }
            Some(ref mut mask) => {
                mask.intersect_path(&shape, rule(*evenodd), true, Transform::identity())
            }
        }
    }
    let mask = Rc::new(clip?);
    #[cfg(feature = "skia")]
    let image = (Class::Canvas.backend() == raster::Backend::Skia)
        .then(|| raster::skia::ClipImage::new(&mask))
        .flatten();
    Some(Clip::Shared(Rc::new(ClipEntry {
        clips: clips.to_vec(),
        size: (w, h),
        mask,
        #[cfg(feature = "skia")]
        image,
    })))
}

fn cached_clip(clips: &[(Vec<f32>, bool)], w: u32, h: u32) -> Option<Clip> {
    if clips.is_empty() {
        return Some(Clip::Open);
    }
    CLIP_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(at) = cache.iter().position(|e| e.size == (w, h) && e.clips == clips) {
            let entry = cache.remove(at);
            cache.insert(0, entry.clone());
            return Some(Clip::Shared(entry));
        }
        let built = build_clip(clips, w, h)?;
        if let Clip::Shared(entry) = &built {
            cache.insert(0, entry.clone());
            cache.truncate(CLIP_CACHE_ENTRIES);
        }
        Some(built)
    })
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
                raster::draw_pixmap(Class::Canvas, &mut destination, (*x, *y),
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
        let cached = match cached_clip(&self.clips, w, h)? {
            Clip::Skip => return Some(()),
            Clip::Open => None,
            Clip::Shared(entry) => Some(entry),
        };
        let clip = cached.as_ref().map(|entry| entry.mask.as_ref());
        #[cfg(feature = "skia")]
        let _active = cached.as_ref().and_then(|entry| {
            let image = entry.image.as_ref()?;
            Some(raster::skia::ActiveClip::new(&entry.mask, image))
        });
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
                raster::fill_path(Class::Canvas, &mut shadow.as_mut(),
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
                raster::draw_pixmap(Class::Canvas, &mut destination, (left as i32, top as i32),
                    shadow.as_ref(),
                    &PixmapPaint {
                        blend_mode: mode,
                        ..PixmapPaint::default()
                    },
                    Transform::identity(),
                    clip,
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
            raster::fill_path(Class::Canvas, &mut layer.as_mut(),
                &shape,
                &paint,
                rule(self.evenodd),
                Transform::from_translate(-left, -top),
                None,
            );
            let ops = Vec::from(ops);
            #[cfg(feature = "skia")]
            let composed = crate::paint::apply_native_color_filters(&mut layer, ops.iter().map(Some));
            #[cfg(not(feature = "skia"))]
            let composed = false;
            for op in ops.into_iter().take_while(|_| !composed) {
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
            raster::draw_pixmap(Class::Canvas, &mut destination, (left as i32, top as i32),
                layer.as_ref(),
                &PixmapPaint {
                    blend_mode: mode,
                    ..PixmapPaint::default()
                },
                Transform::identity(),
                clip,
            );
            return Some(());
        }
        if full {
            let mut layer = Pixmap::new(w, h)?;
            raster::fill_path(Class::Canvas, &mut layer.as_mut(),
                &shape,
                &paint,
                rule(self.evenodd),
                Transform::identity(),
                None,
            );
            raster::draw_pixmap(Class::Canvas, &mut destination, (0, 0),
                layer.as_ref(),
                &PixmapPaint {
                    blend_mode: mode,
                    ..PixmapPaint::default()
                },
                Transform::identity(),
                clip,
            );
        } else {
            paint.blend_mode = mode;
            raster::fill_path(Class::Canvas, &mut destination,
                &shape,
                &paint,
                rule(self.evenodd),
                Transform::identity(),
                clip,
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
    pub(crate) font_metrics: TextFontMetrics,
}

pub(crate) struct TextFontMetrics {
    ascent: f32,
    descent: f32,
    em_ascent: f32,
    em_descent: f32,
    hanging: f32,
    alphabetic: f32,
    ideographic: f32,
}

impl TextFontMetrics {
    pub(crate) fn new(
        size: f32,
        (mut ascent, mut descent): (f32, f32),
        face: Option<&cosmic_text::ttf_parser::Face<'_>>,
    ) -> Self {
        if let Some(face) = face {
            let scale = size / f32::from(face.units_per_em());
            let raw_ascent = f32::from(face.ascender()) * scale;
            let raw_descent = -f32::from(face.descender()) * scale;
            if raw_ascent < 3. || raw_ascent + raw_descent < 2. {
                (ascent, descent) = (raw_ascent, raw_descent);
            }
        }
        let (typo_ascent, typo_descent) = face.and_then(|face| {
            Some((f32::from(face.typographic_ascender()?), -f32::from(face.typographic_descender()?)))
        }).filter(|&(a, d)| a > 0. && d >= 0.).unwrap_or((ascent, descent));
        let typo_height = typo_ascent + typo_descent;
        let (em_ascent, em_descent) = if typo_height > 0. && typo_ascent >= 0. && typo_descent >= 0. {
            let em_ascent = (typo_ascent * size / typo_height * 64.).round() / 64.;
            (em_ascent, (size * 64.).round() / 64. - em_ascent)
        } else {
            (0., 0.)
        };
        let [hanging, alphabetic, ideographic] = face
            .and_then(|face| base_coordinates(face, size))
            .unwrap_or([None; 3]);
        Self {
            ascent,
            descent,
            em_ascent,
            em_descent,
            hanging: hanging.unwrap_or(ascent * 80. / 100.),
            alphabetic: alphabetic.unwrap_or(0.),
            ideographic: ideographic.unwrap_or(-descent),
        }
    }

    fn offset(&self, baseline: &str) -> f32 {
        match baseline {
            "top" => self.em_ascent,
            "hanging" => self.hanging,
            "middle" => (self.em_ascent - self.em_descent) / 2.,
            "ideographic" => self.ideographic,
            "bottom" => -self.em_descent,
            _ => self.alphabetic,
        }
    }
}

fn base_coordinates(face: &cosmic_text::ttf_parser::Face<'_>, size: f32) -> Option<[Option<f32>; 3]> {
    fn word(data: &[u8], index: usize) -> Option<u16> {
        Some(u16::from_be_bytes(data.get(index..index + 2)?.try_into().ok()?))
    }

    fn subtable(data: &[u8], index: usize) -> Option<&[u8]> {
        let offset = usize::from(word(data, index)?);
        (offset != 0).then(|| data.get(offset..)).flatten()
    }

    let table = face.raw_face().table(cosmic_text::ttf_parser::Tag::from_bytes(b"BASE"))?;
    let horizontal = subtable(table, 4)?;
    let tags = subtable(horizontal, 0)?;
    let scripts = subtable(horizontal, 2)?;
    let script = scripts.get(2..2 + usize::from(word(scripts, 0)?) * 6)?
        .chunks_exact(6).position(|record| &record[..4] == b"DFLT")?;
    let values = subtable(subtable(scripts, 2 + script * 6 + 4)?, 0)?;
    let tag_count = usize::from(word(tags, 0)?);
    let coordinate_count = usize::from(word(values, 2)?);
    let tags = tags.get(2..2 + tag_count * 4)?;
    let scale = size / f32::from(face.units_per_em());
    Some([b"hang", b"romn", b"ideo"].map(|tag| {
        let index = tags.chunks_exact(4).position(|candidate| candidate == tag)?;
        if index >= coordinate_count { return None; }
        let coordinate = subtable(values, 4 + index * 2)?;
        match word(coordinate, 0)? {
            1..=3 => Some(f32::from(word(coordinate, 2)? as i16) * scale),
            _ => None,
        }
    }))
}

impl Text {
    pub(crate) fn offset(&self, run: &TextRun) -> (f32, f32) {
        let x = match self.align.as_str() {
            "center" => -run.width / 2.,
            "right" => -run.width,
            _ => 0.,
        };
        (x, run.font_metrics.offset(&self.baseline))
    }

    pub fn metrics(&self, run: &TextRun) -> Vec<f32> {
        let (x, y) = self.offset(run);
        let [left, top, right, bottom] = run.path.as_ref().and_then(Path::compute_tight_bounds)
            .map_or([0.; 4], |b| {
                if self.size <= 4. {
                    [b.left(), b.top(), b.right(), b.bottom()]
                } else {
                    [b.left().floor(), b.top().floor(), b.right().ceil(), b.bottom().ceil()]
                }
            });
        let font = &run.font_metrics;
        vec![
            run.width,
            -left - x,
            right + x,
            -top - y,
            bottom + y,
            font.ascent - y,
            font.descent + y,
            font.em_ascent - y,
            font.em_descent + y,
            font.hanging - y,
            font.alphabetic - y,
            font.ideographic - y,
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

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (160, 120);

    fn triangle(x: f32) -> (Vec<f32>, bool) {
        (vec![0., x, 10., 1., x + 120., 20., 1., x + 60., 110., 4.], false)
    }

    fn stroke(index: usize, clips: &[(Vec<f32>, bool)]) -> Drawing {
        let x = (index * 9) as f32;
        Drawing {
            path: vec![0., x, 5., 1., x + 50., 115.],
            text: None,
            matrix: [1., 0., 0., 1., 0., 0.],
            stroke: Some(pen()),
            clips: clips.to_vec(),
            evenodd: false,
            style: Brush::Solid { color: [120, 100, 70, 90] },
            alpha: 1.,
            composite: "source-over".into(),
            filter: None,
            shadow: None,
        }
    }

    fn pen() -> Pen {
        Pen { width: 1., cap: "butt".into(), join: "miter".into(), miter: 10., dash: Vec::new(), offset: 0. }
    }

    fn background() -> Vec<u8> {
        [203, 181, 145, 255].repeat((SIZE.0 * SIZE.1) as usize)
    }

    fn reference(index: usize, clips: &[(Vec<f32>, bool)], bytes: &mut [u8]) {
        let drawing = stroke(index, clips);
        let outline = pen().outline(path(&drawing.path).unwrap(), Transform::identity()).unwrap();
        let mut mask = Mask::new(SIZE.0, SIZE.1).unwrap();
        for (n, (data, evenodd)) in clips.iter().enumerate() {
            let shape = path(data).unwrap();
            if n == 0 {
                mask.fill_path(&shape, rule(*evenodd), true, Transform::identity());
            } else {
                mask.intersect_path(&shape, rule(*evenodd), true, Transform::identity());
            }
        }
        let paint = Paint {
            shader: Shader::SolidColor(color([120, 100, 70, 90])),
            anti_alias: true,
            ..Paint::default()
        };
        let mut destination = PixmapMut::from_bytes(bytes, SIZE.0, SIZE.1).unwrap();
        raster::fill_path(Class::Canvas, &mut destination, &outline, &paint, FillRule::Winding,
            Transform::identity(), Some(&mask));
    }

    fn cached() -> Vec<*const ClipEntry> {
        CLIP_CACHE.with(|cache| cache.borrow().iter().map(Rc::as_ptr).collect())
    }

    #[test]
    fn many_strokes_share_one_clip_and_match_per_draw_masks() {
        let clips = vec![triangle(10.)];
        let mut actual = background();
        let mut expected = background();
        let mut first = None;
        for index in 0..24 {
            stroke(index, &clips).paint(&mut actual, SIZE.0, SIZE.1, None, None).unwrap();
            reference(index, &clips, &mut expected);
            let entries = cached();
            assert_eq!(entries.len(), 1);
            assert_eq!(*first.get_or_insert(entries[0]), entries[0]);
        }
        assert_eq!(actual, expected);
    }

    #[test]
    fn a_changed_clip_builds_a_new_mask() {
        let mut actual = background();
        let mut expected = background();
        for round in 0..6 {
            let clips = vec![triangle(10. + round as f32 * 7.)];
            for index in 0..3 {
                stroke(index, &clips).paint(&mut actual, SIZE.0, SIZE.1, None, None).unwrap();
                reference(index, &clips, &mut expected);
            }
            assert_eq!(cached().len(), (round + 1).min(CLIP_CACHE_ENTRIES));
        }
        assert_eq!(actual, expected);
    }
}
