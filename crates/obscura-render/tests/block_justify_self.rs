use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// `justify-self` aligns a block-level box in its block container's inline axis
// (CSS Box Alignment 3 section 6.1): a non-stretch value makes an auto inline
// size fit-content and places the box; `stretch` fills the container, also for
// a box in an orthogonal writing mode.
#[test]
fn justify_self_aligns_block_level_boxes_in_block_containers() {
    for direction in ["ltr", "rtl"] {
        for (alignment, width, start_offset) in [("start", 30., 0.), ("end", 30., 70.), ("center", 30., 35.), ("stretch", 100., 0.), ("normal", 100., 0.)] {
            let html = format!("<style>body{{margin:0}}main{{width:100px;direction:{direction}}}\
                div{{justify-self:{alignment}}}i{{display:inline-block;width:30px;height:5px}}</style>\
                <main id=m><div id=d><i></i></div></main>");
            let tree = parse_html(&html);
            let layout = layout_dom(&tree, (400., 300.));
            let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
            let (main, item) = (rect("m"), rect("d"));
            let offset = if direction == "ltr" { item.x - main.x } else { main.x + main.width - item.x - item.width };
            assert_eq!((item.width, offset), (width, start_offset), "{direction} {alignment}");
        }
    }
    for (alignment, width) in [("start", 20.), ("stretch", 40.)] {
        let html = format!("<style>body{{margin:0}}main{{width:40px}}div{{writing-mode:vertical-lr;justify-self:{alignment}}}\
            div::before{{content:'';display:block;width:20px;height:20px}}</style><main><div id=d></div></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        assert_eq!(layout.rects[&tree.get_element_by_id("d").unwrap()].width, width, "orthogonal {alignment}");
    }
}

// left and right name physical edges and self-start and self-end the edges of
// the box's own writing mode, here a vertical-rl box whose block start is its
// right edge, whatever the container's direction (CSS Box Alignment 3 section 6.1).
#[test]
fn physical_and_self_justify_self_values_of_block_level_boxes() {
    for (direction, alignment, offset) in [("ltr", "self-start", 20.), ("ltr", "self-end", 0.), ("ltr", "left", 0.),
        ("ltr", "right", 20.), ("rtl", "left", 0.), ("rtl", "right", 20.), ("rtl", "self-start", 20.), ("rtl", "self-end", 0.)] {
        let html = format!("<style>body{{margin:0}}main{{display:inline-block;width:40px;height:40px;direction:{direction}}}\
            div{{writing-mode:vertical-rl;justify-self:{alignment}}}div::before{{content:'';display:block;width:20px;height:20px}}\
            </style><main id=m><div id=d></div></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        assert_eq!(rect("d").x - rect("m").x, offset, "{direction} {alignment}");
    }
}

#[test]
fn justify_self_aligns_an_overflowing_box_unless_safe_in_every_writing_mode() {
    let cases = [
        ("vertical-lr", "ltr", "horizontal-tb", "ltr", "unsafe end", (0., -14.)),
        ("vertical-lr", "ltr", "horizontal-tb", "ltr", "unsafe center", (0., -7.)),
        ("vertical-lr", "ltr", "horizontal-tb", "ltr", "safe end", (0., 0.)),
        ("vertical-lr", "ltr", "horizontal-tb", "ltr", "end", (0., -14.)),
        ("vertical-lr", "ltr", "horizontal-tb", "ltr", "unsafe start", (0., 0.)),
        ("vertical-lr", "ltr", "vertical-rl", "rtl", "unsafe end", (0., -14.)),
        ("vertical-lr", "ltr", "vertical-rl", "rtl", "unsafe center", (0., -7.)),
        ("vertical-lr", "ltr", "vertical-rl", "rtl", "safe end", (0., 0.)),
        ("vertical-lr", "ltr", "vertical-rl", "rtl", "end", (0., -14.)),
        ("vertical-lr", "ltr", "vertical-rl", "rtl", "unsafe start", (0., 0.)),
        ("vertical-lr", "rtl", "horizontal-tb", "ltr", "unsafe end", (0., 0.)),
        ("vertical-lr", "rtl", "horizontal-tb", "ltr", "unsafe center", (0., -7.)),
        ("vertical-lr", "rtl", "horizontal-tb", "ltr", "safe end", (0., -14.)),
        ("vertical-lr", "rtl", "horizontal-tb", "ltr", "end", (0., 0.)),
        ("vertical-lr", "rtl", "horizontal-tb", "ltr", "unsafe start", (0., -14.)),
        ("vertical-lr", "rtl", "vertical-rl", "rtl", "unsafe end", (0., 0.)),
        ("vertical-lr", "rtl", "vertical-rl", "rtl", "unsafe center", (0., -7.)),
        ("vertical-lr", "rtl", "vertical-rl", "rtl", "safe end", (0., -14.)),
        ("vertical-lr", "rtl", "vertical-rl", "rtl", "end", (0., 0.)),
        ("vertical-lr", "rtl", "vertical-rl", "rtl", "unsafe start", (0., -14.)),
        ("vertical-rl", "ltr", "horizontal-tb", "ltr", "unsafe end", (-8., -14.)),
        ("vertical-rl", "ltr", "horizontal-tb", "ltr", "unsafe center", (-8., -7.)),
        ("vertical-rl", "ltr", "horizontal-tb", "ltr", "safe end", (-8., 0.)),
        ("vertical-rl", "ltr", "horizontal-tb", "ltr", "end", (-8., -14.)),
        ("vertical-rl", "ltr", "horizontal-tb", "ltr", "unsafe start", (-8., 0.)),
        ("vertical-rl", "ltr", "vertical-rl", "rtl", "unsafe end", (-8., -14.)),
        ("vertical-rl", "ltr", "vertical-rl", "rtl", "unsafe center", (-8., -7.)),
        ("vertical-rl", "ltr", "vertical-rl", "rtl", "safe end", (-8., 0.)),
        ("vertical-rl", "ltr", "vertical-rl", "rtl", "end", (-8., -14.)),
        ("vertical-rl", "ltr", "vertical-rl", "rtl", "unsafe start", (-8., 0.)),
        ("vertical-rl", "rtl", "horizontal-tb", "ltr", "unsafe end", (-8., 0.)),
        ("vertical-rl", "rtl", "horizontal-tb", "ltr", "unsafe center", (-8., -7.)),
        ("vertical-rl", "rtl", "horizontal-tb", "ltr", "safe end", (-8., -14.)),
        ("vertical-rl", "rtl", "horizontal-tb", "ltr", "end", (-8., 0.)),
        ("vertical-rl", "rtl", "horizontal-tb", "ltr", "unsafe start", (-8., -14.)),
        ("vertical-rl", "rtl", "vertical-rl", "rtl", "unsafe end", (-8., 0.)),
        ("vertical-rl", "rtl", "vertical-rl", "rtl", "unsafe center", (-8., -7.)),
        ("vertical-rl", "rtl", "vertical-rl", "rtl", "safe end", (-8., -14.)),
        ("vertical-rl", "rtl", "vertical-rl", "rtl", "end", (-8., 0.)),
        ("vertical-rl", "rtl", "vertical-rl", "rtl", "unsafe start", (-8., -14.)),
        ("horizontal-tb", "ltr", "horizontal-tb", "ltr", "unsafe end", (-14., 0.)),
        ("horizontal-tb", "ltr", "horizontal-tb", "ltr", "unsafe center", (-7., 0.)),
        ("horizontal-tb", "ltr", "horizontal-tb", "ltr", "safe end", (0., 0.)),
        ("horizontal-tb", "ltr", "horizontal-tb", "ltr", "end", (-14., 0.)),
        ("horizontal-tb", "ltr", "horizontal-tb", "ltr", "unsafe start", (0., 0.)),
        ("horizontal-tb", "ltr", "vertical-rl", "rtl", "unsafe end", (-14., 0.)),
        ("horizontal-tb", "ltr", "vertical-rl", "rtl", "unsafe center", (-7., 0.)),
        ("horizontal-tb", "ltr", "vertical-rl", "rtl", "safe end", (0., 0.)),
        ("horizontal-tb", "ltr", "vertical-rl", "rtl", "end", (-14., 0.)),
        ("horizontal-tb", "ltr", "vertical-rl", "rtl", "unsafe start", (0., 0.)),
        ("horizontal-tb", "rtl", "horizontal-tb", "ltr", "unsafe end", (0., 0.)),
        ("horizontal-tb", "rtl", "horizontal-tb", "ltr", "unsafe center", (-7., 0.)),
        ("horizontal-tb", "rtl", "horizontal-tb", "ltr", "safe end", (-14., 0.)),
        ("horizontal-tb", "rtl", "horizontal-tb", "ltr", "end", (0., 0.)),
        ("horizontal-tb", "rtl", "horizontal-tb", "ltr", "unsafe start", (-14., 0.)),
        ("horizontal-tb", "rtl", "vertical-rl", "rtl", "unsafe end", (0., 0.)),
        ("horizontal-tb", "rtl", "vertical-rl", "rtl", "unsafe center", (-7., 0.)),
        ("horizontal-tb", "rtl", "vertical-rl", "rtl", "safe end", (-14., 0.)),
        ("horizontal-tb", "rtl", "vertical-rl", "rtl", "end", (0., 0.)),
        ("horizontal-tb", "rtl", "vertical-rl", "rtl", "unsafe start", (-14., 0.)),
    ];
    for (mode, direction, item_mode, item_direction, justify, offset) in cases {
        let size = if mode == "horizontal-tb" { "width:30px;height:36px" } else { "width:36px;height:30px" };
        let html = format!("<style>body{{margin:0}}main{{display:inline-block;position:relative;margin:15px;writing-mode:{mode};\
            direction:{direction};{size}}}i{{display:block;width:44px;height:44px;writing-mode:{item_mode};direction:{item_direction};\
            justify-self:{justify}}}</style><main id=m><i id=i></i></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        assert_eq!((rect("i").x - rect("m").x, rect("i").y - rect("m").y), offset, "{mode} {direction} {item_mode} {item_direction} {justify}");
    }
}
