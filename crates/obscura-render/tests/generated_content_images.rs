#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{paint_dom, prepare_dom, RenderResourceCache};

const IMAGE: &str = "data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%20width='24'%20height='15'%3E%3Crect%20width='24'%20height='15'%20fill='green'/%3E%3C/svg%3E";

#[test]
fn generated_image_replaces_a_block_and_releases_its_cached_size_when_removed() {
    let tree = parse_html(&format!(r#"<style>body,p{{margin:0}}p{{content:url("{IMAGE}") / "a tile"}}</style><p id=box><b id=child>Original</b></p>"#));
    let box_id = tree.get_element_by_id("box").unwrap();
    let child_id = tree.get_element_by_id("child").unwrap();
    let mut resources = RenderResourceCache::default();
    let before = prepare_dom(&tree, (100., 60.), None, &mut resources).unwrap();
    let rect = before.document_rect(box_id).unwrap();
    assert_eq!((rect.width, rect.height), (24., 15.));
    assert!(before.document_rect(child_id).is_none());
    let image = paint_dom(&tree, (100., 60.), None).unwrap();
    assert_eq!(image.pixel(23, 14).unwrap().green(), 128);
    assert_ne!(image.pixel(24, 14).unwrap().green(), 128);

    tree.with_node_mut(box_id, |n| n.set_attribute("style", "content:normal".into()));
    let after = prepare_dom(&tree, (100., 60.), None, &mut resources).unwrap();
    assert_eq!(after.document_rect(box_id).unwrap().width, 100.);
    assert!(after.document_rect(child_id).is_some());
}

#[test]
fn replacement_on_the_root_suppresses_the_body_and_its_canvas_background() {
    let tree = parse_html(&format!(r#"<style>html{{content:url("{IMAGE}")}}body{{background:red}}</style><p>Original</p>"#));
    let image = paint_dom(&tree, (100., 60.), None).unwrap();
    let inside = image.pixel(23, 14).unwrap();
    assert_eq!((inside.red(), inside.green(), inside.blue()), (0, 128, 0));
    let outside = image.pixel(25, 16).unwrap();
    assert_eq!(outside.red(), outside.green());
}

#[test]
fn alternative_content_does_not_paint_and_can_only_contain_text_or_counters() {
    let tree = parse_html(r#"<style>p::before{content:"A/B" "C" / "spoken" counter(i)}</style><p id=host></p>"#);
    let layout = obscura_render::layout_dom(&tree, (100., 60.));
    assert_eq!(layout.styles[&tree.get_element_by_id("host").unwrap()].before_content.as_deref(), Some("A/BC"));
    for (value, valid) in [(r#"url(picture.svg) "label" / "alt""#, true),
        (r#""label" / url(picture.svg)"#, false), (r#""label" / no-open-quote"#, false)] {
        assert_eq!(obscura_render::style::supports_declaration("content", value), valid, "{value}");
    }
}

#[test]
fn content_uses_the_same_counter_grammar_before_and_after_the_speech_separator() {
    use obscura_render::style::specified_value;
    for (css, expected) in [
        (r#"counter(chapter, DeCiMal) / counters(section, '§', symbols(symbolic 'x'))"#,
         r#"counter(chapter) / counters(section, "§", symbols("x"))"#),
        (r#"open-quote 'a/b' / 'alternative' counter(année, upper-roman)"#,
         r#"open-quote "a/b" / "alternative" counter(année, upper-roman)"#),
    ] {
        assert_eq!(specified_value("content", css).as_deref(), Some(expected));
    }
    for css in [r#"'a' / counter(default)"#, r#"url(a.png) / open-quote"#,
        r#"counters(section, var)"#, r#"counter(section, symbols(alphabetic 'x'))"#] {
        assert_eq!(specified_value("content", css), None, "{css}");
    }
}
