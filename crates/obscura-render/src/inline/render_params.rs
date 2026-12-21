//! Chrome's font render parameters on Linux: `ui/gfx/font_render_params_linux.cc`, Blink
//! `WebFontRenderStyle` and `FontPlatformData`, Skia `SkTypeface_fontations.cpp`.

use cosmic_text::{GlyphRendering, Hinting};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HintStyle {
    None,
    Slight,
    Medium,
    Full,
}

impl HintStyle {
    fn from_fontconfig(style: i32) -> Self {
        match style {
            0 => Self::None,
            1 => Self::Slight,
            2 => Self::Medium,
            _ => Self::Full,
        }
    }
}

/// What `GetFontRenderParamsFromFcPattern` reads.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct FontconfigSettings {
    pub antialias: Option<bool>,
    pub autohint: Option<bool>,
    /// `FC_HINT_NONE` when `hinting` is false.
    pub hint_style: Option<i32>,
    pub subpixel_rendering: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FontRenderParams {
    pub antialias: bool,
    pub autohint: bool,
    pub hint_style: HintStyle,
    pub subpixel_rendering: bool,
    pub subpixel_positioning: bool,
}

impl Default for FontRenderParams {
    /// `gfx::FontRenderParams` member defaults.
    fn default() -> Self {
        Self { antialias: true, autohint: false, hint_style: HintStyle::Medium, subpixel_rendering: false, subpixel_positioning: false }
    }
}

/// The headless shell's `--font-render-hinting` default (`headless_browser.h`).
const HEADLESS_FONT_RENDER_HINTING: HintStyle = HintStyle::Full;

const DEVICE_SCALE_FACTOR: f32 = 1.0;

impl FontRenderParams {
    pub(crate) fn from_fontconfig(settings: Option<FontconfigSettings>) -> Self {
        let mut params = Self::default();
        if let Some(settings) = settings {
            params.antialias = settings.antialias.unwrap_or(params.antialias);
            params.autohint = settings.autohint.unwrap_or(params.autohint);
            params.hint_style = settings.hint_style.map_or(params.hint_style, HintStyle::from_fontconfig);
            params.subpixel_rendering = settings.subpixel_rendering.unwrap_or(params.subpixel_rendering);
        }
        if !params.antialias {
            params.hint_style = HintStyle::Full;
            params.subpixel_rendering = false;
            params.subpixel_positioning = false;
        } else {
            params.subpixel_positioning = DEVICE_SCALE_FACTOR > 1.0;
            if params.subpixel_positioning {
                params.hint_style = HintStyle::None;
            }
        }
        params
    }

    /// `RendererPreferencesToSkiaHinting` maps any hinting to medium when antialiasing is off.
    pub(crate) fn renderer_preferences(defaults: Option<FontconfigSettings>) -> Self {
        let mut params = Self::from_fontconfig(defaults);
        params.hint_style = match (params.antialias, HEADLESS_FONT_RENDER_HINTING) {
            (_, HintStyle::None) => HintStyle::None,
            (false, _) => HintStyle::Medium,
            (true, hinting) => hinting,
        };
        params
    }

    pub(crate) fn glyph_rendering(self) -> GlyphRendering {
        let subpixel_positioning = self.hint_style != HintStyle::Full || self.subpixel_positioning;
        let hinting = match self.hint_style {
            HintStyle::None => Hinting::None,
            HintStyle::Slight => Hinting::Light,
            HintStyle::Medium | HintStyle::Full => Hinting::Normal,
        };
        GlyphRendering {
            allows_geometric_precision: self.antialias,
            hinting,
            autohint: self.autohint,
            subpixel_positioning,
            linear_advances: hinting != Hinting::Normal || self.subpixel_positioning,
        }
    }
}

/// The font service takes the size as an integer.
pub(crate) fn system_face(family: &str, size: f32, bold: bool, italic: bool) -> GlyphRendering {
    let settings = super::platform_fonts::render_settings(family, size as i32, bold, italic);
    FontRenderParams::from_fontconfig(settings).glyph_rendering()
}

pub(crate) fn unnamed_face() -> GlyphRendering {
    let defaults = super::platform_fonts::render_settings("", 0, false, false);
    GlyphRendering {
        // An unnamed face has no per-face antialiasing preference.
        allows_geometric_precision: true,
        ..FontRenderParams::renderer_preferences(defaults).glyph_rendering()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    mod font_config { include!("../../tests/support/font_config.rs"); }

    fn settings(antialias: bool, hint_style: i32, autohint: bool) -> Option<FontconfigSettings> {
        Some(FontconfigSettings { antialias: Some(antialias), autohint: Some(autohint), hint_style: Some(hint_style), subpixel_rendering: Some(false) })
    }

    #[test]
    fn system_faces_follow_the_configured_hint_style() {
        let slight = FontRenderParams::from_fontconfig(settings(true, 1, false)).glyph_rendering();
        assert_eq!(slight, GlyphRendering { allows_geometric_precision: true, hinting: Hinting::Light, autohint: false, subpixel_positioning: true, linear_advances: true });
        let none = FontRenderParams::from_fontconfig(settings(true, 0, false)).glyph_rendering();
        assert_eq!(none, GlyphRendering { allows_geometric_precision: true, hinting: Hinting::None, autohint: false, subpixel_positioning: true, linear_advances: true });
        let medium = FontRenderParams::from_fontconfig(settings(true, 2, false)).glyph_rendering();
        assert_eq!(medium, GlyphRendering { allows_geometric_precision: true, hinting: Hinting::Normal, autohint: false, subpixel_positioning: true, linear_advances: false });
        let full = FontRenderParams::from_fontconfig(settings(true, 3, true)).glyph_rendering();
        assert_eq!(full, GlyphRendering { allows_geometric_precision: true, hinting: Hinting::Normal, autohint: true, subpixel_positioning: false, linear_advances: false });
    }

    #[test]
    fn antialiasing_off_forces_full_hinting_for_system_faces_and_medium_for_web_fonts() {
        let system = FontRenderParams::from_fontconfig(settings(false, 1, false));
        assert_eq!(system.hint_style, HintStyle::Full);
        assert!(!system.glyph_rendering().subpixel_positioning);
        let web = FontRenderParams::renderer_preferences(settings(false, 1, false)).glyph_rendering();
        assert_eq!(web, GlyphRendering { allows_geometric_precision: false, hinting: Hinting::Normal, autohint: false, subpixel_positioning: true, linear_advances: false });
    }

    #[test]
    fn web_fonts_take_full_hinting_whatever_the_configuration_says() {
        for style in 0..=3 {
            let web = FontRenderParams::renderer_preferences(settings(true, style, false)).glyph_rendering();
            assert_eq!(web, GlyphRendering::default());
        }
    }

    #[test]
    fn without_fontconfig_system_faces_get_medium_hinting() {
        let rendering = FontRenderParams::from_fontconfig(None).glyph_rendering();
        assert_eq!(rendering, GlyphRendering { allows_geometric_precision: true, hinting: Hinting::Normal, autohint: false, subpixel_positioning: true, linear_advances: false });
    }

    const PROBE: &str = "AV Wa To 1,284 orders. Quarterly";

    fn shaped_width(engine: &mut super::super::TextEngine, family: &str, size: f32) -> f32 {
        shaped_width_with(engine, family, size, crate::WhiteSpace::Pre)
    }

    fn shaped_width_with(engine: &mut super::super::TextEngine, family: &str, size: f32, white_space: crate::WhiteSpace) -> f32 {
        let tree = obscura_dom::parse_html(&format!("<p id='probe'>{PROBE}</p>"));
        let node = tree.get_element_by_id("probe").unwrap();
        let mut style = crate::LayoutStyle::default();
        style.display = crate::Display::Block;
        style.font_family = Some(family.to_string());
        style.font_size = Some(size);
        style.white_space = Some(white_space);
        let item = engine.try_build(&tree, node, &std::collections::HashMap::from([(node, style)])).unwrap();
        engine.measure(item, None).0
    }

    #[test]
    fn web_font_advances_match_platform_chrome() {
        let font = super::super::WebFont {
            descriptors: None,
            ranges: None,
            data: std::sync::Arc::new(include_bytes!("../../assets/liberation-sans.ttf").to_vec()),
            family: Some("Probe".into()),
            weight: None,
            italic: None,
        };
        let mut engine = super::super::TextEngine::new_with_web_fonts(&[font]);
        // Max-content widths with this file loaded through @font-face at scale factor 1.
        #[cfg(target_os = "macos")]
        let widths = [(9.0, 133.90625), (13.0, 193.40625), (16.5, 245.484375), (17.0, 252.921875),
            (23.7, 352.59375), (28.0, 416.5625), (40.0, 595.078125), (97.0, 1443.078125)];
        #[cfg(not(target_os = "macos"))]
        let widths = [(9.0, 140.0), (13.0, 195.0), (16.5, 251.0), (17.0, 251.0), (23.7, 356.0), (28.0, 422.0), (40.0, 591.0), (97.0, 1444.0)];
        for (size, chrome) in widths {
            assert_eq!(shaped_width(&mut engine, "Probe", size), chrome, "{size}px");
            // Chrome shapes across spaces, so wrapping white space gives the same width.
            assert_eq!(shaped_width_with(&mut engine, "Probe", size, crate::WhiteSpace::Normal), chrome, "{size}px, normal white space");
        }
    }

    #[test]
    fn glyph_origins_keep_quarter_pixels_only_with_subpixel_positioning() {
        let mut engine = super::super::TextEngine::new();
        shaped_width(&mut engine, "Liberation Sans", 16.0);
        let mut glyph = engine.items[0].buffer.layout_runs().next().unwrap().glyphs[0].clone();
        glyph.x = 10.3;
        let subpixel = GlyphRendering { allows_geometric_precision: true, hinting: Hinting::Light, autohint: false, subpixel_positioning: true, linear_advances: true };
        glyph.cache_key_flags = subpixel.cache_key_flags();
        let placed = super::super::positioned_glyph(&glyph, (0.0, 0.0), (0.0, 0.0), 1.0);
        assert_eq!((placed.x, placed.cache_key.x_bin), (10, cosmic_text::SubpixelBin::One));
        glyph.cache_key_flags = GlyphRendering::default().cache_key_flags();
        let whole = super::super::positioned_glyph(&glyph, (0.0, 0.0), (0.0, 0.0), 1.0);
        assert_eq!((whole.x, whole.cache_key.x_bin), (10, cosmic_text::SubpixelBin::Zero));
    }

    #[test]
    fn glyph_images_are_cached_per_rendering() {
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_font_data(include_bytes!("../../assets/liberation-sans.ttf").to_vec());
        let id = db.faces().next().unwrap().id;
        let mut font_system = cosmic_text::FontSystem::new_with_locale_and_db("en-US".into(), db);
        let glyph = font_system.get_font(id).unwrap().as_swash().charmap().map('e');
        let mut cache = cosmic_text::SwashCache::new();
        let light = GlyphRendering { allows_geometric_precision: true, hinting: Hinting::Light, autohint: false, subpixel_positioning: true, linear_advances: true };
        let mut image = |rendering: GlyphRendering| {
            let (key, _, _) = cosmic_text::CacheKey::new(id, glyph, 13.0, (0.0, 0.0), rendering.cache_key_flags());
            cache.get_image(&mut font_system, key).as_ref().map(|image| image.data.clone())
        };
        let normal = image(GlyphRendering::default());
        let light_image = image(light);
        assert!(normal.is_some() && light_image.is_some());
        assert_ne!(normal, light_image, "light automatic hinting and the font's instructions give different masks");
        assert_eq!(image(GlyphRendering::default()), normal);
    }

    #[test]
    fn installed_faces_follow_the_system_configuration() {
        if font_config::rerun("inline::render_params::tests::installed_faces_follow_the_system_configuration",
            &["hintslight.conf"]) { return; }
        let mut engine = super::super::TextEngine::new();
        if super::super::platform_fonts::render_settings("Liberation Sans", 13, false, false).is_none() {
            let rendering = FontRenderParams::from_fontconfig(settings(true, 1, false)).glyph_rendering();
            engine.font_system.set_glyph_rendering(std::sync::Arc::new(move |_: &cosmic_text::fontdb::FaceInfo, _| rendering));
        }
        // Widths Chrome 152 reports for these files installed with this configuration.
        for (family, size, chrome) in [("Liberation Sans", 9.0, 133.90625), ("Liberation Sans", 13.0, 193.40625),
            ("Liberation Sans", 16.5, 245.484375), ("Liberation Sans", 28.0, 416.5625), ("Liberation Sans", 40.0, 595.078125),
            ("Liberation Serif", 13.0, 177.984375), ("Liberation Serif", 28.0, 383.34375)] {
            assert_eq!(shaped_width(&mut engine, family, size), chrome, "{family} {size}px");
        }
        let glyph = &engine.items[0].buffer.layout_runs().next().unwrap().glyphs[0];
        assert_eq!(GlyphRendering::from_cache_key_flags(glyph.cache_key_flags).hinting, Hinting::Light);
    }
}
