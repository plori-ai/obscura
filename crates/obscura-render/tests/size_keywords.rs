use obscura_dom::tree_sink::parse_html;
use obscura_render::{layout_dom, style::supports_declaration};

#[test]
fn intrinsic_constraints_measure_the_contents_without_the_preferred_width() {
    let tree = parse_html(r#"<style>
      .cb { width: 160px }
      .small { width: 0; min-width: max-content }
      .large { width: 300px; max-width: min-content }
      .child { width: 64px; height: 20px }
    </style><div class="cb">
      <div class="small" id="min"><div class="child"></div></div>
      <div class="large" id="max"><div class="child"></div></div>
    </div>"#);
    let layout = layout_dom(&tree, (500., 300.));
    for id in ["min", "max"] {
        assert_eq!(layout.rects[&tree.get_element_by_id(id).unwrap()].width, 64., "{id}");
    }
}

#[test]
fn stretch_uses_the_available_margin_box_in_each_axis() {
    let tree = parse_html(r#"<style>
      .cb { width: 160px; height: 100px; padding: 5px }
      .item { margin: 3px; border: 2px solid; padding: 4px; width: 0; min-width: stretch;
              height: 200px; max-height: stretch }
    </style><div class="cb"><div id="a" class="item"></div></div>
    <div class="cb"><div id="b" class="item" style="box-sizing: border-box"></div></div>"#);
    let layout = layout_dom(&tree, (500., 300.));
    for id in ["a", "b"] {
        let rect = layout.rects[&tree.get_element_by_id(id).unwrap()];
        assert_eq!((rect.width, rect.height), (154., 94.), "{id}");
    }
}

#[test]
fn intrinsic_sizes_are_supported_on_preferred_and_constraint_properties() {
    for name in ["width", "height", "min-inline-size", "max-height", "max-block-size"] {
        for value in ["min-content", "max-content", "fit-content", "stretch"] {
            assert!(supports_declaration(name, value), "{name}: {value}");
        }
        assert!(!supports_declaration(name, "max-content(1px)"), "{name}");
    }
}

#[test]
fn absolute_self_alignment_uses_the_containing_blocks_inline_axis() {
    let tree = parse_html(r#"<style>
        #cb { position: relative; width: 60px; height: 80px; writing-mode: vertical-lr; direction: rtl }
        #child { position: absolute; inset: 0; justify-self: start; direction: ltr }
        #child div { width: 12px; height: 24px }
    </style><section id="cb"><div id="child"><div></div></div></section>"#);
    let layout = layout_dom(&tree, (500., 300.));
    let cb = layout.rects[&tree.get_element_by_id("cb").unwrap()];
    let child = layout.rects[&tree.get_element_by_id("child").unwrap()];
    assert_eq!((child.y - cb.y, child.height), (56., 24.));
}

#[test]
fn grid_static_position_uses_content_edges_until_the_grid_establishes_the_containing_block() {
    for (position, expected) in [("static", (30., 80.)), ("relative", (10., 100.))] {
        let tree = parse_html(&format!(r#"<style>body {{margin:0}} section {{display:grid;
            position:{position};width:80px;height:60px;padding:20px;border:10px solid;align-items:end}}
            #a {{position:absolute;width:20px;height:10px}}</style><section><i id="a"></i></section>"#));
        let layout = layout_dom(&tree, (500., 300.));
        let rect = layout.rects[&tree.get_element_by_id("a").unwrap()];
        assert_eq!((rect.x, rect.y), expected, "{position}");
    }
}

#[test]
fn intrinsic_image_dimensions_and_ratio_use_the_content_box() {
    let tree = parse_html(r#"<style>
        img {box-sizing:border-box;padding-right:30px}
        #min {min-width:200px} #max {max-height:70px}
    </style><img id="auto"><img id="min"><img id="max">"#);
    let ids = ["auto", "min", "max"].map(|name| tree.get_element_by_id(name).unwrap());
    let images = ids.into_iter().map(|id| (id, (140., 140.))).collect();
    let layout = obscura_render::layout_dom_with_images(&tree, (800., 600.), &images);
    for (id, expected) in ids.into_iter().zip([(170., 140.), (200., 170.), (100., 70.)]) {
        let rect = layout.rects[&id];
        assert_eq!((rect.width, rect.height), expected);
    }
}

#[test]
fn an_empty_table_shrink_wraps_its_padding_and_border() {
    let tree = parse_html(r#"<style>#t {display:table;border:1px solid;padding:155px}</style><div id="t"></div>"#);
    let layout = layout_dom(&tree, (800., 600.));
    let rect = layout.rects[&tree.get_element_by_id("t").unwrap()];
    assert_eq!((rect.width, rect.height), (312., 312.));
}

#[cfg(feature = "paint")]
#[test]
fn a_boxless_wrapper_preserves_newlines_in_a_mixed_inline_run() {
    let tree = parse_html("<style>section {font:20px/20px monospace} section p {margin:0} .wrapper {display:contents;white-space:pre}</style><section id='box'><p>one</p><div class='wrapper'>two\nthree</div></section>");
    let layout = layout_dom(&tree, (500., 300.));
    assert_eq!(layout.rects[&tree.get_element_by_id("box").unwrap()].height, 60.);
}

#[test]
fn calculated_sizes_use_measured_content_and_transfer_the_automatic_ratio() {
    let tree = parse_html(r#"<style>section {width:350px}
        #a {width:calc-size(min-content, size + 12px)} #a i {display:block;width:45px}
        #b {height:100px;aspect-ratio:1/2;width:calc-size(auto, size + 50px)}
        #c {width:calc-size(calc-size(max-content, size + 2px), size * 2)}
        #c i {display:block;width:20px}
        </style><section><div id="a"><i></i></div><div id="b"></div><div id="c"><i></i></div></section>"#);
    let layout = layout_dom(&tree, (800., 600.));
    for (name, expected) in [("a", 57.), ("b", 100.), ("c", 44.)] {
        assert_eq!(layout.rects[&tree.get_element_by_id(name).unwrap()].width, expected, "{name}");
    }
}

#[test]
fn main_axis_auto_margins_only_consume_free_space_on_their_own_flex_line() {
    let tree = parse_html(r#"<style>
        body { margin:0 } section { position:relative;display:flex;flex-wrap:wrap;justify-content:end;
          width:80px;height:60px;padding:20px;border:10px solid }
        #abs { position:absolute;width:20px;height:10px;margin:auto }
        #first { width:60px;margin-right:auto } #second { width:50px }
        </style><section><i id="abs"></i><i id="first"></i><i id="second"></i></section>"#);
    let layout = layout_dom(&tree, (800., 600.));
    for (id, expected) in [("abs",90.), ("first",30.), ("second",60.)] {
        assert_eq!(layout.rects[&tree.get_element_by_id(id).unwrap()].x, expected, "{id}");
    }
}

#[test]
fn empty_inline_blocks_align_their_bottom_margin_edges() {
    let tree = parse_html(r#"<style>body {margin:0} i,b {display:inline-block;width:70px}
        i {height:70px;margin-bottom:30px} b {height:100px}</style>
        <p>text</p><i id="short"></i> <b id="tall"></b>"#);
    let layout = layout_dom(&tree, (800., 600.));
    let short = layout.rects[&tree.get_element_by_id("short").unwrap()];
    let tall = layout.rects[&tree.get_element_by_id("tall").unwrap()];
    assert_eq!(short.y + short.height + 30., tall.y + tall.height);
}

#[test]
fn table_cell_percentages_use_distributed_row_height_and_rows_floor_the_table_height() {
    let tree = parse_html(r#"<style>
        body{margin:0}.table{display:table;width:100px;border-spacing:0}
        .cell{display:table-cell}.fill{height:100%}
        #fixed{height:80px}#fixed .cell{padding:3px 0 7px;border:2px solid}
        #capped{max-height:0;padding:5px;border:1px solid}#content{height:13px}
        </style><div class=table id=fixed><div class=cell><div class=fill id=child></div></div></div>
        <div class=table id=capped><div class=cell><div id=content></div></div></div>"#);
    let layout = layout_dom(&tree, (500., 300.));
    let height = |id| layout.rects[&tree.get_element_by_id(id).unwrap()].height;
    assert_eq!(height("child"), 66.);
    assert_eq!(height("capped"), 25.);
}

#[test]
fn relative_table_groups_move_their_rows_and_form_absolute_containing_blocks() {
    let tree = parse_html(r#"<style>body{margin:0}table{border-spacing:0}
        td{padding:0}#group{position:relative;left:30px;top:20px}
        #row{position:relative;left:3px}#box{width:40px;height:25px}
        #anchor{position:absolute;left:5px;top:7px;width:60px;height:3px}</style>
        <table id=table><tbody id=group><tr id=row><td id=cell>
        <div id=box></div><div id=anchor></div></td></tr></tbody></table>"#);
    let layout = layout_dom(&tree, (500., 300.));
    let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
    assert_eq!((rect("table").x, rect("table").width), (0., 40.));
    assert_eq!((rect("group").x, rect("group").y), (30., 20.));
    assert_eq!((rect("row").x, rect("cell").x, rect("box").y), (33., 33., 20.));
    assert_eq!((rect("anchor").x, rect("anchor").y), (38., 27.));
}

#[test]
fn ratio_transfer_uses_the_preferred_ratios_reference_box() {
    let tree = parse_html(include_str!("../../../render-repros/ratio-reference-box.html"));
    let layout = layout_dom(&tree, (500., 300.));
    for (name, expected) in [("content", (60., 30.)), ("border", (60., 40.)), ("fallback", (60., 36.))] {
        let rect = layout.rects[&tree.get_element_by_id(name).unwrap()];
        assert_eq!((rect.width, rect.height), expected, "{name}");
    }
}

#[test]
fn ratio_dependent_auto_minimum_contains_in_flow_content_within_the_declared_bounds() {
    let tree = parse_html(include_str!("../../../render-repros/ratio-content-minimum.html"));
    let layout = layout_dom(&tree, (500., 300.));
    for (name, expected) in [
        ("height", (80., 70.)), ("width", (85., 50.)), ("cap", (80., 55.)),
        ("scroll", (80., 40.)), ("cross", (32., 60.)),
    ] {
        let rect = layout.rects[&tree.get_element_by_id(name).unwrap()];
        assert_eq!((rect.width, rect.height), expected, "{name}");
    }
}

#[test]
fn table_part_relative_insets_use_the_definite_percentage_basis() {
    let tree = parse_html(include_str!("../../../render-repros/table-relative-percentage.html"));
    let layout = layout_dom(&tree, (400., 300.));
    for (id, y) in [("group", 6.), ("row", 56.), ("cell", 106.)] {
        let rect = layout.rects[&tree.get_element_by_id(id).unwrap()];
        assert_eq!((rect.y, rect.height), (y, 50.), "{id}");
    }
}

#[test]
fn positioned_child_uses_both_ends_of_a_fragmented_inline() {
    let tree = parse_html(include_str!("../../../render-repros/fragmented-inline-containing-block.html"));
    let layout = layout_dom(&tree, (400., 300.));
    let host = tree.get_element_by_id("host").unwrap();
    let fill = layout.rects[&tree.get_element_by_id("fill").unwrap()];
    let pieces = &layout.inline_fragments[&host];
    assert_eq!(pieces.len(), 2);
    assert_eq!((fill.x, fill.width), (12., 74.));
    assert_eq!(fill.y, pieces[0].y);
    assert_eq!(fill.y + fill.height, pieces[1].y + pieces[1].height);
}

#[cfg(feature = "paint")]
#[test]
fn containment_on_the_root_or_body_stops_background_and_overflow_propagation() {
    for selector in ["html", "body"] {
        for containment in ["size", "style", "layout", "paint"] {
            let html = include_str!("../../../render-repros/contained-body-canvas.html")
                .replace("html { contain: style }", &format!("{selector} {{ contain: {containment} }}"));
            let tree = parse_html(&html);
            let image = obscura_render::paint_dom(&tree, (80., 60.), None).unwrap();
            let rgb = |x, y| {
                let color = image.pixel(x, y).unwrap();
                (color.red(), color.green(), color.blue())
            };
            assert_eq!(rgb(20, 10), (8, 127, 91));
            assert_eq!(rgb(5, 22), (25, 113, 194));
            assert_ne!(rgb(70, 15), (8, 127, 91), "{selector} {containment} background");
            assert_ne!(rgb(5, 32), (25, 113, 194), "{selector} {containment} overflow");
        }
    }
}
