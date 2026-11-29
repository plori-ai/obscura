use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// The static position of an absolutely positioned flex child follows
// justify-content as if it were the sole flex item, so space-between falls back
// to flex-start, which a reversed main axis places at its end (CSS Flexbox 1
// section 4.1, CSS Box Alignment 3 section 5.1). Offsets are those Chrome reports.
#[test]
fn space_between_places_absolute_flex_children_at_flex_start() {
    let cases = [
        ("horizontal-tb", "ltr", "row", (0.0, 0.0), (0.0, 0.0)),
        ("horizontal-tb", "ltr", "row-reverse", (40.0, 0.0), (70.0, 0.0)),
        ("horizontal-tb", "ltr", "column", (0.0, 0.0), (0.0, 0.0)),
        ("horizontal-tb", "ltr", "column-reverse", (0.0, 10.0), (0.0, 0.0)),
        ("horizontal-tb", "rtl", "row", (40.0, 0.0), (70.0, 0.0)),
        ("horizontal-tb", "rtl", "row-reverse", (0.0, 0.0), (0.0, 0.0)),
        ("horizontal-tb", "rtl", "column", (40.0, 0.0), (70.0, 0.0)),
        ("horizontal-tb", "rtl", "column-reverse", (40.0, 10.0), (70.0, 0.0)),
        ("vertical-lr", "ltr", "row", (0.0, 0.0), (0.0, 0.0)),
        ("vertical-lr", "ltr", "row-reverse", (0.0, 10.0), (0.0, 0.0)),
        ("vertical-lr", "ltr", "column", (0.0, 0.0), (0.0, 0.0)),
        ("vertical-lr", "ltr", "column-reverse", (40.0, 0.0), (70.0, 0.0)),
        ("vertical-lr", "rtl", "row", (0.0, 10.0), (0.0, 0.0)),
        ("vertical-lr", "rtl", "row-reverse", (0.0, 0.0), (0.0, 0.0)),
        ("vertical-lr", "rtl", "column", (0.0, 10.0), (0.0, 0.0)),
        ("vertical-lr", "rtl", "column-reverse", (40.0, 10.0), (70.0, 0.0)),
        ("vertical-rl", "ltr", "row", (40.0, 0.0), (70.0, 0.0)),
        ("vertical-rl", "ltr", "row-reverse", (40.0, 10.0), (70.0, 0.0)),
        ("vertical-rl", "ltr", "column", (40.0, 0.0), (70.0, 0.0)),
        ("vertical-rl", "ltr", "column-reverse", (0.0, 0.0), (0.0, 0.0)),
        ("vertical-rl", "rtl", "row", (40.0, 10.0), (70.0, 0.0)),
        ("vertical-rl", "rtl", "row-reverse", (40.0, 0.0), (70.0, 0.0)),
        ("vertical-rl", "rtl", "column", (40.0, 10.0), (70.0, 0.0)),
        ("vertical-rl", "rtl", "column-reverse", (0.0, 10.0), (0.0, 0.0)),    ];
    for (mode, direction, flow, first, second) in cases {
        let html = format!("<style>body{{margin:0}}main{{display:flex;position:relative;width:80px;height:20px;\
            writing-mode:{mode};direction:{direction};flex-flow:{flow};justify-content:space-between}}\
            #a{{position:absolute;width:40px;height:10px}}#b{{position:absolute;width:10px;height:20px}}</style>\
            <main id=m><div id=a></div><div id=b></div></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        let m = rect("m");
        let at = |id| { let r = rect(id); (r.x - m.x, r.y - m.y) };
        assert_eq!((at("a"), at("b")), (first, second), "{mode} {direction} {flow}");
    }
}

// justify-content: normal behaves as flex-start in a flex container (CSS Box
// Alignment 3 section 5.1), so an absolutely positioned child's static position
// is at the main-start edge, the end edge of a reversed main axis, unlike start.
// Offsets are those Chrome reports.
#[test]
fn normal_justify_content_places_absolute_flex_children_at_flex_start() {
    let cases = [
        ("row", "", "ltr", (2.0, 1.0)),
        ("row", "", "rtl", (10.0, 1.0)),
        ("row", "start", "ltr", (2.0, 1.0)),
        ("row", "start", "rtl", (10.0, 1.0)),
        ("row-reverse", "", "ltr", (10.0, 1.0)),
        ("row-reverse", "", "rtl", (2.0, 1.0)),
        ("row-reverse", "start", "ltr", (2.0, 1.0)),
        ("row-reverse", "start", "rtl", (10.0, 1.0)),
        ("column", "", "ltr", (2.0, 1.0)),
        ("column", "", "rtl", (10.0, 1.0)),
        ("column", "start", "ltr", (2.0, 1.0)),
        ("column", "start", "rtl", (10.0, 1.0)),
        ("column-reverse", "", "ltr", (2.0, 5.0)),
        ("column-reverse", "", "rtl", (10.0, 5.0)),
        ("column-reverse", "start", "ltr", (2.0, 1.0)),
        ("column-reverse", "start", "rtl", (10.0, 1.0)),    ];
    for (flow, justify, direction, offset) in cases {
        let justify = if justify.is_empty() { String::new() } else { format!("justify-content:{justify};") };
        let html = format!("<style>body{{margin:0}}main{{display:flex;position:relative;padding:1px 2px;border:1px solid;\
            height:10px;width:16px;flex-flow:{flow};{justify}direction:{direction}}}i{{position:absolute;height:6px;width:8px}}\
            </style><main id=m><i id=i></i></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        let (m, i) = (rect("m"), rect("i"));
        assert_eq!((i.x - m.x - 1., i.y - m.y - 1.), offset, "{flow} {justify} {direction}");
    }
}
