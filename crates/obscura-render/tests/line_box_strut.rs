use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// Every line box starts with a strut of the block's font and line height
// (CSS 2.1 section 10.8.1), so a line of short atomic inlines is at least one
// line height tall; the quirks-mode line height calculation leaves the strut
// out of lines without text.
#[test]
fn lines_of_atomic_inlines_keep_the_strut_outside_quirks_mode() {
    for (doctype, strut) in [("<!doctype html>", true), ("", false)] {
        for align in ["top", "middle", "bottom"] {
            for count in [1, 2] {
                let atoms = "<i></i>".repeat(count);
                let html = format!("{doctype}<style>body{{margin:0}}main{{font:15px/29px monospace}}\
                    i{{display:inline-block;width:11px;height:7px;vertical-align:{align}}}</style><main id=m>{atoms}</main>");
                let tree = parse_html(&html);
                let layout = layout_dom(&tree, (300., 200.));
                let height = layout.rects[&tree.get_element_by_id("m").unwrap()].height;
                assert_eq!(height, if strut { 29. } else { 7. }, "{doctype} {align} {count}");
            }
        }
    }
}
