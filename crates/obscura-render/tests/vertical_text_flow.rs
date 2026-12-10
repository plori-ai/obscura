#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom, RenderResourceCache};

#[path = "support/font_config.rs"]
mod font_config;

#[test]
fn orthogonal_lines_use_the_logical_height_and_stack_across_the_block() {
    for mode in ["vertical-rl", "vertical-lr", "sideways-rl", "sideways-lr"] {
        let tree = parse_html(&format!("<style>body{{margin:0}}article{{font:18px/26px sans-serif;
          writing-mode:{mode};inline-size:144px;padding-inline-start:8px;border-inline-start:3px solid}}</style>
          <article id='text'>A<br>B</article>"));
        let id = tree.get_element_by_id("text").unwrap();
        let mut cache = RenderResourceCache::default();
        let prepared = prepare_dom(&tree,(320.,180.),None,&mut cache).unwrap();
        let rect = prepared.document_rect(id).unwrap();
        assert_eq!((rect.width, rect.height), (52.,155.), "{mode}");
    }
}

#[test]
fn mixed_physical_and_logical_sizes_use_the_final_inherited_axes() {
    let tree = parse_html("<section style='writing-mode:vertical-rl'><p id='child'
      style='margin:0;width:30px;inline-size:25px;padding-left:3px;padding-block-end:6px'></p></section>");
    let id = tree.get_element_by_id("child").unwrap();
    let mut cache = RenderResourceCache::default();
    let prepared = prepare_dom(&tree,(320.,180.),None,&mut cache).unwrap();
    let rect = prepared.document_rect(id).unwrap();
    assert_eq!((rect.width, rect.height), (36.,25.));
}

#[test]
fn vertical_lines_break_at_soft_hyphens_and_show_the_hyphen() {
    if font_config::rerun("vertical_lines_break_at_soft_hyphens_and_show_the_hyphen", &["hintfull.conf"]) { return; }
    for (mode, orientation, character, shown) in [("vertical-rl", "mixed", "auto", "&#x2010;"), ("vertical-lr", "mixed", "auto", "&#x2010;"),
        ("vertical-rl", "upright", "auto", "&#x2010;"), ("vertical-rl", "upright", "'+='", "+=")] {
        let html = |text: &str| format!("<style>body{{margin:0}}div{{font:16px/20px monospace;writing-mode:{mode};
            text-orientation:{orientation};hyphens:manual;hyphenate-character:{character};width:60px;height:9ch;color:black}}</style><div>{text}</div>");
        let columns = |text: &str| {
            let image = obscura_render::paint_dom(&parse_html(&html(text)), (100., 200.), None).unwrap();
            let mut extents = std::collections::BTreeMap::<usize, (usize, usize, usize)>::new();
            for (i, p) in image.pixels().iter().enumerate() {
                if p.red() < 128 && p.alpha() > 0 {
                    let entry = extents.entry(i % 100 / 20).or_insert((usize::MAX, 0, 0));
                    *entry = (entry.0.min(i / 100), entry.1.max(i / 100), entry.2 + 1);
                }
            }
            extents.into_values().collect::<Vec<_>>()
        };
        let soft = columns("hyphen&shy;ation");
        let explicit = columns(&format!("hyphen{shown}<br>ation"));
        assert_eq!(soft.len(), 2, "{mode} {orientation} {character}: {soft:?}");
        assert_eq!(soft, explicit, "{mode} {orientation} {character}");
    }
}

#[test]
fn soft_hyphens_without_a_break_stay_invisible_in_vertical_lines() {
    if font_config::rerun("soft_hyphens_without_a_break_stay_invisible_in_vertical_lines", &["hintfull.conf"]) { return; }
    for orientation in ["mixed", "upright"] {
        let columns = |text: &str, height: &str| {
            let html = format!("<style>body{{margin:0}}div{{font:16px/20px monospace;writing-mode:vertical-rl;
                text-orientation:{orientation};hyphens:manual;width:60px;height:{height};color:black}}</style><div>{text}</div>");
            let image = obscura_render::paint_dom(&parse_html(&html), (100., 400.), None).unwrap();
            let mut extents = std::collections::BTreeMap::<usize, (usize, usize, usize)>::new();
            for (i, p) in image.pixels().iter().enumerate() {
                if p.red() < 128 && p.alpha() > 0 {
                    let entry = extents.entry(i % 100 / 20).or_insert((usize::MAX, 0, 0));
                    *entry = (entry.0.min(i / 100), entry.1.max(i / 100), entry.2 + 1);
                }
            }
            extents.into_values().collect::<Vec<_>>()
        };
        assert_eq!(columns("hyphen&shy;ation", "300px"), columns("hyphenation", "300px"), "{orientation}");
        assert_eq!(columns("hy&shy;phen&shy;ation", "9ch"), columns("hyphen&#x2010;<br>ation", "9ch"), "{orientation}");
    }
}

#[test]
fn auto_block_size_of_orthogonal_text_stays_open_to_stretch_alignment() {
    // CSS Box Alignment 3 section 6.1: `stretch` sets an auto block size to fill the alignment
    // container. The line layout of vertical text gives the content size, not a specified size.
    for (mode, display, align, stretched) in [("vertical-lr", "grid", "align-self:stretch", true), ("vertical-rl", "grid", "", true),
        ("vertical-lr", "flex", "align-self:stretch", true), ("vertical-rl", "flex", "", true),
        ("vertical-lr", "grid", "align-self:start", false), ("vertical-rl", "flex", "align-self:start", false)] {
        let tree = parse_html(&format!("<style>body{{margin:0}}section{{display:{display};writing-mode:{mode};
          width:250px;height:250px;font:20px/1 monospace}}</style>
          <section><div id='item' style='{align}'>ab c</div></section>"));
        let mut cache = RenderResourceCache::default();
        let prepared = prepare_dom(&tree,(320.,320.),None,&mut cache).unwrap();
        let item = prepared.document_rect(tree.get_element_by_id("item").unwrap()).unwrap();
        if stretched { assert_eq!(item.width, 250., "{mode} {display} {align}"); }
        else { assert!(item.width > 0. && item.width < 100., "{mode} {display} {align}: {}", item.width); }
    }
}
