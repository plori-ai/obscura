use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;

#[test]
fn events_cross_slots_and_expose_the_host_to_outside_listeners() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/shadow-event-path.js")).unwrap();
    assert_eq!(result, serde_json::json!([true, [true, true, true], true, true, true, true, 0, true]));
}
