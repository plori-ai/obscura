use obscura_dom::tree_sink::parse_html;
use obscura_render::{layout_dom, layout_dom_with_images};

#[test]
fn stretched_grid_sizes_use_the_item_area_for_every_alignment() {
    for (mode, margins) in [("horizontal-tb", "margin-left:3px;margin-right:5px"), ("vertical-rl", "margin-top:3px;margin-bottom:5px"),
        ("vertical-lr", "margin-top:3px;margin-bottom:5px")] {
        for (placement, available) in [("1", 71.), ("2", 109.), ("1 / 3", 180.)] {
            for alignment in ["start", "center", "stretch", "end"] {
                let html = format!("<style>body{{margin:0}}main{{display:grid;writing-mode:{mode};inline-size:180px;                    grid-template-columns:71px 109px}}article{{grid-column:{placement};inline-size:stretch;                    block-size:17px;{margins};justify-self:{alignment}}}</style><main><article id=a></article></main>");
                let tree = parse_html(&html);
                let layout = layout_dom(&tree, (523., 411.));
                let item = layout.rects[&tree.get_element_by_id("a").unwrap()];
                let inline = if mode == "horizontal-tb" { item.width } else { item.height };
                assert_eq!(inline, available - 8., "{mode} / {placement} / {alignment}");
            }
        }
    }
}

#[test]
fn physical_flex_justification_is_independent_of_inline_direction_and_item_order() {
    for direction in ["ltr", "rtl"] {
        for flow in ["row", "row-reverse"] {
            for (alignment, offset) in [("left", 0.), ("right", 113.), ("safe left", 0.), ("unsafe right", 113.)] {
                let html = format!("<style>body{{margin:0}}main{{display:flex;width:132px;direction:{direction};flex-direction:{flow};                    justify-content:{alignment}}}b{{width:19px;height:14px}}</style><main><b id=a></b></main>");
                let tree = parse_html(&html);
                let layout = layout_dom(&tree, (397., 217.));
                assert_eq!(layout.rects[&tree.get_element_by_id("a").unwrap()].x, offset, "{direction} {flow} {alignment}");
            }
        }
    }
}

#[test]
fn last_baseline_flex_groups_align_the_final_lines_within_each_flex_line() {
    for wrap in ["nowrap", "wrap", "wrap-reverse"] {
        for text_lines in [2, 3] {
            let source = vec!["two"; text_lines].join("<br>");
            let html = format!("<style>body{{margin:0}}main{{display:flex;width:251px;height:131px;                flex-wrap:{wrap};align-items:last baseline;align-content:stretch}}span{{font:16px/21px sans-serif}}                b{{font:32px/41px sans-serif}}</style><main><span id=a>{source}</span><b id=b>one</b></main>");
            let tree = parse_html(&html);
            let layout = layout_dom(&tree, (413., 331.));
            let item = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
            let a = item("a"); let b = item("b");
            let bottom_a = a.y + a.height; let bottom_b = b.y + b.height;
            assert!(bottom_a < bottom_b && bottom_b - bottom_a < 15., "{wrap}, {text_lines} lines: {a:?}, {b:?}");
        }
    }
}

#[test]
fn absolute_flex_children_resolve_start_and_end_on_the_writing_mode_axis() {
    for (direction, flow) in [("ltr", "column-reverse"), ("ltr", "row-reverse"), ("rtl", "row"), ("rtl", "row-reverse"), ("ltr", "column")] {
        for (alignment, at_end) in [("start", false), ("end", true), ("flex-start", false), ("left", false), ("right", true)] {
            let html = format!("<style>body{{margin:0}}main{{display:flex;position:relative;width:40px;height:30px;direction:{direction};                flex-direction:{flow};justify-content:{alignment}}}b{{position:absolute;width:6px;height:4px}}</style><main><b id=a></b></main>");
            let tree = parse_html(&html);
            let layout = layout_dom(&tree, (311., 211.));
            let item = layout.rects[&tree.get_element_by_id("a").unwrap()];
            let column = flow.starts_with("column");
            let reversed_inline = direction == "rtl" && !column;
            let expected = match (alignment, column) {
                ("left", true) | ("right", true) => 0.,
                ("left", false) => 0.,
                ("right", false) => 34.,
                ("flex-start", _) => {
                    let main_end = flow.ends_with("reverse") != reversed_inline;
                    if main_end { if column { 26. } else { 34. } } else { 0. }
                }
                _ => {
                    let end = at_end != reversed_inline;
                    if end { if column { 26. } else { 34. } } else { 0. }
                }
            };
            let actual = if column { item.y } else { item.x };
            assert_eq!(actual, expected, "{direction} {flow} {alignment}");
        }
    }
}

#[test]
fn implicit_tracks_continue_the_auto_pattern_after_tracks_defined_by_areas() {
    let html = "<style>body{margin:0}main{display:grid;grid-template-areas:'a b c' 'd e f' 'g e h';grid-template-rows:11px 13px;        grid-auto-rows:17px 19px;grid-template-columns:23px 29px;grid-auto-columns:31px 37px}#a{grid-area:1/1/5/5}</style><main><i id=a></i></main>";
    let tree = parse_html(html);
    let layout = layout_dom(&tree, (411., 311.));
    let item = layout.rects[&tree.get_element_by_id("a").unwrap()];
    assert_eq!((item.width, item.height), (23. + 29. + 31. + 37., 11. + 13. + 17. + 19.));
}

#[test]
fn percentages_in_a_grid_item_use_its_stretched_content_box() {
    for (value, alignment, height) in [
        ("100%", "stretch", 100.), ("100%", "start", 85.),
        ("calc(100%)", "stretch", 100.), ("calc(100%)", "start", 85.),
    ] {
        let html = format!(r#"<style>
            body {{margin:0}}
            main {{display:grid;width:180px;height:110px}}
            article {{align-self:{alignment};padding:5px;overflow:hidden}}
            img {{display:block;width:100%;height:{value}}}
            </style>
            <main><article><img id="image"></article></main>"#);
        let tree = parse_html(&html);
        let image = tree.get_element_by_id("image").unwrap();
        let layout = layout_dom_with_images(&tree, (400., 300.), &[(image, (80., 40.))].into());
        let image = layout.rects[&image];
        assert_eq!((image.width, image.height), (170., height), "{value} / {alignment}");
    }
}

#[test]
fn cyclic_image_widths_cap_the_transferred_minimum_in_grid() {
    for (height, row) in [("130px", 130.), ("100%", 180.)] {
        let html = format!(r#"<style>
            body {{margin:0}}
            main {{display:grid; width:610px; height:130px;
                grid-template-columns:1fr 1.37fr .81fr; gap:5.5px}}
            img {{display:block; width:100%; height:{height}}}
            </style><main><img id=a><img id=b><img id=c></main>"#);
        let tree = parse_html(&html);
        let ids = ["a", "b", "c"].map(|name| tree.get_element_by_id(name).unwrap());
        let intrinsic = ids.into_iter().zip([(480., 320.), (900., 627.), (480., 320.)]).collect();
        let layout = layout_dom_with_images(&tree, (701., 211.), &intrinsic);
        for (id, width) in ids.into_iter().zip([188., 258., 153.]) {
            let image = layout.rects[&id];
            assert!((image.width - width).abs() <= 1., "{height}: {image:?}");
            assert!((image.height - row).abs() <= 1., "{height}: {image:?}");
        }
    }
}

#[test]
fn vertical_grid_preserves_the_image_block_contribution() {
    let tree = parse_html(r#"<style>
        body {margin:0}
        main {display:grid; writing-mode:vertical-rl; width:130px; height:610px;
            grid-template-columns:1fr 1.37fr .81fr; gap:5.5px}
        img {display:block; width:100%; height:100%}
        </style><main><img id=a><img id=b><img id=c></main>"#);
    let ids = ["a", "b", "c"].map(|name| tree.get_element_by_id(name).unwrap());
    let intrinsic = ids.into_iter().zip([(480., 320.), (900., 627.), (480., 320.)]).collect();
    let layout = layout_dom_with_images(&tree, (701., 711.), &intrinsic);
    let first = layout.rects[&ids[0]];
    assert!((first.height - 188.).abs() <= 1., "{first:?}");
    assert!(first.width >= first.height * 1.5 - 1., "{first:?}");
}

#[test]
fn inline_svg_uses_its_default_overflow_for_the_flex_automatic_minimum() {
    for (overflow, width) in [("", 19.), ("overflow:hidden", 19.),
        ("overflow:visible", 38.), ("overflow:clip", 38.)] {
        let svg = format!(r#"<svg viewBox="0 0 38 90" style="width:38px;height:90px;{overflow}"></svg>"#);
        let html = format!("<main style='display:flex;width:65px;gap:4px'>{}</main>", svg.repeat(3));
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (400., 300.));
        let first = tree.query_selector("svg").unwrap().unwrap();
        assert_eq!(layout.rects[&first].width, width, "{overflow}");
    }
}
