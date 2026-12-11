use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

#[test]
fn parsed_shadow_roots_can_be_cloned_and_claimed_once() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/declarative-shadow.js")).unwrap();
    assert_eq!(result, json!([true, "inside", true, true, true, true, 0, "outside",
        "NotSupportedError", "NotSupportedError"]));
}
