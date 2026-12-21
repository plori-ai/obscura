#![cfg(feature = "paint")]

use base64::Engine;
use obscura_dom::parse_html;
use obscura_render::paint_dom;

fn render(descriptors: &str, declarations: &str, text: &str) -> tiny_skia::Pixmap {
    let font = base64::engine::general_purpose::STANDARD.encode(include_bytes!("../assets/dejavu-sans.ttf"));
    let html = format!("<style>@font-face{{font-family:fixture;src:url(data:font/ttf;base64,{font});{descriptors}}}*{{margin:0}}p{{font:40px fixture;{declarations}}}</style><p>{text}</p>");
    paint_dom(&parse_html(&html), (240.0, 180.0), None).unwrap()
}

#[path = "support/font_config.rs"]
mod font_config;

#[test]
fn missing_bold_face_expands_ink_without_changing_advances() {
    if font_config::rerun("missing_bold_face_expands_ink_without_changing_advances",
        &["hintslight.conf", "hintfull.conf"]) { return; }
    let font = base64::engine::general_purpose::STANDARD.encode(include_bytes!("../../../render-repros/local-assets/rectangle.ttf"));
    let render = |weight, synthesis, content| {
        let tree = parse_html(&format!(r#"<style>
            @font-face {{ font-family: single; src: url(data:font/ttf;base64,{font}); }}
            body {{ background: white; }}
            section {{ font-synthesis: {synthesis}; }}
            span {{ display: inline-block; font: {weight} 48px single; }}
            </style><section><span id=text>{content}</span></section>"#));
        let layout = obscura_render::prepare_dom(&tree, (240., 100.), None, &mut Default::default()).unwrap();
        let width = layout.document_rect(tree.get_element_by_id("text").unwrap()).unwrap().width;
        let image = paint_dom(&tree, (240., 100.), None).unwrap();
        (width, image)
    };
    let regular = render(400, "weight", "AAAA");
    let synthetic = render(700, "weight", "AAAA");
    let disabled = render(700, "none", "AAAA");
    assert_eq!(regular.0, synthetic.0);
    assert_eq!(regular.0, disabled.0);
    assert_eq!(regular.1.data(), disabled.1.data());
    let ink = |image: &tiny_skia::Pixmap| image.pixels().iter().map(|p| u64::from(255 - p.red())).sum::<u64>();
    assert!(ink(&synthetic.1) > ink(&regular.1));
    let mixed = render(700, "weight", "AA<i style='font-style:normal;font-synthesis:none'>AA</i>");
    assert_eq!(synthetic.0, mixed.0);
    for ((mixed, regular), synthetic) in mixed.1.pixels().chunks(240)
        .zip(regular.1.pixels().chunks(240)).zip(synthetic.1.pixels().chunks(240)) {
        assert_eq!(mixed[..104], synthetic[..104]);
        assert_eq!(mixed[104..], regular[104..]);
    }
}

#[test]
fn an_automatic_weight_range_uses_bold_variations_from_the_font() {
    if font_config::rerun("an_automatic_weight_range_uses_bold_variations_from_the_font", &["hintfull.conf"]) { return; }
    let font: String = include_str!("fonts/obscura-vf-test.woff2.b64").split_whitespace().collect();
    let render = |descriptor| {
        let tree = parse_html(&format!(r#"<style>
            @font-face {{ font-family: Variable; src: url(data:font/woff2;base64,{font}); {descriptor} }}
            p {{ font: 700 48px Variable; }}
            </style><p>AMMA</p>"#));
        paint_dom(&tree, (240., 100.), None).unwrap()
    };
    let range = render("font-weight:100 900").take();
    assert_eq!(render("font-weight:auto").data(), range);
    assert_eq!(render("").data(), range);
}

#[test]
fn geometric_precision_changes_advances_for_an_inherited_web_font() {
    if font_config::rerun("geometric_precision_changes_advances_for_an_inherited_web_font",
        &["hintslight.conf", "hintfull.conf", "antialias-off.conf"]) { return; }
    let font = base64::engine::general_purpose::STANDARD.encode(include_bytes!("../assets/liberation-sans.ttf"));
    let tree = parse_html(&format!(r#"<style>
        @font-face {{ font-family: web; src: url(data:font/ttf;base64,{font}); }}
        section {{ font: 16.5px/1.2 web; text-rendering: geometricPrecision; }}
        span {{ display: inline-block; }}
        #auto {{ text-rendering: initial; }}
        #ch {{ width: 8ch; }}
        </style><section><span id=precise>AV AVATAR</span><span id=auto>AV AVATAR</span>
        <span id=zeros>00000000</span><span id=ch></span></section>"#));
    let layout = obscura_render::prepare_dom(&tree, (400., 120.), None, &mut Default::default()).unwrap();
    let width = |id| layout.document_rect(tree.get_element_by_id(id).unwrap()).unwrap().width;
    // macOS Chrome keeps fractional web-font advances for both modes.
    #[cfg(target_os = "macos")]
    assert_eq!(width("auto"), 85.578125);
    #[cfg(not(target_os = "macos"))]
    if !std::env::var_os("FONTCONFIG_FILE").is_some_and(|path| std::path::Path::new(&path).ends_with("antialias-off.conf")) {
        assert_eq!(width("auto"), 87.);
    }
    assert_eq!(width("precise"), 85.578125);
    assert!((width("ch") - width("zeros")).abs() <= 1.0 / 64.0);
    assert_eq!(layout.computed_svg_paint(&tree, tree.get_element_by_id("precise").unwrap())["text-rendering"],
        "geometricprecision");
}

#[test]
fn feature_settings_on_the_face_supply_the_default_glyph_substitutions() {
    let face = render("font-feature-settings:'liga' off", "", "office");
    let element = render("", "font-feature-settings:'liga' off", "office");
    assert!(face.data() == element.data());
    assert!(face.data() != render("", "", "office").data());
}

#[test]
fn horizontal_padding_prevents_a_ligature_across_its_inline_edge() {
    let before = render("", "", "of<span style='padding-left:8px'>f</span>ice");
    let separated = render("", "", "of&#x200c;<span style='padding-left:8px'>f</span>ice");
    assert!(before.data() == separated.data());
}

#[test]
fn font_face_metric_overrides_move_the_second_baseline() {
    let normal = render("", "", "x<br>x");
    let expanded = render("ascent-override:140%;descent-override:40%;line-gap-override:0%", "", "x<br>x");
    let last_ink = |p: &tiny_skia::Pixmap| p.pixels().chunks(p.width() as usize)
        .rposition(|row| row.iter().any(|pixel| pixel.red() < 100 && pixel.alpha() > 200)).unwrap();
    assert!(last_ink(&expanded) > last_ink(&normal) + 30);
}

#[test]
fn a_face_without_a_space_still_shapes_the_letters_it_contains() {
    let font: String = include_str!("fonts/obscura-vf-letters.woff.b64").split_whitespace().collect();
    let image = |range: &str| {
        let html = format!("<style>@font-face{{font-family:Letters;src:url(data:font/woff;base64,{font});{range}}}p{{font:40px/1 Letters,monospace}}</style><p>AMMA</p>");
        paint_dom(&parse_html(&html), (240., 100.), None).unwrap()
    };
    assert!(image("").data() == image("unicode-range:U+0020,U+0041,U+004D").data());
}

#[test]
fn a_font_can_supply_line_metrics_without_a_physical_space_glyph() {
    let height = |source: &str, range: &str| {
        let font: String = source.split_whitespace().collect();
        let markup = format!("<style>@font-face{{font-family:Letters;src:url(data:font/woff;base64,{font});ascent-override:180%;descent-override:40%;{range}}}p{{font:40px Letters,monospace}}</style><p id='line'><br></p>");
        let tree = parse_html(&markup);
        let layout = obscura_render::prepare_dom(&tree, (300., 200.), None, &mut Default::default()).unwrap();
        layout.document_rect(tree.get_element_by_id("line").unwrap()).unwrap().height
    };
    let partial = include_str!("fonts/obscura-vf-letters.woff.b64");
    let full = include_str!("fonts/obscura-vf-test.woff2.b64");
    assert_eq!(height(partial, ""), height(full, ""));
    assert!(height(partial, "") > height(partial, "unicode-range:U+0041,U+004D"));
}

#[test]
fn a_unicode_range_face_contributes_its_glyph_metrics_to_a_normal_line() {
    let font: String = include_str!("fonts/obscura-vf-test.woff2.b64").split_whitespace().collect();
    let image = |range: &str, text: &str| {
        let html = format!("<style>@font-face{{font-family:Letters;src:url(data:font/woff2;base64,{font});ascent-override:150%;{range}}}*{{margin:0}}p{{font:36px monospace}}span{{font-family:Letters,monospace}}</style><p>{text}</p>");
        paint_dom(&parse_html(&html), (240., 100.), None).unwrap()
    };
    let selected = image("unicode-range:U+0041", "<span>MAM</span>");
    let explicit = image("", "M<span>A</span>M");
    assert!(selected.data() == explicit.data());
}

#[test]
fn the_element_selects_the_language_system_for_its_ligatures() {
    let separate = render("", "font-feature-settings:'liga' off", "fi");
    assert!(separate.data() != render("", "", "fi").data());
    assert!(render("", "font-language-override:'CAT'", "fi").data() == separate.data());
    assert!(render("font-language-override:'CAT'", "", "fi").data() == render("", "", "fi").data());
}

#[test]
fn ligatures_can_form_across_spaces_without_disabling_unrelated_line_breaks() {
    let font: String = include_str!("fonts/space-ligature.woff.b64").split_whitespace().collect();
    let paint = |text: &str| {
        let source = format!("<style>@font-face{{font-family:phrase;src:url(data:font/woff;base64,{font})}}*{{margin:0}}p{{width:32px;font:40px/1 phrase}}</style><p>{text}</p>");
        paint_dom(&parse_html(&source), (140.0, 180.0), None).unwrap()
    };
    assert!(paint("A B A B").data() == paint("C C").data());
}

#[test]
fn character_relative_margins_and_padding_use_the_same_advance_as_width() {
    if font_config::rerun("character_relative_margins_and_padding_use_the_same_advance_as_width", &["hintfull.conf"]) { return; }
    let tree = parse_html("<style>*{margin:0}div{position:absolute;left:0;top:0;font:40px monospace;width:1ch;margin-top:1ch;padding-left:1ch}</style><div id='box'></div>");
    let layout = obscura_render::layout_dom(&tree, (200.0, 120.0));
    let rect = layout.rects[&tree.get_element_by_id("box").unwrap()];
    assert!(rect.y > 0.0);
    assert_eq!(rect.width, rect.y * 2.0);
}

#[test]
fn clipped_inline_blocks_with_different_line_metrics_share_their_bottom_baseline() {
    let tree = parse_html("<style>p{margin:0}span{display:inline-block;overflow:hidden}.small{font:12px/16px monospace}.large{font:24px/30px monospace}</style><p><span class=small id=a>x</span><span class=large id=b>x</span></p>");
    let layout = obscura_render::layout_dom(&tree, (200.0, 100.0));
    let small = layout.rects[&tree.get_element_by_id("a").unwrap()];
    let large = layout.rects[&tree.get_element_by_id("b").unwrap()];
    assert!(large.height > small.height);
    assert_eq!(small.y + small.height, large.y + large.height);
}

#[test]
fn the_first_line_uses_the_declared_web_font_when_only_its_size_changes() {
    let font = base64::engine::general_purpose::STANDARD.encode(include_bytes!("../assets/dejavu-sans.ttf"));
    let page = |pseudo: &str, text: &str| {
        let markup = format!("<style>@font-face{{font-family:Article;src:url(data:font/ttf;base64,{font})}}p{{font:20px/28px Article}}{pseudo}</style><p>{text}</p>");
        paint_dom(&parse_html(&markup), (200.0, 100.0), None).unwrap()
    };
    let actual = page("p::first-line{font-size:32px}", "mask<br>ink");
    let expected = page("", "<span style='font-size:32px'>mask</span><br>ink");
    assert!(actual.data() == expected.data());
}

#[test]
fn inline_blocks_share_the_margin_edge_baseline_with_surrounding_text() {
    for overflow in ["hidden", "auto", "scroll"] {
        for middle in ["both", "<em>both</em>"] {
            let tree = parse_html(&format!(
                "<style>p{{margin:0}}i,b{{display:inline-block;overflow:{overflow}}}i{{font:11px/13px serif;margin-bottom:7px}}b{{font:29px/39px sans-serif;margin-bottom:2px}}</style>                 <p><i id=a>short</i>{middle}<b id=b>tall</b></p>"));
            let layout = obscura_render::layout_dom(&tree, (440., 170.));
            let a = layout.rects[&tree.get_element_by_id("a").unwrap()];
            let b = layout.rects[&tree.get_element_by_id("b").unwrap()];
            assert_eq!(a.y + a.height + 7., b.y + b.height + 2., "{overflow} {middle}");
        }
    }
}

#[test]
fn clipping_without_a_scroll_container_keeps_the_last_line_baseline() {
    let positions = |overflow| {
        let tree = parse_html(&format!("<style>i,b{{display:inline-block;overflow:{overflow}}}i{{font:15px/19px serif}}b{{font:27px/43px sans-serif}}</style><p><i id=a>hill</i> and <b id=b>dale</b></p>"));
        let layout = obscura_render::layout_dom(&tree, (370., 160.));
        let bottom = |name| {
            let rect = layout.rects[&tree.get_element_by_id(name).unwrap()];
            rect.y + rect.height
        };
        bottom("a") - bottom("b")
    };
    assert_ne!(positions("visible"), positions("hidden"));
    assert_eq!(positions("clip"), positions("visible"));
}
