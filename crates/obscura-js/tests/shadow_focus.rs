use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

#[test]
fn focus_is_projected_into_each_shadow_tree() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/shadow-focus.js")).unwrap();
    assert_eq!(result, json!([true, true, true, true, true, true, true]));
}
