use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;

#[test]
fn imported_subtrees_belong_to_the_receiving_arena() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/cross-document-import.js")).unwrap();
    assert_eq!(result, serde_json::json!([true, true, true, true, "child", true, true, true, true, true]));
}

#[test]
fn detached_adoption_and_ranges_compare_document_scoped_nodes() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/adopt-detached-node.js")).unwrap();
    assert_eq!(result, serde_json::json!([true, true, true, true, true, true, true, true, true, true]));
}

#[test]
fn adopted_subtrees_preserve_references_and_listeners_across_realms() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/cross-document-adoption.js")).unwrap();
    assert_eq!(result, serde_json::json!(vec![true; 16]));
}

#[test]
fn adoption_preserves_live_dom_views_and_rejects_cycles() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/adopted-live-references.js")).unwrap();
    assert_eq!(result, serde_json::json!(vec![true; 8]));
}

#[test]
fn cdata_is_text_when_surrounding_a_range() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/surround-cdata.js")).unwrap();
    assert_eq!(result, serde_json::json!(["cdef", 4, true]));
}

#[test]
fn adopted_form_state_follows_the_control_on_return() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/adopted-controls.js")).unwrap();
    assert_eq!(result, serde_json::json!(["before", "", "after", "", true]));
}
