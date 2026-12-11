use obscura_dom::parse_html;
use obscura_render::layout_dom;

#[test]
fn preferred_column_width_and_count_use_the_available_content_box() {
    for (parent, sizing, columns, expected) in [
        (260, "width:auto", "100px", 2),
        (360, "width:75%", "100px 4", 2),
        (240, "width:240px;border:21px solid;box-sizing:border-box", "100px 4", 1),
        (370, "width:100%;max-width:310px", "6em 5", 3),
        (370, "width:100%;max-width:310px", "6em 2", 2),
        (240, "width:auto", "2", 2),
    ] {
        let tree = parse_html(&format!("<style>body{{margin:0}}section{{width:{parent}px}}
            main{{{sizing};font-size:16px;columns:{columns};column-gap:7px}}
            i{{display:block;height:10px;break-inside:avoid}}</style><section><main id=cols>{}</main></section>",
            "<i></i>".repeat(12)));
        let layout = layout_dom(&tree, (500., 200.));
        let mut positions: Vec<_> = tree.children(tree.get_element_by_id("cols").unwrap()).iter()
            .map(|child| layout.rects[child].x).collect();
        positions.sort_by(f32::total_cmp);
        positions.dedup();
        assert_eq!(positions.len(), expected, "{parent}px, {sizing}, {columns}");
    }
}

#[test]
fn a_nested_columns_element_uses_its_fragmentainers_content_width() {
    let tree = parse_html(&format!("<style>body{{margin:0}}main{{width:398px;columns:90px 2;gap:10px}}
        section{{columns:80px;gap:4px;break-inside:avoid}}i{{display:block;height:8px;break-inside:avoid}}
        </style><main><section id=left>{0}</section><section id=right>{0}</section></main>", "<i></i>".repeat(8)));
    let layout = layout_dom(&tree, (500., 220.));
    for id in ["left", "right"] {
        let node = tree.get_element_by_id(id).unwrap();
        let outer = layout.rects[&node];
        assert_eq!(outer.width, 194.);
        let children = tree.children(node);
        for (i, child) in children.iter().enumerate() {
            let rect = layout.rects[child];
            assert_eq!((rect.x - outer.x, rect.width), (if i < 4 { 0. } else { 99. }, 95.));
        }
    }
}

#[test]
fn percentage_gutters_use_the_multicol_content_box_when_counting_columns() {
    let tree = parse_html(&format!("<style>section{{width:400px}}main{{width:50%;column-width:88px;column-gap:10%}}
        i{{display:block;height:8px;break-inside:avoid}}</style>
        <section><main id=columns>{}</main></section>", "<i></i>".repeat(4)));
    let layout = layout_dom(&tree, (600., 200.));
    let parent = tree.get_element_by_id("columns").unwrap();
    let children = tree.children(parent);
    let first = layout.rects[&children[0]];
    let second = layout.rects[&children[2]];
    assert_eq!((first.width, second.x - first.x), (90., 110.));
}
