#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{layout_dom, paint_dom};

#[test]
fn anonymous_vertical_text_runs_start_at_the_block_start_edge() {
    for (width, mode) in [(186, "vertical-rl"), (237, "vertical-lr")] {
        let tree = parse_html(&format!("<style>body{{margin:0}}main{{width:{width}px;height:133px;
            writing-mode:{mode};font:20px/28px monospace;color:red}}</style>
            <main id=host>ABCD<div></div></main>"));
        let layout = layout_dom(&tree, (300., 180.));
        let host = tree.get_element_by_id("host").unwrap();
        assert_eq!(layout.run_ifc_items[&host].len(), 1);
        let image = paint_dom(&tree, (300., 180.), None).unwrap();
        let ink: Vec<_> = image.pixels().iter().enumerate()
            .filter(|(_, p)| p.red() > p.green() && p.red() > p.blue()).map(|(i, _)| i % 300).collect();
        assert!(!ink.is_empty());
        if mode == "vertical-rl" {
            assert!(ink.iter().all(|&x| x >= width - 28 && x < width), "{mode}");
        } else {
            assert!(ink.iter().all(|&x| x < 28), "{mode}");
        }
    }
}
