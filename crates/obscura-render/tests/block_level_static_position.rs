use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// A block-level absolutely positioned box among inline content takes its static
// position at the line-start edge: at the top of the line it starts, or below
// that line when in-flow content precedes it there (Chrome's observable
// behaviour for the hypothetical box of CSS 2.1 section 10.3.7).
#[test]
fn block_level_static_positions_follow_the_line_that_holds_the_preceding_content() {
    let cases = [
        ("A<br><div id=x></div>B", 1, 2),
        ("A<br>B<div id=x></div>", 2, 2),
        ("<b style='border:1px solid;padding:0 3px'>A<br>B<div id=x></div></b>", 2, 2),
        ("<b>A<br><div id=x></div>B</b>", 1, 2),
        (" <div id=x></div> A", 0, 1),
        ("A <div id=x></div> B", 1, 1),
        ("A<br><div id=x></div>", 1, 1),
        ("<span>A <div id=x></div></span>", 1, 1),
    ];
    for direction in ["ltr", "rtl"] {
        for align in ["start", "center"] {
            for (content, line, lines) in cases {
                let html = format!(r#"<style>
                    body {{ margin:0 }}
                    main {{ position:relative;width:180px;padding:5px 9px;border:2px solid;
                        font:15px/23px monospace;direction:{direction};text-align:{align} }}
                    #x {{ position:absolute;width:7px;height:9px }}
                </style><main id=parent>{content}</main>"#);
                let tree = parse_html(&html);
                let layout = layout_dom(&tree, (400., 300.));
                let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
                let parent = rect("parent");
                let x = rect("x");
                let left = if direction == "ltr" { parent.x + 11. } else { parent.x + 11. + 180. - 7. };
                let top = parent.y + 7. + 23. * line as f32;
                assert_eq!((x.x, x.y), (left, top), "{content} {direction} {align}");
                assert_eq!(parent.height, 14. + 23. * lines as f32, "{content} {direction} {align}");
            }
        }
    }
}
