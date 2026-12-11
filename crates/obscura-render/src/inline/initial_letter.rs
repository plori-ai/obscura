use super::*;
use swash::text::{Category, Codepoint};
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct InitialLetter {
    pub range: std::ops::Range<usize>,
    pub glyphs: Vec<cosmic_text::LayoutGlyph>,
    pub width: f32,
    pub left: f32,
    pub right: f32,
    pub bottom: f32,
    pub clearance: f32,
    pub edge: f32,
    pub baseline_shift: f32,
    pub raised: f32,
    pub rtl: bool,
}

fn punctuation(grapheme: &str) -> bool {
    grapheme.chars().next().is_some_and(|ch| matches!(ch.category(),
        Category::OpenPunctuation | Category::ClosePunctuation | Category::InitialPunctuation
        | Category::FinalPunctuation | Category::OtherPunctuation))
}

fn selected(text: &str) -> Option<std::ops::Range<usize>> {
    let mut units = text.grapheme_indices(true).peekable();
    while units.peek().is_some_and(|(_, s)| matches!(*s, " " | "\t")) { units.next(); }
    let start = units.peek()?.0;
    while units.peek().is_some_and(|(_, s)| punctuation(s)) { units.next(); }
    let (_, letter) = units.next()?;
    if letter.chars().next()?.is_whitespace() { return None; }
    while units.peek().is_some_and(|(_, s)| punctuation(s)) { units.next(); }
    Some(start..units.peek().map_or(text.len(), |(offset, _)| *offset))
}

fn cap_ratio(system: &FontSystem, attrs: &SpanAttrs) -> f32 {
    let db = system.db();
    let family = [cosmic_text::fontdb::Family::Name(&attrs.family.internal)];
    let id = attrs.font_id.or_else(|| db.query(&cosmic_text::fontdb::Query {
        families: &family, weight: Weight(attrs.weight), ..Default::default()
    }));
    id.and_then(|id| db.with_face_data(id, |data, index| {
        let face = cosmic_text::ttf_parser::Face::parse(data, index).ok()?;
        let cap = face.capital_height().filter(|cap| *cap > 0)
            .or_else(|| face.glyph_bounding_box(face.glyph_index('H')?).map(|bbox| bbox.y_max))?;
        Some(f32::from(cap) / f32::from(face.units_per_em()))
    }).flatten()).filter(|cap| *cap > 0.0).unwrap_or(0.7)
}

fn apply_style(attrs: &mut SpanAttrs, character: Option<char>, pseudo: &LayoutStyle, base: &LayoutStyle, families: &HashMap<String, LoadedFamily>) {
    if let Some(color) = pseudo.foreground_rgba() { attrs.color = color; }
    let weight = crate::style::computed_font_weight(pseudo.font_weight.as_deref(), attrs.weight);
    let italic = pseudo.font_style_italic.unwrap_or(attrs.italic);
    let mut face = None;
    if pseudo.font_size.is_some() || pseudo.font_family.is_some() || pseudo.line_height.is_some()
        || weight != attrs.weight || italic != attrs.italic {
        let font = if let Some(name) = pseudo.font_family.as_deref() {
            resolve_loaded_font(Some(name), weight, italic, families)
        } else {
            families.get(attrs.family.registered.as_ref())
                .and_then(|family| select_loaded_face(family, weight, italic, 100.0, character))
                .unwrap_or_else(|| resolve_loaded_font(Some(&attrs.family.internal), weight, italic, families))
        };
        let old_size = attrs.font_size;
        attrs.font_size = pseudo.font_size.unwrap_or(old_size);
        let mut metrics_style = LayoutStyle { font_size: Some(attrs.font_size), line_height: pseudo.line_height.or(base.line_height), ..Default::default() };
        if metrics_style.line_height.is_none() && attrs.font_size == old_size {
            metrics_style.line_height = Some(crate::LineHeight::Px(attrs.line_height));
        }
        attrs.font_strut = font_strut(&metrics_style, &font);
        attrs.line_height = used_line_height_for_font(&metrics_style, &font);
        face = Some(font.metrics);
        attrs.weight = weight;
        attrs.italic = italic;
        attrs.family = font.family;
        attrs.font_id = font.font_id;
        attrs.synthetic_italic = font.synthetic_italic;
    }
    if let Some(spacing) = pseudo.letter_spacing { attrs.letter_spacing = spacing; }
    if let Some(shadow) = &pseudo.text_shadow { attrs.text_shadow = Some(shadow.clone()); }
    let face = face.unwrap_or_else(|| style_font(base, families).metrics);
    attrs.decoration_metrics = attrs.decoration_metrics.clone().with_style(pseudo, face);
}

pub(super) struct LetterBackground {
    range: std::ops::Range<usize>,
    pub rect: Option<Rect>,
}

impl LetterBackground {
    pub fn resolve(&mut self, system: &FontSystem, buffer: &Buffer, origin: (f32, f32), indent: f32) {
        self.rect = buffer.layout_runs().next().and_then(|run| {
            let mut bounds: Option<Rect> = None;
            let mut face = None;
            for glyph in run.glyphs.iter().filter(|g| self.range.contains(&g.start)) {
                if face.is_none_or(|(id, _)| id != glyph.font_id) {
                    face = font_metrics(system.db(), glyph.font_id).map(|metric| (glyph.font_id, metric));
                }
                let (ascent, descent) = fitted_font_box_metrics(glyph.font_size, face?.1);
                let x = origin.0 + indent + glyph.x;
                let y = origin.1 + run.line_y + glyph.y - ascent;
                let rect = Rect { x, y, width: glyph.w, height: ascent + descent };
                bounds = Some(match bounds { Some(prior) => prior.union(&rect), None => rect });
            }
            bounds
        });
    }
}

pub(super) fn style_spans(
    system: &mut FontSystem, spans: &mut Vec<(String, SpanAttrs)>, pseudo: &LayoutStyle,
    base: &LayoutStyle, families: &HashMap<String, LoadedFamily>, owners: &[InlineOwnerBox],
    background: &mut Option<Box<LetterBackground>>,
) -> Option<Box<InitialLetter>> {
    let text: String = spans.iter().map(|(s, _)| s.as_str()).collect();
    let mut range = selected(&text)?;
    if punctuation(&text[range.clone()]) {
        for owner in owners.iter().filter(|owner| owner.start <= range.start && owner.end > range.start) {
            range.end = range.end.min(owner.end);
        }
    }
    if crate::paint::has_background(pseudo) {
        *background = Some(Box::new(LetterBackground { range: range.clone(), rect: None }));
    }
    let value = pseudo.longhands.as_ref().and_then(|values| values.get("initial-letter"));
    let size_sink = value.and_then(|value| {
        let mut parts = value.split_ascii_whitespace();
        let size: f32 = parts.next()?.parse().ok()?;
        let sink = match parts.next() {
            None | Some("drop") => size.floor(),
            Some("raise") => 1.0,
            Some(n) => n.parse().ok()?,
        };
        Some((size, sink))
    });
    let mut start = 0;
    let mut result = Vec::with_capacity(spans.len() + 2);
    let mut letter = Vec::new();
    let mut strut = None;
    for (text, attrs) in spans.drain(..) {
        let from = range.start.saturating_sub(start).min(text.len());
        let to = range.end.saturating_sub(start).min(text.len());
        start += text.len();
        if from == to { result.push((text, attrs)); continue; }
        if from > 0 { result.push((text[..from].into(), attrs.clone())); }
        let mut styled = attrs.clone();
        apply_style(&mut styled, text[from..to].chars().next(), pseudo, base, families);
        if let Some((size, _)) = size_sink {
            let (base_cap, line_height, baseline) = *strut.get_or_insert_with(|| {
                let font = resolve_loaded_font(base.font_family.as_deref(), crate::style::used_font_weight(base),
                    base.font_style_italic.unwrap_or(false), families);
                let mut host = attrs.clone();
                host.family = font.family.clone();
                host.font_id = font.font_id;
                (cap_ratio(system, &host) * base.font_size.unwrap_or(16.0), used_line_height_for_font(base, &font),
                    font_strut(base, &font))
            });
            styled.font_size = ((base_cap + (size - 1.0) * line_height) / cap_ratio(system, &styled)).floor();
            letter.push((text[from..to].to_owned(), styled.clone()));
            styled.font_size = 0.0;
            styled.letter_spacing = 0.0;
            styled.font_strut = baseline;
            styled.line_height = line_height;
        }
        result.push((text[from..to].into(), styled));
        if to < text.len() { result.push((text[to..].into(), attrs)); }
    }
    *spans = result;
    let (size, sink) = size_sink?;
    let (_, height, baseline) = strut?;
    let raised = (size - sink).max(0.0) * height;
    let top = pseudo.margin.top + pseudo.border.top + pseudo.padding.top;
    let baseline_shift = (sink - 1.0) * height + top;
    let mut buffer = Buffer::new(system, Metrics::new(base.font_size.unwrap_or(16.0).max(1.0), height.max(1.0)));
    buffer.set_rich_text(system, letter.iter().map(|(s, a)| (s.as_str(), a.to_attrs(0))),
        &Attrs::new(), Shaping::Advanced, None);
    let run = buffer.layout_runs().next()?;
    let mut glyphs = run.glyphs.to_vec();
    let mut bottom = raised + sink * height + top;
    for g in &mut glyphs {
        g.start += range.start;
        g.end += range.start;
        if let Some(Some(descent)) = system.db().with_face_data(g.font_id, |data, i| {
            let face = cosmic_text::ttf_parser::Face::parse(data, i).ok()?;
            let bbox = face.glyph_bounding_box(cosmic_text::ttf_parser::GlyphId(g.glyph_id))?;
            Some(-f32::from(bbox.y_min) / f32::from(face.units_per_em()) * g.font_size)
        }) {
            bottom = bottom.max(raised + baseline.baseline as f32 + baseline_shift + descent);
        }
    }
    Some(Box::new(InitialLetter { range, glyphs, width: run.line_w,
        left: pseudo.margin.left + pseudo.border.left + pseudo.padding.left,
        right: pseudo.margin.right + pseudo.border.right + pseudo.padding.right,
        bottom: bottom + pseudo.padding.bottom + pseudo.border.bottom + pseudo.margin.bottom,
        clearance: 0.0, edge: 0.0, raised, baseline_shift,
        rtl: base.direction == Some(taffy::Direction::Rtl) }))
}

pub(super) struct FirstLine {
    pub styled: Option<cosmic_text::BufferLine>,
    background_metrics: Option<(f32, f32)>,
    pub background: Option<Rect>,
}

impl FirstLine {
    pub fn resolve_background(&mut self, buffer: &Buffer, origin: (f32, f32), indent: f32, initial: Option<&InitialLetter>) {
        self.background = self.background_metrics.and_then(|(ascent, descent)| {
            let run = buffer.layout_runs().next()?;
            let mut left = f32::INFINITY;
            let mut right = f32::NEG_INFINITY;
            for glyph in run.glyphs {
                if initial.is_some_and(|initial| initial.range.contains(&glyph.start)) { continue; }
                left = left.min(glyph.x);
                right = right.max(glyph.x + glyph.w);
            }
            (left < right).then_some(Rect { x: origin.0 + indent + left, y: origin.1 + run.line_y - ascent,
                width: right - left, height: ascent + descent })
        });
    }
}

pub(super) fn first_line(
    spans: &[(String, SpanAttrs)], pseudo: &LayoutStyle, base: &LayoutStyle,
    families: &HashMap<String, LoadedFamily>, buffer: &Buffer,
) -> Option<Box<FirstLine>> {
    let mut line = buffer.lines.first()?.clone();
    let mut attrs = line.attrs_list().clone();
    let mut start = 0;
    for (text, old) in spans {
        let end = (start + text.len()).min(line.text().len());
        if start < end {
            let mut styled = old.clone();
            apply_style(&mut styled, text.chars().next(), pseudo, base, families);
            if old.color != base.foreground_rgba().unwrap_or([0, 0, 0, 255]) { styled.color = old.color; }
            let original = attrs.get_span(start);
            let variation_index = metadata_variation(original.metadata).map_or(0, |i| i + 1);
            if styled != *old {
                let mut updated = styled.to_attrs(variation_index);
                updated.shaping_section = original.shaping_section;
                attrs.add_span(start..end, &updated);
            }
        }
        start = end;
        if end == line.text().len() { break; }
    }
    let styled = line.set_attrs_list(attrs).then_some(line);
    let background_metrics = crate::paint::has_background(pseudo).then(|| {
        let weight = crate::style::computed_font_weight(pseudo.font_weight.as_deref(), crate::style::used_font_weight(base));
        let font = resolve_loaded_font(pseudo.font_family.as_deref().or(base.font_family.as_deref()), weight,
            pseudo.font_style_italic.or(base.font_style_italic).unwrap_or(false), families);
        fitted_font_box_metrics(pseudo.font_size.or(base.font_size).unwrap_or(16.0), font.metrics)
    });
    (styled.is_some() || background_metrics.is_some()).then(|| Box::new(FirstLine { styled, background_metrics, background: None }))
}
