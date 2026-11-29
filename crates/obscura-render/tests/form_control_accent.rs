#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{paint_dom, prepare_dom, RenderResourceCache};

#[test]
fn inherited_accent_controls_the_selected_checkbox_fill() {
    let tree = parse_html("<style>body{margin:0;accent-color:rgb(20, 85, 30)}
        input{margin:0;width:24px;height:24px}</style><input id='choice' type='checkbox' checked>");
    let node = tree.get_element_by_id("choice").unwrap();
    let prepared = prepare_dom(&tree, (64., 64.), None, &mut RenderResourceCache::default()).unwrap();
    assert_eq!(prepared.computed_style(node).unwrap().get("accent-color").map(String::as_str), Some("rgb(20, 85, 30)"));
    let image = paint_dom(&tree, (64., 64.), None).unwrap();
    assert!(image.pixels().iter().filter(|p| [p.red(), p.green(), p.blue()] == [20, 85, 30]).count() > 100);
}

#[test]
fn automatic_accent_remains_a_keyword() {
    let tree = parse_html("<div id='control' style='accent-color:auto'></div>");
    let prepared = prepare_dom(&tree, (64., 64.), None, &mut RenderResourceCache::default()).unwrap();
    let node = tree.get_element_by_id("control").unwrap();
    assert_eq!(prepared.computed_style(node).unwrap().get("accent-color").map(String::as_str), Some("auto"));
}

#[test]
fn light_accents_keep_the_check_mark_visible() {
    let tree = parse_html("<input type='checkbox' checked style='accent-color:yellow;width:32px;height:32px'>");
    let image = paint_dom(&tree, (64., 64.), None).unwrap();
    assert!(image.pixels().iter().any(|p| [p.red(), p.green(), p.blue()] == [59; 3]));
}
