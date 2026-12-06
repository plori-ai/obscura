use crate::Font;

#[derive(Clone, Copy, Debug)]
pub struct VerticalGlyph {
    pub glyph_id: u16,
    pub baseline_x: f32,
    pub baseline_y: f32,
    pub advance: f32,
}

impl Font {
    pub fn shape_upright(&self, text: &str) -> Vec<VerticalGlyph> {
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.set_direction(rustybuzz::Direction::TopToBottom);
        buffer.guess_segment_properties();
        let face = self.rustybuzz();
        let unit = 1. / face.units_per_em() as f32;
        let feature = rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"vrt2"), 1, ..);
        let shaped = rustybuzz::shape(face, &[feature], buffer);
        shaped.glyph_infos().iter().zip(shaped.glyph_positions()).map(|(info, pos)| VerticalGlyph {
            glyph_id: info.glyph_id as u16,
            baseline_x: pos.x_offset as f32 * unit,
            baseline_y: -pos.y_offset as f32 * unit,
            advance: -pos.y_advance as f32 * unit,
        }).collect()
    }
}
