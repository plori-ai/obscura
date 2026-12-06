#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

fn render(value: &str, text: &str) -> tiny_skia::Pixmap {
    let html = format!("<style>*{{margin:0}}p{{font:20px/24px monospace;width:4ch;{value}}}</style><p>{text}</p>");
    paint_dom(&parse_html(&html), (160.0, 96.0), None).unwrap()
}

#[path = "support/font_config.rs"]
mod font_config;

#[test]
fn soft_hyphens_are_invisible_when_breaks_are_disabled() {
    if font_config::rerun("soft_hyphens_are_invisible_when_breaks_are_disabled", &["hintfull.conf"]) { return; }
    let actual = render("hyphens:none", "ab&shy;cd&shy;ef");
    let expected = render("", "abcdef");
    assert!(actual.data() == expected.data());
}

#[test]
fn a_chosen_discretionary_break_paints_its_hyphenate_character() {
    if font_config::rerun("a_chosen_discretionary_break_paints_its_hyphenate_character", &["hintfull.conf"]) { return; }
    let actual = render("hyphens:manual;hyphenate-character:'='", "abc&shy;def");
    let expected = render("", "abc=<br>def");
    assert!(actual.data() == expected.data());
}

#[test]
fn wrapping_accounts_for_the_visible_marker_only_when_a_word_breaks() {
    if font_config::rerun("wrapping_accounts_for_the_visible_marker_only_when_a_word_breaks", &["hintfull.conf"]) { return; }
    let css = "width:5.1ch;hyphenate-character:'-'";
    for (word, lines) in [("12 4&shy;xx", "12 4-<br>xx"),
        ("12 45&shy;xx", "12<br>45xx"), ("12345&shy;xx", "12345-<br>xx"),
        ("12&shy;345", "12345")] {
        assert!(render(css, word).data() == render(css, lines).data(), "{word}");
    }
}

#[test]
fn preserved_spaces_hang_together_before_a_wrapped_word() {
    if font_config::rerun("preserved_spaces_hang_together_before_a_wrapped_word", &["hintfull.conf"]) { return; }
    let expected = render("width:6ch", "XX<br>XX");
    let actual = render("width:6ch;white-space:pre-wrap", "XX        XX");
    assert!(actual.data() == expected.data());
    let normal = render("width:4ch", "XX &#x3000;&#x3000;&#x3000;&#x3000; XX");
    assert!(normal.data() == expected.data());
    assert!(render("width:6ch;white-space:break-spaces", "XX        XX").data() != expected.data());
}
