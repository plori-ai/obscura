#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::layout_dom;

#[test]
fn annotations_share_a_baseline_even_when_a_base_is_anonymous_and_empty() {
    for face in ["serif", "sans-serif"] {
        for position in ["over", "under"] {
            for size in [15, 24] {
                let tree = parse_html(&format!(
                    "<!doctype html><style>ruby{{font:{size}px/1.2 {face};ruby-position:{position}}}</style><ruby>xy<rt id=a>aa</rt><rt id=b>bc</rt></ruby>"
                ));
                let layout = layout_dom(&tree, (270., 160.));
                let annotation = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
                assert_eq!(annotation("a").y, annotation("b").y, "{position} {face} {size}");
            }
        }
    }
}

#[test]
fn a_base_with_only_out_of_flow_children_lays_out_as_an_empty_base() {
    for position in ["over", "under"] {
        let layout_of = |base: &str| {
            let tree = parse_html(&format!(
                "<!doctype html><style>div{{font:32px/3 sans-serif;ruby-position:{position}}}</style><div>a<ruby>{base}<rt id=t>b</rt></ruby><span id=c>c</span></div>"
            ));
            let layout = layout_dom(&tree, (400., 300.));
            let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
            let positioned = tree.get_element_by_id("o").map(|id| layout.rects.contains_key(&id));
            ((rect("t").x, rect("t").y, rect("c").x, rect("c").y), positioned)
        };
        let (empty, _) = layout_of("");
        for child in ["<i id=o style=position:absolute>x</i>", "<i id=o style=float:right>x</i>"] {
            let (geometry, positioned) = layout_of(child);
            assert_eq!(geometry, empty, "{position} {child}");
            assert_eq!(positioned, Some(true), "{position} {child}");
        }
    }
}
