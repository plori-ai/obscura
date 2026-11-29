use obscura_js::runtime::ObscuraJsRuntime;

#[test]
fn live_boundaries_follow_character_data_and_tree_edits() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html><body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(include_str!("fixtures/live-range.js")).unwrap();
    assert_eq!(result, true);
}

#[test]
fn static_range_validates_its_dictionary_and_allows_processing_instructions() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        const pi = document.createProcessingInstruction("example", "value");
        const init = {startContainer:pi, startOffset:0, endContainer:pi, endOffset:5};
        const errors = [ {...init, endOffset:undefined}, {...init, startContainer:document.createAttribute("a")} ]
            .map(value => { try { new StaticRange(value); } catch (e) { return e.name; } });
        try { new Range().intersectsNode(1); } catch (e) { errors.push(e.name); }
        return [new StaticRange(init).endContainer === pi, ...errors];
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([true, "TypeError", "InvalidNodeTypeError", "TypeError"]));
}

#[test]
fn traversal_filters_convert_results_and_follow_removal_during_filtering() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<body><i></i><b></b><u></u></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        const root = document.body;
        const [first, middle, last] = root.children;
        const iterator = document.createNodeIterator(root, 1, node => {
            if (node === middle) node.remove();
            return true;
        });
        const walked = [iterator.nextNode() === root, iterator.nextNode() === first,
            iterator.nextNode() === middle, iterator.referenceNode === first, iterator.nextNode() === last];
        const walker = document.createTreeWalker(root, 1, () => walker.firstChild());
        try { walker.firstChild(); } catch (e) { walked.push(e.name); }
        return walked;
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([true, true, true, true, true, "InvalidStateError"]));
}

#[test]
fn text_and_comment_constructors_allocate_distinct_detached_nodes() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html><body>page</body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        return [Text, Comment].map(C => {
            const a = new C(4), b = new C(null);
            document.body.appendChild(a);
            return [new C().data, a.data, b.data, a === document.body.lastChild,
                a.parentNode === document.body, b.parentNode === null];
        });
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([["", "4", "null", true, true, true],
        ["", "4", "null", true, true, true]]));
}

#[test]
fn each_attribute_is_a_separate_range_root() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        const a = document.createAttribute("a"), b = document.createAttribute("b");
        const range = document.createRange();
        range.selectNodeContents(a);
        const seen = [range.intersectsNode(a), range.intersectsNode(b), range.intersectsNode(document)];
        try { range.comparePoint(b, 0); } catch (e) { seen.push(e.name); }
        range.setEnd(b, 0);
        seen.push(range.startContainer === b, range.commonAncestorContainer === b);
        return seen;
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([true, false, false, "WrongDocumentError", true, true]));
}
