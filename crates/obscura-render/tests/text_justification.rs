#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom, Rect, RenderResourceCache};

#[path = "support/font_config.rs"]
mod font_config;

fn character_rects(text: &str, width: usize, declarations: &str) -> Vec<Rect> {
    let tree = parse_html(&format!(
        "<style>body,p{{margin:0}}p{{font:17px/1 monospace;width:{width}px;{declarations}}}</style><p>{text}</p>"
    ));
    let layout = prepare_dom(&tree, (340., 120.), None, &mut RenderResourceCache::default()).unwrap();
    let scroll = layout.resolve_scroll_state(&tree, (0., 0.), &Default::default());
    let paragraph = tree.query_selector("p").unwrap().unwrap();
    let node = tree.children(paragraph)[0];
    (0..text.encode_utf16().count())
        .map(|i| layout.text_range_rects(&tree, &scroll, node, i, i + 1).first().copied().unwrap_or_default())
        .collect()
}

#[test]
fn justification_distributes_space_between_ideographic_clusters() {
    for text in ["青赤白", "あいう", "X青Y", "青 赤"] {
        for width in [141, 237] {
            let before = character_rects(text, width, "text-align-last:start");
            let after = character_rects(text, width, "text-align-last:justify");
            let free = width as f32 - (before[2].x + before[2].width);
            let leading = if text.starts_with('X') { 0. } else { free / 2. };
            assert!((after[1].x - before[1].x - leading).abs() < 0.1, "{text} {width}: {before:?} {after:?}");
            assert!((after[2].x + after[2].width - width as f32).abs() < 0.1);
        }
    }
}

#[test]
fn justification_method_selects_the_eligible_cluster_boundaries() {
    for text in ["abc", "a b", "青赤白"] {
        let baseline = character_rects(text, 173, "text-align:start");
        for method in ["auto", "inter-word", "inter-character", "none"] {
            let rects = character_rects(text, 173, &format!("text-align-last:justify;text-justify:{method}"));
            let expands = match method {
                "auto" => text != "abc",
                "inter-word" => text.contains(' '),
                "inter-character" => true,
                _ => false,
            };
            let edge = if expands { 173. } else { baseline[2].x + baseline[2].width };
            assert!((rects[2].x + rects[2].width - edge).abs() < 0.1, "{text} {method}: {rects:?}");
        }
    }
}

#[test]
fn paragraph_justification_leaves_the_final_line_at_start() {
    let rects = character_rects("ab cd ef", 63, "text-align:justify");
    assert!((rects[4].x + rects[4].width - 63.).abs() < 0.1, "{rects:?}");
    assert!(rects[6].y > rects[4].y);
    assert_eq!(rects[6].x, 0.);
    assert!(rects[7].x + rects[7].width < 63.);
}

#[test]
fn wrapped_lines_align_using_layout_units() {
    if font_config::rerun("wrapped_lines_align_using_layout_units", &["hintslight.conf", "hintfull.conf"]) { return; }
    let text = "Quiet wide letters are easy to read when each line has enough space.";
    let offset = text.find("read").unwrap() + 3;
    for (alignment, left) in [("center", 99.109375), ("right", 104.234375), ("justify", 99.109375)] {
        let rects = character_rects(text, 212, &format!(
            "font:19px/25px 'Liberation Sans';text-rendering:geometricPrecision;text-align:{alignment}"
        ));
        assert!(rects[offset].y > rects[0].y);
        assert_eq!(rects[offset].x, left, "{alignment}");
    }
}
