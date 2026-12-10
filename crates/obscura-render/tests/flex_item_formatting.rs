use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

#[test]
fn percentage_height_uses_the_flexed_content_box() {
    for bridge in ["display:grid", "display:flex"] {
        for state in ["height:100%", "height:282px", "position:absolute;inset:0"] {
            let html = format!("<!doctype html><style>html,body{{margin:0;width:300px;height:340px}}\
                main{{display:flex;flex-direction:column;width:280px;height:320px}}\
                section{{{bridge};flex:1;min-height:0}}\
                article{{display:flex;flex:1;flex-direction:column;min-height:0}}\
                header{{flex:0 0 38px}}aside{{flex:1;min-height:0;position:relative}}\
                div{{{state};display:flex;flex-direction:column;justify-content:center;align-items:center}}\
                i{{display:block;width:120px;height:50px}}</style>\
                <main><section><article><header></header><aside><div><i id=marker></i></div></aside></article></section></main>");
            let tree = parse_html(&html);
            let layout = layout_dom(&tree, (300., 340.));
            let marker = layout.rects[&tree.get_element_by_id("marker").unwrap()];
            assert_eq!((marker.y, marker.height), (154., 50.), "{bridge}, {state}");
        }
    }
}

#[test]
fn indefinite_flex_items_keep_content_sized_percentage_descendants() {
    let tree = parse_html("<!doctype html><style>body{margin:0}main{display:flex;flex-direction:column;min-height:100px}\
        aside{flex:1 1 auto}div{height:100%}i{display:block;height:20px}</style>\
        <main><aside id=item><div id=child><i></i></div></aside></main>");
    let layout = layout_dom(&tree, (300., 340.));
    assert_eq!(layout.rects[&tree.get_element_by_id("item").unwrap()].height, 100.);
    assert_eq!(layout.rects[&tree.get_element_by_id("child").unwrap()].height, 20.);
}

#[test]
fn direct_text_forms_an_anonymous_column_flex_item() {
    for first in ["09:00", "<span>09:00</span>", "09<!-- split -->:00", "09<span hidden></span>:00"] {
        let html = format!("<!doctype html><style>body{{margin:0}}main{{width:138.66px;height:44px;display:flex;\
            flex-direction:column;justify-content:center;align-items:center;gap:3px;font:12px/15px Arial}}\
            small{{font:8px/11px Arial}}</style><main>\n  {first}<small id=last>10:00</small>\n  </main>");
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (200., 70.));
        let last = layout.rects[&tree.get_element_by_id("last").unwrap()];
        assert_eq!((last.y, last.height), (25.5, 11.), "{first}");
    }
}

#[test]
fn flex_order_repositions_boxes_without_merging_the_text_runs_they_separate() {
    let tree = parse_html("<!doctype html><style>body{margin:0}main{display:flex;flex-direction:column;\
        font:10px/10px Arial}i{order:1;height:10px}</style>\
        <main id=list>one<i id=item></i>two</main>");
    let layout = layout_dom(&tree, (300., 340.));
    assert_eq!(layout.rects[&tree.get_element_by_id("list").unwrap()].height, 30.);
    assert_eq!(layout.rects[&tree.get_element_by_id("item").unwrap()].y, 20.);
}

#[test]
fn boxless_generated_text_joins_anonymous_flex_runs() {
    for (markup, expected_y) in [
        ("<main id=list class=host>n<i id=item></i>t</main>", 10.),
        ("<main id=list>o<span class=contents>n</span>e<i id=item></i>t</main>", 10.),
        ("<main id=list>o<span class=contents><b></b>n</span>e<i id=item></i>t</main>", 30.),
        ("<main id=list class=host><i id=item></i></main>", 10.),
        ("<main id=list class=host><span class=empty></span><i id=item></i></main>", 10.),
    ] {
        let html = format!(r#"<!doctype html><style>
            body {{ margin: 0 }}
            main {{ display: flex; flex-direction: column; font: 10px/10px Arial }}
            i, b {{ display: block; height: 10px }}
            .contents, .empty {{ display: contents }}
            .host::before, .contents::before {{ display: contents; content: 'a' }}
            .host::after, .contents::after {{ display: contents; content: 'b' }}
            .empty::before {{ display: contents; content: '' }}
            </style>{markup}"#);
        let tree = parse_html(&html);
        let layout = layout_dom(&tree, (300., 340.));
        assert_eq!(layout.rects[&tree.get_element_by_id("item").unwrap()].y, expected_y, "{markup}");
    }
}
