#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

fn render(css: &str, content: &str) -> tiny_skia::Pixmap {
    let tree = parse_html(&format!("<style>*{{margin:0}}p{{font:20px/24px monospace}}{css}</style><p>{content}</p>"));
    paint_dom(&tree, (200.0, 100.0), None).unwrap()
}

#[test]
fn first_letter_includes_quotes_and_the_entire_grapheme() {
    let actual = render("p:first-letter{color:red}", "“a&#x301;”bc");
    let expected = render("", "<span style='color:red'>“a&#x301;”</span>bc");
    assert!(actual.data() == expected.data());
}

#[test]
fn dropped_initial_reserves_space_beside_the_second_and_third_lines() {
    let image = render("p::first-letter{initial-letter:3 drop;color:red}", "Abc<br>bc<br>bc<br>bc");
    let first_ink = |line: u32| {
        (0..image.width()).find(|&x| (line * 24..(line + 1) * 24).any(|y| {
            let p = image.pixel(x, y).unwrap();
            p.alpha() > 200 && p.red() < 100 && p.green() < 100 && p.blue() < 100
        })).unwrap()
    };
    assert!(first_ink(1) > first_ink(3) + 20);
    assert_eq!(first_ink(1), first_ink(2));
}

#[test]
fn first_line_uses_its_font_metrics_at_the_soft_wrap_boundary() {
    let actual = render("p{width:64px}p::first-line{font-size:32px;color:red}", "aa aa");
    let expected = render("p{width:64px}", "<span style='font-size:32px;color:red'>aa</span><br>aa");
    assert!(actual.data() == expected.data());
}

#[test]
fn dropped_initial_moves_with_its_inline_margins_and_the_paragraph_indent() {
    let shape = |css| {
        let style = format!("p::first-letter{{initial-letter:3;color:red}}{css}");
        let image = render(&style, "Abc<br>bc<br>bc");
        let position = |initial: bool, row: std::ops::Range<u32>| (0..image.width()).find(|&x| row.clone().any(|y| {
            let p = image.pixel(x, y).unwrap();
            p.alpha() > 200 && p.green() < 50 && p.blue() < 50 && (p.red() > 180) == initial
        })).unwrap() as i32;
        (position(true, 0..72), position(false, 24..48))
    };
    let (letter, second) = shape("");
    assert_eq!(shape("p{text-indent:7px}"), (letter + 14, second + 14));
    assert_eq!(shape("p::first-letter{margin-left:5px;margin-right:9px}"), (letter + 5, second + 14));
}

#[test]
fn punctuation_in_a_separate_inline_ends_its_first_letter_at_the_inline_boundary() {
    let actual = render("p::first-letter{color:red}", "<span>“</span>Abc");
    let expected = render("", "<span style='color:red'>“</span>Abc");
    assert!(actual.data() == expected.data());
}

#[test]
fn first_letter_selects_generated_text_before_the_first_dom_text_node() {
    let expected = render("", "<span style='color:red'>F</span>irst");
    for (content, text) in [("F", "irst"), ("First", "")] {
        let css = format!("p::before{{content:'{content}'}}p::first-letter{{color:red}}");
        assert!(render(&css, text).data() == expected.data(), "{content}");
    }
}

#[test]
fn the_first_line_includes_generated_text_inside_a_boxless_descendant() {
    let actual = render("p::first-line{color:red}.wrapper{display:contents}.prefix::before{content:'ab'}.prefix::after{content:' '}", "<span class=wrapper><i class=prefix></i>cd</span><br>ef");
    let expected = render("", "<span style='color:red'><i>ab </i>cd</span><br>ef");
    assert!(actual.data() == expected.data());
}

#[test]
fn a_short_paragraph_excludes_following_text_and_clears_the_next_initial() {
    let tree = parse_html("<style>*{margin:0}p{font:20px/24px monospace}.initial::first-letter{initial-letter:4;color:red}#next::first-letter{color:blue}</style><p class=initial>Xtext</p><p><span id=along>text</span></p><p class=initial id=next>Xtext</p>");
    let layout = obscura_render::layout_dom(&tree, (200.0, 220.0));
    assert!(layout.rects[&tree.get_element_by_id("along").unwrap()].x > 20.0);
    let image = paint_dom(&tree, (200.0, 220.0), None).unwrap();
    let rows = |red| (0..image.height()).filter(|&y| (0..image.width()).any(|x| {
        let c = image.pixel(x, y).unwrap();
        c.green() < 80 && if red { c.red() > 160 && c.blue() < 80 } else { c.blue() > 160 && c.red() < 80 }
    })).collect::<Vec<_>>();
    assert!(rows(true).last().unwrap() < rows(false).first().unwrap());
}

#[test]
fn the_first_line_background_covers_its_text_and_paints_behind_inline_children() {
    let actual = render("p::first-line{background:lime}b{background:cyan}", "ab<b>c</b>d<br>ef");
    let expected = render("b{background:cyan}", "<span style='background:lime'>ab<b>c</b>d</span><br>ef");
    assert!(actual.data() == expected.data());
}

#[test]
fn a_dropped_initial_avoids_every_float_along_its_block_extent() {
    let left_edge = |width, height| {
        let css = format!("i{{float:left;clear:left;width:25px;height:{height}px}}i + i{{width:{width}px}}p::first-letter{{initial-letter:3;color:red}}");
        let image = render(&css, "<i></i><i></i>Abc<br>def<br>ghi<br>jkl");
        (0..image.width()).find(|&x| (0..image.height()).any(|y| {
            let p = image.pixel(x, y).unwrap();
            p.red() > 160 && p.green() < 80 && p.blue() < 80
        })).unwrap()
    };
    assert_eq!(left_edge(55, 30), left_edge(25, 30) + 30);
    assert_eq!(left_edge(55, 90), left_edge(25, 90));
}

#[test]
fn the_first_letter_background_uses_the_selected_glyph_box() {
    let actual = render("p::first-letter{background:green;color:green}", "Abc");
    let expected = render("span{background:green;color:green}", "<span>A</span>bc");
    assert!(actual.data() == expected.data());
}

#[test]
fn typographic_backgrounds_tile_a_raster_image_over_the_text_box() {
    let url = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M/wHwAEBgIApD5fRAAAAABJRU5ErkJggg==";
    for selector in ["p::first-letter", "p::first-line"] {
        let css = format!("{selector}{{color:lime;background-image:url('{url}')}}");
        let solid = format!("{selector}{{color:lime;background-color:lime}}");
        let actual = render(&css, "Abc");
        let expected = render(&solid, "Abc");
        assert!(actual.data() == expected.data(), "{selector}");
    }
}

#[test]
fn the_initial_and_its_originating_line_resolve_indents_against_their_own_widths() {
    for (direction, change) in [("ltr", 10), ("rtl", -10)] {
        let offset = |width, percent| {
            let css = format!("p{{width:{width}px;direction:{direction};text-indent:{percent}%}}p::first-letter{{initial-letter:2;color:red}}");
            let image = render(&css, "River delta<br>green field");
            (0..image.width()).find(|&x| (0..image.height()).any(|y| {
                let pixel = image.pixel(x, y).unwrap();
                pixel.red() > 180 && pixel.green() < 80 && pixel.blue() < 80
            })).unwrap() as i32
        };
        let shift = |width| offset(width, 10) - offset(width, 0);
        assert_eq!(shift(180) - shift(80), change);
    }
}
