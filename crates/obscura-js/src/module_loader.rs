use std::cell::RefCell;
use std::collections::HashMap;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};

use deno_core::error::ModuleLoaderError;
use deno_core::futures::future::{FutureExt, LocalBoxFuture, WeakShared};
use deno_core::ModuleLoadOptions;
use deno_core::ModuleLoadReferrer;
use deno_core::ModuleLoadResponse;
use deno_core::ModuleLoader;
use deno_core::ModuleSource;
use deno_core::ModuleSourceCode;
use deno_core::ModuleSpecifier;

use deno_error::JsErrorBox;

use crate::import_map::ImportMap;
use crate::ops::{ObscuraState, JsNetworkEvent, CachedNetworkResponseBody, StoredNetworkResponseBody, FetchNetworkGuard, record_network_completion};

/// Observable network activity for ES-module graphs.
///
/// deno_core keeps dynamic-import state inside its private module map. The
/// browser lifecycle still needs to distinguish a genuinely idle page from a
/// graph whose fetch future is being advanced in short event-loop slices. A
/// loader-owned counter provides that signal without treating unrelated
/// fetch/XHR analytics as render-blocking work.
#[derive(Debug, Default)]
pub(crate) struct ModuleLoadActivity {
    pending: std::sync::atomic::AtomicUsize,
    last_activity: std::sync::Mutex<Option<std::time::Instant>>,
}

impl ModuleLoadActivity {
    fn begin(self: &Arc<Self>) -> ModuleLoadGuard {
        self.pending
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        *self
            .last_activity
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(std::time::Instant::now());
        ModuleLoadGuard(self.clone())
    }

    pub(crate) fn is_pending_or_recent(&self, grace: std::time::Duration) -> bool {
        if self.pending.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            return true;
        }
        self.last_activity
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some_and(|last| last.elapsed() <= grace)
    }
}

struct ModuleLoadGuard(Arc<ModuleLoadActivity>);

impl Drop for ModuleLoadGuard {
    fn drop(&mut self) {
        let previous = self
            .0
            .pending
            .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        debug_assert!(previous > 0, "module load activity counter underflow");
        *self
            .0
            .last_activity
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(std::time::Instant::now());
    }
}

pub struct ObscuraModuleLoader {
    pub base_url: String,
    /// Proxy URL threaded through to every dynamic ES-module fetch (#139).
    /// `None` keeps the pre-#139 direct-connection behaviour for callers
    /// that haven't been updated.
    pub proxy_url: Option<String>,
    /// The owning page's network context. Production runtimes always install
    /// this so every module in a graph uses the same cookie jar, configured
    /// identity, redirect/security policy, interception, and callbacks as the
    /// entry module. Directly-constructed standalone loaders remain supported.
    page_state: Option<Weak<RefCell<ObscuraState>>>,
    /// Directly-constructed loaders still use Obscura's network policy and
    /// connection pool; they simply have an isolated cookie jar.
    standalone_client: Option<Arc<obscura_net::ObscuraHttpClient>>,
    import_map: Rc<RefCell<ImportMap>>,
    activity: Arc<ModuleLoadActivity>,
    /// Canonical and requested specifiers fetched into deno_core's module map.
    /// The runtime uses a cursor into this append-only list to associate a
    /// prepared root with the dependencies that its successful evaluation also
    /// evaluates.
    loaded_specifiers: Rc<RefCell<Vec<String>>>,
    /// Module fetches that some graph load still awaits, keyed by request URL.
    /// deno_core runs each `import()` and module script as its own graph load
    /// and only dedups a module once it is registered, so concurrent graphs
    /// that share a dependency would each fetch it. A browser module map has a
    /// "fetching" state that makes later requests wait for the first one.
    /// Entries are weak: the waiting loads own the fetch, so a fetch whose
    /// loads were all cancelled is dropped (and reported as failed) as before.
    /// Every waiting load hands the source to deno_core, which registers the
    /// module before polling anything else, so once the last one has taken it
    /// later loads find the module in deno_core's map. A failed fetch is not
    /// cached: a later request fetches it again.
    inflight: RefCell<InflightModules>,
}

/// A fetched module body, cheap to clone into each waiting graph load.
#[derive(Clone)]
struct FetchedModule {
    found: ModuleSpecifier,
    code: Arc<str>,
}

type ModuleFetch = LocalBoxFuture<'static, Result<FetchedModule, String>>;

#[derive(Default)]
struct InflightModules {
    fetches: HashMap<String, WeakShared<ModuleFetch>>,
    cleanup_at: usize,
}

impl ObscuraModuleLoader {
    pub fn new(base_url: &str) -> Self {
        Self::with_proxy(base_url, None)
    }

    pub fn with_proxy(base_url: &str, proxy_url: Option<String>) -> Self {
        let import_map = Rc::new(RefCell::new(ImportMap::default()));
        Self::with_proxy_and_import_map(base_url, proxy_url, import_map)
    }

    fn with_proxy_and_import_map(
        base_url: &str,
        proxy_url: Option<String>,
        import_map: Rc<RefCell<ImportMap>>,
    ) -> Self {
        let standalone_client = Arc::new(obscura_net::ObscuraHttpClient::with_options(
            Arc::new(obscura_net::CookieJar::new()),
            proxy_url.as_deref(),
        ));
        ObscuraModuleLoader {
            base_url: base_url.to_string(),
            proxy_url,
            page_state: None,
            standalone_client: Some(standalone_client),
            import_map,
            activity: Arc::new(ModuleLoadActivity::default()),
            loaded_specifiers: Rc::new(RefCell::new(Vec::new())),
            inflight: RefCell::new(InflightModules::default()),
        }
    }

    pub(crate) fn with_page_state(
        base_url: &str,
        proxy_url: Option<String>,
        page_state: &Rc<RefCell<ObscuraState>>,
        import_map: Rc<RefCell<ImportMap>>,
    ) -> Self {
        ObscuraModuleLoader {
            base_url: base_url.to_string(),
            proxy_url,
            page_state: Some(Rc::downgrade(page_state)),
            standalone_client: None,
            import_map,
            activity: Arc::new(ModuleLoadActivity::default()),
            loaded_specifiers: Rc::new(RefCell::new(Vec::new())),
            inflight: RefCell::new(InflightModules::default()),
        }
    }

    pub(crate) fn activity(&self) -> Arc<ModuleLoadActivity> {
        self.activity.clone()
    }

    pub(crate) fn loaded_specifiers(&self) -> Rc<RefCell<Vec<String>>> {
        self.loaded_specifiers.clone()
    }

    /// The page's network context for a new module fetch.
    fn page_network(&self) -> PageNetwork {
        match self.page_state.as_ref() {
            Some(weak) => (|| {
                let state = weak
                    .upgrade()
                    .ok_or_else(|| "Module loader page state was dropped".to_string())?;
                let state = state
                    .try_borrow()
                    .map_err(|_| "Module loader page state is already borrowed".to_string())?;
                let client = state
                    .http_client
                    .clone()
                    .ok_or_else(|| "No http_client wired to module loader".to_string())?;
                // Fork: in stealth mode an ES module must be fetched over the
                // same transport as the document. Upstream sends it through the
                // plain reqwest client, so a `type="module"` script arrives with
                // a different TLS fingerprint and none of the browser identity
                // headers, while the HTML that referenced it came over wreq.
                // That cross-transport mismatch is trivially detectable.
                #[cfg(feature = "stealth")]
                let stealth = state.stealth_client.clone();
                #[cfg(not(feature = "stealth"))]
                let stealth: Option<std::sync::Arc<()>> = None;
                let interception = if state.intercept_enabled {
                    state.intercept_tx.clone().map(|tx| (tx, state.intercept_page_id.clone(), state.intercept_url_patterns.clone(), state.cdp_request_patterns.clone()))
                } else { None };
                let response_config = if state.cdp_response_patterns.is_some() || state.handle_auth_requests {
                    state.intercept_tx.as_ref().map(|tx| (tx.clone(), state.intercept_page_id.clone(),
                        state.cdp_response_patterns.clone().unwrap_or_else(|| Arc::new(Vec::new())), state.handle_auth_requests))
                } else { None };
                Ok((client, stealth, state.callbacks.clone(), interception,
                    state.network_offline.load(std::sync::atomic::Ordering::Relaxed),
                    state.network_cache_disabled.load(std::sync::atomic::Ordering::Relaxed), response_config))
            })(),
            None => self
                .standalone_client
                .clone()
                .map(|client| {
                    #[cfg(feature = "stealth")]
                    let stealth = None;
                    #[cfg(not(feature = "stealth"))]
                    let stealth: Option<std::sync::Arc<()>> = None;
                    (client, stealth, None, None, false, false, None)
                })
                .ok_or_else(|| "No network context wired to module loader".to_string()),
        }
    }
}

fn io_err(msg: String) -> ModuleLoaderError {
    JsErrorBox::from_err(std::io::Error::new(std::io::ErrorKind::Other, msg))
}

fn javascript_mime(mime: &data_url::mime::Mime) -> bool {
    matches!((mime.type_.as_str(), mime.subtype.as_str()),
        ("application", "ecmascript" | "javascript" | "x-ecmascript" | "x-javascript") |
        ("text", "ecmascript" | "javascript" | "javascript1.0" | "javascript1.1" |
            "javascript1.2" | "javascript1.3" | "javascript1.4" | "javascript1.5" |
            "jscript" | "livescript" | "x-ecmascript" | "x-javascript"))
}

fn local_module_source(url: &str, state: Option<&Weak<RefCell<ObscuraState>>>, limit: usize) -> Result<(String, Vec<u8>), String> {
    if url.starts_with("data:") {
        let data = data_url::DataUrl::process(url).map_err(|error| format!("Invalid module data URL: {error}"))?;
        let mime = data.mime_type();
        if !javascript_mime(mime) { return Err("Module URL does not have a JavaScript MIME type".into()); }
        let content_type = mime.to_string();
        let mut body = Vec::new();
        data.decode(|bytes| {
            if bytes.len() > limit.saturating_sub(body.len()) { return Err("maximum module body size exceeded"); }
            body.extend_from_slice(bytes);
            Ok(())
        }).map_err(|error| format!("Invalid module data encoding: {error}"))?;
        return Ok((content_type, body));
    }
    let mut key = ModuleSpecifier::parse(url).map_err(|error| error.to_string())?;
    key.set_fragment(None);
    let state = state.and_then(Weak::upgrade).ok_or("Blob URL has no owning page")?;
    let state = state.try_borrow().map_err(|_| "Blob URL store is busy")?;
    let (mime, bytes) = state.blob_urls.get(key.as_str()).ok_or("Blob URL not found or revoked")?;
    let mime = mime.parse::<data_url::mime::Mime>().map_err(|_| "Invalid blob MIME type")?;
    if !javascript_mime(&mime) { return Err("Blob URL does not have a JavaScript MIME type".into()); }
    if bytes.len() > limit { return Err("Blob module is too large".into()); }
    Ok((mime.to_string(), bytes.clone()))
}

impl ModuleLoader for ObscuraModuleLoader {
    fn resolve(
        &self,
        specifier: &str,
        referrer: &str,
        _kind: deno_core::ResolutionKind,
    ) -> Result<ModuleSpecifier, ModuleLoaderError> {
        // deno_core represents the root passed to load_side_es_module with a
        // synthetic "." referrer. A browser resolves <script type=module src>
        // as a resource URL before it starts a graph; the document import map
        // must not remap that root URL.
        if referrer == "." {
            return deno_core::resolve_import(specifier, &self.base_url)
                .map_err(|error| io_err(error.to_string()));
        }

        let base = if referrer.is_empty()
            || referrer.starts_with('<')
            || referrer == "about:blank"
            || referrer == "undefined"
        {
            &self.base_url
        } else {
            referrer
        };

        let base = ModuleSpecifier::parse(base)
            .map_err(|e| io_err(format!("Invalid module referrer {}: {}", base, e)))?;
        self.import_map
            .try_borrow_mut()
            .map_err(|_| io_err("Import map is already borrowed".to_string()))?
            .resolve(specifier, &base)
            .map_err(io_err)
    }

    fn load(
        &self,
        module_specifier: &ModuleSpecifier,
        maybe_referrer: Option<&ModuleLoadReferrer>,
        options: ModuleLoadOptions,
    ) -> ModuleLoadResponse {
        let url = module_specifier.to_string();
        // Module-graph CORS and same-origin credentials are relative to the
        // owning document, not to the importing module. The importer remains
        // the HTTP referrer for a dependency; keeping these URLs distinct
        // prevents a cross-origin parent module from gaining CDN cookies when
        // it imports a sibling on that CDN.
        let document_url = ModuleSpecifier::parse(&self.base_url)
            .unwrap_or_else(|_| module_specifier.clone());
        let referrer = maybe_referrer
            .map(|referrer| referrer.specifier.clone())
            .unwrap_or_else(|| document_url.clone());
        // Capture the loader's proxy here so the async closure below owns a
        // plain Option<String> rather than borrowing &self across an `await`.
        let proxy_url = self.proxy_url.clone();
        let activity = self.activity.clone();
        let loaded_specifiers = self.loaded_specifiers.clone();
        loaded_specifiers.borrow_mut().push(url.clone());
        // Register before returning the future. The lifecycle can inspect the
        // runtime between deno_core accepting the load and first polling it.
        // Keeping the guard inside the future makes cancellation/navigation
        // decrement the count through Drop as well as success and failure.
        let is_dyn_import = options.is_dynamic_import;
        let javascript_requested = matches!(options.requested_module_type, deno_core::RequestedModuleType::None);
        if matches!(module_specifier.scheme(), "data" | "blob") && !javascript_requested {
            return ModuleLoadResponse::Sync(Err(io_err("Unsupported local module type".into())));
        }
        let activity_guard = is_dyn_import.then(|| activity.begin());
        let page_state = self.page_state.clone();

        let requested_specifier = module_specifier.clone();
        let fetch = {
            let mut inflight = self.inflight.borrow_mut();
            // Sweeping on every load makes wide, pending module graphs quadratic.
            if inflight.fetches.len() >= inflight.cleanup_at {
                inflight.fetches.retain(|_, fetch| fetch.upgrade().is_some());
                let cleanup_at = inflight.fetches.len().saturating_mul(2).max(32);
                inflight.fetches.shrink_to(cleanup_at);
                inflight.cleanup_at = cleanup_at;
            }
            match inflight.fetches.get(&url).and_then(WeakShared::upgrade) {
                Some(fetch) => fetch,
                None => {
                    let page_network = self.page_network();
                    let fetch = fetch_module(
                        url.clone(), proxy_url, document_url, referrer, page_state, page_network,
                    )
                    .map(|result| result.map_err(|error| error.to_string()))
                    .boxed_local()
                    .shared();
                    if let Some(weak) = fetch.downgrade() {
                        inflight.fetches.insert(url, weak);
                    }
                    fetch
                }
            }
        };

        ModuleLoadResponse::Async(Pin::from(Box::new(async move {
            // deno_core propagates `is_dynamic_import` to every dependency edge in
            // the recursive graph, so this excludes parser-discovered/static
            // graphs without losing descendant fetches of a lazy graph.
            let _activity_guard = activity_guard;
            let fetched = fetch.await.map_err(io_err)?;
            if fetched.found.as_str() != requested_specifier.as_str() {
                loaded_specifiers.borrow_mut().push(fetched.found.to_string());
            }
            Ok(ModuleSource::new_with_redirect(
                deno_core::ModuleType::JavaScript,
                ModuleSourceCode::String(fetched.code.into()),
                &requested_specifier,
                &fetched.found,
                None,
            ))
        })))
    }
}

#[cfg(feature = "stealth")]
type StealthClient = Option<Arc<obscura_net::StealthHttpClient>>;
#[cfg(not(feature = "stealth"))]
type StealthClient = Option<Arc<()>>;

type PageNetwork = Result<
    (
        Arc<obscura_net::ObscuraHttpClient>,
        StealthClient,
        Option<Arc<obscura_net::CallbackRegistry>>,
        Option<(tokio::sync::mpsc::UnboundedSender<crate::ops::InterceptedRequest>, String, Vec<String>, Option<Arc<Vec<crate::ops::CdpRequestPattern>>>)>,
        bool,
        bool,
        Option<(tokio::sync::mpsc::UnboundedSender<crate::ops::InterceptedRequest>, String, Arc<Vec<crate::ops::CdpRequestPattern>>, bool)>,
    ),
    String,
>;

async fn fetch_module(
    url: String,
    proxy_url: Option<String>,
    document_url: ModuleSpecifier,
    referrer: ModuleSpecifier,
    page_state: Option<Weak<RefCell<ObscuraState>>>,
    page_network: PageNetwork,
) -> Result<FetchedModule, ModuleLoaderError> {
    tracing::debug!(
        "Loading ES module: {} (proxy: {})",
        url,
        proxy_url.as_deref().unwrap_or("direct")
    );

    let requested = ModuleSpecifier::parse(&url)
        .map_err(|e| io_err(format!("Invalid module URL {}: {}", url, e)))?;
    static NEXT_MODULE_REQUEST_ID: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(1);
    let request_id = format!("module-{}", NEXT_MODULE_REQUEST_ID.fetch_add(
        1, std::sync::atomic::Ordering::Relaxed,
    ));
    // Keep failed and cancelled graph fetches visible to the
    // same Network listeners as ordinary fetch/XHR failures.
    let mut network_guard = page_state.as_ref().map(|state| FetchNetworkGuard {
        state: state.clone(), cancel: None,
        event: Some(JsNetworkEvent {
            request_id: request_id.clone(), intercepted: false,
            url: url.clone(), method: "GET".to_string(), request_headers: Default::default(),
            resource_type: "Script".to_string(), status: 0,
            response_headers: Default::default(), body_size: 0,
            timestamp: 0.0, error_text: None,
        }),
    });
    let local = matches!(requested.scheme(), "data" | "blob");
    let mut intercepted = false;
    let resp = if local {
        let limit = obscura_net::ResourceRequest::module_script(&document_url, &referrer).max_response_bytes.min(32 * 1024 * 1024);
        let (content_type, body) = local_module_source(&url, page_state.as_ref(), limit).map_err(io_err)?;
        obscura_net::Response {
            url: requested.clone(), status: 200,
            headers: HashMap::from([("content-type".to_string(), content_type)]),
            body, redirected_from: Vec::new(),
        }
    } else {
        let (client, stealth, callbacks, interception, offline, cache_disabled, response_config) = page_network.map_err(io_err)?;
        let mut request =
            obscura_net::ResourceRequest::module_script(&document_url, &referrer);
        request.offline = offline;
        request.cache_disabled = cache_disabled;
        let mut target = requested.clone();
        let mut synthetic = None;
        let mut changed_method = None;
        let mut changed_headers = None;
        let mut changed_body = None;
        if let Some((tx, page_id, patterns, cdp_patterns)) = interception {
            if crate::ops::should_intercept_url(true, &patterns, &url)
                && crate::ops::matches_cdp_request_patterns(cdp_patterns.as_deref().map(Vec::as_slice), &url, "Script") {
                crate::ops::validate_fetch_url(&requested, client.allow_private_network).map_err(io_err)?;
                let (resolver, resolution) = tokio::sync::oneshot::channel();
                if tx.send(crate::ops::InterceptedRequest { request_id: request_id.clone(), page_id,
                    url: url.clone(), method: "GET".into(), headers: Default::default(),
                    resource_type: "Script".into(), network_id: None, auth_challenge: None, response: None, resolver }).is_ok() {
                    intercepted = true;
                    if let Some(event) = network_guard.as_mut().and_then(|guard| guard.event.as_mut()) {
                        event.intercepted = true;
                    }
                    match resolution.await.map_err(|_| io_err("module interception cancelled".into()))? {
                        crate::ops::InterceptResolution::Continue { url, method, headers, body } => {
                            if let Some(url) = url {
                                target = ModuleSpecifier::parse(&url).map_err(|e| io_err(e.to_string()))?;
                                crate::ops::validate_fetch_url(&target, client.allow_private_network).map_err(io_err)?;
                            }
                            changed_method = method; changed_headers = headers; changed_body = body;
                        }
                        crate::ops::InterceptResolution::Fulfill { status, headers, body, body_base64 } => {
                            obscura_net::client::validate_intercepted_response(&request, &target, &headers)
                                .map_err(|e| io_err(e.to_string()))?;
                            let headers = obscura_net::client::normalize_intercepted_headers(headers);
                            let body = if body_base64.is_empty() { body.into_bytes() } else {
                                BASE64.decode(body_base64).map_err(|e| io_err(e.to_string()))?
                            };
                            if body.len() > request.max_response_bytes { return Err(io_err("fulfilled module too large".into())); }
                            synthetic = Some(obscura_net::Response { url: target.clone(), status, headers, body, redirected_from: Vec::new() });
                        }
                        crate::ops::InterceptResolution::Fail { reason } => {
                            if let Some(guard) = &mut network_guard { guard.event = None; }
                            return Err(io_err(reason));
                        }
                        crate::ops::InterceptResolution::ContinueResponse { .. } | crate::ops::InterceptResolution::FulfillResponse { .. } => {
                            return Err(io_err("invalid request-stage interception resolution".into()));
                        }
                    }
                }
            }
        }
        let response_hook = response_config.map(|(tx, page_id, patterns, handle_auth)| crate::ops::CdpResponseHook {
            tx, page_id, request_id: request_id.clone(), resource_type: "Script".into(),
            request_headers: Default::default(), patterns, request_was_paused: intercepted, handle_auth,
            fired: Arc::new(std::sync::atomic::AtomicBool::new(false)), max_body_bytes: request.max_response_bytes, sequence: std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0)),
        });
        #[cfg(feature = "stealth")]
        let resp = if let Some(response) = synthetic { response } else if let Some(hook) = &response_hook {
            let result = if let Some(stealth) = stealth {
                stealth.fetch_resource_request_with_response_hook(&target, request, changed_method.as_deref().unwrap_or("GET"),
                    changed_body, changed_headers, callbacks.as_deref(), hook).await
            } else {
                client.fetch_resource_request_with_response_hook(&target, request, changed_method.as_deref().unwrap_or("GET"),
                    changed_body, changed_headers, callbacks.as_deref(), hook).await
            };
            result.map_err(|e| io_err(format!("Failed to fetch module {}: {}", url, e)))?
        } else { match stealth {
            Some(stealth) if intercepted => stealth.fetch_resource_request(&target, request,
                changed_method.as_deref().unwrap_or("GET"), changed_body, changed_headers, callbacks.as_deref()).await,
            Some(stealth) => stealth
                .fetch_resource_with_callbacks(
                    &requested,
                    request,
                    callbacks.as_deref(),
                )
                .await,
            None if intercepted => client.fetch_resource_request(&target, request,
                changed_method.as_deref().unwrap_or("GET"), changed_body, changed_headers, callbacks.as_deref()).await,
            None => {
                client
                    .fetch_resource_with_callbacks(
                        &requested,
                        request,
                        callbacks.as_deref(),
                    )
                    .await
            }
        }
        .map_err(|e| io_err(format!("Failed to fetch module {}: {}", url, e)))? };
        #[cfg(not(feature = "stealth"))]
        let resp = if let Some(response) = synthetic { response } else if let Some(hook) = &response_hook {
            client.fetch_resource_request_with_response_hook(&target, request, changed_method.as_deref().unwrap_or("GET"),
                changed_body, changed_headers, callbacks.as_deref(), hook).await
                .map_err(|e| io_err(format!("Failed to fetch module {}: {}", url, e)))?
        } else {
            let _ = &stealth;
            if intercepted { client.fetch_resource_request(&target, request, changed_method.as_deref().unwrap_or("GET"),
                changed_body, changed_headers, callbacks.as_deref()).await }
            else { client
                .fetch_resource_with_callbacks(
                    &requested,
                    request,
                    callbacks.as_deref(),
                )
                .await }
                .map_err(|e| io_err(format!("Failed to fetch module {}: {}", url, e)))?
        };
        intercepted |= response_hook.as_ref().is_some_and(|hook| hook.fired.load(std::sync::atomic::Ordering::Relaxed));
        resp
    };
    // A response (including the blocked-tracker sentinel) is
    // not a transport failure, even if evaluation later fails.
    if let Some(guard) = &mut network_guard { guard.event = None; }
    // A module response belongs to the owning page regardless
    // of whether graph preparation or evaluation later fails.
    // Status 0 is the transport's blocked-tracker sentinel.
    if resp.status != 0 {
        if let Some(state) = page_state.as_ref().and_then(Weak::upgrade) {
            let mut state = state.try_borrow_mut().map_err(|_| {
                io_err("Module loader page state is already borrowed".to_string())
            })?;
            record_network_completion(&mut state, JsNetworkEvent {
                request_id, intercepted, request_headers: Default::default(),
                url: resp.url.to_string(), method: "GET".to_string(),
                resource_type: "Script".to_string(), status: resp.status,
                response_headers: resp.headers.clone(), body_size: resp.body.len(),
                timestamp: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default().as_secs_f64(),
                error_text: None,
            }, |_| CachedNetworkResponseBody::Encoded(match std::str::from_utf8(&resp.body) {
                Ok(body) => StoredNetworkResponseBody {
                    body: body.to_string(), base64_encoded: false,
                },
                Err(_) => StoredNetworkResponseBody {
                    body: BASE64.encode(&resp.body), base64_encoded: true,
                },
            }));
        }
    }
    if !(200..=299).contains(&resp.status) {
        return Err(io_err(format!(
            "Module {} returned HTTP {}",
            url, resp.status
        )));
    }
    let found = ModuleSpecifier::parse(resp.url.as_str()).map_err(|e| {
        io_err(format!("Invalid final module URL {}: {}", resp.url, e))
    })?;
    let code = if local {
        let source = resp.body.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&resp.body);
        String::from_utf8_lossy(source).into_owned()
    } else {
        obscura_net::decode_non_html(&resp.body, resp.content_type())
    };
    Ok(FetchedModule { found, code: Arc::from(code) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_modules_decode_and_require_javascript_mime() {
        assert_eq!(local_module_source("data:text/javascript,export%20default%2042", None, 1024).unwrap().1, b"export default 42");
        assert_eq!(local_module_source("data:application/javascript;base64,ZXhwb3J0IGRlZmF1bHQgNDM=", None, 1024).unwrap().1, b"export default 43");
        assert!(local_module_source("data:text/javascript1.5,export%20default%2044", None, 1024).is_ok());
        assert!(local_module_source("data:text/plain,export%20default%2045", None, 1024).is_err());
        assert!(local_module_source("data:,export%20default%2046", None, 1024).is_err());
        assert!(local_module_source("data:text/javascript;base64,%%%", None, 1024).is_err());
    }

    #[test]
    fn inflight_registry_stays_bounded_and_reuses_live_fetches() {
        let loader = ObscuraModuleLoader::new("https://module-cache.test/");
        let queue = |path: &str| {
            let url = ModuleSpecifier::parse(&format!("https://module-cache.test/{path}")).unwrap();
            loader.load(&url, None, ModuleLoadOptions {
                is_dynamic_import: true,
                is_synchronous: false,
                requested_module_type: deno_core::RequestedModuleType::None,
            })
        };
        // Keep the network futures unpolled, as happens when a wide graph
        // queues its dependencies before the event loop can advance them.
        let live = (0..128).map(|index| queue(&format!("live-{index}.js"))).collect::<Vec<_>>();
        let first_url = "https://module-cache.test/live-0.js";
        let first = loader.inflight.borrow().fetches[first_url].upgrade().unwrap();

        for index in 0..2048 {
            drop(queue(&format!("canceled-{index}.js")));
        }
        let repeated = queue("live-0.js");
        {
            let inflight = loader.inflight.borrow();
            let again = inflight.fetches[first_url].upgrade().unwrap();
            assert!(first.ptr_eq(&again), "cleanup must preserve a live shared fetch");
            assert!(inflight.fetches.len() <= 2 * live.len() + 32, "canceled loads must not grow the registry indefinitely");
        }
        assert_eq!(loader.activity.pending.load(std::sync::atomic::Ordering::Relaxed), live.len() + 1);

        drop(first);
        drop(repeated);
        drop(live);
        for index in 0..2048 {
            drop(queue(&format!("later-{index}.js")));
        }
        let inflight = loader.inflight.borrow();
        assert!(inflight.fetches.len() <= 64, "an idle registry must return to a small batch");
        assert!(inflight.fetches.capacity() <= 128, "later sweeps must not scan a large stale table");
        assert!(inflight.fetches.values().all(|fetch| fetch.upgrade().is_none()), "registry entries must not keep canceled fetches alive");
        assert_eq!(loader.activity.pending.load(std::sync::atomic::Ordering::Relaxed), 0);
    }
}
