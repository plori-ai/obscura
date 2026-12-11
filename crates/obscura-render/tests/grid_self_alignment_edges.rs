use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// self-start and self-end align a grid item to the start or end edge of the
// item's own writing mode along each axis of its area (CSS Box Alignment 3
// section 4.1), including when the grid's vertical axis runs bottom to top.
// Offsets are those Chrome reports.
#[test]
fn self_start_and_self_end_follow_the_grid_items_own_writing_mode() {
    let cases = [
        ("horizontal-tb", "rtl", "vertical-lr", "ltr", "self-start", (0.0, 0.0)),
        ("horizontal-tb", "rtl", "vertical-lr", "ltr", "self-end", (10.0, 10.0)),
        ("horizontal-tb", "rtl", "vertical-lr", "rtl", "self-start", (0.0, 10.0)),
        ("horizontal-tb", "rtl", "vertical-lr", "rtl", "self-end", (10.0, 0.0)),
        ("horizontal-tb", "rtl", "vertical-rl", "ltr", "self-start", (10.0, 0.0)),
        ("horizontal-tb", "rtl", "vertical-rl", "ltr", "self-end", (0.0, 10.0)),
        ("horizontal-tb", "rtl", "vertical-rl", "rtl", "self-start", (10.0, 10.0)),
        ("horizontal-tb", "rtl", "vertical-rl", "rtl", "self-end", (0.0, 0.0)),
        ("vertical-lr", "rtl", "horizontal-tb", "ltr", "self-start", (0.0, 0.0)),
        ("vertical-lr", "rtl", "horizontal-tb", "ltr", "self-end", (10.0, 10.0)),
        ("vertical-lr", "rtl", "horizontal-tb", "rtl", "self-start", (10.0, 0.0)),
        ("vertical-lr", "rtl", "horizontal-tb", "rtl", "self-end", (0.0, 10.0)),
        ("vertical-lr", "rtl", "vertical-lr", "ltr", "self-start", (0.0, 0.0)),
        ("vertical-lr", "rtl", "vertical-lr", "ltr", "self-end", (10.0, 10.0)),
        ("vertical-lr", "rtl", "vertical-lr", "rtl", "self-start", (0.0, 10.0)),
        ("vertical-lr", "rtl", "vertical-lr", "rtl", "self-end", (10.0, 0.0)),
        ("vertical-lr", "rtl", "vertical-rl", "ltr", "self-start", (10.0, 0.0)),
        ("vertical-lr", "rtl", "vertical-rl", "ltr", "self-end", (0.0, 10.0)),
        ("vertical-lr", "rtl", "vertical-rl", "rtl", "self-start", (10.0, 10.0)),
        ("vertical-lr", "rtl", "vertical-rl", "rtl", "self-end", (0.0, 0.0)),
        ("vertical-rl", "rtl", "horizontal-tb", "ltr", "self-start", (0.0, 0.0)),
        ("vertical-rl", "rtl", "horizontal-tb", "ltr", "self-end", (10.0, 10.0)),
        ("vertical-rl", "rtl", "horizontal-tb", "rtl", "self-start", (10.0, 0.0)),
        ("vertical-rl", "rtl", "horizontal-tb", "rtl", "self-end", (0.0, 10.0)),
        ("vertical-rl", "rtl", "vertical-lr", "ltr", "self-start", (0.0, 0.0)),
        ("vertical-rl", "rtl", "vertical-lr", "ltr", "self-end", (10.0, 10.0)),
        ("vertical-rl", "rtl", "vertical-lr", "rtl", "self-start", (0.0, 10.0)),
        ("vertical-rl", "rtl", "vertical-lr", "rtl", "self-end", (10.0, 0.0)),
        ("vertical-rl", "rtl", "vertical-rl", "ltr", "self-start", (10.0, 0.0)),
        ("vertical-rl", "rtl", "vertical-rl", "ltr", "self-end", (0.0, 10.0)),
        ("vertical-rl", "rtl", "vertical-rl", "rtl", "self-start", (10.0, 10.0)),
        ("vertical-rl", "rtl", "vertical-rl", "rtl", "self-end", (0.0, 0.0)),    ];
    for (grid_mode, grid_direction, item_mode, item_direction, alignment, offset) in cases {
        let html = format!("<style>body{{margin:0}}main{{position:relative;display:grid;grid-template-columns:20px;\
            grid-template-rows:20px;width:20px;height:20px;writing-mode:{grid_mode};direction:{grid_direction}}}\
            i{{display:block;width:10px;height:10px;writing-mode:{item_mode};direction:{item_direction};\
            align-self:{alignment};justify-self:{alignment}}}</style><main id=g><i id=i></i></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        let (grid, item) = (rect("g"), rect("i"));
        assert_eq!((item.x - grid.x, item.y - grid.y), offset, "{grid_mode} {grid_direction} {item_mode} {item_direction} {alignment}");
    }
}

