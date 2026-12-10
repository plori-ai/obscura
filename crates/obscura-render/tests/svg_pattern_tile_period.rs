#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

const PATTERN: &str = r##"<pattern id="p" width="30" height="30" patternUnits="userSpaceOnUse">
    <rect width="30" height="30" fill="#0000ff"/><rect width="15" height="30" fill="#ffff00"/></pattern>"##;

fn stripes(red_at: impl Fn(f32) -> bool, scale: f32) {
    for tile in 0..20 {
        for (offset, yellow) in [(7.5, true), (22.5, false)] {
            let user = tile as f32 * 30.0 + offset;
            assert_eq!(red_at(user * scale), yellow, "tile {tile} at user x {user}");
        }
    }
}

#[test]
fn resvg_repeats_a_fractionally_scaled_pattern_at_its_exact_period() {
    let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="30">{PATTERN}
        <rect width="600" height="30" fill="url(#p)"/></svg>"##);
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
    let scale = 886.0 / 900.0;
    let mut pixmap = tiny_skia::Pixmap::new(600, 30).unwrap();
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    stripes(|x| pixmap.pixel(x as u32, 10).unwrap().red() > 128, scale);
}

#[test]
fn an_inline_svg_scaled_by_its_viewbox_keeps_the_pattern_period() {
    let html = format!(r#"<style>body{{margin:0}}svg{{display:block}}</style>
        <svg viewBox="0 0 600 30" width="590.6667" height="30"><defs>{PATTERN}</defs><rect width="600" height="30" fill="url(#p)"/></svg>"#);
    let image = paint_dom(&parse_html(&html), (620., 40.), None).unwrap();
    stripes(|x| image.pixel(x as u32, 15).unwrap().red() > 128, 590.6667 / 600.0);
}
