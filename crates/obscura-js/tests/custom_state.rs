use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

#[test]
fn custom_states_are_live_dom_strings_shared_with_matching() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/custom-state.js")).unwrap();
    assert_eq!(result, json!([true, "[object CustomStateSet]", "12", "busy", true, 1, true]));
    runtime.with_dom(|tree| {
        let card = tree.get_element_by_id("card").unwrap();
        assert!(tree.has_custom_state(card, "busy"));
        assert!(!tree.has_custom_state(card, "12"));
    }).unwrap();
}

#[test]
fn adopted_custom_states_update_selectors_in_the_receiving_document() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/adopted-state-matching.js")).unwrap();
    assert_eq!(result, json!([true, true, true, true, true]));
}
