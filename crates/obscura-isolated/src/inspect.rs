use super::{host, CaptureRegion, ObscuraJsRuntime, Result, Wheel};
use obscura_dom::{DomTree, NodeId};
use obscura_js::Rect;
use serde_json::{json, Value};

const VERSION: u8 = 1;
const ATTRS: [&str; 3] = ["aria-label", "aria-valuetext", "aria-valuenow"];

fn bounds(r: Rect) -> Value {
    json!({"x":r.x, "y":r.y, "width":r.width, "height":r.height})
}

fn scroll(offset: (f32, f32), limit: (f32, f32)) -> Value {
    json!({"x":offset.0, "y":offset.1, "maxX":limit.0, "maxY":limit.1})
}

fn title(dom: &DomTree, id: NodeId) -> Option<NodeId> {
    dom.find_child(id, |n| {
        n.as_element().is_some_and(|e| e.local.as_ref() == "title")
    })
}

// No JS execution, evaluation, or author-provided serialization in this path.
pub(super) fn snapshot(js: &ObscuraJsRuntime, view: CaptureRegion) -> Result<Value> {
    js.with_document_layout(|dom, render, state| {
        let mut text = Vec::new();
        let mut elements = Vec::new();
        let mut focus = Value::Null;
        let wants = |id| {
            dom.is_focused(id)
                || dom.borrow_node(id).is_some_and(|node| {
                    node.is_element()
                        && (ATTRS.iter().any(|a| node.get_attribute(a).is_some())
                            || node.get_attribute("title").is_some()
                            || title(dom, id).is_some())
                })
        };
        render.inspect_viewport(
            dom,
            state,
            wants,
            |id, rect, visible| {
                let focused = dom.is_focused(id);
                if !visible && !focused {
                    return;
                }
                let Some(node) = dom.borrow_node(id) else {
                    return;
                };
                let Some(name) = node.as_element() else {
                    return;
                };
                let tag = name.local.as_ref();
                let title = title(dom, id)
                    .map(|t| dom.text_content(t))
                    .or_else(|| node.get_attribute("title").map(str::to_owned));
                let label = node.get_attribute("aria-label");
                if focused {
                    let label = label
                        .or(title.as_deref())
                        .map(str::to_owned)
                        .unwrap_or_else(|| dom.text_content(id).trim().to_owned());
                    focus = json!({"tag":tag, "label":label, "box":bounds(rect)});
                }
                if visible
                    && (title.is_some() || ATTRS.iter().any(|a| node.get_attribute(a).is_some()))
                {
                    elements.push(json!({"tag":tag, "box":bounds(rect), "ariaLabel":label,
                    "ariaValueText":node.get_attribute("aria-valuetext"),
                    "ariaValueNow":node.get_attribute("aria-valuenow"), "title":title}));
                }
            },
            |s, r| text.push(json!({"text":s,"box":bounds(r)})),
        );
        let mut result = json!({"ok":true, "version":VERSION, "focus":focus,
            "scroll":scroll(state.root_offset(), render.document_scroll_limit()),
            "viewport":{"width":view.width, "height":view.height, "scale":view.scale}});
        result["text"] = Value::Array(text);
        result["elements"] = Value::Array(elements);
        result
    })
    .ok_or("inspection failed")
}

pub(super) fn wheel(js: &mut ObscuraJsRuntime, event: Wheel) -> Result<Value> {
    let Wheel {
        x,
        y,
        delta_x,
        delta_y,
        modifiers,
    } = event;
    if ![x, y, delta_x, delta_y].iter().all(|n| n.is_finite()) {
        return Err("invalid wheel");
    }
    let target = js
        .with_document_layout(|dom, render, state| render.hit_test(dom, state, x, y))
        .ok_or("hit test failed")?;
    let id = json!(target.map(NodeId::raw));
    let allowed = js
        .evaluate_host(&format!(
            "_host.wheel({id},{x},{y},{delta_x},{delta_y},{modifiers})"
        ))
        .map_err(|_| "wheel dispatch failed")?
        .as_bool()
        .ok_or("wheel dispatch failed")?;
    let mut ids = Vec::new();
    let mut containers = Vec::new();
    let mut remaining = (0., 0.);
    if allowed {
        remaining = (delta_x, delta_y);
        js.apply_wheel(target, &mut remaining, |id, offset, limit| {
            ids.push(id.map(NodeId::raw));
            if id.is_some() {
                containers.push(scroll(offset, limit));
            }
        })
        .ok_or("wheel scroll failed")?;
        if !ids.is_empty() {
            host(js, &format!("_host.wheelScrolled({});", json!(ids)))?;
        }
    }
    let document = js
        .with_document_layout(|_, render, state| {
            scroll(state.root_offset(), render.document_scroll_limit())
        })
        .ok_or("wheel scroll failed")?;
    Ok(
        json!({"ok":true, "version":VERSION, "scrolled":!ids.is_empty(), "prevented":!allowed,
        "remainingDeltaX":remaining.0, "remainingDeltaY":remaining.1,
        "scroll":document, "containers":containers}),
    )
}
