#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::dom::layout_dom;

#[test]
fn quotation_marks_follow_language_and_the_depth_of_generated_content() {
    let tree = parse_html("<div lang=de><q id=outer>Hallo <q id=inner lang=ja>語<q id=deep>文</q></q></q></div>
        <aside style='quotes:&quot;(&quot; &quot;)&quot;'><q id=custom>Hi</q></aside>");
    let layout = layout_dom(&tree,(320.,180.));
    for (id,open,close) in [("outer","„","“"),("inner","‚","‘"),("deep","『","』"),("custom","(",")")] {
        let style = &layout.styles[&tree.get_element_by_id(id).unwrap()];
        assert_eq!(style.before_content.as_deref(),Some(open));
        assert_eq!(style.after_content.as_deref(),Some(close));
    }
}

fn ink_extent(html: &str) -> (usize, usize) {
    let image = obscura_render::paint_dom(&parse_html(html), (300., 60.), None).unwrap();
    let xs: Vec<_> = image.pixels().iter().enumerate()
        .filter(|(_, p)| p.red() < 128 && p.alpha() > 0).map(|(i, _)| i % 300).collect();
    (*xs.iter().min().unwrap(), *xs.iter().max().unwrap())
}

#[test]
fn plain_generated_text_shares_the_line_and_its_white_space_with_the_host_text() {
    let style = "<style>body{margin:0;font:20px/30px sans-serif}.dot::before{content:'\u{2022}'}.wrap::before{content:'['}.wrap::after{content:']'}</style>";
    for (generated, literal) in [
        ("<p><span><q>quoted</q></span> text</p>", "<p>\u{201c}quoted\u{201d} text</p>"),
        ("<p class=dot> Filler Text</p>", "<p>\u{2022} Filler Text</p>"),
        ("<p><b class=wrap>bold</b> after</p>", "<p><b>[bold]</b> after</p>"),
    ] {
        assert_eq!(ink_extent(&format!("{style}{generated}")), ink_extent(&format!("{style}{literal}")), "{generated}");
    }
}
