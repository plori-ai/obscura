use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// A track list that does not match the `<track-list>` grammar (CSS Grid 2 section
// 7.2) is an invalid declaration, so the earlier valid template stays in force.
#[test]
fn invalid_track_lists_leave_the_earlier_template_in_force() {
    for invalid in ["-webkit-content-available", "30px foo", "repeat(0, 10px)", "minmax(1fr, 10px)", "fit-content(auto)",
        "[one] 10px [two] [three]", "repeat(auto-fill, -10px)", "auto repeat(auto-fill, 10px)", "[auto] 1px", "[a, b] 30px",
        "[5] 30px", "[a 100px] 30px", "repeat(auto-fill, 10px) repeat(auto-fit, 20%)",
        "repeat(auto-fill, minmax(max-content, fit-content(200px)))", "calc(1fr + 100px)", "10px calc(16px 30px)", "minmax(calc(1fr), 10px)", "1free-space", "10deg", "minmax(10px, 2s)"] {
        let html = format!("<style>body{{margin:0}}main{{display:grid;width:200px;grid-template-columns:30px 40px}}\
            main{{grid-template-columns:{invalid}}}</style><main><i id=a></i><i id=b></i></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (500., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        assert_eq!((rect("a").width, rect("b").x, rect("b").width), (30., 30., 40.), "{invalid}");
    }
}

// Line names, fixed and automatic repetitions that follow the grammar apply.
#[test]
fn valid_track_lists_apply() {
    for (valid, b_x, b_width) in [("[a] repeat(2, [x] 15px) [b]", 15., 15.), ("repeat(auto-fill, [x] 20px) [y]", 20., 20.),
        ("[a b] 25px [c] minmax(10px, 1fr)", 25., 175.), ("12px repeat(auto-fit, minmax(10px, 1fr))", 12., 188.), ("calc(10% + 5px) 1fr", 25., 175.), ("1EM 4px 1fr", 16., 4.)] {
        let html = format!("<style>body{{margin:0}}main{{display:grid;width:200px;grid-template-columns:{valid}}}\
            </style><main><i id=a></i><i id=b></i></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (500., 300.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        assert_eq!((rect("b").x, rect("b").width), (b_x, b_width), "{valid}");
    }
}
