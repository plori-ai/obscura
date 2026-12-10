use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

#[test]
fn replaced_block_size_keywords_follow_the_ratio() {
    let cases = [
        ("height:500px;max-width:50px;max-height:fit-content", (50., 30.)),
        ("height:500px;max-width:50px;max-height:max-content", (50., 30.)),
        ("height:500px;max-width:50px;max-height:min-content", (50., 30.)),
        ("height:500px;max-height:fit-content", (50., 30.)),
        ("height:fit-content", (50., 30.)),
        ("max-height:fit-content", (50., 30.)),
        ("height:min-content;max-width:30px", (40., 25.)),
        ("min-height:max-content;max-width:30px", (40., 25.)),
        ("width:50px;height:10px;min-height:fit-content", (60., 35.)),
        ("width:80px;height:500px;max-height:fit-content", (90., 50.)),
        ("width:30px;height:min-content", (40., 25.)),
        ("height:20px;min-height:fit-content", (50., 30.)),
    ];
    for (css, size) in cases {
        let html = format!("<style>body{{margin:0}}canvas{{display:block;border:3px solid;padding:2px;{css}}}</style>\
            <canvas id=c width=40 height=20></canvas>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = layout.rects[&tree.get_element_by_id("c").unwrap()];
        assert_eq!((rect.width, rect.height), size, "{css}");
    }
}

#[test]
fn replaced_stretch_width_fills_the_containing_block() {
    for (tag, sizing, height) in [("canvas", "content-box", 30.), ("canvas", "border-box", 20.), ("img", "content-box", 30.), ("img", "border-box", 20.)] {
        let html = format!("<style>body{{margin:0}}div{{width:50px;height:40px;display:inline-block}}\
            .t{{margin-inline:2px 3px;border:3px solid;padding:2px;width:stretch;height:20px;box-sizing:{sizing}}}</style>\
            <div><{tag} class=t id=c></{tag}></div>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = layout.rects[&tree.get_element_by_id("c").unwrap()];
        assert_eq!((rect.width, rect.height), (45., height), "{tag} {sizing}");
    }
}
