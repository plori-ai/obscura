use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;

#[test]
fn tag_collections_are_live_and_match_qualified_names() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<!doctype html><body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/tag-collection.js")).unwrap();
    assert_eq!(result, serde_json::json!([0, 1, true, true, 0, null, null]));
}
