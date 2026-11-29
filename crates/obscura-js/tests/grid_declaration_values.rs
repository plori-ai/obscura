#![cfg(feature = "render")]

use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::{json, Value};

fn evaluate(script: &str) -> Value {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<!doctype html><div></div>"));
    rt.run_page_init();
    rt.evaluate(script).unwrap()
}

#[test]
fn longhand_substitutions_keep_their_declaration_when_serialized() {
    let result = evaluate(r#"(() => {
        const el = document.querySelector('div'), s = el.style, errors = [];
        for (const [shorthand, left, right, value, other] of [
            ['container','container-name','container-type','attr(data-group type(<custom-ident>), spare)','size'],
            ['place-self','align-self','justify-self','var(--block-align)','center'],
            ['grid-row','grid-row-start','grid-row-end','env(example, 3)','5']
        ]) {
            s.cssText = '';
            s.setProperty(right, other, 'important');
            s.setProperty(left, value, 'important');
            const serialized = s.cssText;
            el.setAttribute('style', serialized);
            if (s.getPropertyValue(shorthand) !== '' || s.getPropertyValue(left) !== value ||
                s.getPropertyValue(right) !== other || s.getPropertyPriority(left) !== 'important')
                errors.push([shorthand, serialized, s.getPropertyValue(left), s.getPropertyValue(right)]);
        }
        return errors;
    })()"#);
    assert_eq!(result, json!([]));
}

#[test]
fn omitted_grid_lines_copy_every_bare_identifier() {
    let result = evaluate(r#"(() => {
        const s = document.querySelector('div').style, errors = [];
        for (const name of [String.raw`marker\(edge`, String.raw`\31 rail`, 'track', String.raw`line\/end`]) {
            for (const shorthand of ['grid-area','grid-row','grid-column']) {
                s.cssText = ''; s.setProperty(shorthand, name);
                const keys = shorthand === 'grid-area' ? ['grid-row-start','grid-column-start','grid-row-end','grid-column-end']
                    : [shorthand + '-start', shorthand + '-end'];
                const sides = keys.map(k => s.getPropertyValue(k));
                if (!sides[0] || sides.some(v => v !== sides[0])) errors.push([shorthand, name, sides]);
                s.setProperty(shorthand, '2 ' + name);
                if (keys.slice(1).some(k => s.getPropertyValue(k) !== 'auto')) errors.push([shorthand, name, 'numbered']);
            }
        }
        return errors;
    })()"#);
    assert_eq!(result, json!([]));
}

#[test]
fn named_area_strings_define_rectangular_cells_and_explicit_tracks() {
    let result = evaluate(r#"(() => {
        const el = document.querySelector('div'), errors = [];
        el.style.cssText = 'display:grid;width:114px;height:78px';
        for (const [source, expected, columns, rows] of [
            ['"bead..孔"', '"bead . 孔"', '38px 38px 38px', '78px'],
            ['"a..." "a..."', '"a ." "a ."', '57px 57px', '39px 39px'],
            ['". . ."', '". . ."', '38px 38px 38px', '78px'],
            [String.raw`"q\2e r"`, '"q . r"', '38px 38px 38px', '78px']
        ]) {
            el.style.gridTemplateAreas = source;
            const computed = getComputedStyle(el);
            const actual = [CSS.supports('grid-template-areas', source), el.style.gridTemplateAreas,
                computed.gridTemplateAreas, computed.gridTemplateColumns, computed.gridTemplateRows];
            if (String(actual) !== String([true,expected,expected,columns,rows])) errors.push([source,actual]);
        }
        for (const source of ['"a.b" "b.a"', '"a?b"', '"aa" "a b"', '""']) {
            const old = el.style.gridTemplateAreas;
            el.style.gridTemplateAreas = source;
            if (CSS.supports('grid-template-areas', source) || el.style.gridTemplateAreas !== old) errors.push([source,'accepted']);
        }
        return errors;
    })()"#);
    assert_eq!(result, json!([]));
}

// The resolved value of a grid container's template lists every used track in
// pixels, implicit tracks included, with the explicit grid's line names
// (CSS Grid 2 section 7.2.6); a box that is not a grid container keeps the
// computed value.
#[test]
fn computed_grid_templates_resolve_to_used_track_sizes() {
    let result = evaluate(r#"(() => {
        const el = document.querySelector('div'), errors = [];
        const item = el.appendChild(document.createElement('i'));
        item.style.height = '10px';
        for (const [css, placement, columns, rows] of [
            ['grid-template-columns:[a] 30px [b c] auto [d];grid-template-rows:20px', '', '[a] 30px [b c] 170px [d]', '20px'],
            ['grid-template-columns:[a] 30px [b] 40px', '4', '[a] 30px [b] 40px 65px 65px', '90px'],
            ['grid-template-columns:30px 40px', '-4 / span 1', '130px 30px 40px', '90px'],
            ['writing-mode:vertical-rl;grid-template-columns:[x] 30px;grid-template-rows:50px', '', '[x] 30px', '50px'],
            ['display:block;grid-template-columns:[a] 30px', '', '[a] 30px', 'none'],
            ['width:800px;grid-template-columns:[a] 100px [b] 15% [c]', '', '[a] 100px [b] 120px [c]', '90px'],
        ]) {
            el.style.cssText = 'display:grid;width:200px;height:90px;' + css;
            item.style.gridColumn = placement;
            const computed = getComputedStyle(el);
            const actual = [computed.gridTemplateColumns, computed.gridTemplateRows];
            if (String(actual) !== String([columns, rows])) errors.push([css, actual]);
        }
        return errors;
    })()"#);
    assert_eq!(result, json!([]));
}
