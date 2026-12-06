use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

#[test]
fn orthogonal_blocks_fit_their_inline_space_and_measure_their_block_size() {
    for mode in ["vertical-rl", "vertical-lr"] {
        for width in [13, 37] {
            let html = format!("<style>
                section {{ writing-mode:{mode};display:flex }}
                article {{ writing-mode:horizontal-tb }}
                div {{ overflow:auto;height:36px }}
                i {{ display:block;width:{width}px;height:41px }}
            </style><section id='outer'><article id='inner'><div><i></i></div></article></section>");
            let tree = parse_html(&html);
            let layout = layout_dom(&tree, (489., 275.));
            for id in ["outer", "inner"] {
                let rect = layout.rects[&tree.get_element_by_id(id).unwrap()];
                assert_eq!((rect.width, rect.height), (width as f32, 36.), "{mode} {id}");
            }
        }
        for limit in [29, 47] {
            let html = format!("<style>
                main {{ max-height:{limit}px }} div {{ writing-mode:{mode};line-height:13px;font-size:12px }}
                #fixed {{ height:{limit}px }}
            </style><main><div id='auto'>AB CD EF GH IJ KL MN</div></main>
            <div id='fixed'>AB CD EF GH IJ KL MN</div>");
            let tree = parse_html(&html);
            let layout = layout_dom(&tree, (539., 331.));
            let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
            assert_eq!(rect("auto").width, rect("fixed").width, "{mode} {limit}");
            assert!(rect("auto").height <= limit as f32, "{mode} {limit}");
        }
    }
}

#[test]
fn contained_intrinsic_sizes_remain_subject_to_transferred_constraints() {
    for (height, ratio) in [(67, 2), (81, 3)] {
        let html = format!(r#"<style>
            section {{ position:relative; height:{height}px }}
            b {{ position:absolute; contain:size; contain-intrinsic-size:389px 319px;
                aspect-ratio:{ratio}; max-height:100%; min-height:0 }}
            #authored {{ width:317px }}
        </style><section><b id="natural"></b><b id="authored"></b></section>"#);
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (691., 307.));
        let size = |id| {
            let rect = layout.rects[&tree.get_element_by_id(id).unwrap()];
            (rect.width, rect.height)
        };
        assert_eq!(size("natural"), ((height * ratio) as f32, height as f32));
        assert_eq!(size("authored"), (317., height as f32));
    }
}

#[test]
fn block_content_alignment_moves_absolute_static_positions_with_the_flow() {
    for (alignment, fraction) in [("start", 0.), ("center", 0.5), ("end", 1.)] {
        for flow_height in [0, 16] {
            let flow = if flow_height == 0 {
                String::new()
            } else {
                format!("<div style='height:{flow_height}px'></div>")
            };
            let html = format!(r#"<style>
                body {{ margin: 0 }} section {{ position: relative; height: 92px; padding: 6px;
                    border: 2px solid; align-content: {alignment} }}
                i {{ position: absolute; left: 3px; width: 5px; height: 9px }}
                #pinned {{ top: 7px }}
            </style><section id="container"><i id="before"></i>{flow}<i id="after"></i><i id="pinned"></i></section>"#);
            let tree = parse_html(&html);
            let layout = layout_dom(&tree, (311., 239.));
            let y = |id| layout.rects[&tree.get_element_by_id(id).unwrap()].y;
            let start = 8. + (92 - flow_height) as f32 * fraction;
            let relative = |id| y(id) - y("container");
            assert_eq!([relative("before"), relative("after"), relative("pinned")],
                [start, start + flow_height as f32, 9.], "{alignment} with {flow_height}px of flow");
        }
    }
}
