use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use cosmic_text::{fontdb, normalized_coords, CacheKey, Color, Font, GlyphRasterizer, SwashImage};
use swash::scale::ScaleContext;
use tiny_skia::{PixmapMut, PremultipliedColorU8, Transform};

use super::{draw_glyph_image, glyph_coverage};

static PLATFORM_FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();

pub(crate) fn install(platform_fonts: &Arc<usvg::fontdb::Database>) {
    if PLATFORM_FONTS.set(Arc::clone(platform_fonts)).is_ok() {
        resvg::set_text_painter(paint);
    }
}

const STRIKE_LIMIT: f32 = 256.0;
const IMAGE_BYTES: usize = 2 * 1024 * 1024;

type Settings = Arc<[([u8; 4], u32)]>;

struct Run<'a> {
    span: &'a usvg::layout::Span,
    color: Color,
    settings: Settings,
    glyphs: Vec<(CacheKey, i32, i32)>,
}

#[derive(Default)]
struct Strikes {
    database: fontdb::Database,
    faces: HashMap<(usize, u32), Option<fontdb::ID>>,
    fonts: HashMap<fontdb::ID, Arc<Font>>,
    context: Option<ScaleContext>,
    rasterizer: GlyphRasterizer,
    images: HashMap<(CacheKey, Settings), Option<SwashImage>>,
    bytes: usize,
}

thread_local! {
    static STRIKES: RefCell<Strikes> = RefCell::new(Strikes::default());
}

impl Strikes {
    fn face(&mut self, face: &usvg::fontdb::FaceInfo) -> Option<fontdb::ID> {
        let usvg::fontdb::Source::Binary(bytes) = &face.source;
        let key = ((**bytes).as_ref().as_ptr() as usize, face.index);
        let Strikes { database, faces, fonts, context, .. } = self;
        *faces.entry(key).or_insert_with(|| {
            let id = database.load_font_source(fontdb::Source::Binary(bytes.clone())).into_iter()
                .find(|&id| database.face(id).is_some_and(|candidate| candidate.index == face.index))?;
            let font = Font::new(database, id)?;
            let scaler = context.get_or_insert_with(ScaleContext::new).builder(font.as_swash()).build();
            if scaler.has_color_outlines() || scaler.has_color_bitmaps() {
                return None;
            }
            fonts.insert(id, Arc::new(font));
            Some(id)
        })
    }

    fn image(&mut self, key: CacheKey, settings: &Settings) -> Option<&SwashImage> {
        let Strikes { fonts, context, rasterizer, images, bytes, .. } = self;
        images.entry((key, Arc::clone(settings))).or_insert_with(|| {
            let font = fonts.get(&key.font_id)?;
            let coords = normalized_coords(font, settings.iter().map(|&(tag, value)| (tag, f32::from_bits(value))));
            let mut scaler = context.get_or_insert_with(ScaleContext::new).builder(font.as_swash())
                .size(f32::from_bits(key.font_size_bits)).hint(false).build();
            let image = rasterizer.render(font, &mut scaler, &coords, key)?;
            *bytes += image.data.len();
            Some(image)
        }).as_ref()
    }
}

fn paint(
    pixmap: &mut PixmapMut,
    text: &usvg::Text,
    fonts: &usvg::fontdb::Database,
    transform: Transform,
    draw_path: &mut dyn FnMut(&mut PixmapMut, &usvg::Path),
) -> bool {
    let Some(platform_fonts) = PLATFORM_FONTS.get() else { return false };
    STRIKES.with(|strikes| {
        let Ok(mut strikes) = strikes.try_borrow_mut() else { return false };
        let strikes = &mut *strikes;
        if strikes.bytes > IMAGE_BYTES {
            *strikes = Strikes::default();
        }
        let Some(runs) = runs(strikes, text, fonts, platform_fonts, transform) else { return false };
        for run in &runs {
            for path in [&run.span.overline, &run.span.underline].into_iter().flatten() {
                draw_path(pixmap, path);
            }
            draw_run(strikes, run, pixmap);
            if let Some(path) = &run.span.line_through {
                draw_path(pixmap, path);
            }
        }
        true
    })
}

fn runs<'a>(
    strikes: &mut Strikes,
    text: &'a usvg::Text,
    fonts: &usvg::fontdb::Database,
    platform_fonts: &usvg::fontdb::Database,
    transform: Transform,
) -> Option<Vec<Run<'a>>> {
    let mut runs = Vec::new();
    for span in text.layouted() {
        if !span.visible {
            continue;
        }
        if span.stroke.is_some() {
            return None;
        }
        if span.device_transform.is_some_and(|device| !same_linear(device, transform)) {
            return None;
        }
        let Some(fill) = &span.fill else {
            runs.push(Run { span, color: Color::rgba(0, 0, 0, 0), settings: Arc::from([]), glyphs: Vec::new() });
            continue;
        };
        let usvg::Paint::Color(rgb) = fill.paint() else { return None };
        let alpha = (fill.opacity().get() * 255.0).round() as u8;
        let explicit_optical_size = span.variations.iter().any(|variation| variation.tag == *b"opsz");
        let auto_optical_size = span.font_optical_sizing == usvg::FontOpticalSizing::Auto && !explicit_optical_size;
        let explicit: Vec<_> = span.variations.iter().map(|v| (v.tag, v.value.to_bits())).collect();
        let mut run = Run {
            span,
            color: Color::rgba(rgb.red, rgb.green, rgb.blue, alpha),
            settings: explicit.iter().copied().collect(),
            glyphs: Vec::new(),
        };
        let mut last = None;
        for glyph in &span.positioned_glyphs {
            if glyph.synthetic_weight().is_some() {
                return None;
            }
            let device = transform.pre_concat(glyph.transform());
            let ppem = device.sx * f32::from(glyph.units_per_em());
            let skew = device.kx.abs().max(device.ky.abs()).max((device.sy - device.sx).abs());
            if !(device.sx > 0.0) || skew > device.sx * 1e-5 || !ppem.is_finite() || ppem > STRIKE_LIMIT {
                return None;
            }
            let face = fonts.face(glyph.font)?;
            let id = strikes.face(face)?;
            let rendering = match last {
                Some((font, size, rendering)) if font == glyph.font && size == ppem => rendering,
                _ => super::svg_outline::glyph_rendering(face, ppem, platform_fonts)
                    .with_geometric_precision(span.text_rendering == usvg::TextRendering::GeometricPrecision),
            };
            last = Some((glyph.font, ppem, rendering));
            let (key, x, y) = CacheKey::new(id, glyph.id.0, ppem,
                (rendering.origin_x(device.tx), device.ty.round()), rendering.cache_key_flags());
            run.glyphs.push((key, x, y));
        }
        if auto_optical_size {
            let size = span.font_size.get().to_bits();
            run.settings = explicit.iter().copied().chain([(*b"opsz", size)]).collect();
        }
        runs.push(run);
    }
    Some(runs)
}

fn same_linear(a: Transform, b: Transform) -> bool {
    let scale = a.sx.abs().max(a.sy.abs()).max(a.kx.abs()).max(a.ky.abs());
    [a.sx - b.sx, a.sy - b.sy, a.kx - b.kx, a.ky - b.ky].iter().all(|delta| delta.abs() <= scale * 1e-4)
}

fn draw_run(strikes: &mut Strikes, run: &Run, pixmap: &mut PixmapMut) {
    let (width, height) = (pixmap.width() as i32, pixmap.height() as i32);
    let pixels = pixmap.pixels_mut();
    let coverage = glyph_coverage(run.color);
    for &(key, x, y) in &run.glyphs {
        let Some(image) = strikes.image(key, &run.settings) else { continue };
        draw_glyph_image(image, run.color, Some(coverage), |gx, gy, ink| {
            let (px, py) = (x.saturating_add(gx), y.saturating_add(gy));
            if px < 0 || py < 0 || px >= width || py >= height {
                return;
            }
            let a = u32::from(ink.a()) * u32::from(run.color.a()) / 255;
            if a == 0 {
                return;
            }
            let index = (py * width + px) as usize;
            let dst = pixels[index];
            let inv = 255 - a;
            let over = |source: u8, prior: u8| (u32::from(source) * a / 255 + u32::from(prior) * inv / 255) as u8;
            pixels[index] = PremultipliedColorU8::from_rgba(
                over(run.color.r(), dst.red()),
                over(run.color.g(), dst.green()),
                over(run.color.b(), dst.blue()),
                (a + u32::from(dst.alpha()) * inv / 255) as u8,
            ).unwrap_or(dst);
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tiny_skia::{Pixmap, Transform};

    mod font_config { include!("../../tests/support/font_config.rs"); }

    fn options(device: Option<Transform>) -> usvg::Options<'static> {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_font_data(include_bytes!("../../assets/liberation-sans-bold.ttf").to_vec());
        let stroke_outline_resolver = device.map(|device|
            super::super::svg_outline::resolver(device, None, Arc::new(usvg::fontdb::Database::new())));
        usvg::Options { fontdb: Arc::new(fonts), font_family: "Liberation Sans".into(), stroke_outline_resolver, ..Default::default() }
    }

    fn render(svg: &str) -> Pixmap {
        render_on(svg, None)
    }

    fn render_on(svg: &str, device: Option<Transform>) -> Pixmap {
        super::install(&Arc::new(usvg::fontdb::Database::new()));
        let tree = usvg::Tree::from_str(svg, &options(device)).unwrap();
        let mut pixmap = Pixmap::new(320, 120).unwrap();
        resvg::render(&tree, Transform::identity(), &mut pixmap.as_mut());
        pixmap
    }

    fn outlines(svg: &str) -> Pixmap {
        outlines_on(svg, None)
    }

    fn outlines_on(svg: &str, device: Option<Transform>) -> Pixmap {
        let tree = usvg::Tree::from_str(svg, &options(device)).unwrap();
        let mut pixmap = Pixmap::new(320, 120).unwrap();
        for node in tree.root().children() {
            if let Some(bounds) = node.abs_layer_bounding_box() {
                resvg::render_node(node, Transform::from_translate(bounds.x(), bounds.y()), &mut pixmap.as_mut());
            }
        }
        pixmap
    }

    fn text(x: &str, attributes: &str, content: &str) -> String {
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="120"><text x="{x}" y="70" font-size="32" font-weight="700" fill="#315c43" {attributes}>{content}</text></svg>"##)
    }

    fn label(x: &str, attributes: &str) -> String {
        text(x, attributes, "FRESH")
    }

    #[test]
    fn fill_text_is_drawn_from_glyph_masks_at_whole_pixel_origins() {
        if font_config::rerun("inline::svg_glyphs::tests::fill_text_is_drawn_from_glyph_masks_at_whole_pixel_origins",
            &["fonts.conf"]) { return; }
        let whole = render(&label("20", ""));
        assert!(whole.pixels().iter().any(|pixel| pixel.alpha() == 255));
        assert!(whole.data() != outlines(&label("20", "")).data());
        let glyph = |x| text(x, "", "H");
        assert!(render(&glyph("20")).data() == render(&glyph("20.3")).data());
        assert!(outlines(&glyph("20")).data() != outlines(&glyph("20.3")).data());
    }

    #[test]
    fn a_face_found_by_family_name_keeps_platform_rendering() {
        if font_config::rerun("inline::svg_glyphs::tests::a_face_found_by_family_name_keeps_platform_rendering",
            &["hintslight.conf"]) { return; }
        use super::super::{platform_fonts, render_params, svg_outline::glyph_rendering};
        let mut platform = usvg::fontdb::Database::new();
        platform_fonts::configure_svg_fonts(&mut platform);
        let platform = Arc::new(platform);
        let parse = usvg::Options {
            fontdb: Arc::clone(&platform),
            font_resolver: platform_fonts::svg_font_resolver(),
            ..Default::default()
        };
        let markup = "<svg xmlns='http://www.w3.org/2000/svg' width='200' height='40'>\
            <text y='30' font-family='Arial' font-weight='700' font-size='32'>H</text></svg>";
        let tree = usvg::Tree::from_str(markup, &parse).unwrap();
        let Some(usvg::Node::Text(text)) = tree.root().children().first() else { panic!("no text") };
        let face = tree.fontdb().face(text.layouted()[0].positioned_glyphs[0].font).unwrap();
        assert!(platform.face(face.id).is_none());
        for name in 0..80 {
            platform_fonts::named_faces(&format!("absent family {name}"));
        }
        let named = glyph_rendering(face, 32.0, &platform);
        assert_eq!(named, render_params::system_face(&face.families[0].0, 32.0, true, false));
        assert_ne!(named, render_params::unnamed_face());
        let document = options(None);
        let document_face = document.fontdb.faces().next().unwrap();
        assert_eq!(glyph_rendering(document_face, 32.0, &usvg::fontdb::Database::new()), render_params::unnamed_face());
    }

    #[test]
    fn text_inside_a_decoration_pattern_is_drawn_while_the_outer_text_draws() {
        if font_config::rerun("inline::svg_glyphs::tests::text_inside_a_decoration_pattern_is_drawn_while_the_outer_text_draws",
            &["fonts.conf"]) { return; }
        let svg = concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="120"><defs>"##,
            r##"<pattern id="p" width="12" height="12" patternUnits="userSpaceOnUse"><rect width="12" height="12" fill="#c0552f"/>"##,
            r##"<image width="12" height="12" href="data:image/svg+xml;base64,PHN2ZyB4bWxucz0naHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmcnIHdpZHRoPScxMicgaGVpZ2h0PScxMic+PHJlY3Qgd2lkdGg9JzYnIGhlaWdodD0nMTInIGZpbGw9JyMyZDRmNmInLz48L3N2Zz4="/>"##,
            r##"<text x="0" y="10" font-size="10" fill="#173638">a</text></pattern></defs>"##,
            r##"<text x="20" y="70" font-size="32" font-weight="700" fill="url(#p)" text-decoration="underline">"##,
            r##"<tspan fill="#315c43">Hb</tspan></text></svg>"##,
        );
        let pixmap = render(svg);
        assert!(pixmap.pixels().iter().any(|pixel| pixel.alpha() == 255 && pixel.red() == 0xc0));
        assert!(pixmap.pixels().iter().any(|pixel| pixel.alpha() == 255 && pixel.blue() > pixel.red().saturating_add(40)));
    }

    #[test]
    fn rotated_huge_stroked_and_rescaled_text_keep_outlines() {
        if font_config::rerun("inline::svg_glyphs::tests::rotated_huge_stroked_and_rescaled_text_keep_outlines",
            &["fonts.conf"]) { return; }
        for svg in [
            label("20", r#"transform="rotate(8 160 60)""#),
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="120"><text x="0" y="110" font-size="300" fill="#315c43">F</text></svg>"##.into(),
            label("20", r##"stroke="#a94d39" stroke-width="3""##),
        ] {
            assert!(render(&svg).data() == outlines(&svg).data(), "{svg}");
        }
        let scaled_later = Some(Transform::from_scale(1.3, 1.3));
        assert!(render_on(&label("20", ""), scaled_later).data() == outlines_on(&label("20", ""), scaled_later).data());
        let identity = Some(Transform::identity());
        assert!(render_on(&label("20", ""), identity).data() != outlines_on(&label("20", ""), identity).data());
    }
}
