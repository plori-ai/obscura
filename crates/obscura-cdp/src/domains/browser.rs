use serde_json::{json, Value};

/// The `Browser.getVersion` result: the engine identity and the user agent the
/// browser was started with.
pub(crate) fn version(user_agent: &str) -> Value {
    json!({
        "protocolVersion": "1.3",
        "product": obscura_net::identity::identity().product(),
        "revision": "@0000000000000000000000000000000000000000",
        "userAgent": user_agent,
        "jsVersion": obscura_js::v8_version(),
    })
}

pub async fn handle(method: &str, _params: &Value, user_agent: &str) -> Result<Value, String> {
    match method {
        "getVersion" => Ok(version(user_agent)),
        "close" => {
            Ok(json!({}))
        }
        "getWindowForTarget" => Ok(json!({
            "windowId": 1,
            "bounds": {
                "left": 0,
                "top": 0,
                "width": 1280,
                "height": 720,
                "windowState": "normal",
            }
        })),
        "setDownloadBehavior" => Ok(json!({})),
        "getWindowBounds" => Ok(json!({
            "bounds": { "left": 0, "top": 0, "width": 1280, "height": 720, "windowState": "normal" }
        })),
        // No-op acks for window-management methods Playwright sends during
        // page setup. We don't model real OS windows, but answering with {}
        // lets the client's setup sequence complete instead of tearing down
        // the page on an unknown-method error.
        "setWindowBounds" => Ok(json!({})),
        // Playwright grants permissions (geolocation, notifications, ...) per
        // browser context during setup. obscura does not gate any API on a
        // permission grant today, so the honest answer is to accept and
        // remember nothing; an unknown-method error would abort the client's
        // whole context initialization.
        "grantPermissions" | "resetPermissions" => Ok(json!({})),
        _ => Err(format!("Unknown Browser method: {}", method)),
    }
}
