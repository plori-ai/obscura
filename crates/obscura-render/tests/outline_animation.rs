#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom_at_animation_time, AnimationSampleTime, RenderResourceCache};

#[test]
fn animation_samples_the_outline_ink_width_and_signed_offset() {
    let tree = parse_html("<style>@keyframes outline {
        from {outline-color:black;outline-width:2px;outline-offset:-6px}
        to {outline-color:white;outline-width:10px;outline-offset:2px}}
        div {outline-style:solid;animation:outline 1s linear both}</style><div id='box'></div>");
    let node = tree.get_element_by_id("box").unwrap();
    let prepared = prepare_dom_at_animation_time(&tree, (80., 80.), None, &mut RenderResourceCache::default(),
        AnimationSampleTime { milliseconds: 500. }).unwrap();
    let style = prepared.computed_style(node).unwrap();
    assert_eq!(style["outline-offset"], "-2px");
    assert_eq!(style["outline-width"], "6px");
    assert_eq!(style["outline-color"], "rgb(128, 128, 128)");
}

#[test]
fn outline_shorthand_keyframes_preserve_the_separate_offset() {
    let tree = parse_html("<style>@keyframes ring {from {outline:2px dotted black} to {outline:6px dashed black}}
        div {outline-offset:3px;animation:ring 1s linear both}</style><div id='box'></div>");
    let prepared = prepare_dom_at_animation_time(&tree, (80., 80.), None, &mut RenderResourceCache::default(),
        AnimationSampleTime { milliseconds: 750. }).unwrap();
    let style = prepared.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
    assert_eq!(style["outline-offset"], "3px");
    assert_eq!(style["outline-style"], "dashed");
    assert_eq!(style["outline-width"], "5px");
}
