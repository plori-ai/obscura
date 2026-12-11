use super::*;
use unicode_segmentation::UnicodeSegmentation;

struct Segment {
    start: usize,
    end: usize,
    leading: f32,
    trailing: f32,
    baseline: f32,
    line: usize,
    level: u8,
}

pub(super) struct RangeGeometry {
    vertical: bool,
    offsets: HashMap<NodeId, Vec<(usize, usize)>>,
    segments: Vec<Segment>,
}

impl RangeGeometry {
    fn new(item: &InlineItem, source: &str, boundaries: Vec<CaretBoundary>) -> Self {
        let mut offsets = HashMap::<NodeId, Vec<(usize, usize)>>::new();
        for boundary in boundaries {
            offsets.entry(boundary.node).or_default().push((boundary.offset, boundary.byte));
        }
        let mut segments = Vec::new();
        if let Some(vertical) = &item.vertical {
            for part in &vertical.glyphs {
                let len = part.glyph.end.saturating_sub(part.glyph.start);
                let Some(text) = source.get(part.source..part.source.saturating_add(len)) else { continue };
                let count = text.graphemes(true).count() as f32;
                let origin = item.origin.1 + part.cell.1;
                for (i,(byte,grapheme)) in text.grapheme_indices(true).enumerate() {
                    segments.push(Segment { start: part.source + byte, end: part.source + byte + grapheme.len(),
                        leading: origin + i as f32 * part.advance / count,
                        trailing: origin + (i+1) as f32 * part.advance / count,
                        baseline: item.origin.0 + part.cell.0, line: part.cell.0.to_bits() as usize, level: part.glyph.level.number() });
                }
            }
            segments.sort_by_key(|s| (s.start,s.end));
            segments.dedup_by_key(|s| (s.start,s.end));
            return Self { offsets, segments, vertical: true };
        }
        Self::append_segments(&mut segments, item, source, 0, source.len());
        segments.sort_by_key(|s| (s.start, s.end));
        Self { offsets, segments, vertical: false }
    }

    fn append_segments(segments: &mut Vec<Segment>, item: &InlineItem, source: &str, offset: usize, visible_end: usize) {
        let starts = source_line_starts(&item.buffer, source);
        for (line, run) in item.buffer.layout_runs().enumerate() {
            if item.line_clamp.is_some_and(|limit| line >= limit) { break; }
            let Some(&start) = starts.get(run.line_i) else { continue; };
            let (line_start, end) = visual_line_source_bounds(item, &run, start);
            let indent = if line == 0 { item.first_line_offset } else { 0.0 };
            let origin = item.origin.0 + indent + line_edge_alignment_shift(item, line_start, end);
            for cluster in run.glyphs.chunk_by(|a, b| a.start == b.start && a.end == b.end) {
                let first = &cluster[0];
                let Some(text) = run.text.get(first.start..first.end) else { continue; };
                if text.is_empty() { continue; }
                let relative = glyph_relative_offset(&item.relative_owner_ranges, start, first.start, first.end);
                let x = origin + relative.0 + line_advance_before_text(item, start + first.start, line_start, end);
                let left = cluster.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
                let right = cluster.iter().map(|g| g.x + g.w).fold(f32::NEG_INFINITY, f32::max);
                let (from, to) = if first.level.is_rtl() { (right, left) } else { (left, right) };
                let to = if start + first.start >= visible_end { from } else { to };
                let count = text.graphemes(true).count() as f32;
                for (i, (byte, grapheme)) in text.grapheme_indices(true).enumerate() {
                    let byte = start + first.start + byte;
                    segments.push(Segment {
                        start: offset + byte, end: offset + byte + grapheme.len(),
                        leading: x + from + (to - from) * (i as f32 / count),
                        trailing: x + from + (to - from) * ((i + 1) as f32 / count),
                        baseline: item.origin.1 + run.line_y + relative.1,
                        line, level: first.level.number(),
                    });
                }
            }
        }
    }

    fn rects(&self, node: NodeId, start: usize, end: usize, ascent: f32, descent: f32) -> Vec<Rect> {
        let Some(offsets) = self.offsets.get(&node) else { return Vec::new(); };
        let Some(&(_, first)) = offsets.first() else { return Vec::new(); };
        let last = offsets.last().unwrap().1;
        if first == last { return Vec::new(); }
        let lo = offsets.partition_point(|&(offset, _)| offset <= start).saturating_sub(1);
        let hi = offsets.partition_point(|&(offset, _)| offset < end).min(offsets.len() - 1);
        let from = offsets[lo].1;
        let to = offsets[hi].1;
        let box_start = |baseline: f32| baseline - if self.vertical { (ascent + descent) / 2. } else { ascent };
        let physical = |r: Rect| if self.vertical { Rect { x:r.y,y:r.x,width:r.height,height:r.width } } else { r };
        if start == end || from == to {
            let at = self.segments.partition_point(|s| s.end <= from);
            let next = self.segments.get(at).filter(|s| s.start <= from && s.start < last);
            let prev = at.checked_sub(1).and_then(|i| self.segments.get(i))
                .filter(|s| s.end == from && s.end > first);
            let Some((s, x)) = next.map(|s| (s, s.leading)).or_else(|| prev.map(|s| (s, s.trailing))) else {
                return Vec::new();
            };
            return vec![physical(Rect { x, y: box_start(s.baseline), width: 0., height: ascent + descent })];
        }
        let mut rects: Vec<Rect> = Vec::new();
        let mut previous = None;
        let at = self.segments.partition_point(|s| s.end <= from);
        for s in self.segments[at..].iter().take_while(|s| s.start < to) {
            let rect = Rect { x: s.leading.min(s.trailing), y: box_start(s.baseline),
                width: (s.trailing - s.leading).abs(), height: ascent + descent };
            if let Some(last) = rects.last_mut() {
                if previous == Some((s.line, s.level)) && last.y == rect.y
                    && rect.x <= last.x + last.width + 0.01 && last.x <= rect.x + rect.width + 0.01 {
                    *last = last.union(&rect);
                    continue;
                }
            }
            previous = Some((s.line, s.level));
            rects.push(rect);
        }
        for rect in &mut rects {
            (rect.x, rect.width) = super::text_fragment_extent(rect.x, rect.x + rect.width);
        }
        if self.vertical { for rect in &mut rects { *rect = physical(*rect); } }
        rects
    }
}

impl TextEngine {
    pub(crate) fn word_range_rects(&self, items: &[usize], node: NodeId, raw: &str, style: &LayoutStyle,
        start: usize, end: usize) -> Vec<Rect> {
        let Some(first) = items.first().and_then(|&id| self.items.get(id)) else { return Vec::new() };
        let map = first.range_geometry.get_or_init(|| {
            let mut offsets = Vec::new();
            let mut last_space = !first.buffer.lines.first().is_some_and(|line| line.text().starts_with(' '));
            let source = normalize_text(raw, style.text_transform.unwrap_or(TextTransform::None), style.text_language,
                crate::WhiteSpace::Normal, &mut last_space, |byte, utf16| offsets.push((utf16, byte)));
            let mut segments = Vec::new();
            let mut pos = 0;
            for (n, &index) in items.iter().enumerate() {
                let item = &self.items[index];
                let Some(line) = item.buffer.lines.first() else { continue };
                let text = line.text();
                if !source[pos..].starts_with(text) { continue; }
                let end = self.word_visible_end(item, items.get(n + 1).copied(), text);
                RangeGeometry::append_segments(&mut segments, item, text, pos, end);
                pos += text.len();
            }
            segments.sort_by_key(|s| (s.start, s.end));
            Box::new(RangeGeometry { offsets: HashMap::from([(node, offsets)]), segments, vertical: false })
        });
        let (ascent, descent) = self.inline_font_box_metrics(style);
        map.rects(node, start, end, ascent, descent)
    }

    pub(crate) fn text_range_rects(&self, index: usize, parent: NodeId, tree: &DomTree,
        styles: &HashMap<NodeId, LayoutStyle>, node: NodeId, start: usize, end: usize) -> Option<Vec<Rect>> {
        let item = self.items.get(index)?;
        let map = item.range_geometry.get_or_init(|| {
            let (source, boundaries) = self.caret_source(index, parent, tree, styles).unwrap_or_default();
            Box::new(RangeGeometry::new(item, &source, boundaries))
        });
        if !map.offsets.contains_key(&node) { return None; }
        let style = tree.with_node(node, |n| n.parent).flatten()
            .and_then(|id| styles.get(&id)).or_else(|| styles.get(&parent))?;
        let (ascent, descent) = self.inline_font_box_metrics(style);
        Some(map.rects(node, start, end, ascent, descent))
    }
}
