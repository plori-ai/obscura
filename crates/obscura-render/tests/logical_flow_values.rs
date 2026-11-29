#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom, RenderResourceCache};

#[test]
fn logical_box_values_use_the_final_writing_mode_and_direction() {
    let tree = parse_html("<style>main{writing-mode:vertical-rl;direction:rtl}
        p{width:25px;height:40px;margin:1px 2px 3px 4px;padding:5px 6px 7px 8px;
          inset:9px 10px 11px 12px}</style><main><p id=box></p></main>");
    let prepared = prepare_dom(&tree, (200., 120.), None, &mut RenderResourceCache::default()).unwrap();
    let box_id = tree.get_element_by_id("box").unwrap();
    let style = prepared.computed_style(box_id).unwrap();
    for (name, expected) in [("inline-size", "40px"), ("block-size", "25px"),
        ("margin-inline", "3px 1px"), ("padding-block", "6px 8px")] {
        assert_eq!(style.get(name).map(String::as_str), Some(expected), "{name}");
    }
}

#[test]
fn a_logical_corner_follows_inherited_flow_without_resetting_the_other_corners() {
    let tree = parse_html("<style>main{writing-mode:vertical-rl;direction:rtl}section{width:60px;height:50px;
        border-radius:3px; border-start-start-radius:12px 8px; border-top-left-radius:5px}</style>
        <main><section id=box></section></main>");
    let prepared = prepare_dom(&tree, (200., 120.), None, &mut RenderResourceCache::default()).unwrap();
    let style = prepared.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
    for (name, expected) in [("border-start-start-radius", "12px 8px"), ("border-bottom-right-radius", "12px 8px"),
        ("border-end-end-radius", "5px"), ("border-top-right-radius", "3px")] {
        assert_eq!(style.get(name).map(String::as_str), Some(expected), "{name}");
    }
}

#[test]
fn logical_size_limits_keep_percentage_terms_after_layout() {
    for mode in ["horizontal-tb", "vertical-rl"] {
        let tree = parse_html(&format!("<style>main{{width:200px;height:160px;writing-mode:{mode}}}
            section{{font-size:20px;min-inline-size:calc(20% + .5em);max-block-size:calc(40% + 2px);
                min-block-size:calc(-20%);max-inline-size:calc(0% - 10px)}}
            </style><main><section id=box></section></main>"));
        let prepared = prepare_dom(&tree, (360., 240.), None, &mut RenderResourceCache::default()).unwrap();
        let style = prepared.computed_style(tree.get_element_by_id("box").unwrap()).unwrap();
        assert_eq!(style["min-inline-size"], "calc(20% + 10px)", "{mode}");
        assert_eq!(style["max-block-size"], "calc(40% + 2px)", "{mode}");
        assert_eq!(style["min-block-size"], "0%", "{mode}");
        assert_eq!(style["max-inline-size"], "calc(0% - 10px)", "{mode}");
    }
}

#[test]
fn generated_boxes_map_logical_dimensions_in_their_computed_writing_mode() {
    let tree = parse_html("<style>main{direction:rtl;writing-mode:vertical-lr}main::before,main::after{
        content:'x';display:block;inline-size:17px;block-size:31px;margin-inline-start:9px}
        main::after{writing-mode:horizontal-tb}</style><main id=host></main>");
    let host = tree.get_element_by_id("host").unwrap();
    let prepared = prepare_dom(&tree, (300., 180.), None, &mut RenderResourceCache::default()).unwrap();
    for (before, width, height, margin) in [(true, "31px", "17px", "margin-bottom"),
        (false, "17px", "31px", "margin-right")] {
        let style = prepared.computed_pseudo_style(host, before).unwrap();
        assert_eq!(style["width"], width);
        assert_eq!(style["height"], height);
        assert_eq!(style[margin], "9px");
    }
}
