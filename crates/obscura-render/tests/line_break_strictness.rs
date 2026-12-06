#![cfg(feature = "paint")]

use obscura_dom::parse_html;

fn min_content_width(text: &str, lang: &str, line_break: &str) -> f32 {
    let tree = parse_html(&format!(
        "<div id=t lang={lang} style='width:min-content;font:25px/32px sans-serif;line-break:{line_break}'>{text}</div>"
    ));
    let layout = obscura_render::layout_dom(&tree, (400.0, 200.0));
    layout.rects[&tree.get_element_by_id("t").unwrap()].width
}

#[test]
fn loose_breaking_in_chinese_and_japanese_allows_breaks_around_punctuation_suffixes_and_prefixes() {
    let pairs = [
        "漢・", "漢：", "漢；", "漢･", "漢‼", "漢⁇", "漢⁈", "漢⁉", "漢！", "漢？",
        "漢％", "漢￠", "＄漢", "￥漢",
    ];
    for pair in pairs {
        for lang in ["ja", "zh"] {
            let normal = min_content_width(pair, lang, "normal");
            let loose = min_content_width(pair, lang, "loose");
            assert!(loose < normal, "{pair} {lang}: loose {loose} normal {normal}");
        }
        assert_eq!(min_content_width(pair, "en", "loose"), min_content_width(pair, "en", "normal"), "{pair} en");
    }
    for pair in ["漢%", "$漢"] {
        assert_eq!(min_content_width(pair, "ja", "loose"), min_content_width(pair, "ja", "normal"), "{pair}");
    }
}
