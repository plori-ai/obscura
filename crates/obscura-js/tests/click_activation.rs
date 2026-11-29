use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;

#[test]
fn activation_follows_the_event_path_and_restores_canceled_checkedness() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/click-activation.js")).unwrap();
    assert_eq!(result, serde_json::json!([true, false, true, "change", false]));
}
