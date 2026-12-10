#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{paint_dom, prepare_dom, RenderResourceCache};

#[test]
fn gradient_computed_values_use_the_cascaded_font_and_resolve_stop_colors() {
    let tree = parse_html("<style>#box{font-size:12px;background-image:radial-gradient(in lch ellipse 2em 30% at top right, green, white)}</style><div id=box></div>");
    let mut resources = RenderResourceCache::default();
    let view = prepare_dom(&tree, (80.0, 80.0), None, &mut resources).unwrap();
    let properties = view
        .computed_style(tree.get_element_by_id("box").unwrap())
        .unwrap();
    assert_eq!(
        properties.get("background-image").map(String::as_str),
        Some("radial-gradient(24px 30% at 100% 0% in lch, rgb(0, 128, 0), rgb(255, 255, 255))")
    );
}

#[test]
fn linear_light_gradient_interpolates_the_light_before_encoding_srgb() {
    let tree = parse_html("<style>*{margin:0}div{width:101px;height:20px;background-image:linear-gradient(to right in srgb-linear,black,white)}</style><div></div>");
    let image = paint_dom(&tree, (101.0, 20.0), None).unwrap();
    let pixel = image.pixel(50, 10).unwrap();
    assert!((186..=189).contains(&pixel.red()), "{pixel:?}");
    assert_eq!(pixel.green(), pixel.red());
    assert_eq!(pixel.blue(), pixel.red());
}

fn red_channel(style: &str, points: &[(u32, u32)]) -> Vec<u8> {
    let tree = parse_html(&format!("<style>*{{margin:0}}body{{background:black}}#box{{width:24px;height:20px;{style}}}#box span{{display:block;width:100%;height:100%;background:inherit}}</style><div id=box><span></span></div>"));
    let image = paint_dom(&tree, (32.0, 24.0), None).unwrap();
    points
        .iter()
        .map(|&(x, y)| image.pixel(x, y).unwrap().red())
        .collect()
}

#[test]
fn spaced_background_tiles_leave_the_gap_transparent() {
    let channels = red_channel(
        "background-image:image(white);background-size:10px 20px;background-repeat:space no-repeat",
        &[(1, 10), (12, 10), (20, 10)],
    );
    assert_eq!(channels, [255, 0, 255]);
}

#[test]
fn image_mask_composites_the_element_and_its_child() {
    let channels = red_channel(
        "background:white;mask:linear-gradient(90deg,black 50%,transparent 50%)",
        &[(4, 8), (19, 8)],
    );
    assert_eq!(channels, [255, 0]);
}

#[test]
fn clip_path_circle_clips_subtree_pixels() {
    let channels = red_channel(
        "background:white;clip-path:circle(7px at 12px 10px)",
        &[(1, 1), (12, 10)],
    );
    assert_eq!(channels, [0, 255]);
}

#[test]
fn border_image_retains_its_slice_and_leaves_the_unfilled_center() {
    let tree=parse_html("<style>*{margin:0}body{background:black}div{width:14px;height:12px;border:4px solid red;border-image-source:linear-gradient(white,white);border-image-slice:3}</style><div></div>");
    let image = paint_dom(&tree, (32.0, 24.0), None).unwrap();
    assert_eq!(image.pixel(2, 8).unwrap().green(), 255);
    assert_eq!(image.pixel(9, 8).unwrap().green(), 0);
}

#[test]
fn image_set_selects_a_supported_density_and_mime_type() {
    let channels=red_channel("background-image:image-set(linear-gradient(red,red) 3x,linear-gradient(black,black) type('image/unknown') 1x,linear-gradient(gray,gray) 1x)",&[(3,5)]);
    assert_eq!(channels, [128]);
}

#[test]
fn computed_image_keywords_follow_the_dom_parent() {
    let tree=parse_html("<style>#parent{image-rendering:pixelated;image-orientation:none}#child{object-position:right 5px bottom 2px}</style><div id=parent><span id=child></span></div>");
    let mut resources = RenderResourceCache::default();
    let view = prepare_dom(&tree, (80.0, 80.0), None, &mut resources).unwrap();
    let p = view
        .computed_style(tree.get_element_by_id("child").unwrap())
        .unwrap();
    assert_eq!(
        p.get("image-rendering").map(String::as_str),
        Some("pixelated")
    );
    assert_eq!(p.get("image-orientation").map(String::as_str), Some("none"));
    assert_eq!(
        p.get("object-position").map(String::as_str),
        Some("calc(100% - 5px) calc(100% - 2px)")
    );
}

#[test]
fn repeating_radial_color_stop_lengths_use_the_final_tile_geometry() {
    let channels = red_channel(
        "background-image:repeating-radial-gradient(circle at 0px 0px,white 0 3px,black 3px 6px)",
        &[(1, 0), (4, 0), (7, 0), (10, 0)],
    );
    assert_eq!(channels, [255, 0, 255, 0]);
}

#[test]
fn svg_clip_paths_use_the_graphics_elements_object_bounds() {
    let tree=parse_html("<style>body{margin:0}g{clip-path:path('M0 10h12v10H0z')}</style><svg width='40' height='30'><g><rect y='-10' width='12' height='30' fill='red'/><rect width='12' height='10' fill='green'/></g></svg>");
    let image = paint_dom(&tree, (40.0, 30.0), None).unwrap();
    assert_eq!(image.pixel(4, 5).unwrap().green(), 128);
    let outside = image.pixel(4, 13).unwrap();
    assert_eq!(outside.red(), outside.green());
}

#[test]
fn svg_mask_uses_the_positioning_area_for_an_oversized_gradient() {
    let tree=parse_html("<style>body{margin:0}g{mask:linear-gradient(90deg,transparent 25%,black 25% 50%,transparent 50%) 50% / 200% 100%}</style><svg width='40' height='20'><g><rect width='10' height='10' fill='green'/><rect x='10' width='10' height='10' fill='red'/></g></svg>");
    let image = paint_dom(&tree, (40.0, 20.0), None).unwrap();
    assert_eq!(image.pixel(4, 5).unwrap().green(), 128);
    let outside = image.pixel(15, 5).unwrap();
    assert_eq!(outside.red(), outside.green());
}

#[test]
fn elliptical_radius_resolves_font_lengths_and_preserves_percentages() {
    let tree = parse_html(
        "<style>#box{font-size:20px;border-radius:2em / 10% 20%}</style><div id=box></div>",
    );
    let mut resources = RenderResourceCache::default();
    let view = prepare_dom(&tree, (80.0, 80.0), None, &mut resources).unwrap();
    let p = view
        .computed_style(tree.get_element_by_id("box").unwrap())
        .unwrap();
    assert_eq!(
        p.get("border-radius").map(String::as_str),
        Some("40px / 10% 20%")
    );
}

#[test]
fn pixelated_images_keep_the_edge_between_adjacent_texels() {
    let tree=parse_html("<style>body{margin:0}img{width:12px;height:6px;image-rendering:pixelated}</style><img src='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGNgYGD4//8/AAYBAv4CsjmuAAAAAElFTkSuQmCC'>");
    let image = paint_dom(&tree, (12.0, 6.0), None).unwrap();
    assert_eq!(image.pixel(5, 2).unwrap().red(), 0);
    assert_eq!(image.pixel(6, 2).unwrap().red(), 255);
}

#[test]
fn prefixed_cross_fade_weights_the_two_premultiplied_images() {
    let channels=red_channel("background-image:-webkit-cross-fade(linear-gradient(black,black),linear-gradient(white,white),25%)",&[(5,5)]);
    assert_eq!(channels, [64]);
}

#[test]
fn exif_orientation_can_differ_between_elements_sharing_an_image() {
    let bytes=base64::Engine::decode(&base64::engine::general_purpose::STANDARD, "/9j/4AAQSkZJRgABAQAAAQABAAD/4QAiRXhpZgAATU0AKgAAAAgAAQESAAMAAAABAAYAAAAAAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAAEAAIDASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDjKKKK+aP3A//Z").unwrap();
    let tree=parse_html("<style>*{margin:0}img{display:block}#raw{image-orientation:none}</style><img id=turned src='test.jpg'><img id=raw src='test.jpg'>");
    let mut cache = RenderResourceCache::with_loader(move |_: &str| Some(bytes.clone()));
    let view = prepare_dom(
        &tree,
        (40.0, 40.0),
        Some("https://example.test/"),
        &mut cache,
    )
    .unwrap();
    for (id, width, height) in [("turned", "4px", "2px"), ("raw", "2px", "4px")] {
        let css = view
            .computed_style(tree.get_element_by_id(id).unwrap())
            .unwrap();
        assert_eq!(css["width"], width);
        assert_eq!(css["height"], height);
    }
}

#[test]
fn image_positions_and_density_calculations_use_property_specific_dimensions() {
    use obscura_render::style::supports_declaration;

    assert!(supports_declaration("background-position", "left 3px bottom"));
    assert!(!supports_declaration("object-position", "left 3px bottom"));
    assert!(!supports_declaration("mask-position", "left 3px bottom"));
    assert!(supports_declaration(
        "background-image",
        "image-set(image(red) calc(3 * 96dpi))",
    ));
    assert!(!supports_declaration(
        "background-image",
        "image-set(image(red) calc(3deg * 2))",
    ));
}

#[test]
fn computed_clip_rectangles_retain_lengths_and_percentage_edges() {
    let tree = parse_html("<div id=box style='font-size:20px;clip-path:xywh(0 10% 2px .5em)'></div>");
    let mut resources = RenderResourceCache::default();
    let view = prepare_dom(&tree, (100.0, 120.0), None, &mut resources).unwrap();
    let properties = view.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
    assert_eq!(
        properties.get("clip-path").map(String::as_str),
        Some("inset(10% calc(100% - 2px) calc(90% - 10px) 0px)"),
    );
}

#[test]
fn explicit_color_spaces_survive_inheritance_and_legacy_overrides() {
    let tree = parse_html("<div style='color:color(srgb 1 0 0)'><span id=child></span><span id=old style='color:blue'></span></div>");
    let mut resources = RenderResourceCache::default();
    let view = prepare_dom(&tree, (80.0, 80.0), None, &mut resources).unwrap();
    for (id, expected) in [("child", "color(srgb 1 0 0)"), ("old", "rgb(0, 0, 255)")] {
        let properties = view.computed_style(tree.get_element_by_id(id).unwrap()).unwrap();
        assert_eq!(properties["color"], expected);
    }
}

#[test]
fn rounded_ancestor_clips_and_an_image_mask_cover_the_group_once() {
    let tree = parse_html("<style>*{margin:0}body{background:black}main{width:32px;height:32px;overflow:hidden;border-radius:12px}section{width:40px;height:32px;background:white;mask-image:linear-gradient(rgba(0,0,0,.5),rgba(0,0,0,.5))}span{display:block;width:40px;height:32px;background:white}</style><main><section><span></span></section></main>");
    let image = paint_dom(&tree, (40.0, 40.0), None).unwrap();
    assert_eq!(image.pixel(0, 0).unwrap().red(), 0);
    assert_eq!(image.pixel(35, 16).unwrap().red(), 0);
    assert!((127..=128).contains(&image.pixel(16, 16).unwrap().red()));
}

#[test]
fn legacy_clip_uses_positioned_border_box_coordinates_for_its_subtree() {
    use obscura_render::style::supports_declaration;

    assert!(!supports_declaration("clip", "rect(0, 50%, auto, 0)"));
    let tree = parse_html("<style>*{margin:0}body{background:black}.box{width:16px;height:8px;clip:rect(auto .5em auto 0);font-size:16px;background:white}.box>i{display:block;width:16px;height:8px;background:red}#abs{position:absolute;top:10px}</style><div class=box></div><div class=box id=abs><i></i></div>");
    let image = paint_dom(&tree, (24.0, 24.0), None).unwrap();
    assert_eq!(image.pixel(12, 4).unwrap().red(), 255);
    assert_eq!(image.pixel(4, 14).unwrap().red(), 255);
    assert_eq!(image.pixel(12, 14).unwrap().red(), 0);
    let mut cache = RenderResourceCache::default();
    let view = prepare_dom(&tree, (24.0, 24.0), None, &mut cache).unwrap();
    let properties = view.computed_style(tree.get_element_by_id("abs").unwrap()).unwrap();
    assert_eq!(properties["clip"], "rect(auto, 8px, auto, 0px)");
}

#[test]
fn conditional_images_use_the_elements_color_scheme_for_paint_and_cssom() {
    let tree = parse_html("<style>*{margin:0}section{color-scheme:dark}i{display:block;width:8px;height:8px;background-image:light-dark(image(red),image(blue))}</style><i id=light></i><section><i id=dark></i></section>");
    let mut cache = RenderResourceCache::default();
    let view = prepare_dom(&tree, (10.0, 20.0), None, &mut cache).unwrap();
    let image = paint_dom(&tree, (10.0, 20.0), None).unwrap();
    for (id, y, css, red, blue) in [
        ("light", 3, "image(rgb(255, 0, 0))", 255, 0),
        ("dark", 12, "image(rgb(0, 0, 255))", 0, 255),
    ] {
        let properties = view.computed_style(tree.get_element_by_id(id).unwrap()).unwrap();
        assert_eq!(properties["background-image"], css);
        let pixel = image.pixel(3, y).unwrap();
        assert_eq!((pixel.red(), pixel.blue()), (red, blue));
    }
}

#[test]
fn clip_radius_canonicalizes_pixel_and_percentage_terms_without_losing_the_basis() {
    let tree = parse_html("<i id=box style='clip-path:circle(calc(150px + 0%))'></i>");
    let mut cache = RenderResourceCache::default();
    let view = prepare_dom(&tree, (100.0, 100.0), None, &mut cache).unwrap();
    let properties = view.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
    assert_eq!(properties["clip-path"], "circle(calc(0% + 150px))");
    assert_eq!(
        obscura_render::style::specified_image_value("clip-path", "circle(calc(195px + -15%))").unwrap(),
        "circle(calc(-15% + 195px))"
    );
}

#[test]
fn shape_commands_resolve_percentages_against_the_clip_box() {
    let channels = red_channel(
        "background:white;clip-path:shape(from left top, hline to right, line by -100% 100%, close)",
        &[(3, 3), (22, 18)],
    );
    assert_eq!(channels, [255, 0]);
}

#[test]
fn generated_background_border_and_text_share_the_mask() {
    for (pseudo, position) in [("before", "static"), ("after", "absolute")] {
        let tree = parse_html(&format!("<style>*{{margin:0}}body{{background:black}}main::{pseudo}{{content:'ABC';display:block;position:{position};left:0;top:0;width:96px;height:96px;box-sizing:border-box;border:4px solid white;background:white;color:red;mask-image:linear-gradient(to right,black 50%,transparent 50%)}}</style><main></main>"));
        let image = paint_dom(&tree, (96.0,96.0), None).unwrap();
        for y in 0..96 {
            for x in 0..96 {
                let pixel = image.pixel(x, y).unwrap();
                assert_eq!(pixel.red(), if x < 48 { 255 } else { 0 }, "{pseudo} at {x},{y}");
            }
        }
    }
}

#[test]
fn inline_atomic_boxes_keep_both_continuations_across_a_forced_break() {
    for (decoration, width) in [("slice", 40.0), ("clone", 60.0)] {
        let tree = parse_html(&format!("<style>div{{font-size:40px;line-height:100px}}#box{{border:20px solid;border-radius:40px;box-decoration-break:{decoration}}}b{{display:inline-block;width:20px}}</style><div><span id=box><b></b><br><b></b></span></div>"));
        let mut resources = RenderResourceCache::default();
        let view = prepare_dom(&tree, (400.,300.), None, &mut resources).unwrap();
        let pieces = &view.layout().inline_fragments[&tree.get_element_by_id("box").unwrap()];
        assert_eq!(pieces.len(), 2, "{decoration}");
        assert_eq!((pieces[0].width, pieces[1].width), (width, width));
        assert_eq!(pieces[1].y - pieces[0].y, 100.);
    }
}

#[test]
fn calculation_functions_in_conic_stop_angles_share_the_css_math_grammar() {
    use obscura_render::style::specified_image_value;
    for (factor, angle) in [("sqrt(4)", "30deg"), ("hypot(3, 4)", "75deg")] {
        let calculated = format!("conic-gradient(red calc({factor} * 15deg), blue)");
        let literal = format!("conic-gradient(red {angle}, blue)");
        let compute = |value: &str| {
            let tree = parse_html(&format!("<div id='box' style='background-image:{value}'></div>"));
            let view = prepare_dom(&tree, (80., 80.), None, &mut RenderResourceCache::default()).unwrap();
            view.computed_style(tree.get_element_by_id("box").unwrap()).unwrap()["background-image"].clone()
        };
        assert!(specified_image_value("background-image", &literal).is_some());
        assert_eq!(compute(&calculated), compute(&literal));
    }
}

#[test]
fn gradient_stop_validation_is_independent_of_the_color_function() {
    use obscura_render::style::specified_image_value;
    for gradient in ["linear-gradient", "radial-gradient", "conic-gradient", "repeating-linear-gradient"] {
        for color in ["red", "light-dark(red, blue)", "color-mix(in srgb, red, blue)"] {
            assert!(specified_image_value("background-image", &format!("{gradient}({color},white)")).is_some());
            assert_eq!(specified_image_value("background-image", &format!("{gradient}({color},invalid-stop,white)")), None);
        }
    }
}

fn hinted_gradient(width: u32, hint: &str) -> tiny_skia::Pixmap {
    let tree = parse_html(&format!("<style>body{{margin:0;height:12px;background:linear-gradient(to right in srgb,black,{hint},white)}}</style>"));
    paint_dom(&tree, (width as f32, 12.), None).unwrap()
}

#[test]
fn absolute_gradient_hints_use_the_gradient_line_as_their_basis() {
    for (width, px) in [(184, 46), (312, 78)] {
        assert_eq!(hinted_gradient(width, "25%").data(), hinted_gradient(width, &format!("{px}px")).data());
    }
}

#[test]
fn narrow_gradient_hints_apply_the_weight_at_each_sample() {
    for (width, hint) in [(300, 0.005_f32), (500, 0.0125_f32)] {
        let image = hinted_gradient(width, &format!("{}%", hint * 100.));
        let exponent = 0.5_f32.ln() / hint.ln();
        for x in [1, 3, 6, 11] {
            let fraction = (x as f32 + 0.5) / width as f32;
            let expected = (255. * fraction.powf(exponent)).round() as u8;
            assert!(image.pixel(x, 5).unwrap().red().abs_diff(expected) <= 1, "x={x} hint={hint}");
        }
    }
}

#[test]
fn image_set_resolution_sets_the_natural_size_of_a_bitmap() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut bitmap = tiny_skia::Pixmap::new(18, 12).unwrap();
    bitmap.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
    let data = STANDARD.encode(bitmap.encode_png().unwrap());
    for density in [1, 2, 3] {
        let tree = parse_html(&format!("<style>body{{margin:0}}div{{width:42px;height:28px;background:yellow image-set(url(data:image/png;base64,{data}) {density}x) no-repeat}}</style><div></div>"));
        let painted = paint_dom(&tree, (42., 28.), None).unwrap();
        for y in 0..16 {
            for x in 0..24 {
                assert_eq!(painted.pixel(x, y).unwrap().blue(), if x < 18 / density && y < 12 / density { 255 } else { 0 }, "density={density}, x={x}, y={y}");
            }
        }
    }
}

#[test]
fn hints_participate_in_gradient_stop_fixup() {
    for (authored, fixed) in [
        ("black, 80%, white 40%, red", "black, 80%, white 80%, red"),
        ("black, white, 90%, red", "black, white 45%, 90%, red"),
        ("black, 30px, white, red 50px", "black, 30px, white 40px, red 50px"),
    ] {
        let draw = |stops| {
            let tree = parse_html(&format!("<style>body{{margin:0}}div{{width:100px;height:12px;background:linear-gradient(to right in srgb,{stops})}}</style><div></div>"));
            paint_dom(&tree, (100., 12.), None).unwrap()
        };
        let a = draw(authored);
        let b = draw(fixed);
        for x in 0..100 {
            assert_eq!(a.pixel(x, 6), b.pixel(x, 6), "{authored} at {x}");
        }
    }
}

#[test]
fn a_changed_device_resolution_reselects_images_in_retained_styles() {
    use obscura_render::{paint_prepared, prepare_dom_with_retained_styles, css::StylesheetCache};
    let tree = parse_html("<style>body{margin:0}div{width:16px;height:16px;background-image:image-set(image(red) 1x,image(blue) 2x,image(green) 4x)}</style><div></div>");
    let mut cache = RenderResourceCache::default();
    let viewport = (20., 20.);
    let mut sheets = StylesheetCache::default();
    let mut view = prepare_dom(&tree, viewport, None, &mut cache).unwrap();
    for (scale, expected) in [(1.0, (255, 0, 0)), (1.5, (0, 0, 255)), (3.0, (0, 128, 0)), (0.75, (255, 0, 0))] {
        cache.set_image_device_scale(scale);
        view = prepare_dom_with_retained_styles(&tree, viewport, None, &mut cache, &[], &mut sheets, view, &[]).unwrap();
        let image = paint_prepared(&tree, &mut view, &mut cache, (0., 0.)).unwrap();
        let p = image.pixel(8, 8).unwrap();
        assert_eq!((p.red(), p.green(), p.blue()), expected, "scale {scale}");
    }
}

#[test]
fn an_interrupted_position_cannot_reset_a_background() {
    use obscura_render::style::{compute_style, specified_image_value};
    for value in ["left url(x) / contain", "bottom repeat-x left", "steelblue, coral"] {
        assert_eq!(specified_image_value("background", value), None, "{value}");
        let style = compute_style("div", Some(&format!("background:lime;background:{value}")));
        assert_eq!(style.background_color.unwrap().to_rgba8(), [0, 255, 0, 255]);
    }
    assert_eq!(specified_image_value("background", "no-repeat url(tile.png)").as_deref(),
        Some("url(\"tile.png\") no-repeat"));
}

#[test]
fn border_image_slice_width_and_outset_form_one_component() {
    use obscura_render::style::specified_image_value;
    assert!(specified_image_value("border-image", "url(tile.png) 15 / / 2 repeat").is_some());
    for value in ["15 / none / 2", "15 none / 2", "15 / 2 repeat / 3", "15 none 12"] {
        assert_eq!(specified_image_value("border-image", value), None, "{value}");
    }
    assert!(specified_image_value("border-image-source", "none, none").is_none());
}

#[test]
fn inherited_shadow_keeps_computed_lengths_and_resolves_currentcolor_on_the_child() {
    let tree = parse_html("<style>main{font-size:6px;color:blue;box-shadow:1em 2em currentcolor,3em 1px red}div{font-size:12px;color:lime;box-shadow:inherit}</style><main><div id=b></div></main>");
    let mut cache = RenderResourceCache::default();
    let view = prepare_dom(&tree, (80., 60.), None, &mut cache).unwrap();
    let styles = view.computed_style(tree.get_element_by_id("b").unwrap()).unwrap();
    assert_eq!(styles.get("box-shadow").map(String::as_str),
        Some("rgb(0, 255, 0) 6px 12px 0px 0px, rgb(255, 0, 0) 18px 1px 0px 0px"));
}

#[test]
fn legacy_clip_follows_ancestry_across_fixed_positioning() {
    let tree = parse_html("<style>*{margin:0}body{background:white}main{position:absolute;width:30px;height:16px;clip:rect(0,auto,auto,4px)}aside{position:fixed;left:0;top:0}i{display:block;width:25px;height:15px;transform:translateY(8px);background:red}</style><main><aside><i></i></aside></main>");
    let image = paint_dom(&tree, (40., 32.), None).unwrap();
    assert_eq!(image.pixel(10, 12).unwrap().green(), 0);
    for (x, y) in [(1, 12), (10, 18)] {
        assert_eq!(image.pixel(x, y).unwrap().green(), 255);
    }
}

#[test]
fn selecting_a_generated_image_preserves_its_gradient_sampling() {
    let gradient = "repeating-linear-gradient(red, blue 25%)";
    let draw = |image: &str| {
        let tree = parse_html(&format!("<div style='width:100px;height:100px;background-image:{image}'></div>"));
        paint_dom(&tree, (120., 120.), None).unwrap()
    };
    let direct = draw(gradient);
    let selected = draw(&format!("image-set({gradient} 2x)"));
    assert!(direct.data() == selected.data(), "the selected gradient differs from the direct image");
}

#[test]
fn propagated_background_images_use_the_root_positioning_box() {
    for (origin, x, y) in [("border-box", 7, 9), ("padding-box", 9, 11), ("content-box", 14, 14)] {
        let tree = parse_html(&format!("<style>html{{margin:9px 7px;border:2px solid transparent;padding:3px 5px;height:40px}}body{{margin:12px;padding:4px;background:linear-gradient(red,red) 0 0 / 3px 4px no-repeat {origin},white}}</style><body></body>"));
        let image = paint_dom(&tree, (80., 72.), None).unwrap();
        for (dx, dy) in [(0, 0), (2, 3)] {
            assert_eq!(image.pixel(x + dx, y + dy).unwrap().green(), 0, "{origin}");
        }
        assert_eq!(image.pixel(x + 3, y).unwrap().green(), 255, "{origin}");
    }
}

#[test]
fn sharp_gradient_hints_are_sampled_at_device_pixel_centers() {
    use obscura_render::{paint_prepared_region_with_scroll, CaptureRegion};
    let tree = parse_html("<style>*{margin:0}div{height:10px;background:linear-gradient(to right in srgb, black, 1px, white)}</style><div></div>");
    let mut resources = RenderResourceCache::default();
    let mut prepared = prepare_dom(&tree, (200., 10.), None, &mut resources).unwrap();
    let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
    let exponent = 0.5_f32.ln() / (1.0_f32 / 200.).ln();
    for scale in [1.5, 2., 3.] {
        let region = CaptureRegion::new(0., 0., 200., 10., scale);
        let image = paint_prepared_region_with_scroll(&tree, &mut prepared, &mut resources, &scroll, region).unwrap();
        for x in 0..20 {
            let fraction = (x as f32 + 0.5) / (200. * scale);
            let expected = (255. * fraction.powf(exponent)).round() as u8;
            assert!(image.pixel(x, 4).unwrap().red().abs_diff(expected) <= 1, "scale={scale} x={x}");
        }
    }
}

#[test]
fn gradient_background_edges_cover_device_pixels_like_a_color_fill() {
    use obscura_render::{paint_prepared_region_with_scroll, CaptureRegion};
    let edges = |declarations: &str, scale: f32, points: [(u32, u32); 4]| {
        let html = format!("<style>*{{margin:0}}body{{background:white}}div{{position:absolute;left:1px;top:1px;width:6px;height:6px;{declarations}}}</style><div></div>");
        let tree = parse_html(&html);
        let mut resources = RenderResourceCache::default();
        let mut prepared = prepare_dom(&tree, (12., 12.), None, &mut resources).unwrap();
        let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
        let image = paint_prepared_region_with_scroll(&tree, &mut prepared, &mut resources, &scroll, CaptureRegion::new(0., 0., 12., 12., scale)).unwrap();
        points.map(|(x, y)| image.pixel(x, y).unwrap().red())
    };
    let gradient = "background:linear-gradient(160deg, black, #010101)";
    for (border, half_covered) in [("", [(1, 5), (5, 1), (10, 5), (5, 10)]), (";border:1px solid transparent", [(1, 7), (7, 1), (13, 7), (7, 13)])] {
        let color = edges(&format!("background:black{border}"), 1.5, half_covered);
        let painted = edges(&format!("{gradient}{border}"), 1.5, half_covered);
        assert!(color.iter().all(|value| (100..=155).contains(value)), "{border}: {color:?}");
        assert!(color.iter().zip(&painted).all(|(a, b)| a.abs_diff(*b) <= 2), "{border}: color {color:?} gradient {painted:?}");
    }
    assert_eq!(edges(gradient, 2., [(1, 5), (5, 1), (14, 5), (5, 14)]), [255; 4]);
    assert!(edges(gradient, 2., [(2, 5), (5, 2), (13, 5), (5, 13)]).iter().all(|&value| value <= 1));
}

#[test]
fn image_backgrounds_stop_at_borders_that_hide_them() {
    use obscura_render::{paint_prepared_region_with_scroll, CaptureRegion};
    let green = |declarations: &str| {
        let html = format!("<style>*{{margin:0}}body{{background:white}}div{{position:absolute;left:1px;top:1px;width:6px;height:6px;{declarations}}}</style><div></div>");
        let tree = parse_html(&html);
        let mut resources = RenderResourceCache::default();
        let mut prepared = prepare_dom(&tree, (12., 12.), None, &mut resources).unwrap();
        let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
        let image = paint_prepared_region_with_scroll(&tree, &mut prepared, &mut resources, &scroll, CaptureRegion::new(0., 0., 12., 12., 1.5)).unwrap();
        [(1, 7), (7, 1), (13, 7), (7, 13), (7, 7)].map(|(x, y)| image.pixel(x, y).unwrap().green())
    };
    let gradient = "background:linear-gradient(160deg, blue, #0000fe)";
    let border_only = green("border:1px solid red");
    let hidden = green(&format!("{gradient};border:1px solid red"));
    assert!(border_only[..4].iter().zip(&hidden).all(|(a, b)| a.abs_diff(*b) <= 2), "border {border_only:?} gradient {hidden:?}");
    assert_eq!(hidden[4], 0);
    let color = green("background:blue;border:1px solid red");
    assert!(color[..4].iter().zip(&border_only).all(|(a, b)| *a + 40 < *b), "color {color:?} border {border_only:?}");
    let translucent = green(&format!("{gradient};border:1px solid rgba(255,0,0,.99)"));
    assert!(translucent[..4].iter().zip(&color).all(|(a, b)| a.abs_diff(*b) <= 3), "translucent {translucent:?} color {color:?}");
}

#[test]
fn collapsed_table_boxes_keep_their_computed_radius_and_paint_square_corners() {
    let draw = |mode: &str, radii: &str| {
        let tree = parse_html(&format!("<style>*{{margin:0}}table{{border-spacing:0;border-collapse:{mode}}}table,td{{border:3px solid black;border-radius:{radii};background:green}}td{{border-collapse:separate;width:42px;height:30px}}</style><table><tr><td id=c></td></tr></table>"));
        let mut resources = RenderResourceCache::default();
        let view = prepare_dom(&tree, (72., 54.), None, &mut resources).unwrap();
        assert_eq!(view.computed_style(tree.get_element_by_id("c").unwrap()).unwrap()["border-top-left-radius"], radii);
        paint_dom(&tree, (72., 54.), None).unwrap()
    };
    assert!(draw("collapse", "12px").data() == draw("collapse", "0px").data());
    assert!(draw("separate", "12px").data() != draw("separate", "0px").data());
}

#[test]
fn canvas_background_requires_a_principal_box() {
    let draw = |display: &str, ink: &str| {
        let tree = parse_html(&format!("<style>body{{display:{display};background:{ink}}}</style><body><i></i>"));
        paint_dom(&tree, (36., 24.), None).unwrap()
    };
    for display in ["none", "contents", "block"] {
        let actual = draw(display, "linear-gradient(teal, navy) orange");
        assert_eq!(actual.data() == draw(display, "transparent").data(), display != "block", "{display}");
    }
}

#[test]
fn translucent_backgrounds_and_inset_shadows_use_the_same_source_over_color() {
    for (foreground, backdrop) in [("rgba(255,165,0,.5)", "rgba(0,0,255,.5)"),
                                   ("rgba(118,45,170,.33)", "rgba(56,192,22,.65)")] {
        let tree = parse_html(&format!("<style>*{{margin:0}}div{{width:60px;height:20px;background:{backdrop}}}.shadow{{box-shadow:inset 12px 0 {foreground}}}i{{display:block;width:12px;height:20px;background:{foreground}}}</style><div class=shadow></div><div><i></i></div>"));
        let image = paint_dom(&tree, (60., 40.), None).unwrap();
        assert_eq!(image.pixel(4,4), image.pixel(4,24));
    }
}

#[test]
fn nonnegative_image_lengths_keep_their_unit_when_clamped() {
    let tree = parse_html("<style>div{font-size:18px;background-size:calc(-12%) -0px;mask-size:-0% calc(2px - 1em);shape-margin:-0%;border-top-left-radius:calc(-7%) 8px;clip-path:ellipse(calc(-15%) -0px)}</style><div id=box></div>");
    let mut resources = RenderResourceCache::default();
    let view = prepare_dom(&tree, (88., 64.), None, &mut resources).unwrap();
    let properties = view.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
    for (name, expected) in [("background-size", "0% 0px"), ("mask-size", "0% 0px"),
                             ("shape-margin", "0%"), ("border-top-left-radius", "0% 8px")] {
        assert_eq!(properties[name], expected, "{name}");
    }
    assert!(properties["clip-path"].starts_with("ellipse(0% 0px"), "{}", properties["clip-path"]);
}

#[test]
fn border_image_components_resolve_calculations_in_their_accepted_type() {
    use obscura_render::style::specified_image_value;
    let render = |outset: &str, slice: &str| {
        let tree = parse_html(&format!("<style>*{{margin:0}}div{{margin:10px;width:32px;height:25px;border:3px solid red;border-image-source:linear-gradient(45deg, blue, gold);border-image-slice:{slice};border-image-outset:{outset}}}</style><div></div>"));
        paint_dom(&tree, (64., 55.), None).unwrap()
    };
    assert!(render("calc(1 + 1)", "calc(8% * 2)").data() == render("2", "16%").data());
    assert!(render("2", "16%").data() != render("0", "100%").data());
    for (name, value) in [("border-image-outset", "-0px"), ("border-image-width", "-0%"),
                          ("border-image-slice", "calc(2 + 5) calc(30% - 4%) fill")] {
        assert!(specified_image_value(name, value).is_some(), "{name} {value}");
    }
    for (name, value) in [("border-image-outset", "3%"), ("border-image-width", "-2px"),
                          ("border-image-slice", "calc(12% + 8px)")] {
        assert!(specified_image_value(name, value).is_none(), "{name} {value}");
    }
}

#[test]
fn explicit_radial_sizes_resolve_each_axis_in_the_gradient_tile() {
    let draw = |width: u32, height: u32, font: u32, size: &str, property: &str| {
        let stops = if property == "mask-image" { "black 0 58%, transparent 58%" } else { "green 0 58%, navy 58%" };
        let tree = parse_html(&format!("<style>*{{margin:0}}div{{width:{width}px;height:{height}px;font-size:{font}px;background-color:orange;{property}:radial-gradient({size} at center,{stops})}}</style><div></div>"));
        paint_dom(&tree, (width as f32, height as f32), None).unwrap()
    };
    for (width, height, font) in [(120, 84, 13), (144, 72, 17)] {
        let explicit = format!("{}px {}px", font + 9, height / 3);
        for name in ["background-image", "mask-image"] {
            let actual = draw(width, height, font, "min(4em, calc(1em + 9px)) calc(100% / 3)", name);
            let expected = draw(width, height, font, &explicit, name);
            assert!(actual.data() == expected.data(), "{name} at {width} by {height}");
            assert_ne!(expected.pixel(width / 2, height / 2), expected.pixel(0, 0));
        }
        assert!(draw(width, height, font, "min(50px, 2em)", "background-image").data()
            == draw(width, height, font, &format!("{}px", font * 2), "background-image").data());
    }
}

#[test]
fn radial_shape_and_size_are_independent_grammar_components() {
    use obscura_render::style::specified_image_value;
    let parse = |geometry: &str| specified_image_value("background-image", &format!("radial-gradient({geometry}, red, blue)"));
    for size in ["circle calc(30% + 3px)", "12px ellipse 20%", "ellipse 2px", "12px 15px circle"] {
        assert!(parse(size).is_none(), "{size}");
    }
    for (left, right) in [("ellipse 12px 20%", "12px 20% ellipse"), ("circle min(2em, 51px)", "min(2em, 51px) circle")] {
        let value = parse(left).unwrap();
        assert_eq!(Some(value), parse(right));
    }
}

#[test]
fn inherited_corner_calculations_resolve_percentages_on_each_box() {
    let compare = |w: u32, h: u32, math: bool| {
        let horizontal = (w as f32 * 0.45).min(37.);
        let vertical = (h as f32 * 0.32).max(12.);
        let rule = if math {
            "section{font-size:13px;border-radius:min(calc(2em + 11px), 45%) / max(12px, 32%)}div{border-radius:inherit}".to_owned()
        } else {
            format!("div{{border-radius:{horizontal}px / {vertical}px}}")
        };
        let html = format!("<style>body{{margin:0}}section{{width:230px;height:140px}}div{{width:{w}px;height:{h}px;border:6px solid navy;box-sizing:border-box;background:gold;font-size:25px}}{rule}</style><section><div id=b></div></section>");
        let tree = parse_html(&html);
        let mut resources = RenderResourceCache::default();
        let view = prepare_dom(&tree, (240., 150.), None, &mut resources).unwrap();
        if math {
            let computed = view.computed_style(tree.get_element_by_id("b").unwrap()).unwrap();
            for part in ["min(", "37px", "45%", "max(", "32%"] {
                assert!(computed["border-top-left-radius"].contains(part), "{}", computed["border-top-left-radius"]);
            }
        }
        paint_dom(&tree, (240., 150.), None).unwrap()
    };
    for (width, height) in [(58, 31), (96, 92), (195, 61)] {
        assert!(compare(width, height, true).data() == compare(width, height, false).data(), "{width} by {height}");
    }
}

#[test]
fn radius_supports_and_computed_style_share_the_length_percentage_grammar() {
    use obscura_render::style::supports_declaration;
    for name in ["border-radius", "border-bottom-right-radius"] {
        for value in ["min(16px, 42%) 20%", "calc(-13%) 0px", "var(--corner)", "inherit"] {
            assert!(supports_declaration(name, value), "{name} {value}");
        }
        for value in ["-2% 8px", "4deg", "10px / / 4px", "red"] {
            assert!(!supports_declaration(name, value), "{name} {value}");
        }
    }
    assert!(supports_declaration("border-radius", "2px 4% 0 3em / 5% 8px"));
    assert!(!supports_declaration("border-bottom-right-radius", "3px / 4px"));
    let tree = parse_html("<style>b,i{display:block;font:30px monospace}b{border-top-left-radius:calc(-12%) 8px;border-top-right-radius:3ch 0%}i{width:3ch}</style><b id=b></b><i id=measure></i>");
    let mut cache = RenderResourceCache::default();
    let prepared = prepare_dom(&tree, (160., 80.), None, &mut cache).unwrap();
    let node = tree.get_element_by_id("b").unwrap();
    let style = prepared.computed_style(node).unwrap();
    assert_eq!(style["border-top-left-radius"], "0% 8px");
    let measure = prepared.computed_style(tree.get_element_by_id("measure").unwrap()).unwrap();
    let radius: f32 = style["border-top-right-radius"].strip_suffix("px 0%").unwrap().parse().unwrap();
    let advance: f32 = measure["width"].strip_suffix("px").unwrap().parse().unwrap();
    assert!((radius - advance).abs() <= 1. / 64., "{radius} versus {advance}");
}

#[test]
fn blend_modes_use_the_transparent_document_group_before_the_capture_background() {
    use obscura_render::paint_prepared_with_scroll_and_surface_color;
    for mode in ["difference", "soft-light", "multiply"] {
        let draw = |isolated: bool, backdrop| {
            let wrapper = if isolated { "isolation:isolate" } else { "" };
            let html = format!("<style>body{{margin:0}}section{{{wrapper}}}i,b{{display:block;width:28px;height:24px}}i{{background:rgba(40,80,160,.55)}}b{{margin:-12px 0 0 13px;mix-blend-mode:{mode};background:rgba(200,45,110,.7)}}</style><section><i></i><b></b></section>");
            let tree = parse_html(&html);
            let mut cache = RenderResourceCache::default();
            let viewport = (52., 42.);
            let mut prepared = prepare_dom(&tree, viewport, None, &mut cache).unwrap();
            let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &Default::default());
            paint_prepared_with_scroll_and_surface_color(&tree, &mut prepared, &mut cache, &scroll, backdrop).unwrap()
        };
        for backdrop in [[255, 255, 255, 255], [78, 115, 9, 133], [0, 0, 0, 0]] {
            let actual = draw(false, backdrop);
            let reference = draw(true, backdrop);
            for (x, y) in [(32, 30), (19, 16), (4, 4), (49, 38)] {
                assert_eq!(actual.pixel(x, y), reference.pixel(x, y), "{mode} {backdrop:?} at {x},{y}");
            }
        }
    }
}
