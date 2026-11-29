#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

fn color(image: &obscura_render::Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
    let p = image.pixel(x, y).unwrap();
    (p.red(), p.green(), p.blue())
}

#[test]
fn atomic_inlines_paint_their_descendants_above_their_own_background() {
    for display in ["inline-block", "inline-flex", "inline-grid", "inline-table"] {
        let html = format!("<style>body{{margin:0}}.atom{{display:{display};background:yellow;padding:6px;vertical-align:top;flex-direction:column}}.child{{width:40px;height:30px;background:blue;border:3px solid green}}.lift{{position:relative;left:50px;width:10px;height:10px;background:red}}</style><span class=atom><div class=child></div><div class=lift></div></span><span class=atom><div class=child></div></span>");
        let image = paint_dom(&parse_html(&html), (200., 80.), None).unwrap();
        assert_eq!(color(&image, 2, 2), (255, 255, 0), "{display} padding");
        assert_eq!(color(&image, 7, 7), (0, 128, 0), "{display} child border");
        assert_eq!(color(&image, 20, 20), (0, 0, 255), "{display} child background");
        assert_eq!(color(&image, 60, 44), (255, 0, 0), "{display} positioned descendant");
        let second = (0..200).rev().find(|&x| color(&image, x, 20) == (0, 0, 255)).unwrap();
        assert!(second > 60, "{display} second atom");
    }
}
