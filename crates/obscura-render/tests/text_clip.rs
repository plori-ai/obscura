#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

#[path = "support/font_config.rs"]
mod font_config;

fn text(page: &str, transform: &str, span: &str) -> obscura_render::Pixmap {
    let html = format!("<style>body{{margin:0;background:{page}}}div{{transform:{transform};transform-origin:0 0}}span{{font-size:37px;{span}}}</style><div><span>Glyph coverage Ag</span></div>");
    paint_dom(&parse_html(&html), (420., 110.), None).unwrap()
}

#[test]
fn text_clipped_backgrounds_use_the_coverage_of_black_ink() {
    for transform in ["none", "scale(2)", "rotate(4deg)"] {
        let clipped = text("white", transform, "background-color:blue;background-clip:text;color:transparent");
        assert_eq!(clipped.data(), text("white", transform, "color:blue").data(), "{transform}");
        let light = text("black", transform, "background-color:white;-webkit-background-clip:text;color:transparent");
        let ink = text("white", transform, "color:black");
        assert!(light.pixels().iter().any(|p| p.red() != 0), "{transform}");
        for (light, ink) in light.pixels().iter().zip(ink.pixels()) {
            let sum = u16::from(light.red()) + u16::from(ink.red());
            let rounding = if transform == "none" { 0 } else { 1 };
            assert!(sum.abs_diff(255) <= rounding, "{transform}: {sum}");
        }
    }
}

fn assert_background_through_text(fill: &str, body: &str) {
    assert_selected_background_through_text(".fill", fill, body);
}

fn assert_selected_background_through_text(selector: &str, fill: &str, body: &str) {
    let page = |rule: &str| {
        let html = format!("<style>body{{margin:0;background:white;color:white;font:28px/40px sans-serif}}p,h1{{margin:0}}{rule}</style>{body}");
        paint_dom(&parse_html(&html), (520., 170.), None).unwrap()
    };
    let clipped = page(&format!("{selector}{{background:{fill};-webkit-background-clip:text;background-clip:text;color:transparent}}"));
    let backdrop = page(&format!("{selector}{{background:{fill};color:transparent}}"));
    let ink = page(&format!("{selector}{{color:black}}"));
    let mut covered = 0;
    for (index, ((clipped, backdrop), ink)) in clipped.pixels().iter().zip(backdrop.pixels()).zip(ink.pixels()).enumerate() {
        let coverage = 255 - u32::from(ink.red());
        covered += usize::from(coverage == 255);
        let channel = |value: u8| (u32::from(value) * coverage / 255 + 255 - coverage) as u8;
        let expected = (channel(backdrop.red()), channel(backdrop.green()), channel(backdrop.blue()));
        assert_eq!((clipped.red(), clipped.green(), clipped.blue()), expected, "{body}: pixel {}, {}", index % 520, index / 520);
    }
    assert!(covered > 100, "{body}: {covered} covered pixels");
}

#[test]
fn text_clips_show_the_element_background_in_its_own_positioning_area() {
    let gradient = "linear-gradient(90deg, rgb(230,20,40), rgb(20,60,230))";
    assert_background_through_text(gradient, "<h1 class=fill style='width:500px;text-align:center'>Centred</h1>");
    assert_background_through_text(gradient, "<p>Plain <span class=fill>accent words</span> end</p>");
    assert_background_through_text("radial-gradient(circle at 30% 40%, gold, teal 70%)", "<p class=fill style='width:180px'>wrapping words over three lines</p>");
    assert_background_through_text("linear-gradient(rgb(200,0,90), rgb(200,0,90)) 0 0 / 60px 100% no-repeat, conic-gradient(teal, navy, teal)", "<p class=fill style='width:480px'>layered backgrounds</p>");
}

#[test]
fn text_clips_reach_the_text_of_in_flow_descendants() {
    let gradient = "linear-gradient(90deg, rgb(230,20,40), rgb(20,60,230))";
    assert_background_through_text(gradient, "<div class=fill style='width:480px'><p>child paragraph</p><p>second child</p></div>");
    assert_background_through_text(gradient, "<div class=fill style='width:480px'>start <span style='display:inline-block'>atomic child</span> end</div>");
}

#[test]
fn generated_boxes_fill_their_own_text_with_their_background() {
    let gradient = "linear-gradient(90deg, rgb(230,20,40), rgb(20,60,230))";
    assert_selected_background_through_text(".host::before", gradient,
        "<style>.host{position:relative;height:60px}.host::before{content:'Generated label';position:absolute;left:12px;top:8px;width:400px}</style><div class=host></div>");
}

#[test]
fn border_area_and_text_clip_paint_both_regions() {
    let page = |css: &str| {
        let html = format!("<style>body{{margin:0}}div{{display:inline-block;margin:20px;width:300px;height:150px;box-sizing:border-box;font:bold 60px/90px sans-serif;{css}}}</style><div>Text</div>");
        paint_dom(&parse_html(&html), (360., 200.), None).unwrap()
    };
    let clipped = page("border:30px solid transparent;color:transparent;background-clip:border-area text;background-image:linear-gradient(blue, blue)");
    assert_eq!(clipped.data(), page("border:30px solid blue;color:blue").data());
}

fn gradient_heading(extra: &str, body: &str) -> obscura_render::Pixmap {
    let html = format!("<style>body{{margin:0;background:white}}h1{{margin:0;width:420px;font:bold 40px/56px sans-serif;background:linear-gradient(90deg, rgb(230,20,40), rgb(20,60,230));-webkit-background-clip:text;background-clip:text;color:transparent}}{extra}</style>{body}");
    paint_dom(&parse_html(&html), (480., 140.), None).unwrap()
}

#[test]
fn text_fill_color_selects_a_text_clip_like_color() {
    let body = "<h1>Fill color</h1>";
    let by_color = gradient_heading("", body);
    let by_fill = gradient_heading("h1{color:rgb(200,0,0);-webkit-text-fill-color:transparent}", body);
    assert_eq!(by_fill.data(), by_color.data());
}

#[test]
fn text_clips_inside_groups_and_transforms_keep_their_fill() {
    let plain = gradient_heading("", "<h1>Grouped <span style='display:inline-block'>words</span></h1>");
    assert!(plain.pixels().iter().any(|p| p.red() > 150 && p.green() < 90), "fill reaches the text");
    let moved = gradient_heading("h1{transform:translate(13px,7px)}", "<h1>Grouped <span style='display:inline-block'>words</span></h1>");
    for y in 0..120 {
        for x in 0..400 {
            assert_eq!(moved.pixel(x + 13, y + 7), plain.pixel(x, y), "translated pixel {x}, {y}");
        }
    }
    for extra in ["h1{opacity:.5}", "body>div{opacity:.5}"] {
        let faded = gradient_heading(extra, "<div><h1>Grouped <span style='display:inline-block'>words</span></h1></div>");
        for (faded, plain) in faded.pixels().iter().zip(plain.pixels()) {
            let expected = (255 + u16::from(plain.red())) / 2;
            assert!(u16::from(faded.red()).abs_diff(expected) <= 1, "{extra}: {} against {expected}", faded.red());
        }
    }
}

#[test]
fn text_clips_follow_the_raster_scale() {
    use obscura_render::{paint_prepared_region_with_scroll, prepare_dom, CaptureRegion, RenderResourceCache};
    let html = "<style>body{margin:0;background:white}h1{margin:0;width:300px;font:bold 30px/40px sans-serif;background:linear-gradient(90deg, rgb(230,20,40), rgb(20,60,230));-webkit-background-clip:text;background-clip:text;color:transparent}</style><h1>Scaled</h1>";
    let tree = parse_html(html);
    let mut resources = RenderResourceCache::default();
    let mut prepared = prepare_dom(&tree, (320., 50.), None, &mut resources).unwrap();
    let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
    let image = paint_prepared_region_with_scroll(&tree, &mut prepared, &mut resources, &scroll, CaptureRegion::new(0., 0., 320., 50., 2.)).unwrap();
    let reds: Vec<_> = image.pixels().iter().filter(|p| p.green() < 90 && u16::from(p.red()) + u16::from(p.blue()) > 200).map(|p| f32::from(p.red()) / (f32::from(p.red()) + f32::from(p.blue()))).collect();
    assert!(reds.len() > 200, "{} filled pixels", reds.len());
    assert!(reds.iter().cloned().fold(0., f32::max) > 0.8 && reds.iter().cloned().fold(1., f32::min) > 0.5, "the gradient spans the 300px box, not the glyphs");
}

fn filled_text_pixels(image: &obscura_render::Pixmap, from_x: u32) -> usize {
    image.pixels().iter().enumerate()
        .filter(|(index, p)| *index as u32 % image.width() >= from_x && p.green() < 90 && u16::from(p.red()) + u16::from(p.blue()) > 200)
        .count()
}

#[test]
fn embedded_documents_painted_inside_a_text_clip_keep_its_fill() {
    let svg = "<svg width='30' height='30'><foreignObject width='30' height='30'><div style='width:30px;height:30px;background:teal'></div></foreignObject></svg>";
    let with_document = gradient_heading("svg{vertical-align:top}", &format!("<h1>{svg}Text after</h1>"));
    let with_shape = gradient_heading("svg{vertical-align:top}", "<h1><svg width='30' height='30'><rect width='30' height='30' fill='teal'/></svg>Text after</h1>");
    let filled = filled_text_pixels(&with_shape, 40);
    assert!(filled > 200, "{filled} filled text pixels");
    assert_eq!(filled_text_pixels(&with_document, 40), filled);
}

#[test]
fn in_flow_generated_text_fills_from_its_own_box() {
    if font_config::rerun("in_flow_generated_text_fills_from_its_own_box", &["hintfull.conf"]) { return; }
    let gradient = "linear-gradient(90deg, rgb(230,20,40), rgb(20,60,230))";
    for pseudo in ["before", "after"] {
        assert_selected_background_through_text(&format!(".host::{pseudo}"), gradient,
            &format!("<style>.host::{pseudo}{{content:'Generated'}}</style><p class=host> host text </p>"));
    }
}
