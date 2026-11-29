#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

#[test]
fn percentage_opacity_preserves_the_last_valid_declaration() {
    let tree = parse_html("<style>body{margin:0;background:white}
        div{width:40px;height:40px;background:black;opacity:25%;opacity:bogus}</style><div></div>");
    let image = paint_dom(&tree, (80.0, 80.0), None).unwrap();
    let pixel = image.pixel(20, 20).unwrap();
    assert_eq!([pixel.red(), pixel.green(), pixel.blue()], [191, 191, 191]);
}

#[test]
fn explicit_blend_and_isolation_inheritance_resolve_to_the_parent_values() {
    let tree = parse_html("<style>section{mix-blend-mode:screen;isolation:isolate}
        #child{mix-blend-mode:inherit;isolation:inherit}</style>
        <section><div id='child'></div><div id='sibling'></div></section>");
    let mut resources = obscura_render::RenderResourceCache::default();
    let prepared = obscura_render::prepare_dom(&tree, (100.0, 100.0), None, &mut resources).unwrap();
    for (id, mode, isolation) in [("child", "screen", "isolate"), ("sibling", "normal", "auto")] {
        let node = tree.get_element_by_id(id).unwrap();
        let style = prepared.computed_non_geometric_style(node).unwrap();
        assert_eq!(style.get("mix-blend-mode").map(String::as_str), Some(mode));
        assert_eq!(style.get("isolation").map(String::as_str), Some(isolation));
    }
}
