use serde_json::{json, Value};

use crate::dispatch::CdpContext;

/// Embed a string as a JS string literal (double-quoted, with backslash,
/// quotes, and control characters escaped) for interpolation into generated
/// KeyboardEvent scripts. A plain `replace('\'', ...)` misses newline / NUL /
/// U+2028-29, which terminate the literal and silently drop the event.
fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

fn keypress_js(key: &str, code: &str, text: &str, alt_key: bool, ctrl_key: bool, meta_key: bool, shift_key: bool) -> String {
    let char_code = text.chars().next().unwrap_or('\0') as u32;
    format!(
        "(function() {{ var target = document.activeElement || document.body; var evt = _host.__obscura_markTrusted(new KeyboardEvent('keypress', {{bubbles:true,cancelable:true,composed:true,key:{key},code:{code},keyCode:{char_code},which:{char_code},charCode:{char_code},altKey:{alt_key},ctrlKey:{ctrl_key},metaKey:{meta_key},shiftKey:{shift_key}}})); return _host.__obscura_dispatchDomEvent(target, evt); }})()",
        key = js_str(key), code = js_str(code),
    )
}

// Insert `text` at the caret, replacing any non-collapsed selection the way a
// real browser does when you type over selected text (for example after a
// triple-click select-all). selectionStart is null during ordinary typing, so
// the legacy append path is kept when no selection is tracked.
//
// The text is embedded as a JSON string literal rather than escaped by hand
// into single quotes. JSON string syntax is a subset of JavaScript's, so this
// covers the quote and the backslash of issue #433 and the control characters
// they left out: a newline inside a single-quoted literal is a syntax error,
// so the whole snippet was dropped and nothing was inserted. obscura-mcp
// already builds its typing snippet this way.
fn insert_text_js(text: &str, ime_commit: bool) -> String {
    let literal = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        "(function() {{\
            var t = document.activeElement;\
            if (!t || (t.localName !== 'input' && t.localName !== 'textarea')) return;\
            if (t.localName === 'input' && !['text','search','tel','url','email','password','number'].includes(_host.__obscura_inputType(t))) return;\
            if (_host.__obscura_isDisabled(t)) return;\
            if (!{ime_commit} && t.hasAttribute('readonly')) return;\
            var ins = {text};\
            var commitStart = {ime_commit} ? t.selectionStart : null;\
            if ({ime_commit} && commitStart == null) commitStart = _host.__obscura_fieldText(t).length;\
            var before = _host.__obscura_markTrusted(new InputEvent('beforeinput', {{bubbles:true,composed:true,cancelable:true,data:ins,inputType:'insertText'}}));\
            if (!_host.__obscura_dispatchDomEvent(t, before)) return;\
            if (t.hasAttribute('readonly') || _host.__obscura_isDisabled(t)) return;\
            var v = _host.__obscura_fieldText(t);\
            var s = t.selectionStart, e = t.selectionEnd;\
            if (s == null) {{\
                _host.__obscura_setFieldValue(t, 'value', v + ins);\
            }} else {{\
                s = Math.max(0, Math.min(s, v.length));\
                e = (e == null) ? s : Math.max(0, Math.min(e, v.length));\
                var lo = Math.min(s, e), hi = Math.max(s, e);\
                _host.__obscura_setFieldValue(t, 'value', v.slice(0, lo) + ins + v.slice(hi));\
                var caret = Math.max(0, Math.min((commitStart == null ? lo : commitStart) + ins.length, t.value.length));\
                t.setSelectionRange(caret, caret);\
            }}\
            _host.__obscura_dispatchDomEvent(t, _host.__obscura_markTrusted(new InputEvent('input', {{bubbles:true,composed:true,data:ins,inputType:'insertText'}})));\
        }})()",
        text = literal,
    )
}

// Backspace deletes the selected range when there is one, so the common
// "triple-click to select-all, then Backspace to clear" pattern works. With a
// collapsed caret it removes the character before the caret, and with no
// selection tracked it falls back to trimming the last character (legacy).
const BACKSPACE_JS: &str = "(function() {\
    var t = document.activeElement;\
    if (!t || (t.localName !== 'input' && t.localName !== 'textarea')) return;\
    if (t.hasAttribute('readonly')) return;\
    var v = _host.__obscura_fieldText(t);\
    var s = t.selectionStart, e = t.selectionEnd;\
    function backCount(str, p) {\
        if (p >= 2) {\
            var low = str.charCodeAt(p - 1), high = str.charCodeAt(p - 2);\
            if (low >= 0xDC00 && low <= 0xDFFF && high >= 0xD800 && high <= 0xDBFF) return 2;\
        }\
        return 1;\
    }\
    if (s == null) {\
        var n = backCount(v, v.length);\
        _host.__obscura_setFieldValue(t, 'value', v.slice(0, v.length - n));\
    } else {\
        s = Math.max(0, Math.min(s, v.length));\
        e = (e == null) ? s : Math.max(0, Math.min(e, v.length));\
        if (s !== e) {\
            var lo = Math.min(s, e), hi = Math.max(s, e);\
            _host.__obscura_setFieldValue(t, 'value', v.slice(0, lo) + v.slice(hi));\
            t.setSelectionRange(lo, lo);\
        } else if (s > 0) {\
            var d = backCount(v, s);\
            _host.__obscura_setFieldValue(t, 'value', v.slice(0, s - d) + v.slice(s));\
            t.setSelectionRange(s - d, s - d);\
        }\
    }\
    _host.__obscura_dispatchDomEvent(t, _host.__obscura_markTrusted(new Event('input', {bubbles:true})));\
})()";

const DELETE_JS: &str = "(function() {\
    var t = document.activeElement;\
    if (!t || (t.localName !== 'input' && t.localName !== 'textarea')) return;\
    if (t.hasAttribute('readonly')) return;\
    var v = _host.__obscura_fieldText(t);\
    var s = t.selectionStart, e = t.selectionEnd;\
    if (s == null) return;\
    s = Math.max(0, Math.min(s, v.length));\
    e = (e == null) ? s : Math.max(0, Math.min(e, v.length));\
    var lo = Math.min(s, e), hi = Math.max(s, e);\
    if (lo === hi) hi = Math.min(v.length, hi + 1);\
    if (lo === hi) return;\
    _host.__obscura_setFieldValue(t, 'value', v.slice(0, lo) + v.slice(hi));\
    t.setSelectionRange(lo, lo);\
    _host.__obscura_dispatchDomEvent(t, _host.__obscura_markTrusted(new Event('input', {bubbles:true})));\
})()";

fn modifier_flags(modifiers: u64) -> (bool, bool, bool, bool) {
    // CDP Input.Modifier: Alt=1, Ctrl=2, Meta=4, Shift=8.
    (
        modifiers & 1 != 0,
        modifiers & 2 != 0,
        modifiers & 4 != 0,
        modifiers & 8 != 0,
    )
}

pub async fn handle(
    method: &str,
    params: &Value,
    ctx: &mut CdpContext,
    session_id: &Option<String>,
) -> Result<Value, String> {
    match method {
        "dispatchMouseEvent" => {
            let event_type = params.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let x = params.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let y = params.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if matches!(event_type, "mouseMoved" | "mousePressed" | "mouseReleased") {
                let moved_frame = if let Some(page) = ctx.get_session_page_mut(session_id) {
                    page.evaluate_host(&format!("_host.input({params})"));
                    // Document navigation runs after the input acknowledgement.
                    // Same-document routing still needs a frame notification.
                    if event_type == "mouseReleased" && !page.has_pending_navigation() && page.sync_virtual_url() {
                        Some((page.frame_id.clone(), page.url_string()))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some((frame_id, url)) = moved_frame {
                    crate::domains::page::emit_same_document_navigation(ctx, session_id, &frame_id, &url);
                }
            } else if event_type == "mouseWheel" {
                let modifiers = params.get("modifiers").and_then(|v| v.as_u64()).unwrap_or(0);
                let (alt_key, ctrl_key, meta_key, shift_key) = modifier_flags(modifiers);
                let delta_x = params.get("deltaX").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let delta_y = params.get("deltaY").and_then(|v| v.as_f64()).unwrap_or(0.0);
                if let Some(page) = ctx.get_session_page_mut(session_id) {
                    let code = format!(
                        "(function() {{\
                            var target = (document.elementFromPoint && document.elementFromPoint({x},{y})) || document.body || document.documentElement;\
                            if (!target) return;\
                            var wheel = _host.__obscura_markTrusted(new WheelEvent('wheel', {{bubbles:true,cancelable:true,view:globalThis,clientX:{x},clientY:{y},deltaX:{delta_x},deltaY:{delta_y},deltaMode:0,altKey:{alt_key},ctrlKey:{ctrl_key},metaKey:{meta_key},shiftKey:{shift_key}}}));\
                            if (!_host.__obscura_dispatchDomEvent(target, wheel)) return;\
                            var dx = {delta_x}, dy = {delta_y};\
                            var root = document.scrollingElement || document.documentElement || document.body;\
                            var scrollTarget = null;\
                            var el = target;\
                            while (el && el.nodeType === 1 && el !== root && el !== document.body && el !== document.documentElement) {{\
                                var maxX = Math.max(0, (el.scrollWidth || 0) - (el.clientWidth || 0));\
                                var maxY = Math.max(0, (el.scrollHeight || 0) - (el.clientHeight || 0));\
                                var style = null;\
                                try {{ style = getComputedStyle(el); }} catch (_e) {{}}\
                                var ox = style ? (style.overflowX || style.overflow || '') : '';\
                                var oy = style ? (style.overflowY || style.overflow || '') : '';\
                                var allowX = ox === 'auto' || ox === 'scroll' || ox === 'overlay';\
                                var allowY = oy === 'auto' || oy === 'scroll' || oy === 'overlay';\
                                var consumesX = allowX && ((dx > 0 && el.scrollLeft < maxX) || (dx < 0 && el.scrollLeft > 0));\
                                var consumesY = allowY && ((dy > 0 && el.scrollTop < maxY) || (dy < 0 && el.scrollTop > 0));\
                                if (consumesX || consumesY) {{ scrollTarget = el; break; }}\
                                el = el.parentElement;\
                            }}\
                            if (!scrollTarget) scrollTarget = root;\
                            if (scrollTarget === root && root && typeof root.scrollBy === 'function') {{\
                                var beforeX = root.scrollLeft, beforeY = root.scrollTop;\
                                root.scrollBy(dx, dy);\
                                if (root.scrollLeft !== beforeX || root.scrollTop !== beforeY) setTimeout(function() {{\
                                    try {{ document.dispatchEvent(new Event('scroll', {{bubbles:false}})); }} catch (_e) {{}}\
                                    try {{ globalThis.dispatchEvent(new Event('scroll', {{bubbles:false}})); }} catch (_e) {{}}\
                                }}, 0);\
                            }} else if (scrollTarget && typeof scrollTarget.scrollBy === 'function') scrollTarget.scrollBy(dx, dy);\
                        }})()",
                        x = x,
                        y = y,
                        delta_x = delta_x,
                        delta_y = delta_y,
                        alt_key = alt_key,
                        ctrl_key = ctrl_key,
                        meta_key = meta_key,
                        shift_key = shift_key,
                    );
                    page.evaluate_host(&code);
                }
            }

            Ok(json!({}))
        }
        // Chrome's Input.insertText: Playwright's fill() focuses the field in
        // page and then types the whole value through this one call (#577).
        "insertText" => {
            let text = params.get("text").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(page) = ctx.get_session_page_mut(session_id) {
                // IME commits snapshot the final caret before beforeinput.
                // Keyboard insertion instead follows the handler's selection.
                page.evaluate_host(&insert_text_js(text, true));
            }
            Ok(json!({}))
        }
        "dispatchKeyEvent" => {
            let event_type = params.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let modifiers = params.get("modifiers").and_then(|v| v.as_u64()).unwrap_or(0);
            let (alt_key, ctrl_key, meta_key, shift_key) = modifier_flags(modifiers);
            let key = params.get("key").and_then(|v| v.as_str()).unwrap_or("");
            let code = params.get("code").and_then(|v| v.as_str()).unwrap_or("");
            let text = params.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let virtual_key_code = params
                .get("windowsVirtualKeyCode")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);

            if let Some(page) = ctx.get_session_page_mut(session_id) {
                if matches!(event_type, "keyDown" | "rawKeyDown" | "keyUp")
                    && (key == "Tab" || code == "Tab" || virtual_key_code == 9)
                {
                    page.evaluate_host(&format!("_host.input({params})"));
                    return Ok(json!({}));
                }
                match event_type {
                    "keyDown" | "rawKeyDown" => {
                        let js = format!(
                            "(function() {{\
                                var target = document.activeElement || document.body;\
                                if ({key} === ' ') _host.__obscura_spaceActivation = null;\
                                var evt = _host.__obscura_markTrusted(new KeyboardEvent('keydown', {{bubbles:true,cancelable:true,composed:true,key:{key},code:{code},keyCode:{virtual_key_code},which:{virtual_key_code},altKey:{alt_key},ctrlKey:{ctrl_key},metaKey:{meta_key},shiftKey:{shift_key}}}));\
                                _host.__obscura_keyCanceled = !_host.__obscura_dispatchDomEvent(target, evt);\
                                return !_host.__obscura_keyCanceled;\
                            }})()",
                            // Escape backslash BEFORE single-quote (as the text
                            // path below does) so a key like "\" — Chrome's
                            // backslash key — doesn't escape the closing quote
                            // and produce a syntax error that drops the event.
                            key = js_str(key),
                            code = js_str(code),
                            virtual_key_code = virtual_key_code,
                        );
                        if page.evaluate_host(&js).as_bool() == Some(false) {
                            return Ok(json!({}));
                        }

                        let is_link_enter = key == "Enter" && page.evaluate_host("!!(document.activeElement && document.activeElement.localName === 'a' && document.activeElement.hasAttribute('href'))").as_bool() == Some(true);
                        // Link Enter and the Space pressed state are keydown
                        // defaults, including for rawKeyDown.
                        if is_link_enter {
                            page.evaluate_host("_host.__obscura_keyDefault(document.activeElement, 'Enter', 'down')");
                        } else if key == " " {
                            page.evaluate_host("_host.__obscura_keyDefault(document.activeElement, ' ', 'down')");
                        }
                        if event_type == "rawKeyDown" {
                            if key == "Backspace" { page.evaluate_host(BACKSPACE_JS); }
                            if key == "Delete" { page.evaluate_host(DELETE_JS); }
                            return Ok(json!({}));
                        }
                        let character = text;
                        if !character.is_empty() && !is_link_enter {
                            let js = keypress_js(key, code, character, alt_key, ctrl_key, meta_key, shift_key);
                            if page.evaluate_host(&js).as_bool() == Some(false) {
                                return Ok(json!({}));
                            }
                        }
                        if !text.is_empty() && text != "\r" && text != "\n" {
                            page.evaluate_host(&insert_text_js(text, false));
                        }
                        if key == "Enter" && !text.is_empty() && !is_link_enter {
                            page.evaluate_host("_host.__obscura_keyDefault(document.activeElement, 'Enter', 'down')");
                        }

                        if key == "Backspace" {
                            page.evaluate_host(BACKSPACE_JS);
                        }

                        if key == "Delete" {
                            page.evaluate_host(DELETE_JS);
                        }
                    }
                    "keyUp" => {
                        let js = format!(
                            "(function() {{\
                                var target = document.activeElement || document.body;\
                                var evt = _host.__obscura_markTrusted(new KeyboardEvent('keyup', {{bubbles:true,cancelable:true,composed:true,key:{key},code:{code},keyCode:{virtual_key_code},which:{virtual_key_code},altKey:{alt_key},ctrlKey:{ctrl_key},metaKey:{meta_key},shiftKey:{shift_key}}}));\
                                var allowed = _host.__obscura_dispatchDomEvent(target, evt);\
                                if (allowed) _host.__obscura_keyDefault(target, {key}, 'up');\
                                else _host.__obscura_spaceActivation = null;\
                                _host.__obscura_keyCanceled = false;\
                            }})()",
                            key = js_str(key),
                            code = js_str(code),
                            virtual_key_code = virtual_key_code,
                        );
                        page.evaluate_host(&js);
                    }
                    "char" => {
                        if !text.is_empty() && page.evaluate_host("!_host.__obscura_keyCanceled").as_bool() == Some(true) {
                            let is_link_enter = (text == "\r" || text == "\n") && page.evaluate_host("!!(document.activeElement && document.activeElement.localName === 'a' && document.activeElement.hasAttribute('href'))").as_bool() == Some(true);
                            if !is_link_enter {
                                let js = keypress_js(key, code, text, alt_key, ctrl_key, meta_key, shift_key);
                                if page.evaluate_host(&js).as_bool() != Some(false) {
                                    if text == "\r" || text == "\n" {
                                        page.evaluate_host("_host.__obscura_keyDefault(document.activeElement, 'Enter', 'down')");
                                    } else {
                                        page.evaluate_host(&insert_text_js(text, false));
                                    }
                                }
                            }
                            page.settle(50).await;
                        }
                    }
                    _ => {}
                }
            }

            Ok(json!({}))
        }
        "dispatchTouchEvent" => Ok(json!({})),
        "setIgnoreInputEvents" => Ok(json!({})),
        _ => Err(format!("Unknown Input method: {}", method)),
    }
}

#[cfg(test)]
mod tests {
    use super::js_str;

    // SEC-501 / #819 — key/code are embedded via js_str; it must escape control
    // characters (newline/CR/tab/NUL/U+2028-29), not just backslash and quote,
    // so a control char cannot terminate the literal and drop the event.
    #[test]
    fn js_str_escapes_control_characters() {
        let lit = js_str("a\nb\r\t'c\\d\"e");
        assert!(
            !lit.contains('\n') && !lit.contains('\r') && !lit.contains('\t'),
            "control characters must be escaped, not left raw: {lit:?}"
        );
        // The result must be a valid JS/JSON string literal that round-trips.
        let decoded: String =
            serde_json::from_str(&lit).expect("the literal must be valid JSON");
        assert_eq!(decoded, "a\nb\r\t'c\\d\"e");
    }
}
