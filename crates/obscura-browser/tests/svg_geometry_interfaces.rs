#![cfg(feature = "render")]

use std::sync::Arc;

use base64::Engine;
use obscura_browser::{BrowserContext, Page};
use serde_json::json;

#[tokio::test(flavor = "current_thread")]
async fn geometry_interfaces_read_used_geometry_and_live_items() {
    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    let source = r##"<!doctype html><style>body{margin:0}svg{display:block}#sized{width:70px;height:50px}</style>
<svg width="210" height="134">
<rect id="rect" x="10" y="5" width="80" height="40"/>
<g id="group"><use id="use" href="#rect" x="23" y="7"/></g>
<polyline id="poly" points="1,2 7,9"/>
<rect id="sized" width="30" height="20"/>
<rect id="round" width="30" height="20" rx="8"/>
<g id="moved" transform="translate(7 9)"/>
<svg x="25%" y="10%" width="50%" height="50%" viewBox="0 0 100 100" preserveAspectRatio="none"><rect id="nested" width="2" height="2"/></svg>
</svg>"##;
    let encoded = base64::engine::general_purpose::STANDARD.encode(source);
    page.navigate(&format!("data:text/html;base64,{encoded}"))
        .await
        .unwrap();
    let result = page.evaluate(
        r#"(() => {
        const id = s => document.getElementById(s);
        const round = v => Math.round(v * 100) / 100;
        const boxes = ['rect', 'use', 'group'].map(s => { const r = id(s).getBBox(); return [r.x, r.y, r.width, r.height]; });
        const m = id('nested').getScreenCTM();
        const list = id('poly').points, item = list.getItem(0);
        item.x = 31;
        const transform = id('moved').transform.baseVal.getItem(0), matrix = transform.matrix;
        const same = matrix === transform.matrix;
        matrix.e = 23;
        return {
            boxes,
            ctm: [m.a, m.d, m.e, m.f].map(round),
            point: [list.getItem(0).x, id('poly').getAttribute('points')],
            lengths: [round(id('sized').getTotalLength()), Math.abs(id('round').getTotalLength() - 85.94) < 0.5],
            matrix: [same, transform.matrix.e, id('moved').getCTM().e, transform.type],
        };
    })()"#,
    );
    assert_eq!(
        result,
        json!({
            "boxes": [[10, 5, 80, 40], [33, 12, 80, 40], [33, 12, 80, 40]],
            "ctm": [1.05, 0.67, 52.5, 13.4],
            "point": [31, "31 2 7 9"],
            "lengths": [240, true],
            "matrix": [true, 23, 23, 1]
        })
    );
}

#[tokio::test(flavor = "current_thread")]
async fn animated_attribute_interfaces_reflect_enumerations_lists_and_strings() {
    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    let source = r##"<!doctype html><svg id="s" width="100" height="100">
<filter><feComposite id="composite" operator="xor"/><feMorphology id="morphology"/><feTurbulence id="turbulence" type="fractalNoise"/>
<feColorMatrix id="matrix" type="hueRotate"/></filter>
<linearGradient id="gradient" spreadMethod="reflect" gradientTransform="translate(5)">
<animateTransform attributeName="gradientTransform" type="rotate" from="0" to="90" dur="4s"/>
<animate attributeName="spreadMethod" values="pad;repeat" dur="4s"/></linearGradient>
<pattern id="pattern" patternTransform="scale(2)"/>
<marker id="marker" orient="auto" markerUnits="userSpaceOnUse"><animate attributeName="orient" from="0deg" to="90deg" dur="4s"/></marker>
<text id="text" rotate="10 20"><animate attributeName="rotate" from="0 0" to="40 80" dur="4s"/></text>
<a id="link" target="_blank"><animate attributeName="target" values="_self;_top" dur="4s" calcMode="discrete"/></a>
<text><textPath id="path" method="stretch"/></text>
</svg>"##;
    let encoded = base64::engine::general_purpose::STANDARD.encode(source);
    page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
    let result = page.evaluate(
        r#"(() => {
        const id = s => document.getElementById(s), svg = id('s');
        svg.pauseAnimations();
        svg.setCurrentTime(2);
        const pair = (s, a) => [id(s)[a].baseVal, id(s)[a].animVal];
        return [
            pair('composite', 'operator'), pair('morphology', 'operator'), pair('turbulence', 'type'),
            pair('turbulence', 'stitchTiles'), pair('matrix', 'type'), pair('gradient', 'spreadMethod'),
            pair('marker', 'markerUnits'), pair('marker', 'orientType'), pair('path', 'method'), pair('path', 'spacing'),
            [id('gradient').gradientTransform.baseVal.getItem(0).type, id('gradient').gradientTransform.animVal.getItem(0).angle],
            id('pattern').patternTransform.baseVal.getItem(0).matrix.a,
            [id('text').rotate.baseVal.getItem(1).value, id('text').rotate.animVal.getItem(1).value],
            pair('link', 'target'),
            [SVGFECompositeElement.SVG_FECOMPOSITE_OPERATOR_XOR, SVGMarkerElement.SVG_MARKER_ORIENT_ANGLE, SVGGradientElement.SVG_SPREADMETHOD_REPEAT],
        ];
    })()"#,
    );
    assert_eq!(
        result,
        json!([[5, 5], [1, 1], [1, 1], [2, 2], [3, 3], [2, 3], [1, 1], [1, 2], [2, 2], [2, 2], [2, 45], 2, [20, 40], ["_blank", "_top"], [5, 2, 3]])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn changed_list_attributes_detach_held_items_and_their_writes_land_nowhere() {
    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    page.navigate("data:text/html,<svg><polyline points='1,2 3,4 5,6'/><g transform='translate(1,2) scale(3)'/></svg>").await.unwrap();
    let result = page.evaluate(
        r#"(() => {
        const poly = document.querySelector('polyline'), g = document.querySelector('g');
        const points = poly.points, first = points.getItem(0), third = points.getItem(2);
        poly.setAttribute('points', '11,12 13,14');
        third.x = 42;
        const transforms = g.transform.baseVal, held = transforms.getItem(0);
        g.setAttribute('transform', 'scale(5) rotate(9)');
        return [first.x, points.numberOfItems, third.x, Array.from(points, p => [p.x, p.y]),
            held.type, held.matrix.a, transforms.getItem(0) === held];
    })()"#,
    );
    assert_eq!(result, json!([1, 2, 42, [[11, 12], [13, 14]], 2, 1, false]));
}

#[tokio::test(flavor = "current_thread")]
async fn lengths_take_initial_values_css_units_and_lists_are_indexed() {
    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    page.set_viewport((800.0, 600.0));
    let source = r#"<!doctype html><style>body{margin:0}</style><svg id="s" width="200" height="100"><rect id="r" x="foobar" width="10vw" height="var(--h)" style="--h: 5px"/><g id="g" transform="scale(2) translate(3 4)"/><polyline id="p" points="1,2 3,4"/></svg>"#;
    let encoded = base64::engine::general_purpose::STANDARD.encode(source);
    page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
    let result = page.evaluate(
        r#"(() => {
        const NS = 'http://www.w3.org/2000/svg', id = s => document.getElementById(s);
        const r = id('r'), x = r.x.baseVal, w = r.width.baseVal;
        const filter = document.createElementNS(NS, 'filter'), marker = document.createElementNS(NS, 'marker');
        const blend = document.createElementNS(NS, 'feBlend'), text = document.createElementNS(NS, 'text');
        const list = id('g').transform.baseVal, points = id('p').points;
        const before = w.value;
        w.value = before * 2;
        return [x.valueAsString, x.value, w.unitType, Math.round(before * 100) / 100, Math.round(w.valueInSpecifiedUnits * 100) / 100,
            filter.x.baseVal.valueAsString, filter.width.baseVal.valueAsString, marker.markerWidth.baseVal.valueAsString,
            blend.height.baseVal.valueAsString, text.textLength.baseVal.valueAsString, list[1].type, list[2], 1 in list,
            points[0].x, id('s').createSVGRect().width, r.height.baseVal.valueAsString, r.height.baseVal.unitType, r.height.baseVal.value];
    })()"#,
    );
    assert_eq!(result, json!(["0", 0, 0, 80, 20, "-10%", "120%", "3", "100%", "0", 2, null, true, 1, 0, "var(--h)", 0, 0]));
}
