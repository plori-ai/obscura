use super::*;

// Read the final shaped strings (including CSS transforms and generated
// content). One source node can occupy several disjoint lines or bidi runs.
impl TextEngine {
    pub(crate) fn inspect_item(
        &self, index: usize, parent: NodeId, styles: &HashMap<NodeId, LayoutStyle>,
        mut emit: impl FnMut(NodeId, &str, Rect),
    ) {
        let Some(item) = self.items.get(index) else { return };
        let owner = |byte| {
            let i = item.owner_ranges.partition_point(|r| r.start <= byte);
            i.checked_sub(1).and_then(|i| item.owner_ranges.get(i))
                .filter(|r| byte < r.end).map_or(parent, |r| r.owner)
        };
        if let Some(vertical) = &item.vertical {
            let Some(source) = item.owner_text.as_deref() else { return };
            for part in &vertical.glyphs {
                let len = part.glyph.end.saturating_sub(part.glyph.start);
                let Some(text) = source.get(part.source..part.source + len) else { continue };
                let width = part.glyph.font_size;
                emit(owner(part.source), text, Rect {
                    x: item.origin.0 + part.cell.0 - width / 2., y: item.origin.1 + part.cell.1,
                    width, height: part.advance,
                });
            }
            return;
        }
        let starts = item.owner_text.as_ref().map(|s| source_line_starts(&item.buffer, s)).unwrap_or_default();
        let mut metrics = None;
        for (line, run) in item.buffer.layout_runs().enumerate() {
            if item.line_clamp.is_some_and(|limit| line >= limit) { break; }
            let start = starts.get(run.line_i).copied().unwrap_or_default();
            let (lo, hi) = visual_line_source_bounds(item, &run, start);
            let indent = if line == 0 { item.first_line_offset } else { 0. };
            let origin = item.origin.0 + indent + line_edge_alignment_shift(item, lo, hi);
            let mut fragment: Option<(NodeId, usize, usize, Rect)> = None;
            for g in run.glyphs {
                if item.marker.is_some_and(|m| m.line_index == line && g.x + indent + g.w > m.content_end)
                    || (item.clip_fills.is_empty() && g.color_opt.is_some_and(|c| c.a() == 0)) { continue; }
                let id = owner(start + g.start);
                let Some(style) = styles.get(&id) else { continue };
                let (dx, dy) = glyph_relative_offset(&item.relative_owner_ranges, start, g.start, g.end);
                let x = origin + dx + g.x + line_advance_before_text(item, start + g.start, lo, hi);
                let (ascent, descent) = match metrics {
                    Some((last, pair)) if id == last => pair,
                    _ => {
                        let pair = self.inline_font_box_metrics(style);
                        metrics = Some((id, pair));
                        pair
                    }
                };
                let rect = Rect { x, y: item.origin.1 + run.line_y + dy - ascent,
                    width: g.w, height: ascent + descent };
                if let Some((prev, from, to, bounds)) = &mut fragment {
                    if id == *prev && g.start <= *to && g.end >= *from && bounds.y == rect.y {
                        *from = (*from).min(g.start);
                        *to = (*to).max(g.end);
                        *bounds = bounds.union(&rect);
                        continue;
                    }
                    if let Some(s) = run.text.get(*from..*to) { emit(*prev, s, *bounds); }
                }
                fragment = Some((id, g.start, g.end, rect));
            }
            if let Some((id, from, to, rect)) = fragment {
                if let Some(s) = run.text.get(from..to) { emit(id, s, rect); }
            }
        }
        if let (Some(marker), Some(buffer)) = (item.marker, &item.marker_buffer) {
            for run in buffer.layout_runs() {
                emit(parent, run.text, Rect {
                    x: item.origin.0 + marker.x, y: item.origin.1 + marker.y + run.line_top,
                    width: run.line_w, height: run.line_height,
                });
            }
        }
    }
}
