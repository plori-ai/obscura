use obscura_dom::parse_html;
use obscura_render::layout_dom;

#[test]
fn logical_size_keywords_move_to_the_inherited_inline_axis() {
    for mode in ["vertical-lr", "vertical-rl"] {
        let tree = parse_html(&format!("<style>section{{writing-mode:{mode};width:228px;height:176px}}
            #stretch{{inline-size:stretch;block-size:14px}}#logical{{inline-size:min-content}}
            #physical{{height:min-content}}</style><section><div id=stretch></div>
            <div id=logical>one two</div><div id=physical>one two</div></section>"));
        let layout = layout_dom(&tree, (320., 240.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        assert_eq!((rect("stretch").width, rect("stretch").height), (14., 176.));
        assert_eq!((rect("logical").height, rect("logical").width), (rect("physical").height, rect("physical").width));
    }
}

#[test]
fn an_animated_width_keeps_its_cascade_order_after_mapping_logical_sizes() {
    let tree = parse_html("<style>section{writing-mode:vertical-rl;width:250px;height:210px}
        @keyframes grow{from{width:10px}to{width:90px}}article{inline-size:74px;animation:grow 4s linear -1s paused}
        </style><section><article id=box></article></section>");
    let layout = layout_dom(&tree, (350., 250.));
    let rect = layout.rects[&tree.get_element_by_id("box").unwrap()];
    assert_eq!((rect.width, rect.height), (30., 74.));
}
