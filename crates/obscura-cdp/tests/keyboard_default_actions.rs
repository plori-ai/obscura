use obscura_cdp::dispatch::{dispatch, CdpContext};
use obscura_cdp::types::CdpRequest;
use serde_json::{json, Value};

async fn call(ctx: &mut CdpContext, method: &str, params: Value) -> Value {
    let response = dispatch(&CdpRequest { id: 1, method: method.into(), params, session_id: Some("keyboard".into()) }, ctx).await;
    assert!(response.error.is_none(), "{method}: {:?}", response.error);
    response.result.unwrap_or_default()
}

#[tokio::test(flavor = "current_thread")]
async fn raw_keydown_and_char_are_separate_and_honor_cancellation() {
    for cancel in ["", "keydown", "keypress"] {
        let mut ctx = CdpContext::new();
        let id = ctx.create_page();
        ctx.sessions.insert("keyboard".into(), id);
        call(&mut ctx, "Page.navigate", json!({"url":"data:text/html,<input id=t>"})).await;
        eval(&mut ctx, &format!("globalThis.events=[]; for (let type of ['keydown','keypress','beforeinput','input','keyup']) document.addEventListener(type, e => {{ events.push(e.type); if(e.type==={}) e.preventDefault(); }}, true); t.focus()", json!(cancel))).await;
        call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":"rawKeyDown","key":"a","code":"KeyA","windowsVirtualKeyCode":65})).await;
        assert_eq!(eval(&mut ctx, "events.join(',')").await, "keydown");
        call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":"char","key":"a","code":"KeyA","text":"a","windowsVirtualKeyCode":65})).await;
        call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":"keyUp","key":"a","code":"KeyA","windowsVirtualKeyCode":65})).await;
        let expected = match cancel {
            "keydown" => "keydown,keyup",
            "keypress" => "keydown,keypress,keyup",
            _ => "keydown,keypress,beforeinput,input,keyup",
        };
        assert_eq!(eval(&mut ctx, "events.join(',')").await, expected);
        assert_eq!(eval(&mut ctx, "t.value").await, if cancel.is_empty() { "a" } else { "" });
    }
}

#[tokio::test(flavor = "current_thread")]
async fn raw_enter_submits_only_after_char() {
    let mut ctx = CdpContext::new();
    let id = ctx.create_page();
    ctx.sessions.insert("keyboard".into(), id);
    call(&mut ctx, "Page.navigate", json!({"url":"data:text/html,<form><input id=t><button id=b>Go</button></form>"})).await;
    eval(&mut ctx, "globalThis.events=[]; for (let type of ['keydown','keypress','beforeinput','click','submit','keyup']) document.addEventListener(type, e => { events.push(e.type); if(e.type==='submit') e.preventDefault(); }, true); t.focus()").await;
    call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":"rawKeyDown","key":"Enter","code":"Enter","windowsVirtualKeyCode":13})).await;
    assert_eq!(eval(&mut ctx, "events.join(',')").await, "keydown");
    call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":"char","key":"Enter","code":"Enter","text":"\r","windowsVirtualKeyCode":13})).await;
    call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":"keyUp","key":"Enter","code":"Enter","windowsVirtualKeyCode":13})).await;
    assert_eq!(eval(&mut ctx, "events.join(',')").await, "keydown,keypress,beforeinput,click,submit,keyup");
    eval(&mut ctx, "events.length = 0").await;
    call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":"keyDown","key":"Enter","code":"Enter","windowsVirtualKeyCode":13})).await;
    call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":"keyUp","key":"Enter","code":"Enter","windowsVirtualKeyCode":13})).await;
    assert_eq!(eval(&mut ctx, "events.join(',')").await, "keydown,keyup");
}

async fn eval(ctx: &mut CdpContext, script: &str) -> Value {
    call(ctx, "Runtime.evaluate", json!({"expression":script,"returnByValue":true})).await["result"]["value"].clone()
}

#[tokio::test(flavor = "current_thread")]
async fn keyboard_activation_matches_chromium() {
    for (html, key, text, cancel, expected) in [
        ("<form><input id=t><button id=b>Go</button></form>", "Enter", "\r", "", "keydown:t, keypress:t, beforeinput:t, click:b, submit:form, keyup:t"),
        ("<form><input id=t></form>", "Enter", "\r", "", "keydown:t, keypress:t, beforeinput:t, submit:form, keyup:t"),
        ("<form><input id=t type=unknown></form>", "Enter", "\r", "", "keydown:t, keypress:t, beforeinput:t, submit:form, keyup:t"),
        ("<form><input id=t readonly><button id=b>Go</button></form>", "Enter", "\r", "", "keydown:t, keypress:t, click:b, submit:form, keyup:t"),
        ("<form><input id=t><input></form>", "Enter", "\r", "", "keydown:t, keypress:t, beforeinput:t, keyup:t"),
        ("<form><input id=t><input type=unknown></form>", "Enter", "\r", "", "keydown:t, keypress:t, beforeinput:t, keyup:t"),
        ("<button id=t>Go</button>", "Enter", "\r", "", "keydown:t, keypress:t, click:t, keyup:t"),
        ("<a id=t href='#next'>Go</a>", "Enter", "\r", "", "keydown:t, click:t, keyup:t"),
        ("<button id=t>Go</button>", " ", " ", "", "keydown:t, keypress:t, keyup:t, click:t"),
        ("<input id=t type=checkbox>", " ", " ", "", "keydown:t, keypress:t, keyup:t, click:t, input:t, change:t"),
        ("<input id=t type=radio>", " ", " ", "", "keydown:t, keypress:t, keyup:t, click:t, input:t, change:t"),
        ("<button id=t>Go</button>", " ", " ", "keypress", "keydown:t, keypress:t, keyup:t, click:t"),
        ("<button id=t>Go</button>", " ", " ", "keyup", "keydown:t, keypress:t, keyup:t"),
        ("<form><input id=t><button>Go</button></form>", "Enter", "\r", "keydown", "keydown:t, keyup:t"),
        ("<form><input id=t><button>Go</button></form>", "Enter", "\r", "keypress", "keydown:t, keypress:t, keyup:t"),
        ("<form><input id=t><button>Go</button></form>", "Enter", "\r", "beforeinput", "keydown:t, keypress:t, beforeinput:t, keyup:t"),
    ] {
        let mut ctx = CdpContext::new();
        let id = ctx.create_page();
        ctx.sessions.insert("keyboard".into(), id);
        call(&mut ctx, "Page.navigate", json!({"url":format!("data:text/html,{}", html.replace('#', "%23"))})).await;
        eval(&mut ctx, &format!("globalThis.events=[]; for (let type of ['keydown','keypress','beforeinput','click','submit','input','change','keyup']) document.addEventListener(type, e => {{ events.push(e.type+':'+(e.target.id||e.target.localName)+(e.isTrusted?'':'!')); if(e.type==='submit'||e.type==={}) e.preventDefault(); }}, true); document.getElementById('t').focus()", json!(cancel))).await;
        for phase in ["keyDown", "keyUp"] {
            call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":phase,"key":key,"text":if phase == "keyDown" {text} else {""},"windowsVirtualKeyCode":if key == "Enter" {13} else {32}})).await;
        }
        assert_eq!(eval(&mut ctx, "events.join(', ')").await, json!(expected), "{html}, {cancel}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn tab_traverses_svg_marks_and_respects_cancellation() {
    let mut ctx = CdpContext::new();
    let id = ctx.create_page();
    ctx.sessions.insert("keyboard".into(), id);
    call(&mut ctx, "Page.navigate", json!({"url": "data:text/html,<!doctype html><body></body>"})).await;
    eval(&mut ctx, r#"(() => {
        document.body.innerHTML = '<button disabled>skip</button><div inert><input></div>' +
            '<div hidden><button>skip</button></div><input type="hidden" tabindex="0">' +
            '<div style="display:none"><button>skip</button></div>' +
            '<svg><g tabindex="-1"></g><circle id="a" tabindex="0" r="5"/><rect id="b" tabindex="0" width="5" height="5"/></svg>' +
            '<button id="second" tabindex="2"></button><input id="first" tabindex="1">';
        globalThis.events = [];
        document.addEventListener('keydown', e => {
            if (globalThis.blockTab) e.preventDefault();
        });
        document.addEventListener('keyup', e => events.push([e.target.id,e.shiftKey,e.isTrusted].join('/')));
    })()"#).await;
    for (kind, modifiers, expected) in [
        ("rawKeyDown", 0, "first"), ("keyDown", 0, "second"),
        ("rawKeyDown", 0, "a"), ("keyDown", 0, "b"), ("keyDown", 8, "a"),
    ] {
        for phase in [kind, "keyUp"] {
            call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":phase,"key":"Tab","code":"Tab","modifiers":modifiers})).await;
        }
        assert_eq!(eval(&mut ctx, "document.activeElement.id").await, expected);
    }
    assert_eq!(eval(&mut ctx, "events.join(',')").await,
        "first/false/true,second/false/true,a/false/true,b/false/true,a/true/true");
    assert_eq!(eval(&mut ctx, "document.activeElement.matches(':focus-visible')").await, true);
    eval(&mut ctx, "globalThis.blockTab = true").await;
    call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":"keyDown","key":"Tab"})).await;
    assert_eq!(eval(&mut ctx, "document.activeElement.id").await, "a");
}

#[tokio::test(flavor = "current_thread")]
async fn reflected_tabindex_and_named_forms_preserve_tab_order() {
    let mut ctx = CdpContext::new();
    let id = ctx.create_page();
    ctx.sessions.insert("keyboard".into(), id);
    call(&mut ctx, "Page.navigate", json!({"url":"data:text/html,<!doctype html><body></body>"})).await;
    let defaults = eval(&mut ctx, r#"(() => {
        const forms = document.forms;
        document.body.innerHTML = '<form id="fm"><a>no href</a><svg><a></a></svg>' +
            '<button id="a">A</button><button id="b" tabindex="invalid">B</button>' +
            '<button id="c" tabindex="1">C</button><button id="d" tabindex="1">D</button></form>' +
            '<details><span></span><summary>First</summary><summary>Second</summary></details>';
        globalThis.focusedIds = [];
        forms.fm.addEventListener('focus', e => focusedIds.push(e.target.id), true);
        const link = document.createElement('link');
        link.href = '/';
        return [forms.fm === document.forms.namedItem('fm'), ...Array.from(document.querySelectorAll('a,summary'), el => el.tabIndex),
            link.tabIndex, document.createElement('frame').tabIndex, document.createElement('object').tabIndex];
    })()"#).await;
    assert_eq!(defaults, json!([true, 0, 0, 0, -1, -1, 0, 0]));
    for _ in 0..4 {
        for phase in ["rawKeyDown", "keyUp"] {
            call(&mut ctx, "Input.dispatchKeyEvent", json!({"type":phase,"key":"Tab","code":"Tab","windowsVirtualKeyCode":9})).await;
        }
    }
    assert_eq!(eval(&mut ctx, "focusedIds.join(',')").await, "c,d,a,b");
}
