#![cfg(feature = "render")]

use std::sync::Arc;

use base64::Engine;

use obscura_browser::{BrowserContext, Page, RenderOptions, RenderSession};
use serde_json::json;

#[tokio::test(flavor = "current_thread")]
async fn fragment_animation_retargets_and_accumulates_compatible_path_commands() {
    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    page.navigate("data:text/html,<svg><path id='a' d='M 0 0 L 1 1'/><path id='b' d='M 1 1 L 2 2'/><animate href='%23a' attributeName='d' from='M 0 0 L 2 4' to='M 4 8 L 6 12' dur='4s' repeatCount='2' accumulate='sum' fill='freeze'/></svg>").await.unwrap();
    let values = page.evaluate(
        r#"(() => {
        const svg = document.querySelector('svg'), animation = svg.querySelector('animate');
        const a = svg.querySelector('#a'), b = svg.querySelector('#b');
        svg.pauseAnimations();
        svg.setCurrentTime(6);
        const read = p => getComputedStyle(p).getPropertyValue('d');
        const first = read(a);
        animation.setAttribute('href', '#b');
        const detached = [read(a), read(b)];
        svg.setCurrentTime(6);
        return [first, ...detached, read(b)];
    })()"#,
    );
    assert_eq!(
        values,
        json!([
            r#"path("M 6 12 L 10 20")"#,
            r#"path("M 0 0 L 1 1")"#,
            r#"path("M 1 1 L 2 2")"#,
            r#"path("M 6 12 L 10 20")"#
        ])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn path_data_retains_complete_segments_before_an_error_and_obeys_the_cascade() {
    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    page.navigate("data:text/html,<svg><path d='M3,6h12v9a5,7,0,1'/></svg>").await.unwrap();
    let geometry = page.evaluate(r#"(() => {
        const p = document.querySelector('path');
        const read = () => [p.getTotalLength(), getComputedStyle(p).getPropertyValue('d')];
        const first = read();
        p.style.d = 'none';
        const hidden = read();
        p.setAttribute('d', 'M7,8l6,8Q11');
        p.style.removeProperty('d');
        const changed = read();
        p.style.d = 'path("m2 5 v3 h6")';
        return [first, hidden, changed, [p.style.d, ...read()]];
    })()"#);
    assert_eq!(geometry, json!([
        [21, r#"path("M 3 6 H 15 V 15")"#],
        [0, "none"],
        [10, r#"path("M 7 8 L 13 16")"#],
        [r#"path("m 2 5 v 3 h 6")"#, 9, r#"path("M 2 5 V 8 H 8")"#],
    ]));
}

async fn svg_page(body: &str) -> Page {
    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    let source = format!("<body style='margin:0'><svg id='s' width='200' height='100' font-size='10'>{body}</svg>");
    let encoded = base64::engine::general_purpose::STANDARD.encode(source);
    page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
    page
}

async fn frame_at(body: &str, seconds: f64) -> Vec<u8> {
    let mut page = Page::new("svg".into(), Arc::new(BrowserContext::new("svg".into())));
    page.set_viewport((200.0, 100.0));
    let source = format!(
        "<body style='margin:0'><svg id='s' width='200' height='100' font-size='10'>{body}</svg><script>\
         window.DUR = 1; window.FPS = 24; const s = document.getElementById('s');\
         window.READY = Promise.resolve().then(() => {{ s.pauseAnimations(); s.setCurrentTime({seconds}); }});\
         window.seek = () => {{}};</script>"
    );
    let encoded = base64::engine::general_purpose::STANDARD.encode(source);
    page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
    let mut session = RenderSession::new(page, RenderOptions { measure: false, verify_repaint: true }).await.unwrap();
    session.frame(0).await.unwrap().premultiplied_rgba().to_vec()
}

#[tokio::test(flavor = "current_thread")]
async fn animated_lengths_interpolate_percentages_and_font_units_per_unit() {
    let body = concat!(
        "<rect id='pc' width='1' height='1'><animate attributeName='x' from='0%' to='40%' dur='4s' fill='freeze'/></rect>",
        "<rect id='mix' width='4' height='4' y='10'><animate attributeName='x' from='10px' to='50%' dur='4s' fill='freeze'/></rect>",
        "<rect id='em' width='4' height='4' x='60'><animate attributeName='y' from='1em' to='3em' dur='4s' fill='freeze'/></rect>",
        "<rect id='wd' y='40' height='5' width='1'><animate attributeName='width' values='0%;50%;100%' dur='4s' fill='freeze'/></rect>",
        "<circle id='cy' cx='150' cy='0' r='3'><animate attributeName='cy' from='0' by='20%' dur='4s' fill='freeze'/></circle>",
        "<line id='ln' x1='0' y1='60' x2='1' y2='60' stroke='black' stroke-width='2'><animate attributeName='x2' from='0%' to='100%' dur='4s' fill='freeze'/></line>",
        "<line x1='0' y1='80' x2='100' y2='80' stroke='black' stroke-width='1'><animate attributeName='stroke-width' from='1em' to='3em' dur='4s' fill='freeze'/></line>",
        "<rect id='ac' width='1' height='1' y='90'><animate attributeName='x' from='0%' to='10%' dur='1s' repeatCount='3' accumulate='sum' fill='freeze'/></rect>",
    );
    let mut animated = svg_page(body).await;
    let values = animated.evaluate(
        r#"(() => {
        const s = document.getElementById('s');
        s.pauseAnimations();
        s.setCurrentTime(1);
        const g = (id, a) => Math.round(document.getElementById(id)[a].animVal.value * 1000) / 1000;
        return [g('pc', 'x'), g('mix', 'x'), g('em', 'y'), g('wd', 'width'), g('cy', 'cy'), g('ln', 'x2'), g('ac', 'x')];
    })()"#,
    );
    assert_eq!(values, json!([20, 32.5, 15, 50, 5, 50, 20]));
    let expected = frame_at(concat!(
        "<rect width='1' height='1' x='20'/>",
        "<rect width='4' height='4' y='10' x='32.5'/>",
        "<rect width='4' height='4' x='60' y='15'/>",
        "<rect y='40' height='5' width='50'/>",
        "<circle cx='150' cy='5' r='3'/>",
        "<line x1='0' y1='60' x2='50' y2='60' stroke='black' stroke-width='2'/>",
        "<line x1='0' y1='80' x2='100' y2='80' stroke='black' stroke-width='15'/>",
        "<rect width='1' height='1' y='90' x='20'/>",
    ), 0.)
    .await;
    assert!(frame_at(body, 1.).await == expected);
}

#[tokio::test(flavor = "current_thread")]
async fn motion_follows_value_intervals_command_vertices_and_long_paths() {
    let mut page = svg_page("").await;
    let samples = page.evaluate(
        r#"(() => {
        const ns = 'http://www.w3.org/2000/svg', svg = document.getElementById('s');
        const cases = [
            {path: 'M0 0 L100 0 L100 Q'},
            {path: 'M0 0 L10 0 M50 50 L60 50 Z', calcMode: 'discrete'},
            {path: 'M0 0 L10 0 L10 10 Z', calcMode: 'discrete'},
            {path: 'M5 5 M10 10 L20 20'},
            {values: '0,0;100,0;100,10', calcMode: 'linear', keyTimes: '0;0.8;1'},
            {values: '0,0;100,0;100,10', calcMode: 'linear', rotate: 'auto'},
            {path: 'M0 0 L100 0 L100 10', calcMode: 'linear', keyPoints: '0;0.9;1', keyTimes: '0;0.5;1'},
            {path: 'M0 0 L100 0 L100 10', calcMode: 'linear', keyTimes: '0;0.8;1'},
            {path: 'M0 0' + ' h1'.repeat(10240)},
        ];
        const shapes = cases.map(attrs => {
            const rect = document.createElementNS(ns, 'rect'), motion = document.createElementNS(ns, 'animateMotion');
            motion.setAttribute('dur', '4s');
            motion.setAttribute('fill', 'freeze');
            for (const key in attrs) motion.setAttribute(key, attrs[key]);
            rect.append(motion);
            svg.append(rect);
            return rect;
        });
        svg.pauseAnimations();
        const out = shapes.map(() => []);
        for (const t of [0, 0.5, 2, 3.1, 4]) {
            svg.setCurrentTime(t);
            shapes.forEach((rect, i) => {
                const m = rect.getCTM();
                out[i].push([m.a, m.b, m.e, m.f].map(v => Math.round(v * 1000) / 1000));
            });
        }
        return out;
    })()"#,
    );
    assert_eq!(
        samples,
        json!([
            [[1, 0, 0, 0], [1, 0, 12.5, 0], [1, 0, 50, 0], [1, 0, 77.5, 0], [1, 0, 100, 0]],
            [[1, 0, 0, 0], [1, 0, 0, 0], [1, 0, 50, 50], [1, 0, 60, 50], [1, 0, 50, 50]],
            [[1, 0, 0, 0], [1, 0, 0, 0], [1, 0, 10, 10], [1, 0, 0, 0], [1, 0, 0, 0]],
            [[1, 0, 10, 10], [1, 0, 11.25, 11.25], [1, 0, 15, 15], [1, 0, 17.75, 17.75], [1, 0, 20, 20]],
            [[1, 0, 0, 0], [1, 0, 15.625, 0], [1, 0, 62.5, 0], [1, 0, 96.875, 0], [1, 0, 100, 10]],
            [[1, 0, 0, 0], [1, 0, 25, 0], [0, 1, 100, 0], [0, 1, 100, 5.5], [1, 0, 100, 10]],
            [[1, 0, 0, 0], [1, 0, 24.75, 0], [1, 0, 99, 0], [1, 0, 100, 5.05], [1, 0, 100, 10]],
            [[1, 0, 0, 0], [1, 0, 13.75, 0], [1, 0, 55, 0], [1, 0, 85.25, 0], [1, 0, 100, 10]],
            [[1, 0, 0, 0], [1, 0, 1280, 0], [1, 0, 5120, 0], [1, 0, 7936, 0], [1, 0, 10240, 0]]
        ])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn motion_key_points_discrete_key_times_accumulation_and_invalid_rotation() {
    let mut page = svg_page("").await;
    let samples = page.evaluate(
        r#"(() => {
        const ns = 'http://www.w3.org/2000/svg', svg = document.getElementById('s');
        const cases = [
            {path: 'M-200,50h250', keyPoints: '1;0', keyTimes: '0;1', dur: '5s'},
            {path: 'M0,0 h300', keyPoints: '0;1;0.5', keyTimes: '0;0.1;1', dur: '6s'},
            {path: 'M0,0 L100,0 L100,100', calcMode: 'discrete', keyTimes: '0;0.25;1', dur: '4s'},
            {from: '0,0', to: '100,0', calcMode: 'discrete', dur: '2s', repeatCount: '2', accumulate: 'sum'},
            {from: '0,0', to: '200,0', rotate: 'bogus', dur: '4s'},
        ];
        const shapes = cases.map(attrs => {
            const rect = document.createElementNS(ns, 'rect'), motion = document.createElementNS(ns, 'animateMotion');
            motion.setAttribute('fill', 'freeze');
            for (const key in attrs) motion.setAttribute(key, attrs[key]);
            rect.append(motion);
            svg.append(rect);
            return rect;
        });
        svg.pauseAnimations();
        const out = shapes.map(() => []);
        for (const t of [0.5, 1, 2.5, 3.5, 5]) {
            svg.setCurrentTime(t);
            shapes.forEach((rect, i) => {
                const m = rect.getCTM();
                out[i].push([m.a, m.b, m.e, m.f].map(v => Math.round(v * 1000) / 1000));
            });
        }
        return out;
    })()"#,
    );
    assert_eq!(
        samples,
        json!([
            [[1, 0, 25, 50], [1, 0, 0, 50], [1, 0, -75, 50], [1, 0, -125, 50], [1, 0, -200, 50]],
            [[1, 0, 250, 0], [1, 0, 288.889, 0], [1, 0, 247.222, 0], [1, 0, 219.444, 0], [1, 0, 177.778, 0]],
            [[1, 0, 0, 0], [1, 0, 100, 0], [1, 0, 100, 0], [1, 0, 100, 0], [1, 0, 100, 100]],
            [[1, 0, 0, 0], [1, 0, 100, 0], [1, 0, 100, 0], [1, 0, 200, 0], [1, 0, 200, 0]],
            [[1, 0, 25, 0], [1, 0, 50, 0], [1, 0, 125, 0], [1, 0, 175, 0], [1, 0, 200, 0]]
        ])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn later_begins_take_priority_and_value_lists_allow_trailing_separators() {
    let mut page = svg_page(concat!(
        "<rect id='r' width='1' height='1'><set attributeName='x' to='100' begin='4s' fill='freeze'/>",
        "<set attributeName='x' to='200' begin='1s' dur='1s' fill='freeze'/></rect>",
        "<rect id='t' width='1' height='1'><animateTransform attributeName='transform' from='30 0' to='30 0' dur='1s' fill='freeze'/></rect>",
        "<path id='p' d='M0 0'><animate attributeName='d' values='M 0,0 L 50,0 Z;  M 0,0 L 10,0 Z; ' dur='1s' fill='freeze'/></path>",
    ))
    .await;
    let samples = page.evaluate(
        r#"(() => {
        const s = document.getElementById('s'), out = [];
        s.pauseAnimations();
        for (const t of [0, 1.5, 3, 5]) {
            s.setCurrentTime(t);
            out.push([document.getElementById('r').x.animVal.value, document.getElementById('t').getCTM().e,
                getComputedStyle(document.getElementById('p')).d]);
        }
        return out;
    })()"#,
    );
    assert_eq!(
        samples,
        json!([
            [0, 30, "path(\"M 0 0 L 50 0 Z\")"],
            [200, 30, "path(\"M 0 0 L 10 0 Z\")"],
            [200, 30, "path(\"M 0 0 L 10 0 Z\")"],
            [100, 30, "path(\"M 0 0 L 10 0 Z\")"]
        ])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn animations_with_values_that_do_not_parse_for_the_attribute_have_no_effect() {
    let mut page = svg_page(concat!(
        "<filter><feComposite id='k' k1='1'><animate attributeName='k1' from='foo' to='3' dur='2s' fill='freeze'/></feComposite>",
        "<feComposite id='k2' k2='1'><animate attributeName='k2' values='1;foo;3' dur='2s'/></feComposite></filter>",
        "<rect id='w' width='10' height='10'><set attributeName='width' to='foo' dur='2s' fill='freeze'/></rect>",
        "<text id='t' rotate='10 20'>ab<animate attributeName='rotate' from='30 40' to='bar' dur='2s'/></text>",
        "<rect id='c' width='10' height='10' fill='red'><animate attributeName='fill' from='foo' to='blue' dur='2s' fill='freeze'/></rect>",
        "<rect id='v' width='10' height='10' fill='red'><animate attributeName='fill' from='red' to='blue' dur='2s' fill='freeze'/></rect>",
    ))
    .await;
    let samples = page.evaluate(
        r#"(() => {
        const s = document.getElementById('s'), id = n => document.getElementById(n), out = [];
        s.pauseAnimations();
        for (const t of [1, 3]) {
            s.setCurrentTime(t);
            out.push([id('k').k1.animVal, id('k2').k2.animVal, id('w').width.animVal.value, id('t').rotate.animVal.getItem(0).value,
                getComputedStyle(id('c')).fill, getComputedStyle(id('v')).fill]);
        }
        return out;
    })()"#,
    );
    assert_eq!(
        samples,
        json!([
            [1, 1, 10, 10, "rgb(255, 0, 0)", "rgb(128, 0, 128)"],
            [1, 1, 10, 10, "rgb(255, 0, 0)", "rgb(0, 0, 255)"]
        ])
    );
}
