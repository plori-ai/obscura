use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;

#[test]
fn definitions_capture_lifecycle_callbacks_and_validate_construction() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/custom-definition.js")).unwrap();
    assert_eq!(result, serde_json::json!([["original"], "NotSupportedError", "probe-invalid", false, ""]));
}

#[test]
fn upgrade_uses_the_document_registry_and_shadow_including_tree_order() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/registry-upgrade.js")).unwrap();
    assert_eq!(result, serde_json::json!([true, true, true, true, ["first", "second", "first", "second"]]));
}

#[test]
fn connected_elements_in_documents_without_a_window_receive_adoption_reactions() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/detached-document-connections.js")).unwrap();
    assert_eq!(result, serde_json::json!([true, true, true, true, true,
        ["connect", "disconnect", "out", "connect", "disconnect", "back"]]));
}
