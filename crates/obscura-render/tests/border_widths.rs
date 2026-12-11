#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{paint_dom, prepare_dom, RenderResourceCache};

#[test]
fn border_and_outline_widths_snap_to_whole_device_pixels() {
    for (specified, expected) in [("0.25px", "1px"), ("0.5px", "1px"), ("1px", "1px"), ("1.5px", "1px"),
        ("1.99px", "1px"), ("2.6px", "2px"), ("2.995px", "2px"), ("3.004px", "3px"), ("49.75px", "49px"), ("0.1875em", "3px"), ("calc(10px / 3)", "3px"), ("0px", "0px")] {
        let html = format!("<style>#box{{font-size:16px;border:{specified} solid;outline:{specified} dashed}}</style><div id=box></div>");
        let tree = parse_html(&html);
        let mut resources = RenderResourceCache::default();
        let view = prepare_dom(&tree, (80., 80.), None, &mut resources).unwrap();
        let computed = view.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
        for name in ["border-top-width", "border-right-width", "border-bottom-width", "border-left-width", "outline-width"] {
            assert_eq!(computed[name], expected, "{name} {specified}");
        }
    }
}

#[test]
fn snapped_borders_leave_the_padding_box_whole() {
    let square = |css: &str| {
        let html = format!("<style>body{{margin:0}}#back{{width:100px;background:red}}#target{{box-sizing:border-box;width:100px;height:100px;background:green;{css}}}</style><div id=back><div id=target></div></div>");
        paint_dom(&parse_html(&html), (120., 120.), None).unwrap()
    };
    let reference = square("");
    for css in ["border-top:49.75px solid green;border-bottom:49.75px solid green;background-clip:padding-box",
        "border-left:33.3px solid green;border-right:66.6px solid green;background-clip:padding-box"] {
        assert_eq!(square(css).data(), reference.data(), "{css}");
    }
}
