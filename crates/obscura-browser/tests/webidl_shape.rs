use std::sync::Arc;

use obscura_browser::{BrowserContext, Page};
use serde_json::json;

async fn page(url: &str) -> Page {
    let context = BrowserContext::with_storage_and_network("webidl-shape".into(), None, false, None, None, true);
    let mut page = Page::new("webidl-shape".into(), Arc::new(context));
    page.navigate(url).await.unwrap();
    page
}

// Web IDL 3.7 and 3.13 shapes for every interface object, namespace and Window member.
const SHAPE_WALK: &str = r#"(() => {
  // ECMA-262 and ECMA-402 globals, WebAssembly and Temporal: not Web IDL.
  const ecmascript = new Set(['Object', 'Function', 'Array', 'Number', 'Boolean', 'String', 'Symbol', 'Date',
    'Promise', 'RegExp', 'Error', 'AggregateError', 'EvalError', 'RangeError', 'ReferenceError', 'SyntaxError',
    'TypeError', 'URIError', 'SuppressedError', 'ArrayBuffer', 'SharedArrayBuffer', 'DataView', 'Map', 'Set',
    'WeakMap', 'WeakSet', 'WeakRef', 'FinalizationRegistry', 'Proxy', 'BigInt', 'Iterator', 'DisposableStack',
    'AsyncDisposableStack', 'Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array', 'Uint16Array',
    'Int32Array', 'Uint32Array', 'Float16Array', 'Float32Array', 'Float64Array', 'BigInt64Array',
    'BigUint64Array', 'Math', 'JSON', 'Reflect', 'Atomics', 'Intl', 'WebAssembly', 'Temporal', 'globalThis',
    'eval', 'isFinite', 'isNaN', 'parseFloat', 'parseInt', 'decodeURI', 'decodeURIComponent', 'encodeURI',
    'encodeURIComponent', 'escape', 'unescape']);
  // Shared by several interfaces here, so the tag is computed per instance.
  const sharedTag = new Set(['Element', 'Document']);
  // deno_core re-adds it over V8's own global on first use, with V8's attributes.
  const runtimeOwned = new Set(['queueMicrotask']);
  const bad = [];
  const fts = Function.prototype.toString;
  const shape = d => ('value' in d ? 'd' : 'a') + (d.enumerable ? 'E' : '-') + (d.configurable ? 'C' : '-') +
    ('value' in d ? (d.writable ? 'W' : '-') : '');
  const internal = k => typeof k === 'string' && (k[0] === '_' || /obscura/i.test(k) || !/^[A-Za-z][0-9A-Za-z_-]*$/.test(k));
  const checkFn = (where, fn, name, length) => {
    if (fn.name !== name) bad.push(`${where}: name ${JSON.stringify(fn.name)}`);
    if (length !== undefined && fn.length !== length) bad.push(`${where}: length ${fn.length}`);
    if (Object.prototype.hasOwnProperty.call(fn, 'prototype')) bad.push(`${where}: own prototype`);
    const text = fts.call(fn);
    if (text !== `function ${name}() { [native code] }`) bad.push(`${where}: source ${text.slice(0, 60)}`);
  };
  const keyName = k => typeof k === 'symbol' ? `[${k.description}]` : k;
  const member = (where, holder, key, partner) => {
    if (internal(key)) return;
    const d = Object.getOwnPropertyDescriptor(holder, key);
    const at = `${where}.${keyName(key)}`;
    if (typeof key === 'symbol') {
      if (key === Symbol.iterator || key === Symbol.asyncIterator) {
        if (shape(d) !== 'd-CW') bad.push(`${at}: ${shape(d)}`);
      } else if (key === Symbol.unscopables && shape(d) !== 'd-C-') bad.push(`${at}: ${shape(d)}`);
      return;
    }
    if (!('value' in d)) {
      if (!d.enumerable) bad.push(`${at}: ${shape(d)}`);
      if (d.get) checkFn(`${at} getter`, d.get, `get ${key}`, 0);
      if (d.set) checkFn(`${at} setter`, d.set, `set ${key}`, 1);
    } else if (typeof d.value === 'function') {
      if (shape(d) !== 'dECW') bad.push(`${at}: ${shape(d)}`);
      checkFn(at, d.value, key);
    } else if (typeof d.value === 'number') {
      if (shape(d) !== 'dE--') bad.push(`${at}: ${shape(d)}`);
      if (partner && !Object.prototype.hasOwnProperty.call(partner, key)) bad.push(`${at}: constant missing on the other side`);
    }
  };
  const shaped = new Set();
  for (const name of Object.getOwnPropertyNames(globalThis)) {
    if (internal(name) || ecmascript.has(name) || runtimeOwned.has(name)) continue;
    const g = Object.getOwnPropertyDescriptor(globalThis, name);
    const value = g.value;
    const pd = typeof value === 'function' && Object.getOwnPropertyDescriptor(value, 'prototype');
    if (pd && pd.value && (/^[A-Z]/.test(name) || !pd.writable)) {
      if (shape(g) !== 'd-CW') bad.push(`window.${name}: ${shape(g)}`);
      if (pd.writable || pd.enumerable || pd.configurable) bad.push(`${name}.prototype: ${shape(pd)}`);
      const P = pd.value;
      if (P.constructor !== value || shaped.has(P)) continue;
      shaped.add(P);
      const id = value.name;
      if (fts.call(value) !== `function ${id}() { [native code] }`) bad.push(`${name}: source`);
      for (const key of Reflect.ownKeys(value)) {
        if (key !== 'length' && key !== 'name' && key !== 'prototype') member(id, value, key, P);
      }
      for (const key of Reflect.ownKeys(P)) {
        if (key === 'constructor') {
          if (shape(Object.getOwnPropertyDescriptor(P, key)) !== 'd-CW') bad.push(`${id}.prototype.constructor`);
        } else if (key !== Symbol.toStringTag) {
          member(`${id}.prototype`, P, key, Object.prototype.hasOwnProperty.call(value, key) ? value : null);
        }
      }
      const tag = Object.getOwnPropertyDescriptor(P, Symbol.toStringTag);
      if (!sharedTag.has(id) && (!tag || shape(tag) !== 'd-C-' || tag.value !== id)) bad.push(`${id}.prototype[toStringTag]: ${tag ? shape(tag) + ' ' + tag.value : 'missing'}`);
    } else if (value && typeof value === 'object' && Object.getPrototypeOf(value) === Object.prototype && /^[A-Z]|^console$/.test(name)) {
      if (shape(g) !== 'd-CW') bad.push(`window.${name}: ${shape(g)}`);
      for (const key of Object.getOwnPropertyNames(value)) member(name, value, key, null);
      const tag = Object.getOwnPropertyDescriptor(value, Symbol.toStringTag);
      if (!tag || shape(tag) !== 'd-C-' || tag.value !== name) bad.push(`${name}[toStringTag]`);
    } else if (typeof value === 'function') {
      member('window', globalThis, name, null);
    } else if (!('value' in g)) {
      member('window', globalThis, name, null);
    }
  }
  return { checked: shaped.size, bad };
})()"#;

#[tokio::test(flavor = "current_thread")]
async fn every_platform_interface_has_the_web_idl_shape() {
    let mut page = page("data:text/html,<p>shape</p><iframe></iframe>").await;
    let result = page.evaluate(SHAPE_WALK);
    let checked = result["checked"].as_u64().unwrap();
    assert!(checked > 300, "walk reached only {checked} interfaces");
    assert_eq!(result["bad"], json!([]));
}

#[tokio::test(flavor = "current_thread")]
async fn frame_realms_have_the_web_idl_shape() {
    let mut page = page("data:text/html,<iframe></iframe>").await;
    let walk = format!("document.querySelector('iframe').contentWindow.eval({})", serde_json::to_string(SHAPE_WALK).unwrap());
    let result = page.evaluate(&walk);
    assert!(result["checked"].as_u64().unwrap() > 300);
    assert_eq!(result["bad"], json!([]));
}

// Expected values are the results of the same expressions in Chrome 152.
#[tokio::test(flavor = "current_thread")]
async fn function_to_string_is_not_observable() {
    let mut page = page("data:text/html,<p>x</p>").await;
    let result = page.evaluate(r#"(() => {
        const fts = Function.prototype.toString;
        const caught = f => { try { return f(); } catch (e) { return e.constructor.name + ': ' + e.message; } };
        class Sub extends EventTarget { addEventListener(a) { return a; } }
        const cloneNode = Node.prototype.cloneNode;
        Object.defineProperty(cloneNode, 'name', { value: 'renamed', configurable: true });
        return [
            fts.toString(),
            fts.call(fts),
            fts.name + '/' + fts.length + '/' + Reflect.ownKeys(fts).join(),
            caught(() => new fts()),
            caught(() => fts.call({})),
            fts.call(new Proxy(alert, {})),
            alert.bind(null).toString(),
            fts.call(Sub.prototype.addEventListener),
            fts.call(Sub.prototype.dispatchEvent),
            fts.call(cloneNode),
            fts.call(Object.getOwnPropertyDescriptor(Document.prototype, 'title').get),
            fts.call(Object.getOwnPropertyDescriptor(Document.prototype, 'title').set),
            caught(() => new alert()),
            caught(() => new Node.prototype.contains()),
            String(atob),
        ];
    })()"#);
    assert_eq!(result, json!([
        "function toString() { [native code] }",
        "function toString() { [native code] }",
        "toString/0/length,name",
        "TypeError: fts is not a constructor",
        "TypeError: Function.prototype.toString requires that 'this' be a Function",
        "function () { [native code] }",
        "function () { [native code] }",
        "addEventListener(a) { return a; }",
        "function dispatchEvent() { [native code] }",
        "function cloneNode() { [native code] }",
        "function get title() { [native code] }",
        "function set title() { [native code] }",
        "TypeError: alert is not a constructor",
        "TypeError: Node.prototype.contains is not a constructor",
        "function atob() { [native code] }",
    ]));
}

#[tokio::test(flavor = "current_thread")]
async fn function_to_string_crosses_frame_realms() {
    let mut page = page("data:text/html,<iframe></iframe>").await;
    let result = page.evaluate(r#"(() => {
        const child = document.querySelector('iframe').contentWindow;
        const fts = Function.prototype.toString;
        return [
            child.Function.prototype.toString.call(alert),
            child.Function.prototype.toString.call(Object.getOwnPropertyDescriptor(Node.prototype, 'nodeName').get),
            fts.call(child.alert),
            fts.call(child.Node),
            fts.call(child.Function.prototype.toString),
            child.Function.prototype.toString === fts,
        ];
    })()"#);
    assert_eq!(result, json!([
        "function alert() { [native code] }",
        "function get nodeName() { [native code] }",
        "function alert() { [native code] }",
        "function Node() { [native code] }",
        "function toString() { [native code] }",
        false,
    ]));
}

#[tokio::test(flavor = "current_thread")]
async fn enumeration_sees_operations_attributes_and_constants() {
    let mut page = page("data:text/html,<p>x</p>").await;
    let result = page.evaluate(r#"(() => {
        const inherited = o => { const keys = []; for (const k in o) keys.push(k); return keys; };
        return [
            Object.keys(MutationObserver.prototype).sort(),
            inherited(new AbortController()).includes('abort'),
            Object.prototype.toString.call(new AbortController()),
            Object.prototype.toString.call(CSS),
            Object.keys(Node.prototype).includes('ELEMENT_NODE'),
            Object.keys(Node).includes('ELEMENT_NODE'),
            Object.getOwnPropertyDescriptor(window, 'Node').enumerable,
            Object.keys(window).includes('Node'),
            Object.getOwnPropertyDescriptor(Image, 'prototype').writable,
            Image.prototype === HTMLImageElement.prototype,
        ];
    })()"#);
    assert_eq!(result, json!([
        ["disconnect", "observe", "takeRecords"], true, "[object AbortController]", "[object CSS]",
        true, true, false, false, false, true,
    ]));
}

#[tokio::test(flavor = "current_thread")]
async fn function_to_string_calls_nothing_a_page_can_replace() {
    let mut page = page("data:text/html,<p>x</p>").await;
    let result = page.evaluate(r#"(() => {
        const frame = document.createElement('iframe');
        document.body.appendChild(frame);
        const calls = [];
        const patch = (object, key) => {
            const original = object[key];
            object[key] = function (...args) { calls[calls.length] = key; return Reflect.apply(original, this, args); };
            return () => { object[key] = original; };
        };
        const restore = [
            patch(WeakRef.prototype, 'deref'), patch(WeakMap.prototype, 'get'), patch(WeakMap.prototype, 'has'),
            patch(Function.prototype, 'call'), patch(Function.prototype, 'apply'), patch(Array.prototype, 'push'),
            patch(RegExp.prototype, 'exec'), patch(RegExp.prototype, 'test'),
        ];
        const texts = [String(function user() {}), String(alert), String(Object.getOwnPropertyDescriptor(Node.prototype, 'nodeName').get)];
        texts[texts.length] = frame.contentWindow.Function.prototype.toString.call(alert);
        for (let i = 0; i < restore.length; i++) restore[i]();
        return [texts, calls];
    })()"#);
    assert_eq!(result, json!([[
        "function user() {}",
        "function alert() { [native code] }",
        "function get nodeName() { [native code] }",
        "function alert() { [native code] }",
    ], []]));
}

#[tokio::test(flavor = "current_thread")]
async fn functions_of_platform_instances_print_as_native() {
    let mut page = page("data:text/html,<p>x</p>").await;
    let result = page.evaluate(r#"(() => [
        String(navigator.permissions.query),
        String(console.log),
        String(CSS.px),
        CSS.px.name,
        Object.prototype.toString.call(console),
    ])()"#);
    assert_eq!(result, json!([
        "function query() { [native code] }",
        "function log() { [native code] }",
        "function px() { [native code] }",
        "px",
        "[object console]",
    ]));
}

#[tokio::test(flavor = "current_thread")]
async fn error_names_keep_the_ecmascript_attributes() {
    let mut page = page("data:text/html,<p>x</p>").await;
    let result = page.evaluate(r#"[Error, TypeError, RangeError, SyntaxError].map(E => {
        const d = Object.getOwnPropertyDescriptor(E.prototype, 'name');
        return [d.value, d.writable, d.enumerable, d.configurable];
    })"#);
    assert_eq!(result, json!([
        ["Error", true, false, true], ["TypeError", true, false, true],
        ["RangeError", true, false, true], ["SyntaxError", true, false, true],
    ]));
}
