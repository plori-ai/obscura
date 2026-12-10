use super::{glyph_relative_offset, line_advance_before_text, line_edge_alignment_shift, positioned_glyph, visual_line_source_bounds, InlineItem};
use cosmic_text::{LayoutGlyph, PhysicalGlyph};
use std::ops::Range;

pub(super) struct Ink<'a> {
    pub glyph: &'a LayoutGlyph,
    pub physical: PhysicalGlyph,
    pub rotation: i8,
    pub scale_x: f32,
}

pub(super) fn offset(x: i32, y: i32, rotation: i8, scale_x: f32) -> (i32, i32) {
    match rotation {
        1 => (!y, x),
        -1 => (y, !x),
        2 => ((x as f32 * scale_x).round() as i32, y),
        _ => (x, y),
    }
}

impl Ink<'_> {
    pub fn offset(&self, x: i32, y: i32) -> (i32, i32) {
        offset(x, y, self.rotation, self.scale_x)
    }
}

pub(super) fn glyphs<'a>(item: &'a InlineItem, starts: &'a [usize], bytes: Range<usize>,
    origin: (f32, f32), scale: f32) -> impl Iterator<Item = Ink<'a>> + 'a {
    let vertical_bytes = bytes.clone();
    let vertical = item.vertical.iter().flat_map(|v| &v.glyphs).filter_map(move |part| {
        vertical_bytes.contains(&part.source).then(|| Ink {
            glyph: &part.glyph, physical: positioned_glyph(&part.glyph, origin, (0., 0.), scale),
            rotation: if part.rotation == 0 && part.scale_x != 1. { 2 } else { part.rotation },
            scale_x: part.scale_x,
        })
    });
    let horizontal = item.vertical.is_none().then(|| item.buffer.layout_runs()).into_iter()
        .flatten().enumerate().flat_map(move |(index, run)| {
            let bytes = bytes.clone();
            let source = starts.get(run.line_i).copied().unwrap_or(0);
            let (start, end) = visual_line_source_bounds(item, &run, source);
            let shift = line_edge_alignment_shift(item, start, end);
            let indent = if index == 0 { item.first_line_offset } else { 0. };
            run.glyphs.iter().filter_map(move |glyph| {
                let pos = source + glyph.start;
                if !bytes.contains(&pos) || item.marker.is_some_and(|m| m.line_index == index
                    && glyph.x + indent + glyph.w > m.content_end) { return None; }
                let (x, y) = glyph_relative_offset(&item.relative_owner_ranges, source, glyph.start, glyph.end);
                let x = indent + x + shift + line_advance_before_text(item, pos, start, end);
                Some(Ink { glyph, physical: positioned_glyph(glyph, origin, (x, run.line_y + y), scale),
                    rotation: 0, scale_x: 1. })
            })
        });
    vertical.chain(horizontal)
}
