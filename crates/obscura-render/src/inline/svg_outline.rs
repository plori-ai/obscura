use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cosmic_text::{fontdb, normalized_coords, Font, GlyphRendering, Hinter, Hinting, OutlinePen};
use tiny_skia::{PathBuilder, Transform};

use super::render_params;

pub(crate) fn resolver(
    transform: Transform,
    raster_size: Option<usvg::Size>,
    platform_fonts: Arc<usvg::fontdb::Database>,
) -> usvg::StrokeOutlineResolver<'static> {
    super::svg_glyphs::install(&platform_fonts);
    let fonts = Mutex::new(OutlineFonts::default());
    usvg::StrokeOutlineResolver {
        transform,
        raster_size,
        outline: Box::new(move |database, glyph, size, variations, optical_sizing| {
            let face = database.face(glyph.font)?;
            let rendering = glyph_rendering(face, size, &platform_fonts);
            if rendering.hinting == Hinting::None {
                return None;
            }
            let mut fonts = fonts.lock().ok()?;
            let OutlineFonts { database, faces, hinter } = &mut *fonts;
            let font = faces.entry(glyph.font).or_insert_with(|| load_face(database, face)).as_ref()?;
            let auto_optical_size = optical_sizing == usvg::FontOpticalSizing::Auto
                && !variations.iter().any(|variation| variation.tag == *b"opsz");
            let variation_values = variations.iter().map(|v| (v.tag, v.value))
                .chain(auto_optical_size.then_some((*b"opsz", glyph.font_size())));
            let coords = normalized_coords(font, variation_values);
            let mut outline = SvgOutline(PathBuilder::new());
            hinter.draw(font, size, &coords, rendering, glyph.id.0, &mut outline)?;
            outline.0.finish()
        }),
    }
}

pub(crate) fn glyph_rendering(face: &usvg::fontdb::FaceInfo, size: f32, platform_fonts: &usvg::fontdb::Database) -> GlyphRendering {
    if platform_fonts.face(face.id).is_some() || super::platform_fonts::is_named_face(face) {
        render_params::system_face(
            face.families.first().map_or("", |(family, _)| family),
            size,
            face.weight.0 >= usvg::fontdb::Weight::SEMIBOLD.0,
            face.style != usvg::fontdb::Style::Normal,
        )
    } else {
        render_params::unnamed_face()
    }
}

#[derive(Default)]
struct OutlineFonts {
    database: fontdb::Database,
    faces: HashMap<usvg::fontdb::ID, Option<Font>>,
    hinter: Hinter,
}

fn load_face(database: &mut fontdb::Database, face: &usvg::fontdb::FaceInfo) -> Option<Font> {
    let usvg::fontdb::Source::Binary(bytes) = &face.source;
    let source = fontdb::Source::Binary(bytes.clone());
    let id = database.load_font_source(source).into_iter()
        .find(|&id| database.face(id).is_some_and(|candidate| candidate.index == face.index))?;
    Font::new(database, id)
}

struct SvgOutline(PathBuilder);

impl OutlinePen for SvgOutline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(cx, cy, x, y);
    }

    fn curve_to(&mut self, cx: f32, cy: f32, dx: f32, dy: f32, x: f32, y: f32) {
        self.0.cubic_to(cx, cy, dx, dy, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}
