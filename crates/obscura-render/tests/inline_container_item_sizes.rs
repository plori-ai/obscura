use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// An auto-width child of a definite-width inline-level container is sized by
// the container's own layout: stretched to the content box minus its margins
// in an inline-block (CSS 2.1 section 10.3.3), an inline grid (CSS Grid 2
// section 6.2) and a column inline flex container, and to its content in a row
// inline flex container (CSS Flexbox 1 section 9.2).
#[test]
fn auto_width_children_of_inline_level_containers_use_the_container_layout() {
    for padding in [0., 5.] {
        for (margins, margin_sum) in [("margin:0 3px 0 2px", 5.), ("", 0.)] {
            for (display, stretched) in [("inline-block", true), ("inline-grid", true),
                ("inline-flex;flex-direction:column", true), ("inline-flex", false)] {
                let html = format!("<style>body{{margin:0}}main{{display:{display};inline-size:50px;block-size:40px;\
                    border:2px solid;padding:0 {padding}px}}article{{block-size:10px;{margins}}}</style>\
                    <main><article id=a></article></main>");
                let tree = parse_html(&html);
                let layout = layout_dom(&tree, (400., 300.));
                let width = layout.rects[&tree.get_element_by_id("a").unwrap()].width;
                let expected = if stretched { 50. - margin_sum } else { 0. };
                assert_eq!(width, expected, "{display} padding {padding} {margins}");
            }
        }
    }
}

