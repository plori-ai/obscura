use super::{InlineItem, source_line_starts};
use crate::{LayoutStyle, WritingMode, style::longhands};
use cosmic_text::{FontSystem, LayoutGlyph};
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Orientation { #[default] Mixed, Upright, Sideways, Combined }

impl Orientation {
    pub fn from_style(s: &LayoutStyle) -> Self {
        if s.longhands.is_none() { return Self::Mixed; }
        if longhands::raw(s, "text-combine-upright") == "all" { return Self::Combined; }
        match longhands::raw(s, "text-orientation") {
            "upright" => Self::Upright, "sideways" => Self::Sideways, _ => Self::Mixed,
        }
    }
}

pub(super) struct VerticalGlyph {
    pub source: usize,
    pub glyph: LayoutGlyph,
    pub rotation: i8,
    pub scale_x: f32,
    pub advance: f32,
    pub cell: (f32,f32),
}

struct Cluster {
    glyphs: Vec<VerticalGlyph>,
    advance: f32,
    line_height: f32,
    new_line: bool,
}

pub(super) struct Vertical {
    mode: WritingMode,
    spans: Vec<(Range<usize>, Orientation, f32)>,
    clusters: Vec<Cluster>,
    pub glyphs: Vec<VerticalGlyph>,
    pub size: (f32,f32),
    key: Option<(u32,u32)>,
    wrap_width: Option<Option<u32>>,
    rtl: bool,
}

impl Vertical {
    pub fn new(style: &LayoutStyle, spans: Vec<(Range<usize>, Orientation, f32)>) -> Self {
        Self { mode: style.writing_mode.unwrap_or_default(), rtl: style.direction == Some(taffy::Direction::Rtl),
            spans, clusters: Vec::new(), glyphs: Vec::new(), size: (0.,0.), key: None, wrap_width: None }
    }

    pub fn shaped_at(&self, width: Option<f32>) -> bool {
        self.wrap_width == Some(width.map(f32::to_bits))
    }

    pub fn reshaped(&mut self, width: Option<f32>) {
        self.wrap_width = Some(width.map(f32::to_bits));
        self.clusters.clear();
        self.key = None;
    }

    fn shape(&mut self, item: &InlineItem, fonts: &mut FontSystem) {
        let source = item.owner_text.as_deref().unwrap_or("");
        let starts = source_line_starts(&item.buffer, source);
        let mut alternates = HashMap::new();
        for (index, run) in item.buffer.layout_runs().enumerate() {
            let start = starts.get(run.line_i).copied().unwrap_or(0);
            let mut remaining = run.glyphs;
            let mut new_line = index > 0;
            let mut marker_index = 0;
            while let Some((g, tail)) = remaining.split_first() {
                let source_start = start + g.start;
                let mut text = source.get(source_start..start+g.end).unwrap_or("");
                if text == "\u{ad}" && g.w == 0. { remaining = tail; continue; }
                let hyphen = (text == "\u{ad}").then(|| hyphenation_marker(item, run.line_i, g.start, marker_index)).flatten();
                marker_index = if hyphen.is_some() { marker_index + 1 } else { 0 };
                if let Some(marker) = &hyphen { text = marker.as_str(); }
                let index = self.spans.partition_point(|(r,_,_)| r.end <= source_start);
                let span = self.spans.get(index);
                let orientation = span.map_or(Orientation::Mixed, |v| v.1);
                let native_vertical = |c: char| matches!(c, '\u{1800}'..='\u{18af}' | '\u{a840}'..='\u{a87f}' | '\u{11660}'..='\u{1167f}');
                let native_rotation = text.chars().next().is_some_and(native_vertical) ||
                    text.chars().all(char::is_whitespace) && source.get(..source_start).and_then(|s| s.chars().next_back()).is_some_and(native_vertical);

                let size = g.font_size;
                let mut glyphs = Vec::new();
                let advance;
                let normalized = |g: &LayoutGlyph| { let mut g = g.clone(); g.x = 0.; g.y = 0.; g };
                let face = fonts.get_font(g.font_id);
                let center = face.as_ref().map_or(size * 0.3, |f| {
                    let face = f.rustybuzz();
                    (f32::from(face.ascender()) + f32::from(face.descender())) * size * 0.5 / face.units_per_em() as f32
                });
                let primary_center = span.map_or(center, |v| v.2);
                let sideways_mode = matches!(self.mode, WritingMode::SidewaysLr | WritingMode::SidewaysRl);
                if !sideways_mode && orientation == Orientation::Combined {
                    let end = span.unwrap().0.end;
                    let count = 1 + tail.iter().take_while(|g| start + g.start < end).count();
                    let cluster = &remaining[..count];
                    let width: f32 = cluster.iter().map(|g| g.w).sum();
                    let scale_x = (size * 1.1 / width.max(1.)).min(1.);
                    let mut x = -width * scale_x / 2.;
                    for part in cluster {
                        let mut glyph = normalized(part);
                        glyph.x = x;
                        glyph.y = (size * 0.5 + center).ceil();
                        glyphs.push(VerticalGlyph { source: start+part.start, glyph, rotation: 0, scale_x, advance:size, cell:(0.,0.) });
                        x += part.w * scale_x;
                    }
                    remaining = &remaining[count..];
                    advance = size;
                } else {
                    let vo = text.chars().next().map(unicode_vo::char_orientation);
                    let mut upright = !sideways_mode && !native_rotation && (orientation == Orientation::Upright || orientation == Orientation::Mixed
                        && matches!(vo, Some(unicode_vo::Orientation::Upright | unicode_vo::Orientation::TransformedOrUpright | unicode_vo::Orientation::TransformedOrRotated)));
                    let mut step = 0.;
                    if upright {
                        let vertical = alternates.entry((g.font_id, text.to_owned())).or_insert_with(|| {
                            face.as_ref().map_or_else(Vec::new, |f| f.shape_upright(text))
                        });
                        upright = !vertical.is_empty() && !(vo == Some(unicode_vo::Orientation::TransformedOrRotated)
                            && orientation == Orientation::Mixed && vertical.len() == 1 && vertical[0].glyph_id == g.glyph_id);
                        if upright {
                            for part in vertical.iter() {
                                let mut glyph = normalized(g);
                                glyph.glyph_id = part.glyph_id;
                                glyph.x = part.baseline_x * size + center.round() - primary_center;
                                glyph.y = step + part.baseline_y * size;
                                glyph.x_offset = 0.; glyph.y_offset = 0.;
                                let em = part.advance * size;
                                glyphs.push(VerticalGlyph { source: source_start, glyph, rotation: 0, scale_x: 1., advance:em, cell:(0.,0.) });
                                step += em;
                            }
                        }
                    }
                    if !upright {
                        let mut glyph = normalized(g);
                        let rotation = if self.mode == WritingMode::SidewaysLr { -1 } else { 1 };
                        glyph.x = -center * rotation as f32;
                        glyph.y = if rotation < 0 { g.w } else { 0. };
                        step = g.w;
                        glyphs.push(VerticalGlyph { source: source_start, glyph, rotation, scale_x:1., advance:step, cell:(0.,0.) });
                    }
                    remaining = if upright && hyphen.is_none() {
                        &tail[tail.iter().take_while(|next| next.start == g.start && next.end == g.end).count()..]
                    } else { tail };
                    advance = step;
                }
                self.clusters.push(Cluster { glyphs, advance, line_height:run.line_height, new_line });
                new_line = false;
            }
        }
    }

    pub fn layout(&mut self, item: &InlineItem, fonts: &mut FontSystem, inline: Option<f32>, block: Option<f32>) {
        let key = (inline.unwrap_or(f32::INFINITY).to_bits(),block.unwrap_or_default().to_bits());
        if self.key == Some(key) { return; }
        if self.clusters.is_empty() { self.shape(item, fonts); }
        let mut columns = Vec::new();
        let mut start = 0;
        let (mut advance,mut thickness) = (0.,0f32);
        for (i,c) in self.clusters.iter().enumerate() {
            if i > start && c.new_line {
                columns.push((start..i,advance,thickness)); start=i; advance=0.; thickness=0.;
            }
            advance += c.advance;
            thickness = thickness.max(c.line_height);
        }
        if start < self.clusters.len() { columns.push((start..self.clusters.len(),advance,thickness)); }
        self.size = (columns.iter().map(|c| c.2).sum(), columns.iter().map(|c| c.1).fold(0., f32::max));
        let (reverse_block, reverse_inline) = self.mode.reversed_axes(self.rtl);
        let mut edge = if reverse_block { block.unwrap_or(self.size.0) } else { 0. };
        self.glyphs.clear();
        for (range,used,thick) in columns {
            let x = edge + if reverse_block { -thick * 0.5 } else { thick * 0.5 };
            let mut y = if reverse_inline { inline.unwrap_or(used) } else { 0. };
            edge += if reverse_block { -thick } else { thick };
            for c in &self.clusters[range] {
                if reverse_inline { y -= c.advance; }
                for part in &c.glyphs {
                    let mut glyph = part.glyph.clone();
                    glyph.x += x; glyph.y += y;
                    self.glyphs.push(VerticalGlyph { glyph, source:part.source, rotation:part.rotation, cell:(x,y),
                        scale_x:part.scale_x, advance:part.advance });
                }
                if !reverse_inline { y += c.advance; }
            }
        }
        self.key = Some(key);
    }
}

fn hyphenation_marker(item: &InlineItem, line: usize, offset: usize, index: usize) -> Option<String> {
    let attrs = item.buffer.lines.get(line)?.attrs_list().get_span(offset);
    let marker = match &attrs.css_hyphenation {
        cosmic_text::CssHyphenation::Character(text) => text.as_ref(),
        _ => "\u{2010}",
    };
    marker.chars().nth(index).map(String::from)
}

#[cfg(test)]
mod tests {
    #[test]
    fn word_items_retain_the_resolved_dimensions_for_vertical_paint() {
        for mode in ["vertical-rl", "vertical-lr", "sideways-lr"] {
            let tree = obscura_dom::parse_html(&format!(
                "<main id='box' style='writing-mode:{mode};width:180px;height:140px'>north<i style='display:inline-block;width:8px;height:12px'></i><div></div></main>"
            ));
            let layout = crate::layout_dom(&tree, (240., 180.));
            let text = tree.children(tree.get_element_by_id("box").unwrap())[0];
            let indices = &layout.word_ifc_items[&text];
            assert_eq!(indices.len(), 1);
            let rect = layout.text_runs[&text][0].0;
            let item = &layout.text_engine.items[indices[0]];
            let vertical = item.vertical.as_ref().unwrap();
            assert_eq!(vertical.key, Some((rect.height.to_bits(), rect.width.to_bits())), "{mode}");
        }
    }
}
