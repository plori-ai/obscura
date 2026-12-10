use tiny_skia::draw_observer::Draw;
use tiny_skia::{
    FillRule, Mask, Paint, Path, PixmapMut, PixmapPaint, PixmapRef, Rect, Stroke, Transform,
};

#[cfg(feature = "skia")]
pub(crate) mod skia;

#[derive(Clone, Copy)]
pub(crate) enum Class {
    Fills,
    Borders,
    LinearGradients,
    RadialGradients,
    #[cfg(feature = "skia")]
    ConicGradients,
    Patterns,
    Images,
    #[cfg(feature = "skia")]
    ColorFilters,
    #[cfg(feature = "skia")]
    Blur,
    #[cfg(feature = "skia")]
    DropShadow,
    #[cfg(feature = "skia")]
    BoxShadow,
    Blend,
    #[cfg(feature = "skia")]
    ClipsMasks,
    #[cfg(feature = "skia")]
    Glyphs,
    Canvas,
    #[cfg(feature = "skia")]
    SvgPaths,
}

#[cfg(feature = "skia")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Backend {
    TinySkia,
    Skia,
}

#[cfg(feature = "skia")]
impl Class {
    pub(crate) fn backend(self) -> Backend {
        static SELECTED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        let enabled = *SELECTED.get_or_init(|| {
            skia_safe::graphics::init();
            let configured = std::env::var("OBSCURA_RASTER_SKIA").ok();
            let classes = configured
                .as_deref()
                .or(option_env!("OBSCURA_RASTER_SKIA_DEFAULT"))
                .unwrap_or("color-filters,canvas");
            classes.split(',').fold(0, |mask, name| {
                let class = match name.trim() {
                    "fills" => Self::Fills,
                    "borders" => Self::Borders,
                    "linear-gradients" => Self::LinearGradients,
                    "radial-gradients" => Self::RadialGradients,
                    "conic-gradients" => Self::ConicGradients,
                    "patterns" => Self::Patterns,
                    "images" => Self::Images,
                    "color-filters" => Self::ColorFilters,
                    "blur" => Self::Blur,
                    "drop-shadow" => Self::DropShadow,
                    "box-shadow" => Self::BoxShadow,
                    "blend" => Self::Blend,
                    "clips-masks" => Self::ClipsMasks,
                    "glyphs" => Self::Glyphs,
                    "canvas" => Self::Canvas,
                    "svg-paths" => Self::SvgPaths,
                    "all" => return u32::MAX,
                    _ => return mask,
                };
                mask | 1 << class as u8
            })
        });
        if enabled & (1 << self as u8) != 0 {
            Backend::Skia
        } else {
            Backend::TinySkia
        }
    }
}

pub(crate) fn svg_paths<T>(draw: impl FnOnce() -> T) -> T {
    #[cfg(feature = "skia")]
    if Class::SvgPaths.backend() == Backend::Skia {
        return skia_svg_paths(draw);
    }
    draw()
}

#[cfg(feature = "skia")]
fn skia_svg_paths<T>(draw: impl FnOnce() -> T) -> T {
    resvg::with_path_painter(
        |dest, path, paint, rule, transform| skia::svg_fill_path(dest, path, paint, rule, transform).is_some(),
        |dest, path, paint, stroke, transform| skia::svg_stroke_path(dest, path, paint, stroke, transform).is_some(),
        draw,
    )
}

#[inline]
pub(crate) fn fill_rect(
    _class: Class,
    dest: &mut PixmapMut<'_>,
    rect: Rect,
    paint: &Paint<'_>,
    transform: Transform,
    clip: Option<&Mask>,
) {
    if crate::recording::observe_raster(dest.as_ref(), Draw::Rect(rect, paint, transform, clip)) { return; }
    #[cfg(feature = "skia")]
    if _class.backend() == Backend::Skia
        && skia::fill_rect(dest, rect, paint, transform, clip).is_some()
    {
        return;
    }
    dest.fill_rect(rect, paint, transform, clip);
}

#[inline]
pub(crate) fn fill_path(
    _class: Class,
    dest: &mut PixmapMut<'_>,
    path: &Path,
    paint: &Paint<'_>,
    rule: FillRule,
    transform: Transform,
    clip: Option<&Mask>,
) {
    if crate::recording::observe_raster(dest.as_ref(), Draw::Path(path, paint, rule, transform, clip)) { return; }
    #[cfg(feature = "skia")]
    if _class.backend() == Backend::Skia
        && skia::fill_path(dest, path, paint, rule, transform, clip).is_some()
    {
        return;
    }
    dest.fill_path(path, paint, rule, transform, clip);
}

#[inline]
pub(crate) fn stroke_path(
    _class: Class,
    dest: &mut PixmapMut<'_>,
    path: &Path,
    paint: &Paint<'_>,
    stroke: &Stroke,
    transform: Transform,
    clip: Option<&Mask>,
) {
    crate::recording::observe_raster(dest.as_ref(), Draw::Stroke(path, paint, stroke, transform, clip));
    #[cfg(feature = "skia")]
    if _class.backend() == Backend::Skia
        && skia::stroke_path(dest, path, paint, stroke, transform, clip).is_some()
    {
        return;
    }
    dest.stroke_path(path, paint, stroke, transform, clip);
}

#[inline]
pub(crate) fn draw_pixmap(
    _class: Class,
    dest: &mut PixmapMut<'_>,
    at: (i32, i32),
    src: PixmapRef<'_>,
    paint: &PixmapPaint,
    transform: Transform,
    clip: Option<&Mask>,
) {
    if crate::recording::observe_raster(dest.as_ref(), Draw::Image(at.0, at.1, src, paint, transform, clip)) { return; }
    #[cfg(feature = "skia")]
    if _class.backend() == Backend::Skia
        && skia::draw_pixmap(dest, at, src, paint, transform, clip).is_some()
    {
        return;
    }
    dest.draw_pixmap(at.0, at.1, src, paint, transform, clip);
}

#[inline]
pub(crate) fn apply_mask(dest: &mut PixmapMut<'_>, mask: &Mask) {
    crate::recording::observe_raster(dest.as_ref(), Draw::Mask(mask));
    apply_mask_pixels(dest, mask);
}

pub(crate) fn apply_mask_pixels(dest: &mut PixmapMut<'_>, mask: &Mask) {
    #[cfg(feature = "skia")]
    if Class::ClipsMasks.backend() == Backend::Skia && skia::apply_mask(dest, mask).is_some() {
        return;
    }
    dest.apply_mask(mask);
}

#[cfg(test)]
mod tests {
    use tiny_skia::{Pixmap, Transform};

    fn render(svg: &str) -> Pixmap {
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
        let size = tree.size().to_int_size();
        let mut pixmap = Pixmap::new(size.width(), size.height()).unwrap();
        resvg::render(&tree, Transform::identity(), &mut pixmap.as_mut());
        pixmap
    }

    fn fnv(data: &[u8]) -> u64 {
        data.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3))
    }

    const MIXED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="40">
        <defs>
            <linearGradient id="g" x1="0" x2="1"><stop offset="0" stop-color="#d03"/><stop offset="1" stop-color="#03d"/></linearGradient>
            <clipPath id="c"><circle cx="30" cy="20" r="13.4"/></clipPath>
        </defs>
        <rect x="2.3" y="3.7" width="17.2" height="11.9" fill="url(#g)"/>
        <path d="M4 36 C 9 18, 21 42, 28 22 Q 35 6 45 30 Z" fill="#2a7" fill-opacity="0.8" fill-rule="evenodd"/>
        <path d="M3 24 Q 20 8 44 15" fill="none" stroke="#123" stroke-width="2.6" stroke-dasharray="5 2.5" stroke-linecap="round"/>
        <g opacity="0.6" clip-path="url(#c)"><rect x="16" y="6" width="28" height="28" fill="#fa0"/></g>
    </svg>"##;

    #[test]
    fn svg_paths_without_a_painter_keep_the_built_in_rasterizer() {
        assert_eq!(fnv(render(MIXED).data()), 4307009123662368186);
        let declined = resvg::with_path_painter(|_, _, _, _, _| false, |_, _, _, _, _| false, || render(MIXED));
        assert_eq!(declined.data(), render(MIXED).data());
    }

    #[cfg(feature = "skia")]
    const CURVES: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="32">
        <path d="M26.67 15.81 C26.67 21.5 22.06 26.11 16.37 26.11 C10.68 26.11 6.07 21.5 6.07 15.81 C6.07 10.12 10.68 5.51 16.37 5.51 C22.06 5.51 26.67 10.12 26.67 15.81 Z"/>
        <path d="M2.2 29.6 Q 20.3 1.4 37.7 27.1" fill="none" stroke="#000" stroke-width="1.3"/>
    </svg>"##;

    #[cfg(feature = "skia")]
    fn skia_curves() -> Vec<u8> {
        use skia_safe as s;
        let info = s::ImageInfo::new((40, 32), s::ColorType::RGBA8888, s::AlphaType::Premul, None);
        let mut surface = s::surfaces::raster(&info, None, None).unwrap();
        let canvas = surface.canvas();
        let mut paint = s::Paint::default();
        paint.set_anti_alias(true);
        let mut disc = s::PathBuilder::new();
        disc.move_to((26.67, 15.81))
            .cubic_to((26.67, 21.5), (22.06, 26.11), (16.37, 26.11))
            .cubic_to((10.68, 26.11), (6.07, 21.5), (6.07, 15.81))
            .cubic_to((6.07, 10.12), (10.68, 5.51), (16.37, 5.51))
            .cubic_to((22.06, 5.51), (26.67, 10.12), (26.67, 15.81))
            .close();
        canvas.draw_path(&disc.detach(), &paint);
        paint.set_style(s::PaintStyle::Stroke).set_stroke_width(1.3);
        let mut curve = s::PathBuilder::new();
        curve.move_to((2.2, 29.6)).quad_to((20.3, 1.4), (37.7, 27.1));
        canvas.draw_path(&curve.detach(), &paint);
        let mut pixels = vec![0; 40 * 32 * 4];
        assert!(surface.read_pixels(&info, &mut pixels, 40 * 4, (0, 0)));
        pixels
    }

    #[cfg(feature = "skia")]
    fn largest_alpha_difference(a: &[u8], b: &[u8]) -> u8 {
        a.chunks(4).zip(b.chunks(4)).map(|(a, b)| a[3].abs_diff(b[3])).max().unwrap()
    }

    #[cfg(feature = "skia")]
    #[test]
    fn svg_paths_through_skia_match_skia_edge_coverage() {
        let painted = super::skia_svg_paths(|| render(CURVES));
        assert_eq!(largest_alpha_difference(painted.data(), &skia_curves()), 0);
        assert_eq!(fnv(render(MIXED).data()), 4307009123662368186);
    }

    #[cfg(feature = "skia")]
    #[test]
    fn svg_paths_without_skia_differ_from_skia_edge_coverage() {
        let difference = largest_alpha_difference(render(CURVES).data(), &skia_curves());
        assert!(difference > 16, "{difference}");
    }

    #[cfg(feature = "skia")]
    #[test]
    fn svg_text_keeps_the_built_in_rasterizer_and_paths_beside_it_do_not() {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_font_data(include_bytes!("../assets/liberation-sans.ttf").to_vec());
        let options = usvg::Options { fontdb: std::sync::Arc::new(fonts), font_family: "Liberation Sans".into(), ..Default::default() };
        let draw = |svg: &str, painter: bool| {
            let tree = usvg::Tree::from_str(svg, &options).unwrap();
            let mut pixmap = Pixmap::new(160, 48).unwrap();
            let mut render = || resvg::render(&tree, Transform::identity(), &mut pixmap.as_mut());
            if painter { super::skia_svg_paths(render) } else { render() }
            pixmap
        };
        let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="48"><text x="6" y="34" font-size="30" text-decoration="underline"><tspan>Ag</tspan><tspan fill="#246">Qe</tspan></text></svg>"##;
        let plain = draw(text, false);
        assert!(plain.data().chunks_exact(4).filter(|p| p[3] > 0).count() > 400);
        assert_eq!(draw(text, true).data(), plain.data());
        assert_ne!(draw(CURVES, true).data(), draw(CURVES, false).data());
    }
}
