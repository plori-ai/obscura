#[test]
fn calculated_font_widths_clamp_when_computed_and_keep_positive_precision() {
    for property in ["font-width", "font-stretch"] {
        for (value, expected) in [("calc(15% - 90%)", "0%"), ("calc(-28%)", "0%"), ("calc(200.5%)", "200.5%")] {
            let tree = obscura_dom::parse_html(&format!("<!doctype html><p id='probe' style='{property}:{value}'>ink</p>"));
            let page = obscura_render::prepare_dom(&tree, (200., 80.), None, &mut obscura_render::RenderResourceCache::default()).unwrap();
            let css = page.computed_style(tree.get_element_by_id("probe").unwrap()).unwrap();
            assert_eq!(css["font-stretch"], expected, "{property} {value}");
        }
    }
}
