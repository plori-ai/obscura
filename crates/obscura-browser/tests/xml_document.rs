use std::sync::Arc;

use obscura_browser::{BrowserContext, Page};
use serde_json::json;

fn page() -> Page {
    let context = BrowserContext::with_storage_and_network("xml".into(), None, false, None, None, true);
    Page::new("xml".into(), Arc::new(context))
}

#[cfg(feature = "render")]
#[tokio::test(flavor = "current_thread")]
async fn xhtml_navigation_preserves_stylesheet_cdata_and_document_structure() {
    let mut page = page();
    page.navigate("data:application/xhtml+xml,<html xmlns='http://www.w3.org/1999/xhtml'><style><![CDATA[div { width: 40px; background: green }]]></style><div/></html>").await.unwrap();
    assert_eq!(page.evaluate(r#"(() => {
        const root = document.documentElement, style = root.firstElementChild, box = root.lastElementChild;
        return [document instanceof XMLDocument, document.contentType, root.tagName,
            document.head, document.body, style.firstChild.nodeType, getComputedStyle(box).width];
    })()"#), json!([true, "application/xhtml+xml", "html", null, null, 4, "40px"]));
}

#[tokio::test(flavor = "current_thread")]
async fn xml_parser_preserves_namespaces_entities_and_node_types_on_round_trip() {
    let mut page = page();
    page.navigate("data:text/html,ok").await.unwrap();
    let result = page.evaluate(r#"(() => {
        const p = new DOMParser(), s = new XMLSerializer();
        const dt = '<!DOCTYPE Root PUBLIC "-//W3C//DTD XHTML 1.0 Strict//EN" "local.dtd">';
        const content = '<?pi before?><Root xmlns:p="urn:sample"><p:Child A="1"><![CDATA[<>]]></p:Child><!--ok-->&nbsp;</Root>';
        const doc = p.parseFromString(dt + content, 'application/xml');
        const root = doc.documentElement, child = root.firstElementChild;
        return [doc instanceof XMLDocument, root.tagName, child.namespaceURI, child.tagName,
            child.getAttribute('A'), child.firstChild?.nodeType, child.firstChild?.data,
            doc.firstChild?.nextSibling?.nodeType, doc.doctype?.systemId, root.lastChild?.data,
            s.serializeToString(doc) === dt + content.replace('&nbsp;', '\u00a0'),
            s.serializeToString(root.cloneNode(true)) === content.slice(13).replace('&nbsp;', '\u00a0')];
    })()"#);
    assert_eq!(result, json!([true, "Root", "urn:sample", "p:Child", "1", 4, "<>", 7,
        "local.dtd", "\u{a0}", true, true]));
}

#[tokio::test(flavor = "current_thread")]
async fn xml_navigation_decodes_the_xml_declaration_before_parsing() {
    let mut page = page();
    page.navigate("data:application/example+xml,%3C%3Fxml%20version='1.0'%20encoding='windows-1252'%3F%3E%3CRoot%3E%80%3C/Root%3E").await.unwrap();
    assert_eq!(page.evaluate("[document.contentType, document.characterSet, document.documentElement.textContent]"),
        json!(["application/example+xml", "windows-1252", "€"]));
}
