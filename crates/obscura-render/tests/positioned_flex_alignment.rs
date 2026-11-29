use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

#[test]
fn static_flex_alignment_uses_logical_sides_for_baselines_and_flex_sides_for_wrapping() {
    for direction in ["ltr", "rtl"] {
        for flow in ["row", "column"] {
            for wrap in ["wrap", "wrap-reverse"] {
                for keyword in ["start", "end", "baseline", "last baseline", "flex-start", "flex-end"] {
                    let html = format!("<style>body{{margin:0}}main{{display:flex;position:relative;direction:{direction};\
                        flex-flow:{flow} {wrap};width:52px;height:31px}}i{{position:absolute;align-self:{keyword};\
                        width:13px;height:9px}}</style><main><i id='subject'></i></main>");
                    let tree = parse_html(&html);
                    let layout = layout_dom(&tree, (397., 223.));
                    let rect = layout.rects[&tree.get_element_by_id("subject").unwrap()];
                    let use_end = matches!(keyword, "end" | "last baseline" | "flex-end")
                        ^ (flow == "column" && direction == "rtl")
                        ^ (keyword.starts_with("flex-") && wrap == "wrap-reverse");
                    let (actual, free) = if flow == "row" { (rect.y, 22.) } else { (rect.x, 39.) };
                    assert_eq!(actual, if use_end { free } else { 0. }, "{flow} {wrap} {direction} {keyword}");
                }
            }
        }
    }
}
