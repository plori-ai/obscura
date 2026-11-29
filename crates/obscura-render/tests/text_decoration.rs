#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{paint_dom, prepare_dom, RenderResourceCache};

fn render(markup: &str) -> tiny_skia::Pixmap {
    let tree = parse_html(&format!(
        "<style>body{{margin:8px;font:32px/48px sans-serif;color:green}}</style>{markup}"
    ));
    paint_dom(&tree, (320.0, 160.0), None).unwrap()
}

fn decorated(lines: &str) -> tiny_skia::Pixmap {
    render(&format!(
        "<span style='text-decoration:{lines}'>MMMM</span>"
    ))
}

fn changed_rows(baseline: &tiny_skia::Pixmap, actual: &tiny_skia::Pixmap) -> Vec<usize> {
    baseline
        .pixels()
        .chunks(320)
        .zip(actual.pixels().chunks(320))
        .enumerate()
        .filter_map(|(row, (before, after))| (before != after).then_some(row))
        .collect()
}

#[test]
fn all_three_text_decoration_lines_paint_in_distinct_vertical_bands() {
    let baseline = decorated("none");
    let overline = changed_rows(&baseline, &decorated("overline"));
    let strike = changed_rows(&baseline, &decorated("line-through"));
    let underline = changed_rows(&baseline, &decorated("underline"));
    assert!(!overline.is_empty(), "overline must paint");
    assert!(!strike.is_empty(), "line-through must paint");
    assert!(!underline.is_empty(), "underline must paint");
    assert!(overline.last().unwrap() < strike.first().unwrap());
    assert!(strike.last().unwrap() < underline.first().unwrap());
    let longhand = render("<span style='text-decoration-line:overline line-through'>MMMM</span>");
    assert_eq!(longhand.data(), decorated("overline line-through").data());
}

#[test]
fn combined_text_decoration_lines_preserve_each_individual_stroke() {
    let baseline = decorated("none");
    let individual = [
        decorated("underline"),
        decorated("overline"),
        decorated("line-through"),
    ];
    let combined = decorated("underline overline line-through");
    for (index, expected) in combined.pixels().iter().enumerate() {
        let painted = individual
            .iter()
            .find_map(|image| {
                (image.pixels()[index] != baseline.pixels()[index]).then_some(image.pixels()[index])
            })
            .unwrap_or(baseline.pixels()[index]);
        assert_eq!(*expected, painted, "pixel {index}");
    }
}

#[test]
fn text_decoration_propagates_through_inline_descendants_and_none_resets_own_lines() {
    let nested = render("<span style='text-decoration:line-through'><span style='text-decoration:none'>MMMM</span></span>");
    assert_eq!(nested.data(), decorated("line-through").data());
    let combined = render("<span style='text-decoration:overline'><span style='text-decoration:line-through'>MMMM</span></span>");
    assert_eq!(combined.data(), decorated("overline line-through").data());
    let reset = render(
        "<span style='text-decoration:overline line-through;text-decoration:none'>MMMM</span>",
    );
    assert_eq!(reset.data(), decorated("none").data());
}

#[test]
fn text_decoration_respects_transparency_and_wrapped_lines() {
    let transparent = render("<span style='color:transparent;text-decoration:underline overline line-through'>MMMM</span>");
    let empty = render("");
    assert_eq!(transparent.data(), empty.data());
    let plain = render("<div style='width:90px'>MMMM MMMM</div>");
    for lines in ["overline", "line-through"] {
        let wrapped = render(&format!(
            "<div style='width:90px;text-decoration:{lines}'>MMMM MMMM</div>"
        ));
        let rows = changed_rows(&plain, &wrapped);
        assert!(rows.iter().any(|row| *row < 56), "first line {lines}");
        assert!(rows.iter().any(|row| *row >= 56), "second line {lines}");
    }
}

#[test]
fn supports_accepts_the_implemented_text_decoration_lines() {
    let result = render("<span>MMMM</span><style>@supports (text-decoration-line: overline line-through) {span{text-decoration:overline line-through}}</style>");
    assert_eq!(result.data(), decorated("overline line-through").data());
}

#[test]
fn underline_offset_inherits_computed_lengths_and_thickness_stays_local() {
    let tree = parse_html("<section style='font-size:20px;text-underline-offset:.5em;text-decoration-thickness:25%'>
        <span id='child' style='font-size:10px'>x</span></section>");
    let prepared = prepare_dom(&tree, (100., 80.), None, &mut RenderResourceCache::default()).unwrap();
    let child = tree.get_element_by_id("child").unwrap();
    let style = prepared.computed_style(child).unwrap();
    assert_eq!(style.get("text-underline-offset").map(String::as_str), Some("10px"));
    assert_eq!(style.get("text-decoration-thickness").map(String::as_str), Some("auto"));
}

#[test]
fn authored_underline_distance_and_thickness_reach_descendant_glyphs() {
    let raster = |offset| {
        let tree = parse_html(&format!("<style>body{{margin:0;background:white}}p{{margin:0;font:20px/40px monospace;
            text-decoration-line:underline;text-decoration-thickness:4px;text-underline-offset:{offset}px}}</style>
            <p><span>MMMM</span></p>"));
        paint_dom(&tree, (90., 70.), None).unwrap()
    };
    let rows = |p: &tiny_skia::Pixmap| (0..p.height()).filter(|&y|
        (2..34).all(|x| p.pixel(x, y).unwrap().red() < 40)).collect::<Vec<_>>();
    let first = rows(&raster(8));
    let second = rows(&raster(16));
    assert_eq!(first.len(), 4);
    assert_eq!(second, first.iter().map(|y| y + 8).collect::<Vec<_>>());
}

#[test]
fn an_offscreen_line_can_paint_its_underline_inside_the_viewport() {
    let tree = parse_html("<style>body{margin:0;background:white}
        p{margin:0;padding-top:200px;font:16px/24px monospace;text-decoration:underline;
        text-decoration-thickness:4px;text-underline-offset:-190px}</style><p>MMMM</p>");
    let image = paint_dom(&tree, (80., 64.), None).unwrap();
    assert!((0..64).any(|y| (2..28).all(|x| image.pixel(x, y).unwrap().red() < 40)));
}

#[test]
fn animation_samples_decoration_lengths() {
    let tree = parse_html("<style>@keyframes stroke {
        from {text-underline-offset:-4px;text-decoration-thickness:2px}
        to {text-underline-offset:8px;text-decoration-thickness:6px}}
        div {animation:stroke 1s linear both}</style><div id='text'></div>");
    let node = tree.get_element_by_id("text").unwrap();
    let prepared = obscura_render::prepare_dom_at_animation_time(&tree, (80., 80.), None,
        &mut RenderResourceCache::default(), obscura_render::AnimationSampleTime { milliseconds: 500. }).unwrap();
    let style = prepared.computed_style(node).unwrap();
    assert_eq!(style.get("text-underline-offset").map(String::as_str), Some("2px"));
    assert_eq!(style.get("text-decoration-thickness").map(String::as_str), Some("4px"));
}

#[test]
fn emphasis_marks_inherit_shape_and_follow_the_requested_side() {
    let markup = |side| format!("<p style='margin:30px;text-emphasis:open circle red;text-emphasis-position:{side}'><span>AB</span></p>");
    let mark_rows = |pic: tiny_skia::Pixmap| pic.pixels().chunks(320).enumerate()
        .filter_map(|(row, pixels)| pixels.iter().any(|p| p.red() > p.green() && p.red() > p.blue()).then_some(row))
        .collect::<Vec<_>>();
    let above = mark_rows(render(&markup("over")));
    let below = mark_rows(render(&markup("under")));
    assert!(!above.is_empty() && !below.is_empty());
    assert!(above.last() < below.first());
}

#[test]
fn descendant_underline_preserves_the_ancestor_ink() {
    let pix = render("<p style='text-decoration:underline red 3px;text-underline-offset:8px'>
      <span style='text-decoration:underline blue 2px;text-underline-offset:2px'>MMMM</span></p>");
    assert!(pix.pixels().iter().any(|p| p.red() == 255 && p.blue() == 0));
    assert!(pix.pixels().iter().any(|p| p.red() == 0 && p.blue() == 255));
}

#[test]
fn skip_ink_interrupts_the_stroke_at_descenders() {
    let draw = |skip| render(&format!("<p style='text-decoration:underline red 2px;text-underline-offset:2px;text-decoration-skip-ink:{skip}'>gypq</p>"));
    let red = |pic: tiny_skia::Pixmap| pic.pixels().iter().filter(|p| p.red() == 255 && p.green() == 0).count();
    let uninterrupted = red(draw("none"));
    let with_gaps = red(draw("auto"));
    assert!(with_gaps > 0 && with_gaps < uninterrupted);
}

#[test]
fn shorthand_and_longhand_paint_the_same_authored_stroke() {
    let draw = |decoration| render(&format!(
        "<span style='color:black;text-decoration-skip-ink:none;{decoration}'>XXXX</span>"
    ));
    let short = draw("text-decoration:red underline 12px");
    let long = draw("text-decoration:underline red;text-decoration-thickness:12px");
    assert!(short.data() == long.data(), "the shorthand and longhand strokes differ");
    let rows = |image: &tiny_skia::Pixmap| image.pixels().chunks(image.width() as usize).enumerate()
        .filter_map(|(y, row)| row.iter().any(|p| p.red() == 255 && p.green() == 0 && p.blue() == 0).then_some(y))
        .collect::<Vec<_>>();
    let automatic = rows(&short);
    let explicit = rows(&draw("text-decoration:red underline 12px;text-underline-offset:0"));
    assert!((11..=12).contains(&automatic.len()), "{} solid red rows", automatic.len());
    assert_eq!(automatic.first(), explicit.first().map(|y| y + 6).as_ref());
}

#[test]
fn ancestor_strokes_reach_text_in_descendant_formatting_contexts() {
    for (outer, inner, end) in [
        ("<main", "><section><p", ">Box</p></section></main>"),
        ("<aside", "><table><tr><td", ">Box</td></tr></table></aside>"),
        ("<section", "><span style='display:contents'><div", ">Box</div></span></section>"),
    ] {
        for lines in ["underline", "overline line-through"] {
            let style = format!(" style='text-decoration:{lines} solid red 3px'");
            let propagated = render(&format!("{outer}{style}{inner}{end}"));
            let local = render(&format!("{outer}{inner}{style}{end}"));
            assert!(local.pixels().iter().any(|p| p.red() == 255 && p.green() == 0));
            assert!(propagated.data() == local.data(), "{outer} {lines}");
        }
    }
    let atomic = "<main style='text-decoration:underline red'><span style='display:inline-block'>Box</span></main>";
    assert!(!render(atomic).pixels().iter().any(|p| p.red() == 255 && p.green() == 0));
}

#[test]
fn string_emphasis_marks_shape_the_first_grapheme() {
    for mode in ["horizontal-tb", "vertical-rl"] {
        let image = |mark| render(&format!("<p style='margin:24px;writing-mode:{mode};text-emphasis-color:red;text-emphasis-style:&quot;{mark}&quot;'>Ab</p>"));
        let plain = image("a");
        let combined = image("áx");
        assert!(combined.data() != plain.data(), "{mode} combining accent");
        assert!(combined.data() == image("áq").data(), "{mode} trailing grapheme");
    }
}

#[test]
fn vertical_text_casts_each_shadow_in_physical_coordinates() {
    for (mode, orientation) in [("vertical-rl", "upright"), ("sideways-lr", "sideways")] {
        let markup = format!("<p style='margin:28px;width:60px;height:90px;writing-mode:{mode};text-orientation:{orientation};text-shadow:15px 0 red,-15px 0 3px blue'>QQ</p>");
        let image = render(&markup);
        let mut red = Vec::new();
        let mut blue = Vec::new();
        let mut rows = Vec::new();
        for (i, p) in image.pixels().iter().enumerate() {
            let x = i % image.width() as usize;
            if p.red() > p.green() && p.red() > p.blue() {
                red.push(x);
                rows.push(i / image.width() as usize);
            }
            if p.blue() > p.green() && p.blue() > p.red() { blue.push(x); }
        }
        assert!(!red.is_empty() && !blue.is_empty(), "{mode} shadow list");
        assert!(rows.iter().max().unwrap() - rows.iter().min().unwrap() > red.iter().max().unwrap() - red.iter().min().unwrap(), "{mode} shadows follow the vertical run");
        assert!(red.iter().sum::<usize>() * blue.len() > blue.iter().sum::<usize>() * red.len(), "{mode} shadow offsets");
    }
}
