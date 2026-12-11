#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;
use tiny_skia::Pixmap;

fn render(html: &str) -> Pixmap {
    paint_dom(&parse_html(html), (160.0, 180.0), None).unwrap()
}

fn expect_rgb(image: &Pixmap, x: u32, y: u32, expected: [u8; 3]) {
    let pixel = image.pixel(x, y).unwrap();
    let actual = [pixel.red(), pixel.green(), pixel.blue()];
    assert!(actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2),
        "({x}, {y}) was {actual:?}, expected {expected:?}");
}

#[test]
fn svg_transfer_tables_quantize_in_the_filter_color_space() {
    let image = render(include_str!("../../../render-repros/svg-backdrop-channels.html"));
    let samples = [10, 34, 58].map(|y| [13, 43, 73].map(|x| {
        let pixel = image.pixel(x, y).unwrap();
        [pixel.red(), pixel.green(), pixel.blue()]
    }));
    assert_eq!(samples, [
        [[17, 41, 143], [81, 168, 29], [239, 179, 67]],
        [[73, 98, 163], [73, 170, 88], [216, 191, 99]],
        [[53, 13, 163], [126, 144, 88], [211, 169, 99]],
    ]);
}

macro_rules! blend_swatch {
    ($name:ident, $row:expr, $color:expr) => {
        #[test]
        fn $name() {
            let image = render(include_str!("../../../render-repros/blend-swatches.html"));
            expect_rgb(&image, 10, 5 + 10 * $row, $color);
        }
    };
}

blend_swatch!(multiply, 0, [41, 37, 94]);
blend_swatch!(screen, 1, [204, 173, 226]);
blend_swatch!(overlay, 2, [82, 91, 196]);
blend_swatch!(darken, 3, [55, 65, 120]);
blend_swatch!(lighten, 4, [190, 145, 200]);
blend_swatch!(color_dodge, 5, [216, 195, 255]);
blend_swatch!(color_burn, 6, [0, 0, 138]);
blend_swatch!(hard_light, 7, [153, 74, 188]);
blend_swatch!(soft_light, 8, [86, 114, 197]);
blend_swatch!(difference, 9, [135, 80, 80]);
blend_swatch!(exclusion, 10, [163, 136, 132]);
blend_swatch!(hue, 11, [219, 74, 137]);
blend_swatch!(saturation, 12, [65, 142, 190]);
blend_swatch!(color, 13, [206, 80, 136]);
blend_swatch!(luminosity, 14, [40, 130, 185]);
blend_swatch!(plus_lighter, 15, [245, 210, 255]);

#[test]
fn filtered_transformed_and_positioned_siblings_share_stack_level_zero() {
    let image = render(include_str!("../../../render-repros/effect-stacking.html"));
    expect_rgb(&image, 10, 25, [0, 0, 255]);
    expect_rgb(&image, 30, 25, [0, 128, 0]);
    expect_rgb(&image, 60, 25, [255, 215, 0]);
}

#[test]
fn blending_uses_the_nearest_stacking_context_as_its_backdrop() {
    for boundary in ["isolation:isolate", "position:relative;z-index:0", "transform:translateX(0px)"] {
        let image = render(&format!("<style>body{{margin:0;background:blue}}
            section{{width:60px;height:30px;{boundary}}}
            div{{width:20px;height:30px;background:red;mix-blend-mode:screen}}</style>
            <section><div></div></section><div></div>"));
        expect_rgb(&image, 10, 15, [255, 0, 0]);
        expect_rgb(&image, 10, 45, [255, 0, 255]);
    }
}

#[test]
fn blending_occurs_after_transform_and_group_opacity() {
    let image = render("<style>body{margin:0;background:blue}
        section{width:40px;height:40px;transform:rotate(10deg);mix-blend-mode:screen;opacity:.5}
        div{width:40px;height:40px;background:red}</style><section><div></div></section>");
    expect_rgb(&image, 20, 20, [128, 0, 255]);
}

#[test]
fn nested_inline_opacity_composites_glyphs_with_the_background_across_lines() {
    let fixture = include_str!("../../../render-repros/inline-opacity-lines.html");
    let actual = render(fixture);
    let opaque = render(&fixture.replace("opacity: .5", "opacity: 1"));
    let background = render(&fixture.replace("opacity: .5", "opacity: 1").replace("color: white", "color: black"));
    for y_range in [0..32, 32..64] {
        let mut ink = 0;
        for y in y_range {
            for x in 0..120 {
                let under = background.pixel(x, y).unwrap().red() as f32;
                let over = opaque.pixel(x, y).unwrap().red() as f32;
                let expected = (255.0 + (under + over) * 0.5) * 0.5;
                assert!((actual.pixel(x, y).unwrap().red() as f32 - expected).abs() <= 2.0,
                    "incorrect group alpha at ({x}, {y})");
                ink += usize::from(over - under > 64.0);
            }
        }
        assert!(ink > 10);
    }
}

#[test]
fn auto_positioned_children_escape_while_negative_layers_cover_the_context_background() {
    let html = "<style>body{margin:0}section{position:relative;z-index:0;width:100px;height:50px;background:red}
        .low{position:absolute;z-index:-1;width:50px;height:40px;background:blue}
        .auto{position:relative}.high{position:absolute;z-index:3;width:20px;height:40px;background:gold}
        .middle{position:absolute;z-index:2;width:10px;height:40px;background:green}</style>
        <section><div class='low'></div><div class='auto'><div class='high'></div></div><div class='middle'></div></section>";
    let image = render(html);
    expect_rgb(&image, 5, 10, [255, 215, 0]);
    expect_rgb(&image, 30, 10, [0, 0, 255]);
    expect_rgb(&image, 70, 10, [255, 0, 0]);
}

#[test]
fn positioned_boxes_cover_earlier_inline_text() {
    let image = render("<style>body{margin:0;font:32px/40px sans-serif;color:red}
        div{position:absolute;inset:0;background:blue}</style><span>ABC</span><div></div>");
    for y in 0..40 {
        for x in 0..64 {
            expect_rgb(&image, x, y, [0, 0, 255]);
        }
    }
}

#[test]
fn filtered_groups_clip_and_blend_at_their_stacking_position() {
    let image = render(include_str!("../../../render-repros/filter-blend-order.html"));
    expect_rgb(&image, 18, 20, [64, 0, 255]);
    expect_rgb(&image, 32, 20, [255, 215, 0]);
    expect_rgb(&image, 48, 20, [0, 128, 255]);
    expect_rgb(&image, 45, 60, [255, 0, 255]);
    expect_rgb(&image, 65, 60, [0, 255, 255]);
    for y in [100, 130] {
        expect_rgb(&image, 25, y, [0, 0, 255]);
        expect_rgb(&image, 45, y, [0, 128, 255]);
    }
    expect_rgb(&image, 84, 160, [0, 128, 255]);
}

#[test]
fn root_filter_and_opacity_composite_the_canvas_background_with_descendants() {
    let image = render(include_str!("../../../render-repros/root-group-background.html"));
    expect_rgb(&image, 5, 5, [191, 239, 247]);
    expect_rgb(&image, 30, 30, [239, 223, 191]);
    expect_rgb(&image, 130, 120, [191, 239, 247]);
}

#[test]
fn generated_text_in_boxless_wrappers_shapes_with_its_siblings() {
    let css = "<style>main{font:20px/24px monospace}section{display:contents}.leading::before{display:contents;border:20px solid red;content:'A'}section::after{content:'C';color:blue}</style>";
    let test = render(&format!("{css}<main><section><span class=leading></span>B</section>D</main>"));
    let reference = render(&format!("{css}<main>AB<span style='color:blue'>C</span>D</main>"));
    assert!(test.data() == reference.data());
}

#[test]
fn floats_and_positioning_only_affect_generated_boxes() {
    for rule in ["float:right", "position:absolute;right:0", "position:fixed;right:0"] {
        let test = render(&format!("<p>First</p><div style='display:contents;background:red;{rule}'>P<span>A</span>S<span>S</span></div>"));
        let reference = render("<p>First</p><div>P<span>A</span>S<span>S</span></div>");
        assert!(test.data() == reference.data(), "{rule}");
    }
}

#[test]
fn a_boxless_line_break_does_not_break_the_ambient_line() {
    let test = render("<div>A<br style='display:contents'>B</div>");
    let reference = render("<div>AB</div>");
    assert!(test.data() == reference.data());
}
