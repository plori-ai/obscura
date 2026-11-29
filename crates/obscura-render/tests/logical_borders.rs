#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom, RenderResourceCache};

#[test]
fn inherited_writing_mode_maps_borders_before_physical_overrides() {
    for (mode, direction, inline_start, block_start) in [
        ("horizontal-tb", "rtl", "right", "top"),
        ("vertical-rl", "rtl", "bottom", "right"),
        ("vertical-lr", "ltr", "top", "left"),
        ("sideways-lr", "ltr", "bottom", "left"),
        ("sideways-rl", "ltr", "top", "right"),
    ] {
        let tree = parse_html(&format!("<section style='writing-mode:{mode};direction:{direction}'>
            <div id='child' style='border:1px solid black;border-inline-start:7px dashed red;
            border-block-start:4px dotted blue;border-{inline_start}-width:3px'></div></section>"));
        let prepared = prepare_dom(&tree, (100., 100.), None, &mut RenderResourceCache::default()).unwrap();
        let style = prepared.computed_style(tree.get_element_by_id("child").unwrap()).unwrap();
        assert_eq!(style[format!("border-{block_start}-width").as_str()], "4px", "{mode}");
        assert_eq!(style[format!("border-{inline_start}-style").as_str()], "dashed", "{mode}");
        assert_eq!(style.get("border-inline-start-width").map(String::as_str), Some("3px"), "{mode}");
        assert_eq!(style.get("border-block-start-color").map(String::as_str), Some("rgb(0, 0, 255)"), "{mode}");
    }
}
