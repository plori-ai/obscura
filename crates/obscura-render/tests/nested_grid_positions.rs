use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

#[test]
fn nested_static_positions_and_authored_insets_use_their_respective_origins() {
    for (first_track, padding) in [(29, 13), (42, 19)] {
        for line in [1, 2] {
            let html = format!(r#"<style>
                body {{ margin:0 }}
                section {{ display:grid;position:relative;grid-template:35px 43px / {first_track}px 47px;
                    height:83px;width:127px;border:3px solid;padding:7px 11px 9px {padding}px }}
                article {{ grid-area:2/2;padding:4px 8px 6px 5px;border:2px solid }}
                i {{ position:absolute;grid-row:{line}/span 1;grid-column:{line}/span 1;width:13px;height:17px }}
                #left {{ left:4px }} #top {{ top:6px }}
            </style><section id='grid'><article id='source'><i id='both'></i><i id='left'></i><i id='top'></i></article></section>"#);
            let tree = parse_html(&html);
            let layout = layout_dom(&tree, (531., 297.));
            let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
            let grid = rect("grid");
            let source = rect("source");
            let expected_x = source.x + 7.;
            let expected_y = source.y + 6.;
            let track_x = grid.x + 3. + padding as f32 + if line == 2 { first_track as f32 } else { 0. };
            let track_y = grid.y + 10. + if line == 2 { 35. } else { 0. };
            for (id, x, y) in [("both",expected_x,expected_y),("left",track_x+4.,expected_y),("top",expected_x,track_y+6.)] {
                let actual = rect(id);
                assert_eq!((actual.x, actual.y), (x,y), "{id} at grid line {line}, first track {first_track}");
            }
        }
    }
}

#[test]
fn inline_static_positions_stay_on_the_source_line_when_the_containing_grid_changes() {
    for direction in ["ltr", "rtl"] {
        for area in ["auto", "auto / 2 / 3 / auto", "2 / auto / auto / 3"] {
            for previous_block in [0, 17] {
                let html = format!(r#"<style>
                    body {{ margin:0 }}
                    main {{ display:grid;position:relative;padding:13px;
                        grid-template:81px 97px / 113px 127px;direction:{direction};width:240px }}
                    article {{ grid-area:2/2;font:12px/23px monospace }}
                    span {{ display:inline-block;width:19px;height:11px;vertical-align:top }}
                    aside {{ height:{previous_block}px }}
                    b {{ position:absolute;grid-area:{area};width:7px;height:9px }}
                    #offset {{ left:5px }}
                </style><main><article id="parent"><aside></aside>A<br><span id="last"></span><b id="both"></b><b id="offset"></b></article></main>"#);
                let tree = parse_html(&html);
                let layout = layout_dom(&tree, (511., 317.));
                let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
                let parent = rect("parent");
                let last = rect("last");
                let top = parent.y + previous_block as f32 + 23.;
                let left = if direction == "ltr" { last.x + last.width } else { last.x - 7. };
                let both = rect("both");
                assert_eq!((both.x, both.y), (left, top), "{direction} {area}, prefix {previous_block}");
                assert_eq!(rect("offset").y, top, "{direction} {area}, prefix {previous_block}");
            }
        }
    }
}

#[test]
fn inline_static_positions_after_forced_breaks_are_built_once() {
    for (before, line) in [("X<br>XX", 1), ("X<br>", 1), ("X<br>XX<br>", 2), ("<b>X<br>XX</b>", 1)] {
        for area in ["auto", "auto / auto / 1 / 1", "auto / auto / 3 / 2", "2 / 2 / 3 / 3"] {
            for _ in 0..16 {
                let html = format!(r#"<style>
                    body {{ margin:0 }}
                    main {{ display:grid;position:relative;grid-template:100px 150px / 200px 220px;padding:5px 7px }}
                    article {{ grid-area:1/1;font:20px/25px monospace }}
                    span {{ position:absolute;grid-area:{area};width:10px;height:10px }}
                </style><main><article id="parent">{before}<span id="box" style="left:25px"></span></article></main>"#);
                let tree = parse_html(&html);
                let layout = layout_dom(&tree, (511., 317.));
                let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
                assert_eq!(rect("box").y, rect("parent").y + 25. * line as f32, "{before} {area}");
            }
        }
    }
}

#[test]
fn static_positions_align_the_start_edge_of_the_static_position_containing_block() {
    for (direction, padding_start, padding_end) in [("ltr", 6., 4.), ("rtl", 4., 6.)] {
        for (area, area_width) in [("auto", 434.), ("2 / 2 / 3 / 3", 220.), ("1 / 1 / 2 / 2", 200.)] {
            for (tag, percent) in [("div", 50.), ("span", 50.)] {
                let html = format!(r#"<style>
                    body {{ margin:0 }}
                    main {{ display:grid;position:relative;grid-template:100px 150px / 200px 220px;padding:5px 7px;width:420px }}
                    article {{ grid-area:1/1;padding:3px {padding_end_css}px 5px {padding_start_css}px;direction:{direction} }}
                    .box {{ position:absolute;grid-area:{area};width:{percent}%;height:6px }}
                </style><main><article id="parent"><{tag} id="box" class="box"></{tag}></article></main>"#,
                    padding_end_css = if direction == "ltr" { padding_end } else { padding_start },
                    padding_start_css = if direction == "ltr" { padding_start } else { padding_end });
                let tree = parse_html(&html);
                let layout = layout_dom(&tree, (511., 317.));
                let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
                let (parent, actual) = (rect("parent"), rect("box"));
                let start = if direction == "ltr" { parent.x + padding_start } else { parent.x + parent.width - padding_start };
                let width = area_width * percent / 100.;
                let edge = if direction == "ltr" { actual.x } else { actual.x + actual.width };
                assert_eq!((edge, actual.width), (start, width), "{direction} {area} {tag}");
            }
        }
    }
}
