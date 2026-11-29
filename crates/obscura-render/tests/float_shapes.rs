#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom, Rect, RenderResourceCache};

fn inline_box(css: &str) -> Rect {
    let html = format!("<style>body{{margin:0}}main{{width:300px;line-height:0}}i{{display:block;float:left;width:100px;height:100px}}b{{display:inline-block;width:250px;height:20px}}{css}</style><main><i></i><b id='box'></b></main>");
    let tree = parse_html(&html);
    let prepared = prepare_dom(
        &tree,
        (400., 300.),
        None,
        &mut RenderResourceCache::default(),
    )
    .unwrap();
    prepared
        .document_rect(tree.get_element_by_id("box").unwrap())
        .unwrap()
}

#[test]
fn a_wide_inline_box_retries_against_the_circle_at_its_own_height() {
    let rect = inline_box("i{shape-outside:circle(70.710678px at 0 0)}");
    assert!(
        (rect.x - 50.).abs() < 0.1 && (rect.y - 50.).abs() < 0.1,
        "{rect:?}"
    );
}

#[test]
fn right_float_dilates_the_shape_but_keeps_the_margin_box_as_its_limit() {
    let rect = inline_box("i{float:right;shape-outside:inset(0 0 60px 40px);shape-margin:10px}");
    assert_eq!((rect.x, rect.y), (0., 50.));
}

#[test]
fn image_exclusion_uses_alpha_strictly_above_the_threshold() {
    let rect = inline_box("i{shape-outside:linear-gradient(to bottom, black 40%, transparent 40%);shape-image-threshold:0.5}");
    assert_eq!((rect.x, rect.y), (0., 40.));
}

#[test]
fn an_image_outline_is_sized_against_the_float_margin_box() {
    let rect = inline_box("i{margin:20px;shape-outside:linear-gradient(black 50%, transparent 50%)}");
    assert_eq!((rect.x, rect.y), (0., 70.));
}

#[test]
fn vertical_float_uses_the_right_edge_of_its_auto_width_container() {
    let tree = parse_html("<style>body{margin:0}main{writing-mode:vertical-rl;height:100px;line-height:0}i{float:left;width:200px;height:100px;shape-outside:inset(0 0 50px)}b{display:inline-block;width:50px;height:50px}</style><main id='parent'><i></i><b id='child'></b></main>");
    let prepared = prepare_dom(&tree, (400., 300.), None, &mut RenderResourceCache::default()).unwrap();
    let rect = |id| prepared.document_rect(tree.get_element_by_id(id).unwrap()).unwrap();
    assert_eq!(rect("parent").width, 200.);
    let child = rect("child");
    assert_eq!((child.x, child.y), (150., 50.));
}

#[test]
fn a_negative_alpha_threshold_still_excludes_fully_transparent_pixels() {
    let rect = inline_box("i{shape-outside:linear-gradient(black 30%,transparent 30%);shape-image-threshold:-50%}");
    assert_eq!((rect.x, rect.y), (0., 30.));
}

#[test]
fn sideways_flow_clears_the_same_side_as_its_float() {
    let rect = inline_box("main{writing-mode:sideways-lr;width:200px;height:100px}i{width:40px;height:50px;shape-outside:inset(0)}b{display:block;width:10px;height:10px;clear:left}");
    assert_eq!(rect.x, 40.);
}

#[test]
fn bevelled_float_excludes_the_same_edge_as_its_border() {
    let rect = inline_box("i{shape-outside:border-box;border-radius:50%;corner-shape:bevel}b{width:230px}");
    assert!((rect.x - 70.).abs() < 0.1 && rect.y == 0., "{rect:?}");
}

#[test]
fn text_fragments_keep_their_inline_owners_beside_a_shaped_float() {
    let tree = parse_html("<style>body{margin:0}main{width:200px}i{float:left;width:90px;height:70px;shape-outside:inset(0 30px 0 0)}</style><main><i></i><span id='outer'><b id='inner'>word</b></span></main>");
    let prepared = prepare_dom(&tree, (300., 200.), None, &mut RenderResourceCache::default()).unwrap();
    for id in ["inner", "outer"] {
        let rect = prepared.document_rect(tree.get_element_by_id(id).unwrap()).unwrap();
        assert_eq!(rect.x, 60.);
        assert!(rect.width > 0. && rect.height > 0.);
    }
}

#[test]
fn raster_rows_and_line_alignment_position_atomic_inlines() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut image = tiny_skia::Pixmap::new(53, 42).unwrap();
    for (y, row) in image.pixels_mut().chunks_exact_mut(53).enumerate() {
        row[..10 + y / 4].fill(tiny_skia::PremultipliedColorU8::from_rgba(0, 0, 0, 255).unwrap());
    }
    let png = STANDARD.encode(image.encode_png().unwrap());
    let tree = parse_html(&format!(
        r#"<style>body{{margin:0}}main{{width:120px;font:0/9px sans-serif}}
        aside{{float:left;width:53px;height:42px;shape-outside:url(data:image/png;base64,{png});shape-margin:2.4px}}
        i{{display:inline-block;width:7px;height:5px;vertical-align:top}}</style>
        <main><aside></aside><i id="a"></i><br><i id="b"></i><br><i id="c"></i><br><i id="d"></i><br></main>"#
    ));
    let prepared = prepare_dom(&tree, (160., 120.), None, &mut RenderResourceCache::default()).unwrap();
    for (id, position) in [("a", (15., 0.)), ("b", (17., 9.)), ("c", (19., 18.)), ("d", (21., 27.))] {
        let rect = prepared.document_rect(tree.get_element_by_id(id).unwrap()).unwrap();
        assert_eq!((rect.x, rect.y), position, "{id}");
    }
}
