use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

#[tokio::test]
async fn moving_a_frame_preserves_its_document_and_updates_live_boundaries() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/move-before.js")).unwrap();
    assert_eq!(result, json!([true, true, true, true, true, true]));
}
