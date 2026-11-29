#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom, RenderResourceCache};
use std::collections::HashMap;

#[test]
fn programmatic_scrolling_uses_reachable_snap_areas_and_their_logical_alignment() {
    for (axis, layout, requested) in [
        ("y", "height:60px;width:70px", (0., 113.)),
        ("block", "height:60px;width:70px", (0., 113.)),
        ("inline", "writing-mode:vertical-lr;height:60px;width:70px", (0., 113.)),
    ] {
        let tree = parse_html(&format!("<style>body{{margin:0}}main{{{layout};position:relative;
            overflow:scroll;scroll-snap-type:{axis} mandatory}}section{{position:absolute;top:141px;
            width:20px;height:24px;scroll-snap-align:center;scroll-margin-bottom:8px}}
            footer{{position:absolute;top:310px;height:4px;width:4px}}</style>
            <main id=port><section></section><footer></footer></main>"));
        let port = tree.get_element_by_id("port").unwrap();
        let prepared = prepare_dom(&tree, (330., 240.), None, &mut RenderResourceCache::default()).unwrap();
        let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &HashMap::from([(port, requested)]));
        let metrics = prepared.element_scroll_metrics(port, &scroll).unwrap();
        assert_eq!(metrics.offset, (0., 127.), "{axis}");
    }
}

#[test]
fn scroll_snap_keywords_serialize_the_defaults_and_reject_extra_components() {
    use obscura_render::style::specified_value;
    for (name, value, css) in [
        ("scroll-snap-type", "InLiNe proximity", Some("inline")),
        ("scroll-snap-type", "both mandatory", Some("both mandatory")),
        ("scroll-snap-type", "none proximity", None),
        ("scroll-snap-align", "end end", Some("end")),
        ("scroll-snap-align", "none center", Some("none center")),
        ("scroll-snap-align", "start end none", None),
        ("scroll-snap-stop", "ALWAYS", Some("always")),
        ("scroll-snap-stop", "end", None),
    ] {
        assert_eq!(specified_value(name,value).as_deref(), css, "{name}: {value}");
    }
}

#[test]
fn scroll_padding_insets_the_snapport_after_resolving_percentages_and_logical_edges() {
    let tree = parse_html("<style>main{position:relative;overflow:scroll;width:100px;height:80px;
        scroll-snap-type:y mandatory;scroll-padding:10% auto 0;scroll-padding-block-start:25%}
        section{position:absolute;top:138px;width:15px;height:20px;scroll-snap-align:start;
        scroll-margin-block-start:1em;font-size:11px}footer{position:absolute;top:380px;height:2px}</style>
        <main id=port><section id=area></section><footer></footer></main>");
    let port = tree.get_element_by_id("port").unwrap();
    let area = tree.get_element_by_id("area").unwrap();
    let prepared = prepare_dom(&tree, (280., 240.), None, &mut RenderResourceCache::default()).unwrap();
    let scroll = prepared.resolve_scroll_state(&tree, (0., 0.), &HashMap::from([(port, (0., 120.))]));
    assert_eq!(prepared.element_scroll_metrics(port, &scroll).unwrap().offset, (0., 107.));
    assert_eq!(prepared.computed_style(port).unwrap()["scroll-padding-top"], "25%");
    assert_eq!(prepared.computed_style(area).unwrap()["scroll-margin-top"], "11px");
}

#[test]
fn scroll_spacing_shorthands_validate_all_components_before_expanding() {
    use obscura_render::style::specified_value;
    for (name, value, css) in [
        ("scroll-padding", "5% auto 5% auto", Some("5% auto")),
        ("scroll-padding-inline", "0 3em", Some("0px 3em")),
        ("scroll-padding-block", "3px -1%", None),
        ("scroll-margin-inline-end", "-12px", Some("-12px")),
        ("scroll-margin", "auto", None),
        ("scroll-margin-bottom", "3%", None),
        ("scroll-margin-block", "2px 3px 4px", None),
        ("scroll-padding-left", "7", None),
    ] {
        assert_eq!(specified_value(name, value).as_deref(), css, "{name}: {value}");
    }
}
