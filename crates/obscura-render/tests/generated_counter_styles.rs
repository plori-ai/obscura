#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::dom::layout_dom;

#[test]
fn generated_counters_use_the_named_system_and_padding() {
    let tree = parse_html("<style>@counter-style places {system:numeric;symbols:'a' 'b';pad:5 'x'}
        p{counter-reset:item 5}p::before{content:counter(item,places)}</style><p id=host></p>");
    let layout = layout_dom(&tree,(320.,180.));
    let style = &layout.styles[&tree.get_element_by_id("host").unwrap()];
    assert_eq!(style.before_content.as_deref(), Some("xxbab"));
}

#[test]
fn calculated_counter_descriptors_require_a_dimensionless_result() {
    let tree = parse_html("<style>@counter-style letters { system: fixed calc(8 + sign(1em - 2px));
        symbols: x y; pad: calc(3px) z } p { counter-reset: c 9 } p::before { content: counter(c,letters) }
        </style><p id=host></p>");
    let layout = layout_dom(&tree, (320., 180.));
    assert_eq!(layout.styles[&tree.get_element_by_id("host").unwrap()].before_content.as_deref(), Some("x"));
}

#[test]
fn fixed_and_additive_builtin_styles_supply_their_descriptors_to_extending_rules() {
    let tree = parse_html("<style>@counter-style long-roman { system: extends upper-roman; range: 1 infinite }
        p { counter-reset: c 4002 } p::before { content: counter(c, long-roman) ' ' counter(c, cjk-heavenly-stem) }
        </style><p id=host></p>");
    let layout = layout_dom(&tree, (320., 180.));
    assert_eq!(layout.styles[&tree.get_element_by_id("host").unwrap()].before_content.as_deref(), Some("MMMMII 四〇〇二"));
}

#[test]
fn inside_markers_share_the_baseline_of_text_next_to_an_atomic_inline() {
    let render = |body: &str| {
        let tree = parse_html(&format!("<style>*{{padding:0;margin:0}}
            li{{list-style:armenian inside}} span{{display:inline-block;width:1px;height:50px}}
            </style>{body}"));
        obscura_render::paint_dom(&tree, (200., 80.), None).unwrap()
    };
    let list = render("<ol><li>Filler Text<span></span></li></ol>");
    let reference = render("<p>Ա. Filler Text<span></span></p>");
    assert!(list.data() == reference.data());
}

#[test]
fn outside_marker_ink_and_item_text_use_the_same_first_baseline() {
    let tree = parse_html("<style>*{margin:0}ol{padding-left:60px}
        li{font:20px/44px sans-serif;color:blue}
        li::marker{content:'A';color:red}</style><ol><li>A</li></ol>");
    let image = obscura_render::paint_dom(&tree, (180., 80.), None).unwrap();
    let first_ink = |marker: bool| image.pixels().chunks(image.width() as usize).position(|row| {
        row.iter().any(|pixel| if marker { pixel.red() > 180 && pixel.blue() < 50 }
            else { pixel.blue() > 180 && pixel.red() < 50 })
    });
    assert!(first_ink(true).is_some());
    assert_eq!(first_ink(true), first_ink(false));
}

#[test]
fn marker_images_inherit_and_a_shorthand_resets_the_image() {
    let tree = parse_html("<style>body{margin:0}ol{margin:0;padding-left:60px;
        list-style:linear-gradient(red, red) square}li{font:20px/32px sans-serif}
        #reset{list-style:circle}</style><ol><li id=picture>A</li><li id=reset>B</li></ol>");
    let img = obscura_render::paint_dom(&tree, (160., 80.), None).unwrap();
    let red_pixels = |start: usize| img.pixels().chunks(160).skip(start).take(32)
        .flat_map(|row| &row[..60]).filter(|p| p.red() > 200 && p.green() < 40 && p.blue() < 40).count();
    assert!(red_pixels(0) > 100);
    assert_eq!(red_pixels(32), 0);
}

#[test]
fn generated_numbers_use_the_system_of_an_anonymous_symbol_list() {
    let tree = parse_html(r#"<style>p{counter-reset:i 5}
        p::before{content:counter(i,symbols(numeric "o" "x"))}</style><p id=a></p>"#);
    let layout = layout_dom(&tree, (200., 80.));
    let style = &layout.styles[&tree.get_element_by_id("a").unwrap()];
    assert_eq!(style.before_content.as_deref(), Some("xox"));
}

#[test]
fn authored_inside_marker_uses_its_own_face_and_relative_size() {
    let render = |body: &str| {
        let tree = parse_html(&format!("<style>body,ul,p{{padding:0;margin:0}}
            li,p{{font:20px/60px sans-serif;list-style-position:inside}}
            li::marker,b{{font:bold 1.5em/60px monospace;color:red}}
            li::marker{{content:'mark '}}</style>{body}"));
        obscura_render::paint_dom(&tree, (240., 80.), None).unwrap()
    };
    assert!(render("<ul><li>Item</li></ul>").data() == render("<p><b>mark </b>Item</p>").data());
}

#[test]
fn chinese_counter_styles_join_nonempty_groups_and_collapse_zeros() {
    let tree = parse_html("<style>@counter-style formal {system:extends trad-chinese-formal;negative:'[' ']'}
        p::before{content:counter(n,simp-chinese-informal) ' '
        counter(n,trad-chinese-formal)}.a{counter-reset:n 100010001}.b{counter-reset:n -160010}
        .c{counter-reset:n 100000002}.d{counter-reset:n -100100042}.d::before{content:counter(n,formal)}</style><p id=a class=a></p><p id=b class=b></p><p id=c class=c></p><p id=d class=d></p>");
    let layout = layout_dom(&tree, (310., 180.));
    for (id, expected) in [("a", "一亿零一万零一 壹億零壹萬零壹"), ("b", "负十六万零十 負壹拾陸萬零壹拾"),
        ("c", "一亿零二 壹億零貳"), ("d", "[壹億零壹拾萬零肆拾貳]")] {
        let style = &layout.styles[&tree.get_element_by_id(id).unwrap()];
        assert_eq!(style.before_content.as_deref(), Some(expected), "{id}");
    }
}

#[test]
fn quirks_mode_list_items_outside_a_list_place_their_marker_inside() {
    for (doctype, lone) in [("", "inside"), ("<!doctype html>", "outside")] {
        let tree = parse_html(&format!("{doctype}<style>.author{{list-style-position:outside}}.back{{list-style-position:revert}}</style>
            <div><li id=lone></li><li id=author class=author></li><li id=back class=back></li></div>
            <section><ul><li id=listed></li></ul><menu><div><li id=nested class=back></li></div></menu></section>"));
        let prepared = obscura_render::prepare_dom(&tree, (300., 200.), None, &mut obscura_render::RenderResourceCache::default()).unwrap();
        let position = |id| prepared.computed_style(tree.get_element_by_id(id).unwrap()).unwrap()["list-style-position"].clone();
        assert_eq!([position("lone"), position("author"), position("back"), position("listed"), position("nested")],
            [lone, "outside", lone, "outside", "outside"], "{doctype}");
    }
}

#[test]
fn quirks_mode_lists_inside_a_stray_list_item_return_to_outside_markers() {
    let tree = parse_html("<style>.inside{list-style-position:inside}</style><div><li id=item>a<ul id=inner><li id=nested>b</li></ul>
        <ol class=inside id=authored><li id=authored-item>c</li></ol></li></div><menu><li id=listed>d<ul id=sublist><li id=subitem>e</li></ul></li></menu>");
    let prepared = obscura_render::prepare_dom(&tree, (300., 200.), None, &mut obscura_render::RenderResourceCache::default()).unwrap();
    let position = |id| prepared.computed_style(tree.get_element_by_id(id).unwrap()).unwrap()["list-style-position"].clone();
    assert_eq!(["item", "inner", "nested", "authored", "authored-item", "listed", "sublist", "subitem"].map(position),
        ["inside", "outside", "outside", "inside", "inside", "outside", "outside", "outside"]);
}

#[test]
fn marker_rules_behind_functional_pseudo_classes_and_selector_lists_apply() {
    let tree = parse_html("<style>li::marker{content:'a'}li:nth-child(2)::marker, li:not(.x):nth-of-type(3)::marker{content:'b'}
        li:is(.c, .d)::marker{content:'c'}li:has(> i)::marker{content:'d'}</style>
        <ol><li id=one>1</li><li id=two>2</li><li id=three>3</li><li id=four class=d>4</li><li id=five><i>5</i></li></ol>");
    let prepared = obscura_render::prepare_dom(&tree, (300., 200.), None, &mut obscura_render::RenderResourceCache::default()).unwrap();
    let content = |id| prepared.computed_named_pseudo_style(&tree, tree.get_element_by_id(id).unwrap(), "marker",
        obscura_render::CssMediaType::Screen, &mut Default::default(), &Default::default()).unwrap()["content"].clone();
    assert_eq!(["one", "two", "three", "four", "five"].map(content), ["\"a\"", "\"b\"", "\"b\"", "\"c\"", "\"d\""]);
}

#[test]
fn the_marker_text_takes_its_own_text_transform_and_not_the_items() {
    // CSS Lists 3: `text-transform` applies to ::marker, and the UA rule gives it `none`, so the item's
    // transform does not reach the marker. Inside and outside markers follow the same rule.
    let render = |css: &str, body: &str| {
        let tree = parse_html(&format!("<style>*{{margin:0}}body{{font:16px/20px sans-serif}}ul{{padding-left:60px}}{css}</style>{body}"));
        obscura_render::paint_dom(&tree, (240., 120.), None).unwrap()
    };
    for position in ["inside", "outside"] {
        let lists = |marker: &str| format!("ul{{list-style:{position} {marker}}}");
        let upper = render(&(lists("'ab cd '") + "li::marker{text-transform:uppercase}"), "<ul><li>x</li></ul>");
        assert!(upper.data() == render(&lists("'AB CD '"), "<ul><li>x</li></ul>").data(), "{position} string");
        let alpha = render(&(lists("lower-alpha") + "li::marker{text-transform:uppercase}"), "<ul><li>x</li></ul>");
        assert!(alpha.data() == render(&lists("upper-alpha"), "<ul><li>x</li></ul>").data(), "{position} counter");
        let content = render(&(lists("disc") + "li::marker{content:'ab ';text-transform:capitalize}"), "<ul><li>x</li></ul>");
        assert!(content.data() == render(&(lists("disc") + "li::marker{content:'Ab '}"), "<ul><li>x</li></ul>").data(), "{position} content");
        let item = render(&(lists("lower-alpha") + "li{text-transform:uppercase}"), "<ul><li>x</li></ul>");
        assert!(item.data() == render(&lists("lower-alpha"), "<ul><li>X</li></ul>").data(), "{position} item transform");
    }
}

#[test]
fn summary_is_a_list_item_with_a_disclosure_marker_that_decorations_skip() {
    // HTML rendering: `details > summary:first-of-type` is a list item with an inside disclosure
    // marker, closed or open. Chrome draws the predefined symbol markers as shapes, so a text
    // decoration on the item or its ancestors covers the text and not the marker.
    let render = |body: &str| {
        let tree = parse_html(&format!("<style>*{{margin:0;padding:0}}body{{font:20px/28px sans-serif}}</style>{body}"));
        obscura_render::paint_dom(&tree, (240., 60.), None).unwrap()
    };
    let item = |marker: &str, deco: &str| render(&format!("<ul><li style='list-style:{marker} inside'><span style='{deco}'>s</span></li></ul>"));
    let underline = "text-decoration:underline";
    assert!(render("<details><summary>s</summary></details>").data() == item("disclosure-closed", "").data());
    assert!(render("<details open><summary>s</summary></details>").data() == item("disclosure-open", "").data());
    assert!(render("<details><summary style='text-decoration:underline'>s</summary></details>").data() == item("disclosure-closed", underline).data());
    assert!(render("<details style='text-decoration:underline'><summary>s</summary></details>").data() == item("disclosure-closed", underline).data());
    for marker in ["disc", "square"] {
        assert!(render(&format!("<ul><li style='list-style:{marker} inside;{underline}'>s</li></ul>")).data() == item(marker, underline).data(), "{marker}");
    }
    assert!(render("<ul><li style='list-style:decimal inside;text-decoration:underline'>s</li></ul>").data()
        != item("decimal", underline).data(), "a counter marker is text and takes the decoration");

    let tree = parse_html("<details open><summary id=a>a</summary><summary id=b>b</summary></details><div><summary id=c>c</summary></div>");
    let prepared = obscura_render::prepare_dom(&tree, (300., 200.), None, &mut obscura_render::RenderResourceCache::default()).unwrap();
    let style = |id, name: &str| prepared.computed_style(tree.get_element_by_id(id).unwrap()).unwrap()[name].clone();
    assert_eq!([style("a", "display"), style("a", "list-style-type"), style("a", "list-style-position")],
        ["list-item", "disclosure-open", "inside"]);
    assert_eq!([style("b", "display"), style("c", "display")], ["block", "block"]);
}

#[test]
fn a_closed_disclosure_marker_points_in_the_inline_direction() {
    // CSS Counter Styles 3 section 6.4: disclosure-closed is U+25B8 in left-to-right and U+25C2 in
    // right-to-left text, whether the direction is set on the item or inherited from the list.
    let render = |body: &str| {
        let tree = parse_html(&format!("<style>*{{margin:0;padding:0}}body{{font:20px/28px sans-serif}}li{{list-style-position:inside}}</style>{body}"));
        obscura_render::paint_dom(&tree, (200., 40.), None).unwrap()
    };
    let expected = render("<ul dir=rtl><li style=\"list-style-type:'\u{25C2} '\">s</li></ul>");
    assert!(render("<ul dir=rtl><li style='list-style-type:disclosure-closed'>s</li></ul>").data() == expected.data());
    assert!(render("<ul><li dir=rtl style='list-style-type:disclosure-closed'>s</li></ul>").data() == expected.data());
    assert!(render("<ul><li style='list-style-type:disclosure-closed'>s</li></ul>").data()
        == render("<ul><li style=\"list-style-type:'\u{25B8} '\">s</li></ul>").data());
}
