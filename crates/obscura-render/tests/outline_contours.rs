#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

fn draw(style: &str) -> tiny_skia::Pixmap {
    let tree = parse_html(&format!(
        "<style>body{{margin:0;background:white}}div{{position:absolute;left:32px;top:32px;{style}}}</style><div></div>"
    ));
    paint_dom(&tree, (160., 130.), None).unwrap()
}

#[test]
fn double_outline_leaves_a_gap_around_nonuniform_elliptical_corners() {
    let outline = draw("width:78px;height:46px;border-radius:24px 8px 0 12px / 7px 16px 0 5px;outline:9px double black;outline-offset:-3px");
    for (y, ink) in [(26, true), (28, true), (30, false), (33, true), (35, false)] {
        assert_eq!(outline.pixel(75, y).unwrap().red() == 0, ink, "row {y}");
    }
    assert_eq!(outline.pixel(26, 26).unwrap().red(), 255);
    assert_eq!(outline.pixel(115, 83).unwrap().red(), 0);
}

#[test]
fn inset_outlines_clamp_independently_on_each_axis() {
    for (size, left, top, right, bottom) in [
        ("width:0;height:60px", 26, 39, 38, 85),
        ("width:60px;height:0", 39, 26, 85, 38),
        ("width:8px;height:10px", 30, 31, 42, 43),
    ] {
        let outline = draw(&format!("{size};outline:6px solid black;outline-offset:-13px"));
        for y in 20..90 {
            for x in 20..90 {
                let covered = (left..right).contains(&x) && (top..bottom).contains(&y);
                assert_eq!(outline.pixel(x, y).unwrap().red() == 0, covered, "{size} ({x},{y})");
            }
        }
    }
}
