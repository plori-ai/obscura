use obscura_dom::parse_html;
use obscura_js::runtime::ObscuraJsRuntime;

#[test]
fn xml_document_retains_namespaces_entity_text_and_cdata() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/xml-document-roundtrip.js")).unwrap();
    assert_eq!(result, serde_json::json!([true, "a", "urn:q", "q", "&", "ok", 4,
        "<!DOCTYPE a><a xmlns:q=\"urn:q\"><q:b q:value=\"&amp;\">ok<![CDATA[<b>]]></q:b></a>"]));
}

#[test]
fn xml_serialization_retains_external_identifiers_and_attribute_prefixes() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(parse_html("<body></body>"));
    runtime.run_page_init();
    let source = r#"<!DOCTYPE log PUBLIC "logger" "log.dtd"><log xmlns:p="urn:log" p:id="1"/>"#;
    let result = runtime.evaluate(&format!(r#"(() => {{
        const doc = new DOMParser().parseFromString({source:?}, "application/xml");
        const attr = doc.documentElement.getAttributeNodeNS("urn:log", "id");
        return [doc.doctype.publicId, doc.doctype.systemId, doc.documentElement.namespaceURI,
                attr.prefix, new XMLSerializer().serializeToString(doc)];
    }})()"#)).unwrap();
    assert_eq!(result, serde_json::json!(["logger", "log.dtd", null, "p", source]));
}
