use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

#[test]
fn customized_builtins_keep_their_definition_through_creation_and_cloning() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/");
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/customized-button.js")).unwrap();
    assert_eq!(result, json!(["button", true, true, true, true, null, "<button is=\"choice-button\"></button>", false, 4]));
}
