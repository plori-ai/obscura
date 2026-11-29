#![cfg(feature = "render")]

use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

#[test]
fn shorthand_value_priority_and_removal_use_the_underlying_declarations() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<!doctype html><div></div>"));
    rt.run_page_init();
    let results = rt.evaluate(r#"(() => {
        const s = document.querySelector('div').style, failures = [];
        for (const [name, first, second] of [
            ['place-self', 'align-self', 'justify-self'],
            ['grid-row', 'grid-row-start', 'grid-row-end'],
            ['animation-range', 'animation-range-start', 'animation-range-end']
        ]) {
            for (const priority of ['', 'important']) {
                s.cssText = '';
                s.setProperty(name, 'unset', priority);
                const equal = [s.getPropertyValue(name), s.getPropertyPriority(name), s.getPropertyValue(first), s.getPropertyValue(second)];
                if (String(equal) !== String(['unset', priority, 'unset', 'unset'])) failures.push([name, 'equal', equal]);
                s.setProperty(second, 'unset', priority ? '' : 'important');
                const mixed = [s.getPropertyValue(name), s.getPropertyPriority(name), s.removeProperty(name), s.length];
                if (String(mixed) !== String(['', '', '', 0])) failures.push([name, 'mixed', mixed]);
            }
            s.cssText = name + ': inherit !important; ' + second + ': initial';
            const cascade = [s.getPropertyValue(first), s.getPropertyValue(second), s.getPropertyPriority(name)];
            if (String(cascade) !== String(['inherit','inherit','important'])) failures.push([name, 'cascade', cascade]);
            s.setProperty(second, 'initial', 'important');
            if (s.getPropertyValue(name) || s.getPropertyPriority(name) !== 'important') failures.push([name, 'incompatible']);
        }
        return failures;
    })()"#).unwrap();
    assert_eq!(results, json!([]));
}

#[test]
fn background_layers_keep_authored_components_and_border_overrides_break_pending_shorthands() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<!doctype html><main></main>"));
    rt.run_page_init();
    let result = rt.evaluate(r#"(() => {
        const s = document.querySelector("main").style;
        s.cssText = 'background: repeat-y url(tile.png), transparent';
        const layers = s.background;
        s.background = "left url(ignored.png) / contain";
        const afterInvalid = s.background;
        s.borderLeft = "var(--edge)";
        const pending = s.borderLeft;
        s.borderColor = "teal";
        const overridden = s.borderLeft;
        s.borderLeft = "2px dotted";
        return [layers, afterInvalid, pending, overridden, s.borderLeft];
    })()"#).unwrap();
    let layers = r#"url("tile.png") repeat-y, transparent"#;
    assert_eq!(result, json!([layers, layers, "var(--edge)", "", "2px dotted"]));
}
