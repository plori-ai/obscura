use obscura_js::runtime::ObscuraJsRuntime;

#[test]
fn passive_listener_defaults_depend_on_the_dispatch_target_and_event_type() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<!doctype html><body><main></main></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        function cancel(target, type, options) {
            const listener = event => event.preventDefault();
            target.addEventListener(type, listener, options);
            const event = new Event(type, {cancelable:true});
            target.dispatchEvent(event);
            target.removeEventListener(type, listener, options);
            return event.defaultPrevented;
        }
        const main = document.querySelector("main");
        return [cancel(document.body, "wheel"), cancel(document.body, "wheel", {passive:false}),
            cancel(main, "wheel"), cancel(main, "click", {passive:true}), cancel(window, "touchmove"),
            cancel(window, "click"), cancel(new EventTarget(), "change", {passive:true})];
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([false, true, true, false, false, true, false]));
}

#[test]
fn dispatch_retains_the_original_path_and_resets_the_stop_flag() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<body><main><b></b></main></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        const target = document.querySelector("b"), parent = target.parentNode;
        const ev = new Event("check", {bubbles:true, cancelable:true});
        const seen = [];
        target.addEventListener("check", () => {
            target.remove();
            ev.cancelBubble = true;
            ev.cancelBubble = false;
            ev.returnValue = false;
            seen.push(ev.srcElement === target, ev.composedPath()[1] === parent, ev.cancelBubble);
        });
        parent.addEventListener("check", () => seen.push("parent"));
        const allowed = target.dispatchEvent(ev);
        return [seen, allowed, ev.returnValue, ev.cancelBubble, ev.composedPath().length];
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([[true, true, true], false, false, false, 0]));
}

#[test]
fn listener_errors_reach_the_window_without_stopping_later_listeners() {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html("<body></body>"));
    runtime.run_page_init();
    let result = runtime.evaluate(r#"(() => {
        const thrown = new Error("listener"), seen = [];
        window.addEventListener("error", event => {
            seen.push(event.error === thrown);
            event.preventDefault();
        }, {once:true});
        const target = new EventTarget();
        target.addEventListener("wheel", () => { throw thrown; });
        target.addEventListener("wheel", event => { event.preventDefault(); seen.push(event.defaultPrevented); });
        seen.push(target.dispatchEvent(new Event("wheel", {cancelable:true})));
        return seen;
    })()"#).unwrap();
    assert_eq!(result, serde_json::json!([true, true, false]));
}
