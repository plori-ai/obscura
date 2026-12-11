use obscura_js::runtime::ObscuraJsRuntime;

#[test]
fn xml_element_names_preserve_case_namespace_and_prefix() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html><body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        const ns = "urn:example";
        const doc = document.implementation.createDocument(ns, "7:Ω:item");
        const root = doc.documentElement;
        const element = doc.createElement("Mixed:Case");
        const xhtml = document.implementation.createDocument("http://www.w3.org/1999/xhtml", "html");
        const child = xhtml.createElement("MiXeD");
        return [root.namespaceURI, root.prefix, root.localName, element.namespaceURI,
            element.prefix, element.localName, child.namespaceURI, child.tagName,
            document.createElement("ÜBER").localName];
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!(["urn:example", "7", "Ω:item", null, null, "Mixed:Case",
        "http://www.w3.org/1999/xhtml", "MiXeD", "Über"]));
}

#[test]
fn shadow_host_eligibility_depends_on_namespace() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        return [null, "urn:widgets", "http://www.w3.org/1999/xhtml"].map(ns => {
            const host = document.createElementNS(ns, "x-widget");
            try { return host.attachShadow({mode:"closed"}).host === host; }
            catch (error) { return error.name; }
        });
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!(["NotSupportedError", "NotSupportedError", true]));
}

#[test]
fn element_internals_keeps_aria_defaults_separate_from_host_attributes() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html><body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        customElements.define("x-label", class extends HTMLElement {});
        const host = document.createElement("x-label");
        const internals = host.attachInternals();
        const initial = internals.ariaLabel;
        internals.ariaLabel = 47;
        const elements = [document.body];
        internals.ariaControlsElements = elements;
        elements.length = 0;
        return [initial, internals.ariaLabel, host.getAttribute("aria-label"),
            Object.isFrozen(internals.ariaControlsElements), internals.ariaControlsElements[0] === document.body];
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([null, "47", null, true, true]));
}

#[test]
fn outer_and_adjacent_markup_use_the_insertion_context() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<body><table><tbody><tr><td></td></tr></tbody></table></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        const cell = document.querySelector("td");
        const row = cell.parentNode;
        cell.outerHTML = "<td>A</td><td>B</td>";
        row.lastChild.insertAdjacentHTML("beforebegin", "<td>C</td>");
        const el = document.createElement("p");
        el.innerHTML = undefined;
        const errors = [];
        for (const target of [el, document.documentElement]) {
            try { target.insertAdjacentHTML("afterend", "x"); } catch (e) { errors.push(e.name); }
        }
        try { el.insertAdjacentText("side", "x"); } catch (e) { errors.push(e.name); }
        return [row.textContent, el.textContent, ...errors];
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!(["ACB", "undefined", "NoModificationAllowedError",
        "NoModificationAllowedError", "SyntaxError"]));
}

#[test]
fn custom_element_names_use_the_element_name_grammar_and_html_namespace() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html><body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        const name = "x-component:detail+view";
        const existing = document.body.appendChild(document.createElement(name));
        const foreign = document.body.appendChild(document.createElementNS("urn:foreign", name));
        class Component extends HTMLElement {}
        customElements.define(name, Component);
        let error;
        try { customElements.define("x-bad/name", class extends HTMLElement {}); }
        catch (e) { error = e.name; }
        return [existing instanceof Component, document.createElement(name) instanceof Component,
            foreign instanceof Component, error];
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([true, true, false, "SyntaxError"]));
}

#[test]
fn equal_elements_compare_expanded_names_across_document_types() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        const html = document.createElement("div");
        const xml = document.implementation.createDocument(html.namespaceURI, "div").documentElement;
        html.setAttributeNS("urn:a", "a:key", "v");
        xml.setAttributeNS("urn:a", "b:key", "v");
        const other = document.createElementNS("urn:b", "div");
        const type = system => document.implementation.createDocumentType("root", "", system);
        return [html.isEqualNode(xml), xml.isEqualNode(other), type("a").isEqualNode(type("b"))];
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([true, false, false]));
}

#[test]
fn document_constructors_select_the_interface_and_allocate_a_distinct_root() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html><body>page</body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        const detached = new Document(), impl = document.implementation;
        const root = detached.appendChild(detached.createElement("root"));
        const explicit = impl.createDocument(null, undefined);
        return [root === detached.documentElement, document.body.textContent, document.constructor.name,
            impl.createHTMLDocument().constructor === HTMLDocument, explicit.documentElement.localName];
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([true, "page", "HTMLDocument", true, "undefined"]));
}
