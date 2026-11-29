use std::sync::Arc;

use serde_json::{json, Value};

use obscura_net::CookieJar;

use crate::cookie_params::{parse_cdp_cookie, parse_delete_cookies_params};
use crate::dispatch::CdpContext;

const SESSION_COOKIE_EXPIRES: i64 = -1;
const DEFAULT_SECURE_PORT: u16 = 443;
const DEFAULT_INSECURE_PORT: u16 = 80;
const SOURCE_SCHEME_SECURE: &str = "Secure";
const SOURCE_SCHEME_NONSECURE: &str = "NonSecure";
const DEFAULT_SAME_SITE: &str = "Lax";

// Resolve the cookie jar for a Network request: prefer the session's page jar,
// fall back to the default browser context. Puppeteer and Playwright both call
// Network.setCookie/getCookies/deleteCookies BEFORE attaching to a target —
// requiring a session would break those flows (Storage.* already mirrors this).
fn cookie_jar_for<'a>(ctx: &'a CdpContext, session_id: &Option<String>) -> &'a Arc<CookieJar> {
    ctx.get_session_page(session_id)
        .map(|p| &p.context.cookie_jar)
        .unwrap_or(&ctx.default_context.cookie_jar)
}

fn require_unthrottled(params: &Value) -> Result<(), String> {
    let latency = params.get("latency").and_then(Value::as_f64).unwrap_or(0.0);
    let download = params.get("downloadThroughput").and_then(Value::as_f64).unwrap_or(-1.0);
    let upload = params.get("uploadThroughput").and_then(Value::as_f64).unwrap_or(-1.0);
    if latency != 0.0 || download != -1.0 || upload != -1.0 {
        return Err("Network throughput and latency emulation are not implemented".into());
    }
    Ok(())
}

pub async fn handle(
    method: &str,
    params: &Value,
    ctx: &mut CdpContext,
    session_id: &Option<String>,
) -> Result<Value, String> {
    match method {
        "enable" => {
            if let Some(session) = session_id {
                ctx.network_enabled_sessions.insert(session.clone());
                if let Some(page_id) = ctx.sessions.get(session).cloned() {
                    if let Some(page) = ctx.get_page_mut(&page_id) { page.set_network_reporting_enabled(true); }
                }
            }
            Ok(json!({}))
        }
        "disable" => {
            if let Some(session) = session_id { ctx.network_enabled_sessions.remove(session); }
            if let Some(page_id) = session_id.as_ref().and_then(|session| ctx.sessions.get(session)).cloned() {
                let enabled = ctx.network_enabled_sessions.iter().any(|session| ctx.sessions.get(session) == Some(&page_id));
                if let Some(page) = ctx.get_page_mut(&page_id) { page.set_network_reporting_enabled(enabled); }
            }
            if let Some(page) = ctx.get_session_page_mut(session_id) {
                page.clear_response_bodies();
            } else {
                for page in &mut ctx.pages {
                    page.clear_response_bodies();
                }
            }
            Ok(json!({}))
        }
        "setExtraHTTPHeaders" => {
            let headers = params.get("headers").and_then(|v| v.as_object());
            let page_id = session_id.as_ref().and_then(|session| ctx.sessions.get(session)).cloned();
            if let Some(page) = page_id.as_deref().and_then(|page_id| ctx.get_page_mut(page_id)) {
                if let Some(headers) = headers {
                    let header_map: std::collections::HashMap<String, String> = headers
                        .iter()
                        .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                        .collect();
                    page.set_cdp_extra_headers(header_map.clone());
                    #[cfg(feature = "stealth")]
                    if let Some(stealth) = &page.stealth_client {
                        stealth.set_extra_headers(header_map.clone()).await;
                    }
                    page.http_client.set_extra_headers(header_map).await;
                }
            }
            Ok(json!({}))
        }
        "setUserAgentOverride" => {
            let ua = params.get("userAgent").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(page) = ctx.get_session_page_mut(session_id) {
                page.set_user_agent_override(
                    ua,
                    params.get("acceptLanguage").and_then(|v| v.as_str()),
                    params.get("platform").and_then(|v| v.as_str()),
                    params.get("userAgentMetadata"),
                ).await;
            }
            Ok(json!({}))
        }
        "getCookies" | "getAllCookies" => {
            let cookies = cookie_jar_for(ctx, session_id).get_all_cookies();
            let cdp_cookies: Vec<Value> = cookies.iter().map(cookie_info_to_cdp_json).collect();
            Ok(json!({ "cookies": cdp_cookies }))
        }
        "setCookie" => {
            let cookie = parse_cdp_cookie(params)
                .ok_or("setCookie: missing required name/domain (or url)")?;
            cookie_jar_for(ctx, session_id)
                .set_cookies_from_cdp_with_scope([(cookie.cookie, cookie.host_only)]);
            Ok(json!({ "success": true }))
        }
        "setCookies" => {
            if let Some(cookies) = params.get("cookies").and_then(|v| v.as_array()) {
                let parsed: Vec<_> = cookies.iter().filter_map(parse_cdp_cookie).collect();
                cookie_jar_for(ctx, session_id).set_cookies_from_cdp_with_scope(
                    parsed
                        .into_iter()
                        .map(|cookie| (cookie.cookie, cookie.host_only)),
                );
            }
            Ok(json!({}))
        }
        "deleteCookies" => {
            if let Some(filter) = parse_delete_cookies_params(params) {
                cookie_jar_for(ctx, session_id).delete_cookies_filtered(
                    &filter.name,
                    &filter.domain,
                    filter.path.as_deref(),
                );
            }
            Ok(json!({}))
        }
        "clearBrowserCookies" => {
            cookie_jar_for(ctx, session_id).clear();
            Ok(json!({}))
        }
        "setCacheDisabled" => {
            let disabled = params.get("cacheDisabled").and_then(Value::as_bool).ok_or("cacheDisabled required")?;
            let page = ctx.get_session_page(session_id).ok_or("No page")?;
            page.network_cache_disabled.store(disabled, std::sync::atomic::Ordering::Relaxed);
            Ok(json!({}))
        }
        "emulateNetworkConditions" => {
            let offline = params.get("offline").and_then(Value::as_bool).ok_or("offline required")?;
            require_unthrottled(params)?;
            let page = ctx.get_session_page_mut(session_id).ok_or("No page")?;
            page.set_network_offline(offline);
            Ok(json!({}))
        }
        "overrideNetworkState" => {
            let offline = params.get("offline").and_then(Value::as_bool).ok_or("offline required")?;
            require_unthrottled(params)?;
            let page = ctx.get_session_page_mut(session_id).ok_or("No page")?;
            page.set_navigator_offline(offline);
            Ok(json!({}))
        }
        "emulateNetworkConditionsByRule" => {
            let rules = params.get("matchedNetworkConditions").and_then(Value::as_array).ok_or("matchedNetworkConditions required")?;
            if rules.len() > 1 || rules.first().is_some_and(|rule| rule.get("urlPattern").and_then(Value::as_str).unwrap_or("") != "") {
                return Err("Only a global network condition rule is implemented".into());
            }
            let offline = if let Some(rule) = rules.first() {
                require_unthrottled(rule)?;
                rule.get("offline").and_then(Value::as_bool).ok_or("offline required")?
            } else { false };
            let page = ctx.get_session_page(session_id).ok_or("No page")?;
            page.network_offline.store(offline, std::sync::atomic::Ordering::Relaxed);
            let ids: Vec<String> = rules.iter().map(|_| uuid::Uuid::new_v4().to_string()).collect();
            Ok(json!({"ruleIds": ids}))
        }
        "setRequestInterception" => Err("Network.setRequestInterception is not implemented; use Fetch.enable".into()),
        "setBlockedURLs" => {
            let patterns = params
                .get("urls")
                .and_then(|value| value.as_array())
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|value| value.as_str().map(ToString::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            if let Some(page) = ctx.get_session_page_mut(session_id) {
                page.set_blocked_urls(patterns);
            } else {
                for page in &mut ctx.pages {
                    page.set_blocked_urls(patterns.clone());
                }
            }
            Ok(json!({}))
        }
        "getResponseBody" => {
            let request_id = params
                .get("requestId")
                .and_then(|v| v.as_str())
                .ok_or("Network.getResponseBody requires requestId")?;

            let body = if let Some(page) = ctx.get_session_page(session_id) {
                page.get_response_body_for_cdp(request_id)
            } else {
                ctx.pages.iter().find_map(|page| page.get_response_body_for_cdp(request_id))
            };

            match body {
                Some(body) => Ok(json!({
                    "body": body.body,
                    "base64Encoded": body.base64_encoded,
                })),
                None => Err(format!("No response body found for requestId {}", request_id)),
            }
        }
        _ => Err(format!("Unknown Network method: {}", method)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obscura_net::CookieInfo;

    #[tokio::test]
    async fn network_controls_are_scoped_to_the_session_page() {
        let mut ctx = CdpContext::new();
        let left = ctx.create_page();
        let right = ctx.create_page();
        let session = Some("left-network".to_string());
        ctx.sessions.insert(session.clone().unwrap(), left.clone());
        handle("setCacheDisabled", &json!({"cacheDisabled": true}), &mut ctx, &session).await.unwrap();
        handle("emulateNetworkConditions", &json!({"offline": true, "latency": 0,
            "downloadThroughput": -1, "uploadThroughput": -1}), &mut ctx, &session).await.unwrap();
        let left_page = ctx.get_page(&left).unwrap();
        assert!(left_page.network_offline.load(std::sync::atomic::Ordering::Relaxed));
        assert!(left_page.network_cache_disabled.load(std::sync::atomic::Ordering::Relaxed));
        let right_page = ctx.get_page(&right).unwrap();
        assert!(!right_page.network_offline.load(std::sync::atomic::Ordering::Relaxed));
        assert!(!right_page.network_cache_disabled.load(std::sync::atomic::Ordering::Relaxed));
        assert!(handle("emulateNetworkConditions", &json!({"offline": false, "latency": 1}), &mut ctx, &session).await.is_err());
        handle("overrideNetworkState", &json!({"offline": false}), &mut ctx, &session).await.unwrap();
        assert!(!ctx.get_page(&left).unwrap().navigator_offline);
        assert!(ctx.get_page(&left).unwrap().network_offline.load(std::sync::atomic::Ordering::Relaxed));
        let result = handle("emulateNetworkConditionsByRule", &json!({"matchedNetworkConditions": [{
            "urlPattern": "", "offline": false, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1
        }]}), &mut ctx, &session).await.unwrap();
        assert_eq!(result["ruleIds"].as_array().unwrap().len(), 1);
        assert!(!ctx.get_page(&left).unwrap().network_offline.load(std::sync::atomic::Ordering::Relaxed));
        assert!(handle("emulateNetworkConditionsByRule", &json!({"matchedNetworkConditions": [{
            "urlPattern": "*example*", "offline": true
        }]}), &mut ctx, &session).await.is_err());
    }

    fn sample_cookie(name: &str) -> CookieInfo {
        CookieInfo {
            name: name.to_string(),
            value: "v".to_string(),
            domain: "example.com".to_string(),
            path: "/".to_string(),
            secure: false,
            http_only: false,
            same_site: String::new(),
            expires: None,
        }
    }

    #[tokio::test]
    async fn set_cookie_without_session_targets_default_context() {
        let mut ctx = CdpContext::new();
        let params = json!({
            "name": "sid",
            "value": "abc",
            "domain": "example.com",
            "path": "/"
        });
        let resp = handle("setCookie", &params, &mut ctx, &None)
            .await
            .expect("setCookie must succeed without a session");
        assert_eq!(resp["success"], json!(true));
        let cookies = ctx.default_context.cookie_jar.get_all_cookies();
        assert_eq!(cookies.len(), 1, "default cookie jar must receive the cookie");
        assert_eq!(cookies[0].name, "sid");
    }

    #[tokio::test]
    async fn set_cookies_without_session_targets_default_context() {
        let mut ctx = CdpContext::new();
        let params = json!({
            "cookies": [
                { "name": "a", "value": "1", "domain": "example.com", "path": "/" },
                { "name": "b", "value": "2", "domain": "example.com", "path": "/" }
            ]
        });
        handle("setCookies", &params, &mut ctx, &None)
            .await
            .expect("setCookies must succeed without a session");
        assert_eq!(ctx.default_context.cookie_jar.get_all_cookies().len(), 2);
    }

    #[tokio::test]
    async fn delete_cookies_without_session_targets_default_context() {
        let mut ctx = CdpContext::new();
        ctx.default_context
            .cookie_jar
            .set_cookies_from_cdp(vec![sample_cookie("sid")]);
        let params = json!({ "name": "sid", "domain": "example.com" });
        handle("deleteCookies", &params, &mut ctx, &None)
            .await
            .expect("deleteCookies must succeed without a session");
        assert!(ctx.default_context.cookie_jar.get_all_cookies().is_empty());
    }

    #[tokio::test]
    async fn get_all_cookies_returns_every_cookie_in_jar() {
        let mut ctx = CdpContext::new();
        ctx.default_context.cookie_jar.set_cookies_from_cdp(vec![
            sample_cookie("a"),
            sample_cookie("b"),
        ]);
        let resp = handle("getAllCookies", &json!({}), &mut ctx, &None)
            .await
            .expect("getAllCookies must succeed");
        let arr = resp["cookies"].as_array().expect("cookies array");
        assert_eq!(arr.len(), 2);
    }

    #[tokio::test]
    async fn get_cookies_falls_back_to_default_context_when_no_session() {
        let mut ctx = CdpContext::new();
        ctx.default_context
            .cookie_jar
            .set_cookies_from_cdp(vec![sample_cookie("sid")]);
        let resp = handle("getCookies", &json!({}), &mut ctx, &None)
            .await
            .expect("getCookies must succeed without a session");
        let arr = resp["cookies"].as_array().expect("cookies array");
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["name"], "sid");
    }

    #[tokio::test]
    async fn clear_browser_cookies_without_session_clears_default_context() {
        let mut ctx = CdpContext::new();
        ctx.default_context
            .cookie_jar
            .set_cookies_from_cdp(vec![sample_cookie("sid")]);
        handle("clearBrowserCookies", &json!({}), &mut ctx, &None)
            .await
            .expect("clearBrowserCookies must succeed");
        assert!(ctx.default_context.cookie_jar.get_all_cookies().is_empty());
    }

    #[tokio::test]
    async fn deprecated_request_interception_is_rejected_instead_of_ignored() {
        let mut ctx = CdpContext::new();
        assert!(handle("setRequestInterception", &json!({"patterns": [{"urlPattern": "*"}]}),
            &mut ctx, &None).await.unwrap_err().contains("Fetch.enable"));
    }

    #[tokio::test]
    async fn network_subscription_is_scoped_to_each_session() {
        let mut ctx = CdpContext::new();
        let a = Some("a".to_string());
        let b = Some("b".to_string());
        handle("enable", &json!({}), &mut ctx, &a).await.unwrap();
        handle("enable", &json!({}), &mut ctx, &b).await.unwrap();
        handle("disable", &json!({}), &mut ctx, &a).await.unwrap();
        assert!(!ctx.network_enabled_sessions.contains("a"));
        assert!(ctx.network_enabled_sessions.contains("b"));
    }

    #[cfg(feature = "stealth")]
    #[tokio::test]
    async fn extra_http_headers_reach_plain_and_stealth_transports() {
        let mut ctx = CdpContext::new_with_options(None, true);
        let page_id = ctx.create_page();
        let session = Some("headers-session".to_string());
        ctx.sessions.insert(session.clone().unwrap(), page_id.clone());
        handle("setExtraHTTPHeaders", &json!({"headers": {"x-fixture": "requested"}}), &mut ctx, &session).await.unwrap();
        let page = ctx.get_page(&page_id).unwrap();
        assert_eq!(page.http_client.extra_headers.read().await.get("x-fixture").unwrap(), "requested");
        assert_eq!(page.stealth_client.as_ref().unwrap().extra_headers.read().await.get("x-fixture").unwrap(), "requested");
    }

    #[tokio::test]
    async fn set_blocked_urls_targets_session_page_without_enabling_interception() {
        let mut ctx = CdpContext::new();
        let page_id = ctx.create_page();
        let session_id = Some("session-1".to_string());
        ctx.sessions.insert(session_id.clone().unwrap(), page_id.clone());

        handle(
            "setBlockedURLs",
            &json!({
                "urls": [
                    "*://*.example.com/*.png",
                    "*://cdn.example.com/*"
                ]
            }),
            &mut ctx,
            &session_id,
        )
        .await
        .expect("setBlockedURLs must succeed for a session page");

        let page = ctx.get_page(&page_id).unwrap();
        assert_eq!(
            page.blocked_url_patterns,
            vec![
                "*://*.example.com/*.png".to_string(),
                "*://cdn.example.com/*".to_string(),
            ]
        );
        assert!(!page.intercept_enabled);
        assert!(page.intercept_block_patterns.is_empty());
    }

    #[tokio::test]
    async fn set_blocked_urls_without_session_updates_existing_pages() {
        let mut ctx = CdpContext::new();
        let left = ctx.create_page();
        let right = ctx.create_page();

        handle(
            "setBlockedURLs",
            &json!({ "urls": ["*://tiles.example.test/*"] }),
            &mut ctx,
            &None,
        )
        .await
        .expect("setBlockedURLs must succeed without a session");

        assert_eq!(
            ctx.get_page(&left).unwrap().blocked_url_patterns,
            vec!["*://tiles.example.test/*".to_string()]
        );
        assert_eq!(
            ctx.get_page(&right).unwrap().blocked_url_patterns,
            vec!["*://tiles.example.test/*".to_string()]
        );
    }

    #[tokio::test]
    async fn set_blocked_urls_replaces_existing_patterns() {
        let mut ctx = CdpContext::new();
        let page_id = ctx.create_page();
        let session_id = Some("session-1".to_string());
        ctx.sessions.insert(session_id.clone().unwrap(), page_id.clone());

        handle(
            "setBlockedURLs",
            &json!({ "urls": ["*://old.example.test/*"] }),
            &mut ctx,
            &session_id,
        )
        .await
        .unwrap();
        handle(
            "setBlockedURLs",
            &json!({ "urls": ["*://new.example.test/*"] }),
            &mut ctx,
            &session_id,
        )
        .await
        .unwrap();

        assert_eq!(
            ctx.get_page(&page_id).unwrap().blocked_url_patterns,
            vec!["*://new.example.test/*".to_string()]
        );
    }

    #[tokio::test]
    async fn get_response_body_returns_stored_document_body() {
        let mut ctx = CdpContext::new();
        let page_id = ctx.create_page();
        let session_id = Some("session-1".to_string());
        ctx.sessions.insert(session_id.clone().unwrap(), page_id.clone());

        let page = ctx.get_page_mut(&page_id).unwrap();
        page.navigate("data:text/html,<html><body>hello body</body></html>")
            .await
            .unwrap();
        let request_id = page.network_events[0].request_id.clone();

        let result = handle(
            "getResponseBody",
            &json!({ "requestId": request_id }),
            &mut ctx,
            &session_id,
        )
        .await
        .unwrap();

        assert_eq!(result["body"], "<html><body>hello body</body></html>");
        assert_eq!(result["base64Encoded"], false);
    }

    #[tokio::test]
    async fn get_response_body_errors_for_unknown_request_id() {
        let mut ctx = CdpContext::new();
        let err = handle(
            "getResponseBody",
            &json!({ "requestId": "missing" }),
            &mut ctx,
            &None,
        )
        .await
        .unwrap_err();

        assert!(err.contains("missing"));
    }

    #[tokio::test]
    async fn network_disable_clears_stored_response_bodies() {
        let mut ctx = CdpContext::new();
        let page_id = ctx.create_page();
        let session_id = Some("session-1".to_string());
        ctx.sessions.insert(session_id.clone().unwrap(), page_id.clone());

        let page = ctx.get_page_mut(&page_id).unwrap();
        page.navigate("data:text/html,<html><body>temporary body</body></html>")
            .await
            .unwrap();
        let request_id = page.network_events[0].request_id.clone();

        handle("disable", &json!({}), &mut ctx, &session_id)
            .await
            .unwrap();

        let err = handle(
            "getResponseBody",
            &json!({ "requestId": request_id }),
            &mut ctx,
            &session_id,
        )
        .await
        .unwrap_err();
        assert!(err.contains("No response body found"));
    }
}

pub(crate) fn cookie_info_to_cdp_json(c: &obscura_net::CookieInfo) -> Value {
    let expires = c.expires.unwrap_or(SESSION_COOKIE_EXPIRES);
    let session = c.expires.is_none();
    let same_site = if c.same_site.is_empty() {
        DEFAULT_SAME_SITE
    } else {
        c.same_site.as_str()
    };
    json!({
        "name": c.name,
        "value": c.value,
        "domain": c.domain,
        "path": c.path,
        "expires": expires,
        "size": c.name.len() + c.value.len(),
        "httpOnly": c.http_only,
        "secure": c.secure,
        "session": session,
        "sameSite": same_site,
        "sameParty": false,
        "sourceScheme": if c.secure { SOURCE_SCHEME_SECURE } else { SOURCE_SCHEME_NONSECURE },
        "sourcePort": if c.secure { DEFAULT_SECURE_PORT } else { DEFAULT_INSECURE_PORT },
        "priority": "Medium",
    })
}
