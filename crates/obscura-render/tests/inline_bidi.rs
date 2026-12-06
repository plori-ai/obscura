#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

fn render(css: &str, content: &str) -> tiny_skia::Pixmap {
    let tree = parse_html(&format!("<style>*{{margin:0}}p{{font:20px/24px monospace}}{css}</style><p>{content}</p>"));
    paint_dom(&tree, (200.0, 100.0), None).unwrap()
}

#[test]
fn inline_directional_override_preserves_the_outer_paragraph_order() {
    let actual = render("span{unicode-bidi:bidi-override;direction:rtl}", "X<span>ABC</span>Y");
    let expected = render("", "XCBAY");
    assert!(actual.data() == expected.data());
}

#[test]
fn automatic_paragraph_direction_uses_the_first_eligible_text_node() {
    for content in [
        "42 <span>עברית</span> (abc)",
        "42 <bdi>abc</bdi><i>عربي</i> (abc)",
        "<script>void 0</script><style>i{color:black}</style><span dir=ltr>abc</span> עברית",
        "<textarea hidden>abc</textarea><span dir=invalid>עברית</span> (abc)",
    ] {
        let actual = render("", &format!("<div dir=auto>{content}</div>"));
        let expected = render("", &format!("<div dir=rtl>{content}</div>"));
        assert!(actual.data() == expected.data(), "{content}");
    }
}
