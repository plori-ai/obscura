use super::{FaceMetrics, LayoutStyle, META_LINE_THROUGH, META_OVERLINE, META_UNDERLINE};
use crate::style::{longhands, text_decoration};
use cosmic_text::{FontSystem, LayoutGlyph};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy, PartialEq)]
enum Pattern { Solid, Double, Dotted, Dashed, Wavy }

#[derive(Clone, Copy, PartialEq)]
struct Layer {
    kind: usize,
    offset: f32,
    thickness: f32,
    color: [u8; 4],
    pattern: Pattern,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Skip { None, #[default] Auto, All }

#[derive(Clone, PartialEq)]
struct Emphasis {
    symbol: std::borrow::Cow<'static, str>,
    under: bool,
    left: bool,
    pub color: [u8; 4],
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct DecorationMetrics {
    layers: Option<Arc<Vec<Layer>>>,
    emphasis: Option<Emphasis>,
    skip: Skip,
}

fn color(style: &LayoutStyle, name: &str) -> [u8; 4] {
    let foreground = style.color.unwrap_or(crate::color::BLACK);
    crate::color::CssColor::parse(longhands::raw(style, name), style.color_scheme_dark, foreground)
        .unwrap_or(foreground).to_rgba8()
}

impl DecorationMetrics {
    pub fn line_flags(&self) -> usize {
        self.layers.as_ref().map_or(0, |layers| layers.iter().fold(0, |flags, layer| flags | layer.kind))
    }

    pub fn with_style(mut self, style: &LayoutStyle, face: FaceMetrics) -> Self {
        if let Some(values) = &style.longhands {
            if values.contains_key("text-emphasis-style") {
                self.emphasis = text_decoration::emphasis_mark(style).map(|symbol| Emphasis {
                    symbol,
                    color: color(style, "text-emphasis-color"),
                    under: longhands::raw(style, "text-emphasis-position").starts_with("under"),
                    left: longhands::raw(style, "text-emphasis-position").split_whitespace().any(|position| position == "left"),
                });
            }
            if let Some(value) = values.get("text-decoration-skip-ink") {
                self.skip = match value.as_str() { "none" => Skip::None, "all" => Skip::All, _ => Skip::Auto };
            }
        }
        let lines = [style.underline, style.overline, style.line_through];
        if style.display_contents || !lines.contains(&Some(true)) { return self; }
        let size = style.font_size.unwrap_or(16.);
        let length = |key| {
            let value = style.longhands.as_ref()?.get(key)?;
            let (px, percent) = crate::style::pixel_percentage(value)?;
            Some(px.unwrap_or_default() + percent.unwrap_or_default() * size / 100.)
        };
        let thickness = if longhands::raw(style, "text-decoration-thickness") == "from-font" {
            face.underline_thickness.map(|w| w * size / face.units_per_em)
        } else { length("text-decoration-thickness") }.unwrap_or(size / 14.).max(1.);
        let pattern = match longhands::raw(style, "text-decoration-style") {
            "double" => Pattern::Double, "dotted" => Pattern::Dotted, "dashed" => Pattern::Dashed,
            "wavy" => Pattern::Wavy, _ => Pattern::Solid,
        };
        let layers = Arc::make_mut(self.layers.get_or_insert_with(Default::default));
        for (enabled, kind) in lines.into_iter().zip([META_UNDERLINE, META_OVERLINE, META_LINE_THROUGH]) {
            if enabled != Some(true) { continue; }
            let offset = match kind {
                META_UNDERLINE => length("text-underline-offset").unwrap_or_else(|| (thickness * 0.5).ceil().max(1.)),
                META_OVERLINE => -face.ascent * size / face.units_per_em,
                _ => -size * 0.3,
            };
            layers.push(Layer { kind, offset, thickness,
                color: color(style, "text-decoration-color"), pattern });
        }
        self
    }

    pub fn extents(&self, top: &mut f32, bottom: &mut f32) {
        if let Some(layers) = &self.layers {
            for layer in layers.iter() {
                *top = top.min(layer.offset - layer.thickness);
                *bottom = bottom.max(layer.offset + layer.thickness * 3.);
            }
        }
    }

    pub fn collect(&self, strokes: &mut Vec<Stroke>, active: &mut Vec<usize>, x: Range<f32>, baseline: f32,
                   scale: f32, economy: bool) {
        let Some(layers) = &self.layers else { active.clear(); return };
        for (i, layer) in layers.iter().enumerate() {
            let y = (baseline + layer.offset * scale).floor();
            let thick = (layer.thickness * scale).round().max(1.);
            if let Some(prior) = active.get(i).and_then(|&k| strokes.get_mut(k)) {
                if prior.layer == *layer && prior.skip == self.skip && prior.y == y && (prior.x.end - x.start).abs() < 0.01 {
                    prior.x.end = x.end;
                    continue;
                }
            }
            active.truncate(i);
            active.push(strokes.len());
            strokes.push(Stroke { x: x.clone(), y, thick, layer: *layer, skip: self.skip,
                color: if economy { crate::paint::print_economy_color(layer.color) } else { layer.color },
                gaps: Vec::new(), ink_min: i32::MAX, ink_max: i32::MIN });
        }
        active.truncate(layers.len());
    }
}

pub(super) fn metrics_at(ranges: &[(Range<usize>, Run)], pos: usize) -> Option<&Run> {
    let index = ranges.partition_point(|(range, _)| range.end <= pos);
    ranges.get(index).filter(|(range, _)| range.contains(&pos)).map(|(_, style)| style)
}

pub(super) struct Stroke {
    x: Range<f32>, y: f32, thick: f32, layer: Layer, skip: Skip, color: [u8; 4],
    gaps: Vec<Range<i32>>, ink_min: i32, ink_max: i32,
}

impl Stroke {
    pub fn observe(&mut self, x: i32, y: i32, ideograph: bool) {
        if self.skip == Skip::None || self.skip == Skip::Auto && ideograph || self.layer.kind == META_LINE_THROUGH { return; }
        let extent = if self.layer.pattern == Pattern::Double { 3. } else { 1. };
        if y as f32 >= self.y - 1. && (y as f32) < self.y + self.thick * extent + 1.
            && x as f32 >= self.x.start && (x as f32) < self.x.end {
            self.ink_min = self.ink_min.min(x);
            self.ink_max = self.ink_max.max(x);
        }
    }

    pub fn finish_glyph(&mut self) {
        if self.ink_min <= self.ink_max {
            let space = self.thick.ceil().clamp(1., 13.) as i32;
            self.gaps.push(self.ink_min.saturating_sub(space)..self.ink_max.saturating_add(space + 1));
            self.ink_min = i32::MAX;
            self.ink_max = i32::MIN;
        }
    }

    pub fn paint(self, pixmap: &mut tiny_skia::Pixmap, clip: Option<(f32, f32, f32, f32)>, mask: Option<&tiny_skia::Mask>) {
        if self.color[3] == 0 { return; }
        let (left, top, right, bottom) = clip.unwrap_or((0., 0., pixmap.width() as f32, pixmap.height() as f32));
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(self.color[0], self.color[1], self.color[2], self.color[3]);
        paint.anti_alias = false;
        let draw = |pixmap: &mut tiny_skia::Pixmap, x0: f32, x1: f32, y: f32| {
            let x0 = x0.max(left).floor();
            let y0 = y.max(top);
            if let Some(rect) = tiny_skia::Rect::from_ltrb(x0,y0,x1.min(right).floor(),(y+self.thick).min(bottom)) {
                pixmap.fill_rect(rect, &paint, tiny_skia::Transform::identity(), mask);
            }
        };
        let mut gaps = self.gaps;
        gaps.sort_unstable_by_key(|r| r.start);
        let x0 = self.x.start.max(left).max(0.);
        let end = self.x.end.min(right).min(pixmap.width() as f32);
        let mut x = x0;
        let mut gap = 0;
        while x < end {
            while gap < gaps.len() && gaps[gap].end as f32 <= x { gap += 1; }
            if let Some(r) = gaps.get(gap).filter(|r| r.start as f32 <= x) { x = r.end as f32; continue; }
            let limit = gaps.get(gap).map_or(end, |r| end.min(r.start as f32));
            match self.layer.pattern {
                Pattern::Solid => draw(pixmap, x, limit, self.y),
                Pattern::Double => {
                    draw(pixmap, x, limit, self.y);
                    draw(pixmap, x, limit, self.y + 2. * self.thick);
                }
                Pattern::Dashed | Pattern::Dotted => {
                    let width = if self.layer.pattern == Pattern::Dashed { self.thick * 3. } else { self.thick };
                    let mut pos = x - (x - self.x.start).rem_euclid(width * 2.);
                    while pos < limit {
                        draw(pixmap, pos.max(x), (pos + width).min(limit), self.y);
                        pos += 2. * width;
                    }
                }
                Pattern::Wavy => {
                    for px in x as i32..limit as i32 {
                        let phase = (px as f32 - self.x.start) * std::f32::consts::FRAC_PI_2 / self.thick;
                        draw(pixmap, px as f32, px as f32 + 1., self.y + self.thick * phase.sin());
                    }
                }
            }
            x = limit;
        }
    }
}

pub(super) struct Run {
    pub style: DecorationMetrics,
    pub mark: Option<Box<ShapedMark>>,
}

impl Run {
    pub fn new(fonts: &mut FontSystem, span: &super::SpanAttrs) -> Self {
        let style = span.decoration_metrics.clone();
        let mark = style.emphasis.as_ref().and_then(|mark| ShapedMark::new(fonts, span, mark)).map(Box::new);
        Self { style, mark }
    }
}

pub(super) struct ShapedMark {
    parts: Vec<LayoutGlyph>,
    width: f32,
    size: f32,
    baseline_offset: f32,
    ink_center: (f32, f32),
    left: bool,
    pub color: [u8; 4],
}

impl ShapedMark {
    fn new(fonts: &mut FontSystem, span: &super::SpanAttrs, mark: &Emphasis) -> Option<Self> {
        use cosmic_text::{Buffer, Metrics, Shaping};
        let size = span.font_size / 2.;
        if size <= 0. { return None; }
        let metrics = Metrics::new(size, size);
        let mut attrs = span.to_attrs(0).metrics(metrics).letter_spacing(0.).word_spacing(0.);
        attrs.css_font_metrics = None;
        attrs.font_features.enable(cosmic_text::FeatureTag::new(b"ruby"));
        if attrs.font_optical_size_opt.is_some() { attrs = attrs.font_optical_size(size); }
        let mut buffer = Buffer::new(fonts, metrics);
        buffer.set_text(fonts, &mark.symbol, &attrs, Shaping::Advanced);
        buffer.shape_until_scroll(fonts, false);
        let run = buffer.layout_runs().next()?;
        let parts = run.glyphs.to_vec();
        let primary = fonts.get_font(span.font_id.unwrap_or(parts.first()?.font_id))?;
        let face = primary.rustybuzz();
        let unit = size / face.units_per_em() as f32;
        let baseline_offset = if mark.under {
            (-2. * f32::from(face.descender()) + f32::from(face.ascender())) * unit
        } else {
            -(2. * f32::from(face.ascender()) - f32::from(face.descender())) * unit
        };
        let mut ink: Option<(f32, f32, f32, f32)> = None;
        for part in &parts {
            let font = fonts.get_font(part.font_id)?;
            let face = font.rustybuzz();
            let Some(bounds) = face.glyph_bounding_box(cosmic_text::ttf_parser::GlyphId(part.glyph_id)) else { continue };
            let unit = size / face.units_per_em() as f32;
            let x = part.x + part.x_offset * size;
            let y = part.y - part.y_offset * size;
            let (l, t, r, b) = (x + f32::from(bounds.x_min)*unit, y - f32::from(bounds.y_max)*unit,
                x + f32::from(bounds.x_max)*unit, y - f32::from(bounds.y_min)*unit);
            ink = Some(ink.map_or((l,t,r,b), |(left,top,right,bottom)| (left.min(l),top.min(t),right.max(r),bottom.max(b))));
        }
        let ink_center = ink.map_or((run.line_w * 0.5, 0.), |(l,t,r,b)| ((l+r)*0.5, (t+b)*0.5));
        Some(Self { parts, width: run.line_w, size, baseline_offset, ink_center, left: mark.left, color: mark.color })
    }

    pub fn horizontal(&self, base: &LayoutGlyph) -> impl Iterator<Item=LayoutGlyph> + '_ {
        self.at(base.x + (base.w - self.width) / 2., base.y + self.baseline_offset, base.metadata)
    }

    pub fn vertical(&self, base: &LayoutGlyph, cell: (f32,f32), advance: f32) -> impl Iterator<Item=LayoutGlyph> + '_ {
        let shift = (base.font_size + self.size) / 2.;
        self.at(cell.0 + if self.left { -shift } else { shift } - self.ink_center.0,
            cell.1 + advance / 2. - self.ink_center.1, base.metadata)
    }

    fn at(&self, x: f32, y: f32, metadata: usize) -> impl Iterator<Item=LayoutGlyph> + '_ {
        self.parts.iter().cloned().map(move |mut part| {
            part.x += x;
            part.y += y;
            part.metadata = metadata;
            part
        })
    }
}
