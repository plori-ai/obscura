#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{paint_dom, Pixmap};

fn render(style: &str, content: &str) -> Pixmap {
    let html = format!("<html style='background:white'><body style='margin:0'><div style='position:absolute;left:70px;top:48px;width:80px;height:80px;{style}'>{content}</div></body></html>");
    paint_dom(&parse_html(&html), (240.0, 176.0), None).unwrap()
}

fn ink(image: &Pixmap, x: u32, y: u32) -> u8 {
    255 - image.pixel(x, y).unwrap().red()
}

#[test]
fn filtered_edge_tracks_a_discrete_gaussian_at_small_and_large_radii() {
    for sigma in [0.55_f64, 1.25, 2.0, 5.0, 12.0] {
        let image = render(&format!("background:black;filter:blur({sigma}px)"), "");
        let weight = |i: i32| (-0.5 * (f64::from(i) / sigma).powi(2)).exp();
        let total: f64 = (-80..=80).map(weight).sum();
        for x in 44..98 {
            let expected = (70..150).map(|i| weight(x - i)).sum::<f64>() * 255.0 / total;
            let actual = ink(&image, x as u32, 88);
            assert!((expected - f64::from(actual)).abs() <= 7.0, "sigma={sigma} x={x} expected={expected} actual={actual}");
        }
    }
}

#[test]
fn rounded_spread_shadow_has_the_same_soft_edge_at_the_viewport_boundary() {
    let paint = |x| render(&format!("left:{x}px;border-radius:0 30px 20px 8px;box-shadow:4px 10px 10px 4px black"), "");
    let middle = paint(70);
    let edge = paint(-6);
    for y in 30..170 {
        for x in 0..128 {
            assert_eq!(ink(&edge, x, y), ink(&middle, x + 76, y), "x={x} y={y}");
        }
    }
    let edge_alpha = ink(&edge, 40, 142);
    assert!((95..=140).contains(&edge_alpha), "alpha at spread edge {edge_alpha}");
}

#[test]
fn blurred_circle_follows_the_elliptical_corner_at_forty_five_degrees() {
    let image = render("border-radius:50%;box-shadow:80px 0 10px 4px black", "");
    let mut expected = 0.0;
    let mut total = 0.0;
    for y in -20..=20 {
        for x in -20..=20 {
            let weight = (-f64::from(x*x + y*y) / 50.0).exp();
            let dx = f64::from(221 + x) + 0.5 - 190.0;
            let dy = f64::from(57 + y) + 0.5 - 88.0;
            if dx*dx + dy*dy <= 44.0_f64.powi(2) { expected += weight; }
            total += weight;
        }
    }
    let alpha = f64::from(ink(&image, 221, 57));
    assert!((alpha - 255.0 * expected / total).abs() < 8.0, "diagonal edge alpha {alpha}");
}

#[test]
fn rotated_shadow_preserves_its_soft_edge() {
    let image = render("transform:rotate(90deg);box-shadow:0 12px 8px black", "");
    let alpha = ink(&image, 58, 85);
    assert!((115..=155).contains(&alpha), "alpha at rotated edge {alpha}");
}

#[test]
fn inset_shadow_fades_from_the_padding_edge_above_the_background() {
    let image = render("background:white;border:4px solid red;border-radius:12px;box-shadow:inset 0 8px 8px black", "");
    assert!(ink(&image, 110, 53) > 220);
    assert!((85..=145).contains(&ink(&image, 110, 60)));
    assert_eq!(ink(&image, 110, 90), 0);
    assert_eq!(image.pixel(110, 50).unwrap().green(), 0);
}

#[test]
fn text_shadow_blurs_the_glyph_coverage_at_fractional_sigma() {
    let paint = |radius| render(&format!("font:48px/64px sans-serif;color:transparent;text-shadow:0 8px {radius}px black"), "M");
    let glyph = paint(0.0);
    let shadow = paint(1.3);
    let weight = |i: i32| (-0.5 * (f64::from(i) / 0.65).powi(2)).exp();
    let total = (-3..=3).map(weight).sum::<f64>().powi(2);
    let mut peak = 0.0_f64;
    for y in 50..130 {
        for x in 60..130 {
            let mut expected = 0.0;
            for dy in -3..=3 {
                for dx in -3..=3 {
                    expected += weight(dx) * weight(dy) * f64::from(ink(&glyph, (x + dx) as u32, (y + dy) as u32));
                }
            }
            peak = peak.max((expected / total - f64::from(ink(&shadow, x as u32, y as u32))).abs());
        }
    }
    assert!(peak < 3.0, "peak coverage error {peak}");
}

#[test]
fn solid_background_blur_uses_the_clipped_ellipse_before_filtering() {
    let paint = |x| render(&format!("left:{x}px;width:84px;height:84px;box-sizing:border-box;padding:2px;background:black;background-clip:content-box;border-radius:50%;filter:blur(4px)"), "");
    let middle = paint(72);
    let edge = paint(-7);
    for y in 35..150 {
        for x in 0..100 {
            assert_eq!(ink(&middle, x + 79, y), ink(&edge, x, y), "x={x} y={y}");
        }
    }
    let alpha = ink(&middle, 142, 61);
    assert!((96..=136).contains(&alpha), "blurred diagonal of a 40px radius circle: {alpha}");
}

#[test]
fn drop_shadow_filters_the_ring_alpha_and_preserves_list_order() {
    let image = render("border:8px solid black;filter:drop-shadow(rgb(0,128,0) 54px 0 4px) opacity(50%)", "");
    let edge = image.pixel(219, 80).unwrap();
    assert!((185..=222).contains(&edge.red()) && edge.green() > edge.red() + 12, "{edge:?}");
    assert_eq!(image.pixel(177, 80).unwrap().red(), 255);
    assert!((126..=129).contains(&image.pixel(73, 80).unwrap().red()));
}

#[test]
fn zero_blur_drop_shadow_uses_current_color_and_signed_offsets() {
    for color in ["", " currentColor"] {
        let child = format!("<div style='width:10px;height:10px;background:black;filter:drop-shadow(-18px 16px 0{color})'></div>");
        let image = render("color:#a0c020", &child);
        let pixel = image.pixel(52, 64).unwrap();
        assert_eq!([pixel.red(), pixel.green(), pixel.blue()], [160, 192, 32]);
        assert_eq!(ink(&image, 51, 64), 0);
        assert_eq!(ink(&image, 70, 48), 255);
    }
}

#[test]
fn consecutive_drop_shadows_use_the_previous_result_as_input() {
    let image = render("width:8px;height:8px;background:black;filter:drop-shadow(20px 0 red) drop-shadow(0 20px blue)", "");
    for (x, y, rgb) in [(71, 49, [0, 0, 0]), (91, 49, [255, 0, 0]), (71, 69, [0, 0, 255]), (91, 69, [0, 0, 255])] {
        let pixel = image.pixel(x, y).unwrap();
        assert_eq!([pixel.red(), pixel.green(), pixel.blue()], rgb, "at {x},{y}");
    }
}

#[test]
fn blur_and_drop_shadow_composite_in_authored_order() {
    let paint = |filters| render(&format!("width:16px;background:black;filter:{filters}"), "");
    let shadow_first = paint("drop-shadow(16px 0 black) blur(4px)");
    let blur_first = paint("blur(4px) drop-shadow(16px 0 black)");
    assert!(ink(&shadow_first, 86, 82) > 248);
    assert!((178..=205).contains(&ink(&blur_first, 86, 82)));
}

#[test]
fn drop_shadow_accepts_one_color_and_two_or_three_lengths() {
    use obscura_render::style::supports_declaration;

    for value in ["red 2px 3px", "0 1em 4px currentColor", "calc(2px + 4px) 0", "0 0"] {
        assert!(supports_declaration("filter", &format!("drop-shadow({value})")), "{value}");
    }
    for value in ["2px", "2px 3px -1px", "1px 0 0 2px", "0 5%", "2px red 0",
        "inset 2px 0", "1 0", "red 2px 0 blue", "0 2px, 2px 0"] {
        assert!(!supports_declaration("filter", &format!("drop-shadow({value})")), "{value}");
    }
}

#[test]
fn unfiltered_round_background_follows_the_circle_at_all_four_corners() {
    let image = render("border-radius:50%;background:black", "");
    for (inside_x, outside_x) in [(83, 80), (136, 139)] {
        for (inside_y, outside_y) in [(61, 58), (114, 117)] {
            assert_eq!(ink(&image, inside_x, inside_y), 255);
            assert_eq!(ink(&image, outside_x, outside_y), 0);
        }
    }
}
