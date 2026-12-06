#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

#[test]
fn ruby_annotation_is_centered_above_its_base() {
    let tree = parse_html("<style>*{margin:0}body{font:32px/1 monospace}ruby{color:red}rt{color:blue}</style><ruby>MM<rt>x</rt></ruby>");
    let image = paint_dom(&tree, (150.0, 100.0), None).unwrap();
    let bounds = |red| {
        let mut coords = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..image.height() {
            for x in 0..image.width() {
                let p = image.pixel(x, y).unwrap();
                if (red && p.red() > 170 && p.blue() < 70) || (!red && p.blue() > 170 && p.red() < 70) {
                    coords = (coords.0.min(x), coords.1.min(y), coords.2.max(x), coords.3.max(y));
                }
            }
        }
        assert_ne!(coords.0, u32::MAX);
        coords
    };
    let base = bounds(true);
    let annotation = bounds(false);
    assert!(annotation.3 < base.1);
    assert!((annotation.0 + annotation.2).abs_diff(base.0 + base.2) <= 3);
}

#[test]
fn an_annotation_does_not_indent_its_contents_by_the_outer_paragraph_indent() {
    let paragraph = |extra: &str| {
        let source = format!("<style>div{{width:130px;text-indent:50px;font:20px/1 monospace}}rt{{font-size:20px}}span{{display:inline-block;{extra}}}</style><div><ruby>X<rt><span id='annotation'>Y</span></rt></ruby>Z</div>");
        let tree = parse_html(&source);
        let layout = obscura_render::layout_dom(&tree, (200.0, 120.0));
        layout.rects[&tree.get_element_by_id("annotation").unwrap()]
    };
    assert_eq!(paragraph(""), paragraph("text-indent:0"));
}

#[test]
fn a_ruby_annotation_distributes_extra_width_between_words_and_at_its_edges() {
    let bounds = |alignment: &str| {
        let tree = parse_html(&format!("<style>*{{margin:0}}ruby{{font:20px/1 monospace}}rt{{color:blue;font:16px/1 monospace;ruby-align:{alignment}}}</style><ruby>MMMMMMMMMMMM<rt>X X X</rt></ruby>"));
        let image = paint_dom(&tree, (200.0, 80.0), None).unwrap();
        let columns: Vec<_> = (0..image.width()).filter(|&x| (0..image.height()).any(|y| {
            let p = image.pixel(x, y).unwrap();
            p.blue() > 150 && p.red() < 100
        })).collect();
        (*columns.first().unwrap(), *columns.last().unwrap())
    };
    let start = bounds("start");
    let between = bounds("space-between");
    let around = bounds("space-around");
    let center = bounds("center");
    assert_eq!(between.0, start.0);
    assert!(between.0 < around.0 && around.0 < center.0);
    assert!(center.1 < around.1 && around.1 < between.1);
}

#[test]
fn ruby_annotation_block_margins_increase_the_space_reserved_for_the_line() {
    let line_height = |position: &str, margins: &str| {
        let tree = parse_html(&format!("<style>body{{margin:0}}#line{{overflow:hidden}}ruby{{font:20px/1 monospace;ruby-position:{position}}}rt{{font-size:10px;{margins}}}</style><div id=line><ruby>AB<rt>x</rt></ruby></div>"));
        let layout = obscura_render::layout_dom(&tree, (180.0, 120.0));
        layout.rects[&tree.get_element_by_id("line").unwrap()].height
    };
    for position in ["over", "under"] {
        let ordinary = line_height(position, "");
        assert_eq!(line_height(position, "margin-block:7px 11px"), ordinary + 18.0);
    }
}

#[test]
fn ruby_uses_its_base_baseline_on_either_side_of_the_annotation() {
    for position in ["under", "over"] {
        for height in ["normal", "0", "1.7"] {
            let tree = parse_html(&format!("<style>body{{font:23px/2.5 serif}}ruby{{ruby-position:{position};line-height:{height}}}rt{{font-size:60%}}</style><span style='color:red'>R</span><ruby><rb style='color:blue'>R</rb><rt>delta</rt></ruby>"));
            let image = obscura_render::paint_dom(&tree, (260., 150.), None).unwrap();
            let top = |red| (0..image.height()).find(|&y| (0..image.width()).any(|x| {
                let pixel = image.pixel(x, y).unwrap();
                if red { pixel.red().saturating_sub(pixel.blue()) > 100 }
                else { pixel.blue().saturating_sub(pixel.red()) > 100 }
            })).unwrap();
            assert_eq!(top(true), top(false), "{position} {height}");
        }
    }
}

#[test]
fn ruby_inlinifies_in_flow_descendants_without_changing_their_inner_layout() {
    use obscura_render::{prepare_dom, RenderResourceCache};
    for display in ["ruby", "ruby-text"] {
        let tree = parse_html(&format!("<span style='display:{display}'><i style='display:contents'><b><span id=a style='display:grid'></span><span id=b style='display:flex'></span></b></i><i style='display:inline-block'><span id=c style='display:flex'></span></i><span id=d style='position:absolute;display:grid'></span></span>"));
        let prepared = prepare_dom(&tree, (250., 150.), None, &mut RenderResourceCache::default()).unwrap();
        for (id, expected) in [("a", "inline-grid"), ("b", "inline-flex"), ("c", "flex"), ("d", "grid")] {
            let node = tree.get_element_by_id(id).unwrap();
            assert_eq!(prepared.computed_style(node).unwrap()["display"], expected, "{display} {id}");
        }
    }
}

#[test]
fn atomic_content_uses_the_root_inline_boxes_on_every_line() {
    for face in ["serif", "monospace"] {
        for height in [32, 49] {
            for atom in ["<i style='display:inline-block;line-height:0'>R</i>", "<ruby style='line-height:0'>R<rt>x</rt></ruby>"] {
                for br in [false, true] {
                    let boxes = |prefix: &str| {
                        let body = if br { format!("{prefix}{atom}<br>{prefix}{atom}") } else { format!("{prefix}{atom}") };
                        let tree = parse_html(&format!("<!doctype html><style>section{{font:19px/{height}px {face}}}</style><section id='line'>{body}</section>"));
                        let layout = obscura_render::layout_dom(&tree, (180., 200.));
                        layout.rects[&tree.get_element_by_id("line").unwrap()].height
                    };
                    assert_eq!(boxes(""), boxes("M"), "{face} {height} {atom} {br}");
                }
            }
        }
    }
}
