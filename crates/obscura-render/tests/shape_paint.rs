#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

#[test]
fn circle_clip_and_an_elliptical_border_box_have_the_same_coverage() {
    let image = |decoration| {
        let html = format!("<style>body{{margin:0}}div{{width:100px;height:80px;background:black;{decoration}}}</style><div></div>");
        paint_dom(&parse_html(&html), (120., 100.), None).unwrap()
    };
    let clipped = image("clip-path:ellipse(50% 50%)");
    let rounded = image("border-radius:50%");
    let different = clipped
        .pixels()
        .iter()
        .zip(rounded.pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(different, 0);
}

#[test]
fn bevelled_padding_edge_clips_the_contents_of_a_scroll_container() {
    let html = "<style>body{margin:0}main{width:100px;height:100px;border-radius:50%;corner-shape:bevel;overflow:hidden}div{height:100%;background:green}</style><main><div></div></main>";
    let image = paint_dom(&parse_html(html), (120., 120.), None).unwrap();
    assert_eq!(image.pixel(20, 20).unwrap().red(), 255);
    assert_eq!(image.pixel(30, 30).unwrap().red(), 0);
}

#[test]
fn a_root_backdrop_filter_cannot_filter_the_canvas_background() {
    let html = "<style>html{background:green;backdrop-filter:invert(1)}</style>Text";
    let image = paint_dom(&parse_html(html), (100., 80.), None).unwrap();
    let pixel = image.pixel(0, 0).unwrap();
    assert_eq!((pixel.red(), pixel.green(), pixel.blue()), (0, 128, 0));
    let reference = paint_dom(&parse_html(&html.replace(";backdrop-filter:invert(1)", "")), (100., 80.), None).unwrap();
    assert_eq!(image.pixels().iter().zip(reference.pixels()).filter(|(a, b)| a != b).count(), 0);
}

#[test]
fn border_area_background_is_visible_only_where_a_border_is_painted() {
    let html = "<style>body{margin:0}div{width:50px;height:50px;border:10px solid transparent;background:green;background-clip:border-area}</style><div></div>";
    let image = paint_dom(&parse_html(html), (100., 100.), None).unwrap();
    assert_eq!(image.pixel(3, 20).unwrap().green(), 128);
    assert_eq!(image.pixel(30, 30).unwrap().green(), 255);
}

#[test]
fn generated_boxes_inherit_curvature_and_the_computed_corner_radius() {
    let html = "<style>body{margin:0}div{position:relative;width:100px;height:100px;font-size:25px;border-radius:2em;corner-shape:bevel}div::before{content:'';position:absolute;inset:0;background:green;font-size:10px;border-radius:inherit;corner-shape:inherit}</style><div></div>";
    let image = paint_dom(&parse_html(html), (120., 120.), None).unwrap();
    assert_eq!(image.pixel(15, 15).unwrap().red(), 255);
    assert_eq!(image.pixel(30, 30).unwrap().red(), 0);
}

#[test]
fn equivalent_ellipses_cast_the_same_blurred_shadow_and_double_outline() {
    let image = |css| {
        let html = format!("<style>body{{margin:0}}div{{margin:40px;width:20px;height:70px;box-shadow:5px 3px 7px green;outline:15px double blue;{css}}}</style><div></div>");
        paint_dom(&parse_html(&html), (140., 170.), None).unwrap()
    };
    let shaped = image("border-shape:ellipse(50% 50%)");
    let rounded = image("border-radius:50%");
    let different = shaped
        .pixels()
        .iter()
        .zip(rounded.pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(different, 0);
}

#[test]
fn transparent_border_sides_reveal_the_border_area_image_layer() {
    let html = "<style>body{margin:0}div{width:40px;height:40px;border:10px solid transparent;border-left:0;background-image:linear-gradient(green,green);background-clip:border-area}</style><div></div>";
    let image = paint_dom(&parse_html(html), (100., 100.), None).unwrap();
    assert_eq!(image.pixel(20, 5).unwrap().green(), 128);
    assert_eq!(image.pixel(1, 25).unwrap().green(), 255);
    assert_eq!(image.pixel(45, 25).unwrap().green(), 128);
}

#[test]
fn each_border_shape_uses_the_reference_box_after_its_path() {
    let specified = |value| obscura_render::style::specified_image_value("border-shape", value);
    assert_eq!(specified("padding-box circle()"), None);
    assert_eq!(specified("circle() padding-box margin-box circle()"), None);
    let pair = "circle() border-box circle() content-box";
    assert_eq!(specified(pair).as_deref(), Some(pair));
    let tree = parse_html(
        "<div id='box' style='border-shape:circle() border-box circle() border-box'></div>",
    );
    let view =
        obscura_render::prepare_dom(&tree, (100., 100.), None, &mut Default::default()).unwrap();
    let style = view
        .computed_style(tree.get_element_by_id("box").unwrap())
        .unwrap();
    assert_eq!(style["border-shape"], "circle() border-box");
}

#[test]
fn independent_background_axes_move_the_tile_on_their_own_axis() {
    let html = "<style>body{margin:0}div{width:80px;height:70px;background:white linear-gradient(green,green) 0 0 / 10px 20px no-repeat;background-position-y:bottom 3px;background-position-x:right 2px}</style><div></div>";
    let image = paint_dom(&parse_html(html), (100., 100.), None).unwrap();
    assert_eq!(image.pixel(68, 47).unwrap().green(), 128);
    assert_eq!(image.pixel(77, 66).unwrap().green(), 128);
    assert_eq!(image.pixel(67, 47).unwrap().green(), 255);
    assert_eq!(image.pixel(68, 67).unwrap().green(), 255);
}

#[test]
fn a_translucent_border_between_two_shapes_reveals_the_canvas() {
    let html = "<style>body{margin:0}div{width:100px;height:100px;background:lightblue;border-shape:circle(50px) circle(30px);border-color:rgba(255,0,0,.5)}</style><div></div>";
    let image = paint_dom(&parse_html(html), (110., 110.), None).unwrap();
    let ring = image.pixel(50, 10).unwrap();
    assert_eq!((ring.red(), ring.green(), ring.blue()), (255, 127, 127));
    assert_eq!(image.pixel(50, 50).unwrap().red(), 173);
}

#[test]
fn a_repeating_image_paints_beneath_a_translucent_border() {
    let html = r#"<style>body{margin:0}div{width:20px;height:20px;border:8px solid rgba(0,128,0,.75);background-image:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='5' height='5'%3E%3Crect width='5' height='5' fill='lime'/%3E%3C/svg%3E")}</style><div></div>"#;
    let image = paint_dom(&parse_html(html), (50., 50.), None).unwrap();
    let border = image.pixel(2, 2).unwrap();
    assert_eq!((border.red(), border.green(), border.blue()), (0, 160, 0));
    assert_eq!(image.pixel(23, 23).unwrap().green(), 255);
}

#[test]
fn quoted_svg_mask_urls_keep_the_xml_attribute_quotes() {
    let html = r#"<style>body{margin:0}div{background:green;width:50px;height:50px;mask:url('data:image/svg+xml,%3Csvg xmlns="http://www.w3.org/2000/svg" width="50" height="50"%3E%3Crect width="25" height="50"/%3E%3C/svg%3E')}</style><div></div>"#;
    let image = paint_dom(&parse_html(html), (60., 60.), None).unwrap();
    assert_eq!(image.pixel(12, 20).unwrap().green(), 128);
    assert_eq!(image.pixel(38, 20).unwrap().green(), 255);
}

#[test]
fn dotted_border_sides_place_whole_dots_inside_the_border_box() {
    let html = "<style>body{margin:0}div{margin:20px;width:150px;height:150px;box-sizing:border-box;border:50px solid white;border-left:dotted 50px blue}</style><div></div>";
    let image = paint_dom(&parse_html(html), (200., 220.), None).unwrap();
    for (x, y, red) in [(35, 45, 0), (45, 95, 255), (40, 145, 0), (45, 145, 255), (45, 181, 255)] {
        assert_eq!(image.pixel(x, y).unwrap().red(), red, "at ({x}, {y})");
    }
}

#[test]
fn calculated_unbounded_conic_stops_keep_their_color_and_type() {
    let css = "conic-gradient(in hsl, lime 0 calc(infinity * 0%))";
    assert_eq!(obscura_render::style::specified_image_value("background-image", css).as_deref(),
        Some("conic-gradient(in hsl, lime 0deg, lime calc(NaN * 1%))"));
    for gradient in [css, "conic-gradient(in lch, lime 0 calc(infinity * 1%))",
        "conic-gradient(from calc(infinity * 1deg), lime 0 100%)"] {
        let html = format!("<style>body{{margin:0}}div{{width:20px;height:20px;background:{gradient}}}</style><div></div>");
        let image = paint_dom(&parse_html(&html), (30., 30.), None).unwrap();
        let pixel = image.pixel(5, 12).unwrap();
        assert_eq!((pixel.red(), pixel.green(), pixel.blue()), (0, 255, 0), "{gradient}");
    }
}

#[test]
fn a_gradient_resolves_tree_counting_against_the_element_that_uses_it() {
    let render = |css| {
        let html = format!("<style>body{{margin:0}}div{{width:30px;height:30px;background:{css}}}</style><span></span><div></div>");
        paint_dom(&parse_html(&html), (40., 40.), None).unwrap()
    };
    let dependent = render("conic-gradient(hsl(calc(50deg * sibling-index()) 100% 50%), green)");
    let expected = render("conic-gradient(hsl(100deg 100% 50%), green)");
    assert_ne!(expected.pixel(15, 5).unwrap().red(), 255);
    assert_eq!(dependent.pixels().iter().zip(expected.pixels()).filter(|(a, b)| a != b).count(), 0);
}

#[test]
fn concave_inner_corners_meet_before_replaced_content_is_clipped() {
    let html = r#"<style>img{width:200px;height:200px;border-radius:50%;corner-shape:bevel scoop notch square;box-sizing:border-box;border:20px solid blue}</style><img src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='1' height='1'%3E%3Crect width='1' height='1' fill='lime'/%3E%3C/svg%3E">"#;
    let image = paint_dom(&parse_html(html), (220., 220.), None).unwrap();
    for (x, y, rgb) in [(160, 110, (255, 255, 255)), (60, 110, (0, 255, 0)), (135, 88, (0, 0, 255))] {
        let pixel = image.pixel(x, y).unwrap();
        assert_eq!((pixel.red(), pixel.green(), pixel.blue()), rgb, "at ({x}, {y})");
    }
}

#[test]
fn a_rounded_border_side_covers_the_corner_when_the_adjacent_border_is_absent() {
    let html = "<style>body{margin:0}div{width:9px;height:100px;border-top:100px solid lime;border-left:100px solid black;border-top-right-radius:10px;border-bottom-left-radius:10px}</style><div></div>";
    let image = paint_dom(&parse_html(html), (140., 220.), None).unwrap();
    let pixel = image.pixel(108, 11).unwrap();
    assert_eq!((pixel.red(), pixel.green(), pixel.blue()), (0, 255, 0));
}

#[test]
fn rounded_inset_and_radius_paint_the_same_border_and_outline() {
    let render = |css| {
        let html = format!("<style>body{{margin:0}}div{{margin:12px;width:200px;height:50px;box-sizing:border-box;border:10px solid green;outline:2px solid blue;{css}}}</style><div></div>");
        paint_dom(&parse_html(&html), (226., 76.), None).unwrap()
    };
    let shaped = render("border-shape:inset(0 round 25px)");
    let rounded = render("border-radius:25px");
    let differences = shaped.pixels().iter().zip(rounded.pixels()).filter(|(a, b)| a != b).count();
    assert_eq!(differences, 0);
}

#[test]
fn opaque_bevelled_border_covers_the_background_at_its_outer_edge() {
    let render = |background, border| {
        let html = format!("<style>body{{margin:0}}div{{width:100px;height:100px;box-sizing:border-box;border:10px solid {border};border-image-source:none;border-radius:40px;corner-shape:bevel;background:{background}}}</style><div></div>");
        paint_dom(&parse_html(&html), (110., 110.), None).unwrap()
    };
    let green = render("lime", "blue");
    let clear = render("transparent", "blue");
    for y in 0..5 {
        for x in 0..100 {
            assert_eq!(green.pixel(x, y), clear.pixel(x, y), "at ({x}, {y})");
        }
    }
    assert_eq!(green.pixel(50, 50).unwrap().green(), 255);
    let translucent = render("lime", "rgba(0,0,255,.5)");
    assert!(translucent.pixel(50, 4).unwrap().green() > 100);
}

#[test]
fn an_acute_border_and_its_offset_shadow_extend_to_the_same_tip() {
    for (border, half_height, offset) in [(8, 5, 23), (11, 7, 31), (5, 3, 17)] {
        let top = 45 - half_height;
        let bottom = 45 + half_height;
        let html = format!("<style>body{{margin:0}}main{{width:145px;height:99px;box-sizing:border-box;border:{border}px solid blue;border-shape:polygon(64px 45px,117px {top}px,117px {bottom}px) border-box;box-shadow:0 {offset}px 0 lime}}</style><main></main>");
        let image = paint_dom(&parse_html(&html), (170., 140.), None).unwrap();
        for x in 0..64 {
            let border = image.pixel(x, 45).unwrap();
            let shadow = image.pixel(x, 45 + offset).unwrap();
            assert_eq!(border.red() < 128, shadow.red() < 128, "at x {x}, offset {offset}");
        }
    }
}

#[test]
fn computed_conic_stops_clamp_both_signs_after_converting_units() {
    for (calculation, expected) in [
        ("1e19deg", "2.86708e+15deg"),
        ("-7e14turn", "-2.86708e+15deg"),
        ("NaN * 1%", "0%"),
        ("5e200%", "3.40282e+38%"),
        ("1.23456789deg", "1.23457deg"),
    ] {
        let html = format!("<main id='target' style='background-image:conic-gradient(red calc({calculation}),tan)'></main>");
        let tree = parse_html(&html);
        let view = obscura_render::prepare_dom(&tree, (130., 70.), None, &mut Default::default()).unwrap();
        let style = view.computed_style(tree.get_element_by_id("target").unwrap()).unwrap();
        assert_eq!(style["background-image"], format!("conic-gradient(rgb(255, 0, 0) {expected}, rgb(210, 180, 140))"));
    }
}

#[test]
fn gradient_stops_use_the_root_and_element_line_heights() {
    for (root_line, line) in [(42, 29), (76, 21)] {
        let pixels = root_line + line;
        let render = |stop: &str| {
            let html = format!("<style>html{{font-size:15px;line-height:{root_line}px}}body{{margin:0}}main{{line-height:{line}px;width:150px;height:38px;background:linear-gradient(to right,red {stop},blue {stop})}}</style><main id='box'></main>");
            let tree = parse_html(&html);
            let mut cache = Default::default();
            let view = obscura_render::prepare_dom(&tree, (161., 48.), None, &mut cache).unwrap();
            let css = view.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
            (css["background-image"].clone(), paint_dom(&tree, (161., 48.), None).unwrap())
        };
        let (css, actual) = render("calc(1lh + 1rlh)");
        let (reference_css, expected) = render(&format!("{pixels}px"));
        assert_eq!(css, reference_css);
        assert_eq!(actual.pixels(), expected.pixels());
        assert_eq!(actual.pixel(pixels - 1, 12).unwrap().red(), 255);
        assert_eq!(actual.pixel(pixels, 12).unwrap().blue(), 255);
    }
}

#[test]
fn logical_corner_shapes_cascade_with_physical_corners_in_the_inherited_flow() {
    for (mode, direction, expected) in [
        ("horizontal-tb", "rtl", ["infinity", "0", "infinity", "1"]),
        ("vertical-rl", "ltr", ["-infinity", "0", "-1", "1"]),
        ("vertical-lr", "rtl", ["infinity", "1", "infinity", "0"]),
        ("sideways-lr", "rtl", ["infinity", "-1", "1", "-1"]),
    ] {
        let base = format!("body{{writing-mode:{mode};direction:{direction}}}main{{corner-shape:notch scoop square bevel}}div{{width:80px;height:80px;border-radius:24px;background:green}}");
        let sample = |declarations: &str| {
            let tree = parse_html(&format!("<style>{base}div{{{declarations}}}</style><main><div id='box'></div></main>"));
            let view = obscura_render::prepare_dom(&tree, (100., 100.), None, &mut Default::default()).unwrap();
            let style = view.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
            (style, paint_dom(&tree, (100., 100.), None).unwrap())
        };
        let (style, actual) = sample("corner-block-start-shape:bevel scoop;corner-top-left-shape:square;corner-end-start-shape:inherit");
        let expected = expected.map(|v| format!("superellipse({v})"));
        for (side, value) in ["top-left", "top-right", "bottom-right", "bottom-left"].into_iter().zip(&expected) {
            assert_eq!(&style[format!("corner-{side}-shape").as_str()], value, "{mode} {direction}");
        }
        let (_, reference) = sample(&format!("corner-shape:{}", expected.join(" ")));
        assert_eq!(actual.pixels(), reference.pixels(), "{mode} {direction}");
        let pseudo = |shapes: &str| {
            let html = format!("<style>{base}main::before{{content:'';display:block;width:80px;height:80px;border-radius:24px;background:green;{shapes}}}</style><main></main>");
            paint_dom(&parse_html(&html), (100., 100.), None).unwrap()
        };
        let logical = pseudo("corner-block-start-shape:bevel scoop;corner-top-left-shape:square;corner-end-start-shape:inherit");
        assert_eq!(logical.pixels(), pseudo(&format!("corner-shape:{}", expected.join(" "))).pixels(), "{mode} {direction} ::before");
    }
}

#[test]
fn a_border_side_uses_the_whole_corner_curve_when_the_next_side_is_absent() {
    for (rx, ry) in [(103, 59), (64, 117), (88, 88)] {
        let render = |paint: &str| {
            let html = format!("<style>body{{margin:0}}div{{box-sizing:border-box;width:200px;height:160px;border-top-right-radius:{rx}px {ry}px;{paint}}}</style><div></div>");
            paint_dom(&parse_html(&html), (210., 170.), None).unwrap()
        };
        let border = render("border-top:124px solid black;border-left:8px solid blue");
        let reference = render("background:black");
        for y in 0..ry {
            for x in (200 - rx)..200 {
                assert_eq!(border.pixel(x, y), reference.pixel(x, y), "radius {rx} by {ry}, pixel {x} {y}");
            }
        }
    }
}

#[test]
fn adjoining_solid_border_sides_share_coverage_across_their_join() {
    let color = "rgba(12,76,208,.65)";
    let raster = |css: &str| {
        let html = format!("<style>body{{margin:0;background:gold}}div{{width:150px;height:120px;box-sizing:border-box;{css}}}</style><div></div>");
        paint_dom(&parse_html(&html), (160., 130.), None).unwrap()
    };
    let reference = raster(&format!("background:{color}"));
    for (top, left) in [(38, 38), (43, 25), (19, 42)] {
        let border = raster(&format!("border:solid {color};border-width:{top}px 0 0 {left}px;border-top-right-radius:16px"));
        for y in 0..top {
            for x in 0..left {
                assert_eq!(border.pixel(x, y), reference.pixel(x, y), "widths {left}, {top} at {x}, {y}");
            }
        }
    }
}

#[test]
fn unequal_double_borders_follow_the_same_corner_as_two_solid_stripes() {
    let render = |inner: bool, top: u32, left: u32| {
        let rule = if inner {
            let t = (top as f32 / 3.).round() as u32;
            let l = (left as f32 / 3.).round() as u32;
            let (x,y) = (left - l, top - t);
            format!("i{{border:solid navy;border-width:{t}px 0 0 {l}px}}b{{position:absolute;top:{y}px;left:{x}px;width:{}px;height:{}px;border:solid navy;border-width:{t}px 0 0 {l}px;border-top-left-radius:{}px {}px}}", 136 - x, 108 - y, 52 - x, 34 - y)
        } else {
            format!("i{{border:double navy;border-width:{top}px 0 0 {left}px}}b{{display:none}}")
        };
        let html = format!("<style>body{{margin:0}}i,b{{display:block;box-sizing:border-box;width:136px;height:108px;border-top-left-radius:52px 34px}}{rule}</style><i></i><b></b>");
        paint_dom(&parse_html(&html), (145., 118.), None).unwrap()
    };
    for (top, left) in [(13, 8), (18, 12), (11, 16)] {
        assert!(render(false, top, left).data() == render(true, top, left).data(), "widths {top} and {left}");
    }
}
