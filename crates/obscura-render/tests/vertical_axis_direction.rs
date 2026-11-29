use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// In vertical-rl and vertical-lr the inline axis runs bottom to top when the
// direction is rtl (CSS Writing Modes 4 section 2.1), so a flex container's
// inline-axis start, whether its main or its cross axis, is the bottom edge.
#[test]
fn flex_alignment_starts_at_the_bottom_of_a_right_to_left_vertical_inline_axis() {
    let cases = [
        ("vertical-rl", "rtl", "row", "justify-content:start", 76.),
        ("vertical-rl", "ltr", "row", "justify-content:start", 0.),
        ("vertical-rl", "rtl", "row-reverse", "justify-content:start", 76.),
        ("vertical-rl", "rtl", "row", "justify-content:flex-end", 0.),
        ("vertical-rl", "rtl", "row", "justify-content:center", 38.),
        ("vertical-rl", "rtl", "column", "align-items:start", 76.),
        ("vertical-rl", "rtl", "column", "align-items:end", 0.),
        ("vertical-lr", "rtl", "row", "justify-content:start", 76.),
        ("vertical-lr", "ltr", "row", "justify-content:flex-end", 76.),
        ("vertical-lr", "rtl", "column", "align-items:flex-start", 76.),
    ];
    for (mode, direction, flow, alignment, offset) in cases {
        let html = format!("<style>body{{margin:0}}main{{display:flex;width:132px;height:90px;border:1px solid;\
            padding:2px 0 5px;writing-mode:{mode};direction:{direction};flex-direction:{flow};{alignment}}}\
            b{{display:block;width:19px;height:14px}}</style><main id=m><b id=b></b></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        assert_eq!(rect("b").y - rect("m").y - 3., offset, "{mode} {direction} {flow} {alignment}");
    }
}

// In a column flex container in a vertical writing mode the cross axis is the
// inline axis: self-start follows the item's own inline direction, and first and
// last baselines align to the physical top and bottom, swapped by wrap-reverse,
// whatever the direction (Chrome's observable behaviour for CSS Box Alignment 3
// section 9.3; the positions are those Chrome reports).
#[test]
fn self_and_baseline_alignment_on_the_inline_cross_axis_of_vertical_column_flex() {
    let cases = [
        ("vertical-lr", "ltr", "wrap-reverse", "baseline", 50.0),
        ("vertical-lr", "ltr", "wrap-reverse", "last baseline", 0.0),
        ("vertical-lr", "ltr", "wrap-reverse", "self-start", 0.0),
        ("vertical-lr", "ltr", "wrap", "baseline", 0.0),
        ("vertical-lr", "ltr", "wrap", "last baseline", 50.0),
        ("vertical-lr", "ltr", "wrap", "self-start", 0.0),
        ("vertical-lr", "rtl", "wrap-reverse", "baseline", 50.0),
        ("vertical-lr", "rtl", "wrap-reverse", "last baseline", 0.0),
        ("vertical-lr", "rtl", "wrap-reverse", "self-start", 50.0),
        ("vertical-lr", "rtl", "wrap", "baseline", 0.0),
        ("vertical-lr", "rtl", "wrap", "last baseline", 50.0),
        ("vertical-lr", "rtl", "wrap", "self-start", 50.0),
        ("vertical-rl", "ltr", "wrap-reverse", "baseline", 50.0),
        ("vertical-rl", "rtl", "wrap", "self-start", 50.0),
        ("vertical-rl", "rtl", "wrap", "last baseline", 50.0),
        ("vertical-rl", "rtl", "wrap-reverse", "baseline", 50.0),
    ];
    for (mode, direction, wrap, alignment, offset) in cases {
        let html = format!("<style>body{{margin:0}}main{{display:flex;width:100px;height:100px;flex-direction:column;\
            position:relative;writing-mode:{mode};direction:{direction};flex-wrap:{wrap};align-items:{alignment}}}\
            div{{width:100px;height:50px}}</style><main id=m><div id=i></div></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        assert_eq!(rect("i").y - rect("m").y, offset, "{mode} {direction} {wrap} {alignment}");
    }
}

// A horizontal item in a vertical column flex container has a baseline across the
// inline cross axis, so baseline alignment uses it in either direction (CSS Box
// Alignment 3 section 9); offsets are those Chrome reports.
#[test]
fn horizontal_items_align_by_baseline_on_the_inline_cross_axis() {
    for (mode, direction, alignment, padding, offsets) in [("vertical-rl", "ltr", "baseline", 0., (20., 0.)),
        ("vertical-lr", "ltr", "baseline", 0., (20., 0.)), ("vertical-rl", "ltr", "last baseline", 10., (70., 50.)),
        ("vertical-rl", "rtl", "baseline", 0., (20., 0.))] {
        let html = format!("<style>body{{margin:0}}main{{display:flex;flex-direction:column;height:100px;width:200px;\
            line-height:0;writing-mode:{mode};direction:{direction};align-items:{alignment}}}main>div{{flex:none;\
            writing-mode:horizontal-tb}}span{{display:inline-block;width:10px}}</style><main id=m><div id=a \
            style='padding-bottom:{padding}px'><span style='height:20px'></span></div><div id=b><span style='height:40px'></span></div></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        let m = rect("m");
        assert_eq!((rect("a").y - m.y, rect("b").y - m.y), offsets, "{mode} {direction} {alignment}");
    }
}

#[test]
fn baseline_items_share_baselines_on_the_inline_cross_axis_of_vertical_column_flex() {
    let items = ["flex: 1 10px;height: 10px;align-self: flex-start", "flex: 1 10px;height: 10px;align-self: center", "flex: 1 10px;height: 10px;align-self: flex-end", "flex: 1 10px;height: 10px;align-self: baseline", "flex: 1 10px;height: 10px;align-self: baseline; margin-inline-start: 5px;", "flex: 1 10px;height: auto;align-self: stretch", "flex: 1 10px;height: 30px;align-self: flex-start"];
    let cases: [(&str, &str, &str, [(f32, f32, f32, f32); 14]); 4] = [
        ("vertical-rl", "ltr", "column", [(60., 0., 10., 10.), (50., 10., 10., 10.), (40., 20., 10., 10.), (30., 5., 10., 10.), (20., 5., 10., 10.), (10., 0., 10., 30.), (0., 0., 10., 30.), (60., 30., 10., 10.), (50., 40., 10., 10.), (40., 50., 10., 10.), (30., 35., 10., 10.), (20., 35., 10., 10.), (10., 30., 10., 30.), (0., 30., 10., 30.)]),
        ("vertical-rl", "ltr", "column-reverse", [(0., 0., 10., 10.), (10., 10., 10., 10.), (20., 20., 10., 10.), (30., 5., 10., 10.), (40., 5., 10., 10.), (50., 0., 10., 30.), (60., 0., 10., 30.), (0., 30., 10., 10.), (10., 40., 10., 10.), (20., 50., 10., 10.), (30., 35., 10., 10.), (40., 35., 10., 10.), (50., 30., 10., 30.), (60., 30., 10., 30.)]),
        ("vertical-lr", "ltr", "column", [(0., 0., 10., 10.), (10., 10., 10., 10.), (20., 20., 10., 10.), (30., 5., 10., 10.), (40., 5., 10., 10.), (50., 0., 10., 30.), (60., 0., 10., 30.), (0., 30., 10., 10.), (10., 40., 10., 10.), (20., 50., 10., 10.), (30., 35., 10., 10.), (40., 35., 10., 10.), (50., 30., 10., 30.), (60., 30., 10., 30.)]),
        ("vertical-lr", "ltr", "column-reverse", [(60., 0., 10., 10.), (50., 10., 10., 10.), (40., 20., 10., 10.), (30., 5., 10., 10.), (20., 5., 10., 10.), (10., 0., 10., 30.), (0., 0., 10., 30.), (60., 30., 10., 10.), (50., 40., 10., 10.), (40., 50., 10., 10.), (30., 35., 10., 10.), (20., 35., 10., 10.), (10., 30., 10., 30.), (0., 30., 10., 30.)]),
    ];
    for (mode, direction, flow, expected) in cases {
        let children: String = items.iter().chain(items.iter()).enumerate()
            .map(|(i, style)| format!("<div id=i{i} style='{style}'></div>")).collect();
        let html = format!("<style>body{{margin:0}}main{{position:relative;display:flex;max-width:600px;align-content:flex-start;\
            writing-mode:{mode};direction:{direction};flex-flow:{flow} wrap;width:70px}}</style><main id=m>{children}</main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (800., 600.));
        let rect = |id: &str| layout.rects[&tree.get_element_by_id(id).unwrap()];
        let m = rect("m");
        for (i, (x, y, w, h)) in expected.iter().enumerate() {
            let r = rect(&format!("i{i}"));
            assert_eq!((r.x - m.x, r.y - m.y, r.width, r.height), (*x, *y, *w, *h), "{mode} {direction} {flow} item {i}");
        }
    }
}

#[test]
fn items_without_a_baseline_synthesize_a_central_one_in_vertical_column_flex() {
    let cases = [
        ("vertical-rl", "ltr", "baseline", "<div class=h id=a><span style='height:30px'></span></div><div class=h id=b><span style='height:20px'></span></div><div class=v id=c></div>",
            [("a", 100., 8.), ("b", 72., 18.), ("c", 14., 18.)]),
        ("vertical-lr", "ltr", "baseline", "<div class=h id=a><span style='height:30px'></span></div><div class=v id=b></div><div class=v id=c style='height:20px'></div>",
            [("a", 14., 8.), ("b", 42., 18.), ("c", 100., 28.)]),
        ("vertical-rl", "ltr", "last baseline", "<div class=h id=a><span style='height:30px'></span></div><div class=v id=b></div><div class=v id=c style='display:none'></div>",
            [("a", 72., 144.), ("b", 14., 154.), ("a", 72., 144.)]),
        ("vertical-rl", "rtl", "baseline", "<div class=h id=a><span style='height:30px'></span></div><div class=v id=b></div><div class=v id=c style='display:none'></div>",
            [("a", 72., 8.), ("b", 14., 18.), ("a", 72., 8.)]),
    ];
    for (mode, direction, alignment, children, expected) in cases {
        let html = format!("<style>body{{margin:0}}main{{display:flex;flex-direction:column;inline-size:200px;border:3px solid;\
            line-height:0;writing-mode:{mode};direction:{direction};align-items:{alignment}}}main>div{{margin:5px 7px 9px 11px}}\
            .h{{writing-mode:horizontal-tb}}span{{display:inline-block;width:10px}}.v{{width:40px;height:40px}}</style><main id=m>{children}</main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        let m = rect("m");
        for (id, x, y) in expected {
            assert_eq!((rect(id).x - m.x, rect(id).y - m.y), (x, y), "{mode} {direction} {alignment} {id}");
        }
    }
}
