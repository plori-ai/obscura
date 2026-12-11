#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

#[test]
fn an_svg_reference_resolves_to_the_first_element_with_the_id() {
    let html = r##"<style>body{margin:0}svg{display:block}</style>
        <svg width="40" height="10">
            <rect id="early" width="10" height="10" fill="url(#early) #00f"/>
            <defs>
                <linearGradient id="early"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#f00"/></linearGradient>
                <linearGradient id="pool"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#f00"/></linearGradient>
                <linearGradient id="twice"><stop offset="0" stop-color="#0f0"/><stop offset="1" stop-color="#0f0"/></linearGradient>
                <linearGradient id="twice"><stop offset="0" stop-color="#ff0"/><stop offset="1" stop-color="#ff0"/></linearGradient>
            </defs>
            <rect id="pool" x="10" width="10" height="10" fill="url(#pool)"/>
            <rect x="20" width="10" height="10" fill="url(#twice)"/>
            <rect id="pool" x="30" width="10" height="10" fill="url(#pool)"/>
        </svg>"##;
    let image = paint_dom(&parse_html(html), (40., 10.), None).unwrap();
    let rgb = |x| {
        let pixel = image.pixel(x, 5).unwrap();
        [pixel.red(), pixel.green(), pixel.blue()]
    };
    assert_eq!([rgb(5), rgb(15), rgb(25), rgb(35)], [[0, 0, 255], [255, 0, 0], [0, 255, 0], [255, 0, 0]]);
}
