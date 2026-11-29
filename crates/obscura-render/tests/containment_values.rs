#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom_at_animation_time, AnimationSampleTime, RenderResourceCache};

#[test]
fn computed_containment_keywords_preserve_specified_component_lists() {
    use obscura_render::style::specified_text_paint_value;
    let value = "paint size layout style";
    assert_eq!(specified_text_paint_value("contain", value).as_deref(), Some("size layout style paint"));
    let tree = parse_html(&format!("<main id=host style='contain:{value}'><p id=child style='contain:inherit'></p></main>"));
    let prepared = obscura_render::prepare_dom(&tree, (160., 80.), None, &mut RenderResourceCache::default()).unwrap();
    for id in ["host", "child"] {
        let style = prepared.computed_style(tree.get_element_by_id(id).unwrap()).unwrap();
        assert_eq!(style.get("contain").map(String::as_str), Some("strict"));
    }
}

#[test]
fn showing_an_auto_visibility_box_preserves_its_containment_during_animation() {
    let tree = parse_html("<style>@keyframes show { from {content-visibility:hidden} to {content-visibility:auto} }
        main {animation:show 1s linear both}</style><main id=box></main>");
    let prepared = prepare_dom_at_animation_time(&tree, (160., 80.), None, &mut RenderResourceCache::default(),
        AnimationSampleTime { milliseconds: 250. }).unwrap();
    let style = prepared.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
    assert_eq!(style.get("content-visibility").map(String::as_str), Some("auto"));
}

#[test]
fn paint_containment_clips_to_rounded_padding_without_creating_a_scroller() {
    let tree = parse_html("<style>body{margin:0}main{width:20px;height:20px;padding:10px;border-radius:12px;
        contain:paint;background:blue}aside{width:80px;height:80px;margin:-10px;background:green}</style>
        <main id=box><aside></aside></main>");
    let prepared = obscura_render::prepare_dom(&tree, (80., 80.), None, &mut RenderResourceCache::default()).unwrap();
    let style = prepared.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
    assert_eq!(style.get("overflow-x").map(String::as_str), Some("visible"));
    let image = obscura_render::paint_dom(&tree, (80., 80.), None).unwrap();
    let green = |x, y| image.pixel(x, y).is_some_and(|p| p.red() == 0 && p.green() == 128);
    assert!(green(4, 20));
    assert!(!green(0, 0));
    assert!(!green(41, 20));
}

#[test]
fn overflow_clip_margin_extends_paint_and_hit_testing_at_the_same_edge() {
    let tree = parse_html("<style>body{margin:0}main{width:50px;height:20px;font-size:16px;
        overflow:clip;overflow-clip-margin:padding-box calc(0.5em + 2px)}
        aside{width:80px;height:20px;background:green}</style><main id=clip><aside id=child></aside></main>");
    let prepared = obscura_render::prepare_dom(&tree, (100., 40.), None, &mut RenderResourceCache::default()).unwrap();
    let clip = tree.get_element_by_id("clip").unwrap();
    let child = tree.get_element_by_id("child").unwrap();
    let style = prepared.computed_style(clip).unwrap();
    assert_eq!(style.get("overflow-clip-margin").map(String::as_str), Some("10px"));
    let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
    assert_eq!(prepared.hit_test(&tree, &scroll, 59., 5.), Some(child));
    assert_ne!(prepared.hit_test(&tree, &scroll, 60., 5.), Some(child));
    let image = obscura_render::paint_dom(&tree, (100., 40.), None).unwrap();
    assert_eq!(image.pixel(59, 5).unwrap().green(), 128);
    assert_ne!(image.pixel(60, 5).unwrap().green(), 128);
}

#[test]
fn size_and_style_containment_keep_body_background_and_overflow_off_the_canvas() {
    for (selector, kind) in [("html", "style"), ("body", "size")] {
        let tree = parse_html(&format!("<style>html,body{{width:40px;height:40px;margin:0}}
            body{{overflow:hidden;background:red}} {selector}{{contain:{kind}}}
            p{{margin:0;width:80px;height:80px;background:green}}</style><p></p>"));
        let img = obscura_render::paint_dom(&tree, (80., 80.), None).unwrap();
        assert_eq!(img.pixel(20, 20).unwrap().green(), 128);
        let outside = img.pixel(60, 20).unwrap();
        assert_eq!(outside.red(), outside.green(), "{selector} {kind}");
    }
}
