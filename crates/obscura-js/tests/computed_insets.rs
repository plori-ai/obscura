use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

#[cfg(feature = "render")]
#[test]
fn computed_insets_use_css_offsets_and_refresh_live_declarations() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_viewport(800.0, 600.0);
    rt.set_dom(obscura_dom::parse_html(r#"<!doctype html><style>
        body{margin:0} #parent{position:relative;width:400px;height:200px;
        margin:27px;padding:13px;border:3px solid black}
        .box{width:40px;height:20px}
        #decl{top:5px;left:10%} #rel{position:relative;top:5px;left:7px}
        #end{position:relative;bottom:7px;right:9px}
        #both{position:relative;top:5px;bottom:7px;left:9px;right:11px}
        #abs{position:absolute;top:10px;left:12px;margin:3px 5px 7px 9px}
        #fixed{position:fixed;top:10px;left:12px}
        #none{display:none;position:relative;top:10%;left:7px}
        #contents{display:contents;position:relative;top:10%;left:7px}
        </style><div id=parent><div id=plain class=box></div>
        <div id=decl class=box></div><div id=rel class=box></div>
        <div id=end class=box></div><div id=both class=box></div>
        <div id=abs class=box></div><div id=fixed class=box></div>
        <div id=none></div><div id=contents></div></div>"#));
    rt.run_page_init();
    assert_eq!(rt.evaluate(r#"(() => {
        globalThis.insets = c => [c.top,c.right,c.bottom,c.getPropertyValue('left')];
        globalThis.live = getComputedStyle(document.getElementById('rel'));
        return ['plain','decl','rel','end','both','abs','fixed','none','contents']
            .map(id => insets(getComputedStyle(document.getElementById(id))));
    })()"#).unwrap(), json!([
        ["auto","auto","auto","auto"], ["5px","auto","auto","10%"],
        ["5px","-7px","-5px","7px"], ["-7px","9px","7px","-9px"],
        ["5px","11px","7px","9px"], ["10px","360px","186px","12px"],
        ["10px","748px","570px","12px"], ["10%","auto","auto","7px"],
        ["10%","auto","auto","7px"]
    ]));
    assert_eq!(rt.evaluate(r#"(() => {
        document.getElementById('rel').style.top = '9px';
        return insets(live);
    })()"#).unwrap(), json!(["9px","-7px","-9px","7px"]));
    rt.set_viewport(900.0, 700.0);
    assert_eq!(rt.evaluate("insets(getComputedStyle(document.getElementById('fixed')))" ).unwrap(),
        json!(["10px","848px","670px","12px"]));
}

#[cfg(feature = "render")]
#[test]
fn computed_insets_resolve_percentages_against_the_relevant_box() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_viewport(800.0, 600.0);
    rt.set_dom(obscura_dom::parse_html(r#"<!doctype html><style>
        body{margin:0} #parent{position:relative;width:400px;height:200px;
        padding:10px;border:3px solid black;transform:translate(20px,30px)}
        .box{width:40px;height:20px} #rel{position:relative;top:10%;left:10%}
        #abs{position:absolute;top:10%;left:10%}
        #sticky{position:sticky;top:10%;left:10%}
        #static{top:calc(10% + 5px);bottom:calc(2em + 5px);left:2em}
        #scroller{overflow:auto;width:300px;height:100px;padding:10px}
        #nested{position:sticky;top:10%;left:10%}
        </style><div id=parent><div id=rel class=box></div><div id=abs class=box></div>
        <div id=sticky class=box></div><div id=static></div>
        <div id=scroller><div id=nested class=box></div><div style='height:400px'></div></div></div>"#));
    rt.run_page_init();
    assert_eq!(rt.evaluate(r#"(() => {
        const read = id => {
            const c = getComputedStyle(document.getElementById(id));
            return [c.top,c.right,c.bottom,c.left];
        };
        return ['rel','abs','sticky','static','nested'].map(read);
    })()"#).unwrap(), json!([
        ["20px","-40px","-20px","40px"], ["22px","338px","178px","42px"],
        ["60px","auto","auto","80px"], ["calc(10% + 5px)","auto","37px","32px"],
        ["10px","auto","auto","30px"]
    ]));
}

#[cfg(feature = "render")]
#[test]
fn computed_insets_preserve_constraints_inline_values_and_scroll_independence() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_viewport(800.0, 600.0);
    rt.set_dom(obscura_dom::parse_html(include_str!("fixtures/computed_insets.html")));
    rt.run_page_init();
    let read = r#"(() => {
        const out = {};
        for (const e of document.querySelectorAll('.item[id]')) {
            const c = getComputedStyle(e);
            out[e.id] = [c.top,c.right,c.bottom,c.left];
        }
        return out;
    })()"#;
    let expected = json!({
        "ltr":["5px","20px","7px","10px"], "rtl":["5px","20px","7px","10px"],
        "center":["0px","0px","0px","0px"], "startauto":["10px","374px","196px","12px"],
        "endauto":["199px","9px","7px","377px"], "allauto":["13px","373px","193px","13px"],
        "fixedcb":["10px","374px","196px","12px"], "inline":["10%","auto","auto","10%"],
        "inlinepx":["5px","-7px","-5px","7px"], "blockchild":["5px","-40px","-5px","40px"],
        "inlineblock":["5px","-40px","-5px","40px"], "stickyend":["auto","80px","60px","auto"],
        "math":["32px","16px","32px","37px"], "absmath":["32px","354px","174px","32px"]
    });
    let initial = rt.evaluate(read).unwrap();
    eprintln!("INSET_EDGE_ORACLE {initial}");
    assert_eq!(initial, expected);
    rt.evaluate("window.scrollTo(0,1200)").unwrap();
    assert_eq!(rt.evaluate(read).unwrap(), expected);
}

#[cfg(feature = "render")]
#[test]
fn computed_insets_use_stable_gutters_without_changing_viewport_units() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_viewport(800.0, 600.0);
    rt.set_dom(obscura_dom::parse_html(r#"<!doctype html><style>
        body{margin:0}div{width:40px;height:20px}
        #fixed{position:fixed;top:10%;left:10%}
        #absolute{position:absolute;top:10%;left:10%}
        #auto{position:fixed;top:10px;left:12px}
        #bothauto{position:fixed} #vw{position:fixed;top:10vh;left:10vw}
        #sticky{position:sticky;top:10%;left:10%}
        #math{position:fixed;top:10px;left:calc(10% + 10vw)}
        </style><div id=fixed></div><div id=absolute></div><div id=auto></div>
        <div id=bothauto></div><div id=vw></div><div id=sticky></div><div id=math></div>"#));
    rt.run_page_init();
    for (gutter, left, right, auto_right, vw_right, math_left, math_right) in [
        ("stable", "78.5px", "666.5px", "733px", "665px", "158.5px", "586.5px"),
        ("stable both-edges", "77px", "653px", "718px", "650px", "157px", "573px"),
    ] {
        rt.evaluate(&format!("document.documentElement.setAttribute('style','scrollbar-gutter:{gutter}')")).unwrap();
        let read = r#"(() => {
            const ids = ['fixed','absolute','auto','vw','sticky','math'];
            return ids.map(id => {
                const c = getComputedStyle(document.getElementById(id));
                return [c.top,c.right,c.bottom,c.left];
            });
        })()"#;
        let expected = json!([
            ["60px",right,"520px",left], ["60px",right,"520px",left],
            ["10px",auto_right,"570px","12px"], ["60px",vw_right,"520px","80px"],
            ["60px","auto","auto",left], ["10px",math_right,"570px",math_left]
        ]);
        assert_eq!(rt.evaluate(read).unwrap(), expected, "{gutter}");
        assert_eq!(rt.evaluate(r#"(() => {
            const c = getComputedStyle(document.getElementById('bothauto'));
            return [c.top,c.right,c.bottom,c.left];
        })()"#).unwrap(), if gutter == "stable" {
            json!(["0px","745px","580px","0px"])
        } else {
            json!(["0px","730px","580px","0px"])
        });
        rt.evaluate(&format!("document.documentElement.setAttribute('style','scrollbar-gutter:{gutter};width:500px;margin:20px')")).unwrap();
        assert_eq!(rt.evaluate(read).unwrap(), expected, "authored root size, {gutter}");
    }
}

#[cfg(feature = "render")]
#[test]
fn computed_sticky_percentages_use_the_scroll_container_content_box() {
    let cases = [
        ("direct", "width:300px;height:100px;overflow:auto", None, 10.0, 30.0),
        ("padding", "width:300px;height:100px;padding:10px;overflow:auto", None, 10.0, 30.0),
        ("border", "width:300px;height:100px;padding:10px;border:3px solid;overflow:auto", None, 10.0, 30.0),
        ("small", "width:300px;height:100px;padding:10px;overflow:auto", Some("width:200px;height:60px"), 10.0, 30.0),
        ("large", "width:300px;height:100px;padding:10px;overflow:auto", Some("width:500px;height:200px"), 10.0, 30.0),
        ("innerpadding", "width:300px;height:100px;padding:10px;overflow:auto", Some("width:200px;height:60px;padding:20px;border:2px solid"), 10.0, 30.0),
        ("borderbox", "box-sizing:border-box;width:300px;height:100px;padding:10px;border:3px solid;overflow:auto", None, 7.39062, 27.3906),
        ("root", "width:400px;height:200px;padding:13px;border:3px solid", None, 60.0, 80.0),
        ("rootnested", "width:300px;height:100px;padding:10px", Some("width:200px;height:60px"), 60.0, 80.0),
        ("innerscroll", "width:300px;height:100px;padding:10px;overflow:auto", Some("width:200px;height:60px;padding:20px;overflow:auto"), 6.0, 20.0),
    ];
    let mut html = "<!doctype html><style>body{margin:0;min-height:1400px}</style>".to_string();
    for (id, outer, inner, _, _) in cases {
        let mut item = format!("<div id='{id}' style='position:sticky;top:10%;left:10%;width:40px;height:20px'></div>");
        if let Some(inner) = inner {
            item = format!("<div style='{inner}'>{item}<div style='height:400px'></div></div>");
        }
        html.push_str(&format!("<div style='{outer}'>{item}<div style='height:400px'></div></div>"));
    }
    let mut rt = ObscuraJsRuntime::new();
    rt.set_viewport(800.0, 600.0);
    rt.set_dom(obscura_dom::parse_html(&html));
    rt.run_page_init();
    for (id, _, _, top, left) in cases {
        let actual = rt.evaluate(&format!(r#"(() => {{
            const c = getComputedStyle(document.getElementById('{id}'));
            return [parseFloat(c.top),parseFloat(c.left),c.right,c.bottom];
        }})()"#)).unwrap();
        // Chromium 157 rounds used lengths to 1/64px; native layout uses f32.
        assert!((actual[0].as_f64().unwrap() - top).abs() < 0.02, "{id}: {actual}");
        assert!((actual[1].as_f64().unwrap() - left).abs() < 0.02, "{id}: {actual}");
        assert_eq!(actual[2], "auto", "{id}");
        assert_eq!(actual[3], "auto", "{id}");
    }
}

#[cfg(not(feature = "render"))]
#[test]
fn computed_insets_without_render_preserve_inline_values_and_auto_defaults() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<div id=plain></div><div id=decl style='top:5px;left:10%'></div>"));
    rt.run_page_init();
    assert_eq!(rt.evaluate(r#"['plain','decl'].map(id => {
        const c = getComputedStyle(document.getElementById(id));
        return [c.top,c.right,c.bottom,c.left];
    })"#).unwrap(), json!([["auto","auto","auto","auto"],["5px","auto","auto","10%"]]));
}

#[cfg(feature = "render")]
#[test]
fn computed_calculation_orders_terms_after_declaration_and_composition() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<div></div>"));
    rt.run_page_init();
    let results = rt.evaluate(r#"(() => {
        const box = document.querySelector('div');
        const read = property => getComputedStyle(box)[property];
        const sample = (property, from, to, composite) => {
            const animation = box.animate([{[property]: from}, {[property]: to}],
                {duration: 1000, fill: 'both', composite});
            animation.pause();
            animation.currentTime = 500;
            const result = read(property);
            animation.cancel();
            return result;
        };
        box.style.display = 'none';
        return ['top', 'right', 'bottom', 'left', 'flexBasis', 'borderTopLeftRadius',
            'width', 'minHeight', 'marginLeft', 'paddingTop', 'rowGap'].map(property => {
            box.style[property] = 'calc(72px + 13%)';
            const declared = read(property);
            box.style[property] = '13%';
            return [declared, sample(property, '72px', '72px', 'add'),
                sample(property, '72px', '72px', 'accumulate'), sample(property, '144px', '26%', 'replace')];
        });
    })()"#).unwrap();
    assert_eq!(results, json!(vec![vec!["calc(13% + 72px)"; 4]; 11]));
}

#[cfg(feature = "render")]
#[test]
fn intrinsic_calculations_combine_with_a_compatible_basis() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<div style='display:none'></div>"));
    rt.run_page_init();
    let result = rt.evaluate(r#"(() => {
        const box = document.querySelector('div');
        const base = 'calc-size(any, 16%)';
        const length = 'calc-size(any, 18px)';
        box.style.width = 'calc-size(any, 18px + 16%)';
        const values = [getComputedStyle(box).width];
        box.style.width = base;
        for (const composite of ['add', 'accumulate', 'replace']) {
            const a = box.animate([{width: composite === 'replace' ? base : length}, {width: length}],
                {duration: 1000, fill: 'both', composite});
            a.pause();
            a.currentTime = 500;
            values.push(getComputedStyle(box).width);
            a.cancel();
        }
        return values;
    })()"#).unwrap();
    assert_eq!(result, json!(["calc-size(any, 16% + 18px)", "calc-size(any, 16% + 18px)",
        "calc-size(any, 16% + 18px)", "calc-size(any, 8% + 9px)"]));
}

#[cfg(feature = "render")]
#[test]
fn animated_physical_and_logical_sizes_preserve_the_intrinsic_basis() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<section><div></div><i></i></section>"));
    rt.run_page_init();
    let result = rt.evaluate(r#"(() => {
        const parent = document.querySelector('section');
        const box = parent.firstElementChild;
        const reference = parent.lastElementChild;
        for (const mode of ['horizontal-tb', 'vertical-rl', 'sideways-lr']) {
            parent.style.cssText = 'interpolate-size:allow-keywords;writing-mode:' + mode;
            const vertical = mode !== 'horizontal-tb';
            for (const [property, physical] of [
                ['minWidth', 'minWidth'], ['maxHeight', 'maxHeight'],
                ['minInlineSize', vertical ? 'minHeight' : 'minWidth'],
                ['maxBlockSize', vertical ? 'maxWidth' : 'maxHeight']
            ]) {
                box.style.cssText = '';
                reference.style.cssText = '';
                const frames = [{[property]: 'min-content'}, {[property]: '80px'}];
                const animation = box.animate(frames, {duration: 1000, fill: 'both'});
                animation.pause();
                animation.currentTime = 250;
                reference.style[physical] = 'calc-size(min-content, 20px + size * .75)';
                const expected = getComputedStyle(reference)[physical];
                const actual = getComputedStyle(box)[physical];
                animation.cancel();
                if (!expected.startsWith('calc-size(min-content,') || actual !== expected)
                    return [mode, property, actual, expected];
                box.style.interpolateSize = 'numeric-only';
                const discrete = box.animate(frames, {duration: 1000, fill: 'both'});
                discrete.pause();
                discrete.currentTime = 250;
                const keyword = getComputedStyle(box)[physical];
                discrete.cancel();
                if (keyword !== 'min-content') return [mode, property, keyword];
            }
        }
        return true;
    })()"#).unwrap();
    assert_eq!(result, json!(true));
}

#[cfg(feature = "render")]
#[test]
fn overlapping_size_keyframes_interpolate_one_physical_track() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<section><div></div></section>"));
    rt.run_page_init();
    let result = rt.evaluate(r#"(() => {
        const parent = document.querySelector('section');
        const box = parent.firstElementChild;
        for (const mode of ['horizontal-tb', 'vertical-lr']) {
            parent.style.writingMode = mode;
            const physical = mode === 'horizontal-tb' ? 'maxHeight' : 'maxWidth';
            box.style.cssText = 'max-width:16px;max-height:16px';
            for (const first of [{maxBlockSize: '90px'}, {[physical]: '90px', maxBlockSize: '5px'}]) {
                const animation = box.animate([first, {[physical]: '150px'}], 1000);
                animation.pause();
                animation.currentTime = 250;
                const value = getComputedStyle(box)[physical];
                animation.cancel();
                if (value !== '105px') return [mode, value];
            }
        }
        return true;
    })()"#).unwrap();
    assert_eq!(result, json!(true));
}

#[cfg(feature = "render")]
#[test]
fn starting_a_size_transition_uses_the_new_interpolation_setting() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<div></div>"));
    rt.run_page_init();
    let result = rt.evaluate(r#"(() => {
        const box = document.querySelector('div');
        box.style.cssText = 'width:min-content;interpolate-size:allow-keywords;transition:width 2s 10s linear';
        const before = getComputedStyle(box).width;
        box.style.cssText = 'width:91px;interpolate-size:numeric-only;transition:width 2s 10s linear';
        return [before, getComputedStyle(box).width];
    })()"#).unwrap();
    assert_eq!(result, json!(["0px", "91px"]));
}

#[cfg(feature = "render")]
#[test]
fn specified_calculations_order_terms_for_every_length_percentage_property() {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<div></div>"));
    rt.run_page_init();
    let results = rt.evaluate(r#"(() => {
        const box = document.querySelector('div');
        return ['left', 'width', 'offset-distance', 'stroke-width', 'stroke-dashoffset',
            'cx', 'cy', 'x', 'y', 'r', 'rx', 'ry'].map(property =>
            ['calc(100px + 10%)', 'calc(2em + 10% + 1vw)', 'calc((10% + 20px) * 2)'].map(value => {
                box.style.setProperty(property, value);
                const text = box.style.getPropertyValue(property);
                box.style.removeProperty(property);
                return text;
            }));
    })()"#).unwrap();
    assert_eq!(results, json!(vec![vec!["calc(10% + 100px)", "calc(10% + 2em + 1vw)", "calc(20% + 40px)"]; 12]));
}
