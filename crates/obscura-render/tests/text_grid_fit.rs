#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{paint_dom, prepare_dom, RenderResourceCache};

#[path = "support/font_config.rs"]
mod font_config;

#[test]
fn hinted_advances_preserve_kerning_and_fractional_tracking() {
    if font_config::rerun("hinted_advances_preserve_kerning_and_fractional_tracking", &["hintfull.conf"]) { return; }
    let tree = parse_html(include_str!("../../../render-repros/text-grid-fit.html"));
    let id = tree.get_element_by_id("run").unwrap();
    let prepared = prepare_dom(&tree, (300.0, 100.0), None, &mut RenderResourceCache::default()).unwrap();
    let rect = prepared.document_rect(id).unwrap();
    #[cfg(all(unix, not(target_os = "macos")))]
    let full = fontconfig::Fontconfig::new().is_some();
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let full = false;
    let expected = if full { 131.5 } else { 131.96875 };
    assert!((rect.width - expected).abs() < 0.01, "{rect:?}");
}

#[test]
fn normal_line_height_includes_fallback_ascent_and_primary_descent() {
    let tree = parse_html(include_str!("../../../render-repros/text-fallback-line.html"));
    let prepared = prepare_dom(&tree, (300.0, 150.0), None, &mut RenderResourceCache::default()).unwrap();
    let rect = |id| prepared.document_rect(tree.get_element_by_id(id).unwrap()).unwrap();
    assert_eq!(rect("normal").height, 49.0);
    assert_eq!(rect("fixed").height, 40.0);
}

#[test]
fn line_baselines_snap_after_accumulating_fractional_line_heights() {
    let tree = parse_html(include_str!("../../../render-repros/text-baseline-leading.html"));
    let image = paint_dom(&tree, (80.0, 120.0), None).unwrap();
    let rows: Vec<_> = (0..120).filter(|&y| image.pixel(6, y).unwrap().red() < 32).collect();
    assert_eq!(rows.first(), Some(&10));
    assert_eq!(rows.last(), Some(&101));
}

#[test]
fn grayscale_glyph_edges_follow_the_foreground_luminance() {
    if font_config::rerun("grayscale_glyph_edges_follow_the_foreground_luminance", &["hintslight.conf"]) { return; }
    let tree = parse_html(include_str!("../../../render-repros/text-mask-coverage.html"));
    let image = paint_dom(&tree, (80.0, 88.0), None).unwrap();
    let light = image.pixel(3, 15).unwrap().red();
    let dark = image.pixel(3, 59).unwrap().red();
    assert!(light.abs_diff(84) <= 2, "white glyph edge {light}");
    assert!(dark.abs_diff(188) <= 2, "black glyph edge {dark}");
}

#[test]
fn author_face_precedes_installed_face_with_matching_descriptors() {
    let tree = parse_html(include_str!("../../../render-repros/text-author-face.html"));
    let mut resources = RenderResourceCache::default();
    resources.seed(
        "https://example.test/crates/obscura-render/assets/liberation-mono.ttf".into(),
        include_bytes!("../assets/liberation-mono.ttf").to_vec(),
    );
    let prepared = prepare_dom(&tree, (300.0, 100.0), Some("https://example.test/render-repros/test.html"), &mut resources).unwrap();
    let rect = prepared.document_rect(tree.get_element_by_id("run").unwrap()).unwrap();
    // Chrome on macOS measures four Liberation Mono advances at 40px.
    let expected = if cfg!(target_os = "macos") { 96.015625 } else { 96.0 };
    assert!((rect.width - expected).abs() < 0.01, "{rect:?}");
}

#[test]
fn grid_fitting_preserves_the_fractional_advance_at_half_a_pixel() {
    if font_config::rerun("grid_fitting_preserves_the_fractional_advance_at_half_a_pixel", &["hintfull.conf"]) { return; }
    let tree = parse_html(include_str!("../../../render-repros/text-hinted-advance.html"));
    let prepared = prepare_dom(&tree, (300.0, 100.0), None, &mut RenderResourceCache::default()).unwrap();
    let width = |id| prepared.document_rect(tree.get_element_by_id(id).unwrap()).unwrap().width;
    assert_eq!(width("letter"), 10.0);
    assert_eq!(width("word"), 83.0);
}

#[test]
fn inline_marker_bottom_meets_the_shaped_text_baseline() {
    if font_config::rerun("inline_marker_bottom_meets_the_shaped_text_baseline", &["hintfull.conf"]) { return; }
    let tree = parse_html(include_str!("../../../render-repros/text-marker-baseline.html"));
    let prepared = prepare_dom(&tree, (300.0, 100.0), None, &mut RenderResourceCache::default()).unwrap();
    let marker = prepared.document_rect(tree.get_element_by_id("marker").unwrap()).unwrap();
    assert_eq!((marker.x, marker.y + marker.height), (53.0, 37.0));
}

#[test]
fn one_pixel_text_shadow_softens_edges_at_an_integral_offset() {
    let tree = parse_html(include_str!("../../../render-repros/text-shadow-coverage.html"));
    let image = paint_dom(&tree, (320.0, 100.0), None).unwrap();
    let edge = image.pixel(144, 7).unwrap().red();
    assert!(edge.abs_diff(24) <= 4, "edge coverage {edge}");
}

#[test]
fn blurred_text_shadow_preserves_the_outer_penumbra() {
    if font_config::rerun("blurred_text_shadow_preserves_the_outer_penumbra", &["hintslight.conf"]) { return; }
    let tree = parse_html(include_str!("../../../render-repros/text-shadow-coverage.html"));
    let image = paint_dom(&tree, (320.0, 100.0), None).unwrap();
    let edge = image.pixel(140, 64).unwrap().red();
    assert!(edge.abs_diff(22) <= 3, "outer coverage {edge}");
}

#[test]
fn sibling_spans_composite_their_own_shaped_glyphs() {
    let tree = parse_html(include_str!("../../../render-repros/text-sibling-opacity.html"));
    let image = paint_dom(&tree, (120.0, 80.0), None).unwrap();
    let mut ink = [0; 3];
    for y in 0..40 {
        for x in 0..120 {
            let original = image.pixel(x, y + 40).unwrap();
            let actual = image.pixel(x, y).unwrap();
            ink[0] += usize::from(original.red() > 0);
            ink[1] += usize::from(original.green() > 0);
            ink[2] += usize::from(original.blue() > 0);
            assert_eq!(actual.red(), 0, "transparent glyph at ({x}, {y})");
            assert!(actual.green().abs_diff(original.green() / 2) <= 2, "translucent glyph at ({x}, {y})");
            assert_eq!(actual.blue(), original.blue(), "opaque glyph at ({x}, {y})");
        }
    }
    assert!(ink.into_iter().all(|count| count > 100));
}

#[test]
fn curved_glyph_edges_cover_the_snapped_outline() {
    if font_config::rerun("curved_glyph_edges_cover_the_snapped_outline", &["hintfull.conf"]) { return; }
    let tree = parse_html(include_str!("../../../render-repros/text-curve-coverage.html"));
    let image = paint_dom(&tree, (300.0, 90.0), None).unwrap();
    let samples = [
        (14, 21, 155), (11, 23, 15), (28, 36, 138), (35, 44, 84),
        (40, 48, 130), (69, 45, 0), (63, 41, 216),
    ];
    let error: u32 = samples.iter().map(|&(x, y, reference)| {
        u32::from(image.pixel(x, y).unwrap().red().abs_diff(reference))
    }).sum();
    assert!(error <= 10 * samples.len() as u32, "total edge coverage error {error}");
}

#[test]
fn ch_tracks_the_used_advance_across_a_line_of_zero_glyphs() {
    if font_config::rerun("ch_tracks_the_used_advance_across_a_line_of_zero_glyphs",
        &["hintfull.conf", "hintslight.conf"]) { return; }
    for font in ["monospace", "sans-serif", "serif"] {
        for size in [10, 13, 19] {
            let zeroes = "0".repeat(53);
            let tree = parse_html(&format!("<!doctype html><style>body{{font:{size}px/1 {font}}}div{{width:max-content}}#unit{{width:53ch}}</style><div id=glyph>{zeroes}</div><div id=unit></div>"));
            let layout = obscura_render::layout_dom(&tree, (1200., 160.));
            let width = |id| layout.rects[&tree.get_element_by_id(id).unwrap()].width;
            assert!((width("glyph") - width("unit")).abs() < 0.02, "{font} {size} {} {}", width("glyph"), width("unit"));
        }
    }
}
