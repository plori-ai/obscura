use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// In vertical-rl and vertical-lr the block axis is horizontal: block-level
// children stack from the right or from the left, each child's auto inline
// size (its height) fills the container, adjoining margins collapse along the
// block axis, and the container's auto width is the stacked extent (CSS Writing
// Modes 4 section 2, CSS 2.1 section 8.3.1). Positions are those Chrome reports.
#[test]
fn block_children_of_vertical_boxes_stack_along_the_horizontal_block_axis() {
    let cases = [
        ("writing-mode:vertical-rl", "", "", [(50., 5., 20., 100.), (13., 5., 30., 100.)], 76.),
        ("writing-mode:vertical-lr", "", "", [(8., 5., 20., 100.), (33., 5., 30., 100.)], 76.),
        ("writing-mode:vertical-rl;direction:rtl", "height:40px", "height:40px", [(50., 65., 20., 40.), (13., 65., 30., 40.)], 76.),
        ("writing-mode:vertical-lr;direction:rtl", "height:40px", "height:40px", [(8., 65., 20., 40.), (33., 65., 30., 40.)], 76.),
        ("writing-mode:vertical-rl", "margin-left:10px", "margin-right:-4px", [(49., 5., 20., 100.), (13., 5., 30., 100.)], 75.),
        ("writing-mode:vertical-rl;width:100px", "", "", [(88., 5., 20., 100.), (51., 5., 30., 100.)], 114.),
    ];
    for (container, first, second, boxes, width) in cases {
        let html = format!("<style>body{{margin:0}}main{{height:100px;border:2px solid;padding:3px 4px 5px 6px;{container}}}\
            #a{{width:20px;{first}}}#b{{width:30px;margin:0 7px 0 5px;{second}}}</style>\
            <main id=c><div id=a></div><div id=b></div></main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (600., 400.));
        let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
        let c = rect("c");
        assert_eq!(c.width, width, "{container}");
        for (id, expected) in ["a", "b"].into_iter().zip(boxes) {
            let r = rect(id);
            assert_eq!((r.x - c.x, r.y - c.y, r.width, r.height), expected, "{container} #{id}");
        }
    }
}
