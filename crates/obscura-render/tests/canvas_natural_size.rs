use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// A canvas's width and height attributes give its natural size and ratio
// (HTML 4.12.5 and 15.4.3), not the width and height properties, so a
// percentage or authored size in one axis transfers through that ratio.
#[test]
fn canvas_attributes_give_the_natural_size_and_ratio() {
    let cases = [
        ("", "", (300., 150.)),
        ("width=5 height=5", "", (5., 5.)),
        ("width=5 height=5", "height:20px", (20., 20.)),
        ("width=5 height=5", "width:50%", (100., 100.)),
        ("width=40", "", (40., 150.)),
        ("width=40 height=20", "height:100%", (240., 120.)),
        ("width=-3 height=abc", "", (300., 150.)),
    ];
    for (attributes, css, size) in cases {
        let html = format!("<style>body{{margin:0}}div{{width:200px;height:120px}}canvas{{display:block;{css}}}</style>\
            <div><canvas id=c {attributes}></canvas></div>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = layout.rects[&tree.get_element_by_id("c").unwrap()];
        assert_eq!((rect.width, rect.height), size, "{attributes} {css}");
    }
}

