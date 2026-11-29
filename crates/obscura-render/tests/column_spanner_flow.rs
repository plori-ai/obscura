#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom, RenderResourceCache};

#[test]
fn spanners_preserve_the_column_row_origin_through_gaps_and_partial_rows() {
    for (gap, start, intrinsic) in [(7, 4, false), (7, 13, true), (0, 29, false), (7, 22, true)] {
        let period = 11 + gap;
        let phase = start % period;
        let top = if phase >= 11 { start + period - phase } else { start };
        let available = 11 - (top % period);
        let header = if intrinsic {
            format!("<header><section style='height:{start}px'></section></header>")
        } else {
            format!("<header style='height:{start}px'></header>")
        };
        let tree = parse_html(&format!("<style>body{{margin:0}}main{{columns:2;width:94px;column-height:11px;gap:{gap}px 8px}}
          header{{column-span:all}}article{{height:22px}}</style><main>{header}<article id=flow></article></main>"));
        let layout = prepare_dom(&tree, (250., 160.), None, &mut RenderResourceCache::default()).unwrap();
        let actual = layout.viewport_client_rects(tree.get_element_by_id("flow").unwrap(), (0., 0.)).unwrap();
        let mut expected = vec![(0., top as f32, available as f32), (51., top as f32, available as f32)];
        if available < 11 {
            let next = (top + available + gap) as f32;
            expected.extend([(0., next, (11 - available) as f32), (51., next, (11 - available) as f32)]);
        }
        let actual: Vec<_> = actual.iter().map(|r| (r.x, r.y, r.height)).collect();
        assert_eq!(actual, expected, "gap={gap}, spanner={start}, intrinsic={intrinsic}");
    }
}

#[test]
fn static_positions_align_against_the_column_inline_extent_in_both_directions() {
    for direction in ["ltr", "rtl"] {
        for inset in ["", "left:17px", "top:9px"] {
            let tree = parse_html(&format!("<style>body{{margin:0}}main{{position:relative;width:210px;columns:2;
                column-gap:10px;direction:{direction}}}section{{height:27px;break-after:column}}
                aside{{position:absolute;width:15px;height:12px;{inset}}}footer{{height:15px}}</style>
                <main><section></section><aside id=pos></aside><footer id=flow></footer></main>"));
            let layout = prepare_dom(&tree, (300., 150.), None, &mut RenderResourceCache::default()).unwrap();
            let rect = |id| layout.document_rect(tree.get_element_by_id(id).unwrap()).unwrap();
            let (pos, flow) = (rect("pos"), rect("flow"));
            let left = if inset.starts_with("left") { 17. } else if direction == "rtl" {
                flow.x + flow.width - pos.width
            } else { flow.x };
            let top = if inset.starts_with("top") { 9. } else { flow.y };
            assert_eq!((pos.x, pos.y), (left, top), "{direction} {inset}");
        }
    }
}

#[test]
fn column_dimensions_resolve_relative_lengths_before_fragmentation() {
    for (width, height) in [("3em", "1rem"), ("calc(2em + 10px)", "5vh"), ("10vw", "1em")] {
        let fragments = |width: &str, height: &str| {
            let tree = parse_html(&format!("<style>html,main{{font-size:10px}}body{{margin:0}}
                main{{width:98px;column-width:{width};column-height:{height};gap:6px 4px}}
                article{{height:75px}}</style><main><article id=flow></article></main>"));
            let layout = prepare_dom(&tree, (300., 200.), None, &mut RenderResourceCache::default()).unwrap();
            layout.viewport_client_rects(tree.get_element_by_id("flow").unwrap(), (0., 0.)).unwrap()
                .iter().map(|r| (r.x, r.y, r.width, r.height)).collect::<Vec<_>>()
        };
        let expected = fragments("30px", "10px");
        assert!(expected.len() > 3);
        assert_eq!(fragments(width, height), expected, "{width} {height}");
    }
}

#[test]
fn a_spanner_nested_in_plain_blocks_spans_every_column() {
    let fragments = |html: &str, id: &str| {
        let tree = parse_html(&format!("<style>body{{margin:0}}</style>{html}"));
        let layout = prepare_dom(&tree, (400., 300.), None, &mut RenderResourceCache::default()).unwrap();
        layout.viewport_client_rects(tree.get_element_by_id(id).unwrap(), (0., 0.)).unwrap()
            .iter().map(|r| (r.x, r.y, r.width, r.height)).collect::<Vec<_>>()
    };
    let flow = "<div style='width:300px;columns:3;column-gap:0'><div id=a style='height:60px'></div>
        <div><div><div id=sp style='column-span:all;height:20px'></div></div></div><div id=b style='height:60px'></div></div>";
    assert_eq!(fragments(flow, "sp"), [(0., 20., 300., 20.)]);
    assert_eq!(fragments(flow, "a"), [(0., 0., 100., 20.), (100., 0., 100., 20.), (200., 0., 100., 20.)]);
    assert_eq!(fragments(flow, "b"), [(0., 40., 100., 20.), (100., 40., 100., 20.), (200., 40., 100., 20.)]);
    let fit = "<div id=mc style='width:fit-content;columns:3;column-gap:0'><div><div><div id=sp style='column-span:all'>
        <div style='width:100px;height:100px'></div></div></div></div></div>";
    assert_eq!(fragments(fit, "sp"), [(0., 0., 100., 100.)]);
    assert_eq!(fragments(fit, "mc"), [(0., 0., 100., 100.)]);
    let contained = "<div style='width:300px;columns:3;column-gap:0'><div style='height:60px'></div>
        <div style='display:flow-root'><div id=sp style='column-span:all;height:20px'></div></div><div style='height:60px'></div></div>";
    assert_eq!(fragments(contained, "sp").iter().map(|r| r.2).collect::<Vec<_>>(), [100.]);
    for wrapper in ["transform:translateX(0)", "filter:blur(0)", "will-change:transform", "contain:paint"] {
        let html = format!("<div style='width:300px;columns:3;column-gap:0'><div style='height:60px'></div>
            <div style='{wrapper}'><div id=sp style='column-span:all;height:20px'></div></div><div style='height:60px'></div></div>");
        assert_eq!(fragments(&html, "sp").iter().map(|r| r.2).collect::<Vec<_>>(), [100.], "{wrapper}");
    }
    let relative = "<div style='width:300px;columns:3;column-gap:0'><div style='height:60px'></div>
        <div style='position:relative'><div id=sp style='column-span:all;height:20px'></div></div><div style='height:60px'></div></div>";
    assert_eq!(fragments(relative, "sp"), [(0., 20., 300., 20.)]);
}

#[test]
fn blocks_in_right_to_left_columns_start_at_the_right_edge_of_their_column() {
    for (direction, a, b) in [("rtl", 160., 25.), ("ltr", 0., 115.)] {
        let tree = parse_html(&format!("<style>body{{margin:0}}</style><div style='width:210px;columns:2;column-gap:10px;
            direction:{direction}'><div id=a style='width:50px;height:40px'></div>
            <div id=b style='width:70px;height:40px;margin-inline-start:5px'></div></div>"));
        let layout = prepare_dom(&tree, (300., 100.), None, &mut RenderResourceCache::default()).unwrap();
        let x = |id| layout.document_rect(tree.get_element_by_id(id).unwrap()).unwrap().x;
        assert_eq!((x("a"), x("b")), (a, b), "{direction}");
    }
}
