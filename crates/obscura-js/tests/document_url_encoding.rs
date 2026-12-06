use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

#[test]
fn anchor_encoding_preserves_percent_escapes_and_scheme_rules() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.set_url("https://example.org/path");
    runtime.set_encoding("Big5");
    runtime.run_page_init();
    let parts = runtime.evaluate(r#"(() => {
        const a = document.createElement('a');
        a.href = 'next?q=一%26%2F#一';
        const relative = [a.search, a.hash];
        a.href = 'ws://example.org/?一';
        return [...relative, a.search, new URL('?一', document.URL).search];
    })()"#).unwrap();
    assert_eq!(parts, json!(["?q=%A4@%26%2F", "#%E4%B8%80", "?%E4%B8%80", "?%E4%B8%80"]));
}
