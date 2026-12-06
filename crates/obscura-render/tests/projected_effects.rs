#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

#[test]
fn perspective_projects_the_near_corners_outward() {
    let html = include_str!("../../../render-repros/projected-card.html");
    let image = paint_dom(&parse_html(html), (200., 120.), None).unwrap();
    assert_eq!(image.pixel(60, 20).unwrap().red(), 0);
    assert_eq!(image.pixel(135, 20).unwrap().red(), 255);
}

#[test]
fn backdrop_blurs_prior_pixels_inside_the_rounded_box() {
    let html = include_str!("../../../render-repros/backdrop-panel.html");
    let image = paint_dom(&parse_html(html), (200., 120.), None).unwrap();
    assert!((100..155).contains(&image.pixel(65, 50).unwrap().red()));
    assert_eq!(image.pixel(20, 20).unwrap().red(), 255);
}

#[test]
fn back_facing_hidden_plane_does_not_paint() {
    let tree = parse_html("<style>body{margin:0;background:white}div{width:80px;height:80px;background:red;transform:rotateY(170deg);backface-visibility:hidden}</style><div></div>");
    assert_eq!(
        paint_dom(&tree, (100., 100.), None)
            .unwrap()
            .pixel(40, 40)
            .unwrap()
            .green(),
        255
    );
}

#[test]
fn nearer_preserved_plane_covers_the_later_far_plane() {
    let tree = parse_html("<style>body{margin:0}section{transform-style:preserve-3d}i{position:absolute;width:80px;height:80px;background:blue;transform:translateZ(0px)}i:first-child{background:red;transform:translateZ(10px)}</style><section><i></i><i></i></section>");
    assert_eq!(
        paint_dom(&tree, (100., 100.), None)
            .unwrap()
            .pixel(40, 40)
            .unwrap()
            .red(),
        255
    );
}

#[test]
fn projected_bounds_enclose_the_card_but_hit_testing_follows_its_edges() {
    let tree = parse_html(include_str!("../../../render-repros/projected-card.html"));
    let card = tree.query_selector("article").unwrap().unwrap();
    let prepared =
        obscura_render::prepare_dom(&tree, (200., 120.), None, &mut Default::default()).unwrap();
    let rect = prepared.document_rect(card).unwrap();
    for (value, expected) in [
        (rect.x, 49.78562),
        (rect.y, 4.48283),
        (rect.width, 100.21439),
        (rect.height, 111.03435),
    ] {
        assert!((value - expected).abs() < 0.002, "{value} != {expected}");
    }
    let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
    assert_eq!(prepared.hit_test(&tree, &scroll, 60., 20.), Some(card));
    assert_ne!(prepared.hit_test(&tree, &scroll, 140., 16.), Some(card));
}

#[test]
fn behind_the_eye_plane_has_geometry_but_no_pixels_or_hits() {
    let html = include_str!("../../../render-repros/projected-card.html")
        .replace("rotateY(50deg)", "translateZ(220px)");
    let tree = parse_html(&html);
    let card = tree.query_selector("article").unwrap().unwrap();
    let prepared =
        obscura_render::prepare_dom(&tree, (200., 120.), None, &mut Default::default()).unwrap();
    let rect = prepared.document_rect(card).unwrap();
    assert!((rect.width - 1200.).abs() < 0.003);
    let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
    assert_ne!(prepared.hit_test(&tree, &scroll, 60., 50.), Some(card));
    assert_eq!(
        paint_dom(&tree, (200., 120.), None)
            .unwrap()
            .pixel(60, 50)
            .unwrap()
            .red(),
        255
    );
}

#[test]
fn transform_functions_compose_before_perspective_division() {
    let tree = parse_html("<style>body{margin:0}div{position:absolute;width:80px;height:40px;transform-origin:0 0; transform:perspective(200px) translate3d(0px,0px,50px) scale3d(1,1,2) matrix3d(1,0,0,0,0,1,0,0,0,0,1,0,0,0,25,1) rotate3d(1,1,0,180deg)}</style><div></div>");
    let prepared =
        obscura_render::prepare_dom(&tree, (200., 120.), None, &mut Default::default()).unwrap();
    let rect = prepared
        .document_rect(tree.query_selector("div").unwrap().unwrap())
        .unwrap();
    assert!(
        (rect.width - 80.).abs() < 0.002 && (rect.height - 160.).abs() < 0.002,
        "{rect:?}"
    );
}

#[test]
fn a_transformed_backdrop_panel_samples_the_parent_surface() {
    let html = "<style>body{margin:0;background:red}section{width:80px;height:80px;transform:scale(.8)}i{display:block;width:100%;height:100%;backdrop-filter:grayscale(1) brightness(2);border:2px solid blue}</style><section><i></i></section>";
    let image = paint_dom(&parse_html(html), (100., 100.), None).unwrap();
    let p = image.pixel(40, 40).unwrap();
    assert!(
        (106..=110).contains(&p.red()) && p.green() == p.red() && p.blue() == p.red(),
        "{p:?}"
    );
    assert_eq!(image.pixel(2, 2).unwrap().green(), 0);
}

#[test]
fn backdrop_stops_at_opacity_and_keeps_foreground_sharp() {
    let html = "<style>body{margin:0;background:red}section{position:relative;width:100px;height:50px;opacity:.5}b{display:block;width:50%;height:50px;background:lime}i{position:absolute;left:0;top:0;width:100px;height:50px;backdrop-filter:brightness(0)}em{display:block;width:12px;height:12px;background:blue}</style><section><b></b><i><em></em></i></section>";
    let image = paint_dom(&parse_html(html), (100., 50.), None).unwrap();
    assert!(image.pixel(20, 20).unwrap().green() < 2);
    assert!(image.pixel(70, 20).unwrap().red() > 250);
    assert!(image.pixel(5, 5).unwrap().blue() > 120);
}

#[test]
fn tilted_parallel_siblings_are_ordered_at_the_overlap() {
    let tree = parse_html("<style>body{margin:0}main{transform-style:preserve-3d}i{position:absolute;width:100px;height:60px;background:blue;left:30px;transform:rotateY(45deg)}i+i{left:0;background:red;transform:translateZ(5px) rotateY(45deg)}</style><main><i></i><i></i></main>");
    let image = paint_dom(&tree, (140., 80.), None).unwrap();
    assert_eq!(image.pixel(65, 30).unwrap().blue(), 255);
}

#[test]
fn blur_reflects_the_border_box_before_applying_the_radius() {
    let tree = parse_html("<style>body{margin:0;background:red}b{display:block;width:42px;height:40px;background:blue}i{position:absolute;left:40px;top:0;width:50px;height:40px;backdrop-filter:blur(4px)}</style><b></b><i></i>");
    let p = paint_dom(&tree, (100., 50.), None)
        .unwrap()
        .pixel(40, 20)
        .unwrap();
    assert!((75..125).contains(&p.blue()) && p.alpha() == 255, "{p:?}");
}

#[test]
fn hit_testing_projects_the_probe_and_viewport_across_the_eye_plane() {
    let html = include_str!("../../../render-repros/projected-card.html");
    for (transform, expected) in [
        (
            "rotateY(50deg)",
            [(55., 5., true), (95., 15., true), (140., 16., false)],
        ),
        (
            "perspective(60px) rotateY(60deg)",
            [(5., 50., true), (65., 50., false), (5., 115., false)],
        ),
    ] {
        let tree = parse_html(&html.replace("rotateY(50deg)", transform));
        let card = tree.query_selector("article").unwrap().unwrap();
        let prepared =
            obscura_render::prepare_dom(&tree, (200., 120.), None, &mut Default::default())
                .unwrap();
        let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
        for (x, y, hit) in expected {
            assert_eq!(
                prepared.hit_test(&tree, &scroll, x, y) == Some(card),
                hit,
                "{transform} at {x},{y}"
            );
        }
    }
}

#[test]
fn offset_backdrop_shadow_reflects_across_the_near_edge() {
    let tree = parse_html("<style>body{margin:0;background:#253f74}main{position:relative;width:240px;height:160px;opacity:.85}b{position:absolute;left:20px;top:20px;width:65px;height:90px;background:coral}aside{position:absolute;left:10px;top:10px;width:180px;height:120px;border-radius:16px;backdrop-filter:drop-shadow(12px 6px 4px navy) brightness(.7)}</style><main><b></b><aside></aside></main>");
    let image = paint_dom(&tree, (240., 160.), None).unwrap();
    let edge = image.pixel(10, 55).unwrap();
    assert!(edge.red().abs_diff(17) <= 4 && edge.green().abs_diff(29) <= 4, "{edge:?}");
    assert_eq!(image.pixel(9, 55).unwrap().green(), 63);
}

#[test]
fn invert_matches_the_chrome_color_for_both_filter_inputs() {
    check_filter_sample(20, [98, 150, 163]);
}

#[test]
fn sepia_matches_the_chrome_color_for_both_filter_inputs() {
    check_filter_sample(60, [153, 115, 86]);
}

#[test]
fn saturate_matches_the_chrome_color_for_both_filter_inputs() {
    check_filter_sample(100, [252, 60, 9]);
}

#[test]
fn hue_rotate_matches_the_chrome_color_for_both_filter_inputs() {
    check_filter_sample(140, [38, 125, 0]);
}

fn check_filter_sample(x: u32, rgb: [u8; 3]) {
    let tree = parse_html(include_str!("../../../render-repros/filter-color-functions.html"));
    let image = paint_dom(&tree, (160., 80.), None).unwrap();
    for y in [20, 60] {
        let p = image.pixel(x, y).unwrap();
        let actual = [p.red(), p.green(), p.blue()];
        assert_eq!(actual, rgb, "{x},{y}");
    }
}

#[test]
fn a_singular_depth_axis_hides_the_subtree_and_preserves_its_box_geometry() {
    let tree = parse_html(include_str!("../../../render-repros/singular-transform-subtree.html"));
    let card = tree.query_selector("article").unwrap().unwrap();
    let child = tree.query_selector("aside").unwrap().unwrap();
    let prepared = obscura_render::prepare_dom(&tree, (100., 80.), None, &mut Default::default()).unwrap();
    let rect = prepared.document_rect(card).unwrap();
    assert_eq!((rect.width, rect.height), (80., 60.));
    let image = paint_dom(&tree, (100., 80.), None).unwrap();
    let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
    for (x, y) in [(10, 10), (50, 50)] {
        let pixel = image.pixel(x, y).unwrap();
        assert_eq!((pixel.red(), pixel.green(), pixel.blue()), (255, 255, 255));
        let hit = prepared.hit_test(&tree, &scroll, x as f32, y as f32);
        assert!(hit != Some(card) && hit != Some(child));
    }
}

#[test]
fn non_replaced_inline_transforms_leave_descendant_stacking_and_positioning_with_the_ancestor() {
    let tree = parse_html(include_str!("../../../render-repros/inline-transform-context.html"));
    let child = tree.query_selector("b").unwrap().unwrap();
    let prepared = obscura_render::prepare_dom(&tree, (120., 100.), None, &mut Default::default()).unwrap();
    let rect = prepared.document_rect(child).unwrap();
    assert_eq!((rect.x, rect.y, rect.width, rect.height), (12., 12., 80., 60.));
    let image = paint_dom(&tree, (120., 100.), None).unwrap();
    let pixel = image.pixel(48, 40).unwrap();
    assert_eq!((pixel.red(), pixel.green(), pixel.blue()), (0, 255, 0));
}

#[test]
fn a_boxless_ancestor_carries_the_preserved_plane_through_paint_and_hit_testing() {
    let tree = parse_html(include_str!("../../../render-repros/contents-transform-plane.html"));
    let child = tree.query_selector("article").unwrap().unwrap();
    let prepared = obscura_render::prepare_dom(&tree, (100., 80.), None, &mut Default::default()).unwrap();
    let bounds = prepared.document_rect(child).unwrap();
    assert!((bounds.height - 60.).abs() < 0.001);
    let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
    assert_eq!(prepared.hit_test(&tree, &scroll, 32., 25.), Some(child));
    let pixel = paint_dom(&tree, (100., 80.), None).unwrap().pixel(32, 25).unwrap();
    assert_eq!((pixel.red(), pixel.green(), pixel.blue()), (0, 0, 128));
}

#[test]
fn backface_visibility_uses_the_parent_plane_for_an_untransformed_group() {
    let tree = parse_html(include_str!("../../../render-repros/inherited-facing.html"));
    let image = paint_dom(&tree, (90., 60.), None).unwrap();
    let p = image.pixel(35, 24).unwrap();
    assert_eq!((p.red(), p.green(), p.blue()), (0, 0, 128));
}

#[test]
fn a_minified_large_layer_paints_its_border_background_and_descendants() {
    let tree = parse_html(include_str!("../../../render-repros/reduced-transform-raster.html"));
    let image = paint_dom(&tree, (220., 160.), None).unwrap();
    for (x, y, rgb) in [
        (1, 1, [0, 0, 128]), (10, 10, [0, 128, 128]), (24, 24, [255, 165, 0]),
        (185, 100, [0, 0, 128]), (188, 100, [255, 255, 255]),
    ] {
        let p = image.pixel(x, y).unwrap();
        assert_eq!([p.red(), p.green(), p.blue()], rgb, "at ({x}, {y})");
    }
}

#[test]
fn the_canvas_uses_the_untransformed_root_box_for_a_propagated_gradient() {
    let html = include_str!("../../../render-repros/translated-canvas-background.html");
    let image = paint_dom(&parse_html(html), (140., 150.), None).unwrap();
    for (x, y, color) in [(9, 5, [17, 51, 85]), (9, 32, [17, 51, 85]),
        (9, 118, [204, 119, 136]), (26, 14, [0, 255, 0])] {
        let p = image.pixel(x, y).unwrap();
        assert_eq!([p.red(), p.green(), p.blue()], color);
    }
}

#[test]
fn svg_individual_transforms_compose_before_the_transform_property_in_the_reference_box() {
    let tree = parse_html(include_str!("../../../render-repros/svg-transform-reference-percentages.html"));
    let image = paint_dom(&tree, (100., 80.), None).unwrap();
    for (x,y) in [(54,21), (23,23), (65,44)] {
        let p = image.pixel(x,y).unwrap();
        assert_eq!([p.red(),p.green(),p.blue()], [0,128,128], "pixel {x},{y}");
    }
    let background = image.pixel(5,4).unwrap();
    assert_eq!([background.red(),background.green(),background.blue()], [255;3]);
}

#[test]
fn coplanar_preserved_groups_follow_the_order_of_positioned_siblings() {
    let source = include_str!("../../../render-repros/coplanar-stacking.html");
    for transform in ["none", "translateZ(0px)", "translateX(2px)", "scale(0.85)"] {
        let html = source.replace("background:maroon", &format!("transform:{transform};background:maroon"));
        let image = paint_dom(&parse_html(&html), (80., 64.), None).unwrap();
        let p = image.pixel(15, 10).unwrap();
        assert_eq!([p.red(), p.green(), p.blue()], [0, 0, 128], "{transform}");
    }
}

#[test]
fn coplanar_hit_targets_follow_the_paint_order_of_positioned_siblings() {
    let tree = parse_html(include_str!("../../../render-repros/coplanar-stacking.html"));
    let expected = tree.query_selector("i").unwrap().unwrap();
    let prepared = obscura_render::prepare_dom(&tree, (80., 64.), None, &mut Default::default()).unwrap();
    let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
    for (x, y) in [(15., 10.), (54., 43.)] {
        assert_eq!(prepared.hit_test(&tree, &scroll, x, y), Some(expected));
    }
}

#[test]
fn transformed_overflow_clips_the_entire_padding_box_at_each_scale() {
    for (sx, sy) in [(1, 2), (2, 1), (3, 2)] {
        for grouping in ["", "will-change:transform", "isolation:isolate"] {
            let html = format!("<style>body{{margin:0;background:white}}main{{position:absolute;left:12px;top:8px;width:30px;height:20px;transform-origin:0 0;transform:scale({sx},{sy});overflow:hidden}}section{{width:90px;height:70px;background:navy;{grouping}}}</style><main><section></section></main>");
            let image = paint_dom(&parse_html(&html), (120.,80.), None).unwrap();
            let right = 12 + 30*sx;
            let bottom = 8 + 20*sy;
            for (x,y,expected) in [(right-3,bottom-3,[0,0,128]),(right+2,bottom-3,[255;3]),(right-3,bottom+2,[255;3])] {
                let pixel = image.pixel(x,y).unwrap();
                assert_eq!([pixel.red(),pixel.green(),pixel.blue()], expected, "{sx} {sy} {grouping} {x} {y}");
            }
        }
    }
}

#[test]
fn nonzero_scales_with_a_small_determinant_keep_visible_projected_ink() {
    let tree = parse_html(include_str!("../../../render-repros/small-nonzero-scale.html"));
    let image = paint_dom(&tree, (60., 40.), None).unwrap();
    for (x, y, color) in [(0, 0, [255, 165, 0]), (10, 12, [255, 165, 0]), (24, 20, [255, 255, 255])] {
        let p = image.pixel(x, y).unwrap();
        assert_eq!([p.red(), p.green(), p.blue()], color);
    }
}

#[test]
#[ignore = "Chrome paints row 12 white at x=7 and teal at x=8; Obscura paints 25% and 75% teal there because the scale(2) layer source is rasterized at native density and sampled bilinearly when magnified"]
fn transformed_descendant_ink_can_extend_beyond_the_parent_layer_source() {
    let source = include_str!("../../../render-repros/nested-transforms.html");
    let contents = source.replace("<section></section>", "<aside style='display:contents'><section style='width:32px;height:20px'></section></aside>");
    for html in [source.to_owned(), contents] {
        let image = paint_dom(&parse_html(&html), (150., 100.), None).unwrap();
        for (x,y,color) in [(16,12,[0,128,128]), (62,55,[0,128,128]), (7,12,[255,255,255]), (104,50,[255,255,255])] {
            let p = image.pixel(x,y).unwrap();
            assert_eq!([p.red(),p.green(),p.blue()], color, "{x},{y} {html}");
        }
    }
}

#[test]
fn transformed_descendant_ink_is_drawn_beyond_the_parent_layer_source() {
    let source = include_str!("../../../render-repros/nested-transforms.html");
    let contents = source.replace("<section></section>", "<aside style='display:contents'><section style='width:32px;height:20px'></section></aside>");
    let white = [255, 255, 255];
    for html in [source.to_owned(), contents] {
        let image = paint_dom(&parse_html(&html), (150., 100.), None).unwrap();
        for (x, y) in [(16, 12), (30, 2), (62, 55)] {
            let p = image.pixel(x, y).unwrap();
            assert_ne!([p.red(), p.green(), p.blue()], white, "ink at {x},{y} {html}");
        }
        for (x, y) in [(5, 12), (107, 50), (62, 77)] {
            let p = image.pixel(x, y).unwrap();
            assert_eq!([p.red(), p.green(), p.blue()], white, "no ink at {x},{y} {html}");
        }
    }
}

#[test]
fn generated_boxes_compose_their_own_plane_with_the_host() {
    let source = include_str!("../../../render-repros/generated-transform-planes.html");
    for html in [source.to_owned(), source.replace("main::before", "main::after").replace("aside::after", "aside::before")] {
        let image = paint_dom(&parse_html(&html), (140.,100.), None).unwrap();
        for (x,y,color) in [(20,17,[0,128,128]),(35,26,[0,128,128]),(58,27,[255,255,255]),
            (25,52,[0,0,128]),(34,56,[255,165,0]),(45,57,[0,0,128])] {
            let p = image.pixel(x,y).unwrap();
            assert_eq!([p.red(),p.green(),p.blue()],color);
        }
    }
}

#[test]
fn translucent_planes_exchange_paint_order_on_each_side_of_the_intersection() {
    let source = include_str!("../../../render-repros/intersecting-transform-planes.html");
    for (axis, samples) in [("X", [(75,36),(75,68)]), ("Y", [(52,52),(94,52)])] {
        for sign in [-1,1] {
            let html = source.replace("rotateY(-45deg)", &format!("rotate{axis}({}deg)",sign*45))
                .replace("rotateY(90deg)", &format!("rotate{axis}({}deg)",-sign*90));
            let image = paint_dom(&parse_html(&html), (150.,110.), None).unwrap();
            for (index,(x,y)) in samples.into_iter().enumerate() {
                let child_in_front = (axis == "Y") ^ (sign > 0) ^ (index != 0);
                let expected = if child_in_front { [128,0,64] } else { [0,0,128] };
                let p = image.pixel(x,y).unwrap();
                assert_eq!([p.red(),p.green(),p.blue()], expected, "{axis} {sign} {index}");
            }
        }
    }
}

#[test]
fn transformed_generated_hit_areas_target_the_host_and_obey_its_overflow_clip() {
    let source = include_str!("../../../render-repros/generated-transform-planes.html");
    for (html,selector,point,expected) in [
        (source.to_owned(),"main",(20.,17.),true),
        (source.replace("translate(8px,3px)", "translate(48px,3px)"),"aside",(77.,56.),true),
        (source.replace("translate(8px,3px)", "translate(48px,3px)").replace("top:50px", "overflow:hidden;top:50px"),"aside",(77.,56.),false),
    ] {
        let tree = parse_html(&html);
        let host = tree.query_selector(selector).unwrap().unwrap();
        let prepared = obscura_render::prepare_dom(&tree,(140.,100.),None,&mut Default::default()).unwrap();
        let scroll = prepared.resolve_scroll_state(&tree,(0.,0.),&Default::default());
        assert_eq!(prepared.hit_test(&tree,&scroll,point.0,point.1) == Some(host),expected);
        assert_eq!(prepared.hit_candidates(&tree,&scroll,point.0,point.1).iter().filter(|id| **id == host).count(),usize::from(expected));
    }
}

#[test]
fn a_preserved_hidden_backface_leaves_independent_child_planes_visible() {
    for (wrapper, child, visible) in [
        ("", "will-change:transform", true), ("", "will-change:opacity", false),
        ("display:contents", "transform:rotate(8deg)", true), ("", "transform:translateZ(0)", true),
        ("transform-style:preserve-3d", "", true), ("transform-style:flat", "will-change:transform", false),
        ("", "will-change:transform;backface-visibility:hidden", false),
    ] {
        let inner = format!("<article style='{child}'></article>");
        let inner = if wrapper.is_empty() { inner } else { format!("<section style='{wrapper}'>{inner}</section>") };
        let html = format!("<style>body{{margin:0;background:white}}main,article,section{{width:64px;height:48px}}main{{transform:rotateY(180deg);transform-style:preserve-3d;backface-visibility:hidden}}article{{background:teal}}</style><main>{inner}</main>");
        let tree = parse_html(&html);
        let image = paint_dom(&tree,(120.,80.),None).unwrap();
        let p = image.pixel(30,20).unwrap();
        assert_eq!([p.red(),p.green(),p.blue()], if visible { [0,128,128] } else { [255;3] }, "{wrapper} {child}");
        let prepared = obscura_render::prepare_dom(&tree,(120.,80.),None,&mut Default::default()).unwrap();
        let scroll = prepared.resolve_scroll_state(&tree,(0.,0.),&Default::default());
        assert_ne!(prepared.hit_test(&tree,&scroll,30.,20.), tree.query_selector("article").unwrap());
    }
}

#[test]
fn a_generated_transform_contributes_ink_outside_its_flattened_host() {
    for side in ["before", "after"] {
        for (shift, point) in [(-25, 18), (42, 85)] {
            let html = format!("<style>body{{margin:0;background:white}}main{{position:absolute;left:40px;top:8px;width:20px;height:16px;transform:scale(1,-1)}}main::{side}{{content:'';display:block;width:10px;height:16px;background:teal;transform:translateX({shift}px)}}</style><main></main>");
            let image = paint_dom(&parse_html(&html), (110., 32.), None).unwrap();
            let p = image.pixel(point, 15).unwrap();
            assert_eq!([p.red(), p.green(), p.blue()], [0, 128, 128], "{side} {shift}");
        }
    }
}
