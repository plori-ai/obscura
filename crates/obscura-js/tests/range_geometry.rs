#[cfg(feature = "render")]
#[path = "../../obscura-render/tests/support/font_config.rs"]
mod font_config;

#[cfg(feature = "render")]
#[test]
fn ranges_measure_wrapped_lines_ligatures_and_rtl_carets() {
    if font_config::rerun("ranges_measure_wrapped_lines_ligatures_and_rtl_carets", &["hintfull.conf"]) { return; }
    let mut runtime = obscura_js::runtime::ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html(include_str!("fixtures/range-geometry.html")));
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/range-geometry.js")).unwrap();
    assert_eq!(result, serde_json::json!([true, true, true, true]));
}
