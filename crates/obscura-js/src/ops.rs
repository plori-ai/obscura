use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex as StdMutex};
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering as AtomicOrdering};

#[cfg(feature = "browser")]
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use deno_core::Extension;
use deno_core::JsBuffer;
use deno_core::OpState;
#[cfg(feature = "browser")]
use deno_core::{AsyncResult, Resource};
use deno_core::{CancelFuture, CancelHandle};
use deno_core::op2;
use deno_core::v8;
use obscura_dom::tree::{AttachShadowError, ShadowRootMode};
use obscura_dom::{DomTree, NodeData, NodeId};
#[cfg(feature = "stealth")]
use obscura_net::StealthHttpClient;
#[cfg(feature = "browser")]
use obscura_net::{
    CallbackRegistry, CookieJar, ObscuraHttpClient, RequestInfo, ResourceType, Response,
    SameSiteContext, same_site,
};
#[cfg(all(feature = "browser", feature = "render"))]
use obscura_net::ResourceRequest;
#[cfg(feature = "browser")]
use tokio::sync::Mutex;

#[cfg(feature = "render")]
use serde::Deserialize;

#[cfg(feature = "browser")]
use crate::import_map::ImportMap;
use crate::write_stream::DocumentWriteStream;

#[cfg(feature = "browser")]
pub type InterceptCallback = Arc<
    Mutex<
        Option<Box<dyn Fn(String, String, String) -> Option<(u16, String, String)> + Send + Sync>>,
    >,
>;

#[cfg(feature = "browser")]
#[derive(Debug)]
pub enum InterceptResolution {
    Continue {
        url: Option<String>,
        method: Option<String>,
        headers: Option<HashMap<String, String>>,
        /// Already-decoded request body. Bytes rather than `String`: a POST the
        /// client rewrites may be a protobuf, a gzip stream or a multipart part,
        /// and passing those through `String` replaces every non-UTF-8 sequence
        /// with U+FFFD before they reach the wire.
        body: Option<Vec<u8>>,
    },
    Fulfill {
        status: u16,
        headers: HashMap<String, String>,
        /// Lossy UTF-8 view of the fulfilled body, for text consumers.
        body: String,
        /// The exact fulfilled body as standard base64. CDP delivers the
        /// fulfillRequest body base64-encoded; carrying it through unchanged
        /// lets the bootstrap fetch layer reconstruct the exact bytes
        /// (`_base64ToUint8Array`) instead of a `from_utf8_lossy` corruption
        /// of any non-UTF-8 payload (image, font, protobuf). See #912.
        body_base64: String,
    },
    Fail {
        reason: String,
    },
    ContinueResponse {
        status: Option<u16>,
        headers: Option<HashMap<String, String>>,
    },
    FulfillResponse {
        status: u16,
        headers: HashMap<String, String>,
        body: Option<Vec<u8>>,
    },
}

#[cfg(feature = "browser")]
pub struct InterceptedRequest {
    pub request_id: String,
    pub network_id: Option<String>,
    pub page_id: String,
    pub url: String,
    pub method: String,
    pub headers: HashMap<String, String>,
    pub resource_type: String,
    pub auth_challenge: Option<AuthenticationChallenge>,
    pub response: Option<InterceptedResponse>,
    pub resolver: tokio::sync::oneshot::Sender<InterceptResolution>,
}

#[cfg(feature = "browser")]
pub struct InterceptedResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Arc<obscura_net::interceptor::HeldResponseBody>,
    pub emit_request_event: bool,
}

#[cfg(feature = "browser")]
#[derive(Debug, Clone)]
pub struct AuthenticationChallenge {
    pub source: String,
    pub origin: String,
    pub scheme: String,
    pub realm: String,
}

#[cfg(feature = "browser")]
#[derive(Clone)]
struct BasicAuthHandler {
    tx: tokio::sync::mpsc::UnboundedSender<InterceptedRequest>,
    page_id: String,
    request_id: String,
    resource_type: String,
}

#[cfg(feature = "browser")]
impl BasicAuthHandler {
    async fn credentials(&self, url: &str, method: &str, headers: &HashMap<String, String>, challenge: &str) -> Option<String> {
        let (scheme, parameters) = challenge.split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("basic") { return None; }
        let realm = parameters.split(',').filter_map(|part| part.trim().split_once('='))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case("realm"))
            .map(|(_, value)| value.trim().trim_matches('"').to_string()).unwrap_or_default();
        let origin = url::Url::parse(url).ok()?.origin().ascii_serialization();
        let (resolver, resolution) = tokio::sync::oneshot::channel();
        self.tx.send(InterceptedRequest { request_id: self.request_id.clone(), page_id: self.page_id.clone(),
            url: url.to_string(), method: method.to_string(), headers: headers.clone(), resource_type: self.resource_type.clone(),
            network_id: None, auth_challenge: Some(AuthenticationChallenge { source: "Server".into(), origin, scheme: "basic".into(), realm }), response: None, resolver }).ok()?;
        let InterceptResolution::Continue { headers: Some(headers), .. } = resolution.await.ok()? else { return None; };
        headers.into_iter().find(|(name, _)| name.eq_ignore_ascii_case("authorization")).map(|(_, value)| value)
    }
}

#[cfg(feature = "browser")]
pub fn next_subresource_interception_id() -> String {
    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    format!("subresource-{}", NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// A CDP Fetch request pattern. A missing resource type matches every type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CdpRequestPattern {
    pub url_pattern: String,
    pub resource_type: Option<String>,
}

#[cfg(feature = "browser")]
pub fn matches_cdp_request_patterns(patterns: Option<&[CdpRequestPattern]>, url: &str, resource_type: &str) -> bool {
    let Some(patterns) = patterns else { return true; };
    patterns.iter().any(|pattern| {
        pattern.resource_type.as_deref().is_none_or(|kind| kind == resource_type
            || (resource_type == "XHR" && kind == "Fetch"))
            && url_matches_cdp_pattern(&pattern.url_pattern, url)
    })
}

#[cfg(feature = "browser")]
#[derive(Clone)]
pub struct CdpResponseHook {
    pub tx: tokio::sync::mpsc::UnboundedSender<InterceptedRequest>,
    pub page_id: String,
    pub request_id: String,
    pub resource_type: String,
    pub request_headers: HashMap<String, String>,
    pub patterns: Arc<Vec<CdpRequestPattern>>,
    pub request_was_paused: bool,
    pub handle_auth: bool,
    pub fired: Arc<std::sync::atomic::AtomicBool>,
    pub max_body_bytes: usize,
    pub sequence: Arc<std::sync::atomic::AtomicU32>,
}

#[cfg(feature = "browser")]
#[async_trait::async_trait]
impl obscura_net::interceptor::ResponseInterceptor for CdpResponseHook {
    async fn authenticate(&self, url: &url::Url, method: &str,
        headers: &HashMap<String, String>, challenge: &str) -> Option<String> {
        let kind = if self.resource_type == "Fetch" { "XHR" } else { self.resource_type.as_str() };
        if !self.handle_auth || matches_cdp_request_patterns(Some(&self.patterns), url.as_str(), kind) {
            return None;
        }
        BasicAuthHandler { tx: self.tx.clone(), page_id: self.page_id.clone(),
            request_id: self.request_id.clone(), resource_type: self.resource_type.clone() }
            .credentials(url.as_str(), method, headers, challenge).await
    }

    async fn intercept_response(&self, url: &url::Url, method: &str, status: u16,
        headers: HashMap<String, String>, body: obscura_net::interceptor::ResponseBodyFuture,
    ) -> Result<obscura_net::interceptor::ResponseInterception, String> {
        use obscura_net::interceptor::{HeldResponseBody, ResponseInterception};
        let resource_type = if self.resource_type == "Fetch" { "XHR" } else { self.resource_type.as_str() };
        if !matches_cdp_request_patterns(Some(&self.patterns), url.as_str(), resource_type) {
            return Ok(ResponseInterception { status, headers, body });
        }
        let body = Arc::new(HeldResponseBody::new(body));
        self.fired.store(true, std::sync::atomic::Ordering::Relaxed);
        let sequence = self.sequence.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pause_id = if sequence == 0 { self.request_id.clone() } else { format!("{}-response-{}", self.request_id, sequence) };
        let (resolver, resolution) = tokio::sync::oneshot::channel();
        let request = InterceptedRequest {
            request_id: pause_id, network_id: Some(self.request_id.clone()), page_id: self.page_id.clone(), url: url.to_string(), method: method.to_string(),
            headers: self.request_headers.clone(), resource_type: self.resource_type.clone(), auth_challenge: None,
            response: Some(InterceptedResponse { status, headers: headers.clone(), body: body.clone(), emit_request_event: !self.request_was_paused || sequence > 0 }), resolver,
        };
        self.tx.send(request).map_err(|_| "response interception channel closed".to_string())?;
        let resolution = resolution.await.map_err(|_| "response interception cancelled".to_string())?;
        let (status, headers, replacement) = match resolution {
            InterceptResolution::ContinueResponse { status: changed, headers: changed_headers } =>
                (changed.unwrap_or(status), changed_headers.map(obscura_net::client::normalize_intercepted_headers).unwrap_or(headers), None),
            InterceptResolution::Continue { .. } => (status, headers, None),
            InterceptResolution::FulfillResponse { status, headers, body } =>
                (status, obscura_net::client::normalize_intercepted_headers(headers), body),
            InterceptResolution::Fail { reason } => return Err(reason),
            InterceptResolution::Fulfill { status, headers, body, body_base64 } => {
                let bytes = if body_base64.is_empty() { body.into_bytes() } else { BASE64.decode(body_base64).map_err(|e| e.to_string())? };
                (status, headers, Some(bytes))
            }
        };
        if replacement.as_ref().is_some_and(|bytes| bytes.len() > self.max_body_bytes) {
            return Err("fulfilled response exceeds the body limit".into());
        }
        let body: obscura_net::interceptor::ResponseBodyFuture = match replacement {
            Some(bytes) => Box::pin(async move { Ok(bytes) }),
            None => Box::pin(async move { body.bytes().await.map(|bytes| bytes.as_ref().clone()) }),
        };
        Ok(ResponseInterception { status, headers, body })
    }
}

#[cfg(feature = "browser")]
#[derive(Debug, Clone)]
pub struct StoredNetworkResponseBody {
    pub body: String,
    pub base64_encoded: bool,
}

/// Retain transport bytes once; text decoding is only a DevTools presentation.
#[cfg(feature = "browser")]
#[derive(Debug, Clone)]
pub enum CachedNetworkResponseBody {
    Raw { bytes: Vec<u8>, content_type: Option<String> },
    // Already-decoded static resources keep their existing native store path.
    Bytes { bytes: Vec<u8>, base64_encoded: bool },
    Encoded(StoredNetworkResponseBody),
}

#[cfg(feature = "browser")]
impl CachedNetworkResponseBody {
    pub fn raw(bytes: &[u8], content_type: Option<&str>) -> Self {
        Self::Raw { bytes: bytes.to_vec(), content_type: content_type.map(str::to_string) }
    }

    pub fn decoded(&self) -> StoredNetworkResponseBody {
        match self {
            Self::Encoded(body) => body.clone(),
            Self::Bytes { bytes, base64_encoded } => StoredNetworkResponseBody {
                body: if *base64_encoded { BASE64.encode(bytes) } else { String::from_utf8_lossy(bytes).into_owned() },
                base64_encoded: *base64_encoded,
            },
            Self::Raw { bytes, content_type } => {
                match obscura_net::encoding::decode_devtools_response_body(bytes, content_type.as_deref()) {
                    Some(body) => StoredNetworkResponseBody { body, base64_encoded: false },
                    None => StoredNetworkResponseBody { body: BASE64.encode(bytes), base64_encoded: true },
                }
            }
        }
    }

    pub fn raw_bytes(&self) -> Option<(Vec<u8>, bool)> {
        match self {
            Self::Raw { bytes, content_type } => {
                let text_like = content_type.as_deref().map_or(true, |header| {
                    let mime = header.split(';').next().unwrap_or(header).trim().to_ascii_lowercase();
                    mime.is_empty() || mime.starts_with("text/")
                        || matches!(mime.as_str(), "application/json" | "application/xml"
                            | "application/xhtml+xml" | "application/javascript"
                            | "application/ecmascript" | "image/svg+xml")
                        || mime.ends_with("+json") || mime.ends_with("+xml")
                });
                Some((bytes.clone(), !text_like))
            }
            Self::Bytes { bytes, base64_encoded } => Some((bytes.clone(), *base64_encoded)),
            Self::Encoded(body) => Some((if body.base64_encoded {
                BASE64.decode(body.body.as_bytes()).ok()?
            } else { body.body.as_bytes().to_vec() }, body.base64_encoded)),
        }
    }

    pub fn into_bytes(self) -> Option<Vec<u8>> {
        match self {
            Self::Raw { bytes, .. } => Some(bytes),
            Self::Bytes { bytes, .. } => Some(bytes),
            Self::Encoded(body) if body.base64_encoded => BASE64.decode(body.body.as_bytes()).ok(),
            Self::Encoded(body) => Some(body.body.into_bytes()),
        }
    }
}

/// A network request made from page JS (fetch()/XHR/dynamic resource) recorded
/// so the CDP layer can emit Network.requestWillBeSent / responseReceived for
/// it. Static navigation subresources go through Page::record_network_event;
/// this is the parallel channel for script-initiated requests, which run in the
/// V8 op layer and would otherwise never surface as CDP Network events (#406).
/// ES-module graph responses share this queue through the module loader.
#[derive(Debug, Clone)]
pub struct JsNetworkEvent {
    /// Matches the request id under which the body is stored, so CDP
    /// Network.getResponseBody resolves for the same request.
    pub request_id: String,
    /// The interception consumer already received the request start.
    pub intercepted: bool,
    pub url: String,
    pub method: String,
    pub request_headers: HashMap<String, String>,
    pub resource_type: String,
    pub status: u16,
    pub response_headers: HashMap<String, String>,
    pub body_size: usize,
    pub timestamp: f64,
    pub error_text: Option<String>,
}

#[cfg(feature = "render")]
pub use obscura_render::ImageRequestProfile;

/// A live Canvas2D backing store retained from V8. `JsBuffer` owns a shared
/// reference to the ArrayBuffer backing store, so the pixels stay valid while
/// the canvas wrapper and native page state share it. Paint only borrows these
/// bytes synchronously while JavaScript is not executing.
#[cfg(feature = "render")]
pub(crate) struct CanvasBackingSurface {
    pub width: u32,
    pub height: u32,
    pub pixels: CanvasPixels,
    budget: Rc<Cell<usize>>,
}

#[cfg(feature = "render")]
impl Drop for CanvasBackingSurface {
    fn drop(&mut self) {
        self.budget.set(self.budget.get().saturating_sub(self.pixels.as_ref().len()));
    }
}

#[cfg(all(feature = "render", not(all(feature = "native-webgl", target_os = "linux"))))]
pub(crate) type CanvasPixels = JsBuffer;

#[cfg(all(feature = "native-webgl", target_os = "linux"))]
pub(crate) enum CanvasPixels {
    JavaScript(JsBuffer),
    Native { bytes: Vec<u8>, session: Option<obscura_webgl::Session>, presentation: Option<(bool, bool, bool)>, resize_pending: bool, composited: std::cell::Cell<bool>, dirty: bool },
}

#[cfg(all(feature = "native-webgl", target_os = "linux"))]
impl AsRef<[u8]> for CanvasPixels {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::JavaScript(buffer) => buffer.as_ref(),
            Self::Native { bytes, .. } => bytes,
        }
    }
}

#[cfg(all(feature = "native-webgl", target_os = "linux"))]
impl std::ops::Deref for CanvasPixels {
    type Target = [u8];
    fn deref(&self) -> &[u8] { self.as_ref() }
}

#[cfg(all(feature = "native-webgl", target_os = "linux"))]
impl std::ops::DerefMut for CanvasPixels {
    fn deref_mut(&mut self) -> &mut [u8] {
        match self {
            Self::JavaScript(buffer) => &mut *buffer,
            Self::Native { bytes, .. } => bytes,
        }
    }
}

/// Canvas2D surfaces hold premultiplied pixels; a native drawing buffer keeps its negotiated alpha.
#[cfg(feature = "render")]
fn premultiplied_canvas_pixels(pixels: &CanvasPixels) -> std::borrow::Cow<'_, [u8]> {
    #[cfg(all(feature = "native-webgl", target_os = "linux"))]
    if let CanvasPixels::Native { bytes, presentation, .. } = pixels {
        if !matches!(presentation, Some((true, _, _))) {
            let mut bytes = bytes.clone();
            for pixel in bytes.chunks_exact_mut(4) {
                let alpha = u16::from(pixel[3]);
                for channel in &mut pixel[..3] {
                    *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
                }
            }
            return bytes.into();
        }
    }
    AsRef::<[u8]>::as_ref(pixels).into()
}

#[cfg(feature = "render")]
pub(crate) const MAX_CANVAS_SURFACE_BYTES: usize = 256 * 1024 * 1024;

const NAVIGATION_TIMING_FIELDS: [&str; 10] = [
    "navigationStart", "fetchStart", "responseEnd", "domLoading", "domInteractive",
    "domContentLoadedEventStart", "domContentLoadedEventEnd", "domComplete",
    "loadEventStart", "loadEventEnd",
];

/// Observed document milestones, anchored once to the epoch and advanced by
/// the monotonic clock. Unavailable transport details are not synthesized.
#[derive(Clone)]
pub struct NavigationTiming {
    pub time_origin: f64,
    origin: std::time::Instant,
    values: [u64; 10],
    /// The protocol the document arrived over; `None` without an HTTP response.
    #[cfg(feature = "browser")]
    pub protocol: Option<obscura_net::identity::DocumentProtocol>,
}

impl Default for NavigationTiming {
    fn default() -> Self {
        let origin = std::time::Instant::now();
        let time_origin = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64() * 1_000.0;
        let mut values = [0; 10];
        values[0] = time_origin as u64;
        Self {
            time_origin, origin, values,
            #[cfg(feature = "browser")]
            protocol: None,
        }
    }
}

impl NavigationTiming {
    pub(crate) fn load_pending(&self) -> bool {
        self.value("domContentLoadedEventEnd").is_some_and(|time| time != 0)
            && self.value("loadEventStart") == Some(0)
    }

    fn value(&self, name: &str) -> Option<u64> {
        NAVIGATION_TIMING_FIELDS.iter().position(|field| *field == name)
            .map(|index| self.values[index])
    }

    pub fn record(&mut self, name: &str) {
        if let Some(index) = NAVIGATION_TIMING_FIELDS.iter().position(|field| *field == name) {
            // document.open/close and synthetic events must not replace the
            // first navigation's already-completed milestones.
            if self.values[index] == 0 {
                self.values[index] = (self.time_origin + self.origin.elapsed().as_secs_f64() * 1_000.0) as u64;
            }
        }
    }
}

/// Per-origin key/value store behind `localStorage` and `sessionStorage`.
///
/// Web Storage used to be a plain JS object inside the V8 realm, and
/// `Page::init_js` builds a new realm on every navigation, so every entry was
/// lost on the next document load (issue #678). Keeping the data here, keyed by
/// origin, makes an entry survive realm teardown: `localStorage` on the
/// BrowserContext so every page in a context shares it, `sessionStorage` on the
/// Page so it crosses same-origin navigation without ever leaving the tab.
///
/// This implementation retains insertion order for reproducible enumeration.
#[cfg(feature = "browser")]
const LOCAL_STORAGE_ORIGIN_LIMIT: usize = 5 * 1024 * 1024;
#[cfg(feature = "browser")]
const LOCAL_STORAGE_TOTAL_LIMIT: usize = 32 * 1024 * 1024;
#[cfg(feature = "browser")]
const LOCAL_STORAGE_ORIGIN_COUNT_LIMIT: usize = 256;

#[cfg(feature = "browser")]
#[derive(Clone, Default)]
struct OriginStorageEntries {
    items: Vec<Arc<(String, String)>>,
    indices: HashMap<String, usize>,
    bytes: usize,
}

#[cfg(feature = "browser")]
#[derive(Default)]
struct OriginStorageInner {
    origins: HashMap<String, Arc<OriginStorageEntries>>,
    bytes: usize,
    changed: HashSet<String>,
}

#[cfg(feature = "browser")]
#[derive(Default)]
pub struct OriginStorage {
    inner: std::sync::Mutex<OriginStorageInner>,
}

#[cfg(feature = "browser")]
impl OriginStorage {
    fn lock(&self) -> std::sync::MutexGuard<'_, OriginStorageInner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Independent store; each origin stays shared until its first mutation.
    pub fn isolated_snapshot(&self) -> Self {
        let inner = self.lock();
        Self {
            inner: std::sync::Mutex::new(OriginStorageInner {
                origins: inner.origins.clone(),
                bytes: inner.bytes,
                changed: HashSet::new(),
            }),
        }
    }

    pub fn snapshot(&self, origin: &str) -> Vec<(String, String)> {
        self.lock().origins.get(origin).map(|entries|
            entries.items.iter().map(|entry| entry.as_ref().clone()).collect()).unwrap_or_default()
    }

    pub fn get(&self, origin: &str, key: &str) -> Option<String> {
        self.lock().origins.get(origin)
            .and_then(|entries| entries.indices.get(key).and_then(|index| entries.items.get(*index)))
            .map(|entry| entry.1.clone())
    }

    pub fn len(&self, origin: &str) -> usize {
        self.lock().origins.get(origin).map_or(0, |entries| entries.items.len())
    }

    pub fn key(&self, origin: &str, index: usize) -> Option<String> {
        self.lock().origins.get(origin).and_then(|entries| entries.items.get(index))
            .map(|entry| entry.0.clone())
    }

    /// Refuse writes over budget without changing the previous value.
    pub fn set(&self, origin: &str, key: String, value: String) -> bool {
        let mut inner = self.lock();
        if !inner.origins.contains_key(origin)
            && inner.origins.len() >= LOCAL_STORAGE_ORIGIN_COUNT_LIMIT { return false; }
        let entries = inner.origins.get(origin);
        let index = entries.and_then(|entries| entries.indices.get(&key).copied());
        let previous = entries.and_then(|entries| index.and_then(|index| entries.items.get(index)));
        if previous.is_some_and(|previous| previous.1 == value) { return true; }
        let previous_bytes = previous.map_or(0, |entry| entry.0.len() + entry.1.len());
        let origin_bytes = entries.map_or(0, |entries| entries.bytes);
        let new_bytes = key.len() + value.len();
        let next_origin_bytes = origin_bytes.saturating_sub(previous_bytes) + new_bytes;
        let next_total_bytes = inner.bytes.saturating_sub(previous_bytes) + new_bytes;
        if next_origin_bytes > LOCAL_STORAGE_ORIGIN_LIMIT || next_total_bytes > LOCAL_STORAGE_TOTAL_LIMIT {
            return false;
        }
        let entries = Arc::make_mut(inner.origins.entry(origin.to_string()).or_default());
        if let Some(index) = index {
            entries.items[index] = Arc::new((key, value));
        } else {
            entries.indices.insert(key.clone(), entries.items.len());
            entries.items.push(Arc::new((key, value)));
        }
        entries.bytes = next_origin_bytes;
        inner.bytes = next_total_bytes;
        inner.changed.insert(origin.to_string());
        true
    }

    pub fn remove(&self, origin: &str, key: &str) {
        let mut inner = self.lock();
        let removed = inner.origins.get_mut(origin).and_then(|entries| {
            let index = entries.indices.get(key).copied()?;
            let entries = Arc::make_mut(entries);
            entries.indices.remove(key);
            let removed = entries.items.remove(index);
            entries.bytes -= removed.0.len() + removed.1.len();
            for (index, entry) in entries.items.iter().enumerate().skip(index) {
                if let Some(position) = entries.indices.get_mut(&entry.0) { *position = index; }
            }
            Some(removed)
        });
        if let Some(removed) = removed {
            inner.bytes -= removed.0.len() + removed.1.len();
            if inner.origins.get(origin).is_some_and(|entries| entries.items.is_empty()) { inner.origins.remove(origin); }
            inner.changed.insert(origin.to_string());
        }
    }

    pub fn entries(&self) -> Vec<(String, Vec<(String, String)>)> {
        let inner = self.lock();
        let mut out: Vec<_> = inner.origins.iter()
            .map(|(origin, entries)| (origin.clone(),
                entries.items.iter().map(|entry| entry.as_ref().clone()).collect())).collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Restore a validated profile without scheduling a disk rewrite.
    pub fn load(&self, origin: &str, items: Vec<(String, String)>) -> bool {
        let mut indices = HashMap::new();
        let mut bytes = 0usize;
        for (index, (name, value)) in items.iter().enumerate() {
            bytes = bytes.saturating_add(name.len()).saturating_add(value.len());
            if bytes > LOCAL_STORAGE_ORIGIN_LIMIT { return false; }
            if indices.insert(name.clone(), index).is_some() { return false; }
        }
        let mut inner = self.lock();
        if !items.is_empty() && !inner.origins.contains_key(origin)
            && inner.origins.len() >= LOCAL_STORAGE_ORIGIN_COUNT_LIMIT { return false; }
        let previous_bytes = inner.origins.get(origin).map_or(0, |old| old.bytes);
        let next_bytes = inner.bytes.saturating_sub(previous_bytes).saturating_add(bytes);
        if next_bytes > LOCAL_STORAGE_TOTAL_LIMIT { return false; }
        if items.is_empty() { inner.origins.remove(origin); }
        else {
            let items = items.into_iter().map(Arc::new).collect();
            inner.origins.insert(origin.to_string(), Arc::new(OriginStorageEntries { items, indices, bytes }));
        }
        inner.bytes = next_bytes;
        inner.changed.remove(origin);
        true
    }

    pub fn changed_origins(&self) -> Vec<String> {
        let mut origins: Vec<_> = self.lock().changed.iter().cloned().collect();
        origins.sort();
        origins
    }

    /// Merge changed keys without replacing another connection's untouched values.
    /// A false result means at least one changed value exceeded the destination budget.
    pub fn merge_changes(&self, initial: &Self, current: &Self) -> bool {
        let changed = {
            let current = current.lock();
            let mut changed: Vec<_> = current.changed.iter()
                .map(|origin| (origin.clone(), current.origins.get(origin).cloned())).collect();
            changed.sort_by(|a, b| a.0.cmp(&b.0));
            changed
        };
        let mut accepted = true;
        for (origin, current) in changed {
            let initial = initial.lock().origins.get(&origin).cloned();
            if let Some(initial) = &initial {
                for entry in &initial.items {
                    if !current.as_ref().is_some_and(|entries| entries.indices.contains_key(&entry.0)) {
                        self.remove(&origin, &entry.0);
                    }
                }
            }
            if let Some(current) = current {
                for entry in &current.items {
                    let previous = initial.as_ref().and_then(|entries|
                        entries.indices.get(&entry.0).and_then(|index| entries.items.get(*index)));
                    if previous.is_some_and(|previous|
                        Arc::ptr_eq(previous, entry) || previous.1 == entry.1) { continue; }
                    if !self.set(&origin, entry.0.clone(), entry.1.clone()) { accepted = false; }
                }
            }
        }
        accepted
    }

    /// One lock fences mutations and competing writers through acknowledgement.
    pub fn flush_changed(&self, mut write: impl FnMut(&str, &[(String, String)]) -> bool) {
        let mut inner = self.lock();
        let mut origins: Vec<_> = inner.changed.iter().cloned().collect();
        origins.sort();
        for origin in origins {
            let entries: Vec<_> = inner.origins.get(&origin).map(|entries|
                entries.items.iter().map(|entry| entry.as_ref().clone()).collect()).unwrap_or_default();
            if write(&origin, &entries) {
                inner.changed.remove(&origin);
            }
        }
    }

    pub fn is_dirty(&self) -> bool { !self.lock().changed.is_empty() }

    pub fn clear(&self, origin: &str) {
        let mut inner = self.lock();
        if let Some(entries) = inner.origins.remove(origin) {
            inner.bytes -= entries.bytes;
            inner.changed.insert(origin.to_string());
        }
    }
}

#[derive(Default)]
struct StorageOriginCache {
    url: String,
    inherited_origin: Option<String>,
    origin: String,
}

struct FormCacheBuffer {
    generation: Arc<AtomicU64>,
    backing_store: v8::SharedRef<v8::BackingStore>,
    publisher: Arc<StdMutex<FormCachePublisher>>,
    observer: Option<Arc<dyn Fn(u64) + Send + Sync>>,
}

struct FormCachePublisher {
    backing_store: v8::SharedRef<v8::BackingStore>,
    generation: std::sync::Weak<AtomicU64>,
}

impl FormCachePublisher {
    fn publish(&self, generation: u64) {
        let words = self.backing_store.data().expect("fixed form cache backing storage").cast::<u32>().as_ptr();
        // The pinned eight-byte V8 allocation was checked for u32 alignment.
        unsafe {
            AtomicU32::from_ptr(words).store(generation as u32, AtomicOrdering::Relaxed);
            AtomicU32::from_ptr(words.add(1)).store((generation >> 32) as u32, AtomicOrdering::Relaxed);
        }
    }
}

fn form_cache_observer(
    publisher: Arc<StdMutex<FormCachePublisher>>,
    owner: std::sync::Weak<AtomicU64>,
) -> Arc<dyn Fn(u64) + Send + Sync> {
    Arc::new(move |generation| {
        let publisher = publisher.lock().expect("form cache backing storage poisoned");
        // A retired document can still be retained by native callers.
        if !std::sync::Weak::ptr_eq(&owner, &publisher.generation) { return; }
        publisher.publish(generation);
    })
}

#[cfg(feature = "render")]
mod hidden_geometry;
#[cfg(feature = "render")]
use hidden_geometry::HiddenGeometry;

pub struct PendingNavigation {
    pub url: String,
    pub method: String,
    pub body: Vec<u8>,
    pub content_type: Option<String>,
}

pub struct ObscuraState {
    pub dom: Option<DomTree>,
    pub(crate) current_script: Option<NodeId>,
    form_cache_buffer: Option<FormCacheBuffer>,
    pub url: String,
    /// Initial about:blank and srcdoc documents retain their creator's base and origin.
    pub(crate) about_base_url: Option<String>,
    pub(crate) inherited_origin: Option<String>,
    pub(crate) scripting_enabled: bool,
    pub(crate) sandbox_opaque_origin: bool,
    storage_origin_cache: RefCell<StorageOriginCache>,
    /// WHATWG canonical name of the document's character encoding (e.g.
    /// "UTF-8", "EUC-JP"). Backs `document.characterSet` and the URL query
    /// encoding override for `<a>`/`<area>` hrefs in legacy-charset documents.
    pub encoding: String,
    /// MIME type of the document's main resource, lowercased and without
    /// parameters. Backs `document.contentType`; a `text/plain` navigation
    /// must not report `text/html` just because the URL has no extension.
    pub content_type: String,
    pub title: String,
    /// (reduced motion, dark scheme), shared by every document in this page.
    pub(crate) media_preferences: Rc<Cell<(bool, bool)>>,
    /// URL of the document that initiated this document's navigation. Direct
    /// browser/API navigations leave this empty; document-initiated
    /// navigations set it to the source document URL.
    pub referrer: String,
    /// Last-Modified of this document response, if one was supplied.
    pub document_last_modified: Option<String>,
    /// Fingerprint noise is shared by all frames in a page.
    pub(crate) fingerprint_seed: Rc<Cell<Option<i32>>>,
    pub navigation_timing: NavigationTiming,
    pub blocked_urls: Vec<String>,
    #[cfg(feature = "browser")]
    pub cookie_jar: Option<Arc<CookieJar>>,
    /// BrowserContext-scoped `localStorage`. Shared by every page of one
    /// context and keyed by origin, so a realm rebuild cannot lose it.
    #[cfg(feature = "browser")]
    pub local_storage: Option<Arc<OriginStorage>>,
    /// Browsing-context-scoped `sessionStorage`. Owned by the Page and keyed by
    /// origin: an entry survives realm teardown on a same-origin navigation but
    /// never leaves the tab (issue #678).
    #[cfg(feature = "browser")]
    pub session_storage: Option<Arc<OriginStorage>>,
    #[cfg(feature = "browser")]
    pub indexed_db: Arc<crate::indexed_db::IndexedDbStorage>,
    #[cfg(feature = "browser")]
    pub(crate) indexed_db_owner: Option<crate::indexed_db::IndexedDbOwner>,
    #[cfg(feature = "browser")]
    pub http_client: Option<Arc<ObscuraHttpClient>>,
    /// The owning page's passive on_request/on_response callbacks (issue
    /// #408). Page-scoped, so scripted fetch()/XHR observation stays local to
    /// the page that registered it.
    #[cfg(feature = "browser")]
    pub callbacks: Option<Arc<CallbackRegistry>>,
    /// When set (stealth mode), scripted fetch()/XHR is routed through the wreq
    /// client so the request carries the Chrome TLS fingerprint and client
    /// hints instead of the rustls ClientHello op_fetch_url would otherwise send.
    #[cfg(feature = "stealth")]
    pub stealth_client: Option<Arc<StealthHttpClient>>,
    pub pending_navigation: Option<PendingNavigation>,
    /// The tab's session history as the owning page sees it: entry URLs, the
    /// index of this document's first entry, and the current index. Empty
    /// for frames and for runtimes outside a page, where `history` only
    /// covers the document's own same-document entries.
    pub session_history: SessionHistory,
    /// Session history index a cross-document `history.go()` asked for. It
    /// travels with `pending_navigation`, which carries the entry's URL, so
    /// the page can move its cursor instead of appending an entry.
    pub pending_history_traversal: Option<usize>,
    #[cfg(feature = "browser")]
    pub intercept_tx: Option<tokio::sync::mpsc::UnboundedSender<InterceptedRequest>>,
    pub intercept_enabled: bool,
    pub handle_auth_requests: bool,
    pub network_offline: Arc<std::sync::atomic::AtomicBool>,
    pub network_cache_disabled: Arc<std::sync::atomic::AtomicBool>,
    pub network_reporting_enabled: bool,
    pub extra_http_headers: HashMap<String, String>,
    /// `Fetch.enable` URL patterns. Only matching fetch()/XHR requests are
    /// sent to the interception channel; empty means every request.
    pub intercept_url_patterns: Vec<String>,
    #[cfg(feature = "browser")]
    pub cdp_request_patterns: Option<std::sync::Arc<Vec<CdpRequestPattern>>>,
    #[cfg(feature = "browser")]
    pub cdp_response_patterns: Option<std::sync::Arc<Vec<CdpRequestPattern>>>,
    pub intercept_page_id: String,
    /// Blob URL bytes and MIME types, shared by the page's realms.
    #[cfg(feature = "browser")]
    pub blob_urls: HashMap<String, (String, Vec<u8>)>,
    // Queue of (binding_name, payload) calls made by page JS via the
    // `op_binding_called` op. Drained by the CDP layer after each dispatch
    // and emitted as `Runtime.bindingCalled` events.
    pub pending_binding_calls: Vec<(String, String)>,
    // Console calls and uncaught script exceptions, in occurrence order.
    // The CDP layer drains this after commands and autonomous event-loop turns.
    pub pending_runtime_events: VecDeque<RuntimeEvent>,
    pub runtime_events_enabled: bool,
    pub pending_console_messages: VecDeque<String>,
    pub console_messages_enabled: bool,
    pub runtime_exception_counter: u64,
    #[cfg(feature = "browser")]
    pub network_response_bodies: HashMap<String, CachedNetworkResponseBody>,
    #[cfg(feature = "browser")]
    pub network_response_body_order: VecDeque<String>,
    // Absolute URLs requested via JS fetch() / XHR (op_fetch_url), in request
    // order. Surfaced by `--dump assets` so resources pulled in by script, not
    // just static DOM attributes, are listed (issue #301).
    pub fetched_urls: Vec<String>,
    // Network events for script-initiated requests (fetch/XHR/dynamic resource),
    // drained by the Page into its network_events so the CDP layer emits
    // Network.requestWillBeSent / responseReceived for them (issue #406).
    pub js_network_events: Vec<JsNetworkEvent>,
    // Frame documents that have been fetched and are waiting for a realm.
    // Building one needs the whole runtime, which an op cannot reach, so
    // `op_frame_document_ready` queues here and the Page drains it between
    // event loop turns. Same shape as `pending_binding_calls`.
    pub pending_frames: Vec<PendingFrame>,
    /// Total URL, HTML, and response metadata bytes held by `pending_frames`.
    pub pending_frame_bytes: usize,
    pub frame_id_counter: u32,
    /// Which frame this state belongs to; 0 is the page's own realm.
    pub frame_id: u32,
    /// Which frame is the parent browsing context; 0 is the page's own realm.
    pub parent_frame_id: u32,
    // postMessage traffic between realms, waiting to be delivered. A realm
    // cannot reach another realm's context on its own, so the message is queued
    // here and the Page dispatches it, the same way frames themselves are
    // built. Queued on the *page's* state whichever realm sent it, so one drain
    // sees the traffic of the whole tree.
    pub pending_frame_messages: Vec<PendingFrameMessage>,
    /// Bytes of payload currently queued above, tracked rather than summed so
    /// the cap costs nothing per message.
    pub pending_frame_message_bytes: usize,
    /// Allocated only when a message transfers ports between frame realms.
    pending_port_transfers: Option<Rc<RefCell<PortTransferRegistry>>>,
    next_port_transfer_id: u32,
    /// Requests initiated by this runtime only. Browser contexts share their
    /// transport client across pages, so the client's aggregate counter cannot
    /// be used as a page-readiness signal.
    pub page_in_flight: Arc<std::sync::atomic::AtomicU32>,
    pub frame_fetches: Arc<std::sync::atomic::AtomicU32>,
    /// Monotonic generation for observable changes to the connected document.
    /// The browser settle policy samples this to distinguish useful deferred
    /// rendering work from unrelated long-lived timers.
    pub activity_generation: u64,
    /// Monotonic identity of the currently installed document. Async resource
    /// completions use this to discard bytes and lifecycle results belonging
    /// to a navigation that has already been replaced.
    pub document_generation: u64,
    /// Cached document base URL. Computing it walks the tree and runs the selector engine, and
    /// the JS layer asks for it on every relative URL, including the URL parts of `<a>`.
    /// Interior mutability so the read path keeps its shared borrow.
    pub base_url_cache: RefCell<Option<BaseUrlCache>>,
    /// Final image/font-aware layout shared by CSSOM geometry and screenshots.
    /// DOM/style/viewport changes clear this value but retain resource bytes.
    #[cfg(feature = "render")]
    pub prepared_render: Option<obscura_render::PreparedRender>,
    #[cfg(feature = "render")]
    hidden_geometry: Option<(NodeId, u64, u64, obscura_render::CssMediaType, obscura_render::PreparedRender)>,
    #[cfg(feature = "render")]
    frame_classified_activity: u64,
    #[cfg(feature = "render")]
    frame_paint_generation: u64,
    #[cfg(feature = "render")]
    pub(crate) frame_paint_nodes: Option<HashMap<NodeId, obscura_render::frame_change::RasterChange>>,
    #[cfg(feature = "render")]
    pub(crate) unscoped_raster_change: bool,
    #[cfg(feature = "render")]
    pub(crate) measure_video: bool,
    #[cfg(feature = "render")]
    pub(crate) unclassified_mutation: Option<String>,
    #[cfg(feature = "render")]
    pub(crate) dropped_paint_nodes: Option<String>,
    #[cfg(feature = "render")]
    pub(crate) frame_composite_generation: u64,
    #[cfg(feature = "render")]
    pub(crate) view_transitions: crate::view_transition::Transitions,
    #[cfg(feature = "render")]
    video_realm: u64,
    #[cfg(feature = "render")]
    frame_layout_generation: u64,
    #[cfg(feature = "render")]
    observing_video: bool,
    /// CSS media type selected for the next retained layout. Live pages use
    /// screen; PDF export switches to print for one synchronous capture and
    /// restores screen before returning.
    #[cfg(feature = "render")]
    pub render_media: obscura_render::CssMediaType,
    /// Explicit document-timeline sample used by the next style/layout flush.
    /// Captures set this to either deterministic T=0 or live document time.
    #[cfg(feature = "render")]
    pub animation_sample: obscura_render::AnimationSample,
    #[cfg(feature = "render")]
    pub(crate) frame_clock: Option<f64>,
    #[cfg(feature = "render")]
    pub(crate) timeline_read: std::cell::Cell<Option<(u64, f64)>>,
    #[cfg(feature = "render")]
    pub animation_timeline: obscura_render::AnimationTimelineState,
    #[cfg(feature = "render")]
    pub(crate) scroll_effects: std::collections::BTreeMap<u64, scroll_effects::ScrollEffect>,
    #[cfg(feature = "render")]
    pub animation_timeline_origin: std::time::Instant,
    /// Host/HTML task epoch for cooperative delivery and document-timeline
    /// sampling. It remains available without rendering so a ready timer or
    /// posted task returns control before the embedder polls again.
    pub animation_task_generation: u64,
    #[cfg(feature = "render")]
    pub animation_sampled_task_generation: u64,
    /// Connected mutations awaiting dependency-indexed retained style refresh.
    /// Tree changes carry stable node/parent ids so a later geometry read can
    /// coalesce framework DOM churn into one conservative local cascade.
    #[cfg(feature = "render")]
    pub pending_style_mutations: Vec<obscura_render::RetainedStyleMutation>,
    /// Page-lifetime raw image/font bytes. A new document resets this cache;
    /// relayout of the same document reuses it without refetching.
    #[cfg(feature = "render")]
    pub render_resources: obscura_render::RenderResourceCache,
    #[cfg(feature = "native-webgl")]
    pub(crate) webgl_image_provenance: HashMap<(String, ImageRequestProfile), WebGlImageProvenance>,
    #[cfg(feature = "render")]
    embedded_svg_documents: HashMap<NodeId, EmbeddedSvgDocument>,
    /// Page-transport loads requested by scripts and the renderer.
    /// The owning page fetches them and sends the outcome here; the
    /// runtime applies results at its own event-loop turns and at every
    /// promise wait, so a script polling geometry sees them. `document_generation`
    /// in each result fences a previous document's late answer.
    #[cfg(feature = "render")]
    pub render_resource_tx: tokio::sync::mpsc::UnboundedSender<RenderResourceLoad>,
    #[cfg(feature = "render")]
    pub render_resource_rx: tokio::sync::mpsc::UnboundedReceiver<RenderResourceLoad>,
    /// Resources currently loading through the page transport, so repeated
    /// misses never duplicate a request.
    #[cfg(feature = "render")]
    pub render_resource_in_flight:
        std::collections::HashSet<(String, Option<ImageRequestProfile>, bool)>,
    /// Applied transport responses the page still has to report as
    /// Network events (recording needs the page, not the runtime).
    #[cfg(feature = "render")]
    pub render_resource_events: Vec<RenderResourceEvent>,
    /// `Fetch.enable` URL patterns mirrored from the owning page, so the
    /// renderer's resource loads follow the same interception policy as the
    /// page's own subresource fetches (a matching URL is not fetched here).
    #[cfg(feature = "render")]
    pub intercept_block_patterns: Vec<String>,
    /// Background transport tasks of this document, one page-wide
    /// concurrency limit shared by all of them, a wake-up for waiters, and
    /// requests that could not be started outside a Tokio context.
    #[cfg(feature = "render")]
    pub render_resource_tasks: Vec<tokio::task::JoinHandle<()>>,
    #[cfg(feature = "render")]
    pub render_resource_limiter: Arc<tokio::sync::Semaphore>,
    #[cfg(feature = "render")]
    pub render_resource_notify: Arc<tokio::sync::Notify>,
    #[cfg(feature = "render")]
    pub render_resource_backlog: Vec<(String, Option<ImageRequestProfile>, bool)>,
    /// One exact-key compiled author stylesheet for this document. Connected
    /// mutations still discard `prepared_render`; the next prepare reuses only
    /// parsing/indexing when ordered CSS source and viewport remain identical.
    #[cfg(feature = "render")]
    pub stylesheet_cache: obscura_render::StylesheetCache,
    #[cfg(feature = "render")]
    pub(crate) style_query_cache: Option<StyleQueryCache>,
    /// Script-created faces in this document's `FontFaceSet`. This is separate
    /// from the DOM so the bridge does not manufacture a selector-visible
    /// `<style>` element merely to feed the renderer.
    #[cfg(feature = "render")]
    pub dynamic_fonts: Vec<obscura_render::DynamicFontFace>,
    /// Live Canvas2D backing stores keyed by stable DOM identity. Pixel damage
    /// updates this resource independently of retained style/layout geometry.
    #[cfg(feature = "render")]
    pub(crate) canvas_surfaces: HashMap<NodeId, CanvasBackingSurface>,
    /// Shared across the page and its frames to bound retained canvas memory.
    #[cfg(feature = "render")]
    pub(crate) canvas_bytes: Rc<Cell<usize>>,
    #[cfg(feature = "render")]
    pub viewport: (f32, f32),
    /// Root scrolling offset in CSS pixels. With render enabled this is
    /// clamped against the cached document overflow and is the single source
    /// read by CSSOM geometry and screenshot paint.
    #[cfg(feature = "render")]
    pub scroll_offset: (f32, f32),
    /// Element scroll offsets persist by DOM identity across relayout. Dense
    /// renderer ScrollIds are rebuild-local and are resolved only into the
    /// cached snapshot below.
    #[cfg(feature = "render")]
    pub element_scroll_offsets: HashMap<NodeId, (f32, f32)>,
    #[cfg(feature = "render")]
    pub scroll_generation: u64,
    #[cfg(feature = "render")]
    pub resolved_scroll: Option<(u64, obscura_render::ResolvedScrollState)>,
    /// Window-global import-map state shared by parser-discovered scripts,
    /// dynamically inserted import maps, and the module loader.
    #[cfg(feature = "browser")]
    pub(crate) import_map: Rc<RefCell<ImportMap>>,
    /// HTML's per-script "already started" flag.  This is native page state,
    /// rather than wrapper state, because it must survive moves and clones and
    /// because fragment parsing can create nodes before a JS wrapper exists.
    pub(crate) already_started_scripts: RefCell<HashSet<NodeId>>,
    /// The document's input stream for `document.write()`, created on the first call.
    /// Why the calls share one parser is in `write_stream`.
    pub(crate) write_stream: RefCell<Option<crate::write_stream::DocumentWriteStream>>,
    /// Cheap native signal that the current parser script wrote another
    /// script. This avoids polling V8 after every ordinary parser script.
    pub(crate) document_write_inserted_script: Cell<bool>,
}

#[cfg(feature = "render")]
struct EmbeddedSvgDocument {
    child: std::rc::Weak<RefCell<ObscuraState>>,
    generation: Option<u64>,
    owner_generation: u64,
    allocation: u64,
    source: String,
}

/// A frame document waiting to be given a realm.
pub struct PendingFrame {
    pub svg: bool,
    pub frame_id: u32,
    pub url: String,
    pub html: String,
    pub last_modified: Option<String>,
    pub viewport_width: u64,
    pub viewport_height: u64,
    /// The frame that holds this one; 0 when the page does.
    pub parent_frame_id: u32,
}

/// One `postMessage` in flight between two realms.
pub struct PendingFrameMessage {
    /// Where it is going. 0 is the page's realm.
    pub target_frame_id: u32,
    /// Where it came from, so the receiver can reply through `event.source`.
    pub source_frame_id: u32,
    /// The sender's browsing context, even if its document retires before delivery.
    pub source_context_id: Option<u32>,
    /// The sender's origin, for `event.origin`.
    pub origin: String,
    /// The origin the sender restricted delivery to (postMessage's
    /// `targetOrigin`). `"*"` means any origin; `"/"` means the receiver must be
    /// same-origin as the sender; anything else is matched against the
    /// receiver's own origin, and a mismatch drops the message. An empty string
    /// means the sender did not specify one and delivery stays permissive.
    pub target_origin: String,
    /// The payload, JSON encoded. Structured clone is not available across
    /// realms here, and JSON covers what postMessage is used for in practice:
    /// a widget reporting a result. Anything it cannot encode is rejected by
    /// the sender rather than silently arriving as null.
    pub data_json: String,
    /// Zero for ordinary messages; nonzero identifies port states awaiting adoption.
    pub port_transfer_id: u32,
    port_transfers: Option<Rc<RefCell<PortTransferRegistry>>>,
}

struct PortTransferRecord {
    target_frame_id: u32,
    target_origin: String,
    source_origin: String,
    values: Vec<v8::Global<v8::Value>>,
}

type PortTransferRegistry = HashMap<u32, PortTransferRecord>;

impl Drop for PendingFrameMessage {
    fn drop(&mut self) {
        if let Some(registry) = &self.port_transfers {
            registry.borrow_mut().remove(&self.port_transfer_id);
        }
    }
}

impl ObscuraState {
    #[cfg(feature = "render")]
    fn drop_video_nodes(&mut self, reason: impl std::fmt::Display) {
        if self.frame_paint_nodes.take().is_some() && self.measure_video {
            self.dropped_paint_nodes = Some(reason.to_string());
        }
    }

    #[cfg(feature = "render")]
    fn note_unclassified_command(&mut self, cmd: &str, target: &str) {
        if !self.measure_video || self.unclassified_mutation.is_some() { return; }
        let detail = if matches!(cmd, "set_attribute" | "remove_attribute" | "set_attribute_ns" | "remove_attribute_ns") {
            let html = target.parse().ok().and_then(|id| self.dom.as_ref()?.with_node(NodeId::new(id), |node|
                node.as_element().is_some_and(|name| name.ns.as_ref() == "http://www.w3.org/1999/xhtml")));
            match html { Some(true) => " (HTML)", Some(false) => " (non-HTML)", None => " (missing target)" }
        } else { "" };
        self.unclassified_mutation = Some(format!("op_dom_inner {cmd}{detail}"));
    }

    #[cfg(feature = "render")]
    fn add_frame_paint_node(&mut self, node: NodeId, change: obscura_render::frame_change::RasterChange) {
        if let Some(nodes) = &mut self.frame_paint_nodes {
            let value = nodes.entry(node).or_insert(change);
            *value = (*value).max(change);
        }
    }

    #[cfg(feature = "render")]
    pub(crate) fn note_video_paint(&mut self, node: Option<NodeId>) {
        if self.observing_video {
            if let Some(node) = node {
                self.add_frame_paint_node(node, obscura_render::frame_change::RasterChange::Content);
            } else {
                // A newly available resource can be used inside several groups.
                self.unscoped_raster_change = true;
            }
            self.frame_paint_generation = self.frame_paint_generation.wrapping_add(1);
            self.frame_classified_activity = self.frame_classified_activity.wrapping_add(1);
        }
    }

    pub(crate) fn replace_dom(&mut self, dom: DomTree) {
        self.current_script = None;
        if let Some(cache) = self.form_cache_buffer.as_mut() {
            let generation = dom.form_cache_generation_handle();
            generation.store(cache.generation.load(AtomicOrdering::Relaxed).wrapping_add(1), AtomicOrdering::Relaxed);
            cache.publisher.lock().expect("form cache backing storage poisoned").generation = Arc::downgrade(&generation);
            let observer = form_cache_observer(cache.publisher.clone(), Arc::downgrade(&generation));
            observer(generation.load(AtomicOrdering::Relaxed));
            dom.watch_form_cache_generation(Arc::downgrade(&observer));
            cache.observer = Some(observer);
            cache.generation = generation;
        }
        self.dom = Some(dom);
    }

    pub(crate) fn take_dom(&mut self) -> Option<DomTree> {
        let dom = self.dom.take()?;
        self.current_script = None;
        #[cfg(all(feature = "native-webgl", target_os = "linux"))]
        self.discard_native_canvases();
        if let Some(cache) = self.form_cache_buffer.as_mut() {
            let mut publisher = cache.publisher.lock().expect("form cache backing storage poisoned");
            publisher.generation = std::sync::Weak::new();
            let epoch = cache.generation.fetch_add(1, AtomicOrdering::Relaxed).wrapping_add(1);
            publisher.publish(epoch);
            cache.observer = None;
        }
        Some(dom)
    }

    pub(crate) fn inherit_resources(&mut self, parent: &Self) {
        self.media_preferences = parent.media_preferences.clone();
        self.fingerprint_seed = parent.fingerprint_seed.clone();
        #[cfg(feature = "render")]
        {
            let (reduce, dark) = parent.media_preferences.get();
            self.render_media = self.render_media.with_reduced_motion(reduce).with_dark_color_scheme(dark);
            self.canvas_bytes = parent.canvas_bytes.clone();
        }
        #[cfg(feature = "browser")]
        {
            self.cookie_jar = parent.cookie_jar.clone();
            // A frame shares its page's Web Storage Arcs. The ops key by the frame
            // realm's own document URL, so a cross-origin frame still lands in its
            // own bucket instead of the top document's.
            self.local_storage = parent.local_storage.clone();
            self.session_storage = parent.session_storage.clone();
            self.indexed_db = parent.indexed_db.clone();
            self.http_client = parent.http_client.clone();
            self.callbacks = parent.callbacks.clone();
        }
        self.encoding = parent.encoding.clone();
        self.blocked_urls = parent.blocked_urls.clone();
        self.intercept_enabled = parent.intercept_enabled;
        self.page_in_flight = parent.page_in_flight.clone();
        self.frame_fetches = parent.frame_fetches.clone();
        #[cfg(feature = "stealth")]
        {
            self.stealth_client = parent.stealth_client.clone();
        }
        #[cfg(feature = "render")]
        if has_page_transport(parent) {
            self.render_resources.set_sync_loading_enabled(false);
            self.render_resources.set_document_scoped(true);
        }
    }

    pub fn new() -> Self {
        #[cfg(feature = "render")]
        let (render_resource_tx, render_resource_rx) = tokio::sync::mpsc::unbounded_channel();
        ObscuraState {
            dom: None,
            current_script: None,
            form_cache_buffer: None,
            url: "about:blank".to_string(),
            about_base_url: None,
            inherited_origin: None,
            scripting_enabled: true,
            sandbox_opaque_origin: false,
            storage_origin_cache: RefCell::new(StorageOriginCache { origin: "null".into(), ..Default::default() }),
            encoding: "UTF-8".to_string(),
            content_type: String::new(),
            title: String::new(),
            media_preferences: Rc::new(Cell::new((false, false))),
            referrer: String::new(),
            document_last_modified: None,
            fingerprint_seed: Rc::new(Cell::new(None)),
            navigation_timing: NavigationTiming::default(),
            blocked_urls: Vec::new(),
            #[cfg(feature = "browser")]
            cookie_jar: None,
            #[cfg(feature = "browser")]
            local_storage: Some(Arc::new(OriginStorage::default())),
            #[cfg(feature = "browser")]
            session_storage: Some(Arc::new(OriginStorage::default())),
            #[cfg(feature = "browser")]
            indexed_db: Arc::new(crate::indexed_db::IndexedDbStorage::default()),
            #[cfg(feature = "browser")]
            indexed_db_owner: None,
            #[cfg(feature = "browser")]
            http_client: None,
            #[cfg(feature = "browser")]
            callbacks: None,
            #[cfg(feature = "stealth")]
            stealth_client: None,
            pending_navigation: None,
            session_history: SessionHistory::default(),
            pending_history_traversal: None,
            #[cfg(feature = "browser")]
            intercept_tx: None,
            #[cfg(feature = "browser")]
            blob_urls: HashMap::new(),
            intercept_enabled: false,
            handle_auth_requests: false,
            network_offline: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            network_cache_disabled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            network_reporting_enabled: false,
            extra_http_headers: HashMap::new(),
            intercept_url_patterns: Vec::new(),
            #[cfg(feature = "browser")]
            cdp_request_patterns: None,
            #[cfg(feature = "browser")]
            cdp_response_patterns: None,
            intercept_page_id: String::new(),
            pending_binding_calls: Vec::new(),
            pending_runtime_events: VecDeque::new(),
            runtime_events_enabled: false,
            pending_console_messages: VecDeque::new(),
            console_messages_enabled: false,
            runtime_exception_counter: 0,
            #[cfg(feature = "browser")]
            network_response_bodies: HashMap::new(),
            #[cfg(feature = "browser")]
            network_response_body_order: VecDeque::new(),
            fetched_urls: Vec::new(),
            js_network_events: Vec::new(),
            pending_frames: Vec::new(),
            pending_frame_bytes: 0,
            frame_id_counter: 0,
            frame_id: 0,
            parent_frame_id: 0,
            pending_frame_messages: Vec::new(),
            pending_frame_message_bytes: 0,
            pending_port_transfers: None,
            next_port_transfer_id: 0,
            page_in_flight: Arc::new(std::sync::atomic::AtomicU32::new(0)),
            frame_fetches: Arc::default(),
            activity_generation: 0,
            document_generation: 0,
            base_url_cache: RefCell::new(None),
            #[cfg(feature = "render")]
            prepared_render: None,
            #[cfg(feature = "render")]
            hidden_geometry: None,
            #[cfg(feature = "render")]
            frame_classified_activity: 0,
            #[cfg(feature = "render")]
            frame_paint_generation: 0,
            #[cfg(feature = "render")]
            frame_paint_nodes: Some(HashMap::new()),
            #[cfg(feature = "render")]
            unscoped_raster_change: false,
            #[cfg(feature = "render")]
            measure_video: false,
            #[cfg(feature = "render")]
            unclassified_mutation: None,
            #[cfg(feature = "render")]
            dropped_paint_nodes: None,
            #[cfg(feature = "render")]
            frame_composite_generation: 0,
            #[cfg(feature = "render")]
            view_transitions: Default::default(),
            #[cfg(feature = "render")]
            video_realm: 0,
            #[cfg(feature = "render")]
            frame_layout_generation: 0,
            #[cfg(feature = "render")]
            observing_video: false,
            #[cfg(feature = "render")]
            render_media: obscura_render::CssMediaType::Screen,
            #[cfg(feature = "render")]
            animation_sample: obscura_render::AnimationSample::default(),
            #[cfg(feature = "render")]
            frame_clock: None,
            #[cfg(feature = "render")]
            timeline_read: Default::default(),
            #[cfg(feature = "render")]
            animation_timeline: obscura_render::AnimationTimelineState::default(),
            #[cfg(feature = "render")]
            scroll_effects: Default::default(),
            #[cfg(feature = "render")]
            animation_timeline_origin: std::time::Instant::now(),
            animation_task_generation: 0,
            #[cfg(feature = "render")]
            animation_sampled_task_generation: 0,
            #[cfg(feature = "render")]
            pending_style_mutations: Vec::new(),
            #[cfg(feature = "render")]
            render_resources: obscura_render::RenderResourceCache::default(),
            #[cfg(feature = "native-webgl")]
            webgl_image_provenance: HashMap::new(),
            #[cfg(feature = "render")]
            embedded_svg_documents: HashMap::new(),
            #[cfg(feature = "render")]
            render_resource_tx,
            #[cfg(feature = "render")]
            render_resource_rx,
            #[cfg(feature = "render")]
            render_resource_in_flight: std::collections::HashSet::new(),
            #[cfg(feature = "render")]
            render_resource_events: Vec::new(),
            #[cfg(feature = "render")]
            intercept_block_patterns: Vec::new(),
            #[cfg(feature = "render")]
            render_resource_tasks: Vec::new(),
            #[cfg(feature = "render")]
            render_resource_limiter: Arc::new(tokio::sync::Semaphore::new(
                RENDER_RESOURCE_CONCURRENCY,
            )),
            #[cfg(feature = "render")]
            render_resource_notify: Arc::new(tokio::sync::Notify::new()),
            #[cfg(feature = "render")]
            render_resource_backlog: Vec::new(),
            #[cfg(feature = "render")]
            stylesheet_cache: obscura_render::StylesheetCache::default(),
            #[cfg(feature = "render")]
            style_query_cache: None,
            #[cfg(feature = "render")]
            dynamic_fonts: Vec::new(),
            #[cfg(feature = "render")]
            canvas_surfaces: HashMap::new(),
            #[cfg(feature = "render")]
            canvas_bytes: Rc::new(Cell::new(0)),
            #[cfg(feature = "render")]
            viewport: (1280.0, 720.0),
            #[cfg(feature = "render")]
            scroll_offset: (0.0, 0.0),
            #[cfg(feature = "render")]
            element_scroll_offsets: HashMap::new(),
            #[cfg(feature = "render")]
            scroll_generation: 0,
            #[cfg(feature = "render")]
            resolved_scroll: None,
            #[cfg(feature = "browser")]
            import_map: Rc::new(RefCell::new(ImportMap::default())),
            already_started_scripts: RefCell::new(HashSet::new()),
            write_stream: RefCell::new(None),
            document_write_inserted_script: Cell::new(false),
        }
    }
    #[cfg(feature = "render")]
    pub(crate) fn set_viewport(&mut self, width: f64, height: f64) {
        let viewport = (width as f32, height as f32);
        if self.viewport != viewport {
            self.viewport = viewport;
            self.prepared_render = None;
            self.pending_style_mutations.clear();
            self.resolved_scroll = None;
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeConsoleEvent {
    pub kind: String,
    pub args: Vec<serde_json::Value>,
    pub timestamp: f64,
}

#[derive(Debug, Clone)]
pub struct RuntimeExceptionEvent {
    pub exception_id: u64,
    pub name: String,
    pub description: String,
    pub url: String,
    pub line_number: i64,
    pub column_number: i64,
    pub stack_trace: Vec<serde_json::Value>,
    pub timestamp: f64,
}

#[derive(Debug, Clone)]
pub enum RuntimeEvent {
    Console(RuntimeConsoleEvent),
    Exception(RuntimeExceptionEvent),
    DocumentLifecycle { name: String, timestamp: f64 },
}

pub(crate) fn node_is_script(dom: &DomTree, node_id: NodeId) -> bool {
    dom.with_node(node_id, |node| {
        node.as_element()
            .map(|name| name.local.as_ref().eq_ignore_ascii_case("script"))
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

fn script_nodes_including_template_contents(dom: &DomTree, root: NodeId) -> Vec<NodeId> {
    let mut scripts = Vec::new();
    let mut stack = vec![root];
    while let Some(node_id) = stack.pop() {
        if node_is_script(dom, node_id) {
            scripts.push(node_id);
        }
        let template_contents = dom
            .with_node(node_id, |node| match &node.data {
                NodeData::Element {
                    template_contents, ..
                } => *template_contents,
                _ => None,
            })
            .flatten();
        if let Some(contents) = template_contents {
            stack.push(contents);
        }
        let children = dom.children(node_id);
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    scripts
}

pub(crate) fn mark_script_subtree_started(state: &ObscuraState, root: NodeId) {
    let Some(dom) = state.dom.as_ref() else {
        return;
    };
    let scripts = script_nodes_including_template_contents(dom, root);
    state.already_started_scripts.borrow_mut().extend(scripts);
}

fn clone_script_subtree(source: &ObscuraState, destination: &ObscuraState, node: NodeId, deep: bool) -> Option<NodeId> {
    let origin = source.dom.as_ref()?;
    let target = destination.dom.as_ref()?;
    let started = source.already_started_scripts.borrow();
    if started.is_empty() {
        return target.clone_node_from(origin, node, deep);
    }
    let mut additions = Vec::new();
    let cloned = target.clone_node_with(origin, node, deep, |old, new| {
        if started.contains(&old) { additions.push(new); }
    });
    drop(started);
    destination.already_started_scripts.borrow_mut().extend(additions);
    cloned
}

#[cfg(feature = "browser")]
fn response_body_entry_limit() -> usize {
    std::env::var("OBSCURA_NETWORK_BODY_BUFFER_ENTRIES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(128)
}

#[cfg(feature = "browser")]
fn response_body_byte_limit() -> usize {
    std::env::var("OBSCURA_NETWORK_BODY_BUFFER_BYTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2 * 1024 * 1024)
}

#[cfg(feature = "browser")]
fn record_js_network_completion(
    state: &RefCell<OpState>,
    event: JsNetworkEvent,
    body: impl FnOnce(&JsNetworkEvent) -> CachedNetworkResponseBody,
) {
    let state_borrow = state.borrow();
    let gs = state_borrow.borrow::<SharedState>().clone();
    let mut gs = gs.borrow_mut();
    record_network_completion(&mut gs, event, body);
}

#[cfg(feature = "browser")]
fn record_js_network_completion_bytes(state: &RefCell<OpState>, event: JsNetworkEvent, body: &[u8]) {
    record_js_network_completion(state, event, |event| CachedNetworkResponseBody::raw(
        body, event.response_headers.get("content-type").map(String::as_str),
    ));
}

#[cfg(feature = "browser")]
pub(crate) fn record_network_completion(
    gs: &mut ObscuraState,
    event: JsNetworkEvent,
    body: impl FnOnce(&JsNetworkEvent) -> CachedNetworkResponseBody,
) {
    let max_entries = response_body_entry_limit();
    let max_bytes = response_body_byte_limit();
    if max_entries > 0 && max_bytes > 0 && event.body_size <= max_bytes {
        gs.network_response_bodies.insert(event.request_id.clone(), body(&event));
        gs.network_response_body_order.push_back(event.request_id.clone());
        while gs.network_response_body_order.len() > max_entries {
            if let Some(oldest) = gs.network_response_body_order.pop_front() {
                gs.network_response_bodies.remove(&oldest);
            }
        }
    }
    push_js_network_event(gs, event);
}

#[cfg(feature = "browser")]
fn push_js_network_event(gs: &mut ObscuraState, event: JsNetworkEvent) {
    gs.js_network_events.push(event);
    const MAX_JS_NETWORK_EVENTS: usize = 4096;
    if gs.js_network_events.len() > MAX_JS_NETWORK_EVENTS {
        let overflow = gs.js_network_events.len() - MAX_JS_NETWORK_EVENTS;
        gs.js_network_events.drain(0..overflow);
    }
}

#[cfg(feature = "browser")]
#[cfg(test)]
mod retained_body_tests {
    use super::*;

    fn event(id: &str, size: usize) -> JsNetworkEvent {
        JsNetworkEvent {
            request_headers: Default::default(), request_id: id.into(), intercepted: false, url: "https://example.test/body".into(),
            method: "GET".into(), resource_type: "Fetch".into(), status: 200,
            response_headers: HashMap::new(), body_size: size, timestamp: 0.0, error_text: None,
        }
    }

    #[test]
    fn disabled_or_oversized_retention_does_not_construct_a_body() {
        let mut state = ObscuraState::new();
        for (entries, bytes, size) in [("0", "8", 1), ("8", "0", 1), ("8", "3", 4)] {
            std::env::set_var("OBSCURA_NETWORK_BODY_BUFFER_ENTRIES", entries);
            std::env::set_var("OBSCURA_NETWORK_BODY_BUFFER_BYTES", bytes);
            record_network_completion(&mut state, event("uncached", size), |_| panic!("retention disabled"));
            assert!(state.network_response_bodies.is_empty());
        }
        assert_eq!(state.js_network_events.len(), 3);
    }

    #[test]
    fn retained_bytes_obey_the_source_byte_limit_and_completion_order() {
        std::env::set_var("OBSCURA_NETWORK_BODY_BUFFER_ENTRIES", "2");
        std::env::set_var("OBSCURA_NETWORK_BODY_BUFFER_BYTES", "3");
        let mut state = ObscuraState::new();
        for id in ["one", "two", "three"] {
            record_network_completion(&mut state, event(id, 3), |_| {
                CachedNetworkResponseBody::raw(&[0, 255, 128], Some("application/octet-stream"))
            });
        }
        assert_eq!(state.network_response_bodies.len(), 2);
        assert!(!state.network_response_bodies.contains_key("one"));
        let body = state.network_response_bodies.remove("two").unwrap();
        assert_eq!(body.decoded().body, "AP+A");
        assert_eq!(body.into_bytes().unwrap(), [0, 255, 128]);
    }
}

/// Hard cap on a single JS fetch/XHR response body buffered fully in memory.
/// `op_fetch_url` reads the whole body, then makes a UTF-8 copy and a base64
/// copy of it, so an unbounded body OOMs the process. This bounds the initial
/// read; it is far larger than `response_body_byte_limit()` (which only decides
/// whether a body is *cached*) because real page fetches can be large.
/// Configurable via `OBSCURA_FETCH_MAX_BODY_BYTES`.
#[cfg(feature = "browser")]
fn fetch_max_body_bytes() -> usize {
    std::env::var("OBSCURA_FETCH_MAX_BODY_BYTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100 * 1024 * 1024)
}

/// Read a response body into memory, refusing bodies larger than `max` bytes —
/// both when the server advertises an oversized `Content-Length` and when the
/// streamed chunks exceed the cap (a lying or chunked server). Streaming keeps
/// a multi-GB response from ever being fully allocated.
#[cfg(feature = "browser")]
async fn read_body_capped(
    mut response: reqwest::Response,
    max: usize,
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    if let Some(len) = response.content_length() {
        if len > max as u64 {
            return Err(deno_error::JsErrorBox::generic(format!(
                "response body of {len} bytes exceeds the maximum of {max}"
            )));
        }
    }
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| deno_error::JsErrorBox::generic(e.to_string()))?
    {
        if buf.len() + chunk.len() > max {
            return Err(deno_error::JsErrorBox::generic(format!(
                "response body exceeds the maximum of {max} bytes"
            )));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

#[cfg(feature = "browser")]
struct PageInFlightGuard(Arc<std::sync::atomic::AtomicU32>);
#[cfg(feature = "browser")]
impl Drop for PageInFlightGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(feature = "browser")]
struct FetchCancelResource(Rc<CancelHandle>);

#[cfg(feature = "browser")]
impl Resource for FetchCancelResource {
    fn close(self: Rc<Self>) { self.0.cancel(); }
}

#[cfg(feature = "browser")]
#[op2(fast)]
fn op_fetch_cancel_handle(state: &mut OpState) -> u32 {
    state.resource_table.add(FetchCancelResource(CancelHandle::new_rc()))
}

// Private signal state survives realm crossings without public prototype
// forgeries or a native Global handle that would keep dead signals alive.
#[op2]
fn op_abort_signal_state<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    value: v8::Local<'s, v8::Value>,
    initial: v8::Local<'s, v8::Value>,
) -> v8::Local<'s, v8::Value> {
    let undefined = v8::undefined(scope).into();
    let Ok(object) = v8::Local::<v8::Object>::try_from(value) else { return undefined; };
    let Some(name) = v8::String::new(scope, "obscura.AbortSignal") else { return undefined; };
    let brand = v8::Private::for_api(scope, Some(name));
    if !initial.is_undefined() {
        if object.set_private(scope, brand, initial).unwrap_or(false) { initial } else { undefined }
    } else {
        object.get_private(scope, brand).unwrap_or(undefined)
    }
}

/// Dropping a request at any await boundary must emit one failure, including
/// when cancelling the header future or the separately owned response body.
#[cfg(feature = "browser")]
pub(crate) struct FetchNetworkGuard {
    pub(crate) state: std::rc::Weak<RefCell<ObscuraState>>,
    pub(crate) event: Option<JsNetworkEvent>,
    pub(crate) cancel: Option<Rc<CancelHandle>>,
}

#[cfg(feature = "browser")]
impl FetchNetworkGuard {
    fn fail_with(&mut self, error: &str) {
        let Some(mut event) = self.event.take() else { return; };
        event.status = 0;
        event.error_text = Some(error.to_string());
        event.timestamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default().as_secs_f64();
        if let Some(state) = self.state.upgrade() {
            if let Ok(mut state) = state.try_borrow_mut() { push_js_network_event(&mut state, event); }
        }
    }
}

#[cfg(feature = "browser")]
impl Drop for FetchNetworkGuard {
    fn drop(&mut self) {
        let Some(mut event) = self.event.take() else { return; };
        event.status = 0;
        event.error_text = Some(if self.cancel.as_ref().is_some_and(|cancel| cancel.is_canceled()) {
            "net::ERR_ABORTED"
        } else { "net::ERR_FAILED" }.into());
        event.timestamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default().as_secs_f64();
        if let Some(state) = self.state.upgrade() {
            // Realm teardown can already own this borrow. Never unwind from
            // a resource destructor into V8 while the document is being freed.
            if let Ok(mut state) = state.try_borrow_mut() {
                push_js_network_event(&mut state, event);
            }
        }
    }
}

#[cfg(feature = "browser")]
struct FetchBodyResource {
    body: RefCell<Option<AsyncResult<Vec<u8>>>>,
    cancel: Rc<CancelHandle>,
    opaque: bool,
}

#[cfg(feature = "browser")]
impl Resource for FetchBodyResource {
    fn close(self: Rc<Self>) {
        self.cancel.cancel();
        self.body.borrow_mut().take();
    }
}

#[cfg(feature = "browser")]
#[op2]
#[buffer]
async fn op_fetch_body(
    state: Rc<RefCell<OpState>>,
    rid: u32,
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    let resource = state.borrow().resource_table.get::<FetchBodyResource>(rid)
        .map_err(|error| deno_error::JsErrorBox::generic(error.to_string()))?;
    let body = resource.body.borrow_mut().take()
        .ok_or_else(|| deno_error::JsErrorBox::type_error("Body is already consumed"))?;
    let result = body.or_cancel(resource.cancel.clone()).await
        .map_err(|_| deno_error::JsErrorBox::generic("Response body was cancelled"));
    let closed = state.borrow_mut().resource_table.take_any(rid);
    if let Ok(resource) = closed {
        resource.close();
    }
    result?.map(|bytes| if resource.opaque { Vec::new() } else { bytes })
}

#[cfg(feature = "browser")]
async fn fetch_body_result(
    state: &RefCell<OpState>,
    mut metadata: serde_json::Value,
    body: AsyncResult<Vec<u8>>,
    internal_load: bool,
    cancel: Option<Rc<CancelHandle>>,
) -> Result<String, deno_error::JsErrorBox> {
    if internal_load {
        let bytes = body.await?;
        metadata["body"] = serde_json::json!(String::from_utf8_lossy(&bytes));
        metadata["bodyBase64"] = serde_json::json!(BASE64.encode(&bytes));
    } else {
        let rid = state.borrow_mut().resource_table.add(FetchBodyResource {
            body: RefCell::new(Some(body)), cancel: cancel.unwrap_or_else(CancelHandle::new_rc),
            opaque: metadata["opaque"].as_bool().unwrap_or(false),
        });
        metadata["bodyRid"] = serde_json::json!(rid);
    }
    Ok(metadata.to_string())
}

/// Cap on the append-only `fetched_urls` asset list. A page can otherwise loop
/// `fetch()`/XHR and grow it without bound on the process heap (where V8's
/// heap-limit guard never sees it). It only feeds the CLI's `--dump assets`
/// listing, so keeping a bounded most-recent window is enough.
#[cfg(feature = "browser")]
const MAX_FETCHED_URLS: usize = 16384;

/// Push `item` onto `list`, evicting the oldest entries so it never holds more
/// than `max`. Mirrors the front-drain used for `js_network_events`.
#[cfg(feature = "browser")]
fn push_capped(list: &mut Vec<String>, item: String, max: usize) {
    list.push(item);
    if list.len() > max {
        let overflow = list.len() - max;
        list.drain(0..overflow);
    }
}

pub type SharedState = Rc<RefCell<ObscuraState>>;

/// Which document belongs to which realm.
///
/// An op has to read the state of the realm that *called* it. Making a realm
/// "current" around the host's own calls into it is not enough: a frame's
/// deferred work, a timer firing or a promise settling, re-enters JavaScript
/// from the event loop, where nothing had the chance to swap anything. Without
/// this a frame's `setTimeout` callback runs with the frame's globals but
/// writes to the *parent's* DOM.
#[derive(Default)]
pub struct RealmStates {
    #[cfg(feature = "render")]
    pub(crate) pending_image_queues: std::collections::HashSet<u32>,
    entries: Vec<(v8::Global<v8::Context>, u32, SharedState)>,
    frame_timers: HashMap<u32, FrameTimers>,
    frame_contexts: HashMap<u32, FrameContext>,
    frame_context_owners: HashMap<(*const RefCell<ObscuraState>, NodeId, u64), u32>,
    frame_context_children: HashMap<u32, Vec<u32>>,
    cdp_frame_owners: HashMap<i32, u32>,
    last_frame_context: u32,
    pub(crate) frame_preload_scripts: Vec<String>,
}

struct FrameTimers {
    owner: Option<(std::rc::Weak<RefCell<ObscuraState>>, NodeId, u64)>,
    cancel: Rc<CancelHandle>,
    context_id: Option<u32>,
}

struct FrameContext {
    owner: Option<(std::rc::Weak<RefCell<ObscuraState>>, NodeId, u64)>,
    parent: Option<u32>,
    frame_id: Option<u32>,
    name: String,
    cdp_owner_id: Option<i32>,
}

// Document arenas use unsigned ids. Reserve negative protocol ids for nested
// owners and never recycle one onto another document or target.
static NEXT_CDP_FRAME_OWNER: AtomicI32 = AtomicI32::new(-1);

impl RealmStates {
    #[cfg(all(feature = "native-webgl", target_os = "linux"))]
    pub(crate) fn discard_native_canvases(&self) {
        for (_, _, state) in &self.entries {
            state.borrow_mut().discard_native_canvases();
        }
    }

    #[cfg(all(feature = "native-webgl", target_os = "linux"))]
    pub(crate) fn native_canvas_usage_excluding(&self, root: &SharedState) -> (usize, usize) {
        self.entries.iter().filter(|(_, _, state)| !Rc::ptr_eq(root, state))
            .fold((0, 0), |(count, bytes), (_, _, state)| {
                let usage = state.borrow().native_canvas_usage();
                (count + usage.0, bytes + usage.1)
            })
    }

    pub(crate) fn media_realms(&self) -> Vec<(v8::Global<v8::Context>, SharedState)> {
        self.entries.iter().map(|(context, _, state)| (context.clone(), state.clone())).collect()
    }

    pub(crate) fn live_count(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn context(&self, frame_id: u32) -> Option<v8::Global<v8::Context>> {
        self.entries.iter().find(|(_, id, _)| *id == frame_id)
            .map(|(context, _, _)| context.clone())
    }

    pub(crate) fn forget_frame(&mut self, frame_id: u32) {
        self.retire_frame(frame_id);
        self.entries.retain(|(_, id, _)| *id != frame_id);
        self.frame_timers.remove(&frame_id);
        self.prune_frame_contexts();
    }
    pub fn register(
        &mut self,
        context: v8::Global<v8::Context>,
        frame_id: u32,
        state: SharedState,
    ) {
        let context_id = self.frame_timers.get(&frame_id).and_then(|frame| frame.context_id)
            .or_else(|| {
                let parent = self.context_for_frame(state.borrow().parent_frame_id);
                self.allocate_frame_context(FrameContext {
                    owner: None, parent, frame_id: Some(frame_id), name: String::new(), cdp_owner_id: None,
                })
            });
        self.frame_timers.entry(frame_id).or_insert_with(|| FrameTimers {
            owner: None, cancel: CancelHandle::new_rc(), context_id,
        });
        self.connect_document_frames(&state);
        self.entries.push((context, frame_id, state));
    }

    pub fn forget(&mut self, context: &v8::Global<v8::Context>) {
        if let Some(id) = self.entries.iter().find(|(known, _, _)| known == context)
            .map(|(_, id, _)| *id)
        {
            self.forget_frame(id);
        }
    }

    pub(crate) fn own_frame(&mut self, frame_id: u32, parent: &SharedState, node: NodeId) {
        let generation = parent.borrow().document_generation;
        let context_id = self.connect_frame_context(parent, node);
        if let Some(context_id) = context_id {
            let context = self.frame_contexts.get_mut(&context_id).unwrap();
            if let Some(previous) = context.frame_id.replace(frame_id).filter(|id| *id != frame_id) {
                if let Some(frame) = self.frame_timers.get(&previous) { frame.cancel.cancel(); }
            }
        }
        let previous = self.frame_timers.get(&frame_id).and_then(|frame| frame.context_id);
        if previous != context_id {
            if let Some(previous) = previous.filter(|id|
                self.frame_contexts.get(id).is_some_and(|context| context.owner.is_none()))
            {
                self.frame_contexts.remove(&previous);
            }
        }
        let frame = self.frame_timers.entry(frame_id).or_insert_with(|| FrameTimers {
            owner: None, cancel: CancelHandle::new_rc(), context_id,
        });
        frame.owner = Some((Rc::downgrade(parent), node, generation));
        frame.context_id = context_id;
    }

    #[cfg(feature = "render")]
    pub(crate) fn attach_embedded_svg(&self, id: u32, child: &SharedState) {
        let Some((parent, node, generation)) = self.frame_timers.get(&id).and_then(|frame| frame.owner.as_ref()) else { return; };
        let Some(parent) = parent.upgrade() else { return; };
        let mut parent = parent.borrow_mut();
        if parent.document_generation != *generation { return; }
        let Some(source) = parent.dom.as_ref().and_then(|dom| dom.with_node(*node, |n| {
            let key = if n.as_element()?.local.as_ref() == "object" { "data" } else { "src" };
            n.get_attribute(key).map(str::to_owned)
        }).flatten()) else { return; };
        let Some(allocation) = parent.dom.as_ref().and_then(|dom| dom.node_allocation_generation(*node)) else { return; };
        parent.embedded_svg_documents.insert(*node, EmbeddedSvgDocument {
            child: Rc::downgrade(child), generation: None, owner_generation: *generation, allocation, source,
        });
        invalidate_render_resource_geometry(&mut parent);
    }

    fn allocate_frame_context(&mut self, context: FrameContext) -> Option<u32> {
        let Some(id) = self.last_frame_context.checked_add(1) else {
            tracing::error!("frame context id space exhausted");
            return None;
        };
        self.last_frame_context = id;
        if context.owner.is_some() {
            if let Some(parent) = context.parent {
                self.frame_context_children.entry(parent).or_default().push(id);
            }
        }
        self.frame_contexts.insert(id, context);
        Some(id)
    }

    fn context_for_frame(&self, frame_id: u32) -> Option<u32> {
        if frame_id == 0 { return Some(0); }
        self.frame_timers.get(&frame_id).and_then(|frame| frame.context_id)
    }

    fn connect_frame_context(&mut self, parent: &SharedState, node: NodeId) -> Option<u32> {
        let state = parent.borrow();
        if state.frame_id != 0 && self.frame_timers_active(state.frame_id) != Some(true) {
            return None;
        }
        let dom = state.dom.as_ref()?;
        if !dom.is_connected(node) || !dom.with_node(node, |node|
            node.as_element().is_some_and(|tag| tag.ns.as_ref() == "http://www.w3.org/1999/xhtml"
                && matches!(tag.local.as_ref(), "iframe" | "frame" | "object" | "embed"))).unwrap_or(false)
        {
            return None;
        }
        let key = (Rc::as_ptr(parent), node, state.document_generation);
        if let Some(id) = self.frame_context_owners.get(&key) { return Some(*id); }
        let parent_context = self.context_for_frame(state.frame_id)?;
        let name = dom.with_node(node, |node|
            node.get_attribute("name").unwrap_or("").to_owned()).unwrap_or_default();
        let id = self.allocate_frame_context(FrameContext {
            owner: Some((Rc::downgrade(parent), node, state.document_generation)),
            parent: Some(parent_context), frame_id: None, name, cdp_owner_id: None,
        })?;
        self.frame_context_owners.insert(key, id);
        Some(id)
    }

    pub(crate) fn connect_document_frames(&mut self, parent: &SharedState) {
        let nodes = {
            let parent = parent.borrow();
            let Some(dom) = &parent.dom else { return };
            match dom.query_selector_all("iframe,frame") {
                Ok(nodes) => nodes,
                Err(error) => {
                    tracing::error!(%error, "cannot enumerate parsed frame owners");
                    return;
                }
            }
        };
        for node in nodes { self.connect_frame_context(parent, node); }
    }

    fn frame_context_active(&self, mut id: u32) -> Option<bool> {
        for _ in 0..=self.frame_contexts.len() {
            if id == 0 { return Some(true); }
            let Some(context) = self.frame_contexts.get(&id) else { return Some(false) };
            if let Some((parent, node, generation)) = &context.owner {
                let Some(parent) = parent.upgrade() else { return Some(false) };
                let parent = parent.try_borrow().ok()?;
                if parent.document_generation != *generation
                    || !parent.dom.as_ref().is_some_and(|dom| dom.is_connected(*node))
                {
                    return Some(false);
                }
                return if parent.frame_id == 0 { Some(true) }
                    else { self.frame_timers_active(parent.frame_id) };
            }
            match context.frame_id.and_then(|frame| self.frame_timers_active(frame)) {
                Some(true) => {}
                Some(false) => return Some(false),
                None if context.frame_id.is_some() => return None,
                None => return Some(false),
            }
            let Some(parent) = context.parent else { return Some(false) };
            id = parent;
        }
        Some(false)
    }

    fn retire_frame(&mut self, frame_id: u32) {
        #[cfg(feature = "render")]
        self.pending_image_queues.remove(&frame_id);
        self.cancel_frame_timers(frame_id);
        #[cfg(all(feature = "native-webgl", target_os = "linux"))]
        if let Some(state) = self.by_frame_id(frame_id) {
            state.borrow_mut().discard_native_canvases();
        }
        if let Some(context) = self.context_for_frame(frame_id)
            .and_then(|id| self.frame_contexts.get_mut(&id))
        {
            if context.frame_id == Some(frame_id) { context.frame_id = None; }
        }
        self.prune_frame_contexts();
    }

    fn retire_frame_contexts(&mut self, ids: &std::collections::HashSet<u32>) {
        for id in ids {
            if let Some(context) = self.frame_contexts.remove(id) {
                #[cfg(feature = "render")]
                if let Some(frame_id) = context.frame_id { self.pending_image_queues.remove(&frame_id); }
                #[cfg(all(feature = "native-webgl", target_os = "linux"))]
                if let Some(state) = context.frame_id.and_then(|id| self.by_frame_id(id)) {
                    state.borrow_mut().discard_native_canvases();
                }
                if let Some(frame) = context.frame_id.and_then(|id| self.frame_timers.get(&id)) {
                    frame.cancel.cancel();
                }
                if let Some((owner, node, generation)) = context.owner {
                    self.frame_context_owners.remove(&(owner.as_ptr(), node, generation));
                }
                if let Some(id) = context.cdp_owner_id {
                    self.cdp_frame_owners.remove(&id);
                }
                self.frame_context_children.remove(id);
            }
        }
        for children in self.frame_context_children.values_mut() {
            children.retain(|id| !ids.contains(id));
        }
    }

    pub(crate) fn prune_frame_contexts(&mut self) {
        let retired = self.frame_contexts.keys().copied()
            .filter(|id| self.frame_context_active(*id) == Some(false)).collect();
        self.retire_frame_contexts(&retired);
    }

    pub(crate) fn frame_timers_active(&self, mut frame_id: u32) -> Option<bool> {
        // A child document is active only while all of its owners are active.
        // Keep the walk bounded even if an invalid frame-parent chain arrives.
        for _ in 0..=self.frame_timers.len() {
            let Some(timers) = self.frame_timers.get(&frame_id) else { return Some(false) };
            if timers.cancel.is_canceled() { return Some(false); }
            let Some((parent, node, generation)) = &timers.owner else { return Some(true) };
            let Some(parent) = parent.upgrade() else { return Some(false) };
            // Host teardown may already hold the owner. Contention does not
            // establish that a sibling document is dead, so defer that check.
            let parent = parent.try_borrow().ok()?;
            if parent.document_generation != *generation
                || !parent.dom.as_ref().is_some_and(|dom| dom.is_connected(*node))
            {
                return Some(false);
            }
            frame_id = parent.frame_id;
            if frame_id == 0 { return Some(true); }
        }
        Some(false)
    }

    pub(crate) fn cancel_inactive_frame_timers(&self) {
        for (id, timers) in &self.frame_timers {
            if self.frame_timers_active(*id) == Some(false) { timers.cancel.cancel(); }
        }
    }

    fn cancel_frame_timers(&self, frame_id: u32) {
        if let Some(timers) = self.frame_timers.get(&frame_id) { timers.cancel.cancel(); }
        self.cancel_inactive_frame_timers();
    }

    fn frames_removed_by(&self, shared: &SharedState, root: &str, inclusive: bool) -> Vec<(u32, u32, u32)> {
        if self.frame_contexts.is_empty() { return Vec::new(); }
        let Ok(root) = root.parse::<u32>() else { return Vec::new() };
        let root = NodeId::new(root);
        let state = shared.borrow();
        let Some(dom) = &state.dom else { return Vec::new() };
        if inclusive && !dom.is_connected(root) { return Vec::new(); }
        let mut removed = Vec::new();
        // Only structural mutations inspect the bounded live-frame registry.
        for (id, context) in &self.frame_contexts {
            let Some((parent, node, generation)) = &context.owner else { continue };
            if parent.as_ptr() != Rc::as_ptr(shared) || *generation != state.document_generation
                || self.frame_context_active(*id) != Some(true)
            {
                continue;
            }
            let mut current = Some(*node);
            for _ in 0..=dom.len() {
                let Some(current_node) = current else { break };
                if current_node == root && (inclusive || current_node != *node) {
                    removed.push((*id, context.frame_id.unwrap_or(0), node.index() as u32));
                    break;
                }
                current = dom.with_node(current_node, |node| node.parent).flatten()
                    .or_else(|| dom.shadow_root_info(current_node).map(|root| root.host));
            }
        }
        removed
    }

    pub(crate) fn has_pending_navigation(&self) -> bool {
        self.entries.iter().any(|(_, _, state)| state.borrow().pending_navigation.is_some())
    }

    pub(crate) fn take_pending_navigations(&self) -> Vec<(u32, PendingNavigation)> {
        self.entries.iter().filter_map(|(_, id, state)| {
            state.borrow_mut().pending_navigation.take().map(|navigation| (*id, navigation))
        }).collect()
    }

    pub(crate) fn by_frame_id(&self, frame_id: u32) -> Option<SharedState> {
        self.entries
            .iter()
            .find(|(_, id, _)| *id == frame_id)
            .map(|(_, _, state)| state.clone())
    }

    pub(crate) fn child_frame_for_node(&self, parent: &SharedState, node: NodeId) -> Option<u32> {
        let generation = parent.borrow().document_generation;
        self.entries.iter().find_map(|(_, id, _)| {
            let (owner, owner_node, owner_generation) = self.frame_timers.get(id)?.owner.as_ref()?;
            (owner.as_ptr() == Rc::as_ptr(parent) && *owner_node == node
                && *owner_generation == generation && self.frame_timers_active(*id) == Some(true))
                .then_some(*id)
        })
    }

    pub(crate) fn frame_owner(&self, frame_id: u32) -> Option<(u32, NodeId)> {
        if self.frame_timers_active(frame_id) != Some(true) { return None; }
        let (parent, node, _) = self.frame_timers.get(&frame_id)?.owner.as_ref()?;
        Some((parent.upgrade()?.try_borrow().ok()?.frame_id, *node))
    }

    pub(crate) fn cdp_nested_frame_owner_id(&mut self, frame_id: u32) -> Option<i32> {
        let context_id = self.context_for_frame(frame_id)?;
        let context = self.frame_contexts.get_mut(&context_id)?;
        if let Some(id) = context.cdp_owner_id { return Some(id); }
        let id = NEXT_CDP_FRAME_OWNER.fetch_update(AtomicOrdering::Relaxed, AtomicOrdering::Relaxed,
            |id| id.checked_sub(1)).ok()?;
        context.cdp_owner_id = Some(id);
        self.cdp_frame_owners.insert(id, context_id);
        Some(id)
    }

    pub(crate) fn cdp_nested_frame_owner(&self, owner_id: i32) -> Option<(SharedState, NodeId)> {
        let context_id = *self.cdp_frame_owners.get(&owner_id)?;
        if self.frame_context_active(context_id) != Some(true) { return None; }
        let (parent, node, _) = self.frame_contexts.get(&context_id)?.owner.as_ref()?;
        Some((parent.upgrade()?, *node))
    }
}

/// The document of the realm a DOM call came from, named rather than inferred.
///
/// A wrapper's methods live on its own realm's prototypes, so the code running
/// for `parentPage.frameDoc.title` is the *frame's* getter even though the
/// caller is the page. Inferring the realm from the running context therefore
/// answers the wrong question for any cross-realm access, and would silently
/// read the page's document. Each realm's bootstrap closure knows its own frame
/// id and passes it, which is both correct here and cheaper than asking V8:
/// a page with no frames resolves on `frame_id == 0` alone.
pub fn frame_state(op_state: &OpState, frame_id: u32) -> SharedState {
    let page = || op_state.borrow::<SharedState>().clone();
    if frame_id == 0 {
        return page();
    }
    match op_state.try_borrow::<Rc<RefCell<RealmStates>>>() {
        Some(registry) => registry.borrow().by_frame_id(frame_id).unwrap_or_else(page),
        None => page(),
    }
}

/// Initialize a standalone page's fingerprint once and reuse it in child realms.
/// A browser context may supply a seed before the first realm is initialized.
#[op2(fast)]
fn op_fingerprint_seed(state: &OpState, seed: i32, frame_id: u32) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = frame_state(state, frame_id);
        let state = shared.borrow();
        if frame_id == 0 && state.fingerprint_seed.get().is_none() {
            state.fingerprint_seed.set(Some(seed));
        }
        state.fingerprint_seed.get().unwrap_or(seed)
    })).unwrap_or(seed)
}

/// The state of the realm running right now, or the page's when the caller is
/// the page itself.
///
/// A page with no frames pays only an `is_empty` check: looking up the current
/// context is not free, and `op_dom` is the hottest op in the system.
pub fn realm_state(scope: &mut v8::PinScope, op_state: &OpState) -> SharedState {
    let page = || op_state.borrow::<SharedState>().clone();
    let registry = match op_state.try_borrow::<Rc<RefCell<RealmStates>>>() {
        Some(registry) => registry.clone(),
        None => return page(),
    };
    let registry = registry.borrow();
    if registry.entries.is_empty() {
        return page();
    }
    // Not `get_current_context`: an op is a native function bound in the page
    // realm, so V8 reports that realm as current no matter who called it. This
    // one answers "whose code is running", which is the question.
    let current = scope.get_entered_or_microtask_context();
    registry
        .entries
        .iter()
        .find(|(context, _, _)| *context == current)
        .map(|(_, _, state)| state.clone())
        .unwrap_or_else(page)
}

#[derive(Clone, Copy, Debug, Default)]
struct RenderMutationImpact {
    connected: bool,
    actual_change: bool,
}

fn node_is_connected(dom: &DomTree, node: NodeId) -> bool {
    dom.is_connected(node)
}

#[cfg(feature = "render")]
fn shadow_including_connected_nodes(dom: &DomTree) -> HashSet<NodeId> {
    let mut connected = HashSet::new();
    let mut stack = vec![dom.document()];
    while let Some(node) = stack.pop() {
        if !connected.insert(node) {
            continue;
        }
        stack.extend(dom.children(node));
        if let Some(shadow_children) = dom.shadow_children(node) {
            stack.extend(shadow_children);
        }
    }
    connected
}

/// Classify whether a DOM command can make the retained document layout
/// stale. DOM construction is commonly performed in detached subtrees, and
/// frameworks also assign an attribute its current value. Neither operation
/// changes the rendered document. Chromium dirties layout when the mutation
/// reaches a connected style/layout owner, not merely because a mutating API
/// was entered.
fn render_mutation_impact(
    dom: &DomTree,
    cmd: &str,
    arg1: &str,
    arg2: &str,
) -> RenderMutationImpact {
    let node = |value: &str| value.parse::<u32>().ok().map(NodeId::new);
    match cmd {
        "add_custom_state" | "delete_custom_state" | "clear_custom_states" => {
            let Some(target) = node(arg1) else { return RenderMutationImpact::default() };
            RenderMutationImpact { connected: node_is_connected(dom, target), actual_change: true }
        }
        "set_form_value" | "set_form_checked" | "set_form_indeterminate" => {
            let Some(target) = node(arg1) else {
                return RenderMutationImpact::default();
            };
            let actual_change = match cmd {
                "set_form_value" => !dom.form_control_value_matches(target, arg2),
                "set_form_checked" => dom.form_control_checked(target) != Some(arg2 == "true"),
                _ => dom.form_control_indeterminate(target) != (arg2 == "true"),
            };
            RenderMutationImpact {
                connected: node_is_connected(dom, target),
                actual_change,
            }
        }
        "reset_form_control" => {
            let Some(target) = node(arg1) else { return RenderMutationImpact::default() };
            let actual_change = dom.form_control_state(target)
                .is_some_and(|control| control.value.is_some() || (arg2 != "value" && control.checked.is_some()));
            RenderMutationImpact { connected: node_is_connected(dom, target), actual_change }
        }
        "set_attribute" => {
            let Some(target) = node(arg1) else {
                return RenderMutationImpact::default();
            };
            let Some((name, value)) = arg2.split_once('\0') else {
                return RenderMutationImpact::default();
            };
            let actual_change = dom
                .with_node(target, |node| node.get_attribute(name) != Some(value))
                .unwrap_or(true);
            RenderMutationImpact {
                connected: node_is_connected(dom, target),
                actual_change,
            }
        }
        "set_attribute_ns" => {
            let Some(target) = node(arg1) else {
                return RenderMutationImpact::default();
            };
            let mut parts = arg2.splitn(3, '\0');
            let namespace = parts.next().unwrap_or("");
            let qualified = parts.next().unwrap_or("");
            let value = parts.next().unwrap_or("");
            let local = qualified
                .split_once(':')
                .map(|(_, local)| local)
                .unwrap_or(qualified);
            let actual_change = dom
                .with_node(target, |node| node.get_attribute_ns(namespace, local) != Some(value))
                .unwrap_or(true);
            RenderMutationImpact {
                connected: node_is_connected(dom, target),
                actual_change,
            }
        }
        "remove_attribute" => {
            let Some(target) = node(arg1) else {
                return RenderMutationImpact::default();
            };
            let existed = dom
                .with_node(target, |node| node.get_attribute(arg2).is_some())
                .unwrap_or(false);
            RenderMutationImpact {
                connected: node_is_connected(dom, target),
                actual_change: existed,
            }
        }
        "remove_attribute_ns" => {
            let Some(target) = node(arg1) else {
                return RenderMutationImpact::default();
            };
            let (namespace, local) = arg2.split_once('\0').unwrap_or(("", arg2));
            let existed = dom
                .with_node(target, |node| {
                    node.get_attribute_ns(namespace, local).is_some()
                })
                .unwrap_or(false);
            RenderMutationImpact {
                connected: node_is_connected(dom, target),
                actual_change: existed,
            }
        }
        "append_child" => {
            let (Some(parent), Some(child)) = (node(arg1), node(arg2)) else {
                return RenderMutationImpact::default();
            };
            let (Some(()), Some(old_parent)) =
                (dom.with_node(parent, |_| ()), dom.with_node(child, |node| node.parent))
            else {
                return RenderMutationImpact::default();
            };
            let already_last = old_parent == Some(parent)
                && dom.with_node(parent, |node| node.last_child) == Some(Some(child));
            RenderMutationImpact {
                // Moving a connected node into a detached subtree removes its
                // old box, while attaching a detached node creates a new one.
                connected: node_is_connected(dom, parent) || node_is_connected(dom, child),
                actual_change: !already_last || dom.has_cssom_stylesheet(parent) || dom.has_cssom_stylesheet(child),
            }
        }
        "remove_child" => {
            let Some(child) = node(arg1) else {
                return RenderMutationImpact::default();
            };
            RenderMutationImpact {
                connected: node_is_connected(dom, child),
                actual_change: dom.with_node(child, |node| node.parent.is_some()).unwrap_or(false),
            }
        }
        "insert_before" => {
            let (Some(new_node), Some(reference)) = (node(arg1), node(arg2)) else {
                return RenderMutationImpact::default();
            };
            if dom.with_node(new_node, |_| ()).is_none() {
                return RenderMutationImpact::default();
            }
            let Some((Some(reference_parent), reference_prev)) =
                dom.with_node(reference, |node| (node.parent, node.prev_sibling))
            else {
                return RenderMutationImpact::default();
            };
            let new_was_connected = node_is_connected(dom, new_node);
            let already_immediately_before = reference_prev == Some(new_node);
            RenderMutationImpact {
                connected: node_is_connected(dom, reference_parent) || new_was_connected,
                actual_change: new_node != reference && (!already_immediately_before
                    || dom.has_cssom_stylesheet(reference_parent) || dom.has_cssom_stylesheet(new_node)),
            }
        }
        "set_inner_html" | "set_inner_html_context" => {
            let Some(target) = node(arg1) else {
                return RenderMutationImpact::default();
            };
            RenderMutationImpact {
                connected: node_is_connected(dom, target),
                // Parsing normalizes source text, so a cheap string comparison
                // cannot prove equality. Connected replacement remains dirty.
                actual_change: dom.with_node(target, |_| ()).is_some(),
            }
        }
        "set_text_content" => {
            let Some(target) = node(arg1) else {
                return RenderMutationImpact::default();
            };
            let changed = dom
                .with_node(target, |node| match &node.data {
                    NodeData::Text { contents } => {
                        contents.as_str() != arg2 || node.parent.is_some_and(|parent| dom.has_cssom_stylesheet(parent))
                    }
                    NodeData::Comment { contents } => {
                        contents.as_str() != arg2
                    }
                    NodeData::ProcessingInstruction { data, .. } => data.as_str() != arg2,
                    // Element/DocumentFragment textContent replaces their
                    // child structure, which can change style even when the
                    // flattened text is equal (for example `<b>x</b>` -> `x`).
                    _ => {
                        let children = dom.children(target);
                        match children.as_slice() {
                            [] => !arg2.is_empty(),
                            [child] => dom
                                .with_node(*child, |child| match &child.data {
                                    NodeData::Text { contents } => contents.as_str() != arg2,
                                    _ => true,
                                })
                                .unwrap_or(true),
                            _ => true,
                        }
                    }
                })
                .unwrap_or(false);
            RenderMutationImpact {
                connected: node_is_connected(dom, target),
                actual_change: changed,
            }
        }
        _ => RenderMutationImpact::default(),
    }
}

#[cfg(feature = "render")]
fn retained_style_mutation(
    dom: &DomTree,
    cmd: &str,
    arg1: &str,
    arg2: &str,
    keep_inline_style_values: bool,
    removed_nodes: &HashSet<NodeId>,
    observing_video: bool,
) -> Option<obscura_render::RetainedStyleMutation> {
    let node = NodeId::new(arg1.parse::<u32>().ok()?);
    // The retained planner and document stylesheet cache are intentionally
    // light-tree scoped. A mutation inside a connected shadow tree must still
    // invalidate rendering, but cannot be represented by that document-local
    // dirty set until scoped stylesheet invalidation is retained separately.
    if dom.containing_shadow_root(node).is_some() {
        return None;
    }
    let removed_ids = || {
        if !observing_video { return Vec::new(); }
        removed_nodes.iter().filter_map(|&id| {
            dom.borrow_node(id)?.get_attribute("id").map(str::to_owned)
        }).collect()
    };
    match cmd {
        "set_attribute" => {
            let (name, value) = arg2.split_once('\0')?;
            if obscura_render::dom::retained_attribute_mutation_kind(dom, node, name)
                == obscura_render::dom::RetainedAttributeMutationKind::Full
            {
                return None;
            }
            let keep_value = keep_inline_style_values || !name.eq_ignore_ascii_case("style");
            Some(
                obscura_render::AttributeStyleMutation {
                node,
                name: name.to_string(),
                old_value: keep_value.then(|| {
                        dom.with_node(node, |node| node.get_attribute(name).map(str::to_owned))
                            .flatten()
                    })
                    .flatten(),
                new_value: keep_value.then(|| value.to_string()),
            }
                .into(),
            )
        }
        "remove_attribute" => {
            if obscura_render::dom::retained_attribute_mutation_kind(dom, node, arg2)
                == obscura_render::dom::RetainedAttributeMutationKind::Full
            {
                return None;
            }
            let keep_value = keep_inline_style_values || !arg2.eq_ignore_ascii_case("style");
            Some(
                obscura_render::AttributeStyleMutation {
                node,
                name: arg2.to_string(),
                old_value: keep_value.then(|| {
                        dom.with_node(node, |node| node.get_attribute(arg2).map(str::to_owned))
                            .flatten()
                    })
                    .flatten(),
                new_value: None,
            }
                .into(),
            )
        }
        "set_attribute_ns" | "remove_attribute_ns" => {
            let (namespace, attribute) = arg2.split_once('\0')?;
            if !namespace.is_empty() {
                return None;
            }
            let (name, value) = if cmd == "set_attribute_ns" {
                let (qualified, value) = attribute.split_once('\0')?;
                (qualified.split_once(':').map_or(qualified, |(_, local)| local), Some(value))
            } else {
                (attribute, None)
            };
            if obscura_render::dom::retained_attribute_mutation_kind(dom, node, name)
                == obscura_render::dom::RetainedAttributeMutationKind::Full
            {
                return None;
            }
            let keep_value = keep_inline_style_values || !name.eq_ignore_ascii_case("style");
            Some(obscura_render::AttributeStyleMutation {
                node,
                name: name.into(),
                old_value: keep_value.then(|| dom.with_node(node, |node| {
                    node.get_attribute_ns(namespace, name).map(str::to_owned)
                }).flatten()).flatten(),
                new_value: value.filter(|_| keep_value).map(str::to_owned),
            }.into())
        }
        "set_inner_html" | "set_inner_html_context" => {
            dom.borrow_node(node)?.as_element()?;
            if removed_nodes.iter().any(|&id| dom.borrow_node(id).is_some_and(|node| {
                node.as_element().is_some_and(|element| matches!(element.local.as_ref(), "style" | "link"))
            })) {
                return None;
            }
            Some(obscura_render::TreeStyleMutation::Replace {
                parent: node,
                removed_ids: removed_ids(),
            }.into())
        }
        "append_child" => {
            let child = NodeId::new(arg2.parse::<u32>().ok()?);
            dom.with_node(node, |_| ())?;
            let old_parent = dom.with_node(child, |node| node.parent)?;
            Some(
                obscura_render::TreeStyleMutation::Insert {
                    node: child,
                    old_parent,
                    new_parent: node,
                }
                .into(),
            )
        }
        "remove_child" => {
            let old_parent = dom.with_node(node, |node| node.parent)??;
            Some(obscura_render::TreeStyleMutation::Remove {
                node,
                old_parent,
                removed_ids: removed_ids(),
            }.into())
        }
        "insert_before" => {
            let reference = NodeId::new(arg2.parse::<u32>().ok()?);
            let new_parent = dom.with_node(reference, |node| node.parent)??;
            if dom.containing_shadow_root(new_parent).is_some() {
                return None;
            }
            let old_parent = dom.with_node(node, |node| node.parent)?;
            Some(
                obscura_render::TreeStyleMutation::Insert {
                    node,
                    old_parent,
                    new_parent,
                }
                .into(),
            )
        }
        "set_text_content" => match dom
            .with_node(node, |node| matches!(node.data, NodeData::Text { .. }).then_some(node.parent))?
        {
            Some(parent) => Some(
                obscura_render::TreeStyleMutation::Text {
                    node,
                    parent,
                }
                .into(),
            ),
            // Element/fragment textContent replaces a child list. That can
            // flip :empty and structural/relational selectors, so the local
            // text fast path cannot describe the mutation safely.
            None => None,
        },
        _ => None,
    }
}

#[cfg(feature = "render")]
// Modern hydration can touch thousands of distinct connected nodes before the
// first rendering opportunity. Keep a bounded safety valve for adversarial
// churn, but do not force a whole-document cascade at the scale of an ordinary
// React/Framer commit.
const MAX_PENDING_STYLE_MUTATIONS: usize = 4_096;

/// Queue one retained-style invalidation without letting animation frameworks
/// evict the whole prepared render merely because they rewrite the same inline
/// style more than once before the next rendering opportunity.
///
/// Rendering observes the attribute state at flush boundaries. Repeated writes
/// to the same node/name therefore retain the first old value and final new
/// value; intermediate values were never rendered and cannot affect selector
/// matching. Inline style keeps the first/final serialized values so CSSOM
/// metrics can distinguish transform-only edits from layout damage.
#[cfg(feature = "render")]
pub(crate) fn queue_retained_style_mutation(
    pending: &mut Vec<obscura_render::RetainedStyleMutation>,
    mutation: obscura_render::RetainedStyleMutation,
) -> bool {
    if matches!(pending.first(), Some(obscura_render::RetainedStyleMutation::Cascade)) { return true; }
    let is_resource = matches!(mutation, obscura_render::RetainedStyleMutation::Resource);
    let has_resource = pending
        .iter()
        .any(|queued| matches!(queued, obscura_render::RetainedStyleMutation::Resource));
    if is_resource && has_resource {
        return true;
    }
    if let obscura_render::RetainedStyleMutation::Animation { node } = &mutation {
        if pending.iter().any(|queued| {
            matches!(
                queued,
                obscura_render::RetainedStyleMutation::Animation { node: current }
                    if current == node
            )
        }) {
            return true;
        }
    }
    if let obscura_render::RetainedStyleMutation::WaapiAnimation { node } = &mutation {
        if pending.iter().any(|queued| {
            matches!(
                queued,
                obscura_render::RetainedStyleMutation::WaapiAnimation { node: current }
                    if current == node
            )
        }) {
            return true;
        }
    }
    if let obscura_render::RetainedStyleMutation::Attribute(next) = &mutation {
        if let Some(obscura_render::RetainedStyleMutation::Attribute(current)) =
            pending.iter_mut().find(|queued| {
                matches!(
                    queued,
                    obscura_render::RetainedStyleMutation::Attribute(current)
                        if current.node == next.node
                            && current.name.eq_ignore_ascii_case(&next.name)
                )
            })
        {
            current.new_value.clone_from(&next.new_value);
            return true;
        }
    }

    // Resource refresh is a singleton trigger, not style damage. Keep the
    // bounded safety limit on actual selector/tree/animation invalidations
    // without making a late image discard an exactly-full retained batch.
    let style_damage_len = pending.len() - usize::from(has_resource);
    if !is_resource && style_damage_len >= MAX_PENDING_STYLE_MUTATIONS {
        return false;
    }
    pending.push(mutation);
    true
}

/// Page-wide limit on concurrent background render-resource requests: the
/// bound the navigation warmup stream always had, now shared by every load
/// of the document however many scans or layout misses queue them.
#[cfg(feature = "render")]
pub const RENDER_RESOURCE_CONCURRENCY: usize = 16;

/// One finished page-transport load for the renderer cache.
#[cfg(feature = "render")]
#[derive(Debug)]
pub struct RenderResourceLoad {
    /// `document_generation` the request was made for.
    pub generation: u64,
    pub url: String,
    pub profile: Option<ImageRequestProfile>,
    pub image_request_generation: Option<u64>,
    pub is_font: bool,
    /// Final URL, status, headers and body of the response; `None` when the
    /// request failed or was blocked.
    pub response: Option<RenderResourceResponse>,
    pub network_event: Option<Box<JsNetworkEvent>>,
}

#[cfg(all(feature = "browser", feature = "render"))]
#[derive(Clone)]
pub(crate) struct RenderResourceFetcher {
    report_offline: bool,
    http_client: Option<Arc<ObscuraHttpClient>>,
    #[cfg(feature = "stealth")]
    stealth_client: Option<Arc<StealthHttpClient>>,
    callbacks: Option<Arc<CallbackRegistry>>,
    interception: Option<Arc<RenderResourceInterception>>,
}

#[cfg(all(feature = "browser", feature = "render"))]
struct RenderResourceInterception {
    tx: tokio::sync::mpsc::UnboundedSender<InterceptedRequest>,
    patterns: Vec<String>,
    request_patterns: Option<Arc<Vec<CdpRequestPattern>>>,
    response_patterns: Option<Arc<Vec<CdpRequestPattern>>>,
    handle_auth: bool,
    page_id: String,
}

#[cfg(all(feature = "browser", feature = "render"))]
impl RenderResourceFetcher {
    pub(crate) fn from_state(state: &ObscuraState) -> Self {
        Self {
            report_offline: state.network_reporting_enabled,
            http_client: state.http_client.clone(),
            #[cfg(feature = "stealth")]
            stealth_client: state.stealth_client.clone(),
            callbacks: state.callbacks.clone(),
            interception: state.intercept_tx.as_ref().filter(|_| state.intercept_enabled).map(|tx| Arc::new(RenderResourceInterception {
                tx: tx.clone(), patterns: state.intercept_url_patterns.clone(),
                page_id: state.intercept_page_id.clone(),
                request_patterns: state.cdp_request_patterns.clone(),
                response_patterns: state.cdp_response_patterns.clone(),
                handle_auth: state.handle_auth_requests,
            })),
        }
    }

    pub(crate) async fn fetch(&self, url: &url::Url, request: ResourceRequest) -> (Option<obscura_net::Response>, Option<JsNetworkEvent>) {
        let kind = if request.resource_type == ResourceType::Font { "Font" } else { "Image" };
        let Some(interception) = self.interception.as_ref().filter(|_| matches!(url.scheme(), "http" | "https")) else {
            let report = self.report_offline && request.offline && matches!(url.scheme(), "http" | "https");
            let response = self.fetch_unintercepted(url, request).await;
            let event = (report && response.is_none()).then(|| JsNetworkEvent {
                request_id: next_subresource_interception_id(), intercepted: false, url: url.to_string(),
                method: "GET".into(), resource_type: kind.into(), request_headers: HashMap::new(),
                status: 0, response_headers: HashMap::new(), body_size: 0,
                timestamp: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64(),
                error_text: Some("net::ERR_INTERNET_DISCONNECTED".into()),
            });
            return (response, event);
        };
        let matches = should_intercept_url(true, &interception.patterns, url.as_str())
            && matches_cdp_request_patterns(interception.request_patterns.as_deref().map(Vec::as_slice), url.as_str(), kind);
        if !matches && interception.response_patterns.is_none() && !interception.handle_auth {
            return (self.fetch_unintercepted(url, request).await, None);
        }
        let allow_private = self.http_client.as_ref().is_some_and(|client| client.allow_private_network);
        if validate_fetch_url(url, allow_private).is_err() { return (None, None); }
        let mut target = url.clone();
        let mut method = String::from("GET");
        let mut headers = None;
        let mut body = None;
        let mut event = None;
        let mut fulfilled = None;
        let request_id = next_subresource_interception_id();
        let hook;
        {
            #[cfg(feature = "stealth")]
            let request_headers = match (&self.stealth_client, &self.http_client) {
                (Some(client), _) => client.extra_headers.read().await.clone(),
                (_, Some(client)) => client.extra_headers.read().await.clone(),
                _ => HashMap::new(),
            };
            #[cfg(not(feature = "stealth"))]
            let request_headers = match &self.http_client {
                Some(client) => client.extra_headers.read().await.clone(),
                None => HashMap::new(),
            };
            hook = (interception.handle_auth || interception.response_patterns.is_some()).then(|| CdpResponseHook {
                tx: interception.tx.clone(), page_id: interception.page_id.clone(), request_id: request_id.clone(),
                resource_type: kind.into(), request_headers: request_headers.clone(),
                patterns: interception.response_patterns.clone().unwrap_or_default(), request_was_paused: matches,
                handle_auth: interception.handle_auth, fired: Default::default(), sequence: Default::default(),
                max_body_bytes: request.max_response_bytes,
            });
            if matches {
                let (resolver, resolution) = tokio::sync::oneshot::channel();
                if interception.tx.send(InterceptedRequest { request_id: request_id.clone(), page_id: interception.page_id.clone(),
                    url: url.to_string(), method: method.clone(), headers: request_headers.clone(),
                    resource_type: kind.into(), network_id: None, auth_challenge: None, response: None, resolver }).is_ok() {
                    event = Some(JsNetworkEvent { request_id: request_id.clone(), intercepted: true, request_headers, url: url.to_string(), method: method.clone(),
                        resource_type: kind.into(), status: 0, response_headers: HashMap::new(), body_size: 0,
                        timestamp: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64(),
                        error_text: Some("net::ERR_FAILED".into()) });
                    match resolution.await {
                        // The CDP resolution consumer emits the explicit failure.
                        Ok(InterceptResolution::ContinueResponse { .. } | InterceptResolution::FulfillResponse { .. } | InterceptResolution::Fail { .. }) => return (None, None),
                        Err(_) => { event.as_mut().unwrap().error_text = Some("net::ERR_ABORTED".into()); return (None, event); }
                        Ok(InterceptResolution::Continue { url: rewrite, method: changed_method, headers: changed_headers, body: changed_body }) => {
                            if let Some(rewrite) = rewrite {
                                match url::Url::parse(&rewrite) {
                                    Ok(rewrite) if matches!(rewrite.scheme(), "http" | "https") && validate_fetch_url(&rewrite, allow_private).is_ok() => target = rewrite,
                                    _ => return (None, event),
                                }
                            }
                            method = changed_method.unwrap_or(method);
                            headers = changed_headers;
                            body = changed_body;
                        }
                        Ok(InterceptResolution::Fulfill { status, headers: supplied, body, body_base64 }) => {
                            let bytes = if body_base64.is_empty() { body.into_bytes() } else {
                                match BASE64.decode(body_base64) { Ok(bytes) => bytes, Err(_) => return (None, event) }
                            };
                            if bytes.len() > request.max_response_bytes { return (None, event); }
                            let headers = obscura_net::client::normalize_intercepted_headers(supplied);
                            if obscura_net::client::validate_intercepted_response(&request, url, &headers).is_err() {
                                return (None, event);
                            }
                            if request.sends_credentials_to(url) {
                                let cookie_jar = self.http_client.as_ref().map(|client| client.cookie_jar.as_ref());
                                #[cfg(feature = "stealth")]
                                let cookie_jar = self.stealth_client.as_ref().map(|client| client.cookie_jar.as_ref()).or(cookie_jar);
                                if let (Some(cookie_jar), Some(cookies)) = (cookie_jar, headers.get("set-cookie")) {
                                    for cookie in cookies.lines() { cookie_jar.set_cookie(cookie, url); }
                                }
                            }
                            fulfilled = Some(obscura_net::Response { url: url.clone(), status, headers, body: bytes, redirected_from: Vec::new() });
                        }
                    }
                } else { return (self.fetch_unintercepted(url, request).await, None); }
            }
        }
        let response = if let Some(response) = fulfilled {
            if let Some(callbacks) = &self.callbacks {
                let info = obscura_net::RequestInfo { url: url.clone(), method: method.clone(), headers: HashMap::new(), resource_type: request.resource_type };
                callbacks.fire_request(&info).await;
                callbacks.fire_response(&info, &response).await;
            }
            Some(response)
        } else {
            // Both request-local transports validate the rewritten URL again,
            // including the private-network gate and guarded DNS resolution.
            #[cfg(feature = "stealth")]
            let result = match (&self.stealth_client, &self.http_client) {
                (Some(client), _) => if let Some(hook) = &hook {
                    client.fetch_resource_request_with_response_hook(&target, request, &method, body, headers, self.callbacks.as_deref(), hook).await
                } else { client.fetch_resource_request_with_callbacks(&target, request, &method, body, headers, self.callbacks.as_deref()).await },
                (_, Some(client)) => if let Some(hook) = &hook {
                    client.fetch_resource_request_with_response_hook(&target, request, &method, body, headers, self.callbacks.as_deref(), hook).await
                } else { client.fetch_resource_request_with_callbacks(&target, request, &method, body, headers, self.callbacks.as_deref()).await },
                _ => return (None, event),
            };
            #[cfg(not(feature = "stealth"))]
            let result = match &self.http_client {
                Some(client) => if let Some(hook) = &hook {
                    client.fetch_resource_request_with_response_hook(&target, request, &method, body, headers, self.callbacks.as_deref(), hook).await
                } else { client.fetch_resource_request_with_callbacks(&target, request, &method, body, headers, self.callbacks.as_deref()).await },
                None => return (None, event),
            };
            match result {
                Ok(response) => Some(response),
                Err(error) => { if let Some(event) = &mut event { event.error_text = Some(error.to_string()); } None }
            }
        };
        if event.is_none() && hook.as_ref().is_some_and(|hook| hook.fired.load(std::sync::atomic::Ordering::Relaxed)) {
            event = Some(JsNetworkEvent {
                request_id, intercepted: true, request_headers: Default::default(), url: target.to_string(), method: method.clone(),
                resource_type: kind.into(), status: 0, response_headers: Default::default(), body_size: 0,
                timestamp: 0.0, error_text: Some("net::ERR_FAILED".into()),
            });
        }
        if let Some(event) = &mut event {
            event.method = method;
            event.timestamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
            if let Some(response) = &response {
                event.status = response.status;
                event.response_headers = response.headers.clone();
                event.body_size = response.body.len();
                event.error_text = None;
            }
        }
        (response, event)
    }

    async fn fetch_unintercepted(&self, url: &url::Url, request: ResourceRequest) -> Option<obscura_net::Response> {
        #[cfg(feature = "stealth")]
        if let Some(client) = &self.stealth_client {
            return client.fetch_resource_with_callbacks(url, request, self.callbacks.as_deref()).await.ok();
        }
        match &self.http_client {
            Some(client) => client.fetch_resource_with_callbacks(url, request, self.callbacks.as_deref()).await.ok(),
            None => None,
        }
    }
}

#[cfg(feature = "render")]
#[derive(Debug)]
pub struct RenderResourceResponse {
    pub(crate) canvas_origin: Option<String>,
    pub url: String,
    pub status: u16,
    pub headers: std::collections::HashMap<String, String>,
    pub body: Arc<[u8]>,
}

/// A transport response the runtime applied; the page turns it into the
/// Network events a client expects for a subresource.
#[cfg(feature = "render")]
#[derive(Debug)]
pub struct RenderResourceEvent {
    pub is_font: bool,
    pub intercepted_request_id: Option<String>,
    pub response: RenderResourceResponse,
}

#[cfg(all(feature = "isolated", feature = "render"))]
pub(crate) fn has_page_transport(_: &ObscuraState) -> bool { false }

/// Whether this runtime is owned by a page with an asynchronous transport.
#[cfg(all(feature = "browser", feature = "render"))]
pub(crate) fn has_page_transport(state: &ObscuraState) -> bool {
    #[cfg(feature = "stealth")]
    {
        state.http_client.is_some() || state.stealth_client.is_some()
    }
    #[cfg(not(feature = "stealth"))]
    {
        state.http_client.is_some()
    }
}

/// Build the renderer resource cache for this runtime. A runtime owned by a
/// page must never let layout or paint open their own synchronous HTTP
/// requests: the compatibility loader bypasses the page's proxy, cookies,
/// interception and URL blocking, and it pins V8 for the full network
/// latency of every unknown asset (retries included). Such runtimes start
/// cache-only and are fed through the page transport; standalone render
/// runtimes without a transport keep the compatibility loader.
#[cfg(feature = "render")]
pub(crate) fn fresh_render_resources(state: &ObscuraState) -> obscura_render::RenderResourceCache {
    let mut cache = obscura_render::RenderResourceCache::default();
    if cfg!(feature = "isolated") || has_page_transport(state) {
        cache.set_sync_loading_enabled(false);
        cache.set_document_scoped(true);
    }
    cache
}

/// Rebuild resource-dependent geometry while retaining the previous computed
/// style graph. Image intrinsic sizes and font metrics can reflow the whole
/// document, but neither changes selector matching or computed declarations.
/// Coalescing this marker also makes one shared image response invalidate once
/// rather than once for every HTMLImageElement waiter.
#[cfg(feature = "render")]
pub(crate) fn invalidate_render_resource_geometry(state: &mut ObscuraState) {
    if state.prepared_render.is_some()
        && !queue_retained_style_mutation(
            &mut state.pending_style_mutations,
            obscura_render::RetainedStyleMutation::Resource,
        )
    {
        state.prepared_render = None;
        state.pending_style_mutations.clear();
    }
    state.resolved_scroll = None;
}

#[cfg(feature = "render")]
fn render_timing_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("OBSCURA_RENDER_TIMING").is_some())
}

#[cfg(feature = "render")]
fn is_render_mutation_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "set_attribute"
            | "set_form_value"
            | "add_custom_state" | "delete_custom_state" | "clear_custom_states"
            | "set_form_checked"
            | "set_form_indeterminate"
            | "reset_form_control"
            | "remove_attribute"
            | "set_attribute_ns"
            | "remove_attribute_ns"
            | "append_child"
            | "remove_child"
            | "insert_before"
            | "set_inner_html"
            | "set_inner_html_context"
            | "set_text_content"
    )
}

fn fragment_context_and_html(arg: &str) -> (html5ever::QualName, &str) {
    let mut parts = arg.splitn(3, '\0');
    let first = parts.next().unwrap_or("body");
    let second = parts.next();
    let third = parts.next();
    let (namespace, qualified, html) = match (second, third) {
        // Namespace-aware encoding used by the current bootstrap.
        (Some(qualified), Some(html)) => (first, qualified, html),
        // Backward-compatible encoding for older snapshots: `local\0html`.
        (Some(html), None) => ("http://www.w3.org/1999/xhtml", first, html),
        (None, None) => ("http://www.w3.org/1999/xhtml", "body", first),
        (None, Some(_)) => unreachable!(),
    };
    let (prefix, local) = match qualified.split_once(':') {
        Some((prefix, local)) if !prefix.is_empty() && !local.is_empty() => {
            (Some(html5ever::Prefix::from(prefix)), local)
        }
        _ => (
            None,
            if qualified.is_empty() {
                "body"
            } else {
                qualified
            },
        ),
    };
    (
        html5ever::QualName::new(
            prefix,
            html5ever::Namespace::from(namespace),
            html5ever::LocalName::from(local),
        ),
        html,
    )
}

#[op2(fast)]
fn op_script_mark_started(state: &OpState, nid: u32, frame_id: u32) -> bool {
    let shared = frame_state(state, frame_id);
    let state = shared.borrow();
    let Some(dom) = state.dom.as_ref() else {
        return false;
    };
    let node_id = NodeId::new(nid);
    if !node_is_script(dom, node_id) {
        return false;
    }
    state.already_started_scripts.borrow_mut().insert(node_id);
    true
}

#[op2(nofast, reentrant)]
fn op_execute_classic_script<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    realm: v8::Local<'s, v8::Object>,
    source: v8::Local<'s, v8::String>,
) -> Result<(), deno_error::JsErrorBox> {
    // Bound ops live in main; use the private caller's creation realm for frames.
    let context = realm.get_creation_context(scope)
        .ok_or_else(|| deno_error::JsErrorBox::type_error("Invalid script realm"))?;
    let scope = &mut v8::ContextScope::new(scope, context);
    // shortcut: preserve document-based imports until per-script bases are tracked.
    let name = v8::String::empty(scope);
    let origin = v8::ScriptOrigin::new(scope, name.into(), 0, 0, false, 0, None,
        false, false, false, None);
    if let Some(script) = v8::Script::compile(scope, source, Some(&origin)) {
        let _ = script.run(scope);
    }
    Ok(())
}

/// Atomically claim an executable script.  A false result means the node was
/// created inert by an HTML-string API or has already been prepared once.
#[op2(fast)]
fn op_script_try_start(state: &OpState, nid: u32, frame_id: u32) -> bool {
    let shared = frame_state(state, frame_id);
    let state = shared.borrow();
    let Some(dom) = state.dom.as_ref() else {
        return false;
    };
    let node_id = NodeId::new(nid);
    if !node_is_script(dom, node_id) || dom.parser_script_already_started(node_id) {
        return false;
    }
    let newly_started = state.already_started_scripts.borrow_mut().insert(node_id);
    newly_started
}

/// Attach one native shadow-tree scope without making it part of the light
/// tree. Layout intentionally remains unaware of the detached root until
/// scoped style, slot assignment, and composed-tree paint are implemented.
#[op2(fast)]
fn op_shadow_attach(
    state: &OpState,
    host_nid: u32,
    #[string] mode: String,
    options: u32,
    frame_id: u32,
) -> i32 {
    let mode = match mode.as_str() {
        "open" => ShadowRootMode::Open,
        "closed" => ShadowRootMode::Closed,
        _ => return -1,
    };
    let shared = frame_state(state, frame_id);
    let state = shared.borrow();
    let Some(dom) = state.dom.as_ref() else {
        return -1;
    };
    let host = NodeId::new(host_nid);
    if let Some(mut info) = dom.shadow_root(host).and_then(|r| dom.shadow_root_info(r)) {
        if !info.options.declarative || info.mode != mode { return -2; }
        info.options.declarative = false;
        dom.set_shadow_options(info.id, info.options);
        return info.id.raw() as i32;
    }
    match dom.attach_shadow_root(host, mode) {
        Ok(root) => {
            dom.set_shadow_options(root, obscura_dom::tree::ShadowRootOptions {
                delegates_focus: options & 1 != 0,
                clonable: options & 2 != 0,
                serializable: options & 4 != 0,
                manual_slots: options & 8 != 0,
                declarative: false,
            });
            root.raw() as i32
        }
        Err(AttachShadowError::HostAlreadyHasShadowRoot) => -2,
        Err(_) => -1,
    }
}

#[op2]
#[serde]
fn op_adopt_node(state: &OpState, destination: u32, source: u32, id: u32) -> Vec<(u32, u32)> {
    let Some(destination) = navigation_state(state, destination) else { return Vec::new() };
    let Some(source) = navigation_state(state, source) else { return Vec::new() };
    if Rc::ptr_eq(&destination, &source) { return Vec::new(); }
    let (Ok(mut destination), Ok(mut source)) = (destination.try_borrow_mut(), source.try_borrow_mut()) else { return Vec::new() };
    let (Some(target), Some(origin)) = (&destination.dom, &source.dom) else { return Vec::new() };
    let Some(pairs) = target.adopt_from(origin, NodeId::new(id)) else { return Vec::new() };
    for &(old, new) in &pairs {
        if source.already_started_scripts.get_mut().remove(&old) {
            destination.already_started_scripts.get_mut().insert(new);
        }
        #[cfg(feature = "render")]
        {
            if let Some(canvas) = source.canvas_surfaces.remove(&old) {
                destination.canvas_surfaces.insert(new, canvas);
            }
            if let Some(offset) = source.element_scroll_offsets.remove(&old) {
                destination.element_scroll_offsets.insert(new, offset);
            }
        }
    }
    pairs.into_iter().map(|(old, new)| (old.raw(), new.raw())).collect()
}

#[op2(fast)]
fn op_import_node(state: &OpState, destination: u32, source: u32, id: u32, deep: bool) -> i32 {
    let Some(destination) = navigation_state(state, destination) else { return -1 };
    let Some(source) = navigation_state(state, source) else { return -1 };
    let destination = destination.borrow();
    let source = source.borrow();
    clone_script_subtree(&source, &destination, NodeId::new(id), deep).map_or(-1, |n| n.raw() as i32)
}

/// Return native host-owned shadow identity and options. Closed roots
/// are included here; the Web-facing `Element.shadowRoot` getter applies mode
/// visibility in bootstrap.js.
#[op2]
#[string]
fn op_shadow_root_info(state: &OpState, host_nid: u32, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let state = shared.borrow();
    let Some(dom) = state.dom.as_ref() else {
        return String::new();
    };
    dom.shadow_root(NodeId::new(host_nid))
        .and_then(|root| dom.shadow_root_info(root))
        .map(|shadow| {
            let mode = match shadow.mode {
                ShadowRootMode::Open => "open",
                ShadowRootMode::Closed => "closed",
            };
            let options = shadow.options;
            let flags = options.delegates_focus as u8 | (options.clonable as u8) << 1
                | (options.serializable as u8) << 2 | (options.manual_slots as u8) << 3;
            format!("{}\0{mode}\0{flags}", shadow.id.raw())
        })
        .unwrap_or_default()
}

fn stylesheet_origin_clean(document_url: &str, response_url: &str) -> bool {
    let (Ok(document), Ok(response)) =
        (url::Url::parse(document_url), url::Url::parse(response_url))
    else {
        return false;
    };
    document.origin() == response.origin()
}

/// Install host-fetched CSS without manufacturing a page-visible `<style>`.
#[op2(fast)]
fn op_external_stylesheet_set(
    state: &OpState,
    owner_nid: u32,
    #[string] css: String,
    #[string] response_url: String,
    imported_origin_clean: bool,
    frame_id: u32,
) -> bool {
    let shared = frame_state(state, frame_id);
    let mut state = shared.borrow_mut();
    let owner = NodeId::new(owner_nid);
    let valid_owner = state.dom.as_ref().is_some_and(|dom| {
        dom.get_node(owner).is_some_and(|node| {
            node.as_element()
                .is_some_and(|element| matches!(element.local.as_ref(), "link" | "style"))
        })
    });
    if !valid_owner {
        return false;
    }
    let origin_clean = imported_origin_clean && stylesheet_origin_clean(&state.url, &response_url);
    let connected = state
        .dom
        .as_ref()
        .is_some_and(|dom| node_is_connected(dom, owner));
    let changed = state
        .dom
        .as_ref()
        .is_some_and(|dom| dom.replace_external_stylesheet(owner, css, origin_clean));
    if changed && connected {
        state.activity_generation = state.activity_generation.wrapping_add(1);
        #[cfg(feature = "render")]
        {
            invalidate_render_cascade(&mut state);
        }
    }
    changed
}

#[op2(fast)]
fn op_external_stylesheet_remove(state: &OpState, owner_nid: u32, frame_id: u32) -> bool {
    let shared = frame_state(state, frame_id);
    let mut state = shared.borrow_mut();
    let owner = NodeId::new(owner_nid);
    let connected = state
        .dom
        .as_ref()
        .is_some_and(|dom| node_is_connected(dom, owner));
    let changed = state
        .dom
        .as_ref()
        .is_some_and(|dom| dom.remove_external_stylesheet(owner));
    if changed && connected {
        state.activity_generation = state.activity_generation.wrapping_add(1);
        #[cfg(feature = "render")]
        {
            invalidate_render_cascade(&mut state);
        }
    }
    changed
}

#[op2]
#[string]
fn op_stylesheet_selector_text(#[string] selector: &str, nested: bool, scoped: bool) -> Option<String> {
    obscura_dom::selector::stylesheet_selector_text_in_context(selector, nested, scoped)
}

#[op2(fast)]
fn op_top_layer_state(state: &OpState, frame_id: u32, node: u32, modal: bool) -> bool {
    use obscura_dom::tree::TopLayerKind;
    let kind = if modal { TopLayerKind::Modal } else { TopLayerKind::Popover };
    frame_state(state, frame_id).borrow().dom.as_ref().is_some_and(|dom| dom.top_layer_state(NodeId::new(node), kind))
}

#[op2(fast)]
fn op_set_top_layer(state: &OpState, frame_id: u32, node: u32, modal: bool, showing: bool) -> bool {
    use obscura_dom::tree::TopLayerKind;
    let context = frame_state(state, frame_id);
    let mut state = context.borrow_mut();
    let kind = if modal { TopLayerKind::Modal } else { TopLayerKind::Popover };
    let changed = state.dom.as_ref().is_some_and(|dom| dom.set_top_layer_state(NodeId::new(node), kind, showing));
    if changed { invalidate_cssom_render(&mut state); }
    changed
}

#[op2(fast)]
fn op_valid_selector(#[string] selector: &str, supports: bool) -> bool {
    if supports { obscura_dom::selector::supports_selector(selector) }
    else { obscura_dom::selector::parse_selector(selector).is_ok() }
}

/// CSSOM sources change through both DOM operations and native stylesheet loading.
#[op2(fast)]
fn op_stylesheet_generation(state: &OpState, frame_id: u32, linked: bool) -> f64 {
    let shared = frame_state(state, frame_id);
    let state = shared.borrow();
    let generation = if linked {
        state.dom.as_ref().map_or(0, |dom| dom.external_stylesheet_generation())
    } else {
        state.activity_generation.wrapping_add(
            state.dom.as_ref().map_or(0, |dom| dom.external_stylesheet_generation()))
    };
    generation as f64
}

#[op2]
#[string]
fn op_font_feature_name(#[string] name: &str) -> String {
    obscura_dom::font_features::serialize_name(name)
}

#[op2]
#[serde]
fn op_font_feature_values(#[string] body: &str) -> Vec<(String, String, Vec<u32>)> {
    let mut declarations = Vec::new();
    obscura_dom::font_features::visit_values(body, |kind, key, values| {
        declarations.push((kind.to_owned(), key.to_owned(), values));
    });
    declarations
}

#[op2(fast)]
fn op_cssom_stylesheet_has(state: &OpState, owner_nid: u32, frame_id: u32) -> bool {
    frame_state(state, frame_id).borrow().dom.as_ref()
        .is_some_and(|dom| dom.has_cssom_stylesheet(NodeId::new(owner_nid)))
}

#[cfg(feature = "render")]
fn invalidate_render_cascade(state: &mut ObscuraState) {
    state.pending_style_mutations.clear();
    if state.prepared_render.is_some() {
        state.pending_style_mutations.push(obscura_render::RetainedStyleMutation::Cascade);
    }
    state.resolved_scroll = None;
}

fn invalidate_cssom_render(state: &mut ObscuraState) {
    state.activity_generation = state.activity_generation.wrapping_add(1);
    #[cfg(feature = "render")]
    {
        invalidate_render_cascade(state);
    }
}

#[op2]
fn op_cssom_stylesheet_update(
    state: &OpState, owner_nid: u32, index: u32, delete_count: u32,
    #[serde] rules: Vec<String>, reset: bool, frame_id: u32,
) -> bool {
    let shared = frame_state(state, frame_id);
    let mut state = shared.borrow_mut();
    let changed = state.dom.as_ref().is_some_and(|dom| dom.update_cssom_stylesheet(
        NodeId::new(owner_nid), index as usize, delete_count as usize, rules, reset));
    if changed { invalidate_cssom_render(&mut state); }
    changed
}

#[op2(fast)]
fn op_cssom_stylesheet_clear(state: &OpState, owner_nid: u32, frame_id: u32) {
    let shared = frame_state(state, frame_id);
    let mut state = shared.borrow_mut();
    if state.dom.as_ref().is_some_and(|dom| dom.clear_cssom_stylesheet(NodeId::new(owner_nid))) {
        invalidate_cssom_render(&mut state);
    }
}

/// Return CSSOM-readable bytes only for an origin-clean loaded sheet.
#[op2]
#[string]
fn op_external_stylesheet_get(state: &OpState, owner_nid: u32, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let state = shared.borrow();
    let Some(sheet) = state
        .dom
        .as_ref()
        .and_then(|dom| dom.external_stylesheet(NodeId::new(owner_nid)))
    else {
        return "null".to_string();
    };
    if !sheet.origin_clean {
        return r#"{"originClean":false}"#.to_string();
    }
    let css = sheet
        .sources
        .iter()
        .map(|source| source.as_ref())
        .collect::<Vec<_>>()
        .join("\n");
    serde_json::json!({ "originClean": true, "css": css }).to_string()
}

fn window_named_attributes(node: &obscura_dom::tree::Node) -> [Option<&str>; 2] {
    let Some(tag) = node.as_element() else { return [None, None] };
    let name = (tag.ns.as_ref() == "http://www.w3.org/1999/xhtml"
        && matches!(tag.local.as_ref(), "embed" | "form" | "iframe" | "img" | "object"))
        .then(|| node.get_attribute_ns("", "name")).flatten();
    [node.get_attribute_ns("", "id"), name].map(|value| value.filter(|value| !value.is_empty()))
}

#[op2(fast)]
fn op_form_owner(state: &OpState, nid: u32, frame_id: u32) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        frame_state(state, frame_id).borrow().dom.as_ref()
            .and_then(|dom| dom.form_owner(NodeId::new(nid)))
            .map_or(-1, |form| form.raw() as i32)
    })).unwrap_or_else(|_| {
        tracing::error!("op_form_owner panicked; returning null");
        -1
    })
}

#[op2]
fn op_form_cache_buffer<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>, state: &OpState, frame_id: u32,
) -> v8::Local<'s, v8::Value> {
    let backing_store = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = frame_state(state, frame_id);
        let mut state = shared.borrow_mut();
        let dom = state.dom.as_ref()?;
        let generation = dom.form_cache_generation_handle();
        if let Some(cache) = state.form_cache_buffer.as_ref() {
            if Arc::ptr_eq(&cache.generation, &generation) {
                return Some(cache.backing_store.clone());
            }
        }
        let backing_store = v8::SharedArrayBuffer::new_backing_store(scope, 8).make_shared();
        let Some(data) = backing_store.data() else {
            tracing::error!("form cache backing storage is empty");
            return None;
        };
        if !data.cast::<AtomicU32>().as_ptr().is_aligned() {
            tracing::error!("form cache backing storage is not aligned for shared uint32 words");
            return None;
        }
        let publisher = Arc::new(StdMutex::new(FormCachePublisher {
            backing_store: backing_store.clone(), generation: Arc::downgrade(&generation),
        }));
        let observer = form_cache_observer(publisher.clone(), Arc::downgrade(&generation));
        observer(generation.load(AtomicOrdering::Relaxed));
        dom.watch_form_cache_generation(Arc::downgrade(&observer));
        state.form_cache_buffer = Some(FormCacheBuffer {
            generation, backing_store: backing_store.clone(), publisher, observer: Some(observer),
        });
        Some(backing_store)
    })).unwrap_or_else(|_| {
        tracing::error!("op_form_cache_buffer panicked; rejecting cache");
        None
    });
    match backing_store {
        Some(store) => v8::SharedArrayBuffer::with_backing_store(scope, &store).into(),
        None => v8::null(scope).into(),
    }
}

/// The subtree a DOM command can disconnect frames from: its root and whether the root itself is removed.
fn structural_root<'a>(cmd: &str, arg1: &'a str, arg2: &'a str) -> Option<(&'a str, bool)> {
    match cmd {
        "append_child" => Some((arg2, true)),
        "insert_before" | "remove_child" => Some((arg1, true)),
        "set_inner_html" | "set_inner_html_context" | "set_fragment_html_executable"
            | "set_text_content" => Some((arg1, false)),
        _ => None,
    }
}

#[op2(fast)]
fn op_dom_mutation_generation(state: &OpState, frame_id: u32) -> f64 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        frame_state(state, frame_id).try_borrow().ok()
            .and_then(|gs| gs.dom.as_ref().map(|dom| dom.mutation_generation() as f64))
            .unwrap_or(f64::NAN)
    })).unwrap_or(f64::NAN)
}

/// `op_dom`'s "parent_node", "first_child", "last_child", "next_sibling" and
/// "prev_sibling", in that order, for a caller that holds a node index. Tree
/// walks read these links per node; the generic command path converts three
/// strings in and one out for each. Returns -1 where that path does.
#[op2(fast)]
fn op_dom_link(state: &OpState, nid: u32, link: u32, frame_id: u32) -> i32 {
    let shared = frame_state(state, frame_id);
    let gs = shared.borrow();
    let Some(dom) = gs.dom.as_ref() else { return -1 };
    dom.with_node(NodeId::new(nid), |node| match link {
        0 => node.parent,
        1 => node.first_child,
        2 => node.last_child,
        3 => node.next_sibling,
        4 => node.prev_sibling,
        _ => None,
    })
    .flatten()
    .map_or(-1, |id| id.index() as i32)
}

/// `op_dom`'s "text_content" without the JSON round trip.
#[op2]
#[string]
fn op_dom_text_content(state: &OpState, nid: u32, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let gs = shared.borrow();
    gs.dom.as_ref().map(|dom| dom.text_content(NodeId::new(nid))).unwrap_or_default()
}

/// `op_dom`'s "contains".
#[op2(fast)]
fn op_dom_contains(state: &OpState, nid: u32, other: u32, frame_id: u32) -> bool {
    let shared = frame_state(state, frame_id);
    let gs = shared.borrow();
    gs.dom.as_ref().is_some_and(|dom| dom.is_descendant(NodeId::new(nid), NodeId::new(other)))
}

#[op2]
#[string]
fn op_dom(
    state: &OpState,
    #[string] cmd: String,
    #[string] arg1: String,
    #[string] arg2: String,
    frame_id: u32,
    declarative: bool,
) -> String {
    let frame;
    let shared = if frame_id == 0 {
        state.borrow::<SharedState>()
    } else {
        let Some(found) = navigation_state(state, frame_id) else { return "null".into(); };
        frame = found;
        &frame
    };
    // Anti-panic boundary: a panic in a DOM op would unwind through deno_core
    // into V8's FFI frame, where V8_Fatal calls abort(3) and takes the whole
    // engine (and every CDP client) down. Catch it so one malformed selector or
    // inconsistent tree node degrades to a null result for that single call.
    // No per-call clone: on the happy path this is just a landing pad, so the
    // hot DOM path (querySelector/getAttribute/...) pays nothing measurable.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let registry = || state.borrow::<Rc<RefCell<RealmStates>>>();
        if cmd == "retire_frame" {
            if let Ok(id) = arg1.parse::<u32>() { registry().borrow_mut().retire_frame(id); }
            return "true".into();
        }
        let removed = structural_root(&cmd, &arg1, &arg2)
            .map(|(root, inclusive)| registry().borrow().frames_removed_by(shared, root, inclusive))
            .unwrap_or_default();
        #[cfg(feature = "render")]
        let unreported = {
            let state = shared.borrow();
            (state.observing_video && {
                let name = cmd.strip_prefix("move_").unwrap_or(&cmd);
                !is_render_mutation_command(name) && name != "set_focused"
            }).then(|| (cmd.clone(), state.dom.as_ref().map(DomTree::live_mutations)))
        };
        let result = op_dom_inner(shared, cmd, arg1, arg2, declarative);
        #[cfg(feature = "render")]
        if let Some((cmd, before)) = unreported {
            let mut state = shared.borrow_mut();
            if state.dom.as_ref().map(DomTree::live_mutations) != before {
                state.drop_video_nodes(format_args!("op_dom_inner {cmd}"));
                state.frame_layout_generation = state.frame_layout_generation.wrapping_add(1);
            }
        }
        if result == "true" && !removed.is_empty() {
            let registry = registry();
            let mut registry = registry.borrow_mut();
            registry.retire_frame_contexts(&removed.iter().map(|(id, _, _)| *id).collect());
            registry.cancel_inactive_frame_timers();
            registry.prune_frame_contexts();
            // The bootstrap unwraps this private mutation result before any
            // DOM caller sees it, and resets only the retired iframe identities.
            let retired: Vec<_> = removed.into_iter().map(|(_, frame, node)| (frame, node)).collect();
            serde_json::json!({"__obscuraFrameRetirements":retired,"result":result}).to_string()
        } else {
            result
        }
    }))
    .unwrap_or_else(|_| {
        tracing::error!("op_dom panicked; returning null");
        "null".to_string()
    })
}

fn op_dom_inner(shared: &SharedState, cmd: String, arg1: String, arg2: String, declarative: bool) -> String {
    let moving = matches!(cmd.as_str(), "move_append_child" | "move_insert_before");
    let cmd = if moving { cmd[5..].to_owned() } else { cmd };
    if cmd == "set_focused" {
        let mut state = shared.borrow_mut();
        if state.dom.as_ref().is_some_and(|dom| dom.set_focus_state(arg1.parse().ok().map(NodeId::new), arg2 != "hidden")) {
            #[cfg(feature = "render")]
            state.note_unclassified_command(&cmd, &arg1);
            state.activity_generation = state.activity_generation.wrapping_add(1);
            #[cfg(feature = "render")]
            invalidate_render_cascade(&mut state);
        }
        return "true".into();
    }
    if cmd == "prefers_reduced_motion" {
        return shared.borrow().media_preferences.get().0.to_string();
    }
    if cmd == "prefers_dark" {
        return shared.borrow().media_preferences.get().1.to_string();
    }
    if cmd == "performance_time_origin" {
        return shared.borrow().navigation_timing.time_origin.to_string();
    }
    if cmd == "document_protocol" {
        #[cfg(feature = "isolated")]
        return "null".into();
        #[cfg(feature = "browser")]
        return serde_json::to_string(&shared.borrow().navigation_timing.protocol).unwrap_or_else(|_| "null".into());
    }
    if cmd == "performance_timing" {
        let state = shared.borrow();
        let timing = &state.navigation_timing;
        if arg1.is_empty() {
            let values: serde_json::Map<String, serde_json::Value> = NAVIGATION_TIMING_FIELDS
                .iter().zip(timing.values).map(|(name, value)| (name.to_string(), value.into())).collect();
            return serde_json::Value::Object(values).to_string();
        }
        return timing.value(&arg1).map(|value| value.to_string()).unwrap_or_else(|| "null".into());
    }
    if cmd == "performance_lifecycle" {
        let mut state = shared.borrow_mut();
        #[cfg(feature = "render")]
        if arg1 == "loadEventStart" {
            state.animation_timeline.svg.set_document_loaded(true);
        }
        state.navigation_timing.record(&arg1);
        return "null".into();
    }
    if cmd == "document_lifecycle" {
        let mut state = shared.borrow_mut();
        if arg1 == "load" {
            if let Some(dom) = &state.dom { dom.mark_document_incomplete(false); }
        }
        // Page lifecycle collection is independent of Runtime.enable.
        // The queue remains bounded; CDP filters delivery by Page subscription.
        if matches!(arg1.as_str(), "init" | "DOMContentLoaded" | "load") {
            if state.pending_runtime_events.len() >= 1_024 {
                state.pending_runtime_events.pop_front();
            }
            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
            state.pending_runtime_events.push_back(RuntimeEvent::DocumentLifecycle { name: arg1, timestamp });
        }
        return "true".into();
    }
    {
        // Scroll offsets belong to a node at its current tree position.
        // Temporary box/style loss keeps that latent state, but DOM removal,
        // reparenting, and subtree replacement reset the affected identities,
        // matching Chromium's lifecycle behavior.
        #[cfg(feature = "render")]
        let reset_nodes = if moving { HashSet::new() } else {
            let state = shared.borrow();
            let mut roots = Vec::new();
            if let Some(dom) = state.dom.as_ref() {
                match cmd.as_str() {
                    "remove_child" => {
                        if let Ok(node) = arg1.parse::<u32>() {
                            roots.push(NodeId::new(node));
                        }
                    }
                    "append_child" => {
                        if let Ok(node) = arg2.parse::<u32>() {
                            let node = NodeId::new(node);
                            if dom.get_node(node).and_then(|node| node.parent).is_some() {
                                roots.push(node);
                            }
                        }
                    }
                    "insert_before" => {
                        if let Ok(node) = arg1.parse::<u32>() {
                            let node = NodeId::new(node);
                            if dom.get_node(node).and_then(|node| node.parent).is_some() {
                                roots.push(node);
                            }
                        }
                    }
                    "set_inner_html" | "set_inner_html_context" | "set_text_content" => {
                        if let Ok(node) = arg1.parse::<u32>() {
                            roots.extend(dom.children(NodeId::new(node)));
                        }
                    }
                    _ => {}
                }
                roots
                    .into_iter()
                    .flat_map(|root| {
                        let mut nodes = vec![root];
                        nodes.extend(dom.descendants(root));
                        nodes
                    })
                    .collect::<HashSet<_>>()
            } else {
                HashSet::new()
            }
        };
        // Any changed attribute on a connected node can participate in an
        // author selector. Detached subtree construction, failed operations,
        // and no-op value assignments cannot change live layout and preserve
        // the prepared render. The next relevant mutation invalidates once;
        // subsequent writes are coalesced until geometry is read again.
        let mut state = shared.borrow_mut();
        #[cfg(all(feature = "native-webgl", target_os = "linux"))]
        state.reset_native_canvas_for_attribute(&cmd, &arg1, &arg2);
        let impact = state
            .dom
            .as_ref()
            .map(|dom| render_mutation_impact(dom, &cmd, &arg1, &arg2))
            .unwrap_or_default();
        let invalidate = impact.connected && impact.actual_change;
        if invalidate {
            state.activity_generation = state.activity_generation.wrapping_add(1);
        }
        #[cfg(feature = "render")]
        if invalidate && matches!(cmd.as_str(), "set_attribute" | "remove_attribute" | "set_attribute_ns" | "remove_attribute_ns") {
            let mut fields = arg2.split('\0');
            let ns = if cmd.ends_with("_ns") { fields.next().unwrap_or("") } else { "" };
            let name = fields.next().unwrap_or("");
            if (ns.is_empty() || ns == "http://www.w3.org/1999/xlink") && name.rsplit(':').next() == Some("href") {
                let page: &mut ObscuraState = &mut state;
                let now = document_task_time(page) / 1000.;
                if let (Ok(raw), Some(tree)) = (arg1.parse::<u32>(), page.dom.as_ref()) {
                    page.animation_timeline.svg.target_changed(tree, NodeId::new(raw), !ns.is_empty(), now);
                }
            }
        }
        #[cfg(feature = "render")]
        let invalidate_geometry = invalidate && match cmd.as_str() {
            "add_custom_state" | "delete_custom_state" | "clear_custom_states" =>
                state.stylesheet_cache.custom_states_affect_selectors() || state.dom.as_ref().is_some_and(|dom| dom.has_shadow_roots()),
            "set_form_indeterminate" => state.prepared_render.is_some() && (state.stylesheet_cache.indeterminate_affects_selectors()
                || state.dom.as_ref().is_some_and(|dom| dom.has_shadow_roots())),
            "set_form_value" => state.prepared_render.is_some() && (state.stylesheet_cache.form_value_affects_selectors()
                || state.dom.as_ref().is_some_and(|dom| dom.has_shadow_roots() || arg1.parse().ok().is_some_and(|id|
                    dom.with_node(NodeId::new(id), |node| node.get_attribute("dir").is_some_and(|dir| dir.eq_ignore_ascii_case("auto"))).unwrap_or(false)))),
            _ => true,
        };
        #[cfg(feature = "render")]
        let retained_style_mutation = if invalidate_geometry && state.prepared_render.is_some() {
            state.dom.as_ref().and_then(|dom| {
                retained_style_mutation(dom, &cmd, &arg1, &arg2, true, &reset_nodes, state.observing_video)
            })
        } else {
            None
        };
        #[cfg(feature = "render")]
        if invalidate && state.observing_video {
            if matches!(&retained_style_mutation, Some(obscura_render::RetainedStyleMutation::Attribute(_) | obscura_render::RetainedStyleMutation::Tree(_))) {
                state.frame_classified_activity = state.frame_classified_activity.wrapping_add(1);
            } else {
                state.note_unclassified_command(&cmd, &arg1);
            }
        }
        #[cfg(feature = "render")]
        if !reset_nodes.is_empty() {
            let offsets = state.element_scroll_offsets.len();
            state.element_scroll_offsets.retain(|node, _| !reset_nodes.contains(node));
            if state.element_scroll_offsets.len() != offsets {
                state.scroll_generation = state.scroll_generation.wrapping_add(1);
            }
            if invalidate {
                state.animation_timeline.remove_subtree(reset_nodes.iter());
            }
        }
        #[cfg(feature = "render")]
        let had_prepared_render = state.prepared_render.is_some();
        #[cfg(feature = "render")]
        if invalidate_geometry {
            let mutation_time_ms = document_task_time(&state) as f32;
            // Keep animation birth epochs local to the changed subtree. A
            // single document-global timestamp made a later unrelated write
            // restart every not-yet-sampled animation at the same instant.
            let direct_root = match cmd.as_str() {
                "append_child" => arg2.parse::<u32>().ok(),
                "insert_before"
                | "set_attribute"
                | "remove_attribute"
                | "set_attribute_ns"
                | "remove_attribute_ns" => arg1.parse::<u32>().ok(),
                _ => None,
            }
            .map(NodeId::new);
            let direct_nodes = direct_root
                .and_then(|root| {
                    state.dom.as_ref().map(|dom| {
                        std::iter::once(root)
                            .chain(dom.descendants(root))
                            .collect::<Vec<_>>()
                    })
                })
                .unwrap_or_default();
            for node in direct_nodes {
                state
                    .animation_timeline
                    .note_start_candidate(node, mutation_time_ms);
            }
            let scope_root = match cmd.as_str() {
                "append_child" => arg1.parse::<u32>().ok().map(NodeId::new),
                "insert_before" => arg2
                    .parse::<u32>()
                    .ok()
                    .map(NodeId::new)
                    .and_then(|reference| state.dom.as_ref()?.with_node(reference, |node| node.parent).flatten()),
                "remove_child" => arg1
                    .parse::<u32>()
                    .ok()
                    .map(NodeId::new)
                    .and_then(|child| state.dom.as_ref()?.with_node(child, |node| node.parent).flatten()),
                "set_inner_html" | "set_inner_html_context" | "set_text_content" => {
                    arg1.parse::<u32>().ok().map(NodeId::new)
                }
                _ => None,
            };
            if let Some(root) = scope_root {
                state
                    .animation_timeline
                    .note_subtree_start_candidate(root, mutation_time_ms);
            }
            if let Some(mutation) = retained_style_mutation {
                let retained = state.prepared_render.is_some()
                    && queue_retained_style_mutation(&mut state.pending_style_mutations, mutation);
                if !retained {
                    invalidate_render_cascade(&mut state);
                }
            } else {
                invalidate_render_cascade(&mut state);
            }
            state.resolved_scroll = None;
        }
        #[cfg(feature = "render")]
        if had_prepared_render && is_render_mutation_command(&cmd) && render_timing_enabled() {
            static MUTATION_SEQUENCE: std::sync::atomic::AtomicU64 =
                std::sync::atomic::AtomicU64::new(0);
            let sequence = MUTATION_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            let detail = match cmd.as_str() {
                "set_attribute" => arg2.split_once('\0').map(|(name, _)| name).unwrap_or(""),
                "remove_attribute" => arg2.as_str(),
                _ => "",
            };
            eprintln!(
                "[timing] render-cache mutation sequence={} cmd={} node={} detail={} connected={} actual_change={} invalidated={}",
                sequence,
                cmd,
                arg1,
                detail,
                impact.connected,
                impact.actual_change,
                invalidate_geometry
            );
        }
    }
    let gs = shared.borrow();
    let dom = match &gs.dom {
        Some(d) => d,
        None => return "null".to_string(),
    };

    match cmd.as_str() {
        "autofocus_candidates" => serde_json::json!(dom.take_autofocus_candidates().into_iter()
            .map(NodeId::raw).collect::<Vec<_>>()).to_string(),
        "add_custom_state" | "delete_custom_state" | "clear_custom_states" => {
            if let Ok(nid) = arg1.parse::<u32>() {
                let node = NodeId::new(nid);
                if cmd == "clear_custom_states" { dom.clear_custom_states(node); }
                else { dom.set_custom_state(node, &arg2, cmd == "add_custom_state"); }
            }
            "null".into()
        }
        "set_form_associated" => {
            if let Ok(nid) = arg1.parse::<u32>() { dom.set_form_associated(NodeId::new(nid)); }
            "null".into()
        }
        "get_form_state" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            dom.form_control_state(nid)
                .map(|control| {
                    serde_json::json!({
                        "value": control.value,
                        "checked": control.checked,
                        "indeterminate": control.indeterminate,
                    })
                    .to_string()
                })
                .unwrap_or_else(|| "null".to_string())
        }
        "set_form_value" | "set_form_checked" | "set_form_indeterminate" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            dom.update_form_control_state(nid, |control| match cmd.as_str() {
                "set_form_value" => control.value = Some(arg2.clone()),
                "set_form_checked" => control.checked = Some(arg2 == "true"),
                _ => control.indeterminate = arg2 == "true",
            });
            "null".to_string()
        }
        "reset_form_control" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            dom.update_form_control_state(nid, |control| {
                control.value = None;
                if arg2 != "value" { control.checked = None; }
            });
            "null".to_string()
        }
        "window_named_names" => {
            let root = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            let mut names = Vec::new();
            let mut seen = HashSet::new();
            for node in std::iter::once(root).chain(dom.descendants(root)) {
                dom.with_node(node, |node| {
                    for name in window_named_attributes(node).into_iter().flatten() {
                        if seen.insert(name.to_string()) { names.push(name.to_string()); }
                    }
                });
            }
            serde_json::to_string(&names).unwrap_or_else(|_| "[]".into())
        }
        "window_named_candidates" => {
            if arg1.is_empty() { return "[]".into(); }
            let mut matches = Vec::new();
            for node_id in dom.descendants(dom.document()) {
                dom.with_node(node_id, |node| {
                    let names = window_named_attributes(node);
                    if names.contains(&Some(arg1.as_str())) {
                        let named_frame = names[1] == Some(arg1.as_str())
                            && node.as_element().is_some_and(|tag| tag.local.as_ref() == "iframe");
                        matches.push((node_id.index(), named_frame));
                    }
                });
            }
            serde_json::to_string(&matches).unwrap_or_else(|_| "[]".into())
        }
        "document_node_id" => dom.document().index().to_string(),
        "document_compat_mode" => if dom.is_quirks() { "BackCompat" } else { "CSS1Compat" }.into(),
        "document_title" => {
            // The DOM is authoritative after parsing. In particular, script
            // changes through title.textContent must be reflected by
            // document.title, not hidden behind the navigation-time snapshot.
            let title = dom
                .query_selector("title")
                .ok()
                .flatten()
                .map(|title_id| {
                    dom.text_content(title_id)
                        .split(|ch| matches!(ch, '\t' | '\n' | '\u{000C}' | '\r' | ' '))
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            serde_json::to_string(&title).unwrap_or("\"\"".into())
        }
        "document_url" => serde_json::to_string(&gs.url).unwrap_or("\"\"".into()),
        "scripting_enabled" => gs.scripting_enabled.to_string(),
        "sandbox_opaque_origin" => gs.sandbox_opaque_origin.to_string(),
        "document_origin" => serde_json::to_string(&gs.inherited_origin.clone().unwrap_or_else(|| {
            url::Url::parse(&gs.url).map(|url| url.origin().ascii_serialization())
                .unwrap_or_else(|_| "null".to_string())
        })).unwrap_or("\"null\"".into()),
        // The base for relative URLs. It differs from document_url exactly when the page carries
        // a <base href>, and that is the point: HTML resolves against the base, not the document.
        "document_base_url" => serde_json::to_string(
            &document_base_url_memoized(&gs).unwrap_or_else(|| gs.url.clone()),
        )
        .unwrap_or("\"\"".into()),
        // The unresolved attribute. After history.pushState only JS knows the URL, so only JS
        // can resolve a relative base against it.
        "document_base_href" => {
            serde_json::to_string(&document_base_href_memoized(&gs).unwrap_or_default())
                .unwrap_or("\"\"".into())
        }
        "document_referrer" => serde_json::to_string(&gs.referrer).unwrap_or("\"\"".into()),
        "document_last_modified" => serde_json::to_string(&gs.document_last_modified).unwrap_or("null".into()),
        "document_encoding" => serde_json::to_string(&gs.encoding).unwrap_or("\"UTF-8\"".into()),
        "document_content_type" => {
            serde_json::to_string(&gs.content_type).unwrap_or("\"text/html\"".into())
        }
        "document_current_script" => gs.current_script.map_or_else(|| "0".into(), |node| node.index().to_string()),
        "document_element" | "document_head" | "document_body" => {
            let root = if arg1.is_empty() { Some(dom.document()) }
                else { arg1.parse::<u32>().ok().map(NodeId::new) };
            let element = root.and_then(|root| {
                // A shim's element root differs from a container holding its current root.
                if arg2 == "element" {
                    return dom.borrow_node(root).and_then(|node| node.as_element().map(|_| root));
                }
                dom.find_child(root, |node| node.as_element().is_some())
            });
            let found = element.and_then(|element| {
                if cmd == "document_element" { return Some(element); }
                let node = dom.borrow_node(element)?;
                let name = node.as_element()?;
                if name.ns.as_ref() != "http://www.w3.org/1999/xhtml" || name.local.as_ref() != "html" {
                    return None;
                }
                dom.find_child(element, |node| node.as_element().is_some_and(|name| {
                    name.ns.as_ref() == "http://www.w3.org/1999/xhtml"
                        && if cmd == "document_head" { name.local.as_ref() == "head" }
                           else { matches!(name.local.as_ref(), "body" | "frameset") }
                }))
            });
            found.map_or_else(|| "-1".into(), |node| node.index().to_string())
        }
        "document_doctype" => {
            for cid in dom.children(dom.document()) {
                if let Some(n) = dom.get_node(cid) {
                    if let obscura_dom::NodeData::Doctype {
                        name,
                        public_id,
                        system_id,
                    } = &n.data
                    {
                        return serde_json::json!({
                            "name": name,
                            "publicId": public_id,
                            "systemId": system_id,
                            "nodeId": cid.index(),
                        })
                        .to_string();
                    }
                }
            }
            "null".into()
        }
        "get_element_by_id" => dom.document_element_by_id(&arg1)
            .map(|id| id.index().to_string())
            .unwrap_or("-1".into()),
        "has_animation_handler" => dom.descendants(dom.document()).into_iter().any(|id| {
            dom.with_node(id, |node| ["onanimationstart", "onanimationend",
                "onanimationiteration", "onanimationcancel"].iter()
                .any(|name| node.get_attribute(name).is_some())).unwrap_or(false)
        }).to_string(),
        "query_selector" | "query_selector_scoped" => {
            let (root, selector) = if cmd == "query_selector" { (dom.document(), &arg1) }
                else { (NodeId::new(arg1.parse().unwrap_or(0)), &arg2) };
            match dom.query_selector_from(root, selector) {
                Ok(Some(id)) => id.index().to_string(),
                Ok(None) => "-1".into(),
                Err(_) => "SyntaxError".into(),
            }
        }
        "query_selector_all" | "query_selector_all_scoped" => {
            let (root, selector) = if cmd == "query_selector_all" { (dom.document(), &arg1) }
                else { (NodeId::new(arg1.parse().unwrap_or(0)), &arg2) };
            match dom.query_selector_all_from(root, selector) {
                Ok(ids) => serde_json::to_string(&ids.iter().map(|id| id.raw()).collect::<Vec<_>>()).unwrap_or_default(),
                Err(_) => "SyntaxError".into(),
            }
        }
        "control_disabled" => arg1.parse().is_ok_and(|id| dom.is_disabled_control(NodeId::new(id))).to_string(),
        "matches_selector" => {
            let nid = NodeId::new(arg1.parse::<u32>().unwrap_or(0));
            dom.matches_selector(nid, &arg2).map(|v| v.to_string()).unwrap_or_else(|_| "SyntaxError".into())
        }
        "node_type" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            dom.with_node(NodeId::new(nid), |n| match &n.data {
                NodeData::Document => "9",
                NodeData::Element { .. } => "1",
                NodeData::Text { .. } if dom.is_cdata(NodeId::new(nid)) => "4",
                NodeData::Text { .. } => "3",
                NodeData::Comment { .. } => "8",
                NodeData::Doctype { .. } => "10",
                NodeData::ProcessingInstruction { .. } => "7",
            })
            .unwrap_or("0")
            .into()
        }
        "node_name" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let name: String = dom
                .with_node(NodeId::new(nid), |n| match &n.data {
                    NodeData::Document => "#document".to_string(),
                    NodeData::Element { name, .. } => name.local.as_ref().to_ascii_uppercase(),
                    NodeData::Text { .. } => "#text".to_string(),
                    NodeData::Comment { .. } => "#comment".to_string(),
                    NodeData::Doctype { name, .. } => name.clone(),
                    NodeData::ProcessingInstruction { target, .. } => target.clone(),
                })
                .unwrap_or_default();
            serde_json::to_string(&name).unwrap_or("\"\"".into())
        }
        "text_content" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            serde_json::to_string(&dom.text_content(NodeId::new(nid))).unwrap_or("\"\"".into())
        }
        "parent_node" | "first_child" | "last_child" | "next_sibling" | "prev_sibling" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            dom.with_node(NodeId::new(nid), |n| match cmd.as_str() {
                "parent_node" => n.parent,
                "first_child" => n.first_child,
                "last_child" => n.last_child,
                "next_sibling" => n.next_sibling,
                "prev_sibling" => n.prev_sibling,
                _ => None,
            })
            .flatten()
            .map(|id| id.index().to_string())
            .unwrap_or("-1".into())
        }
        "next_in_subtree" => {
            let root = NodeId::new(arg1.parse::<u32>().unwrap_or(0));
            let current = NodeId::new(arg2.parse::<u32>().unwrap_or(0));
            dom.next_in_subtree(root, current)
                .map(|id| id.index().to_string())
                .unwrap_or("-1".into())
        }
        // Reverse document order within a subtree, for NodeIterator's backward
        // walk (which prunes nothing, so the whole step fits in the DOM layer).
        "prev_in_subtree" => {
            let root = NodeId::new(arg1.parse::<u32>().unwrap_or(0));
            let current = NodeId::new(arg2.parse::<u32>().unwrap_or(0));
            dom.prev_in_subtree(root, current)
                .map(|id| id.index().to_string())
                .unwrap_or("-1".into())
        }
        // Step past a whole subtree rather than into it: NodeFilter.FILTER_REJECT
        // prunes the rejected node's descendants, unlike FILTER_SKIP.
        "next_after_subtree" => {
            let root = NodeId::new(arg1.parse::<u32>().unwrap_or(0));
            let current = NodeId::new(arg2.parse::<u32>().unwrap_or(0));
            dom.next_after_subtree(root, current)
                .map(|id| id.index().to_string())
                .unwrap_or("-1".into())
        }
        "bounded_descendants" => {
            let (Ok(root), Ok(limit)) = (arg1.parse::<u32>(), arg2.parse::<usize>()) else {
                return "null".into();
            };
            let mut ids = Vec::new();
            let root = NodeId::new(root);
            let nodes = std::iter::successors(dom.next_in_subtree(root, root), |id| dom.next_in_subtree(root, *id));
            for id in nodes.take(dom.len()) {
                if ids.len() == limit { return "null".into(); }
                ids.push(id.raw());
            }
            serde_json::to_string(&ids).unwrap_or_else(|_| "null".into())
        }
        "child_nodes" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let ids: Vec<i32> = dom
                .children(NodeId::new(nid))
                .iter()
                .map(|id| id.index() as i32)
                .collect();
            serde_json::to_string(&ids).unwrap_or("[]".into())
        }
        "assigned_slot" => {
            let node = NodeId::new(arg1.parse::<u32>().unwrap_or(u32::MAX));
            let valid = dom.with_node(node, |n| match arg2.as_str() {
                "element" => n.is_element(),
                "text" => matches!(n.data, NodeData::Text { .. }),
                _ => false,
            }).unwrap_or(false);
            if !valid {
                return "-2".into();
            }
            dom.assigned_slot(node)
                .filter(|slot| dom.containing_shadow_root(*slot)
                    .and_then(|root| dom.shadow_root_info(root))
                    .is_some_and(|info| info.mode == ShadowRootMode::Open))
                .map_or_else(|| "-1".into(), |slot| slot.index().to_string())
        }
        // Nodes directly assigned to an HTML <slot> (named slot assignment; the
        // first same-name slot in the shadow tree wins). `null` when the node is
        // not an HTML slot inside a shadow tree, so JS can tell "no slot" from
        // "slot without assignments" and fall back to the slot's own children.
        "elements_by_tag" => {
            let Ok((namespace, name, html)) = serde_json::from_str::<(Option<String>, String, bool)>(&arg2) else { return "null".to_owned() };
            let root = NodeId::new(arg1.parse().unwrap_or(0));
            let ids: Vec<_> = dom.elements_by_tag(root, &name, namespace.as_deref(), html).into_iter().map(NodeId::raw).collect();
            serde_json::to_string(&ids).unwrap_or_default()
        }
        "shadow_including_elements" => {
            let (Ok(root), Ok(names)) = (arg1.parse::<u32>(), serde_json::from_str(&arg2)) else { return "[]".into() };
            let ids: Vec<_> = dom.shadow_including_elements(NodeId::new(root), &names).into_iter().map(NodeId::raw).collect();
            serde_json::json!(ids).to_string()
        }
        "has_shadow_roots" => dom.has_shadow_roots().to_string(),
        "assigned_slot" => {
            let slot = arg1.parse::<u32>().ok().and_then(|id| dom.assigned_slot(NodeId::new(id)));
            slot.map_or_else(|| "-1".into(), |id| id.raw().to_string())
        }
        "assigned_nodes" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            match dom.assigned_nodes(NodeId::new(nid)) {
                Some(ids) => {
                    let ids: Vec<i32> = ids.iter().map(|id| id.index() as i32).collect();
                    serde_json::to_string(&ids).unwrap_or("[]".into())
                }
                None => "null".into(),
            }
        }
        "form_owner" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            serde_json::json!(dom.form_owner(nid).map(|form| form.index())).to_string()
        }
        "form_controls" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            serde_json::json!(dom.form_controls(nid).map(|controls| {
                controls.into_iter().map(|control| control.index()).collect::<Vec<_>>()
            })).to_string()
        }
        "table_rows" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            serde_json::json!(dom.table_rows(nid).map(|rows| {
                rows.into_iter().map(|row| row.index()).collect::<Vec<_>>()
            })).to_string()
        }
        "table_interface" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            serde_json::json!(dom.table_interface(nid)).to_string()
        }
        "table_head" | "table_foot" | "table_bodies" | "table_section_rows" | "table_row_cells" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            let elements = match cmd.as_str() {
                "table_head" => dom.table_sections(nid, "thead"),
                "table_foot" => dom.table_sections(nid, "tfoot"),
                "table_bodies" => dom.table_sections(nid, "tbody"),
                "table_section_rows" => dom.table_section_rows(nid),
                _ => dom.table_row_cells(nid),
            };
            serde_json::json!(elements.map(|elements| {
                elements.into_iter().map(|element| element.index()).collect::<Vec<_>>()
            })).to_string()
        }
        "table_row_index" | "table_section_row_index" | "table_cell_index" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            let index = match cmd.as_str() {
                "table_row_index" => dom.table_row_index(nid, false),
                "table_section_row_index" => dom.table_row_index(nid, true),
                _ => dom.table_cell_index(nid),
            };
            serde_json::json!(index).to_string()
        }
        "select_options" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            serde_json::json!(dom.select_options(nid).map(|options| {
                options.into_iter().map(|option| option.index()).collect::<Vec<_>>()
            })).to_string()
        }
        "option_index" => {
            let nid = NodeId::new(arg1.parse().unwrap_or(u32::MAX));
            serde_json::json!(dom.option_index(nid)).to_string()
        }
        "tag_name" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            dom
                .with_node(NodeId::new(nid), |n| {
                    n.as_element().map(|name| {
                        let html = name.ns == html5ever::ns!(html);
                        let tag = if html && arg2 == "xml" {
                            match &name.prefix {
                                Some(prefix) => format!("{}:{}", prefix, name.local),
                                None => name.local.to_string(),
                            }
                        } else {
                            element_tag_name(name)
                        };
                        if arg2 == "interface" && (!html || name.prefix.is_some()
                            || name.local.as_ref().bytes().any(|byte| byte.is_ascii_uppercase())) {
                            serde_json::json!([tag, name.ns.as_ref(), name.local.as_ref()]).to_string()
                        } else {
                            serde_json::Value::String(tag).to_string()
                        }
                    })
                })
                .flatten()
                .unwrap_or_else(|| "\"\"".into())
        }
        "prefix" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let prefix = dom.with_node(NodeId::new(nid), |n| {
                n.as_element().and_then(|name| name.prefix.as_ref().map(|prefix| prefix.to_string()))
            }).flatten();
            serde_json::to_string(&prefix).unwrap_or("null".into())
        }
        "local_name" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let name = dom
                .with_node(NodeId::new(nid), |n| {
                    n.as_element().map(|name| name.local.to_string())
                })
                .flatten()
                .unwrap_or_default();
            serde_json::to_string(&name).unwrap_or("\"\"".into())
        }
        // The tree builder already assigns foreign content (an <svg>/<math>
        // subtree) its own namespace; expose it so JS does not have to guess
        // the namespace from the tag name.
        "namespace_uri" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let ns = dom
                .with_node(NodeId::new(nid), |n| {
                    n.as_element().map(|name| name.ns.as_ref().to_string())
                })
                .flatten()
                .unwrap_or_default();
            serde_json::to_string(&ns).unwrap_or("\"\"".into())
        }
        "get_attribute" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let val = dom
                .with_node(NodeId::new(nid), |n| {
                    n.get_attribute(&arg2).map(|s| s.to_string())
                })
                .flatten();
            serde_json::to_string(&val).unwrap_or("null".into())
        }
        "serialize_xml" => {
            let Ok(id) = arg1.parse::<u32>() else { return "null".into(); };
            serde_json::json!(obscura_dom::xml::serialize_xml(dom, NodeId::new(id))).to_string()
        }
        "parse_xml_document" | "parse_xml_for_display" => {
            let Ok(id) = arg1.parse::<u32>() else { return "null".into(); };
            let root = NodeId::new(id);
            if root == dom.document() || !dom.with_node(root, |n| n.is_document() && n.first_child.is_none()).unwrap_or(false) {
                return "null".into();
            }
            if cmd == "parse_xml_for_display" {
                obscura_dom::xml::parse_xml_for_display_into(dom, root, &arg2);
                mark_script_subtree_started(&gs, root);
                return "null".into();
            }
            match obscura_dom::xml::parse_xml(&arg2) {
                Ok(parsed) => {
                    dom.import_children_from(root, &parsed, parsed.document());
                    mark_script_subtree_started(&gs, root);
                    "null".into()
                }
                Err(message) => serde_json::json!(message).to_string(),
            }
        }
        "parse_html_document" => {
            let root = NodeId::new(arg1.parse::<u32>().unwrap_or(0));
            if root == dom.document() || !dom.with_node(root, |node| matches!(node.data, NodeData::Document)).unwrap_or(false)
                || !dom.children(root).is_empty()
            {
                return "null".into();
            }
            let parsed = obscura_dom::parse_html_with_options(&arg2, false, declarative);
            dom.import_children_from(root, &parsed, parsed.document());
            mark_script_subtree_started(&gs, root);
            if parsed.is_quirks() { "BackCompat" } else { "CSS1Compat" }.into()
        }
        "attribute_metadata" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let info = dom.with_node(NodeId::new(nid), |node| {
                let attr = node.attrs()?.iter().find(|attr| attr.qualified_name_eq(&arg2))?;
                Some(serde_json::json!({
                    "name": attr.qualified_name(), "value": attr.value,
                    "namespaceURI": if attr.name.ns.is_empty() { None } else { Some(attr.name.ns.as_ref()) },
                    "prefix": attr.name.prefix.as_ref().map(|prefix| prefix.as_ref()),
                }))
            }).flatten();
            serde_json::to_string(&info).unwrap_or("null".into())
        }
        "attribute_names" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let names: Vec<String> = dom
                .with_node(NodeId::new(nid), |n| {
                    n.attrs()
                        .map(|a| a.iter().map(|x| x.qualified_name()).collect())
                        .unwrap_or_default()
                })
                .unwrap_or_default();
            serde_json::to_string(&names).unwrap_or("[]".into())
        }
        "set_attribute" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let node_id = NodeId::new(nid);
            if let Some((name, value)) = arg2.split_once('\0') {
                #[cfg(feature = "render")]
                if matches!(name, "src" | "srcset" | "sizes" | "crossorigin") {
                    gs.render_resources.forget_html_image_request(node_id);
                }
                if name == "id" {
                    let old_id = dom
                        .with_node(node_id, |n| n.get_attribute("id").map(|s| s.to_string()))
                        .flatten();
                    dom.with_node_mut(node_id, |n| n.set_attribute(name, value.to_string()));
                    dom.update_id_index(node_id, old_id.as_deref(), Some(value));
                } else {
                    dom.with_node_mut(node_id, |n| n.set_attribute(name, value.to_string()));
                }
            }
            "true".into()
        }
        "html_with_shadow_roots" => {
            let Ok(id) = arg1.parse::<u32>() else { return "null".into() };
            let Ok((serializable, roots)) = serde_json::from_str::<(bool, Vec<u32>)>(&arg2) else { return "null".into() };
            let roots = roots.into_iter().map(NodeId::new).collect();
            serde_json::json!(dom.html_with_shadow_roots(NodeId::new(id), serializable, &roots)).to_string()
        }
        "inner_html" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            serde_json::to_string(&dom.inner_html(NodeId::new(nid))).unwrap_or("\"\"".into())
        }
        "outer_html" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            serde_json::to_string(&dom.outer_html(NodeId::new(nid))).unwrap_or("\"\"".into())
        }
        "append_child" => {
            // Reject if either nid failed to parse (was "undefined"/empty) — those
            // default to 0 which is the document root, and silently operating on it
            // corrupts the tree. Require both args to be valid positive integers.
            let parent = match arg1.parse::<u32>() {
                Ok(n) => n,
                Err(_) => return "false".into(),
            };
            let child = match arg2.parse::<u32>() {
                Ok(n) => n,
                Err(_) => return "false".into(),
            };
            let parent = NodeId::new(parent);
            let child = NodeId::new(child);
            dom.append_child(parent, child);
            (dom.get_node(child).and_then(|node| node.parent) == Some(parent)).to_string()
        }
        "remove_child" => {
            let child = match arg1.parse::<u32>() {
                Ok(n) => n,
                Err(_) => return "false".into(),
            };
            let child = NodeId::new(child);
            let had_parent = dom
                .get_node(child)
                .is_some_and(|node| node.parent.is_some());
            dom.remove_child(child);
            (had_parent
                && dom
                    .get_node(child)
                    .is_some_and(|node| node.parent.is_none()))
            .to_string()
        }
        "insert_before" => {
            let new_node = match arg1.parse::<u32>() {
                Ok(n) => n,
                Err(_) => return "false".into(),
            };
            let ref_node = match arg2.parse::<u32>() {
                Ok(n) => n,
                Err(_) => return "false".into(),
            };
            let ref_node = NodeId::new(ref_node);
            let new_node = NodeId::new(new_node);
            let expected_parent = dom.get_node(ref_node).and_then(|node| node.parent);
            dom.insert_before(ref_node, new_node);
            (expected_parent.is_some()
                && dom.get_node(new_node).and_then(|node| node.parent) == expected_parent)
                .to_string()
        }
        "remove_attribute" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let node_id = NodeId::new(nid);
            #[cfg(feature = "render")]
            if matches!(arg2.as_str(), "src" | "srcset" | "sizes" | "crossorigin") {
                gs.render_resources.forget_html_image_request(node_id);
            }
            // Removing `id` must clear the id_index too, matching set_attribute /
            // remove_attribute_ns; otherwise getElementById keeps returning the
            // still-attached element (#1013).
            let old_id = if arg2 == "id" {
                dom.with_node(node_id, |n| n.get_attribute("id").map(str::to_owned))
                    .flatten()
            } else {
                None
            };
            dom.with_node_mut(node_id, |n| {
                if let NodeData::Element { attrs, .. } = &mut n.data {
                    attrs.retain(|a| !a.qualified_name_eq(&arg2));
                }
            });
            if arg2 == "id" {
                dom.update_id_index(node_id, old_id.as_deref(), None);
            }
            "true".into()
        }
        // Namespace-aware attribute ops. arg2 packs the pieces with a NUL:
        //   get/remove: "<namespace>\0<localName>"
        //   set:        "<namespace>\0<qualifiedName>\0<value>"
        "get_attribute_ns" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let (ns, local) = arg2.split_once('\0').unwrap_or(("", arg2.as_str()));
            let val = dom
                .with_node(NodeId::new(nid), |n| {
                    n.get_attribute_ns(ns, local).map(|s| s.to_string())
                })
                .flatten();
            serde_json::to_string(&val).unwrap_or("null".into())
        }
        "set_attribute_ns" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let node_id = NodeId::new(nid);
            let mut parts = arg2.splitn(3, '\0');
            let ns = parts.next().unwrap_or("");
            let qualified = parts.next().unwrap_or("");
            let value = parts.next().unwrap_or("");
            if !qualified.is_empty() {
                #[cfg(feature = "render")]
                if ns.is_empty() && matches!(qualified, "src" | "srcset" | "sizes" | "crossorigin") {
                    gs.render_resources.forget_html_image_request(node_id);
                }
                let local = qualified
                    .split_once(':')
                    .map(|(_, local)| local)
                    .unwrap_or(qualified);
                if ns.is_empty() && local == "id" {
                    let old_id = dom
                        .with_node(node_id, |n| n.get_attribute("id").map(str::to_owned))
                        .flatten();
                    dom.with_node_mut(node_id, |n| {
                        n.set_attribute_ns(ns, qualified, value.to_string())
                    });
                    dom.update_id_index(node_id, old_id.as_deref(), Some(value));
                } else {
                    dom.with_node_mut(node_id, |n| {
                        n.set_attribute_ns(ns, qualified, value.to_string())
                    });
                }
            }
            "true".into()
        }
        "remove_attribute_ns" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let node_id = NodeId::new(nid);
            let (ns, local) = arg2.split_once('\0').unwrap_or(("", arg2.as_str()));
            #[cfg(feature = "render")]
            if arg2.starts_with('\0') && matches!(local, "src" | "srcset" | "sizes" | "crossorigin") {
                gs.render_resources.forget_html_image_request(node_id);
            }
            if ns.is_empty() && local == "id" {
                let old_id = dom
                    .with_node(node_id, |n| n.get_attribute("id").map(str::to_owned))
                    .flatten();
                dom.with_node_mut(node_id, |n| n.remove_attribute_ns(ns, local));
                dom.update_id_index(node_id, old_id.as_deref(), None);
            } else {
                dom.with_node_mut(node_id, |n| n.remove_attribute_ns(ns, local));
            }
            "true".into()
        }
        "set_inner_html" => {
            let nid = match arg1.parse::<u32>() {
                Ok(n) if n > 0 => n,
                // nid=0 is the document root; never allow innerHTML to clear it.
                // nid parse failure (e.g. "undefined") also falls here.
                _ => return "false".into(),
            };
            let target = NodeId::new(nid);
            let children = dom.children(target);
            for child in children {
                dom.detach(child);
            }
            if !arg2.is_empty() {
                let context_name = dom
                    .with_node(target, |node| match &node.data {
                        NodeData::Element { name, .. } => Some(name.clone()),
                        _ => None,
                    })
                    .flatten();
                let fragment = match context_name {
                    Some(name) => obscura_dom::parse_fragment_with_shadow_roots(&arg2, name, declarative),
                    None => obscura_dom::parse_fragment(&arg2),
                };
                let import_root = fragment.fragment_root();
                dom.import_children_from(target, &fragment, import_root);
                for child in dom.children(target) {
                    mark_script_subtree_started(&gs, child);
                }
            }
            "true".into()
        }
        "set_inner_html_context" => {
            let nid = match arg1.parse::<u32>() {
                Ok(n) if n > 0 => n,
                _ => return "false".into(),
            };
            let target = NodeId::new(nid);
            let (context_name, html) = fragment_context_and_html(&arg2);
            for child in dom.children(target) {
                dom.detach(child);
            }
            if !html.is_empty() {
                let fragment = obscura_dom::parse_fragment_with_shadow_roots(html, context_name, declarative);
                let import_root = fragment.fragment_root();
                dom.import_children_from(target, &fragment, import_root);
                for child in dom.children(target) {
                    mark_script_subtree_started(&gs, child);
                }
            }
            "true".into()
        }
        // Range.createContextualFragment has a deliberately different script
        // policy from innerHTML: scripts remain eligible and are prepared when
        // the returned fragment is inserted into a connected document.
        "set_fragment_html_executable" => {
            let nid = match arg1.parse::<u32>() {
                Ok(n) if n > 0 => n,
                _ => return "false".into(),
            };
            let target = NodeId::new(nid);
            let (context_name, html) = fragment_context_and_html(&arg2);
            for child in dom.children(target) {
                dom.detach(child);
            }
            if !html.is_empty() {
                let fragment = obscura_dom::parse_fragment_with_context(html, context_name);
                let import_root = fragment.fragment_root();
                dom.import_children_from(target, &fragment, import_root);
                // Range EOF scripts also keep copies inert; document-parser
                // EOF scripts instead allow fresh explicit clones in Chromium.
                if fragment.has_parser_started_scripts() {
                    gs.already_started_scripts.borrow_mut().extend(
                        script_nodes_including_template_contents(dom, target).into_iter()
                            .filter(|node| dom.parser_script_already_started(*node)));
                }
            }
            "true".into()
        }
        // document.write() feeds the document's input stream, so the calls
        // share one parser and one tokenizer state. Returns the nodes that
        // became complete with this call, for the caller to run scripts among.
        // Returns [[parent, node, before], …], parents before children. A `parent` of -1 means the node
        // belongs at the insertion point, which the caller knows. Nothing is inserted here:
        // that must go through Node.appendChild on the JS side, because that call also reports
        // the mutation, registers window named access, and loads a written stylesheet.
        "document_write" | "document_write_close" => {
            let mut slot = gs.write_stream.borrow_mut();
            let placements = if cmd == "document_write_close" {
                let Some(mut stream) = slot.take() else { return "[]".into(); };
                stream.close(dom)
            } else {
                slot.get_or_insert_with(|| DocumentWriteStream::new(false)).write(&arg2, dom)
            };
            if placements
                .iter()
                .any(|placement| node_is_script(dom, placement.node))
            {
                gs.document_write_inserted_script.set(true);
            }
            let pairs: Vec<[i32; 3]> = placements
                .iter()
                .map(|placement| {
                    [
                        placement.parent.map_or(-1, |id| id.index() as i32),
                        placement.node.index() as i32,
                        placement.before.map_or(-1, |id| id.index() as i32),
                    ]
                })
                .collect();
            serde_json::to_string(&pairs).unwrap_or("[]".into())
        }
        // document.open() discards what the input stream holds and starts over.
        "document_write_reset" => {
            dom.set_quirks(false);
            *gs.write_stream.borrow_mut() = Some(DocumentWriteStream::new(true));
            gs.document_write_inserted_script.set(false);
            "true".into()
        }
        "set_text_content" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            dom.with_node_mut(NodeId::new(nid), |n| match &mut n.data {
                NodeData::Text { contents } => {
                    *contents = arg2.clone();
                }
                NodeData::Comment { contents } => {
                    *contents = arg2.clone();
                }
                NodeData::ProcessingInstruction { data, .. } => {
                    *data = arg2.clone();
                }
                _ => {}
            });
            "true".into()
        }
        // A <template>'s children live in a separate contents document, so this
        // is the only route to them from JS. Allocates one on demand for
        // templates built via createElement.
        "template_contents" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            dom.template_contents(NodeId::new(nid))
                .map(|id| id.index().to_string())
                .unwrap_or("-1".into())
        }
        "create_document_fragment" => dom.new_node(NodeData::Document).index().to_string(),
        "create_detached_document" => dom.new_detached_document().index().to_string(),
        "clone_node" => {
            let nid = match arg1.parse::<u32>() {
                Ok(n) => n,
                Err(_) => return "-1".into(),
            };
            let source = NodeId::new(nid);
            clone_script_subtree(&gs, &gs, source, arg2 == "true").map_or_else(|| "-1".into(), |cloned| cloned.index().to_string())
        }
        "custom_element_is" => arg1.parse().ok().and_then(|id| dom.custom_element_is(NodeId::new(id)))
            .map_or_else(|| "null".into(), |name| serde_json::json!(name).to_string()),
        "set_custom_element_is" => {
            if let Ok(id) = arg1.parse() { dom.set_custom_element_is(NodeId::new(id), Some(arg2)); }
            "true".into()
        }
        "create_element" => {
            let id = dom.new_node(NodeData::Element {
                name: html5ever::QualName::new(
                    None,
                    html5ever::ns!(html),
                    html5ever::LocalName::from(arg1.as_str()),
                ),
                attrs: vec![],
                template_contents: None,
                mathml_annotation_xml_integration_point: false,
            });
            if !arg2.is_empty() { dom.set_custom_element_is(id, Some(arg2)); }
            id.raw().to_string()
        }
        "create_element_ns" => {
            let (namespace, qualified) = arg1.split_once('\0').unwrap_or(("", arg1.as_str()));
            let (prefix, local) = match qualified.split_once(':') {
                _ if arg2 == "local" => (None, qualified),
                Some((prefix, local)) if !prefix.is_empty() && !local.is_empty() => {
                    (Some(html5ever::Prefix::from(prefix)), local)
                }
                None if !qualified.is_empty() => (None, qualified),
                _ => return "-1".into(),
            };
            dom.new_node(NodeData::Element {
                name: html5ever::QualName::new(
                    prefix,
                    html5ever::Namespace::from(namespace),
                    html5ever::LocalName::from(local),
                ),
                attrs: vec![],
                template_contents: None,
                mathml_annotation_xml_integration_point: false,
            })
            .index()
            .to_string()
        }
        "create_text_node" => dom
            .new_node(NodeData::Text {
                contents: arg1.clone(),
            })
            .index()
            .to_string(),
        "create_cdata_section" => dom.new_cdata(arg1).raw().to_string(),
        "create_comment_node" => dom
            .new_node(NodeData::Comment {
                contents: arg1.clone(),
            })
            .index()
            .to_string(),
        "create_processing_instruction" => {
            // arg1 = target, arg2 = data
            dom.new_node(NodeData::ProcessingInstruction {
                target: arg1.clone(),
                data: arg2.clone(),
            })
            .index()
            .to_string()
        }
        "create_doctype" => {
            let [public_id, system_id] = serde_json::from_str::<[String; 2]>(&arg2).unwrap_or_default();
            dom.new_node(NodeData::Doctype { name: arg1.clone(), public_id, system_id })
            .index()
            .to_string()
        }
        "pi_target" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let val = dom
                .with_node(NodeId::new(nid), |n| match &n.data {
                    NodeData::ProcessingInstruction { target, .. } => Some(target.clone()),
                    _ => None,
                })
                .flatten()
                .unwrap_or_default();
            serde_json::to_string(&val).unwrap_or("\"\"".into())
        }
        "doctype_name" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let val = dom
                .with_node(NodeId::new(nid), |n| match &n.data {
                    NodeData::Doctype { name, .. } => Some(name.clone()),
                    _ => None,
                })
                .flatten()
                .unwrap_or_default();
            serde_json::to_string(&val).unwrap_or("\"\"".into())
        }
        "doctype_public_id" | "doctype_system_id" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let val = dom
                .with_node(NodeId::new(nid), |n| match &n.data {
                    NodeData::Doctype { public_id, system_id, .. } => Some(if cmd == "doctype_system_id" { system_id } else { public_id }.clone()),
                    _ => None,
                })
                .flatten()
                .unwrap_or_default();
            serde_json::to_string(&val).unwrap_or("\"\"".into())
        }
        "first_element_child" | "last_element_child" => {
            arg1.parse::<u32>().ok()
                .and_then(|nid| dom.element_child_from_edge(NodeId::new(nid), cmd == "last_element_child"))
                .map_or_else(|| "-1".into(), |id| id.index().to_string())
        }
        "element_children" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let ids: Vec<i32> = dom
                .children(NodeId::new(nid))
                .iter()
                .filter(|&&id| dom.get_node(id).map(|n| n.is_element()).unwrap_or(false))
                .map(|id| id.index() as i32)
                .collect();
            serde_json::to_string(&ids).unwrap_or("[]".into())
        }
        "has_child_nodes" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            dom.with_node(NodeId::new(nid), |n| n.first_child.is_some())
                .unwrap_or(false)
                .to_string()
        }
        "contains" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            let other = arg2.parse::<u32>().unwrap_or(0);
            dom.is_descendant(NodeId::new(nid), NodeId::new(other)).to_string()
        }
        // arg1 is an inclusive ancestor of arg2 through ordinary parents.
        "is_inclusive_ancestor" => {
            let (Ok(ancestor), Ok(node)) = (arg1.parse::<u32>(), arg2.parse::<u32>()) else {
                return "false".into();
            };
            dom.is_inclusive_ancestor(NodeId::new(ancestor), NodeId::new(node))
                .to_string()
        }
        // "previous,next" sibling ids of arg1, -1 for none: one crossing for
        // the pair a mutation record captures.
        "sibling_nids" => {
            let Ok(nid) = arg1.parse::<u32>() else {
                return "-1,-1".into();
            };
            let (prev, next) = dom
                .with_node(NodeId::new(nid), |node| (node.prev_sibling, node.next_sibling))
                .unwrap_or((None, None));
            let id = |value: Option<NodeId>| value.map_or(-1, |id| id.index() as i64);
            format!("{},{}", id(prev), id(next))
        }
        // arg1 is a host-including inclusive ancestor of arg2. Walks up from
        // arg2 instead of enumerating arg1's descendants.
        "is_host_including_inclusive_ancestor" => {
            let (Ok(ancestor), Ok(node)) = (arg1.parse::<u32>(), arg2.parse::<u32>()) else {
                return "false".into();
            };
            dom.is_host_including_inclusive_ancestor(NodeId::new(ancestor), NodeId::new(node))
                .to_string()
        }
        // Connectivity is maintained incrementally by DomTree. Exposing the
        // cached bit avoids an ancestor op crossing for every level when JS
        // builds a deep detached subtree.
        "is_connected" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            dom.is_connected(NodeId::new(nid)).to_string()
        }
        // Index of a node among its parent's children. Walks prev siblings in
        // Rust, avoiding the per-step JS->op round trips a Range comparison
        // would otherwise make.
        "node_index" => {
            let nid = arg1.parse::<u32>().unwrap_or(0);
            node_child_index(dom, NodeId::new(nid)).to_string()
        }
        // Document (preorder) tree order of two nodes: -1 if a precedes b, 1 if
        // a follows b, 0 if equal. Used by the Range boundary-point algorithms.
        "compare_order" => {
            let a = NodeId::new(arg1.parse::<u32>().unwrap_or(0));
            let b = NodeId::new(arg2.parse::<u32>().unwrap_or(0));
            compare_node_order(dom, a, b).to_string()
        }
        // Root (topmost ancestor) of a node, in one op rather than an O(depth)
        // walk of parentNode ops from JS.
        "node_root" => {
            let node = NodeId::new(arg1.parse::<u32>().unwrap_or(u32::MAX));
            let root = if arg2 == "composed" { dom.shadow_including_root(node) } else { dom.tree_scope_root(node) };
            root.map_or_else(|| "-1".into(), |id| id.index().to_string())
        }
        _ => "null".into(),
    }
}

/// Index of `n` among its parent's children (0-based).
fn node_child_index(dom: &DomTree, n: NodeId) -> usize {
    let mut i = 0usize;
    let mut cur = dom.with_node(n, |x| x.prev_sibling).flatten();
    while let Some(p) = cur {
        i += 1;
        cur = dom.with_node(p, |x| x.prev_sibling).flatten();
    }
    i
}

/// Ancestor chain of `n` from the root down to `n` (root first).
fn node_ancestors_root_first(dom: &DomTree, n: NodeId) -> Vec<NodeId> {
    let mut v = vec![n];
    let mut cur = n;
    while let Some(p) = dom.with_node(cur, |x| x.parent).flatten() {
        v.push(p);
        cur = p;
    }
    v.reverse();
    v
}

/// Preorder (document) order comparison of two nodes: -1 before, 1 after, 0 same.
fn compare_node_order(dom: &DomTree, a: NodeId, b: NodeId) -> i32 {
    if a == b {
        return 0;
    }
    let aa = node_ancestors_root_first(dom, a);
    let bb = node_ancestors_root_first(dom, b);
    // Different roots: order is undefined per spec; keep it stable by node id.
    if aa[0] != bb[0] {
        return if a.index() < b.index() { -1 } else { 1 };
    }
    let mut i = 0usize;
    while i < aa.len() && i < bb.len() && aa[i] == bb[i] {
        i += 1;
    }
    if i >= aa.len() {
        return -1; // a is an ancestor of b -> a precedes
    }
    if i >= bb.len() {
        return 1; // b is an ancestor of a -> a follows
    }
    if node_child_index(dom, aa[i]) < node_child_index(dom, bb[i]) {
        -1
    } else {
        1
    }
}

#[op2(fast)]
fn op_runtime_events_enabled(state: &OpState) -> bool {
    state
        .borrow::<SharedState>()
        .borrow()
        .runtime_events_enabled
}

pub(crate) fn record_uncaught_exception(
    state: &mut ObscuraState,
    error: &deno_core::error::JsError,
    fallback_url: &str,
) {
    if !state.runtime_events_enabled {
        return;
    }
    state.runtime_exception_counter = state.runtime_exception_counter.saturating_add(1);
    let first = error.frames.first();
    let url = first
        .and_then(|frame| frame.file_name.clone())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| fallback_url.to_string());
    let line_number = first.and_then(|frame| frame.line_number).unwrap_or(1).saturating_sub(1);
    let column_number = first.and_then(|frame| frame.column_number).unwrap_or(1).saturating_sub(1);
    let stack_trace = error.frames.iter().map(|frame| {
        serde_json::json!({
            "functionName": frame.function_name.as_deref().unwrap_or(""),
            "scriptId": "",
            "url": frame.file_name.as_deref().unwrap_or(fallback_url),
            "lineNumber": frame.line_number.unwrap_or(1).saturating_sub(1),
            "columnNumber": frame.column_number.unwrap_or(1).saturating_sub(1),
        })
    }).collect();
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64() * 1_000.0;
    if state.pending_runtime_events.len() >= 1_024 {
        state.pending_runtime_events.pop_front();
    }
    state.pending_runtime_events.push_back(RuntimeEvent::Exception(RuntimeExceptionEvent {
        exception_id: state.runtime_exception_counter,
        name: error.name.clone().unwrap_or_else(|| "Error".to_string()),
        description: error.stack.clone().unwrap_or_else(|| error.exception_message.clone()),
        url,
        line_number,
        column_number,
        stack_trace,
        timestamp,
    }));
}

#[op2(nofast)]
fn op_report_browser_exception<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    state: &OpState,
    error: v8::Local<'s, v8::Value>,
    frame_id: u32,
) {
    let Some(owner) = posted_task_owner(state, frame_id) else { return; };
    let Ok(page) = owner.try_borrow() else { return; };
    if !page.runtime_events_enabled { return; }
    let url = page.url.clone();
    drop(page);
    let error = deno_core::error::JsError::from_v8_exception(scope, error);
    if let Ok(mut page) = owner.try_borrow_mut() {
        record_uncaught_exception(&mut page, &error, &url);
    };
}

#[op2(fast)]
fn op_console_msg(
    state: &OpState,
    #[string] level: &str,
    #[string] msg: &str,
    #[string] args_json: &str,
) {
    match level {
        "warn" | "warning" => tracing::warn!(target: "obscura::console", "{}", msg),
        "error" => tracing::error!(target: "obscura::console", "{}", msg),
        _ => tracing::info!(target: "obscura::console", "{}", msg),
    }

    let page = state.borrow::<SharedState>().clone();
    let mut page = page.borrow_mut();
    if page.console_messages_enabled {
        if page.pending_console_messages.len() >= 1_024 {
            page.pending_console_messages.pop_front();
        }
        page.pending_console_messages
            .push_back(format!("[{level}] {msg}"));
    }
    if !page.runtime_events_enabled {
        return;
    }
    let Ok(args) = serde_json::from_str::<Vec<serde_json::Value>>(args_json) else {
        return;
    };
    if page.pending_runtime_events.len() >= 1_024 {
        page.pending_runtime_events.pop_front();
    }
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1_000.0;
    page.pending_runtime_events
        .push_back(RuntimeEvent::Console(RuntimeConsoleEvent {
            kind: level.to_string(),
            args,
            timestamp,
        }));
}

// Fallback cache for runtimes that have no owning ObscuraHttpClient, such as
// a standalone module loader. Browser pages use their context-scoped client
// below so sequential V8 runtimes never share an async network pool (#453).
#[cfg(feature = "browser")]
static FETCH_CLIENT_CACHE: std::sync::OnceLock<
    std::sync::RwLock<std::collections::HashMap<String, reqwest::Client>>,
> = std::sync::OnceLock::new();

/// Shared HTTP client cache for any code in obscura-js that needs a
/// reqwest::Client (op_fetch_url for JS-side fetch/XHR, the ES module
/// loader for dynamic imports). Keyed by proxy URL ("" = direct).
/// One client per distinct proxy, reused for every request, so the
/// connection pool actually warms up.
#[cfg(feature = "browser")]
pub fn cached_request_client(proxy_url: Option<&str>) -> Result<reqwest::Client, String> {
    let key = proxy_url.unwrap_or("").to_string();
    let cache =
        FETCH_CLIENT_CACHE.get_or_init(|| std::sync::RwLock::new(std::collections::HashMap::new()));
    if let Ok(read) = cache.read() {
        if let Some(client) = read.get(&key) {
            return Ok(client.clone());
        }
    }
    let client = build_request_client(proxy_url)?;
    if let Ok(mut write) = cache.write() {
        write.entry(key).or_insert_with(|| client.clone());
    }
    Ok(client)
}

#[cfg(feature = "browser")]
fn build_request_client(proxy_url: Option<&str>) -> Result<reqwest::Client, String> {
    // Redirects are followed manually below so each hop can be re-validated
    // against the same SSRF policy as the initial URL (GHSA-8v6v-g4rh-jmcm).
    // With reqwest's default auto-follow, an attacker-controlled origin can
    // 302 to http://127.0.0.1 and read the internal-service body.
    // Per-request timeout so a scripted fetch()/XHR, or a CORS preflight OPTIONS
    // (issue #251), to a server that accepts the connection but never responds
    // cannot hang forever. Without it op_fetch_url never returns, the fetch
    // promise never settles, and the JS XHR is stuck at readyState 1 with no
    // completion event (which stranded Angular HttpClient). On timeout reqwest's
    // send().await errors, which op_fetch_url propagates and the fetch shim turns
    // into an XHR `error`/`loadend`. 30s matches the other clients in the
    // workspace; OBSCURA_FETCH_TIMEOUT_MS overrides it for tighter cloud limits.
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(fetch_timeout())
        // SSRF guard: also reject hostnames that resolve to a private/loopback IP.
        .dns_resolver(std::sync::Arc::new(obscura_net::SsrfGuardResolver::new(
            false,
        )))
        // Be explicit about pool size: default is unbounded which is fine,
        // but pool_idle_timeout default (90s) is short for SPA-heavy
        // workloads where the same origin is hit dozens of times across
        // a navigation. Keep connections warm longer.
        .pool_idle_timeout(std::time::Duration::from_secs(300))
        .tcp_keepalive(std::time::Duration::from_secs(60));
    if let Some(proxy) = proxy_url {
        let p = obscura_net::reqwest_proxy(proxy).map_err(|e| e.to_string())?;
        builder = builder.proxy(p);
    }
    builder
        .build()
        .map_err(|e| format!("failed to build reqwest::Client: {}", e))
}

#[cfg(feature = "browser")]
fn fetch_timeout() -> std::time::Duration {
    let timeout_ms = std::env::var("OBSCURA_FETCH_TIMEOUT_MS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(30_000);
    std::time::Duration::from_millis(timeout_ms)
}

/// Cap on the number of redirect hops op_fetch_url will follow.
///
/// The Fetch standard fixes the number at 20. HTTP-redirect fetch returns
/// a network error as soon as a request's redirect count *reaches* 20,
/// and only increments it afterwards. So the twentieth hop must still
/// succeed and the twenty-first must fail:
/// https://fetch.spec.whatwg.org/#http-redirect-fetch
///
/// The reqwest default of 10 does not apply here. The redirects are
/// followed by hand in this file, one hop per loop iteration, so that
/// each hop can be checked against the SSRF rules again.
#[cfg(feature = "browser")]
const FETCH_REDIRECT_LIMIT: usize = 20;

#[cfg(feature = "browser")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FetchCredentials {
    Omit,
    SameOrigin,
    Include,
}

#[cfg(feature = "browser")]
impl FetchCredentials {
    fn parse(value: &str) -> Self {
        match value {
            "omit" => Self::Omit,
            "include" => Self::Include,
            _ => Self::SameOrigin,
        }
    }

    fn allows(self, page_origin: &str, request_url: &str) -> bool {
        match self {
            Self::Omit => false,
            Self::Include => true,
            Self::SameOrigin => request_origin(request_url)
                .map(|origin| origin == page_origin)
                .unwrap_or(false),
        }
    }
}

#[cfg(feature = "browser")]
fn request_origin(request_url: &str) -> Option<String> {
    url::Url::parse(request_url)
        .ok()
        .map(|url| url.origin().ascii_serialization())
}

/// Fetch "append a request `Origin` header": cross-origin requests and any
/// request whose method is neither GET nor HEAD carry the requester's origin.
#[cfg(feature = "browser")]
fn sends_origin_header(method: &str, cross_origin: bool) -> bool {
    cross_origin || !matches!(method, "GET" | "HEAD")
}

/// Strip headers that must not survive a redirect. On a redirect that changes
/// origin, credential headers (`Authorization`, `Proxy-Authorization`, an
/// explicit `Cookie`) are removed so they are not forwarded to a different
/// origin — matching browsers and the Fetch spec (a cross-origin redirect must
/// not leak the caller's credentials). When a 301/302/303 downgrades the method
/// to GET, the request-body headers are removed since the body is dropped.
#[cfg(feature = "browser")]
fn sanitize_redirect_headers(
    headers: &mut HashMap<String, String>,
    crosses_origin: bool,
    downgraded_to_get: bool,
) {
    if crosses_origin {
        headers.retain(|name, _| {
            !matches!(
                name.to_ascii_lowercase().as_str(),
                "authorization" | "proxy-authorization" | "cookie"
            )
        });
    }
    if downgraded_to_get {
        headers.retain(|name, _| {
            !matches!(
                name.to_ascii_lowercase().as_str(),
                "content-type"
                    | "content-length"
                    | "content-encoding"
                    | "content-language"
                    | "content-location"
            )
        });
    }
}

#[cfg(feature = "browser")]
fn cors_response_allows(
    credentials: FetchCredentials,
    page_origin: &str,
    allowed_origin: &str,
    allow_credentials: &str,
) -> bool {
    if credentials == FetchCredentials::Include {
        allowed_origin == page_origin && allow_credentials == "true"
    } else {
        allowed_origin == "*" || allowed_origin == page_origin
    }
}

#[cfg(feature = "browser")]
fn is_cors_safelisted_method(method: &reqwest::Method) -> bool {
    matches!(method.as_str(), "GET" | "HEAD" | "POST")
}

#[cfg(feature = "browser")]
fn is_cors_unsafe_request_header_byte(byte: u8) -> bool {
    (byte < 0x20 && byte != b'\t')
        || matches!(
            byte,
            b'"' | b'('
                | b')'
                | b':'
                | b'<'
                | b'>'
                | b'?'
                | b'@'
                | b'['
                | b'\\'
                | b']'
                | b'{'
                | b'}'
                | 0x7f
        )
}

#[cfg(feature = "browser")]
fn is_http_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

#[cfg(feature = "browser")]
fn is_cors_safelisted_content_type(value: &str) -> bool {
    if value.bytes().any(is_cors_unsafe_request_header_byte) {
        return false;
    }

    // A MIME type must have a valid type/subtype before its parameters. This
    // is deliberately narrower than merely splitting at ';': malformed values
    // must not turn an application/json request into a simple request.
    let essence = value
        .split_once(';')
        .map_or(value, |(essence, _)| essence)
        .trim_matches([' ', '\t']);
    let Some((type_, subtype)) = essence.split_once('/') else {
        return false;
    };
    if type_.is_empty()
        || subtype.is_empty()
        || !type_.bytes().all(is_http_token_byte)
        || !subtype.bytes().all(is_http_token_byte)
    {
        return false;
    }

    essence.eq_ignore_ascii_case("application/x-www-form-urlencoded")
        || essence.eq_ignore_ascii_case("multipart/form-data")
        || essence.eq_ignore_ascii_case("text/plain")
}

#[cfg(feature = "browser")]
fn decimal_is_at_most(left: &str, right: &str) -> bool {
    let left = left.trim_start_matches('0');
    let right = right.trim_start_matches('0');
    left.len() < right.len() || (left.len() == right.len() && left <= right)
}

#[cfg(feature = "browser")]
fn is_cors_safelisted_range(value: &str) -> bool {
    let Some(range) = value.strip_prefix("bytes=") else {
        return false;
    };
    let Some((start, end)) = range.split_once('-') else {
        return false;
    };
    if start.is_empty()
        || !start.bytes().all(|byte| byte.is_ascii_digit())
        || !end.bytes().all(|byte| byte.is_ascii_digit())
    {
        return false;
    }
    end.is_empty() || decimal_is_at_most(start, end)
}

#[cfg(feature = "browser")]
fn is_cors_safelisted_request_header(name: &str, value: &str) -> bool {
    if value.len() > 128 {
        return false;
    }
    if name.eq_ignore_ascii_case("accept") {
        return !value.bytes().any(is_cors_unsafe_request_header_byte);
    }
    if name.eq_ignore_ascii_case("accept-language") || name.eq_ignore_ascii_case("content-language")
    {
        return value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b' ' | b'*' | b',' | b'-' | b'.' | b';' | b'=')
        });
    }
    if name.eq_ignore_ascii_case("content-type") {
        return is_cors_safelisted_content_type(value);
    }
    if name.eq_ignore_ascii_case("range") {
        return is_cors_safelisted_range(value);
    }
    false
}

/// Return the sorted, lowercase header names that must be authorized by a
/// CORS preflight. The aggregate safelist cap is observable only on unusual
/// requests and does not add work to same-origin requests.
#[cfg(feature = "browser")]
fn cors_unsafe_request_header_names(headers: &HashMap<String, String>) -> Vec<String> {
    let mut unsafe_names = Vec::new();
    let mut safelist_value_size = 0usize;

    for (name, value) in headers {
        if is_cors_safelisted_request_header(name, value) {
            safelist_value_size = safelist_value_size.saturating_add(value.len());
        } else {
            unsafe_names.push(name.to_ascii_lowercase());
        }
    }
    if safelist_value_size > 1024 {
        unsafe_names.extend(
            headers
                .iter()
                .filter(|(name, value)| is_cors_safelisted_request_header(name, value))
                .map(|(name, _)| name.to_ascii_lowercase()),
        );
    }
    unsafe_names.sort_unstable();
    unsafe_names.dedup();
    unsafe_names
}

#[cfg(feature = "browser")]
fn parse_cors_header_list<'a>(
    headers: &'a reqwest::header::HeaderMap,
    name: &'static str,
) -> Option<Vec<&'a str>> {
    let mut items = Vec::new();
    for value in headers.get_all(name).iter() {
        let value = value.to_str().ok()?;
        for item in value.split(',') {
            let item = item.trim_matches([' ', '\t']);
            if item.is_empty() || !item.bytes().all(is_http_token_byte) {
                return None;
            }
            items.push(item);
        }
    }
    Some(items)
}

#[cfg(feature = "browser")]
fn preflight_allows_method(method: &reqwest::Method, allowed: &[&str], credentialed: bool) -> bool {
    is_cors_safelisted_method(method)
        || allowed
            .iter()
            .any(|allowed| *allowed == method.as_str() || (*allowed == "*" && !credentialed))
}

#[cfg(feature = "browser")]
fn preflight_allows_header(name: &str, allowed: &[&str], credentialed: bool) -> bool {
    allowed
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(name))
        || (!name.eq_ignore_ascii_case("authorization") && !credentialed && allowed.contains(&"*"))
}

#[cfg(feature = "browser")]
fn visible_response_headers(
    headers: &HashMap<String, String>,
    cross_origin: bool,
    credentials: FetchCredentials,
) -> HashMap<String, String> {
    const SAFE: [&str; 7] = [
        "cache-control",
        "content-language",
        "content-length",
        "content-type",
        "expires",
        "last-modified",
        "pragma",
    ];

    let mut expose_all = false;
    let mut exposed = Vec::new();
    if cross_origin {
        if let Some(value) = headers.get("access-control-expose-headers") {
            for name in value
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
            {
                if name == "*" && credentials != FetchCredentials::Include {
                    expose_all = true;
                } else {
                    exposed.push(name);
                }
            }
        }
    }

    headers
        .iter()
        .filter(|(name, _)| {
            if name.eq_ignore_ascii_case("set-cookie") || name.eq_ignore_ascii_case("set-cookie2") {
                return false;
            }
            !cross_origin
                || expose_all
                || SAFE.iter().any(|safe| name.eq_ignore_ascii_case(safe))
                || exposed
                    .iter()
                    .any(|exposed| name.eq_ignore_ascii_case(exposed))
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// Match a CDP `Fetch.enable` / `Network.setBlockedURLs` URL pattern, where
/// `*` matches any run, `?` matches one character, and backslash escapes.
/// Shared with the CDP layer so reported pauses match live interception.
#[cfg(feature = "browser")]
pub fn url_matches_cdp_pattern(pattern: &str, url: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    let mut pattern = pattern.chars();
    let mut url = url.chars();
    let mut star = None;
    loop {
        let mut next_pattern = pattern.clone();
        match next_pattern.next() {
            Some('*') => {
                pattern = next_pattern;
                star = Some((pattern.clone(), url.clone()));
                continue;
            }
            None if url.as_str().is_empty() => return true,
            Some(token) => {
                let literal = if token == '\\' { next_pattern.next() } else { Some(token) };
                let mut next_url = url.clone();
                if let Some(character) = next_url.next() {
                    if token == '?' || literal == Some(character) {
                        pattern = next_pattern;
                        url = next_url;
                        continue;
                    }
                }
            }
            _ => {}
        }
        let Some((saved_pattern, saved_url)) = &mut star else {
            return false;
        };
        if saved_url.next().is_none() {
            return false;
        }
        pattern = saved_pattern.clone();
        url = saved_url.clone();
    }
}

/// Whether a scripted request is paused for the interception consumer. Like
/// Chrome, only requests matching a `Fetch.enable` URL pattern pause.
#[cfg(feature = "browser")]
pub(crate) fn should_intercept_url(enabled: bool, patterns: &[String], url: &str) -> bool {
    enabled && (patterns.is_empty() || patterns.iter().any(|pattern| url_matches_cdp_pattern(pattern, url)))
}

/// Build the JS-facing result for an intercepted request a CDP client chose to
/// fulfill (`Fetch.fulfillRequest`). Mirrors the normal fetch result contract:
/// `body` is a lossy text view and `bodyBase64` carries the exact bytes, which
/// the bootstrap fetch layer prefers (`_base64ToUint8Array`) so a binary
/// fulfilled body is delivered intact rather than `from_utf8_lossy`-corrupted.
/// See #912.
#[cfg(feature = "browser")]
fn intercept_fulfill_response(
    status: u16,
    headers: HashMap<String, String>,
    body: &str,
    body_base64: &str,
    url: &str,
    page_origin: &str,
    mode: &str,
    credentials: FetchCredentials,
    internal_load: bool,
) -> serde_json::Value {
    let cross_origin = request_origin(url).is_some_and(|origin| origin != page_origin);
    let opaque = !internal_load && mode == "no-cors" && cross_origin;
    let visible_headers = if opaque {
        HashMap::new()
    } else {
        visible_response_headers(&headers, cross_origin, credentials)
    };
    serde_json::json!({
        "status": if opaque { 0 } else { status },
        "body": if opaque { "" } else { body },
        "bodyBase64": if opaque { "" } else { body_base64 },
        "url": url,
        "headers": visible_headers,
        "opaque": opaque,
        "cors": mode == "cors" && cross_origin,
    })
}

#[cfg(feature = "browser")]
enum FetchHopResponse {
    Raw(reqwest::Response),
    Intercepted(obscura_net::interceptor::ResponseInterception),
}

#[cfg(feature = "browser")]
impl FetchHopResponse {
    fn status(&self) -> u16 {
        match self { Self::Raw(response) => response.status().as_u16(), Self::Intercepted(response) => response.status }
    }
    fn header(&self, name: &str) -> Option<&str> {
        match self {
            Self::Raw(response) => response.headers().get(name)?.to_str().ok(),
            Self::Intercepted(response) => response.headers.get(name).map(String::as_str),
        }
    }
}

#[cfg(feature = "browser")]
fn intercept_fulfill_result(
    state: &Rc<RefCell<OpState>>,
    network_guard: &mut FetchNetworkGuard,
    request_id: &str,
    url: &str,
    method: &str,
    resource_type_name: &str,
    origin: &str,
    mode: &str,
    credentials: FetchCredentials,
    internal_load: bool,
    status: u16,
    headers: HashMap<String, String>,
    body: String,
    body_base64: String,
) -> String {
    network_guard.event = None;
    // Keep fulfilled responses visible to CDP just like transport
    // responses, including exact binary bodies and bounded retention.
    let encoded = !body_base64.is_empty();
    let body_size = if encoded { body_base64.trim_end_matches('=').len() * 3 / 4 } else { body.len() };
    record_js_network_completion(&**state, JsNetworkEvent {
        request_id: request_id.to_string(), intercepted: true,
        error_text: None,
        url: url.to_string(), method: method.to_string(), status,
        request_headers: HashMap::new(),
        resource_type: resource_type_name.to_string(),
        response_headers: headers.clone(), body_size,
        timestamp: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default().as_secs_f64(),
    }, |_| CachedNetworkResponseBody::Encoded(StoredNetworkResponseBody {
        body: if encoded { body_base64.clone() } else { body.clone() }, base64_encoded: encoded,
    }));
    let mut response = intercept_fulfill_response(
        status,
        headers,
        &body,
        &body_base64,
        url,
        origin,
        mode,
        credentials,
        internal_load,
    );
    response["requestId"] = serde_json::json!(request_id);
    response.to_string()
}

#[cfg(feature = "browser")]
struct RedirectHopOverrides {
    url: Option<String>,
    method: Option<String>,
    headers: Option<HashMap<String, String>>,
    body: Option<Vec<u8>>,
    intercepted: bool,
}

#[cfg(feature = "browser")]
impl RedirectHopOverrides {
    fn none(intercepted: bool) -> Self {
        Self { url: None, method: None, headers: None, body: None, intercepted }
    }
}

#[cfg(feature = "browser")]
enum RedirectHopOutcome {
    Proceed(RedirectHopOverrides),
    Respond(String),
}

#[cfg(feature = "browser")]
fn sanitize_intercepted_redirect_headers(
    source: &url::Url,
    overrides: &RedirectHopOverrides,
    headers: &mut HashMap<String, String>,
) {
    // A URL-only rewrite must not carry inherited credentials to a new origin.
    if overrides.headers.is_none() {
        if let Some(url) = overrides.url.as_deref().and_then(|url| url::Url::parse(url).ok()) {
            sanitize_redirect_headers(headers, source.origin() != url.origin(), false);
        }
    }
}

#[cfg(feature = "browser")]
async fn intercept_redirect_hop(
    state: &Rc<RefCell<OpState>>,
    intercept_tx: Option<&tokio::sync::mpsc::UnboundedSender<InterceptedRequest>>,
    intercept_enabled: bool,
    intercept_patterns: &[String],
    cdp_patterns: Option<&[CdpRequestPattern]>,
    page_id: &str,
    request_id: &str,
    next_url: &url::Url,
    current_method: &str,
    current_headers: &HashMap<String, String>,
    resource_type_name: &str,
    origin: &str,
    mode: &str,
    credentials: FetchCredentials,
    internal_load: bool,
    allow_private_network: bool,
    network_guard: &mut FetchNetworkGuard,
) -> RedirectHopOutcome {
    let Some(tx) = intercept_tx else {
        return RedirectHopOutcome::Proceed(RedirectHopOverrides::none(false));
    };
    let cdp_type = if resource_type_name == "Fetch" { "XHR" } else { resource_type_name };
    if !should_intercept_url(intercept_enabled, intercept_patterns, next_url.as_str())
        || !matches_cdp_request_patterns(cdp_patterns, next_url.as_str(), cdp_type)
    {
        return RedirectHopOutcome::Proceed(RedirectHopOverrides::none(false));
    }
    let (resolve_tx, resolve_rx) = tokio::sync::oneshot::channel();
    let intercepted = InterceptedRequest {
        request_id: request_id.to_string(),
        network_id: None,
        page_id: page_id.to_string(),
        url: next_url.to_string(),
        method: current_method.to_string(),
        headers: current_headers.clone(),
        resource_type: resource_type_name.to_string(),
        auth_challenge: None,
        response: None,
        resolver: resolve_tx,
    };
    if tx.send(intercepted).is_err() {
        return RedirectHopOutcome::Proceed(RedirectHopOverrides::none(false));
    }
    if let Some(event) = network_guard.event.as_mut() {
        event.intercepted = true;
    }
    match resolve_rx.await {
        Ok(InterceptResolution::Fulfill { status, headers, body, body_base64 }) => {
            let response = intercept_fulfill_result(
                state,
                network_guard,
                request_id,
                next_url.as_str(),
                current_method,
                resource_type_name,
                origin,
                mode,
                credentials,
                internal_load,
                status,
                headers,
                body,
                body_base64,
            );
            RedirectHopOutcome::Respond(response)
        }
        Ok(InterceptResolution::Fail { reason }) => {
            // The live CDP interception consumer already reports this
            // explicit failure. Do not emit a second terminal event.
            network_guard.event = None;
            let body = serde_json::json!({
                "status": 0,
                "body": "",
                "url": next_url.as_str(),
                "headers": {},
                "blocked": true,
                "interceptFailed": true,
                "error": reason,
            })
            .to_string();
            RedirectHopOutcome::Respond(body)
        }
        Ok(InterceptResolution::Continue { url, method, headers, body }) => {
            let url = if let Some(new_url) = url {
                let parsed = match url::Url::parse(&new_url) {
                    Ok(parsed) => parsed,
                    Err(err) => {
                        let body = serde_json::json!({
                            "status": 0,
                            "body": "",
                            "url": new_url,
                            "blocked": true,
                            "error": format!("Intercept rewrite to unparsable URL blocked: {}", err),
                        })
                        .to_string();
                        return RedirectHopOutcome::Respond(body);
                    }
                };
                if let Err(reason) = validate_fetch_url(&parsed, allow_private_network) {
                    let body = serde_json::json!({
                        "status": 0,
                        "body": "",
                        "url": new_url,
                        "headers": {},
                        "blocked": true,
                        "error": format!("Intercept rewrite to forbidden URL blocked: {}", reason),
                    })
                    .to_string();
                    return RedirectHopOutcome::Respond(body);
                }
                Some(new_url)
            } else {
                None
            };
            RedirectHopOutcome::Proceed(RedirectHopOverrides {
                url,
                method,
                headers,
                body,
                intercepted: true,
            })
        }
        Ok(InterceptResolution::ContinueResponse { .. } | InterceptResolution::FulfillResponse { .. }) | Err(_) =>
            RedirectHopOutcome::Proceed(RedirectHopOverrides::none(true)),
    }
}

#[cfg(feature = "browser")]
#[op2]
#[string]
async fn op_fetch_url(
    state: Rc<RefCell<OpState>>,
    #[string] url: String,
    #[string] method: String,
    #[string] headers_json: String,
    #[buffer] body: JsBuffer,
    #[string] origin: String,
    #[string] mode: String,
    #[string] credentials: String,
    #[serde] options: FetchOptions,
) -> Result<String, deno_error::JsErrorBox> {
    // Keep the existing op arity rather than exceeding deno_core's
    // async-op code-generation limit with another positional argument.
    let (destination, cancel_rid) = match options {
        FetchOptions::Destination(destination) => (destination, None),
        FetchOptions::Cancelable { cancel_rid, destination } => (destination, Some(cancel_rid)),
    };
    let cancel = cancel_rid.map(|rid| state.borrow().resource_table.get::<FetchCancelResource>(rid)
        .map(|resource| resource.0.clone())
        .map_err(|error| deno_error::JsErrorBox::generic(error.to_string()))).transpose()?;
    let future = fetch_url_inner(state, url, method, headers_json, body, origin, mode, credentials,
        destination, cancel.clone());
    match cancel {
        Some(cancel) => future.or_cancel(cancel).await
            .map_err(|_| deno_error::JsErrorBox::generic("Fetch was cancelled"))?,
        None => future.await,
    }
}

#[cfg(feature = "browser")]
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum FetchOptions {
    Destination(String),
    Cancelable { cancel_rid: u32, destination: String },
}

#[cfg(all(feature = "browser", feature = "render"))]
pub(crate) struct VideoDocument(pub url::Url);

#[cfg(feature = "browser")]
/// The document URL a script subresource's `Referer` and `Sec-Fetch-Site`
/// come from. An initial about:blank/srcdoc document keeps its creator's base,
/// which is the referrer source a browser uses for it too; a document that is
/// neither http nor https yields nothing, so no script header is derived from
/// it.
fn script_document_url(url: &str, about_base_url: Option<&str>) -> Option<url::Url> {
    let document = url::Url::parse(url).ok()?;
    if matches!(document.scheme(), "http" | "https") {
        Some(document)
    } else if document.scheme() == "about" && matches!(document.path(), "blank" | "srcdoc") {
        about_base_url
            .and_then(|base| url::Url::parse(base).ok())
            .filter(|document| matches!(document.scheme(), "http" | "https"))
    } else {
        None
    }
}

#[cfg(feature = "browser")]
/// `Sec-Fetch-Site` keeps the least trusted site relationship seen across a
/// script request's redirect chain.
fn script_fetch_site(
    document: &url::Url,
    target: &url::Url,
    prior_site: &'static str,
) -> &'static str {
    if prior_site == "cross-site" || !same_site(document, target) {
        "cross-site"
    } else if prior_site == "same-site" || document.origin() != target.origin() {
        "same-site"
    } else {
        "same-origin"
    }
}

#[cfg(feature = "browser")]
/// `Referer` for a script subresource under the browser's default
/// `strict-origin-when-cross-origin` policy: the document URL for a same-origin
/// request, only the document origin for a cross-origin one, and nothing when
/// the policy withholds it (a non-HTTP document, or an https document
/// requesting an http script). Mirrors the rule obscura-net already applies to
/// the subresources the page scheduler fetches.
fn script_referer(document: &url::Url, target: &url::Url, prior_site: &'static str) -> Option<String> {
    if !matches!(document.scheme(), "http" | "https")
        || !matches!(target.scheme(), "http" | "https")
        || (document.scheme() == "https" && target.scheme() == "http")
    {
        return None;
    }
    if prior_site == "same-origin" && document.origin() == target.origin() {
        let mut value = document.clone();
        let _ = value.set_username("");
        let _ = value.set_password(None);
        value.set_fragment(None);
        Some(value.to_string())
    } else {
        Some(format!("{}/", document.origin().ascii_serialization()))
    }
}

#[cfg(feature = "browser")]
/// The request headers a browser sends for a script subresource:
/// several CDNs answer HTTP 403 to a script request that carries no `Accept`,
/// no `Referer` and no `Sec-Fetch-*` metadata. The `User-Agent` is not here:
/// the caller already sends the one the main navigation uses.
fn script_subresource_headers(
    document: &url::Url,
    target: &url::Url,
    prior_site: &'static str,
) -> Vec<(&'static str, String)> {
    let mut headers = vec![
        ("Accept", "*/*".to_string()),
        ("Sec-Fetch-Dest", "script".to_string()),
        ("Sec-Fetch-Mode", "no-cors".to_string()),
        (
            "Sec-Fetch-Site",
            script_fetch_site(document, target, prior_site).to_string(),
        ),
    ];
    if let Some(referer) = script_referer(document, target, prior_site) {
        headers.push(("Referer", referer));
    }
    headers
}

#[cfg(feature = "browser")]
async fn fetch_url_inner(
    state: Rc<RefCell<OpState>>, url: String, method: String, headers_json: String,
    body: JsBuffer, origin: String, mode: String, credentials: String,
    destination: String, cancel: Option<Rc<CancelHandle>>,
) -> Result<String, deno_error::JsErrorBox> {
    let (resource_type, resource_type_name) = match destination.as_str() {
        "Script" => (ResourceType::Script, "Script"),
        "Stylesheet" => (ResourceType::Stylesheet, "Stylesheet"),
        "Document" => (ResourceType::Document, "Document"),
        "XHR" => (ResourceType::Xhr, "XHR"),
        _ => (ResourceType::Fetch, "Fetch"),
    };
    let internal_load = matches!(resource_type,
        ResourceType::Script | ResourceType::Stylesheet | ResourceType::Document);
    let body = body.to_vec();
    tracing::debug!(
        "op_fetch_url called: {} {} (intercept check pending)",
        method,
        url
    );

    let (cookie_jar, in_flight, page_in_flight, _frame_fetch, intercept_tx, raw_intercept_tx, intercept_enabled,
        intercept_url_patterns, cdp_request_patterns, page_id, request_id, proxy_url, callbacks, http_client,
        network_reporting_enabled, extra_http_headers, reported_stealth_ua, auth_handler, network_offline, network_cache_disabled, response_context,
        document_url) = {
        let state_borrow = state.borrow();
        let gs = state_borrow.borrow::<SharedState>().clone();
        let mut gs = gs.borrow_mut();
        for pattern in &gs.blocked_urls {
            if pattern == "*" || url.contains(pattern) || glob_match(pattern, &url) {
                return Ok(serde_json::json!({
                    "status": 0,
                    "body": "",
                    "url": url,
                    "headers": {},
                    "blocked": true,
                })
                .to_string());
            }
        }
        // Record the resource the page pulled in via fetch()/XHR so `--dump
        // assets` can list it (issue #301). URL is already absolute here, since
        // reqwest needs an absolute URL to send the request.
        push_capped(&mut gs.fetched_urls, url.clone(), MAX_FETCHED_URLS);
        let jar = gs.cookie_jar.clone();
        let in_flight = gs.http_client.as_ref().map(|c| c.in_flight.clone());
        // #139: thread the configured proxy through to the per-request
        // reqwest::Client. Without this, op_fetch_url silently bypasses
        // BrowserContext.proxy_url for every JS fetch() / XHR call.
        let proxy_url = gs
            .http_client
            .as_ref()
            .and_then(|c| c.proxy_url().map(|s| s.to_string()));
        tracing::debug!(
            "op_fetch_url: intercept_enabled={}, has_tx={}",
            gs.intercept_enabled,
            gs.intercept_tx.is_some()
        );
        // Allocate once, before interception. CDP must use this identity for
        // the request start, completion and retained response body.
        // The CDP resolver map spans pages and navigations on a connection.
        static NEXT_REQUEST_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let request_id = format!("fetch-{}", NEXT_REQUEST_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let auth_handler = if gs.handle_auth_requests {
            gs.intercept_tx.clone().map(|tx| BasicAuthHandler { tx, page_id: gs.intercept_page_id.clone(),
                request_id: request_id.clone(), resource_type: resource_type_name.to_string() })
        } else { None };
        let response_context = gs.cdp_response_patterns.as_ref().and_then(|patterns| gs.intercept_tx.as_ref()
            .map(|tx| (tx.clone(), gs.intercept_page_id.clone(), patterns.clone())));
        let fetch_type = if resource_type_name == "Fetch" { "XHR" } else { resource_type_name };
        let raw_intercept_tx = gs.intercept_tx.clone();
        let intercept_enabled = gs.intercept_enabled;
        let intercept_url_patterns = gs.intercept_url_patterns.clone();
        let cdp_request_patterns = gs.cdp_request_patterns.clone();
        let itx = if should_intercept_url(intercept_enabled, &intercept_url_patterns, &url)
            && matches_cdp_request_patterns(cdp_request_patterns.as_deref().map(Vec::as_slice), &url, fetch_type) {
            raw_intercept_tx.clone()
        } else {
            None
        };
        #[cfg(feature = "stealth")]
        let reported_stealth_ua = if gs.network_reporting_enabled {
            gs.stealth_client.as_ref().map(|client| client.user_agent())
        } else { None };
        #[cfg(not(feature = "stealth"))]
        let reported_stealth_ua: Option<String> = None;
        let document_url = (resource_type == ResourceType::Script)
            .then(|| script_document_url(&gs.url, gs.about_base_url.as_deref())).flatten();
        (
            jar,
            in_flight,
            Arc::clone(&gs.page_in_flight),
            matches!(resource_type, ResourceType::Document).then(|| {
                gs.frame_fetches.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                PageInFlightGuard(gs.frame_fetches.clone())
            }),
            itx,
            raw_intercept_tx,
            intercept_enabled,
            intercept_url_patterns,
            cdp_request_patterns,
            gs.intercept_page_id.clone(),
            request_id,
            proxy_url,
            gs.callbacks.clone(),
            gs.http_client.clone(),
            gs.network_reporting_enabled,
            if gs.extra_http_headers.is_empty() { None } else { Some(gs.extra_http_headers.clone()) },
            reported_stealth_ua,
            auth_handler,
            gs.network_offline.load(std::sync::atomic::Ordering::Relaxed),
            gs.network_cache_disabled.load(std::sync::atomic::Ordering::Relaxed),
            response_context,
            document_url,
        )
    };
    // The private-network opt-in is a BrowserContext policy, not only a
    // process-wide environment setting.  Navigation already honours the
    // context's configured HTTP client; scripted fetch/XHR must use the same
    // policy for its initial URL and every URL it can reach below.
    let allow_private_network = http_client
        .as_ref()
        .is_some_and(|client| client.allow_private_network);
    // Same rule as the rewrite below: a URL the gate cannot parse is one it
    // cannot check, so it never reaches the transport.
    let gate_error = match url::Url::parse(&url) {
        #[cfg(feature = "render")]
        Ok(target) if target.scheme() == "file" && network_offline
            && matches!(destination.as_str(), "XHR" | "Fetch")
            && method == "GET" && intercept_tx.is_none() => {
            let document = state.borrow().try_borrow::<VideoDocument>().map(|doc| doc.0.clone());
            if let (Some(document), Some(client)) = (document, &http_client) {
                let mut request = ResourceRequest::subresource(resource_type, &document);
                request.offline = true;
                request.max_response_bytes = request.max_response_bytes.min(fetch_max_body_bytes());
                if let Ok(response) = client.fetch_resource_request(&target, request, "GET", None, None, None).await {
                    let metadata = serde_json::json!({
                        "status": response.status, "headers": response.headers, "url": url,
                    });
                    return fetch_body_result(&state, metadata, Box::pin(async move { Ok(response.body) }),
                        false, cancel).await;
                }
            }
            Some("Local request blocked".to_string())
        }
        Ok(parsed_url) => validate_fetch_url(&parsed_url, allow_private_network).err(),
        Err(err) => Some(format!("Unparsable URL blocked: {}", err)),
    };
    if let Some(e) = gate_error {
        return Ok(serde_json::json!({
            "status": 0,
            "body": "",
            "url": url,
            "headers": {},
            "blocked": true,
            "error": e,
        })
        .to_string());
    }
    page_in_flight.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let _page_in_flight = PageInFlightGuard(page_in_flight);
    let mut network_guard = FetchNetworkGuard {
        state: Rc::downgrade(state.borrow().borrow::<SharedState>()),
        event: Some(JsNetworkEvent {
            request_id: request_id.clone(), intercepted: false,
            url: url.clone(), method: method.clone(), status: 0,
            request_headers: HashMap::new(),
            resource_type: resource_type_name.to_string(),
            response_headers: HashMap::new(), body_size: 0, timestamp: 0.0, error_text: None,
        }),
        cancel: cancel.clone(),
    };
    let credentials = FetchCredentials::parse(&credentials);

    // Slots the interception channel can override via Continue so a consumer
    // can rewrite url/method/headers/body before the request goes out.
    let mut override_url: Option<String> = None;
    let mut override_method: Option<String> = None;
    let mut override_headers: Option<HashMap<String, String>> = None;
    let mut override_body: Option<Vec<u8>> = None;

    if let Some(tx) = intercept_tx {
        let custom_headers: HashMap<String, String> =
            serde_json::from_str(&headers_json).unwrap_or_default();
        let (resolve_tx, resolve_rx) = tokio::sync::oneshot::channel();
        let intercepted = InterceptedRequest {
            request_id: request_id.clone(),
            page_id: page_id.clone(),
            url: url.clone(),
            method: method.clone(),
            headers: custom_headers.clone(),
            resource_type: resource_type_name.to_string(),
            network_id: None, auth_challenge: None, response: None,
            resolver: resolve_tx,
        };
        if tx.send(intercepted).is_ok() {
            network_guard.event.as_mut().unwrap().intercepted = true;
            match resolve_rx.await {
                Ok(InterceptResolution::Fulfill {
                    status,
                    headers: h,
                    body: b,
                    body_base64: bb,
                }) => {
                    let response = intercept_fulfill_result(
                        &state,
                        &mut network_guard,
                        &request_id,
                        &url,
                        &method,
                        resource_type_name,
                        &origin,
                        &mode,
                        credentials,
                        internal_load,
                        status,
                        h,
                        b,
                        bb,
                    );
                    return Ok(response);
                }
                Ok(InterceptResolution::Fail { reason }) => {
                    // The live CDP interception consumer already reports this
                    // explicit failure. Do not emit a second terminal event.
                    network_guard.event = None;
                    return Ok(serde_json::json!({
                        "status": 0,
                        "body": "",
                        "url": url,
                        "headers": {},
                        "blocked": true,
                        "interceptFailed": true,
                        "error": reason,
                    })
                    .to_string());
                }
                Ok(InterceptResolution::Continue {
                    url,
                    method,
                    headers,
                    body,
                }) => {
                    override_url = url;
                    override_method = method;
                    override_headers = headers;
                    override_body = body;
                    tracing::debug!(
                        "Interception: continue (overrides url={} method={} headers={} body={})",
                        override_url.is_some(),
                        override_method.is_some(),
                        override_headers.is_some(),
                        override_body.is_some()
                    );
                }
                Ok(InterceptResolution::ContinueResponse { .. } | InterceptResolution::FulfillResponse { .. }) => {
                    return Err(deno_error::JsErrorBox::generic("invalid request-stage interception resolution"));
                }
                Err(_) => {}
            }
        }
    }

    // Apply interception overrides (shadow the params for the rest of the op).
    // A Continue rewrite of the URL must pass the same SSRF / private-network
    // gate as the original request (checked above) and as redirects (checked
    // below). Without this re-validation a rewrite to an internal address would
    // bypass validate_fetch_url entirely.
    let url = if let Some(new_url) = override_url {
        // A rewrite the gate cannot parse is a rewrite the gate cannot check:
        // refuse it here rather than hand the raw string to the transport.
        let parsed = match url::Url::parse(&new_url) {
            Ok(parsed) => parsed,
            Err(err) => {
                return Ok(serde_json::json!({
                    "status": 0,
                    "body": "",
                    "url": new_url,
                    "blocked": true,
                    "error": format!("Intercept rewrite to unparsable URL blocked: {}", err),
                })
                .to_string());
            }
        };
        if let Err(reason) = validate_fetch_url(&parsed, allow_private_network) {
            return Ok(serde_json::json!({
                "status": 0,
                "body": "",
                "url": new_url,
                "blocked": true,
                "error": format!("Intercept rewrite to forbidden URL blocked: {}", reason),
            })
            .to_string());
        }
        new_url
    } else {
        url
    };
    let method = override_method.unwrap_or(method);
    let body = override_body.unwrap_or(body);

    if network_offline && url::Url::parse(&url).is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https")) {
        network_guard.fail_with("net::ERR_INTERNET_DISCONNECTED");
        return Err(deno_error::JsErrorBox::type_error("Failed to fetch"));
    }

    let client = match &http_client {
        Some(client) => client
            .request_client()
            .await
            .map_err(|e| deno_error::JsErrorBox::generic(e.to_string()))?,
        None => {
            cached_request_client(proxy_url.as_deref()).map_err(deno_error::JsErrorBox::generic)?
        }
    };

    let identity = obscura_net::identity::identity();
    let (user_agent, accept_language, client_hints) = match &http_client {
        Some(client) => (
            client.user_agent.read().await.clone(),
            client.accept_language.read().await.clone(),
            client.client_hints.read().await.clone(),
        ),
        None => (identity.user_agent.clone(), identity.accept_language(),
            Some(obscura_net::identity::ClientHints::engine())),
    };

    let initial_request_origin = request_origin(&url).unwrap_or_default();
    let page_origin = if origin.is_empty() {
        initial_request_origin.clone()
    } else {
        origin.clone()
    };
    let is_cross_origin = !page_origin.is_empty() && initial_request_origin != page_origin;

    let req_method: reqwest::Method = method.parse().unwrap_or(reqwest::Method::GET);

    let replace_extra_headers = override_headers.is_some();
    let mut custom_headers: std::collections::HashMap<String, String> =
        override_headers.unwrap_or_else(|| serde_json::from_str(&headers_json).unwrap_or_default());
    if network_cache_disabled {
        custom_headers.retain(|name, _| !name.eq_ignore_ascii_case("cache-control") && !name.eq_ignore_ascii_case("pragma"));
        custom_headers.insert("cache-control".into(), "no-cache".into());
        custom_headers.insert("pragma".into(), "no-cache".into());
    }
    let response_hook = response_context.map(|(tx, page_id, patterns)| CdpResponseHook {
        tx, page_id, request_id: request_id.clone(), resource_type: resource_type_name.to_string(),
        request_headers: custom_headers.clone(), patterns,
        request_was_paused: network_guard.event.as_ref().is_some_and(|event| event.intercepted),
        handle_auth: false,
        fired: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        max_body_bytes: fetch_max_body_bytes(),
        sequence: Arc::new(std::sync::atomic::AtomicU32::new(0)),
    });
    if network_reporting_enabled {
        if let Some(event) = &mut network_guard.event {
            event.request_headers = extra_http_headers.iter().filter(|_| !replace_extra_headers)
                .flat_map(|headers| headers.iter()).chain(custom_headers.iter())
                .filter(|(name, _)| !matches!(name.to_ascii_lowercase().as_str(),
                "cookie" | "origin" | "host" | "content-length" | "connection" | "accept-encoding"))
                .filter(|(name, value)| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()
                    || b"!#$%&'*+-.^_`|~".contains(&b))
                    && value.bytes().all(|b| b == b'\t' || (0x20..0x7f).contains(&b)))
                .map(|(name, value)| (name.to_ascii_lowercase(), value.clone())).collect();
            event.request_headers.entry("user-agent".into()).or_insert_with(||
                reported_stealth_ua.unwrap_or_else(|| user_agent.clone()));
        }
    }

    // Passive request observation (non-blocking). Fires for every request that
    // reaches the network (Fulfill/Fail from the interception channel short-
    // circuit earlier). on_request/on_response previously fired only for
    // navigation; this wires them for JS fetch()/XHR too.
    if let Some(ref cbs) = callbacks {
        if cbs.has_request_callbacks().await {
            if let Ok(parsed) = url::Url::parse(&url) {
                let info = RequestInfo {
                    url: parsed,
                    method: method.clone(),
                    headers: custom_headers.clone(),
                    resource_type,
                };
                cbs.fire_request(&info).await;
            }
        }
    }

    let unsafe_header_names = if is_cross_origin && mode == "cors" {
        cors_unsafe_request_header_names(&custom_headers)
    } else {
        Vec::new()
    };
    let needs_preflight = is_cross_origin
        && mode == "cors"
        && (!is_cors_safelisted_method(&req_method) || !unsafe_header_names.is_empty());

    if needs_preflight {
        #[cfg(feature = "stealth")]
        let user_agent = {
            let stealth = {
                let st = state.borrow();
                let gs = st.borrow::<SharedState>().borrow();
                gs.stealth_client.clone()
            };
            match stealth {
                Some(stealth) => stealth.effective_user_agent().await,
                None => user_agent.clone(),
            }
        };
        let mut preflight_request = client
            .request(reqwest::Method::OPTIONS, &url)
            .timeout(fetch_timeout())
            .header("Origin", &page_origin)
            .header("User-Agent", &user_agent)
            .header("Access-Control-Request-Method", method.as_str());
        if !unsafe_header_names.is_empty() {
            preflight_request = preflight_request.header(
                "Access-Control-Request-Headers",
                unsafe_header_names.join(","),
            );
        }
        let preflight = preflight_request.send().await.map_err(|e| {
                deno_error::JsErrorBox::generic(format!("CORS preflight failed: {}", e))
            })?;

        // Fetch spec: the preflight response's status must be an ok status
        // before its CORS headers are consulted (#973).
        if !preflight.status().is_success() {
            return Err(deno_error::JsErrorBox::generic(format!(
                "CORS preflight returned HTTP {}",
                preflight.status()
            )));
        }

        let allowed_origin = preflight
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");

        let allow_credentials = preflight
            .headers()
            .get("access-control-allow-credentials")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if !cors_response_allows(credentials, &page_origin, allowed_origin, allow_credentials) {
            return Err(deno_error::JsErrorBox::generic(format!(
                "CORS preflight: Origin '{}' not allowed by Access-Control-Allow-Origin '{}'",
                page_origin, allowed_origin
            )));
        }

        let allowed_methods =
            parse_cors_header_list(preflight.headers(), "access-control-allow-methods")
        .ok_or_else(|| {
            deno_error::JsErrorBox::generic(
                "CORS preflight returned an invalid Access-Control-Allow-Methods value",
            )
        })?;
        let allowed_headers =
            parse_cors_header_list(preflight.headers(), "access-control-allow-headers")
        .ok_or_else(|| {
            deno_error::JsErrorBox::generic(
                "CORS preflight returned an invalid Access-Control-Allow-Headers value",
            )
        })?;
        let credentialed = credentials == FetchCredentials::Include;
        if !preflight_allows_method(&req_method, &allowed_methods, credentialed) {
            return Err(deno_error::JsErrorBox::generic(format!(
                "CORS preflight did not allow method '{}'",
                req_method
            )));
        }
        if let Some(name) = unsafe_header_names
            .iter()
            .find(|name| !preflight_allows_header(name, &allowed_headers, credentialed))
        {
            return Err(deno_error::JsErrorBox::generic(format!(
                "CORS preflight did not allow request header '{}'",
                name
            )));
        }
    }

    // Stealth mode: route scripted requests through wreq after the CORS
    // preflight. stealth_fetch_all applies the credentials decision to each
    // redirect hop without losing the Chrome TLS/client-hint transport.
    #[cfg(feature = "stealth")]
    {
        let stealth = {
            let st = state.borrow();
            let gs = st.borrow::<SharedState>().clone();
            let client = gs.borrow().stealth_client.clone();
            client
        };
        if let Some(stealth) = stealth {
            return stealth_fetch_all(
                state.clone(),
                _page_in_flight,
                stealth,
                url.clone(),
                req_method.as_str().to_string(),
                custom_headers.clone(),
                body.clone(),
                page_origin.clone(),
                mode.clone(),
                credentials,
                callbacks.clone(),
                allow_private_network,
                internal_load,
                cancel,
                network_guard,
                resource_type,
                replace_extra_headers,
                auth_handler,
                response_hook,
                raw_intercept_tx,
                intercept_enabled,
                intercept_url_patterns,
                cdp_request_patterns,
                page_id,
                request_id,
                resource_type_name,
                document_url.clone(),
            )
            .await;
        }
    }

    // Follow redirects manually so the SSRF policy applies to every hop.
    // reqwest's auto-follow would bypass validate_fetch_url on the redirect
    // target and let an attacker-allowed origin 302 to http://127.0.0.1
    // (GHSA-8v6v-g4rh-jmcm).
    let mut current_url = url.clone();
    let mut current_method = req_method;
    let mut current_body = body;
    // A mutable copy applied per hop: credential headers are dropped when a
    // redirect crosses origin, and body headers when the method downgrades.
    let mut current_headers = match extra_http_headers.filter(|_| !replace_extra_headers) {
        Some(mut extra) => {
            for (name, value) in &custom_headers {
                extra.retain(|existing, _| !existing.eq_ignore_ascii_case(name));
                extra.insert(name.clone(), value.clone());
            }
            extra
        }
        None => custom_headers.clone(),
    };
    let mut redirects_followed: usize = 0;
    let mut redirected_from = Vec::new();
    let mut crossed_origin = is_cross_origin;
    let mut attempted_auth = false;
    let cookie_initiator = url::Url::parse(&page_origin).ok();
    let mut script_redirect_site = "same-origin";
    let response = loop {
        let mut req = client
            .request(current_method.clone(), &current_url)
            .timeout(fetch_timeout());

        let current_is_cross_origin = request_origin(&current_url)
            .map(|request_origin| request_origin != page_origin)
            .unwrap_or(false);
        crossed_origin |= current_is_cross_origin;
        if sends_origin_header(current_method.as_str(), current_is_cross_origin) {
            req = req.header("Origin", &page_origin);
        }

        // A script destination is fetched with the headers a browser sends for
        // a script subresource (issue #40). Every other destination keeps
        // sending exactly what it sent before, and a header the caller set
        // explicitly always wins.
        if resource_type == ResourceType::Script {
            if let (Some(document), Ok(target)) =
                (document_url.as_ref(), url::Url::parse(&current_url))
            {
                for (name, value) in
                    script_subresource_headers(document, &target, script_redirect_site)
                {
                    if !current_headers
                        .keys()
                        .any(|key| key.eq_ignore_ascii_case(name))
                    {
                        req = req.header(name, value);
                    }
                }
            }
        }

        let credentials_allowed = credentials.allows(&page_origin, &current_url);
        if credentials_allowed {
            if let Some(ref jar) = cookie_jar {
                if let Ok(parsed_url) = url::Url::parse(&current_url) {
                    let context = if cookie_initiator
                        .as_ref()
                        .is_some_and(|source| same_site(source, &parsed_url))
                    {
                        SameSiteContext::SameSite
                    } else {
                        SameSiteContext::CrossSite
                    };
                    let cookie_header = jar.get_cookie_header_in_context(&parsed_url, context);
                    if !cookie_header.is_empty() {
                        req = req.header("Cookie", &cookie_header);
                    }
                }
            }
        }

        // Keep the context identity unless a request explicitly overrides it.
        let supplied = |name: &str| current_headers.keys().any(|k| k.eq_ignore_ascii_case(name));
        if !supplied("user-agent") {
            req = req.header("User-Agent", &user_agent);
        }
        let trustworthy = url::Url::parse(&current_url).is_ok_and(|url| obscura_net::identity::is_potentially_trustworthy(&url));
        for (name, value) in client_hints.iter().filter(|_| trustworthy).flat_map(|hints| hints.headers()) {
            if !supplied(name) {
                req = req.header(name, value);
            }
        }
        if !supplied("accept-language") && !accept_language.is_empty() {
            req = req.header("Accept-Language", &accept_language);
        }

        for (k, v) in &current_headers {
            req = req.header(k.as_str(), v.as_str());
        }

        if !current_body.is_empty() {
            req = req.body(current_body.clone());
        }

        let resp = {
            let _in_flight = in_flight.as_ref().map(|counter| {
                counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                PageInFlightGuard(counter.clone())
            });
            req.send().await.map_err(|error| deno_error::JsErrorBox::generic(error.to_string()))?
        };

        if credentials_allowed {
            if let Some(ref jar) = cookie_jar {
                if let Ok(parsed_url) = url::Url::parse(&current_url) {
                    for val in resp.headers().get_all(reqwest::header::SET_COOKIE) {
                        if let Ok(s) = val.to_str() {
                            jar.set_cookie(s, &parsed_url);
                        }
                    }
                }
            }
        }

        let response_paused = response_hook.as_ref().is_some_and(|hook|
            matches_cdp_request_patterns(Some(&hook.patterns), &current_url, if resource_type_name == "Fetch" { "XHR" } else { resource_type_name }));
        if resp.status().as_u16() == 401 && credentials_allowed && !attempted_auth && !response_paused {
            if let (Some(handler), Some(challenge)) = (&auth_handler,
                resp.headers().get(reqwest::header::WWW_AUTHENTICATE).and_then(|v| v.to_str().ok())) {
                attempted_auth = true;
                if let Some(authorization) = handler.credentials(&current_url, current_method.as_str(), &current_headers, challenge).await {
                    current_headers.retain(|name, _| !name.eq_ignore_ascii_case("authorization"));
                    current_headers.insert("Authorization".into(), authorization);
                    continue;
                }
            }
        }
        let resp = if let Some(hook) = &response_hook {
            use obscura_net::interceptor::ResponseInterceptor as _;
            let status = resp.status().as_u16();
            let mut headers = HashMap::new();
            for (name, value) in resp.headers().iter() {
                obscura_net::client::merge_response_header(&mut headers, name.to_string(), value.to_str().unwrap_or("").to_string());
            }
            let body = Box::pin(async move { read_body_capped(resp, fetch_max_body_bytes()).await.map_err(|error| error.to_string()) });
            let current = url::Url::parse(&current_url).map_err(|error| deno_error::JsErrorBox::generic(error.to_string()))?;
            let original_cookies = headers.get("set-cookie").cloned();
            let response = match hook.intercept_response(&current, current_method.as_str(), status, headers, body).await {
                Ok(response) => response,
                Err(_) => {
                    if hook.fired.load(std::sync::atomic::Ordering::Relaxed) { network_guard.event = None; }
                    return Err(deno_error::JsErrorBox::type_error("Failed to fetch"));
                }
            };
            if credentials_allowed {
                if let Some(jar) = &cookie_jar {
                    obscura_net::interceptor::apply_overridden_response_cookies(
                        jar, &current, original_cookies.as_deref(), &response.headers);
                }
            }
            if hook.fired.load(std::sync::atomic::Ordering::Relaxed) {
                if let Some(event) = &mut network_guard.event { event.intercepted = true; }
            }
            FetchHopResponse::Intercepted(response)
        } else { FetchHopResponse::Raw(resp) };
        if !(300..400).contains(&resp.status()) {
            break resp;
        }

        // Fetch spec: the CORS check applies to every response in cors mode,
        // not only the final one. A cross-origin redirect response must be
        // authorized before it is followed (#973).
        if mode == "cors" && current_is_cross_origin {
            let allowed = resp.header("access-control-allow-origin").unwrap_or("");
            let allow_credentials = resp.header("access-control-allow-credentials").unwrap_or("");
            if !cors_response_allows(credentials, &page_origin, allowed, allow_credentials) {
                return Ok(serde_json::json!({
                    "status": 0, "body": "", "url": current_url, "headers": {},
                    "corsBlocked": true,
                    "corsError": format!(
                        "CORS error: cross-origin redirect from '{}' not allowed by Access-Control-Allow-Origin '{}'",
                        current_url, allowed
                    ),
                })
                .to_string());
            }
        }

        let location_header = resp.header("location").map(str::to_string);
        let Some(location) = location_header else {
            // 3xx without a Location header is not actually a redirect.
            break resp;
        };

        let base = match url::Url::parse(&current_url) {
            Ok(b) => b,
            Err(_) => break resp,
        };
        let next_url = match base.join(&location) {
            Ok(u) => u,
            Err(_) => break resp,
        };

        // Re-validate every redirect target against the SSRF policy.
        if let Err(reason) = validate_fetch_url(&next_url, allow_private_network) {
            return Ok(serde_json::json!({
                "status": 0,
                "body": "",
                "url": next_url.to_string(),
                "headers": {},
                "blocked": true,
                "error": format!("Redirect to forbidden URL blocked: {}", reason),
            })
            .to_string());
        }

        redirects_followed += 1;
        if redirects_followed > FETCH_REDIRECT_LIMIT {
            return Ok(serde_json::json!({
                "status": 0,
                "body": "",
                "url": next_url.to_string(),
                "headers": {},
                "blocked": true,
                "error": format!("Too many redirects (>{})", FETCH_REDIRECT_LIMIT),
            })
            .to_string());
        }

        // Browser semantics: 301/302/303 downgrade to GET with no body.
        // 307/308 preserve method and body.
        let status_code = resp.status();
        let downgraded_to_get = status_code == 301 || status_code == 302 || status_code == 303;
        if downgraded_to_get {
            current_method = reqwest::Method::GET;
            current_body.clear();
        }

        // Do not forward the caller's credentials to a different origin, and
        // drop the body headers once the body is gone (#967).
        let crosses_origin = base.origin() != next_url.origin();
        sanitize_redirect_headers(&mut current_headers, crosses_origin, downgraded_to_get);

        let hop = intercept_redirect_hop(
            &state,
            raw_intercept_tx.as_ref(),
            intercept_enabled,
            &intercept_url_patterns,
            cdp_request_patterns.as_deref().map(Vec::as_slice),
            &page_id,
            &request_id,
            &next_url,
            current_method.as_str(),
            &current_headers,
            resource_type_name,
            &origin,
            &mode,
            credentials,
            internal_load,
            allow_private_network,
            &mut network_guard,
        )
        .await;
        let overrides = match hop {
            RedirectHopOutcome::Respond(body) => return Ok(body),
            RedirectHopOutcome::Proceed(overrides) => overrides,
        };
        if overrides.intercepted {
            if let Some(event) = &mut network_guard.event { event.intercepted = true; }
        }
        sanitize_intercepted_redirect_headers(&base, &overrides, &mut current_headers);
        current_url = overrides.url.unwrap_or_else(|| next_url.to_string());
        if let Some(method) = overrides.method {
            current_method = method.parse().unwrap_or(reqwest::Method::GET);
        }
        if let Some(headers) = overrides.headers {
            current_headers = headers;
        }
        if let Some(body) = overrides.body {
            current_body = body;
        }
        if let Some(document) = document_url.as_ref() {
            script_redirect_site = script_fetch_site(document, &base, script_redirect_site);
        }
        redirected_from.push(base);
        attempted_auth = false;
    };

    let redirected = redirects_followed > 0;
    let (status, resp_headers, response, response_body) = match response {
        FetchHopResponse::Raw(response) => {
            let status = response.status().as_u16();
            let mut headers = HashMap::new();
            for (name, value) in response.headers().iter() {
                obscura_net::client::merge_response_header(&mut headers, name.to_string(), value.to_str().unwrap_or("").to_string());
            }
            (status, headers, Some(response), None)
        }
        FetchHopResponse::Intercepted(response) => (response.status, response.headers, None, Some(response.body)),
    };

    let final_is_cross_origin = request_origin(&current_url)
        .map(|request_origin| request_origin != page_origin)
        .unwrap_or(false);
    if final_is_cross_origin && mode == "cors" {
        let allowed = resp_headers
            .get("access-control-allow-origin")
            .map(|s| s.as_str())
            .unwrap_or("");

        let allow_credentials = resp_headers
            .get("access-control-allow-credentials")
            .map(|s| s.as_str())
            .unwrap_or("");
        if !cors_response_allows(credentials, &page_origin, allowed, allow_credentials) {
            return Ok(serde_json::json!({
                "status": 0,
                "body": "",
                "url": url,
                "headers": {},
                "corsBlocked": true,
                "corsError": if credentials == FetchCredentials::Include {
                    format!(
                        "CORS error: credentialed request requires Access-Control-Allow-Origin '{}' and Access-Control-Allow-Credentials 'true'",
                        page_origin
                    )
                } else {
                    format!("CORS error: Origin '{}' not in Access-Control-Allow-Origin '{}'", page_origin, allowed)
                },
            })
            .to_string());
        }
    }

    let opaque = !internal_load && mode == "no-cors" && crossed_origin;
    let script_headers = if opaque {
        HashMap::new()
    } else {
        visible_response_headers(&resp_headers, final_is_cross_origin, credentials)
    };

    let metadata = serde_json::json!({
        "status": if opaque { 0 } else { status },
        "requestId": request_id,
        "url": current_url,
        "redirected": redirected,
        "opaque": opaque,
        "cors": mode == "cors" && crossed_origin,
        "headers": script_headers,
    });
    // A resource must not form an ownership cycle with its OpState table.
    let body_state = Rc::downgrade(&state);
    let body = Box::pin(async move {
        let _page_in_flight = _page_in_flight;
        let mut network_guard = network_guard;
        let resp_bytes = if let Some(body) = response_body {
            body.await.map_err(deno_error::JsErrorBox::generic)?
        } else {
            read_body_capped(response.ok_or_else(|| deno_error::JsErrorBox::generic("response unavailable"))?, fetch_max_body_bytes()).await?
        };
        if let Some(ref cbs) = callbacks {
            if cbs.has_response_callbacks().await {
                let resp = fetch_response(
                    current_url.as_str(), status, resp_headers.clone(),
                    resp_bytes.to_vec(), redirected_from,
                );
                let info = RequestInfo {
                    url: resp.url.clone(), method: current_method.as_str().to_string(),
                    headers: resp_headers.clone(), resource_type,
                };
                cbs.fire_response(&info, &resp).await;
            }
        }
        if let Some(state) = body_state.upgrade() {
            if let Some(mut event) = network_guard.event.take() {
                event.url = current_url; event.method = current_method.as_str().to_string(); event.status = status;
                event.response_headers = resp_headers; event.body_size = resp_bytes.len();
                event.timestamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default().as_secs_f64();
                record_js_network_completion_bytes(&state, event, &resp_bytes);
            }
        }
        network_guard.event = None;
        tracing::debug!("op_fetch_url completed: {} {} ({} bytes)", method, url, resp_bytes.len());
        Ok(resp_bytes)
    });
    fetch_body_result(&state, metadata, body, internal_load, cancel).await
}

/// Assemble a `Response` for the on_response interception callbacks from the
/// parts op_fetch_url already holds. Navigation gets a Response straight from
/// the http client, but the JS fetch path builds the pieces itself.
#[cfg(feature = "browser")]
fn fetch_response(
    url: &str,
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
    redirected_from: Vec<url::Url>,
) -> Response {
    Response {
        url: url::Url::parse(url).unwrap_or_else(|_| url::Url::parse("http://0.0.0.0/").unwrap()),
        status,
        headers,
        body,
        redirected_from,
    }
}

/// Stealth-mode scripted fetch()/XHR: mirrors op_fetch_url's redirect, SSRF,
/// and CORS semantics but sends every hop through the wreq stealth client so
/// the request carries the Chrome TLS fingerprint and client hints. Cookie
/// handling lives inside StealthHttpClient::send_single, which shares the
/// context jar. Request identity and destination survive transport selection.
#[cfg(feature = "browser")]
#[cfg(feature = "stealth")]
async fn stealth_fetch_all(
    state: Rc<RefCell<OpState>>,
    page_in_flight: PageInFlightGuard,
    stealth: Arc<StealthHttpClient>,
    url: String,
    method: String,
    custom_headers: HashMap<String, String>,
    body: Vec<u8>,
    page_origin: String,
    mode: String,
    credentials: FetchCredentials,
    callbacks: Option<Arc<CallbackRegistry>>,
    allow_private_network: bool,
    internal_load: bool,
    cancel: Option<Rc<CancelHandle>>,
    mut network_guard: FetchNetworkGuard,
    resource_type: ResourceType,
    mut replace_extra_headers: bool,
    auth_handler: Option<BasicAuthHandler>,
    response_hook: Option<CdpResponseHook>,
    intercept_tx: Option<tokio::sync::mpsc::UnboundedSender<InterceptedRequest>>,
    intercept_enabled: bool,
    intercept_url_patterns: Vec<String>,
    cdp_request_patterns: Option<Arc<Vec<CdpRequestPattern>>>,
    page_id: String,
    request_id: String,
    resource_type_name: &str,
    document_url: Option<url::Url>,
) -> Result<String, deno_error::JsErrorBox> {
    let mut current_url = url.clone();
    let mut current_method = method;
    let mut current_body = body;
    // Applied per hop; credential headers are dropped on a cross-origin
    // redirect and body headers on a GET downgrade (#967).
    let mut current_headers = custom_headers.clone();
    let mut redirects_followed: usize = 0;
    let mut redirected_from = Vec::new();
    let mut crossed_origin = request_origin(&current_url)
        .map(|request_origin| request_origin != page_origin)
        .unwrap_or(false);
    let mut attempted_auth = false;
    let cookie_initiator = url::Url::parse(&page_origin).ok();
    let mut script_redirect_site = "same-origin";

    let response = loop {
        let parsed_current = match url::Url::parse(&current_url) {
            Ok(u) => u,
            Err(_) => {
                return Ok(serde_json::json!({
                    "status": 0, "body": "", "url": current_url, "headers": {},
                })
                .to_string());
            }
        };

        let mut req_headers: HashMap<String, String> = HashMap::new();
        let current_is_cross_origin = parsed_current.origin().ascii_serialization() != page_origin;
        crossed_origin |= current_is_cross_origin;
        if sends_origin_header(&current_method, current_is_cross_origin) {
            req_headers.insert("origin".to_string(), page_origin.clone());
        }
        for (k, v) in &current_headers {
            req_headers.insert(k.to_lowercase(), v.clone());
        }
        // A script destination is fetched with the headers a browser sends for
        // a script subresource (issue #40); other destinations are untouched.
        if resource_type == ResourceType::Script {
            if let Some(document) = document_url.as_ref() {
                for (name, value) in
                    script_subresource_headers(document, &parsed_current, script_redirect_site)
                {
                    let key = name.to_ascii_lowercase();
                    if !req_headers.contains_key(&key) {
                        req_headers.insert(key, value);
                    }
                }
            }
        }

        let credentials_allowed = credentials.allows(&page_origin, &current_url);
        let cookie_context = credentials_allowed.then(|| {
            if cookie_initiator
                .as_ref()
                .is_some_and(|source| same_site(source, &parsed_current))
            {
                SameSiteContext::SameSite
            } else {
                SameSiteContext::CrossSite
            }
        });
        let r = stealth
            .send_single_headers_with_context_override(
                &current_method,
                &parsed_current,
                &req_headers,
                &current_body,
                cookie_context,
                credentials_allowed,
                fetch_max_body_bytes().min(64 * 1024 * 1024),
                replace_extra_headers,
            )
            .await
            .map_err(|e| deno_error::JsErrorBox::generic(e.to_string()))?;

        let response_paused = response_hook.as_ref().is_some_and(|hook|
            matches_cdp_request_patterns(Some(&hook.patterns), &current_url, if hook.resource_type == "Fetch" { "XHR" } else { &hook.resource_type }));
        if r.status == 401 && credentials_allowed && !attempted_auth && !response_paused {
            if let (Some(handler), Some(challenge)) = (&auth_handler, r.headers.get("www-authenticate")) {
                attempted_auth = true;
                if let Some(authorization) = handler.credentials(&current_url, &current_method, &current_headers, challenge).await {
                    current_headers.retain(|name, _| !name.eq_ignore_ascii_case("authorization"));
                    current_headers.insert("Authorization".into(), authorization);
                    continue;
                }
            }
        }
        let r = if let Some(hook) = &response_hook {
            use obscura_net::interceptor::ResponseInterceptor as _;
            let original_body = r.body;
            let body = Box::pin(async move { original_body.await.map_err(|error| error.to_string()) });
            let original_cookies = r.headers.get("set-cookie").cloned();
            let intercepted = match hook.intercept_response(&parsed_current, &current_method, r.status, r.headers, body).await {
                Ok(response) => response,
                Err(_) => {
                    if hook.fired.load(std::sync::atomic::Ordering::Relaxed) { network_guard.event = None; }
                    return Err(deno_error::JsErrorBox::type_error("Failed to fetch"));
                }
            };
            if credentials_allowed {
                obscura_net::interceptor::apply_overridden_response_cookies(
                    &stealth.cookie_jar, &parsed_current, original_cookies.as_deref(), &intercepted.headers);
            }
            if hook.fired.load(std::sync::atomic::Ordering::Relaxed) {
                if let Some(event) = &mut network_guard.event { event.intercepted = true; }
            }
            obscura_net::wreq_client::StealthResponseHeaders { status: intercepted.status, headers: intercepted.headers,
                body: Box::pin(async move { intercepted.body.await.map_err(obscura_net::ObscuraNetError::Network) }) }
        } else { r };
        if !(300..400).contains(&r.status) {
            break r;
        }
        // Cross-origin redirect responses must pass the CORS check too, before
        // the redirect is followed (#973).
        if mode == "cors" && current_is_cross_origin {
            let allowed = r
                .headers
                .get("access-control-allow-origin")
                .map(String::as_str)
                .unwrap_or("");
            let allow_credentials = r
                .headers
                .get("access-control-allow-credentials")
                .map(String::as_str)
                .unwrap_or("");
            if !cors_response_allows(credentials, &page_origin, allowed, allow_credentials) {
                return Ok(serde_json::json!({
                    "status": 0, "body": "", "url": current_url, "headers": {},
                    "corsBlocked": true,
                    "corsError": format!(
                        "CORS error: cross-origin redirect from '{}' not allowed by Access-Control-Allow-Origin '{}'",
                        current_url, allowed
                    ),
                })
                .to_string());
            }
        }
        let Some(location) = r.headers.get("location").cloned() else {
            break r;
        };
        let next_url = match parsed_current.join(&location) {
            Ok(u) => u,
            Err(_) => break r,
        };
        // Re-validate every redirect target against the SSRF policy, matching
        // op_fetch_url (GHSA-8v6v-g4rh-jmcm).
        if let Err(reason) = validate_fetch_url(&next_url, allow_private_network) {
            return Ok(serde_json::json!({
                "status": 0, "body": "", "url": next_url.to_string(), "headers": {},
                "blocked": true,
                "error": format!("Redirect to forbidden URL blocked: {}", reason),
            })
            .to_string());
        }
        redirects_followed += 1;
        if redirects_followed > FETCH_REDIRECT_LIMIT {
            return Ok(serde_json::json!({
                "status": 0, "body": "", "url": next_url.to_string(), "headers": {},
                "blocked": true,
                "error": format!("Too many redirects (>{})", FETCH_REDIRECT_LIMIT),
            })
            .to_string());
        }
        // Browser semantics: 301/302/303 downgrade to GET with no body.
        let downgraded_to_get = r.status == 301 || r.status == 302 || r.status == 303;
        if downgraded_to_get {
            current_method = "GET".to_string();
            current_body.clear();
        }
        // Do not forward credentials to a different origin (#967).
        let crosses_origin = parsed_current.origin() != next_url.origin();
        sanitize_redirect_headers(&mut current_headers, crosses_origin, downgraded_to_get);

        let hop = intercept_redirect_hop(
            &state,
            intercept_tx.as_ref(),
            intercept_enabled,
            &intercept_url_patterns,
            cdp_request_patterns.as_deref().map(Vec::as_slice),
            &page_id,
            &request_id,
            &next_url,
            &current_method,
            &current_headers,
            resource_type_name,
            &page_origin,
            &mode,
            credentials,
            internal_load,
            allow_private_network,
            &mut network_guard,
        )
        .await;
        let overrides = match hop {
            RedirectHopOutcome::Respond(body) => return Ok(body),
            RedirectHopOutcome::Proceed(overrides) => overrides,
        };
        sanitize_intercepted_redirect_headers(&parsed_current, &overrides, &mut current_headers);
        current_url = overrides.url.unwrap_or_else(|| next_url.to_string());
        if let Some(method) = overrides.method {
            current_method = method;
        }
        if let Some(headers) = overrides.headers {
            current_headers = headers;
            replace_extra_headers = true;
        }
        if let Some(body) = overrides.body {
            current_body = body;
        }
        if let Some(document) = document_url.as_ref() {
            script_redirect_site = script_fetch_site(document, &parsed_current, script_redirect_site);
        }
        redirected_from.push(parsed_current);
        attempted_auth = false;
    };

    let status = response.status;
    let resp_headers = response.headers.clone();
    let final_is_cross_origin = request_origin(&current_url)
        .map(|request_origin| request_origin != page_origin)
        .unwrap_or(false);
    if final_is_cross_origin && mode == "cors" {
        let allowed = resp_headers
            .get("access-control-allow-origin")
            .map(|s| s.as_str())
            .unwrap_or("");
        let allow_credentials = resp_headers
            .get("access-control-allow-credentials")
            .map(|s| s.as_str())
            .unwrap_or("");
        if !cors_response_allows(credentials, &page_origin, allowed, allow_credentials) {
            return Ok(serde_json::json!({
                "status": 0, "body": "", "url": url, "headers": {},
                "corsBlocked": true,
                "corsError": if credentials == FetchCredentials::Include {
                    format!(
                        "CORS error: credentialed request requires Access-Control-Allow-Origin '{}' and Access-Control-Allow-Credentials 'true'",
                        page_origin
                    )
                } else {
                    format!(
                        "CORS error: Origin '{}' not in Access-Control-Allow-Origin '{}'",
                        page_origin, allowed
                    )
                },
            })
            .to_string());
        }
    }

    let opaque = !internal_load && mode == "no-cors" && crossed_origin;
    let script_headers = if opaque {
        HashMap::new()
    } else {
        visible_response_headers(&resp_headers, final_is_cross_origin, credentials)
    };

    let metadata = serde_json::json!({
        "status": if opaque { 0 } else { status },
        "requestId": network_guard.event.as_ref().unwrap().request_id,
        "url": current_url,
        "redirected": redirects_followed > 0,
        "opaque": opaque,
        "cors": mode == "cors" && crossed_origin,
        "headers": script_headers,
    });
    let body_state = Rc::downgrade(&state);
    let body = Box::pin(async move {
        let _page_in_flight = page_in_flight;
        let mut network_guard = network_guard;
        let resp_bytes = response.body.await
            .map_err(|error| deno_error::JsErrorBox::generic(error.to_string()))?;
        if let Some(ref cbs) = callbacks {
            if cbs.has_response_callbacks().await {
                let resp = fetch_response(
                    current_url.as_str(), status, resp_headers.clone(),
                    resp_bytes.clone(), redirected_from,
                );
                let info = RequestInfo {
                    url: resp.url.clone(), method: current_method.clone(),
                    headers: resp_headers.clone(), resource_type,
                };
                cbs.fire_response(&info, &resp).await;
            }
        }
        if let Some(state) = body_state.upgrade() {
            let mut event = network_guard.event.take().unwrap();
            event.url = current_url;
            event.method = current_method;
            event.status = status;
            event.response_headers = resp_headers;
            event.body_size = resp_bytes.len();
            event.timestamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default().as_secs_f64();
            record_js_network_completion(&state, event, |event| CachedNetworkResponseBody::raw(
                &resp_bytes, event.response_headers.get("content-type").map(String::as_str),
            ));
        } else { network_guard.event = None; }
        Ok(resp_bytes)
    });
    fetch_body_result(&state, metadata, body, internal_load, cancel).await
}

pub(crate) fn glob_match(pattern: &str, url: &str) -> bool {
    if pattern == "*" {
        return true;
    }

    let mut remainder = url;
    let mut first = true;
    for part in pattern.split('*') {
        if part.is_empty() {
            continue;
        }

        let Some(index) = remainder.find(part) else {
            return false;
        };

        if first && !pattern.starts_with('*') && index != 0 {
            return false;
        }

        remainder = &remainder[index + part.len()..];
        first = false;
    }

    pattern.ends_with('*') || remainder.is_empty()
}

#[cfg(feature = "browser")]
#[cfg(test)]
mod tests {
    use super::{
        FetchCredentials, LOCAL_STORAGE_ORIGIN_COUNT_LIMIT, LOCAL_STORAGE_ORIGIN_LIMIT,
        LOCAL_STORAGE_TOTAL_LIMIT, ObscuraState, OriginStorage, PendingFrameMessage,
        cors_response_allows,
        cors_unsafe_request_header_names,
        glob_match, is_cors_safelisted_content_type, is_cors_safelisted_request_header,
        parse_cors_header_list, preflight_allows_header, preflight_allows_method,
        sanitize_redirect_headers, script_document_url, validate_fetch_url,
    };
    use crate::runtime::ObscuraJsRuntime;
    use obscura_dom::parse_html;

    #[test]
    fn rtc_certificate_fingerprint_matches_der_and_varies() {
        use base64::Engine as _;
        use sha2::Digest as _;
        let first: serde_json::Value = serde_json::from_str(&super::generate_rtc_certificate().unwrap()).unwrap();
        let second: serde_json::Value = serde_json::from_str(&super::generate_rtc_certificate().unwrap()).unwrap();
        let cert = super::BASE64.decode(first["certificate"].as_str().unwrap()).unwrap();
        let key = super::BASE64.decode(first["privateKey"].as_str().unwrap()).unwrap();
        let expected = sha2::Sha256::digest(&cert).iter().map(|b| format!("{:02X}", b)).collect::<Vec<_>>().join(":");
        assert_eq!(first["fingerprint"], expected);
        assert_eq!(cert.first(), Some(&0x30));
        assert_eq!(key.first(), Some(&0x30));
        assert_ne!(first["fingerprint"], second["fingerprint"]);
    }

    #[test]
    fn script_referrer_source_inherits_only_for_about_documents() {
        let base = Some("https://parent.example/path?private=1");
        assert_eq!(script_document_url("about:blank", base).unwrap().as_str(), base.unwrap());
        assert_eq!(script_document_url("about:srcdoc", base).unwrap().as_str(), base.unwrap());
        assert_eq!(script_document_url("data:text/html,child", base), None);
        assert_eq!(script_document_url("blob:https://parent.example/id", base), None);
    }

    #[test]
    fn dropping_undelivered_frame_message_releases_transfer_token() {
        let registry = std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashMap::new()));
        registry.borrow_mut().insert(7, super::PortTransferRecord {
            target_frame_id: 1,
            target_origin: "https://other.example".into(),
            source_origin: "https://sender.example".into(),
            values: Vec::new(),
        });
        let message = PendingFrameMessage {
            target_frame_id: 1,
            source_frame_id: 0,
            source_context_id: Some(0),
            origin: "https://sender.example".into(),
            target_origin: "https://other.example".into(),
            data_json: r#"{"v":"dropped"}"#.into(),
            port_transfer_id: 7,
            port_transfers: Some(registry.clone()),
        };
        drop(message);
        assert!(registry.borrow().is_empty());
    }

    // #678: Web Storage lives in Rust, keyed by origin, so these pin the
    // behaviour the realm-local object could not provide.
    #[test]
    fn origin_storage_snapshot_preserves_quota_and_profile_replacement_is_private() {
        use std::sync::Arc;
        let origin = "https://a.test";
        let original = OriginStorage::default();
        assert!(original.load(origin, vec![("k".into(), "x".repeat(LOCAL_STORAGE_ORIGIN_LIMIT - 1))]));
        let copy = original.isolated_snapshot();
        let shared = original.lock().origins[origin].clone();
        assert!(!copy.set(origin, "extra".into(), String::new()));
        assert!(Arc::ptr_eq(&shared, &copy.lock().origins[origin]));
        assert!(copy.changed_origins().is_empty());
        original.clear(origin);
        assert_eq!(copy.len(origin), 1);
        assert!(copy.load(origin, vec![("replacement".into(), "value".into())]));
        assert_eq!(original.len(origin), 0);
        assert_eq!(copy.snapshot(origin), vec![("replacement".into(), "value".into())]);
        assert_eq!(copy.lock().bytes, "replacement".len() + "value".len());
        copy.remove(origin, "replacement");
        assert_eq!(copy.lock().bytes, 0);
        assert_eq!(copy.changed_origins(), [origin]);
    }

    #[test]
    fn origin_storage_snapshots_share_untouched_origins_but_not_mutations() {
        use std::sync::Arc;
        let original = OriginStorage::default();
        assert!(original.load("https://a.test", vec![("seed".into(), "initial".into())]));
        assert!(original.load("https://b.test", vec![("other".into(), "value".into())]));
        let copy = original.isolated_snapshot();
        let original_a = original.lock().origins["https://a.test"].clone();
        let original_b = original.lock().origins["https://b.test"].clone();
        assert!(Arc::ptr_eq(&original_a, &copy.lock().origins["https://a.test"]));
        assert!(copy.changed_origins().is_empty());
        copy.remove("https://a.test", "missing");
        assert!(copy.set("https://a.test", "seed".into(), "initial".into()));
        assert!(Arc::ptr_eq(&original_a, &copy.lock().origins["https://a.test"]));
        assert!(copy.set("https://a.test", "new".into(), "value".into()));
        assert!(!Arc::ptr_eq(&original_a, &copy.lock().origins["https://a.test"]));
        assert!(Arc::ptr_eq(&original_a.items[0], &copy.lock().origins["https://a.test"].items[0]));
        assert!(copy.set("https://a.test", "seed".into(), "changed".into()));
        assert!(!Arc::ptr_eq(&original_a, &copy.lock().origins["https://a.test"]));
        assert!(!Arc::ptr_eq(&original_a.items[0], &copy.lock().origins["https://a.test"].items[0]));
        assert!(Arc::ptr_eq(&original_b, &copy.lock().origins["https://b.test"]));
        assert_eq!(original.get("https://a.test", "seed").as_deref(), Some("initial"));
        assert_eq!(copy.get("https://a.test", "seed").as_deref(), Some("changed"));
        copy.clear("https://b.test");
        assert_eq!(original.get("https://b.test", "other").as_deref(), Some("value"));
        assert_eq!(copy.get("https://b.test", "other"), None);
        assert_eq!(copy.changed_origins(), ["https://a.test", "https://b.test"]);
    }

    #[test]
    fn origin_storage_deletion_reinsertion_and_profile_replacement_keep_keys_and_quota_consistent() {
        let store = OriginStorage::default();
        let origin = "https://app.test";
        assert!(store.load(origin, vec![("a".into(), "one".into()), ("b".into(), "two".into()), ("c".into(), "three".into())]));
        store.remove(origin, "b");
        assert_eq!(store.get(origin, "c").as_deref(), Some("three"));
        assert!(store.set(origin, "c".into(), "replaced".into()));
        assert!(store.set(origin, "b".into(), "last".into()));
        assert_eq!(store.snapshot(origin), vec![("a".into(), "one".into()), ("c".into(), "replaced".into()), ("b".into(), "last".into())]);
        store.remove(origin, "a");
        assert_eq!(store.key(origin, 0).as_deref(), Some("c"));
        assert_eq!(store.get(origin, "b").as_deref(), Some("last"));

        assert!(store.load(origin, vec![("z".into(), "x".repeat(LOCAL_STORAGE_ORIGIN_LIMIT - 1))]));
        assert_eq!(store.get(origin, "c"), None);
        assert!(!store.set(origin, "extra".into(), "".into()));
        assert!(store.set(origin, "z".into(), "short".into()));
        assert!(store.set(origin, "extra".into(), "y".repeat(LOCAL_STORAGE_ORIGIN_LIMIT - 11)));
        assert!(!store.set(origin, "third".into(), "".into()));
        store.remove(origin, "z");
        assert!(store.set(origin, "third".into(), "".into()));
        assert_eq!(store.key(origin, 0).as_deref(), Some("extra"));
        store.clear(origin);
        assert_eq!(store.len(origin), 0);
        assert!(store.set(origin, "fresh".into(), "".into()));
        assert_eq!(store.key(origin, 0).as_deref(), Some("fresh"));
    }

    #[test]
    fn origin_storage_rejects_duplicate_profile_keys_without_replacing_valid_data() {
        let store = OriginStorage::default();
        assert!(store.set("https://app.test", "token".into(), "original".into()));
        store.load("https://app.test", vec![("key".into(), "one".into()), ("key".into(), "two".into())]);
        assert_eq!(store.get("https://app.test", "token").as_deref(), Some("original"));
    }

    #[test]
    fn origin_storage_rejects_over_budget_profiles_without_replacing_valid_data() {
        let store = OriginStorage::default();
        assert!(store.set("https://app.test", "token".into(), "original".into()));
        store.load("https://app.test", vec![("key".into(), "x".repeat(LOCAL_STORAGE_ORIGIN_LIMIT))]);
        assert_eq!(store.get("https://app.test", "token").as_deref(), Some("original"));
        let count_limited = OriginStorage::default();
        for index in 0..LOCAL_STORAGE_ORIGIN_COUNT_LIMIT {
            assert!(count_limited.set(&format!("https://origin-{index}.test"), "key".into(), "value".into()));
        }
        count_limited.load("https://extra.test", vec![("key".into(), "value".into())]);
        assert_eq!(count_limited.get("https://extra.test", "key"), None);
        let total_limited = OriginStorage::default();
        for index in 0..6 {
            assert!(total_limited.set(&format!("https://large-{index}.test"), "key".into(), "x".repeat(LOCAL_STORAGE_ORIGIN_LIMIT - 3)));
        }
        total_limited.load("https://extra.test", vec![("key".into(), "x".repeat(LOCAL_STORAGE_ORIGIN_LIMIT - 3))]);
        assert_eq!(total_limited.get("https://extra.test", "key"), None);
    }

    #[test]
    fn origin_storage_restores_profiles_without_marking_them_dirty() {
        let store = OriginStorage::default();
        store.load("https://app.test", vec![("token".into(), "restored".into())]);
        assert_eq!(store.get("https://app.test", "token").as_deref(), Some("restored"));
        assert!(!store.is_dirty(), "reading a saved profile must not schedule a rewrite");
    }

    #[test]
    fn origin_storage_keeps_origins_apart_and_preserves_insertion_order() {
        let store = OriginStorage::default();
        assert!(store.set("https://a.example", "k1".into(), "one".into()));
        assert!(store.set("https://a.example", "k2".into(), "two".into()));
        assert!(store.set("https://b.example", "k1".into(), "other".into()));

        // Storage.key() is defined in insertion order, not sorted order.
        let order: Vec<String> = store
            .snapshot("https://a.example")
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert_eq!(order, vec!["k1".to_string(), "k2".to_string()]);

        assert_eq!(store.get("https://a.example", "k1"), Some("one".to_string()));
        assert_eq!(store.get("https://b.example", "k1"), Some("other".to_string()));
        assert_eq!(store.get("https://c.example", "k1"), None);
    }

    #[test]
    fn origin_storage_set_replaces_in_place_without_growing_the_quota() {
        let store = OriginStorage::default();
        let origin = "https://a.example";
        assert!(store.set(origin, "k".into(), "x".repeat(1024).into()));
        // Overwriting an existing key must not count the old bytes twice: a
        // replacement stays within quota where a second key of the same size
        // would still fit, and the entry count must not change.
        assert!(store.set(origin, "k".into(), "y".repeat(1024).into()));
        assert_eq!(store.snapshot(origin).len(), 1);
        assert_eq!(store.get(origin, "k").map(|v| v.len()), Some(1024));

        // A single value over the per-origin limit is rejected, and the
        // rejected write leaves the store untouched.
        let too_big = "z".repeat(LOCAL_STORAGE_ORIGIN_LIMIT + 1);
        assert!(!store.set(origin, "big1".into(), too_big));
        assert_eq!(store.snapshot(origin).len(), 1);
        assert_eq!(store.get(origin, "k").map(|v| v.len()), Some(1024));
    }

    #[test]
    fn origin_storage_remove_and_clear_return_the_quota() {
        let store = OriginStorage::default();
        let origin = "https://a.example";
        assert!(store.set(origin, "k1".into(), "x".repeat(2048).into()));
        assert!(store.set(origin, "k2".into(), "x".repeat(2048).into()));

        store.remove(origin, "k1");
        assert_eq!(store.get(origin, "k1"), None);
        // The freed bytes are usable again, which is the part a naive counter
        // gets wrong.
        assert!(store.set(origin, "k3".into(), "x".repeat(2048).into()));

        store.clear(origin);
        assert!(store.snapshot(origin).is_empty());
        assert!(store.set(origin, "after-clear".into(), "small".into()));
    }

    #[test]
    fn origin_storage_total_and_origin_count_limits_are_enforced() {
        let store = OriginStorage::default();

        // Distinct origins share one total budget.
        let per_origin = LOCAL_STORAGE_TOTAL_LIMIT / LOCAL_STORAGE_ORIGIN_COUNT_LIMIT + 1024;
        let mut rejected = 0;
        for index in 0..LOCAL_STORAGE_ORIGIN_COUNT_LIMIT {
            let origin = format!("https://o{index}.example");
            if !store.set(&origin, "k".into(), "q".repeat(per_origin).into()) {
                rejected += 1;
            }
        }
        assert!(
            rejected > 0,
            "the total budget must stop writes once {LOCAL_STORAGE_TOTAL_LIMIT} bytes are used"
        );

        // And the origin count is capped even when each origin is tiny.
        let store = OriginStorage::default();
        for index in 0..LOCAL_STORAGE_ORIGIN_COUNT_LIMIT {
            assert!(store.set(&format!("https://o{index}.example"), "k".into(), "v".into()));
        }
        assert!(
            !store.set("https://one-too-many.example", "k".into(), "v".into()),
            "an origin past the count limit must be rejected"
        );
    }

    #[test]
    fn clearing_an_origin_marks_it_changed() {
        let store = OriginStorage::default();
        let origin = "https://a.example";
        assert!(store.set(origin, "k".into(), "v".into()));
        store.flush_changed(|_, _| true);
        assert!(!store.is_dirty());
        store.clear(origin);
        assert!(store.is_dirty(), "a clear must mark the store dirty");
        assert_eq!(
            store.changed_origins(),
            vec![origin.to_string()],
            "a clear must name the origin so its file is removed, not left behind"
        );
    }

    #[test]
    fn scripted_requests_pause_only_for_matching_fetch_patterns() {
        let url = "https://example.test/value/1";
        assert!(!super::should_intercept_url(false, &[], url));
        assert!(super::should_intercept_url(true, &[], url));
        assert!(super::should_intercept_url(true, &["*".to_string()], url));
        assert!(super::should_intercept_url(true, &["*/value/*".to_string()], url));
        assert!(!super::should_intercept_url(true, &["*never-matches*".to_string()], url));
        assert!(super::should_intercept_url(
            true,
            &["*never-matches*".to_string(), "https://example.test/*".to_string()],
            url
        ));
    }

    #[test]
    fn interception_patterns_match_repeated_suffixes_and_escaped_wildcards() {
        for (pattern, url, expected) in [
            ("/a*abc", "/aabcabc", true),
            ("*abc", "abcabc", true),
            ("/a?c", "/abc", true),
            ("/a?c", "/ac", false),
            ("/a?c", "/abbc", false),
            (r"/a\?c", "/a?c", true),
            (r"/a\?c", "/abc", false),
            (r"/a\*c", "/a*c", true),
            (r"/a\*c", "/abc", false),
            (r"/a\\c", r"/a\c", true),
            ("/a?c", "/aéc", true),
            ("", "", true),
            ("", "/", false),
            ("**", "", true),
            ("/a*c", "/ab", false),
            ("*ab*bc", "ababbbc", true),
            ("*ab*bc", "abbcd", false),
            ("*?*", "", false),
            ("*?*", "abc", true),
            ("ab*cd*ef", "abxxcdyyef", true),
            ("ab*cd*ef", "abxxcdyyefzz", false),
        ] {
            assert_eq!(super::url_matches_cdp_pattern(pattern, url), expected,
                "pattern {pattern:?}, URL {url:?}");
        }
    }

    #[test]
    fn cdp_request_patterns_match_url_and_resource_type_together() {
        use super::{CdpRequestPattern, matches_cdp_request_patterns};
        let patterns = [
            CdpRequestPattern { url_pattern: "*/asset-?".into(), resource_type: Some("Image".into()) },
            CdpRequestPattern { url_pattern: r"*/literal\*".into(), resource_type: Some("Script".into()) },
        ];
        assert!(matches_cdp_request_patterns(Some(&patterns), "https://x/asset-a", "Image"));
        assert!(!matches_cdp_request_patterns(Some(&patterns), "https://x/asset-a", "Script"));
        assert!(!matches_cdp_request_patterns(Some(&patterns), "https://x/asset-aa", "Image"));
        assert!(matches_cdp_request_patterns(Some(&patterns), "https://x/literal*", "Script"));
        assert!(!matches_cdp_request_patterns(Some(&patterns), "https://x/literalx", "Script"));
        assert!(matches_cdp_request_patterns(None, "https://x/anything", "Document"));
        assert!(!matches_cdp_request_patterns(Some(&[]), "https://x/anything", "Document"));
        let fetch = [CdpRequestPattern { url_pattern: "*".into(), resource_type: Some("Fetch".into()) }];
        assert!(matches_cdp_request_patterns(Some(&fetch), "https://x/data", "XHR"));
    }

    // #967 — a redirect must not forward the caller's credentials to a
    // different origin, and a 301/302/303 GET downgrade drops the body headers.
    #[test]
    fn redirect_strips_credentials_cross_origin_and_body_headers_on_get() {
        let base = || {
            let mut h = std::collections::HashMap::new();
            h.insert("Authorization".to_string(), "Bearer secret".to_string());
            h.insert("Cookie".to_string(), "sid=1".to_string());
            h.insert("Content-Type".to_string(), "application/json".to_string());
            h.insert("X-Keep".to_string(), "yes".to_string());
            h
        };

        // Cross-origin redirect, method preserved: drop credential headers,
        // keep the body header and any custom header.
        let mut cross = base();
        sanitize_redirect_headers(&mut cross, true, false);
        assert!(
            !cross.contains_key("Authorization"),
            "Authorization must be stripped cross-origin"
        );
        assert!(
            !cross.contains_key("Cookie"),
            "explicit Cookie must be stripped cross-origin"
        );
        assert!(cross.contains_key("Content-Type"));
        assert!(cross.contains_key("X-Keep"));

        // Same-origin 301/302/303 GET downgrade: keep credentials, drop body headers.
        let mut downgrade = base();
        sanitize_redirect_headers(&mut downgrade, false, true);
        assert!(
            downgrade.contains_key("Authorization"),
            "Authorization kept on same-origin redirect"
        );
        assert!(
            !downgrade.contains_key("Content-Type"),
            "Content-Type dropped on GET downgrade"
        );

        // Same-origin, method preserved: nothing stripped.
        let mut same = base();
        sanitize_redirect_headers(&mut same, false, false);
        assert_eq!(
            same.len(),
            4,
            "nothing stripped when same-origin and method preserved"
        );
    }
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    #[cfg(feature = "render")]
    use super::{
        MAX_PENDING_STYLE_MUTATIONS, ensure_prepared_geometry, ensure_prepared_render,
        node_is_connected, queue_retained_style_mutation, retained_style_mutation,
        shadow_including_connected_nodes,
    };
    #[cfg(feature = "render")]
    use obscura_dom::ShadowRootMode;

    use super::read_body_capped;
    use super::url_set_inner;
    use super::{PBKDF2_MAX_ITERATIONS, PBKDF2_MAX_OUTPUT_BYTES, pbkdf2_blocks, pbkdf2_can_inline, pbkdf2_derive,
        pbkdf2_derive_with, validate_pbkdf2, CancelPbkdf2OnDrop, push_capped};
    use super::{intercept_fulfill_response, visible_response_headers};
    use base64::{Engine as _, engine::general_purpose::STANDARD as FULFILL_BASE64};

    // #1008: URL property setters must follow WHATWG — search/hash keep a bare
    // delimiter as an empty component, and port parses the leading digits.
    #[test]
    fn url_setters_follow_whatwg_search_hash_and_port() {
        // search = "?" keeps an empty query -> serializes with a trailing "?".
        let r = url_set_inner("http://example.com/path", "search", "?").unwrap();
        assert_eq!(r["href"], serde_json::json!("http://example.com/path?"));
        // search = "" removes the query.
        let r = url_set_inner("http://example.com/path?a=1", "search", "").unwrap();
        assert_eq!(r["href"], serde_json::json!("http://example.com/path"));
        // hash = "#" keeps an empty fragment.
        let r = url_set_inner("http://example.com/path", "hash", "#").unwrap();
        assert_eq!(r["href"], serde_json::json!("http://example.com/path#"));
        // port = "8080abc" parses the leading digits -> 8080.
        let r = url_set_inner("http://example.com/", "port", "8080abc").unwrap();
        assert_eq!(r["port"], serde_json::json!("8080"));
        assert_eq!(r["href"], serde_json::json!("http://example.com:8080/"));
    }

    #[test]
    fn cors_request_header_safelist_checks_values() {
        assert!(is_cors_safelisted_content_type(
            "application/x-www-form-urlencoded;charset=UTF-8"
        ));
        assert!(is_cors_safelisted_content_type(
            "multipart/form-data; boundary=test"
        ));
        assert!(is_cors_safelisted_content_type("text/plain"));
        assert!(!is_cors_safelisted_content_type("application/json"));
        assert!(!is_cors_safelisted_content_type("text /plain"));

        assert!(is_cors_safelisted_request_header(
            "Accept-Language",
            "en-US, en;q=0.9"
        ));
        assert!(!is_cors_safelisted_request_header(
            "Accept-Language",
            "en_US"
        ));
        assert!(!is_cors_safelisted_request_header(
            "Accept",
            &"a".repeat(129)
        ));
        assert!(is_cors_safelisted_request_header("Range", "bytes=0-499"));
        assert!(is_cors_safelisted_request_header("Range", "bytes=500-"));
        assert!(!is_cors_safelisted_request_header("Range", "bytes=-500"));
        assert!(!is_cors_safelisted_request_header("Range", "bytes=500-499"));
        assert!(!is_cors_safelisted_request_header("Range", "bytes=0-1,4-5"));
    }

    #[test]
    fn cors_unsafe_header_names_are_lowercase_sorted_and_only_include_unsafe_headers() {
        let headers = HashMap::from([
            ("Content-Type".to_string(), "application/json".to_string()),
            ("X-Trace".to_string(), "1".to_string()),
            ("Accept".to_string(), "text/html".to_string()),
            ("Range".to_string(), "bytes=0-99".to_string()),
        ]);
        assert_eq!(
            cors_unsafe_request_header_names(&headers),
            vec!["content-type", "x-trace"]
        );
    }

    #[test]
    fn cors_safelist_aggregate_cap_forces_preflight() {
        let mut headers = HashMap::new();
        for bits in 0..9u8 {
            let name = "accept"
                .bytes()
                .enumerate()
                .map(|(index, byte)| {
                    if bits & (1 << index) == 0 {
                        byte as char
                    } else {
                        (byte as char).to_ascii_uppercase()
                    }
                })
                .collect::<String>();
            headers.insert(name, "a".repeat(128));
        }
        assert_eq!(cors_unsafe_request_header_names(&headers), vec!["accept"]);
    }

    #[test]
    fn cors_preflight_permissions_follow_credentials_and_authorization_rules() {
        assert!(preflight_allows_method(&reqwest::Method::POST, &[], true));
        assert!(preflight_allows_method(
            &reqwest::Method::DELETE,
            &["DELETE"],
            true
        ));
        assert!(!preflight_allows_method(
            &reqwest::Method::DELETE,
            &["delete"],
            false
        ));
        assert!(preflight_allows_method(
            &reqwest::Method::DELETE,
            &["*"],
            false
        ));
        assert!(!preflight_allows_method(
            &reqwest::Method::DELETE,
            &["*"],
            true
        ));

        assert!(preflight_allows_header(
            "Authorization",
            &["authorization"],
            true
        ));
        assert!(!preflight_allows_header("Authorization", &["*"], false));
        assert!(preflight_allows_header("X-Trace", &["*"], false));
        assert!(!preflight_allows_header("X-Trace", &["*"], true));
    }

    #[test]
    fn cors_preflight_rejects_malformed_permission_lists() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.append(
            "access-control-allow-methods",
            "GET, DELETE".parse().unwrap(),
        );
        headers.append("access-control-allow-methods", "PATCH".parse().unwrap());
        assert_eq!(
            parse_cors_header_list(&headers, "access-control-allow-methods"),
            Some(vec!["GET", "DELETE", "PATCH"])
        );

        headers.append("access-control-allow-methods", "@invalid".parse().unwrap());
        assert!(parse_cors_header_list(&headers, "access-control-allow-methods").is_none());
    }

    // #912 — a fulfilled binary body (non-UTF-8) must survive as exact bytes via
    // `bodyBase64`, not be silently corrupted by the lossy `body` text view.
    #[test]
    fn intercept_fulfill_carries_binary_body_as_base64() {
        let raw = [
            0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0xFF, 0xFE, 0x00,
        ];
        let b64 = FULFILL_BASE64.encode(raw);
        let lossy = String::from_utf8_lossy(&raw).to_string();
        let result = intercept_fulfill_response(
            200,
            std::collections::HashMap::new(),
            &lossy,
            &b64,
            "https://example.test/",
            "https://example.test",
            "cors",
            FetchCredentials::SameOrigin,
            false,
        );
        let out_b64 = result["bodyBase64"]
            .as_str()
            .expect("fulfill result must carry bodyBase64");
        let decoded = FULFILL_BASE64
            .decode(out_b64)
            .expect("bodyBase64 must be valid base64");
        assert_eq!(decoded, raw, "the exact bytes must survive via bodyBase64");
    }

    #[test]
    fn intercepted_internal_load_keeps_cross_origin_body_private_but_usable() {
        let public = intercept_fulfill_response(
            200,
            std::collections::HashMap::new(),
            "script body",
            "",
            "https://cdn.example/script.js",
            "https://page.example",
            "no-cors",
            FetchCredentials::SameOrigin,
            false,
        );
        assert_eq!(public["status"], 0);
        assert_eq!(public["body"], "");
        assert_eq!(public["opaque"], true);

        let internal = intercept_fulfill_response(
            200,
            std::collections::HashMap::new(),
            "script body",
            "",
            "https://cdn.example/script.js",
            "https://page.example",
            "no-cors",
            FetchCredentials::SameOrigin,
            true,
        );
        assert_eq!(internal["status"], 200);
        assert_eq!(internal["body"], "script body");
        assert_eq!(internal["opaque"], false);
    }

    #[test]
    fn response_headers_hide_cookies_and_unexposed_cross_origin_fields() {
        let headers = std::collections::HashMap::from([
            ("content-type".to_string(), "text/plain".to_string()),
            ("set-cookie".to_string(), "sid=secret; HttpOnly".to_string()),
            ("x-secret".to_string(), "hidden".to_string()),
            ("x-visible".to_string(), "shown".to_string()),
            (
                "access-control-expose-headers".to_string(),
                "X-Visible, Set-Cookie".to_string(),
            ),
        ]);

        let same_origin = visible_response_headers(&headers, false, FetchCredentials::SameOrigin);
        assert!(!same_origin.contains_key("set-cookie"));
        assert_eq!(
            same_origin.get("x-secret").map(String::as_str),
            Some("hidden")
        );

        let cross_origin = visible_response_headers(&headers, true, FetchCredentials::SameOrigin);
        assert_eq!(
            cross_origin.get("content-type").map(String::as_str),
            Some("text/plain")
        );
        assert_eq!(
            cross_origin.get("x-visible").map(String::as_str),
            Some("shown")
        );
        assert!(!cross_origin.contains_key("x-secret"));
        assert!(!cross_origin.contains_key("set-cookie"));
    }

    // SEC-002 / #705 — fetched_urls (and the like) must not grow without bound.
    #[test]
    fn push_capped_bounds_the_list_and_keeps_the_newest() {
        let mut list = Vec::new();
        for i in 0..10 {
            push_capped(&mut list, format!("u{i}"), 4);
        }
        assert_eq!(list.len(), 4, "the list must be capped at max");
        assert_eq!(
            list,
            vec!["u6", "u7", "u8", "u9"],
            "the newest entries must be kept, oldest evicted",
        );
    }

    // SEC-006 / #580 — PBKDF2 parameters arrive straight from page JS. Without
    // caps, a huge iteration count pins the single-threaded runtime and a huge
    // output length forces an unbounded allocation. The derivation must reject
    // both above the fixed maximums, and still work for ordinary inputs.

    #[test]
    fn pbkdf2_rejects_excessive_iterations() {
        let err = pbkdf2_derive("SHA-256", b"pw", b"salt", PBKDF2_MAX_ITERATIONS + 1, 32)
            .expect_err("iteration count above the cap must be rejected");
        assert!(
            err.to_string().contains("iteration"),
            "error should name the iteration cap: {err}"
        );
    }

    #[test]
    fn pbkdf2_rejects_excessive_output_length() {
        let err = pbkdf2_derive(
            "SHA-256",
            b"pw",
            b"salt",
            1_000,
            PBKDF2_MAX_OUTPUT_BYTES + 1,
        )
            .expect_err("output length above the cap must be rejected");
        assert!(
            err.to_string().contains("length"),
            "error should name the length cap: {err}"
        );
    }

    #[test]
    fn pbkdf2_derives_within_limits() {
        let dk = pbkdf2_derive("SHA-256", b"password", b"salt", 1_000, 32)
            .expect("ordinary parameters must derive successfully");
        assert_eq!(dk.len(), 32, "derived key must have the requested length");
    }

    #[test]
    fn pbkdf2_bounds_the_combined_work_before_deriving() {
        let error = validate_pbkdf2("SHA-1", PBKDF2_MAX_ITERATIONS, PBKDF2_MAX_OUTPUT_BYTES)
            .expect_err("iteration and output caps alone must not permit unbounded work");
        assert!(error.to_string().contains("work"), "{error}");
        assert!(validate_pbkdf2("SHA-256", PBKDF2_MAX_ITERATIONS, 32).is_ok());
        assert!(validate_pbkdf2("SHA-256", 0, 32).is_err());
    }

    #[test]
    fn pbkdf2_native_fast_path_is_bounded_by_work_and_input_size() {
        assert!(pbkdf2_can_inline(4096, 512, 512));
        assert!(!pbkdf2_can_inline(4097, 8, 8));
        assert!(!pbkdf2_can_inline(1, 512, 513));
        assert!(!pbkdf2_can_inline(1, usize::MAX, 1));
    }

    #[test]
    fn pbkdf2_cancelled_work_stops_even_with_few_or_no_output_blocks() {
        let cancelled = std::sync::atomic::AtomicBool::new(true);
        for iterations in [1, 2, 4096, 4097, PBKDF2_MAX_ITERATIONS] {
            for length in [0, 32, 65] {
                let error = pbkdf2_derive_with(
                    "SHA-256", b"password", b"salt", iterations, length, &cancelled,
                ).expect_err("cancellation must be checked before every derivation");
                assert!(error.to_string().contains("cancelled"), "{error}");
            }
        }
    }

    #[test]
    fn pbkdf2_block_boundary_checks_cancellation_below_the_round_interval() {
        let cancelled = std::sync::atomic::AtomicBool::new(true);
        let mut output = [7; 65];
        assert!(!pbkdf2_blocks::<hmac::Hmac<sha2::Sha256>>(
            b"password", b"salt", 1, &mut output, &cancelled,
        ));
        assert_eq!(output, [7; 65], "cancelled work must not start its first block");
    }

    #[test]
    fn pbkdf2_blocks_match_existing_primitives_and_rfc6070() {
        let derived = pbkdf2_derive("SHA-1", b"password", b"salt", 4096, 20).unwrap();
        let hex: String = derived.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(hex, "4b007901b765489abead49d926f721d065a429c1");
        for (hash, length) in [("SHA-1", 45), ("SHA-256", 70), ("SHA-384", 49), ("SHA-512", 130)] {
            for iterations in [1, 2, 5000] {
                let derived = pbkdf2_derive(hash, b"password", b"salt", iterations, length).unwrap();
                let mut expected = vec![0; length as usize];
                match hash {
                    "SHA-1" => pbkdf2::pbkdf2_hmac::<sha1::Sha1>(b"password", b"salt", iterations, &mut expected),
                    "SHA-256" => pbkdf2::pbkdf2_hmac::<sha2::Sha256>(b"password", b"salt", iterations, &mut expected),
                    "SHA-384" => pbkdf2::pbkdf2_hmac::<sha2::Sha384>(b"password", b"salt", iterations, &mut expected),
                    "SHA-512" => pbkdf2::pbkdf2_hmac::<sha2::Sha512>(b"password", b"salt", iterations, &mut expected),
                    _ => unreachable!(),
                }
                assert_eq!(derived, expected, "{hash}, iterations={iterations}, length={length}");
            }
        }
    }

    #[test]
    fn dropping_a_pbkdf2_waiter_signals_cancellation() {
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let guard = CancelPbkdf2OnDrop(cancelled.clone());
        assert!(!cancelled.load(std::sync::atomic::Ordering::Relaxed));
        drop(guard);
        assert!(cancelled.load(std::sync::atomic::Ordering::Relaxed));
    }

    // HKDF and the CSPRNG draw share the same DoS shape: both size an output
    // buffer straight from an untrusted u32 length. Each must reject a length
    // above its fixed maximum before allocating, and still work for ordinary
    // inputs. See #910.
    use super::{HKDF_MAX_OUTPUT_BYTES, RANDOM_BYTES_MAX, aes_kw, hkdf_derive, oct_jwk_json, parse_jwk, random_bytes};

    #[test]
    fn hkdf_rejects_excessive_output_length() {
        let err = hkdf_derive(
            "SHA-256",
            b"ikm",
            b"salt",
            b"info",
            HKDF_MAX_OUTPUT_BYTES + 1,
        )
            .expect_err("output length above the cap must be rejected");
        assert!(
            err.to_string().contains("exceeds"),
            "error should name the length cap: {err}"
        );
    }

    #[test]
    fn hkdf_derives_within_limits() {
        let okm = hkdf_derive("SHA-256", b"ikm", b"salt", b"info", 32)
            .expect("ordinary parameters must derive successfully");
        assert_eq!(okm.len(), 32, "derived key must have the requested length");
    }

    // RFC 3394, section 4.1: 128 bits of key data with a 128-bit KEK.
    #[test]
    fn aes_kw_matches_rfc_3394() {
        let kek: Vec<u8> = (0u8..16).collect();
        let data: Vec<u8> = (0u8..16).map(|i| i * 0x11).collect();
        let wrapped = aes_kw(true, &kek, &data).expect("a 128-bit key wraps");
        assert_eq!(
            wrapped,
            [
                0x1f, 0xa6, 0x8b, 0x0a, 0x81, 0x12, 0xb4, 0x47, 0xae, 0xf3, 0x4b, 0xd8, 0xfb, 0x5a,
                0x7b, 0x82, 0x9d, 0x3e, 0x86, 0x23, 0x71, 0xd2, 0xcf, 0xe5
            ]
        );
        assert_eq!(aes_kw(false, &kek, &wrapped).expect("the wrap unwraps"), data);
    }

    #[test]
    fn aes_kw_rejects_tampering_and_bad_sizes() {
        let kek = [7u8; 32];
        let mut wrapped = aes_kw(true, &kek, &[1u8; 24]).expect("a 192-bit key wraps");
        wrapped[3] ^= 1;
        assert!(aes_kw(false, &kek, &wrapped).is_err(), "a tampered wrap must not unwrap");
        assert!(aes_kw(false, &[8u8; 32], &aes_kw(true, &kek, &[1u8; 16]).unwrap()).is_err(), "another key must not unwrap");
        assert!(aes_kw(true, &kek, &[1u8; 20]).is_err(), "data not a multiple of 8 bytes must not wrap");
        assert!(aes_kw(true, &kek, &[1u8; 8]).is_err(), "a single block must not wrap");
        assert!(aes_kw(false, &kek, &[1u8; 16]).is_err(), "a single wrapped block must not unwrap");
        assert!(aes_kw(false, &kek, &[]).is_err(), "nothing must not unwrap");
        assert!(aes_kw(true, &[7u8; 20], &[1u8; 16]).is_err(), "a 160-bit KEK is not an AES key");
    }

    #[test]
    fn oct_jwk_json_is_in_lexicographic_order() {
        let ops = vec!["sign".to_string(), "verify".to_string()];
        assert_eq!(
            String::from_utf8(oct_jwk_json("HS256", true, "AQID", &ops)).unwrap(),
            r#"{"alg":"HS256","ext":true,"k":"AQID","key_ops":["sign","verify"],"kty":"oct"}"#
        );
        assert_eq!(
            String::from_utf8(oct_jwk_json("", false, "AQID", &[])).unwrap(),
            r#"{"ext":false,"k":"AQID","key_ops":[],"kty":"oct"}"#
        );
    }

    #[test]
    fn parse_jwk_wants_a_json_object() {
        assert!(parse_jwk(br#"{"kty":"oct","k":"AQID"}"#).unwrap().is_object());
        assert!(parse_jwk(b"not json").is_err());
        assert!(parse_jwk(b"[1, 2]").is_err());
        assert!(parse_jwk(b"\"oct\"").is_err());
    }

    #[test]
    fn random_bytes_rejects_excessive_length() {
        let err =
            random_bytes(RANDOM_BYTES_MAX + 1).expect_err("a draw above the cap must be rejected");
        assert!(
            err.to_string().contains("exceeds"),
            "error should name the length cap: {err}"
        );
    }

    #[test]
    fn random_bytes_within_limits() {
        let buf = random_bytes(32).expect("an ordinary draw must succeed");
        assert_eq!(buf.len(), 32, "draw must return the requested length");
    }

    // SEC-005 / #581 — op_fetch_url must not buffer an unbounded response body.
    // read_body_capped streams the body and refuses anything larger than the
    // cap, covering a server that just keeps sending with no Content-Length.

    async fn serve_body_once(body_len: usize, with_content_length: bool) -> std::net::SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut header = String::from("HTTP/1.1 200 OK\r\nConnection: close\r\n");
            if with_content_length {
                header.push_str(&format!("Content-Length: {body_len}\r\n"));
            }
            header.push_str("\r\n");
            let _ = sock.write_all(header.as_bytes()).await;
            let chunk = vec![b'a'; 64 * 1024];
            let mut sent = 0;
            while sent < body_len {
                let n = std::cmp::min(chunk.len(), body_len - sent);
                if sock.write_all(&chunk[..n]).await.is_err() {
                    break;
                }
                sent += n;
            }
            let _ = sock.shutdown().await;
        });
        addr
    }

    #[tokio::test]
    async fn read_body_capped_rejects_oversized_streamed_body() {
        // No Content-Length forces the streaming-cap branch (lying/chunked server).
        let addr = serve_body_once(4 * 1024 * 1024, false).await;
        let resp = reqwest::Client::new()
            .get(format!("http://{addr}/"))
            .send()
            .await
            .expect("request should reach the local server");
        let err = read_body_capped(resp, 1024 * 1024)
            .await
            .expect_err("a body larger than the cap must be rejected");
        assert!(
            err.to_string().contains("maximum"),
            "error should mention the cap: {err}"
        );
    }

    #[tokio::test]
    async fn read_body_capped_reads_body_within_cap() {
        let addr = serve_body_once(1024, true).await;
        let resp = reqwest::Client::new()
            .get(format!("http://{addr}/"))
            .send()
            .await
            .expect("request should reach the local server");
        let body = read_body_capped(resp, 1024 * 1024)
            .await
            .expect("a small body must be read successfully");
        assert_eq!(body.len(), 1024, "should read the whole small body");
    }

    #[test]
    fn glob_match_handles_cdp_blocked_url_patterns() {
        assert!(glob_match(
            "*://*.google.com/maps/vt/*",
            "https://www.google.com/maps/vt/pb=!1m4!1m3",
        ));
        assert!(glob_match(
            "*://*.gstatic.com/*.woff2",
            "https://fonts.gstatic.com/s/inter/v18/font.woff2",
        ));
        assert!(glob_match(
            "https://example.com/assets/*",
            "https://example.com/assets/app.js",
        ));
        assert!(!glob_match(
            "https://example.com/assets/*",
            "https://cdn.example.com/assets/app.js",
        ));
        assert!(!glob_match(
            "*://*.gstatic.com/*.woff2",
            "https://fonts.gstatic.com/s/inter/v18/font.woff",
        ));
    }

    #[test]
    fn fetch_credentials_gate_cookie_send_and_storage_per_request_origin() {
        let page_origin = "https://www.example.com";
        let same_origin_url = "https://www.example.com/api";
        let explicit_default_port = "https://www.example.com:443/api";
        let cross_origin_url = "https://api.example.com/data";

        assert!(!FetchCredentials::Omit.allows(page_origin, same_origin_url));
        assert!(!FetchCredentials::Omit.allows(page_origin, cross_origin_url));

        assert!(FetchCredentials::SameOrigin.allows(page_origin, same_origin_url));
        assert!(FetchCredentials::SameOrigin.allows(page_origin, explicit_default_port));
        assert!(!FetchCredentials::SameOrigin.allows(page_origin, cross_origin_url));

        assert!(FetchCredentials::Include.allows(page_origin, same_origin_url));
        assert!(FetchCredentials::Include.allows(page_origin, cross_origin_url));
    }

    #[test]
    fn credentialed_cors_requires_exact_origin_and_allow_credentials() {
        let page_origin = "https://www.example.com";

        assert!(cors_response_allows(
            FetchCredentials::SameOrigin,
            page_origin,
            "*",
            "",
        ));
        assert!(!cors_response_allows(
            FetchCredentials::Include,
            page_origin,
            "*",
            "true",
        ));
        assert!(!cors_response_allows(
            FetchCredentials::Include,
            page_origin,
            page_origin,
            "",
        ));
        assert!(cors_response_allows(
            FetchCredentials::Include,
            page_origin,
            page_origin,
            "true",
        ));
    }

    #[test]
    fn fetch_url_validation_honors_per_context_private_network_opt_in() {
        let loopback = url::Url::parse("http://127.0.0.1:8080/resource").unwrap();
        assert!(validate_fetch_url(&loopback, true).is_ok());
    }

    // SEC-005 / #708 — fetch() must not accept file:// (deny-by-default, matching
    // Page.navigate / Target.createTarget). The transports can't fetch it, but
    // it should be rejected up front rather than short-circuiting the gate.
    #[test]
    fn fetch_url_validation_rejects_file_scheme() {
        let file = url::Url::parse("file:///etc/passwd").unwrap();
        // Rejected even with private-network access granted.
        let err = validate_fetch_url(&file, true)
            .expect_err("file:// must be rejected by the fetch scheme gate");
        assert!(
            err.to_lowercase().contains("scheme"),
            "error should name the forbidden scheme: {err}"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn posted_task_chains_complete_without_zero_delay_timer_floor() {
        let mut runtime = ObscuraJsRuntime::new();
        runtime.set_dom(parse_html("<html><body></body></html>"));
        runtime.set_url("http://example.com/posted-task-test");
        runtime.run_page_init();
        runtime
            .execute_script(
                "posted-task-throughput",
                r#"
                    globalThis.__postedTaskBench = {
                        message: 0,
                        postTask: 0,
                        yields: 0,
                        started: performance.now(),
                        finished: 0,
                    };
                    const markFinished = () => {
                        if (__postedTaskBench.message === 100 &&
                            __postedTaskBench.postTask === 100 &&
                            __postedTaskBench.yields === 100) {
                            __postedTaskBench.finished = performance.now();
                        }
                    };

                    const channel = new MessageChannel();
                    channel.port2.onmessage = () => {
                        __postedTaskBench.message++;
                        if (__postedTaskBench.message < 100) channel.port1.postMessage(null);
                        else markFinished();
                    };
                    channel.port1.postMessage(null);

                    const postNext = () => scheduler.postTask(() => {
                        __postedTaskBench.postTask++;
                        if (__postedTaskBench.postTask < 100) postNext();
                        else markFinished();
                    });
                    postNext();

                    scheduler.postTask(async () => {
                        while (__postedTaskBench.yields < 100) {
                            await scheduler.yield();
                            __postedTaskBench.yields++;
                        }
                        markFinished();
                    });
                "#,
            )
            .unwrap();

        runtime.run_event_loop_bounded(100).await.unwrap();
        let result = runtime
            .evaluate(
                r#"[
                    __postedTaskBench.message,
                    __postedTaskBench.postTask,
                    __postedTaskBench.yields,
                    __postedTaskBench.finished - __postedTaskBench.started,
                ]"#,
            )
            .unwrap();
        let values = result.as_array().unwrap();
        assert!(
            values[..3]
                .iter()
                .all(|value| value.as_f64() == Some(100.0)),
            "posted-task chains did not finish inside the 100ms pump: {result}",
        );
        assert!(
            values[3]
                .as_f64()
                .is_some_and(|elapsed| elapsed >= 0.0 && elapsed < 75.0),
            "300 chained posted-task deliveries retained timer-wheel latency: {result}",
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn shared_posted_task_queue_preserves_priority_fifo_and_microtasks() {
        let mut runtime = ObscuraJsRuntime::new();
        runtime.set_dom(parse_html("<html><body></body></html>"));
        runtime.set_url("http://example.com/posted-task-order");
        runtime.run_page_init();
        runtime
            .execute_script(
                "shared-posted-task-order",
                r#"
                    globalThis.__sharedPostedOrder = ["sync"];
                    const channel = new MessageChannel();
                    channel.port2.onmessage = event => {
                        __sharedPostedOrder.push("message-" + event.data);
                        Promise.resolve().then(() => {
                            __sharedPostedOrder.push("message-" + event.data + "-microtask");
                        });
                    };
                    channel.port1.postMessage(1);
                    scheduler.postTask(() => {
                        __sharedPostedOrder.push("visible");
                        Promise.resolve().then(() => __sharedPostedOrder.push("visible-microtask"));
                    });
                    channel.port1.postMessage(2);
                    scheduler.postTask(() => {
                        __sharedPostedOrder.push("background");
                    }, { priority: "background" });
                    scheduler.postTask(() => {
                        __sharedPostedOrder.push("blocking");
                        Promise.resolve().then(() => __sharedPostedOrder.push("blocking-microtask"));
                    }, { priority: "user-blocking" });
                    Promise.resolve().then(() => __sharedPostedOrder.push("initial-microtask"));
                "#,
            )
            .unwrap();

        runtime.run_event_loop_bounded(100).await.unwrap();
        assert_eq!(
            runtime.evaluate("__sharedPostedOrder").unwrap(),
            serde_json::json!([
                "sync",
                "initial-microtask",
                "blocking",
                "blocking-microtask",
                "message-1",
                "message-1-microtask",
                "visible",
                "visible-microtask",
                "message-2",
                "message-2-microtask",
                "background",
            ]),
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn bulk_posted_task_batch_completes() {
        let mut runtime = ObscuraJsRuntime::new();
        runtime.set_dom(parse_html("<html><body></body></html>"));
        runtime.set_url("http://example.com/posted-task-bulk");
        runtime.run_page_init();
        runtime
            .execute_script(
                "posted-task-bulk",
                r#"
                    globalThis.__bulkPosted = { count: 0 };
                    const tasks = [];
                    for (let i = 0; i < 4096; i++) {
                        tasks.push(scheduler.postTask(() => __bulkPosted.count++));
                    }
                    Promise.all(tasks);
                "#,
            )
            .unwrap();

        runtime.run_event_loop_bounded(500).await.unwrap();
        let result = runtime.evaluate("__bulkPosted").unwrap();
        assert_eq!(result["count"].as_f64(), Some(4096.0));
    }

    /// A network-op Promise reaction can schedule browser work while
    /// deno_core is dispatching an async-op result batch. Posted tasks must not
    /// recursively submit another async op through that borrowed driver.
    #[tokio::test(flavor = "current_thread")]
    async fn posted_task_from_async_op_resolution_avoids_driver_submission() {
        let mut runtime = ObscuraJsRuntime::new();
        runtime.set_dom(parse_html("<html><body></body></html>"));
        runtime.set_url("http://example.com/posted-task-from-async-op");
        runtime.run_page_init();
        runtime
            .execute_script(
                "posted-task-from-op-resolution",
                r#"
                    globalThis.__postedFromOp = 0;
                    __obscura_test_ops.op_sleep(0).then(() => {
                        const rearm = () => scheduler.postTask(() => {
                            __postedFromOp++;
                            if (__postedFromOp < 250) rearm();
                        });
                        rearm();
                    });
                "#,
            )
            .unwrap();

        runtime.run_event_loop_bounded(300).await.unwrap();
        assert_eq!(
            runtime.evaluate("__postedFromOp").unwrap(),
            serde_json::json!(250.0),
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn posted_task_is_cancelled_when_its_document_is_replaced() {
        let mut runtime = ObscuraJsRuntime::new();
        runtime.set_dom(parse_html("<html><body data-document='old'></body></html>"));
        runtime.set_url("http://example.com/posted-task-old-document");
        runtime.run_page_init();
        runtime
            .execute_script(
                "posted-task-old-document",
                "const staleController = new AbortController();\
                 scheduler.postTask(\
                   () => document.body.setAttribute('data-stale-task', 'ran'),\
                   { signal: staleController.signal });",
            )
            .unwrap();

        runtime.set_dom(parse_html("<html><body data-document='new'></body></html>"));
        runtime
            .execute_script(
                "posted-task-new-document",
                "scheduler.postTask(() => document.body.setAttribute('data-fresh-task', 'ran'));",
            )
            .unwrap();
        runtime.run_event_loop_bounded(100).await.unwrap();

        assert_eq!(
            runtime
                .evaluate("document.body.getAttribute('data-stale-task')")
                .unwrap(),
            serde_json::Value::Null,
        );
        assert_eq!(
            runtime
                .evaluate("document.body.getAttribute('data-document')")
                .unwrap(),
            serde_json::json!("new"),
        );
        assert_eq!(
            runtime
                .evaluate("document.body.getAttribute('data-fresh-task')")
                .unwrap(),
            serde_json::json!("ran"),
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn delayed_posted_task_keeps_its_creation_document_generation() {
        let mut runtime = ObscuraJsRuntime::new();
        runtime.set_dom(parse_html("<html><body data-document='old'></body></html>"));
        runtime.set_url("http://example.com/delayed-posted-task-old-document");
        runtime.run_page_init();
        runtime
            .execute_script(
                "delayed-posted-task-old-document",
                "scheduler.postTask(\
                   () => document.body.setAttribute('data-delayed-stale-task', 'ran'),\
                   { delay: 1 });",
            )
            .unwrap();

        runtime.set_dom(parse_html("<html><body data-document='new'></body></html>"));
        runtime.run_event_loop_bounded(100).await.unwrap();

        assert_eq!(
            runtime
                .evaluate("document.body.getAttribute('data-delayed-stale-task')")
                .unwrap(),
            serde_json::Value::Null,
        );
    }

    #[test]
    fn posted_task_owner_contention_is_panic_safe() {
        let owner = Rc::new(RefCell::new(ObscuraState::new()));
        let weak = Rc::downgrade(&owner);
        let generation = owner.borrow().document_generation;

        let held = owner.borrow_mut();
        assert_eq!(
            super::posted_task_owner_status(&weak),
            super::PostedTaskOwnerStatus::Busy,
        );
        drop(held);
        assert_eq!(
            super::posted_task_owner_status(&weak),
            super::PostedTaskOwnerStatus::Generation(generation),
        );
        drop(owner);
        assert_eq!(
            super::posted_task_owner_status(&weak),
            super::PostedTaskOwnerStatus::Gone,
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn connected_shadow_nodes_invalidate_without_entering_light_tree_retention() {
        let dom = parse_html(
            r#"<x-host id="host"></x-host><div id="source"><span id="shadow-child"></span></div>"#,
        );
        let host = dom.get_element_by_id("host").unwrap();
        let source = dom.get_element_by_id("source").unwrap();
        let child = dom.get_element_by_id("shadow-child").unwrap();
        let root = dom.attach_shadow_root(host, ShadowRootMode::Open).unwrap();
        dom.append_child(root, child);

        assert!(node_is_connected(&dom, child));
        assert!(shadow_including_connected_nodes(&dom).contains(&child));
        assert!(
            retained_style_mutation(
                &dom,
                "set_attribute",
                &child.index().to_string(),
                "class\0changed",
                false,
                &Default::default(),
                false,
            )
                .is_none(),
            "shadow mutations require a full scoped cascade"
        );

        dom.append_child(source, host);
        assert!(node_is_connected(&dom, child));
        dom.remove(source);
        assert!(!node_is_connected(&dom, child));
        assert!(!shadow_including_connected_nodes(&dom).contains(&child));
    }

    #[cfg(feature = "render")]
    #[test]
    fn repeated_inline_style_writes_share_one_retained_dirty_marker_per_node() {
        let mut pending = Vec::new();
        let style_mutation = |raw| {
            obscura_render::RetainedStyleMutation::Attribute(
                obscura_render::AttributeStyleMutation {
                    node: obscura_dom::tree::NodeId::new(raw),
                    name: "style".to_string(),
                    old_value: None,
                    new_value: None,
                },
            )
        };

        // Motion/React commonly writes a connected element's serialized style
        // twice in one commit. The old queue reached its 256-record ceiling at
        // only 128 elements and discarded the complete PreparedRender.
        for raw in 1..=200 {
            assert!(queue_retained_style_mutation(
                &mut pending,
                style_mutation(raw),
            ));
            assert!(queue_retained_style_mutation(
                &mut pending,
                style_mutation(raw),
            ));
        }
        assert_eq!(pending.len(), 200);

        // The memory bound remains real: unique dirty nodes still consume one
        // slot, while an already-recorded node remains safe at the ceiling.
        for raw in 201..=MAX_PENDING_STYLE_MUTATIONS as u32 {
            assert!(queue_retained_style_mutation(
                &mut pending,
                style_mutation(raw),
            ));
        }
        assert_eq!(pending.len(), MAX_PENDING_STYLE_MUTATIONS);
        assert!(queue_retained_style_mutation(
            &mut pending,
            style_mutation(1),
        ));
        assert!(!queue_retained_style_mutation(
            &mut pending,
            style_mutation(MAX_PENDING_STYLE_MUTATIONS as u32 + 1),
        ));
        assert_eq!(pending.len(), MAX_PENDING_STYLE_MUTATIONS);
    }

    #[cfg(feature = "render")]
    #[test]
    fn repeated_selector_attribute_writes_keep_only_the_rendered_transition() {
        let node = obscura_dom::tree::NodeId::new(7);
        let mutation = |old: &str, new: &str| {
            obscura_render::RetainedStyleMutation::Attribute(
                obscura_render::AttributeStyleMutation {
                    node,
                    name: "class".to_string(),
                    old_value: Some(old.to_string()),
                    new_value: Some(new.to_string()),
                },
            )
        };
        let mut pending = Vec::new();
        assert!(queue_retained_style_mutation(
            &mut pending,
            mutation("before", "intermediate"),
        ));
        assert!(queue_retained_style_mutation(
            &mut pending,
            mutation("intermediate", "after"),
        ));
        assert_eq!(
            pending,
            vec![obscura_render::RetainedStyleMutation::Attribute(
                obscura_render::AttributeStyleMutation {
                    node,
                    name: "class".to_string(),
                    old_value: Some("before".to_string()),
                    new_value: Some("after".to_string()),
                }
            )]
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn repeated_animation_changes_share_one_retained_dirty_marker_per_node() {
        let mut pending = Vec::new();
        let first = obscura_dom::tree::NodeId::new(1);
        let second = obscura_dom::tree::NodeId::new(2);
        for _ in 0..300 {
            assert!(queue_retained_style_mutation(
                &mut pending,
                obscura_render::RetainedStyleMutation::Animation { node: first },
            ));
        }
        assert!(queue_retained_style_mutation(
            &mut pending,
            obscura_render::RetainedStyleMutation::Animation { node: second },
        ));
        assert_eq!(
            pending,
            vec![
                obscura_render::RetainedStyleMutation::Animation { node: first },
                obscura_render::RetainedStyleMutation::Animation { node: second },
            ]
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn repeated_resource_changes_share_one_retained_refresh_marker() {
        let mut pending = vec![obscura_render::RetainedStyleMutation::Animation {
            node: obscura_dom::tree::NodeId::new(1),
        }];
        for _ in 0..300 {
            assert!(queue_retained_style_mutation(
                &mut pending,
                obscura_render::RetainedStyleMutation::Resource,
            ));
        }
        assert_eq!(
            pending,
            vec![
                obscura_render::RetainedStyleMutation::Animation {
                    node: obscura_dom::tree::NodeId::new(1),
                },
                obscura_render::RetainedStyleMutation::Resource,
            ]
        );

        let mut full_style_batch = (1..=MAX_PENDING_STYLE_MUTATIONS)
            .map(|raw| obscura_render::RetainedStyleMutation::Animation {
                node: obscura_dom::tree::NodeId::new(raw as u32),
            })
            .collect::<Vec<_>>();
        assert!(queue_retained_style_mutation(
            &mut full_style_batch,
            obscura_render::RetainedStyleMutation::Resource,
        ));
        assert_eq!(full_style_batch.len(), MAX_PENDING_STYLE_MUTATIONS + 1);
        assert!(!queue_retained_style_mutation(
            &mut full_style_batch,
            obscura_render::RetainedStyleMutation::Animation {
                node: obscura_dom::tree::NodeId::new(5_000),
            },
        ));
    }

    #[cfg(feature = "render")]
    #[test]
    fn geometry_consumer_defers_paint_only_sample_until_exact_consumer() {
        let dom = parse_html(
            r#"<style>
                @keyframes fade { from { opacity:0 } to { opacity:1 } }
                #box { width:40px;height:20px;animation:fade 1000ms linear both }
            </style><div id="box"></div>"#,
        );
        let box_node = dom.get_element_by_id("box").unwrap();
        let mut state = ObscuraState::new();
        state.dom = Some(dom);
        state.animation_sample = obscura_render::AnimationSample::document(0.0);
        ensure_prepared_render(&mut state).expect("initial render");
        assert_eq!(
            state.prepared_render.as_ref().unwrap().layout().styles[&box_node].opacity,
            Some(0.0),
        );

        state.animation_sample = obscura_render::AnimationSample::document(500.0);
        let geometry = ensure_prepared_geometry(&mut state).expect("retained geometry");
        assert_eq!(geometry.animation_sample_time().milliseconds, 0.0);
        assert_eq!(geometry.document_rect(box_node).unwrap().width, 40.0);
        assert_eq!(geometry.layout().styles[&box_node].opacity, Some(0.0));

        let exact = ensure_prepared_render(&mut state).expect("exact sampled style");
        assert_eq!(exact.animation_sample_time().milliseconds, 500.0);
        let opacity = exact.layout().styles[&box_node].opacity.unwrap();
        assert!((opacity - 0.5).abs() < 0.01, "exact opacity was {opacity}");
        assert_eq!(exact.document_rect(box_node).unwrap().width, 40.0);
    }

    #[cfg(feature = "render")]
    #[test]
    fn geometry_consumer_materializes_geometry_animation_sample() {
        let dom = parse_html(
            r#"<style>
                @keyframes grow { from { width:20px } to { width:100px } }
                #box { height:20px;animation:grow 1000ms linear both }
            </style><div id="box"></div>"#,
        );
        let box_node = dom.get_element_by_id("box").unwrap();
        let mut state = ObscuraState::new();
        state.dom = Some(dom);
        state.animation_sample = obscura_render::AnimationSample::document(0.0);
        ensure_prepared_render(&mut state).expect("initial render");

        state.animation_sample = obscura_render::AnimationSample::document(500.0);
        let geometry = ensure_prepared_geometry(&mut state).expect("sampled geometry");
        assert_eq!(geometry.animation_sample_time().milliseconds, 500.0);
        let width = geometry.document_rect(box_node).unwrap().width;
        assert!((width - 60.0).abs() < 0.1, "sampled width was {width}");
    }
}

#[cfg(feature = "browser")]
pub fn validate_fetch_url(url: &url::Url, allow_private_network: bool) -> Result<(), String> {
    let scheme = url.scheme();
    // file:// is denied by default here, matching Page.navigate /
    // Target.createTarget (which gate it behind --allow-file-access). The
    // transports cannot fetch file:// anyway, so a page never reaches the
    // filesystem through fetch()/XHR.
    if scheme != "http" && scheme != "https" {
        return Err(format!(
            "Forbidden URL scheme '{}' - only http and https are allowed",
            scheme
        ));
    }

    if allow_private_network || obscura_net::env_allows_private_network() {
        return Ok(());
    }

    if let Some(host) = url.host() {
        match host {
            url::Host::Ipv4(ip) => {
                if obscura_net::is_forbidden_ip(std::net::IpAddr::V4(ip)) {
                    return Err(format!(
                        "Access to private/internal IP address {} is not allowed",
                        ip
                    ));
                }
            }
            url::Host::Ipv6(ip) => {
                if obscura_net::is_forbidden_ip(std::net::IpAddr::V6(ip)) {
                    return Err(format!(
                        "Access to private/internal IPv6 address {} is not allowed",
                        ip
                    ));
                }
            }
            url::Host::Domain(domain) => {
                let lower_domain = domain.to_lowercase();
                if lower_domain == "localhost"
                    || lower_domain.ends_with(".localhost")
                    || lower_domain == "127.0.0.1"
                    || lower_domain == "::1"
                {
                    return Err(format!(
                        "Access to localhost domain '{}' is not allowed",
                        domain
                    ));
                }
            }
        }
    }

    Ok(())
}

#[cfg(feature = "browser")]
#[op2]
#[string]
fn op_get_cookies(scope: &mut v8::PinScope, state: &OpState) -> String {
    let gs = realm_state(scope, state);
    let gs = gs.borrow();
    let jar = match &gs.cookie_jar {
        Some(j) => j,
        None => return String::new(),
    };
    let url = match url::Url::parse(&gs.url) {
        Ok(u) => u,
        Err(_) => return String::new(),
    };
    jar.get_js_visible_cookies(&url)
}

/// Origin of the calling realm's document. A cross-origin frame must land in
/// its own origin's bucket rather than the top document's, so this resolves the
/// realm that made the call instead of reading page state directly.
fn storage_origin(state: &ObscuraState) -> std::cell::Ref<'_, str> {
    let cache = state.storage_origin_cache.borrow();
    // Document identity can change without rebuilding the realm.
    if cache.url == state.url && cache.inherited_origin == state.inherited_origin {
        return std::cell::Ref::map(cache, |cache| cache.origin.as_str());
    }
    drop(cache);
    let mut cache = state.storage_origin_cache.borrow_mut();
    cache.url.clone_from(&state.url);
    cache.inherited_origin.clone_from(&state.inherited_origin);
    cache.origin = state.inherited_origin.clone().unwrap_or_else(|| {
        url::Url::parse(&state.url)
            .map(|url| if url.scheme() == "file" { "file://".to_string() }
                else { url.origin().ascii_serialization() })
            .unwrap_or_else(|_| "null".to_string())
    });
    drop(cache);
    std::cell::Ref::map(state.storage_origin_cache.borrow(), |cache| cache.origin.as_str())
}

#[cfg(feature = "browser")]
#[op2(fast)]
fn op_storage_access(scope: &mut v8::PinScope, state: &OpState) -> bool {
    let gs = realm_state(scope, state);
    let gs = gs.borrow();
    let origin = storage_origin(&gs);
    &*origin != "null"
}

#[cfg(feature = "browser")]
#[op2]
#[string]
fn op_indexed_db(scope: &mut v8::PinScope, state: &OpState, #[string] action: &str, #[string] payload: &str) -> String {
    if payload.len() > 24 * 1024 * 1024 { return "{\"error\":\"QuotaExceededError\"}".into(); }
    let gs = realm_state(scope, state);
    let mut gs = gs.borrow_mut();
    if gs.indexed_db_owner.is_none() {
        gs.indexed_db_owner = Some(crate::indexed_db::IndexedDbOwner::new(gs.indexed_db.clone()));
    }
    let origin = storage_origin(&gs);
    let result = serde_json::from_str(payload).map(|data|
        gs.indexed_db_owner.as_ref().map(|owner| if action == "notices" {
            serde_json::json!(owner.take_notices())
        } else { owner.command(&origin, action, data) }).unwrap_or_default())
        .unwrap_or_else(|_| serde_json::json!({"error":"DataError"}));
    result.to_string()
}

#[cfg(feature = "browser")]
#[op2(fast)]
#[number]
fn op_indexed_db_task(state: &OpState) -> u64 {
    state.borrow::<SharedState>().borrow().animation_task_generation
}

#[cfg(feature = "browser")]
fn origin_storage_command(
    storage: &Option<Arc<OriginStorage>>,
    origin: &str,
    command: &str,
    key: &str,
    value: &str,
) -> String {
    if origin == "null" { return "{\"error\":\"SecurityError\"}".to_string(); }
    let Some(storage) = storage else {
        return "null".to_string();
    };

    match command {
        "access" => "true".to_string(),
        "length" => storage.len(origin).to_string(),
        "key" => serde_json::to_string(&key.parse::<usize>().ok().and_then(|index| storage.key(origin, index)))
            .unwrap_or_else(|_| "null".to_string()),
        "snapshot" => serde_json::to_string(&storage.snapshot(origin))
            .unwrap_or_else(|_| "[]".to_string()),
        "get" => serde_json::to_string(&storage.get(origin, key))
            .unwrap_or_else(|_| "null".to_string()),
        "set" => storage.set(origin, key.to_string(), value.to_string()).to_string(),
        "remove" => {
            storage.remove(origin, key);
            "true".to_string()
        }
        "clear" => {
            storage.clear(origin);
            "true".to_string()
        }
        _ => "null".to_string(),
    }
}

/// `localStorage` backend. Returns JSON: an array of `[key, value]` pairs for
/// "snapshot", a string or null for "get", and a boolean for the mutations so
/// the shim can raise `QuotaExceededError` exactly where a browser would.
#[cfg(feature = "browser")]
#[op2]
#[string]
fn op_local_storage(
    scope: &mut v8::PinScope,
    state: &OpState,
    #[string] command: &str,
    #[string] key: &str,
    #[string] value: &str,
) -> String {
    let gs = realm_state(scope, state);
    let gs = gs.borrow();
    let origin = storage_origin(&gs);
    origin_storage_command(
        &gs.local_storage,
        &origin,
        command,
        key,
        value,
    )
}

/// `sessionStorage` backend, page-scoped in exactly the same way.
#[cfg(feature = "browser")]
#[op2]
#[string]
fn op_session_storage(
    scope: &mut v8::PinScope,
    state: &OpState,
    #[string] command: &str,
    #[string] key: &str,
    #[string] value: &str,
) -> String {
    let gs = realm_state(scope, state);
    let gs = gs.borrow();
    let origin = storage_origin(&gs);
    origin_storage_command(
        &gs.session_storage,
        &origin,
        command,
        key,
        value,
    )
}

#[cfg(feature = "browser")]
#[op2(fast)]
fn op_set_cookie(scope: &mut v8::PinScope, state: &OpState, #[string] cookie_str: &str) {
    let gs = realm_state(scope, state);
    let gs = gs.borrow();
    let jar = match &gs.cookie_jar {
        Some(j) => j,
        None => return,
    };
    let url = match url::Url::parse(&gs.url) {
        Ok(u) => u,
        Err(_) => return,
    };
    jar.set_cookie_from_js(cookie_str, &url);
}

#[derive(Debug, Clone, Default)]
pub struct SessionHistory {
    pub urls: Vec<String>,
    pub document_start: usize,
    pub current: usize,
}

fn navigation_state(state: &OpState, frame_id: u32) -> Option<SharedState> {
    if frame_id == 0 { return Some(state.borrow::<SharedState>().clone()); }
    state.try_borrow::<Rc<RefCell<RealmStates>>>()?.borrow().by_frame_id(frame_id)
}

/// `"documentStart,current,length"` of the session history; length is 0 when
/// this realm has none.
#[cfg(feature = "browser")]
#[op2]
#[string]
fn op_session_history(state: &OpState, frame_id: u32) -> String {
    let Some(gs) = navigation_state(state, frame_id) else { return "0,0,0".into(); };
    let gs = gs.borrow();
    let history = &gs.session_history;
    format!("{},{},{}", history.document_start, history.current, history.urls.len())
}

/// Queue a traversal to another document's session history entry. Returns
/// false when the index is out of range.
#[cfg(feature = "browser")]
#[op2(fast)]
fn op_history_traverse(state: &OpState, index: u32, frame_id: u32) -> bool {
    let Some(gs) = navigation_state(state, frame_id) else { return false; };
    let mut gs = gs.borrow_mut();
    let index = index as usize;
    let Some(url) = gs.session_history.urls.get(index).cloned() else {
        return false;
    };
    gs.pending_navigation = Some(PendingNavigation {
        url, method: "GET".into(), body: Vec::new(), content_type: None,
    });
    gs.pending_history_traversal = Some(index);
    true
}

// A frame that navigates itself must not move the top document. Recording the
// navigation against the realm that owns the Location object keeps it inside
// that frame, also when another realm calls it: the page can run
// `iframe.contentWindow.location.replace(url)`, and the running context is
// then the page's, not the frame's (see `frame_state`).
#[cfg(feature = "browser")]
#[op2(fast)]
fn op_navigate(
    state: &OpState,
    #[string] url: &str,
    #[string] method: &str,
    #[string] body: &str,
    frame_id: u32,
) {
    let Some(gs) = navigation_state(state, frame_id) else { return; };
    let mut gs = gs.borrow_mut();
    // Only queue the navigation — do NOT change the realm URL here. The URL is
    // updated on commit via `set_url` once the navigation is actually performed.
    // Moving it early let synchronous JS run between two navigations read and
    // write another origin's cookies through document.cookie, whose ops derive
    // the cookie domain from this URL (SOP bypass, #940).
    gs.pending_navigation = Some(PendingNavigation {
        url: url.into(), method: method.into(), body: body.as_bytes().to_vec(), content_type: None,
    });
}

#[cfg(feature = "browser")]
#[op2]
fn op_navigate_post(
    state: &OpState,
    #[string] url: &str,
    #[buffer] body: JsBuffer,
    #[string] content_type: &str,
    frame_id: u32,
) -> bool {
    // Frame navigations currently re-enter author-observable parent JavaScript.
    if frame_id != 0 { return false; }
    let Some(gs) = navigation_state(state, frame_id) else { return false; };
    gs.borrow_mut().pending_navigation = Some(PendingNavigation {
        url: url.into(), method: "POST".into(), body: body.to_vec(),
        content_type: Some(content_type.into()),
    });
    true
}

#[cfg(feature = "browser")]
fn frame_message_queue_entry_limit() -> usize {
    std::env::var("OBSCURA_FRAME_MESSAGE_QUEUE_ENTRIES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4096)
}

#[cfg(feature = "browser")]
fn frame_message_queue_byte_limit() -> usize {
    std::env::var("OBSCURA_FRAME_MESSAGE_QUEUE_BYTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8 * 1024 * 1024)
}

// Queues one postMessage for another realm. Always on the page's state, never
// the caller's: the Page drains a single queue, and a message sent by a nested
// frame would otherwise sit in that frame's own state and never be looked at.
//
// The queue is capped. Script can post in a synchronous loop while the host
// only drains between event loop turns, and this buffer lives on the process
// heap rather than V8's, so an unbounded queue would let a page grow memory
// without bound in the one place the heap-limit guard cannot see. Over the cap
// the newest message is dropped, keeping the earlier traffic that a widget
// handshake actually depends on.
#[cfg(feature = "browser")]
#[op2(fast)]
fn op_post_frame_message(
    scope: &mut v8::PinScope,
    state: &OpState,
    target_frame_id: u32,
    #[string] target_origin: &str,
    #[string] data_json: &str,
) -> bool {
    let source = realm_state(scope, state);
    let source = source.borrow();
    let source_frame_id = source.frame_id;
    if source_frame_id == 0 && target_frame_id == 0 {
        return false; // The page's self-post uses its existing local task queue.
    }
    let origin = source.inherited_origin.clone().unwrap_or_else(|| {
        url::Url::parse(&source.url).map(|url| url.origin().ascii_serialization())
            .unwrap_or_else(|_| "null".to_string())
    });
    drop(source);
    let source_context_id = state.borrow::<Rc<RefCell<RealmStates>>>().borrow()
        .context_for_frame(source_frame_id);
    let gs = state.borrow::<SharedState>().clone();
    let mut gs = gs.borrow_mut();
    let over_entries = gs.pending_frame_messages.len() >= frame_message_queue_entry_limit();
    let over_bytes = gs
        .pending_frame_message_bytes
        .saturating_add(data_json.len())
        > frame_message_queue_byte_limit();
    if over_entries || over_bytes {
        tracing::warn!(
            "dropping a postMessage for frame {}: {} already queued, {} bytes",
            target_frame_id,
            gs.pending_frame_messages.len(),
            gs.pending_frame_message_bytes,
        );
        return true;
    }
    gs.pending_frame_message_bytes = gs
        .pending_frame_message_bytes
        .saturating_add(data_json.len());
    gs.pending_frame_messages.push(PendingFrameMessage {
        target_frame_id,
        source_frame_id,
        source_context_id,
        origin,
        target_origin: target_origin.to_string(),
        data_json: data_json.to_string(),
        port_transfer_id: 0,
        port_transfers: None,
    });
    true
}

// The ordinary postMessage op stays fast. This path runs only when a message
// transfers ports, retaining their state until the receiving realm adopts it.
#[cfg(feature = "browser")]
#[op2(nofast)]
fn op_post_frame_message_with_ports(
    scope: &mut v8::PinScope,
    state: &OpState,
    target_frame_id: u32,
    #[string] target_origin: &str,
    #[string] data_json: &str,
    states: v8::Local<v8::Array>,
) -> u32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let source = realm_state(scope, state);
        let source = source.borrow();
        let source_frame_id = source.frame_id;
        let origin = source.inherited_origin.clone().unwrap_or_else(|| {
            url::Url::parse(&source.url).map(|url| url.origin().ascii_serialization())
                .unwrap_or_else(|_| "null".to_string())
        });
        drop(source);
        let source_context_id = state.borrow::<Rc<RefCell<RealmStates>>>().borrow()
            .context_for_frame(source_frame_id);
        let gs = state.borrow::<SharedState>().clone();
        let mut gs = gs.borrow_mut();
        if states.length() == 0 || states.length() > 4096
            || gs.pending_frame_messages.len() >= frame_message_queue_entry_limit()
            || gs.pending_frame_message_bytes.saturating_add(data_json.len()) > frame_message_queue_byte_limit()
        {
            return 0;
        }
        let mut values = Vec::with_capacity(states.length() as usize);
        for index in 0..states.length() {
            let Some(value) = states.get_index(scope, index) else { return 0 };
            values.push(v8::Global::new(scope, value));
        }
        let registry = gs.pending_port_transfers.get_or_insert_with(||
            Rc::new(RefCell::new(PortTransferRegistry::new()))).clone();
        let Some(id) = gs.next_port_transfer_id.checked_add(1) else { return 0 };
        gs.next_port_transfer_id = id;
        registry.borrow_mut().insert(id, PortTransferRecord {
            target_frame_id,
            target_origin: target_origin.to_string(),
            source_origin: origin.clone(),
            values,
        });
        gs.pending_frame_message_bytes = gs.pending_frame_message_bytes.saturating_add(data_json.len());
        gs.pending_frame_messages.push(PendingFrameMessage {
            target_frame_id,
            source_frame_id,
            source_context_id,
            origin,
            target_origin: target_origin.to_string(),
            data_json: data_json.to_string(),
            port_transfer_id: id,
            port_transfers: Some(registry),
        });
        id
    })).unwrap_or(0)
}

#[cfg(feature = "browser")]
#[op2]
fn op_take_frame_ports<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    state: &OpState,
    transfer_id: u32,
) -> v8::Local<'s, v8::Array> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let target = realm_state(scope, state);
        let target = target.borrow();
        let target_frame_id = target.frame_id;
        let receiver_origin = target.inherited_origin.clone().unwrap_or_else(|| {
            url::Url::parse(&target.url).map(|url| url.origin().ascii_serialization())
                .unwrap_or_else(|_| "null".to_string())
        });
        drop(target);
        let gs = state.borrow::<SharedState>().clone();
        let registry = gs.borrow().pending_port_transfers.clone();
        let values = registry.and_then(|registry| {
            let mut registry = registry.borrow_mut();
            let record = registry.get(&transfer_id)?;
            let allowed_origin = match record.target_origin.as_str() {
                "" | "*" => true,
                "/" => receiver_origin == record.source_origin,
                target_origin => {
                    let expected = url::Url::parse(target_origin)
                        .map(|url| url.origin().ascii_serialization())
                        .unwrap_or_else(|_| target_origin.to_string());
                    receiver_origin == expected
                }
            };
            if record.target_frame_id != target_frame_id || !allowed_origin { return None; }
            registry.remove(&transfer_id).map(|record| record.values)
        }).unwrap_or_default();
        let result = v8::Array::new(scope, values.len() as i32);
        for (index, value) in values.iter().enumerate() {
            let local = v8::Local::new(scope, value);
            result.set_index(scope, index as u32, local);
        }
        result
    })).unwrap_or_else(|_| v8::Array::new(scope, 0))
}

#[cfg(feature = "browser")]
#[op2(fast)]
fn op_frame_port_transfer_pending(state: &OpState, transfer_id: u32) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let gs = state.borrow::<SharedState>().clone();
        let registry = gs.borrow().pending_port_transfers.clone();
        registry.is_some_and(|registry| registry.borrow().contains_key(&transfer_id))
    })).unwrap_or(false)
}

/// Resolves after `millis`, as the timer source for child frame realms.
///
/// deno_core's own timer queue is not usable from a frame: `op_timer_queue`
/// resolves per-context state that only a deno_core-created context carries,
/// and a snapshot-restored realm has none. This resolves an ordinary promise
/// instead, and V8 reports the frame as the microtask context, so the ops a
/// timer callback makes still find the frame's own document.
#[op2]
async fn op_sleep(state: Rc<RefCell<OpState>>, #[number] millis: u64, frame_id: Option<u32>) -> bool {
    let sleep = tokio::time::sleep(std::time::Duration::from_millis(millis));
    let frame_id = frame_id.unwrap_or(0);
    if frame_id == 0 { sleep.await; return true; }
    let cancel = {
        let state = state.borrow();
        let registry = state.borrow::<Rc<RefCell<RealmStates>>>().borrow();
        registry.cancel_inactive_frame_timers();
        registry.frame_timers.get(&frame_id).map(|timers| timers.cancel.clone())
    };
    let Some(cancel) = cancel else { return false };
    sleep.or_cancel(cancel).await.is_ok()
}

#[cfg(feature = "browser")]
const MAX_PENDING_FRAME_DOCUMENTS: usize = 64;
#[cfg(feature = "browser")]
const MAX_PENDING_FRAME_BYTES: usize = 32 * 1024 * 1024;

// Hands a fetched frame document to the host and returns the id the frame will
// have. The realm itself is built later, by whoever owns the runtime. A zero
// id means the bounded native queue refused the document.
#[cfg(feature = "browser")]
#[op2(fast)]
fn op_frame_document_ready(
    scope: &mut v8::PinScope,
    state: &OpState,
    #[string] url: &str,
    #[string] html: &str,
    #[string] last_modified: &str,
    #[number] viewport_width: u64,
    #[number] viewport_height: u64,
    owner_node: u32,
    svg: bool,
) -> u32 {
    // Whoever called this is the new frame's parent, which is how a frame
    // nested two deep gets `parent` pointing at the frame above it rather than
    // at the page.
    let parent = realm_state(scope, state);
    let parent_frame_id = parent.borrow().frame_id;
    let gs = state.borrow::<SharedState>().clone();
    let mut gs = gs.borrow_mut();
    let bytes = url.len().saturating_add(html.len()).saturating_add(last_modified.len());
    if gs.pending_frames.len() >= MAX_PENDING_FRAME_DOCUMENTS
        || gs.pending_frame_bytes.saturating_add(bytes) > MAX_PENDING_FRAME_BYTES
    {
        tracing::warn!(
            "dropping frame document: {} pending documents, {} bytes",
            gs.pending_frames.len(),
            gs.pending_frame_bytes,
        );
        return 0;
    }
    let Some(frame_id) = gs.frame_id_counter.checked_add(1) else {
        tracing::warn!("frame id space exhausted");
        return 0;
    };
    gs.frame_id_counter = frame_id;
    gs.pending_frame_bytes = gs.pending_frame_bytes.saturating_add(bytes);
    gs.pending_frames.push(PendingFrame {
        svg,
        frame_id,
        url: url.to_string(),
        html: html.to_string(),
        last_modified: (!last_modified.is_empty()).then(|| last_modified.to_string()),
        viewport_width,
        viewport_height,
        parent_frame_id,
    });
    drop(gs);
    state.borrow::<Rc<RefCell<RealmStates>>>().borrow_mut()
        .own_frame(frame_id, &parent, NodeId::new(owner_node));
    frame_id
}

// deno_core owns the context-state and module-map slots. Store traced V8 values
// after them, not Global handles that would keep the context alive after detach.
const DOCUMENT_MEMBERS_SLOT: i32 = deno_core::MODULE_MAP_SLOT_INDEX + 1;
const DOCUMENT_OWNER_SLOT: i32 = DOCUMENT_MEMBERS_SLOT + 1;

#[op2(nofast)]
fn op_register_document_realm(
    scope: &mut v8::PinScope,
    members: v8::Local<v8::Object>,
    frame_id: u32,
) {
    if let Some(context) = members.get_creation_context(scope) {
        context.set_embedder_data(DOCUMENT_MEMBERS_SLOT, members.into());
        let id = v8::Integer::new_from_unsigned(scope, frame_id);
        context.set_embedder_data(DOCUMENT_OWNER_SLOT, id.into());
        if context != scope.get_current_context() {
            // Frame contexts own no Rust typed slots. Discard the empty annex
            // created by these setters while the isolate is alive (#1161).
            // Traced native embedder fields remain intact; deno_core cleans up
            // the main context's annex itself. The shared op runs in main, so
            // compare native identity, not the script-provided frame id.
            context.clear_all_slots();
        }
    }
}

/// Resolve a borrowed document member from the receiver's creation realm, not
/// its public prototype, which a membrane is allowed to replace.
pub(crate) fn document_realm<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    receiver: v8::Local<'s, v8::Object>,
) -> Option<(u32, v8::Local<'s, v8::Object>)> {
    let context = receiver.get_creation_context(scope)?;
    let owner = context.get_embedder_data(scope, DOCUMENT_OWNER_SLOT)?.uint32_value(scope)?;
    let members = context.get_embedder_data(scope, DOCUMENT_MEMBERS_SLOT)?.to_object(scope)?;
    Some((owner, members))
}

fn select_index_callback<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    object: v8::Local<'_, v8::Object>,
    data: v8::Local<'_, v8::Value>,
    field: u32,
    args: &[v8::Local<'s, v8::Value>],
) -> Option<v8::Local<'s, v8::Value>> {
    let data = v8::Local::new(scope, data);
    let callback = v8::Local::<v8::Array>::try_from(data).ok()
        .and_then(|values| values.get_index(scope, field))
        .and_then(|value| v8::Local::<v8::Function>::try_from(value).ok());
    let Some(callback) = callback else {
        if let Some(message) = v8::String::new(scope, "Invalid native select") {
            let error = v8::Exception::type_error(scope, message);
            scope.throw_exception(error);
        }
        return None;
    };
    callback.call(scope, object.into(), args)
}

fn select_index_values<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    object: v8::Local<'_, v8::Object>,
    data: v8::Local<'_, v8::Value>,
) -> Option<v8::Local<'s, v8::Array>> {
    let value = select_index_callback(scope, object, data, 0, &[])?;
    if let Ok(values) = v8::Local::<v8::Array>::try_from(value) { return Some(values); }
    if let Some(message) = v8::String::new(scope, "Invalid native select options") {
        let error = v8::Exception::type_error(scope, message);
        scope.throw_exception(error);
    }
    None
}

fn select_allocator(
    scope: &mut v8::PinScope,
    args: v8::FunctionCallbackArguments,
    _rv: v8::ReturnValue,
) {
    if args.is_construct_call() { return; }
    if let Some(message) = v8::String::new(scope, "Illegal constructor") {
        let error = v8::Exception::type_error(scope, message);
        scope.throw_exception(error);
    }
}

#[op2(reentrant)]
fn op_create_select_allocator<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    prototype: v8::Local<'s, v8::Object>,
    refresh: v8::Local<'s, v8::Function>,
    setter: v8::Local<'s, v8::Function>,
) -> Result<v8::Local<'s, v8::Function>, deno_error::JsErrorBox> {
    let context = prototype.get_creation_context(scope)
        .ok_or_else(|| deno_error::JsErrorBox::type_error("Invalid select creation realm"))?;
    let scope = &mut v8::ContextScope::new(scope, context);
    let key = v8::String::new(scope, "_localId")
        .ok_or_else(|| deno_error::JsErrorBox::generic("Could not create select node key"))?;
    let data = v8::Array::new_with_elements(scope, &[refresh.into(), setter.into()]);
    let constructor = v8::FunctionTemplate::builder(select_allocator).build(scope);
    let template = constructor.instance_template(scope);
    let empty_nid = v8::Integer::new(scope, 0);
    template.set(key.into(), empty_nid.into());
    template.set_indexed_property_handler(v8::IndexedPropertyHandlerConfiguration::new().data(data.into())
        .getter(|scope: &mut v8::PinScope, index: u32,
            args: v8::PropertyCallbackArguments, mut rv: v8::ReturnValue<v8::Value>| {
            let Some(values) = select_index_values(scope, args.holder(), args.data()) else { return v8::Intercepted::kYes };
            if index >= values.length() { return v8::Intercepted::kNo; }
            if let Some(value) = values.get_index(scope, index) { rv.set(value); }
            v8::Intercepted::kYes
        })
        .setter(|scope: &mut v8::PinScope, index: u32, value: v8::Local<v8::Value>,
            args: v8::PropertyCallbackArguments, mut rv: v8::ReturnValue<()>| {
            let value = v8::Local::new(scope, value);
            let index = v8::Integer::new_from_unsigned(scope, index);
            if select_index_callback(scope, args.holder(), args.data(), 1, &[index.into(), value]).is_some() {
                rv.set_bool(true);
            }
            v8::Intercepted::kYes
        })
        .query(|scope: &mut v8::PinScope, index: u32,
            args: v8::PropertyCallbackArguments, mut rv: v8::ReturnValue<v8::Integer>| {
            let Some(values) = select_index_values(scope, args.holder(), args.data()) else { return v8::Intercepted::kYes };
            if index >= values.length() { return v8::Intercepted::kNo; }
            rv.set_int32(0);
            v8::Intercepted::kYes
        })
        .definer(|scope: &mut v8::PinScope, index: u32, descriptor: &v8::PropertyDescriptor,
            args: v8::PropertyCallbackArguments, mut rv: v8::ReturnValue<()>| {
            if descriptor.has_get() || descriptor.has_set() {
                rv.set_bool(true);
                return v8::Intercepted::kYes;
            }
            let value = if descriptor.has_value() { descriptor.value() } else { v8::undefined(scope).into() };
            let value = v8::Local::new(scope, value);
            let index = v8::Integer::new_from_unsigned(scope, index);
            if select_index_callback(scope, args.holder(), args.data(), 1, &[index.into(), value]).is_some() {
                rv.set_bool(true);
            }
            v8::Intercepted::kYes
        })
        .deleter(|scope: &mut v8::PinScope, index: u32,
            args: v8::PropertyCallbackArguments, mut rv: v8::ReturnValue<v8::Boolean>| {
            let Some(values) = select_index_values(scope, args.holder(), args.data()) else { return v8::Intercepted::kYes };
            let allowed = index >= values.length();
            if !allowed && args.should_throw_on_error() {
                if let Some(message) = v8::String::new(scope, "Cannot delete a supported select index") {
                    let error = v8::Exception::type_error(scope, message);
                    scope.throw_exception(error);
                }
            }
            rv.set_bool(allowed);
            v8::Intercepted::kYes
        })
        .enumerator(|scope: &mut v8::PinScope,
            args: v8::PropertyCallbackArguments, mut rv: v8::ReturnValue<v8::Array>| {
            if let Some(values) = select_index_values(scope, args.holder(), args.data()) {
                let keys: Vec<v8::Local<v8::Value>> = (0..values.length())
                    .map(|index| v8::Integer::new_from_unsigned(scope, index).into()).collect();
                rv.set(v8::Array::new_with_elements(scope, &keys));
            }
        }));
    let constructor = constructor.get_function(scope)
        .ok_or_else(|| deno_error::JsErrorBox::generic("Could not create native select constructor"))?;
    let key = v8::String::new(scope, "prototype")
        .ok_or_else(|| deno_error::JsErrorBox::generic("Could not create select prototype key"))?;
    if constructor.set(scope, key.into(), prototype.into()) != Some(true) {
        return Err(deno_error::JsErrorBox::generic("Could not initialize native select prototype"));
    }
    Ok(constructor)
}

#[op2]
fn op_document_realm_member<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    receiver: v8::Local<'s, v8::Object>,
    #[string] name: &str,
    caller_frame_id: u32,
) -> v8::Local<'s, v8::Value> {
    let member = (|| {
        let (owner, members) = document_realm(scope, receiver)?;
        if owner == caller_frame_id { return None; }
        let key = v8::String::new(scope, name)?;
        let value = members.get(scope, key.into())?;
        value.is_function().then_some(value)
    })();
    member.unwrap_or_else(|| v8::undefined(scope).into())
}

#[cfg(feature = "browser")]
#[op2(nofast, reentrant)]
fn op_relay_initial_frame_message<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>,
    target_window: v8::Local<'s, v8::Object>,
    target_frame_id: u32,
    data: v8::Local<'s, v8::Value>,
    target_origin: v8::Local<'s, v8::Value>,
    transfer: v8::Local<'s, v8::Value>,
) -> bool {
    let Some(target_context) = target_window.get_creation_context(scope) else { return false };
    let entered = scope.get_entered_or_microtask_context();
    if entered == target_context { return false; }
    let owner = target_context.get_embedder_data(scope, DOCUMENT_OWNER_SLOT)
        .and_then(|value| value.uint32_value(scope));
    if owner != Some(target_frame_id) { return false; }
    let sender = entered.get_embedder_data(scope, DOCUMENT_MEMBERS_SLOT)
        .and_then(|value| value.to_object(scope))
        .and_then(|members| v8::String::new(scope, "sendFrameMessage")
            .and_then(|key| members.get(scope, key.into())))
        .and_then(|value| v8::Local::<v8::Function>::try_from(value).ok());
    if let Some(sender) = sender {
        let target = v8::Integer::new_from_unsigned(scope, target_frame_id);
        let receiver = entered.global(scope);
        let _ = sender.call(scope, receiver.into(), &[target.into(), data, target_origin, transfer]);
    } else if let Some(message) = v8::String::new(scope, "The sender realm is no longer available") {
        scope.throw_exception(v8::Exception::type_error(scope, message));
    }
    true
}

/// Limit live contexts and DOM trees, including initial realms awaiting Page
/// adoption. Synchronous and fetched frames share the same per-page budget.
pub fn max_live_frames() -> usize {
    std::env::var("OBSCURA_MAX_LIVE_FRAMES").ok()
        .and_then(|value| value.parse().ok()).unwrap_or(64)
}

/// Initial blank and srcdoc documents share their creator's realm setup.
/// reentrant: the initialize callback synchronously bootstraps the child
/// frame and invokes other ops (e.g. op_dom); without this flag deno_core's
/// re-entrancy check aborts the whole process.
#[cfg(feature = "browser")]
#[op2(reentrant)]
fn op_initial_frame(
    scope: &mut v8::PinScope,
    state: &OpState,
    parent_frame_id: u32,
    initialize: v8::Local<v8::Function>,
    owner_node: u32,
    width: u32,
    height: u32,
    #[string] srcdoc: Option<String>,
) -> u32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let registry = state.borrow::<Rc<RefCell<RealmStates>>>().clone();
        let page = state.borrow::<SharedState>().clone();
        let parent_state = frame_state(state, parent_frame_id);
        let frame_url = if srcdoc.is_some() { "about:srcdoc" } else { "about:blank" };
        let bytes = frame_url.len().saturating_add(srcdoc.as_ref().map_or(0, String::len));
        if registry.borrow().live_count() >= max_live_frames()
            || page.borrow().pending_frames.len() >= MAX_PENDING_FRAME_DOCUMENTS
            || page.borrow().pending_frame_bytes.saturating_add(bytes) > MAX_PENDING_FRAME_BYTES
        {
            return 0;
        }
        let Some(frame_id) = page.borrow().frame_id_counter.checked_add(1) else { return 0 };
        page.borrow_mut().frame_id_counter = frame_id;
        let Some(parent_context) = initialize.get_creation_context(scope) else { return 0 };
        let main_context = scope.get_current_context();
        let Some(context) = v8::Context::from_snapshot(scope, 1, Default::default())
            .or_else(|| v8::Context::from_snapshot(scope, 0, Default::default()))
        else { return 0 };
        // Same borrowed deno_core slots as fetched frame realms. Child contexts
        // must not own or free these pointers.
        unsafe {
            for index in [deno_core::CONTEXT_STATE_SLOT_INDEX, deno_core::MODULE_MAP_SLOT_INDEX] {
                let pointer = main_context.get_aligned_pointer_from_embedder_data(index);
                context.set_aligned_pointer_in_embedder_data(index, pointer);
            }
        }
        context.clear_all_slots();
        context.set_security_token(parent_context.get_security_token(scope));
        let mut child = ObscuraState::new();
        #[cfg(feature = "render")]
        child.set_viewport(f64::from(width), f64::from(height));
        let opaque;
        {
            let parent = parent_state.borrow();
            let sandbox = srcdoc.as_ref().and_then(|_| parent.dom.as_ref())
                .and_then(|dom| dom.with_node(NodeId::new(owner_node), |node|
                    node.get_attribute("sandbox").map(str::to_owned)).flatten());
            opaque = parent.sandbox_opaque_origin || sandbox.as_deref().is_some_and(|value|
                !value.split_ascii_whitespace().any(|token| token.eq_ignore_ascii_case("allow-same-origin")));
            child.sandbox_opaque_origin = opaque;
            child.url = frame_url.to_string();
            child.frame_id = frame_id;
            child.parent_frame_id = parent_frame_id;
            child.about_base_url = document_base_url(&parent);
            child.scripting_enabled = parent.scripting_enabled && sandbox.as_deref().is_none_or(|value|
                value.split_ascii_whitespace().any(|token| token.eq_ignore_ascii_case("allow-scripts")));
            child.dom = Some(if let Some(html) = srcdoc.as_deref() {
                obscura_dom::parse_srcdoc(html, child.scripting_enabled)
            } else {
                obscura_dom::parse_html("<html><head></head><body></body></html>")
            });
            child.inherited_origin = Some(if opaque { "null".to_string() } else {
                parent.inherited_origin.clone().unwrap_or_else(|| {
                url::Url::parse(&parent.url).map(|url| url.origin().ascii_serialization())
                    .unwrap_or_else(|_| "null".to_string())
                })
            });
            child.inherit_resources(&parent);
        }
        let handle = v8::Global::new(scope, context);
        registry.borrow_mut().own_frame(frame_id, &parent_state, NodeId::new(owner_node));
        registry.borrow_mut().register(handle.clone(), frame_id, Rc::new(RefCell::new(child)));
        let window = context.global(scope);
        {
            // A nested sandbox may have a different token from the main
            // context that owns this op. Read the handoff in the new realm.
            let scope = &mut v8::ContextScope::new(scope, context);
            if crate::runtime::retain_host(scope, window).is_none() {
                registry.borrow_mut().forget(&handle);
                return 0;
            }
        }
        let id = v8::Integer::new_from_unsigned(scope, frame_id);
        let receiver = v8::undefined(scope);
        let opaque_value = v8::Boolean::new(scope, opaque);
        if initialize.call(scope, receiver.into(), &[window.into(), id.into(), opaque_value.into()]).is_none() {
            registry.borrow_mut().forget(&handle);
            return 0;
        }
        // Initialization needs the creator's token; author code must never
        // retain it when the sandbox requires an opaque origin.
        if opaque { context.use_default_security_token(); }
        let mut page = page.borrow_mut();
        page.pending_frame_bytes = page.pending_frame_bytes.saturating_add(bytes);
        page.pending_frames.push(PendingFrame {
            svg: false,
            frame_id,
            parent_frame_id,
            url: frame_url.to_string(),
            html: String::new(),
            last_modified: None,
            viewport_width: u64::from(width),
            viewport_height: u64::from(height),
        });
        frame_id
    })).unwrap_or(0)
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_resize_frame(state: &OpState, id: u32, width: u32, height: u32) -> bool {
    if id == 0 { return false; }
    let Some(frame) = posted_task_owner(state, id) else { return false; };
    let Ok(mut frame) = frame.try_borrow_mut() else { return false; };
    frame.set_viewport(f64::from(width), f64::from(height));
    true
}

/// Whether async host work can be scheduled without aborting the isolate.
///
/// Some low-level embedders intentionally execute a synchronous expression
/// without entering Tokio (for example, update scroll state and immediately
/// capture). deno_core's timer queue requires a reactor even to enqueue a
/// zero-delay timer, so the bootstrap uses this probe for its sync-only
/// compatibility path.
#[op2(fast)]
fn op_async_runtime_available() -> bool {
    tokio::runtime::Handle::try_current().is_ok()
}

/// Queue one browser posted-task delivery on deno_core's engine-local V8 task
/// spawner. It is safe to call from an async-op reaction and wakes the event
/// loop without Tokio's timer-wheel floor or another async-op registration.
#[op2]
fn op_posted_task(
    state: &OpState,
    frame_id: u32,
    #[scoped] callback: v8::Global<v8::Function>,
) -> f64 {
    let Some(owner) = posted_task_owner(state, frame_id) else {
        return INVALID_POSTED_TASK_GENERATION;
    };
    let Ok(owner_state) = owner.try_borrow() else {
        return INVALID_POSTED_TASK_GENERATION;
    };
    let document_generation = owner_state.document_generation;
    drop(owner_state);
    let owner = Rc::downgrade(&owner);
    let spawner = state.borrow::<deno_core::V8TaskSpawner>().clone();
    spawner.spawn(move |scope| {
        let current_generation = match posted_task_owner_status(&owner) {
            PostedTaskOwnerStatus::Gone | PostedTaskOwnerStatus::Busy => {
                INVALID_POSTED_TASK_GENERATION
            }
            PostedTaskOwnerStatus::Generation(generation) => generation as f64,
        };
        let callback = v8::Local::new(scope, callback);
        // The task spawner enters the page; frame callbacks need their own context.
        let Some(context) = callback.get_creation_context(scope) else { return; };
        let scope = &mut v8::ContextScope::new(scope, context);
        v8::tc_scope!(let scope, scope);
        let receiver = v8::undefined(scope).into();
        let current_generation = v8::Number::new(scope, current_generation);
        if callback
            .call(scope, receiver, &[current_generation.into()])
            .is_none()
        {
            let message = scope
                .exception()
                .map(|exception| exception.to_rust_string_lossy(scope))
                .unwrap_or_else(|| "execution terminated".to_string());
            tracing::warn!("posted-task delivery failed: {message}");
        }
    });
    document_generation as f64
}

const INVALID_POSTED_TASK_GENERATION: f64 = -1.0;

#[derive(Debug, PartialEq, Eq)]
enum PostedTaskOwnerStatus {
    Gone,
    Busy,
    Generation(u64),
}

fn posted_task_owner_status(owner: &std::rc::Weak<RefCell<ObscuraState>>) -> PostedTaskOwnerStatus {
    let Some(owner) = owner.upgrade() else {
        return PostedTaskOwnerStatus::Gone;
    };
    let Ok(owner) = owner.try_borrow() else {
        return PostedTaskOwnerStatus::Busy;
    };
    PostedTaskOwnerStatus::Generation(owner.document_generation)
}

#[op2(fast)]
fn op_posted_task_generation(state: &OpState, frame_id: u32) -> f64 {
    let Some(owner) = posted_task_owner(state, frame_id) else {
        return INVALID_POSTED_TASK_GENERATION;
    };
    let generation = owner
        .try_borrow()
        .map(|owner| owner.document_generation as f64)
        .unwrap_or(INVALID_POSTED_TASK_GENERATION);
    generation
}

fn posted_task_owner(state: &OpState, frame_id: u32) -> Option<SharedState> {
    if frame_id == 0 {
        return Some(state.borrow::<SharedState>().clone());
    }
    let registry = state.try_borrow::<Rc<RefCell<RealmStates>>>()?.clone();
    let registry = registry.try_borrow().ok()?;
    if registry.frame_timers_active(frame_id) != Some(true) { return None; }
    let owner = registry.by_frame_id(frame_id);
    owner
}

// Records a binding call from page JS. The CDP layer drains this queue
// after every dispatch and emits one `Runtime.bindingCalled` event per
// entry, that's how puppeteer's `page.exposeFunction` callbacks fire.
#[cfg(feature = "browser")]
#[op2(fast)]
fn op_binding_called(state: &OpState, #[string] name: &str, #[string] payload: &str) {
    let gs = state.borrow::<SharedState>().clone();
    let mut gs = gs.borrow_mut();
    gs.pending_binding_calls
        .push((name.to_string(), payload.to_string()));
}

/// Real WebCrypto `crypto.subtle.digest`. `algorithm` is the SubtleCrypto
/// algorithm name (`SHA-1` / `SHA-256` / `SHA-384` / `SHA-512`, plus the
/// FIPS 180-4 truncated variants `SHA-512/224` and `SHA-512/256`). The JS
/// shim validates the name; any other value is unreachable.
/// Returns the raw digest bytes so the JS shim can hand them back as an ArrayBuffer.
#[op2]
#[buffer]
fn op_subtle_digest(#[string] algorithm: &str, #[buffer] data: &[u8]) -> Vec<u8> {
    use sha1::Digest as _;
    let alg = algorithm.to_ascii_uppercase();
    match alg.as_str() {
        "SHA-1" => sha1::Sha1::digest(data).to_vec(),
        "SHA-256" => sha2::Sha256::digest(data).to_vec(),
        "SHA-384" => sha2::Sha384::digest(data).to_vec(),
        "SHA-512" => sha2::Sha512::digest(data).to_vec(),
        "SHA-512/224" => sha2::Sha512_224::digest(data).to_vec(),
        "SHA-512/256" => sha2::Sha512_256::digest(data).to_vec(),
        _ => vec![],
    }
}

/// Lazily mint an ECDSA certificate for a peer connection. Keep this op
/// panic-safe because it runs inside V8's FFI frame.
#[cfg(feature = "browser")]
#[op2]
#[string]
fn op_rtc_certificate() -> String {
    std::panic::catch_unwind(generate_rtc_certificate).ok().flatten().unwrap_or_default()
}

#[cfg(feature = "browser")]
fn generate_rtc_certificate() -> Option<String> {
    use sha2::Digest as _;
    let generated = rcgen::generate_simple_self_signed(Vec::<String>::new()).ok()?;
    let digest = sha2::Sha256::digest(generated.cert.der().as_ref());
    let fingerprint = digest.iter().map(|b| format!("{:02X}", b)).collect::<Vec<_>>().join(":");
    Some(serde_json::json!({
        "fingerprint": fingerprint,
        "certificate": BASE64.encode(generated.cert.der().as_ref()),
        "privateKey": BASE64.encode(generated.key_pair.serialize_der()),
    }).to_string())
}


// ---------------------------------------------------------------------------
// WebCrypto (crypto.subtle) secret-key primitives.
//
// These ops are stateless. The JS shim in bootstrap.js owns the CryptoKey
// objects and their raw key bytes; it hands the bytes plus normalized algorithm
// parameters to these ops for each operation. Only secret-key algorithms live
// here (HMAC, AES-GCM/CBC/CTR, PBKDF2, HKDF); public-key algorithms are rejected
// in the shim. A fallible op returns a JsErrorBox that the shim turns into the
// appropriate DOMException (OperationError for a bad tag or padding, etc.).
// ---------------------------------------------------------------------------

fn crypto_err(msg: impl std::fmt::Display) -> deno_error::JsErrorBox {
    deno_error::JsErrorBox::generic(msg.to_string())
}

/// HMAC sign. `hash` is a normalized SubtleCrypto hash name; any key length is
/// accepted (HMAC pads or hashes the key per RFC 2104). Returns the MAC bytes;
/// the shim does the constant-time-insensitive compare for `verify`.
#[op2]
#[buffer]
fn op_subtle_hmac(
    #[string] hash: &str,
    #[buffer] key: &[u8],
    #[buffer] data: &[u8],
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    use hmac::{Hmac, Mac};
    macro_rules! run {
        ($d:ty) => {{
            let mut mac = Hmac::<$d>::new_from_slice(key).map_err(crypto_err)?;
            mac.update(data);
            mac.finalize().into_bytes().to_vec()
        }};
    }
    Ok(match hash {
        "SHA-1" => run!(sha1::Sha1),
        "SHA-256" => run!(sha2::Sha256),
        "SHA-384" => run!(sha2::Sha384),
        "SHA-512" => run!(sha2::Sha512),
        _ => return Err(crypto_err("unsupported HMAC hash")),
    })
}

/// AES-GCM encrypt/decrypt. WebCrypto's ciphertext carries the auth tag
/// appended, which is exactly RustCrypto's combined form, so this maps 1:1.
/// Restricted to a 96-bit IV and 128-bit tag (the WebCrypto defaults and the
/// overwhelming majority of real usage); the shim rejects other tag lengths.
#[op2]
#[buffer]
fn op_subtle_aes_gcm(
    encrypt: bool,
    #[buffer] key: &[u8],
    #[buffer] iv: &[u8],
    #[buffer] aad: &[u8],
    #[buffer] data: &[u8],
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    use aes_gcm::aes::{Aes192, Aes256};
    use aes_gcm::{AesGcm, Nonce};
    type Aes192Gcm = AesGcm<Aes192, aes_gcm::aead::consts::U12>;
    type Aes256Gcm = AesGcm<Aes256, aes_gcm::aead::consts::U12>;

    if iv.len() != 12 {
        return Err(crypto_err("AES-GCM requires a 96-bit (12-byte) IV"));
    }
    let nonce = Nonce::from_slice(iv);
    macro_rules! run {
        ($ty:ty) => {{
            let cipher = <$ty>::new_from_slice(key).map_err(crypto_err)?;
            if encrypt {
                cipher
                    .encrypt(nonce, Payload { msg: data, aad })
                    .map_err(|_| crypto_err("AES-GCM encryption failed"))?
            } else {
                cipher
                    .decrypt(nonce, Payload { msg: data, aad })
                    .map_err(|_| {
                        crypto_err("AES-GCM decryption failed: authentication tag mismatch")
                    })?
            }
        }};
    }
    Ok(match key.len() {
        16 => run!(aes_gcm::Aes128Gcm),
        24 => run!(Aes192Gcm),
        32 => run!(Aes256Gcm),
        _ => return Err(crypto_err("AES-GCM key must be 128, 192, or 256 bits")),
    })
}

/// AES-CBC encrypt/decrypt with PKCS#7 padding (the only padding WebCrypto
/// AES-CBC uses) and a 16-byte IV.
#[op2]
#[buffer]
fn op_subtle_aes_cbc(
    encrypt: bool,
    #[buffer] key: &[u8],
    #[buffer] iv: &[u8],
    #[buffer] data: &[u8],
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    use cbc::cipher::block_padding::Pkcs7;
    use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
    use cbc::{Decryptor, Encryptor};

    if iv.len() != 16 {
        return Err(crypto_err("AES-CBC requires a 16-byte IV"));
    }
    macro_rules! run {
        ($cipher:ty) => {{
            if encrypt {
                Encryptor::<$cipher>::new_from_slices(key, iv)
                    .map_err(crypto_err)?
                    .encrypt_padded_vec_mut::<Pkcs7>(data)
            } else {
                Decryptor::<$cipher>::new_from_slices(key, iv)
                    .map_err(crypto_err)?
                    .decrypt_padded_vec_mut::<Pkcs7>(data)
                    .map_err(|_| crypto_err("AES-CBC decryption failed: invalid padding"))?
            }
        }};
    }
    Ok(match key.len() {
        16 => run!(aes::Aes128),
        24 => run!(aes::Aes192),
        32 => run!(aes::Aes256),
        _ => return Err(crypto_err("AES-CBC key must be 128, 192, or 256 bits")),
    })
}

/// AES-CTR. Encrypt and decrypt are the same keystream XOR. `counter_length` is
/// the WebCrypto counter width in bits; it selects the RustCrypto CTR flavor so
/// only the low `counter_length` bits of the 16-byte block increment.
#[op2]
#[buffer]
fn op_subtle_aes_ctr(
    #[buffer] key: &[u8],
    #[buffer] counter: &[u8],
    counter_length: u32,
    #[buffer] data: &[u8],
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    use ctr::cipher::{KeyIvInit, StreamCipher};

    if counter.len() != 16 {
        return Err(crypto_err("AES-CTR requires a 16-byte counter block"));
    }
    let mut buf = data.to_vec();
    macro_rules! run {
        ($ty:ty) => {{
            <$ty>::new_from_slices(key, counter)
                .map_err(crypto_err)?
                .apply_keystream(&mut buf);
        }};
    }
    macro_rules! by_key {
        ($flavor:ident) => {
            match key.len() {
                16 => run!(ctr::$flavor<aes::Aes128>),
                24 => run!(ctr::$flavor<aes::Aes192>),
                32 => run!(ctr::$flavor<aes::Aes256>),
                _ => return Err(crypto_err("AES-CTR key must be 128, 192, or 256 bits")),
            }
        };
    }
    match counter_length {
        128 => by_key!(Ctr128BE),
        64 => by_key!(Ctr64BE),
        32 => by_key!(Ctr32BE),
        _ => {
            return Err(crypto_err(
                "AES-CTR supports counter lengths of 32, 64, or 128 bits",
            ));
        }
    }
    Ok(buf)
}

/// AES-KW (RFC 3394) key wrap and unwrap, for `wrapKey` / `unwrapKey`. RFC 3394
/// wraps at least two 64-bit blocks, so the data to wrap must be a multiple of
/// 8 bytes and at least 16 (a wrap, at least 24); unwrapping checks the
/// integrity value, so a wrong key or a tampered wrap is an error too (the
/// shim's OperationError). Split out from the op so it is unit-testable.
fn aes_kw(wrap: bool, key: &[u8], data: &[u8]) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    use aes_kw::{KekAes128, KekAes192, KekAes256};
    // aes-kw itself accepts a single block.
    if data.len() < if wrap { 16 } else { 24 } {
        return Err(crypto_err("AES-KW wraps at least two 64-bit blocks"));
    }
    macro_rules! run {
        ($kek:ty) => {{
            let kek = <$kek>::try_from(key).map_err(crypto_err)?;
            if wrap { kek.wrap_vec(data) } else { kek.unwrap_vec(data) }.map_err(crypto_err)?
        }};
    }
    Ok(match key.len() {
        16 => run!(KekAes128),
        24 => run!(KekAes192),
        32 => run!(KekAes256),
        _ => return Err(crypto_err("AES-KW keys are 128, 192 or 256 bits")),
    })
}

#[op2]
#[buffer]
fn op_subtle_aes_kw(
    wrap: bool,
    #[buffer] key: &[u8],
    #[buffer] data: &[u8],
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    aes_kw(wrap, key, data)
}

/// A symmetric ("oct") JWK as `wrapKey` serializes it. Members are declared in
/// lexicographic order, the order `JSON.stringify` gives a JsonWebKey
/// dictionary.
#[derive(serde::Serialize)]
struct OctJwk<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    alg: Option<&'a str>,
    ext: bool,
    k: &'a str,
    key_ops: &'a [String],
    kty: &'static str,
}

/// The UTF-8 JSON text of an "oct" JWK, for `wrapKey`. Built here rather than
/// with the page's `JSON.stringify`, so a `toJSON` or another override on the
/// page's prototypes can't change the wrapped bytes: the spec serializes it in
/// the context of a new global object. An empty `alg` is left out.
fn oct_jwk_json(alg: &str, ext: bool, k: &str, key_ops: &[String]) -> Vec<u8> {
    let jwk = OctJwk {
        alg: (!alg.is_empty()).then_some(alg),
        ext,
        k,
        key_ops,
        kty: "oct",
    };
    serde_json::to_vec(&jwk).unwrap_or_default()
}

#[op2]
#[buffer]
fn op_subtle_jwk_json(
    #[string] alg: &str,
    ext: bool,
    #[string] k: &str,
    #[serde] key_ops: Vec<String>,
) -> Vec<u8> {
    oct_jwk_json(alg, ext, k, &key_ops)
}

/// Parses the JSON text `unwrapKey` decrypted for a "jwk" import, for the same
/// reason as `oct_jwk_json`: not with the page's `JSON.parse`. Text that isn't
/// JSON, or isn't an object, is an error (the shim's DataError).
fn parse_jwk(bytes: &[u8]) -> Result<serde_json::Value, deno_error::JsErrorBox> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(crypto_err)?;
    if !value.is_object() {
        return Err(crypto_err("the unwrapped key is not a JSON object"));
    }
    Ok(value)
}

#[op2]
#[serde]
fn op_subtle_jwk_parse(#[buffer] bytes: &[u8]) -> Result<serde_json::Value, deno_error::JsErrorBox> {
    parse_jwk(bytes)
}

/// Bound page-controlled PBKDF2 CPU work and output allocation. Normal derived
/// keys use tens of bytes; each hash-sized output block repeats every round.
const PBKDF2_MAX_ITERATIONS: u32 = 10_000_000;
const PBKDF2_MAX_OUTPUT_BYTES: u32 = 1024 * 1024;
const PBKDF2_MAX_WORK: u64 = 1_000_000_000;

fn pbkdf2_can_inline(work: u64, password_length: usize, salt_length: usize) -> bool {
    work <= 4096 && password_length.saturating_add(salt_length) <= 1024
}

fn validate_pbkdf2(
    hash: &str,
    iterations: u32,
    length: u32,
) -> Result<u64, deno_error::JsErrorBox> {
    if iterations == 0 {
        return Err(crypto_err("PBKDF2 iteration count must be positive"));
    }
    if iterations > PBKDF2_MAX_ITERATIONS {
        return Err(crypto_err(format!(
            "PBKDF2 iteration count {iterations} exceeds the supported maximum of {PBKDF2_MAX_ITERATIONS}"
        )));
    }
    if length > PBKDF2_MAX_OUTPUT_BYTES {
        return Err(crypto_err(format!(
            "PBKDF2 output length {length} bytes exceeds the supported maximum of {PBKDF2_MAX_OUTPUT_BYTES}"
        )));
    }
    let block_length = match hash {
        "SHA-1" => 20,
        "SHA-256" => 32,
        "SHA-384" => 48,
        "SHA-512" => 64,
        _ => return Err(crypto_err("unsupported PBKDF2 hash")),
    };
    let work = u64::from(iterations) * u64::from(length).div_ceil(block_length);
    if work > PBKDF2_MAX_WORK {
        return Err(crypto_err(format!(
            "PBKDF2 work of {iterations} iterations over {length} bytes exceeds the supported maximum of {PBKDF2_MAX_WORK}"
        )));
    }
    Ok(work)
}

#[cfg(test)]
fn pbkdf2_derive(
    hash: &str,
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    length: u32,
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    pbkdf2_derive_with(hash, password, salt, iterations, length, &cancelled)
}

fn pbkdf2_derive_with(
    hash: &str,
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    length: u32,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    validate_pbkdf2(hash, iterations, length)?;
    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(crypto_err("PBKDF2 derivation was cancelled"));
    }
    let mut dk = vec![0u8; length as usize];
    let completed = match hash {
        "SHA-1" => pbkdf2_blocks::<hmac::Hmac<sha1::Sha1>>(password, salt, iterations, &mut dk, cancelled),
        "SHA-256" => pbkdf2_blocks::<hmac::Hmac<sha2::Sha256>>(password, salt, iterations, &mut dk, cancelled),
        "SHA-384" => pbkdf2_blocks::<hmac::Hmac<sha2::Sha384>>(password, salt, iterations, &mut dk, cancelled),
        "SHA-512" => pbkdf2_blocks::<hmac::Hmac<sha2::Sha512>>(password, salt, iterations, &mut dk, cancelled),
        _ => return Err(crypto_err("unsupported PBKDF2 hash")),
    };
    if !completed {
        return Err(crypto_err("PBKDF2 derivation was cancelled"));
    }
    Ok(dk)
}

fn pbkdf2_blocks<M>(
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    output: &mut [u8],
    cancelled: &std::sync::atomic::AtomicBool,
) -> bool
where
    M: hmac::Mac + hmac::digest::KeyInit + Clone,
{
    use std::sync::atomic::Ordering;
    let prf = <M as hmac::digest::KeyInit>::new_from_slice(password)
        .expect("HMAC accepts a key of any length");
    for (index, block) in output.chunks_mut(<M as hmac::digest::OutputSizeUser>::output_size()).enumerate() {
        if cancelled.load(Ordering::Relaxed) {
            return false;
        }
        let mut mac = prf.clone();
        mac.update(salt);
        mac.update(&(index as u32 + 1).to_be_bytes());
        let mut value = mac.finalize().into_bytes();
        block.copy_from_slice(&value[..block.len()]);
        for round in 1..iterations {
            if round % 4096 == 0 && cancelled.load(Ordering::Relaxed) {
                return false;
            }
            let mut mac = prf.clone();
            mac.update(&value);
            value = mac.finalize().into_bytes();
            for (byte, next) in block.iter_mut().zip(value.iter()) {
                *byte ^= next;
            }
        }
    }
    true
}

struct CancelPbkdf2OnDrop(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for CancelPbkdf2OnDrop {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

fn pbkdf2_slots() -> &'static std::sync::Arc<tokio::sync::Semaphore> {
    static SLOTS: std::sync::OnceLock<std::sync::Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
    SLOTS.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(1, |count| count.get());
        std::sync::Arc::new(tokio::sync::Semaphore::new((cores / 2).max(1)))
    })
}

/// Keep large derivations off the page thread, retaining their permits until
/// workers exit. Small bounded work avoids blocking-pool scheduling overhead.
#[op2]
#[buffer]
async fn op_subtle_pbkdf2(
    #[string] hash: String,
    #[buffer(copy)] password: Vec<u8>,
    #[buffer(copy)] salt: Vec<u8>,
    iterations: u32,
    length: u32,
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    let work = validate_pbkdf2(&hash, iterations, length)?;
    if pbkdf2_can_inline(work, password.len(), salt.len()) {
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        return pbkdf2_derive_with(&hash, &password, &salt, iterations, length, &cancelled);
    }
    let slot = pbkdf2_slots().clone().acquire_owned().await
        .map_err(|error| crypto_err(format!("PBKDF2 unavailable: {error}")))?;
    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _cancel_on_drop = CancelPbkdf2OnDrop(cancelled.clone());
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        pbkdf2_derive_with(&hash, &password, &salt, iterations, length, &cancelled)
    }).await.map_err(|error| crypto_err(format!("PBKDF2 task failed: {error}")))?
}

/// Generous DoS backstop on HKDF output length. HKDF itself rejects output
/// above 255*HashLen, but only after the buffer is allocated, so an enormous
/// `length` forces a multi-GB `vec![0u8; length]` first. This bound sits far
/// above any legitimate derived key and mirrors `PBKDF2_MAX_OUTPUT_BYTES`.
const HKDF_MAX_OUTPUT_BYTES: u32 = 1024 * 1024;

/// HKDF derivation with a DoS guard. Split out from the op so the bound is
/// unit-testable without the `#[op2]` wrapper.
fn hkdf_derive(
    hash: &str,
    ikm: &[u8],
    salt: &[u8],
    info: &[u8],
    length: u32,
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    if length > HKDF_MAX_OUTPUT_BYTES {
        return Err(crypto_err(format!(
            "HKDF output length {length} bytes exceeds the supported maximum of {HKDF_MAX_OUTPUT_BYTES}"
        )));
    }
    use hkdf::Hkdf;
    let mut okm = vec![0u8; length as usize];
    macro_rules! run {
        ($d:ty) => {
            Hkdf::<$d>::new(Some(salt), ikm)
                .expand(info, &mut okm)
                .map_err(|_| crypto_err("HKDF: requested key length is too long"))?
        };
    }
    match hash {
        "SHA-1" => run!(sha1::Sha1),
        "SHA-256" => run!(sha2::Sha256),
        "SHA-384" => run!(sha2::Sha384),
        "SHA-512" => run!(sha2::Sha512),
        _ => return Err(crypto_err("unsupported HKDF hash")),
    }
    Ok(okm)
}

/// HKDF key derivation. `length` is the output length in bytes. An empty salt
/// behaves as RFC 5869 specifies (HMAC zero-pads it to the block size, which is
/// what browsers do).
#[op2]
#[buffer]
fn op_subtle_hkdf(
    #[string] hash: &str,
    #[buffer] ikm: &[u8],
    #[buffer] salt: &[u8],
    #[buffer] info: &[u8],
    length: u32,
) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    hkdf_derive(hash, ikm, salt, info, length)
}

/// Generous DoS backstop on a single CSPRNG draw. `getRandomValues` already
/// enforces the WebCrypto 65536-byte limit in JS; this guards the native op
/// against other callers (notably HMAC `generateKey`, whose `length` is
/// attacker-controllable) forcing a multi-GB allocation plus CSPRNG read.
const RANDOM_BYTES_MAX: u32 = 1024 * 1024;

/// Draw `len` bytes from the OS CSPRNG, with a DoS guard. Split out from the op
/// so the bound is unit-testable without the `#[op2]` wrapper.
fn random_bytes(len: u32) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    if len > RANDOM_BYTES_MAX {
        return Err(crypto_err(format!(
            "random byte request of {len} bytes exceeds the supported maximum of {RANDOM_BYTES_MAX}"
        )));
    }
    let mut buf = vec![0u8; len as usize];
    getrandom::getrandom(&mut buf).map_err(|e| crypto_err(format!("getrandom failed: {e}")))?;
    Ok(buf)
}

/// Fill `len` bytes from the OS CSPRNG. Backs `crypto.getRandomValues`,
/// `crypto.randomUUID`, and `generateKey`, replacing the old Math.random shim
/// (which was neither uniform across typed-array widths nor cryptographically
/// random, and was a fingerprinting tell).
#[op2]
#[buffer]
fn op_random_bytes(len: u32) -> Result<Vec<u8>, deno_error::JsErrorBox> {
    random_bytes(len)
}

/// Serialize a parsed URL into the WHATWG IDL component shape consumed by the
/// `URL` class in bootstrap.js. Getters read these fields directly so no op
/// call happens per property access.
fn url_components(u: &url::Url) -> serde_json::Value {
    let port = u.port().map(|p| p.to_string()).unwrap_or_default();
    let hostname = u.host_str().unwrap_or("").to_string();
    let host = if hostname.is_empty() {
        String::new()
    } else if port.is_empty() {
        hostname.clone()
    } else {
        format!("{hostname}:{port}")
    };
    // WHATWG search/hash getters return "" for a null OR empty component.
    let search = match u.query() {
        Some(q) if !q.is_empty() => format!("?{q}"),
        _ => String::new(),
    };
    let hash = match u.fragment() {
        Some(f) if !f.is_empty() => format!("#{f}"),
        _ => String::new(),
    };
    serde_json::json!({
        "ok": true,
        "href": u.as_str(),
        "protocol": format!("{}:", u.scheme()),
        "username": u.username(),
        "password": u.password().unwrap_or(""),
        "host": host,
        "hostname": hostname,
        "port": port,
        "pathname": u.path(),
        "search": search,
        "hash": hash,
        "origin": u.origin().ascii_serialization(),
    })
}

/// Parse `href` (optionally resolved against `base`) with the WHATWG-compliant
/// `url` crate. Returns the component JSON, or `{"ok":false}` when the input is
/// not a valid URL (the JS side turns that into a TypeError, per spec).
#[op2]
#[string]
fn op_url_parse(#[string] href: &str, #[string] base: &str, #[string] encoding: Option<String>) -> String {
    // The url crate can panic on a few pathological inputs (internal range
    // slicing); catch it so a bad URL never aborts the process.
    std::panic::catch_unwind(|| {
        let parsed = (|| {
            let base = (!base.is_empty()).then(|| url::Url::parse(base)).transpose()?;
            let options = url::Url::options().base_url(base.as_ref());
            #[cfg(feature = "isolated")]
            {
                let _ = encoding;
                options.parse(href)
            }
            #[cfg(feature = "browser")]
            {
                let Some(label) = encoding else { return options.parse(href); };
                let encode: &dyn Fn(&str) -> std::borrow::Cow<'_, [u8]> = &|part| std::borrow::Cow::Owned(
                    obscura_net::url_encode_query(part, &label, true)
                        .unwrap_or_else(|| part.to_string()).into_bytes()
                );
                let stripped;
                let href = if href.contains(['\t', '\r', '\n']) {
                    stripped = href.replace(['\t', '\r', '\n'], "");
                    &stripped
                } else { href };
                options.encoding_override(Some(encode)).parse(href)
            }
        })();
        match parsed {
            Ok(u) => url_components(&u).to_string(),
            Err(_) => "{\"ok\":false}".to_string(),
        }
    })
    .unwrap_or_else(|_| "{\"ok\":false}".to_string())
}

/// Apply a WHATWG URL setter (`part` = href/protocol/username/password/host/
/// hostname/port/pathname/search/hash) to `href` and return the new components.
fn url_set_inner(href: &str, part: &str, value: &str) -> Option<serde_json::Value> {
    let mut u = url::Url::parse(href).ok()?;
    match part {
        "href" => {
            let nu = url::Url::parse(value).ok()?;
            return Some(url_components(&nu));
        }
        "protocol" => {
            let _ = u.set_scheme(value.trim_end_matches(':'));
        }
        "username" => {
            let _ = u.set_username(value);
        }
        "password" => {
            let _ = u.set_password(if value.is_empty() { None } else { Some(value) });
        }
        "host" => set_host_port(&mut u, value),
        "hostname" => {
            if !value.is_empty() {
                let _ = u.set_host(Some(value));
            }
        }
        "port" => {
            if value.is_empty() {
                let _ = u.set_port(None);
            } else {
                // WHATWG port-state parser consumes the leading digits and stops
                // at the first non-digit, so "8080abc" sets port 8080.
                let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(p) = digits.parse::<u16>() {
                    let _ = u.set_port(Some(p));
                }
            }
        }
        "pathname" => u.set_path(value),
        "search" => {
            // WHATWG: a null query only for the empty string; a bare "?" is an
            // empty (not null) query that serializes with a trailing "?".
            if value.is_empty() {
                u.set_query(None);
            } else {
                u.set_query(Some(value.strip_prefix('?').unwrap_or(value)));
            }
        }
        "hash" => {
            if value.is_empty() {
                u.set_fragment(None);
            } else {
                u.set_fragment(Some(value.strip_prefix('#').unwrap_or(value)));
            }
        }
        _ => {}
    }
    Some(url_components(&u))
}

#[op2]
#[string]
fn op_url_set(#[string] href: &str, #[string] part: &str, #[string] value: &str) -> String {
    // Some url-crate setters panic on pathological inputs (the url-setters WPT
    // tests exercise these). Catch the unwind and treat it as a no-op setter,
    // returning the URL unchanged, which matches WHATWG "do nothing on invalid".
    match std::panic::catch_unwind(|| url_set_inner(href, part, value)) {
        Ok(Some(v)) => v.to_string(),
        _ => match url::Url::parse(href) {
            Ok(u) => url_components(&u).to_string(),
            Err(_) => "{\"ok\":false}".to_string(),
        },
    }
}

/// Best-effort `host` setter: split `host[:port]` (handling bracketed IPv6) and
/// apply hostname and port separately, since `url::Url::set_host` rejects a port.
fn set_host_port(u: &mut url::Url, value: &str) {
    // IPv6 literals are bracketed; never split inside the brackets.
    if value.starts_with('[') {
        if let Some(close) = value.find(']') {
            let host = &value[..=close];
            let rest = &value[close + 1..];
            if u.set_host(Some(host)).is_ok() {
                if let Some(p) = rest.strip_prefix(':') {
                    if let Ok(pn) = p.parse::<u16>() {
                        let _ = u.set_port(Some(pn));
                    }
                }
            }
            return;
        }
    }
    if let Some(idx) = value.rfind(':') {
        let (h, p) = (&value[..idx], &value[idx + 1..]);
        if p.is_empty() || p.chars().all(|c| c.is_ascii_digit()) {
            if u.set_host(Some(h)).is_ok() {
                if p.is_empty() {
                    let _ = u.set_port(None);
                } else if let Ok(pn) = p.parse::<u16>() {
                    let _ = u.set_port(Some(pn));
                }
            }
            return;
        }
    }
    let _ = u.set_host(Some(value));
}

/// Resolve `href` against optional `base` and return only the serialized
/// absolute URL (no component breakdown). Used by the hot `a.href`/`area.href`
/// getter, which only needs the resolved string, so it avoids building and
/// re-parsing the full component JSON. Returns "" when the input is invalid.
#[op2]
#[string]
fn op_url_resolve(#[string] href: &str, #[string] base: &str) -> String {
    std::panic::catch_unwind(|| {
        let parsed = if base.is_empty() {
            url::Url::parse(href)
        } else {
            url::Url::parse(base).and_then(|b| b.join(href))
        };
        parsed.map(|u| u.as_str().to_string()).unwrap_or_default()
    })
    .unwrap_or_default()
}

/// Canonicalize and validate a `document.domain` assignment.
///
/// Gecko's `Document::IsValidDomain` accepts the current effective host or a
/// dot-delimited suffix no shorter than its registrable domain.  The latter
/// check is important: a plain `ends_with` would let `foo.example.co.uk`
/// relax all the way to `co.uk`, and would incorrectly treat private suffixes
/// such as `github.io` as shared registrable domains.
///
/// An empty return value means SecurityError on the JS side.  The current host
/// is supplied by the Document rather than read from op state because repeated
/// assignments operate on the already-relaxed effective domain.
#[op2]
#[string]
fn op_document_domain_candidate(#[string] current: &str, #[string] input: &str) -> String {
    let canonical = match url::Host::parse(input) {
        Ok(host) => host.to_string().to_ascii_lowercase(),
        Err(_) => return String::new(),
    };
    let current = current.to_ascii_lowercase();

    // Gecko permits assigning the exact current host, including IP literals
    // and single-label hosts.  Neither can be relaxed to a parent.
    if canonical == current {
        return canonical;
    }
    if current.parse::<std::net::IpAddr>().is_ok()
        || canonical.parse::<std::net::IpAddr>().is_ok()
        || !current.ends_with(&format!(".{canonical}"))
    {
        return String::new();
    }

    // `domain_str` is the eTLD+1.  A candidate shorter than it is a public
    // suffix and must not become an effective domain.
    match psl::domain_str(&current) {
        Some(registrable) if canonical.len() >= registrable.len() => canonical,
        _ => String::new(),
    }
}

#[cfg(feature = "browser")]
#[op2]
#[string]
fn op_add_import_map(
    state: &OpState,
    #[string] source: String,
    #[string] base_url: String,
) -> String {
    let shared = state.borrow::<SharedState>().clone();
    let import_map = shared.borrow().import_map.clone();
    let parsed = match ImportMap::parse(&source, &base_url) {
        Ok(map) => map,
        Err(error) => return error,
    };
    let result = match import_map.try_borrow_mut() {
        Ok(mut current) => {
            current.merge(parsed);
            String::new()
        }
        Err(_) => "Import map is already borrowed".to_string(),
    };
    result
}

/// Canonical (lowercased) WHATWG name for a TextDecoder label, or "" if the
/// label is unknown (the JS constructor turns "" into a RangeError).
#[op2]
#[string]
fn op_encoding_for_label(#[string] label: &str) -> String {
    #[cfg(feature = "isolated")]
    { encoding_rs::Encoding::for_label(label.as_bytes()).map(|e| e.name().to_ascii_lowercase()).unwrap_or_default() }
    #[cfg(feature = "browser")]
    { obscura_net::label_name(label).unwrap_or_default() }
}

/// Decode bytes with a legacy/explicit encoding via encoding_rs. Returns
/// {"ok":true,"v":<string>} or {"ok":false} (unknown label, or a fatal decode
/// error). The UTF-8 non-fatal common case is handled in JS without this op.
#[op2]
#[string]
fn op_text_decode(
    #[string] label: &str,
    #[buffer] bytes: &[u8],
    fatal: bool,
    ignore_bom: bool,
) -> String {
    #[cfg(feature = "browser")]
    let decoded = obscura_net::decode_with_label(label, bytes, fatal, ignore_bom);
    #[cfg(feature = "isolated")]
    let decoded = encoding_rs::Encoding::for_label(label.as_bytes()).and_then(|encoding| {
        let (text, errors) = if ignore_bom {
            encoding.decode_without_bom_handling(bytes)
        } else {
            encoding.decode_with_bom_removal(bytes)
        };
        (!(fatal && errors)).then(|| text.into_owned())
    });
    match decoded {
        Some(s) => serde_json::json!({ "ok": true, "v": s }).to_string(),
        None => "{\"ok\":false}".to_string(),
    }
}

#[cfg(feature = "render")]
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct DynamicFontFaceInput {
    family: String,
    source: String,
    style: String,
    weight: String,
    unicode_range: String,
}

#[cfg(feature = "render")]
struct LinkedFontSources(Vec<String>);

#[cfg(feature = "render")]
// The handle owns Rust strings and has no references into the V8 heap.
unsafe impl deno_core::GarbageCollected for LinkedFontSources {
    fn trace(&self, _visitor: &mut v8::cppgc::Visitor) {}
    fn get_name(&self) -> &'static std::ffi::CStr { c"LinkedFontSources" }
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_font_x_height(state: &OpState, node: u32, frame_id: u32) -> f64 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = frame_state(state, frame_id);
        let mut gs = shared.borrow_mut();
        sample_live_document_animations(&mut gs);
        ensure_prepared_render(&mut gs)?.font_x_height(NodeId::new(node)).map(f64::from)
    })).ok().flatten().unwrap_or(f64::NAN)
}

#[cfg(feature = "render")]
#[op2]
fn op_linked_font_faces<'s, 'i>(
    scope: &mut v8::PinScope<'s, 'i>, state: &OpState, owner: u32, frame_id: u32,
) -> v8::Local<'s, v8::Array> {
    use std::hash::{Hash as _, Hasher as _};
    let mut entries = Vec::new();
    let shared = frame_state(state, frame_id);
    let gs = shared.borrow();
    let Some(tree) = &gs.dom else { return v8::Array::new(scope, 0) };
    obscura_render::visit_linked_font_faces(tree, NodeId::new(owner), gs.viewport, gs.render_media, |face| {
        let Some(family) = face.descriptor("font-family") else { return };
        let sources = face.sources();
        if sources.is_empty() { return; }
        let mut descriptors = serde_json::Map::new();
        for (property, attribute) in [
            ("font-style", "style"), ("font-weight", "weight"), ("font-stretch", "stretch"),
            ("unicode-range", "unicodeRange"), ("font-variant", "variant"),
            ("font-feature-settings", "featureSettings"), ("font-variation-settings", "variationSettings"),
            ("font-display", "display"), ("ascent-override", "ascentOverride"),
            ("descent-override", "descentOverride"), ("line-gap-override", "lineGapOverride"),
        ] {
            if let Some(value) = face.descriptor(property) {
                descriptors.insert(attribute.into(), value.into());
            }
        }
        let mut hasher = std::hash::DefaultHasher::new();
        sources.hash(&mut hasher);
        let source = hasher.finish().to_string();
        let rule = serde_json::json!({"family": family.trim_matches(['\'', '"']), "descriptors": descriptors, "source": source});
        let Ok(descriptors) = deno_core::serde_v8::to_v8(scope, &rule) else { return };
        let handle = deno_core::cppgc::make_cppgc_object(scope, LinkedFontSources(sources));
        let entry = v8::Array::new_with_elements(scope, &[descriptors, handle.into()]);
        entries.push(entry.into());
    });
    v8::Array::new_with_elements(scope, &entries)
}

#[cfg(all(feature = "browser", feature = "render"))]
#[op2]
async fn op_load_linked_font(
    state: Rc<RefCell<OpState>>, #[cppgc] sources: &LinkedFontSources, frame_id: u32,
) -> bool {
    load_font_sources(state, FontRequest::Linked(sources.0.clone()), frame_id).await
}

#[cfg(feature = "render")]
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct FontFaceCandidateInput {
    family: String,
    style: String,
    weight: String,
    unicode_range: String,
}

/// Selection is based on prepared layout, not on which font resources happened
/// to be prefetched. Return set indices so JS retains the exact FontFace object.
#[cfg(feature = "render")]
#[op2]
#[string]
fn op_selected_font_faces(state: &OpState, #[string] registrations: &str, frame_id: u32) -> String {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(inputs) = serde_json::from_str::<Vec<FontFaceCandidateInput>>(registrations) else {
            return "[]".to_string();
        };
        if inputs.len() > 2048 || registrations.len() > 2 * 1024 * 1024 { return "[]".to_string(); }
        let candidates = inputs.into_iter().map(|face| obscura_render::FontFaceCandidate {
            family: face.family,
            style: face.style,
            weight: face.weight,
            unicode_range: face.unicode_range,
        }).collect::<Vec<_>>();
        let shared = frame_state(state, frame_id);
        let mut gs = shared.borrow_mut();
        let families = candidates.iter().map(|face| face.family.trim().trim_matches(['\'', '"'])
            .to_ascii_lowercase()).collect::<std::collections::HashSet<_>>();
        if gs.dom.as_ref().is_some_and(|dom| {
            !obscura_render::dom::document_may_use_font_families(
                dom, &families.iter().cloned().collect::<Vec<_>>())
        }) {
            return "[]".to_string();
        }
        let base_url = document_base_url_for_javascript_task(&gs);
        if let Some(mut cache) = take_cascade_style_cache(&mut gs, "display", base_url.as_deref()) {
            let mut possible = false;
            let mut uncertain = false;
            let mut certain_single_face = false;
            let single_full_range = candidates.len() == 1
                && candidates[0].unicode_range.eq_ignore_ascii_case("U+0-10FFFF");
            if let Some(dom) = gs.dom.as_ref() {
                for node in dom.descendants(dom.document()) {
                    let (parent, text_has_glyph) = dom.with_node(node, |entry| match &entry.data {
                        obscura_dom::tree::NodeData::Text { contents } if !contents.trim().is_empty() =>
                            (entry.parent, contents.chars().any(char::is_alphanumeric)),
                        _ => (None, false),
                    }).unwrap_or((None, false));
                    let Some(parent) = parent else { continue };
                    match cache.cascade.visible_font_family(dom, parent) {
                        Some(Some(stack)) => {
                            if stack.split(',').any(|name| families.contains(
                                &name.trim().trim_matches(['\'', '"']).to_ascii_lowercase())) {
                                possible = true;
                                let special_ancestor = dom.ancestors(parent).into_iter()
                                    .chain(std::iter::once(parent)).any(|id| dom.with_node(id, |node| {
                                        node.as_element().is_some_and(|element| matches!(element.local.as_ref(),
                                            "details" | "select" | "option" | "textarea" | "template" | "script" | "style" | "title"))
                                    }).unwrap_or(false));
                                if single_full_range && text_has_glyph && !special_ancestor
                                    && stack.split(',').next().is_some_and(|name| {
                                    families.contains(&name.trim().trim_matches(['\'', '"']).to_ascii_lowercase())
                                }) {
                                    certain_single_face = true;
                                }
                                break;
                            }
                        }
                        Some(None) => {}
                        None => uncertain = true,
                    }
                }
            }
            gs.style_query_cache = Some(cache);
            // shortcut: one full-range face used by visible text needs no
            // per-run layout selection; ambiguous faces still use layout.
            if certain_single_face { return "[[0]]".to_string(); }
            if !possible && !uncertain { return "[]".to_string(); }
        }
        if ensure_prepared_render(&mut gs).is_none() { return "[]".to_string(); }
        let Some(dom) = gs.dom.as_ref() else { return "[]".to_string() };
        let Some(prepared) = gs.prepared_render.as_ref() else { return "[]".to_string() };
        serde_json::to_string(&obscura_render::selected_font_face_groups(dom, prepared, &candidates))
            .unwrap_or_else(|_| "[]".to_string())
    })).unwrap_or_else(|_| "[]".to_string())
}

/// Explicit CSS Font Loading API request, including faces outside document.fonts.
#[cfg(all(feature = "browser", feature = "render"))]
#[op2]
async fn op_load_font_face(state: Rc<RefCell<OpState>>, #[string] source: String, #[string] base: String, frame_id: u32) -> bool {
    load_font_sources(state, FontRequest::Descriptor { source, base }, frame_id).await
}

#[cfg(all(feature = "browser", feature = "render"))]
pub(crate) enum FontRequest {
    Descriptor { source: String, base: String },
    Linked(Vec<String>),
}

#[cfg(all(feature = "browser", feature = "render"))]
async fn load_font_sources(state: Rc<RefCell<OpState>>, request: FontRequest, frame_id: u32) -> bool {
    let (shared, parent, cancel) = {
        let state = state.borrow();
        if frame_id == 0 {
            (state.borrow::<SharedState>().clone(), None, None)
        } else {
            let registry = state.borrow::<Rc<RefCell<RealmStates>>>().borrow();
            if registry.frame_timers_active(frame_id) != Some(true) { return false; }
            let Some(shared) = registry.by_frame_id(frame_id) else { return false };
            let Some(timers) = registry.frame_timers.get(&frame_id) else { return false };
            (shared, Some(state.borrow::<SharedState>().clone()), Some(timers.cancel.clone()))
        }
    };
    let document = shared.borrow().render_resource_tx.clone();
    let load = crate::runtime::ObscuraJsRuntime::load_font_face(&shared, parent.as_ref(), request);
    match cancel {
        Some(cancel) => match load.or_cancel(cancel).await {
            Ok(loaded) => loaded,
            Err(_) => {
                let mut state = shared.borrow_mut();
                if state.render_resource_tx.same_channel(&document) {
                    crate::runtime::ObscuraJsRuntime::abandon_shared_render_resources(&mut state);
                }
                false
            }
        },
        None => load.await,
    }
}

/// Replace the native snapshot of `document.fonts`. The JS implementation
/// remains the source of truth for set semantics; this narrow bridge only
/// supplies resource descriptors to the render preparation path.
#[cfg(feature = "render")]
#[op2(fast)]
fn op_set_dynamic_fonts(state: &OpState, #[string] registrations: &str, frame_id: u32) -> bool {
    let Ok(inputs) = serde_json::from_str::<Vec<DynamicFontFaceInput>>(registrations) else {
        return false;
    };
    // Keep the observable registry broad enough for generated font families
    // (large applications commonly register dozens of subset faces). The
    // renderer independently caps decoded resources after ASCII filtering and
    // URL deduplication. BufferSource faces arrive as data URLs, so cap their
    // aggregate descriptor payload as well as each entry.
    if inputs.len() > 256
        || inputs
            .iter()
            .try_fold(0usize, |total, face| total.checked_add(face.source.len()))
            .map_or(true, |total| total > 64 * 1024 * 1024)
        || inputs.iter().any(|face| {
            face.family.len() > 1024
                || face.source.len() > 12 * 1024 * 1024
                || face.style.len() > 256
                || face.weight.len() > 256
                || face.unicode_range.len() > 4096
        })
    {
        return false;
    }
    let fonts = inputs
        .into_iter()
        .map(|face| obscura_render::DynamicFontFace {
            family: face.family,
            source: face.source,
            style: face.style,
            weight: face.weight,
            unicode_range: face.unicode_range,
        })
        .collect::<Vec<_>>();
    let shared = frame_state(state, frame_id);
    if frame_id != 0 && state.borrow::<Rc<RefCell<RealmStates>>>().borrow()
        .frame_timers_active(frame_id) != Some(true) { return false; }
    let mut state = shared.borrow_mut();
    if state.dynamic_fonts != fonts {
        state.dynamic_fonts = fonts;
        invalidate_render_resource_geometry(&mut state);
    }
    true
}

#[cfg(feature = "render")]
fn canvas_frame_state(state: &OpState, frame_id: u32) -> Option<SharedState> {
    if frame_id == 0 {
        return Some(state.borrow::<SharedState>().clone());
    }
    let registry = state.try_borrow::<Rc<RefCell<RealmStates>>>()?;
    let frame = registry.borrow().by_frame_id(frame_id);
    frame
}

/// Retain the JavaScript-owned Canvas2D pixel buffer without copying it. A
/// canvas resize supplies a new fixed backing store and atomically replaces
/// the previous surface for the same DOM node.
#[cfg(feature = "render")]
#[op2]
fn op_canvas_register_surface(
    state: &OpState,
    nid: u32,
    width: u32,
    height: u32,
    #[buffer] pixels: JsBuffer,
    frame_id: u32,
) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        register_canvas_surface(state, nid, width, height, pixels, frame_id)
    })).unwrap_or(false)
}

#[cfg(feature = "render")]
fn register_canvas_surface(
    state: &OpState, nid: u32, width: u32, height: u32, pixels: JsBuffer, frame_id: u32,
) -> bool {
    const MAX_CANVAS_DIMENSION: u32 = 32_767;
    const MAX_CANVAS_PIXELS: usize = 67_108_864;
    let Some(expected) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return false;
    };
    if width > MAX_CANVAS_DIMENSION
        || height > MAX_CANVAS_DIMENSION
        || expected / 4 > MAX_CANVAS_PIXELS
        || pixels.len() != expected
    {
        return false;
    }

    let Some(shared) = canvas_frame_state(state, frame_id) else { return false };
    let mut state = shared.borrow_mut();
    let node = NodeId::new(nid);
    #[cfg(all(feature = "native-webgl", target_os = "linux"))]
    if state.canvas_surfaces.get(&node).is_some_and(|surface| matches!(surface.pixels, CanvasPixels::Native { .. })) {
        return false;
    }
    let is_canvas = state
        .dom
        .as_ref()
        .and_then(|dom| dom.get_node(node))
        .is_some_and(|node| {
            node.as_element()
                .is_some_and(|name| name.local.as_ref() == "canvas")
        });
    if !is_canvas {
        return false;
    }
    let replacing = state
        .canvas_surfaces
        .get(&node)
        .map(|surface| surface.pixels.as_ref().len());
    let budget = state.canvas_bytes.clone();
    let retained_bytes = budget.get()
        .checked_sub(replacing.unwrap_or(0))
        .and_then(|total| total.checked_add(expected));
    let Some(retained_bytes) = retained_bytes.filter(|bytes| *bytes <= MAX_CANVAS_SURFACE_BYTES) else {
        return false;
    };
    #[cfg(all(feature = "native-webgl", target_os = "linux"))]
    let pixels = CanvasPixels::JavaScript(pixels);
    let old = state.canvas_surfaces.insert(
        node,
        CanvasBackingSurface {
            width,
            height,
            pixels,
            budget: budget.clone(),
        },
    );
    drop(old);
    budget.set(retained_bytes);
    true
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_canvas_color(#[string] value: &str, #[string] current: &str, dark: bool) -> Vec<u8> {
    canvas_color(value, current, dark).map(|color| color.to_rgba8().to_vec()).unwrap_or_default()
}

#[cfg(feature = "render")]
fn canvas_color(value: &str, current: &str, dark: bool) -> Option<obscura_render::color::CssColor> {
    use obscura_render::color::CssColor;
    let black = CssColor::Rgba([0, 0, 0, 255]);
    let ink = if current.is_empty() { black } else { CssColor::parse(current, dark, black).unwrap_or(black) };
    CssColor::parse(value, dark, ink)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_canvas_color_style(#[string] value: &str, #[string] current: &str, dark: bool) -> Option<String> {
    let color = canvas_color(value, current, dark)?;
    if color.is_legacy() {
        if let [r,g,b,255] = color.to_rgba8() { return Some(format!("#{r:02x}{g:02x}{b:02x}")); }
    }
    Some(color.to_css())
}

#[cfg(feature = "render")]
#[op2]
fn op_canvas_stroke_contains(#[serde] path: Vec<f32>, #[serde] matrix: Vec<f32>,
    #[serde] pen: obscura_render::canvas::Pen, x: f64, y: f64) -> bool {
    let Ok(matrix) = matrix.try_into() else { return false; };
    std::panic::catch_unwind(|| {
        use obscura_render::canvas::PathSegment::*;
        let mut outline = kurbo::BezPath::new();
        let stroke = pen.stroke_outline(&path, matrix)?;
        for segment in stroke.segments() {
            match segment {
                MoveTo(p) => outline.move_to((f64::from(p.x), f64::from(p.y))),
                LineTo(p) => outline.line_to((f64::from(p.x), f64::from(p.y))),
                QuadTo(a,b) => outline.quad_to((f64::from(a.x),f64::from(a.y)),(f64::from(b.x),f64::from(b.y))),
                CubicTo(a,b,c) => outline.curve_to((f64::from(a.x),f64::from(a.y)),(f64::from(b.x),f64::from(b.y)),(f64::from(c.x),f64::from(c.y))),
                Close => outline.close_path(),
            }
        }
        Some(path_contains(&outline, kurbo::Point::new(x,y), false))
    }).ok().flatten().unwrap_or(false)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_canvas_font(state: &OpState, frame_id: u32, nid: u32, root: u32, #[string] input: &str) -> Option<obscura_render::style::CanvasFont> {
    let shared = canvas_frame_state(state, frame_id)?;
    let mut state = shared.try_borrow_mut().ok()?;
    obscura_render::style::canvas_font(input, state.viewport, || {
        let layout = ensure_prepared_render(&mut state).map(|p| p.layout());
        let source = layout.and_then(|l| l.styles.get(&NodeId::new(nid)));
        let em = source.and_then(|s| s.font_size).unwrap_or(10.);
        let root = layout.and_then(|l| l.styles.get(&NodeId::new(root))).and_then(|s| s.font_size).unwrap_or(16.);
        let weight = source.and_then(|s| s.font_weight.as_ref()?.parse().ok()).unwrap_or(400);
        (em, root, weight)
    })
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_canvas_measure(state: &OpState, frame_id: u32, #[serde] text: obscura_render::canvas::Text) -> Vec<f32> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = canvas_frame_state(state, frame_id)?;
        let mut state = shared.try_borrow_mut().ok()?;
        ensure_prepared_render(&mut state)?;
        let run = state.prepared_render.as_mut()?.canvas_text(&text,None)?;
        Some(text.metrics(&run))
    })).ok().flatten().unwrap_or_default()
}

#[cfg(all(feature = "browser", feature = "render"))]
pub(crate) fn canvas_response_origin(document: Option<&url::Url>, request: &url::Url, response: &obscura_net::Response) -> Option<String> {
    if request.scheme() == "file" && request == &response.url && response.redirected_from.is_empty() {
        return document.filter(|doc| doc.scheme() == "file").map(|doc| doc.as_str().to_owned());
    }
    let origin = request.origin();
    if !matches!(request.scheme(), "http" | "https") || response.url.origin() != origin ||
        response.redirected_from.iter().any(|url| url.origin() != origin) { return None; }
    Some(origin.ascii_serialization())
}

#[cfg(feature = "render")]
#[op2]
fn op_canvas_draw(state: &OpState, nid: u32, source_id: u32, frame_id: u32,
    #[serde] drawing: obscura_render::canvas::Drawing) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = canvas_frame_state(state, frame_id)?;
        let mut state = shared.try_borrow_mut().ok()?;
        let run = if let Some(spec) = &drawing.text {
            ensure_prepared_render(&mut state)?;
            state.prepared_render.as_mut()?.canvas_text(spec,drawing.text_raster())
        } else { None };
        let dst = NodeId::new(nid);
        let src = NodeId::new(source_id);
        if source_id != 0 && !state.canvas_surfaces.contains_key(&src) {
            let (url, _, true, Some(_)) = profiled_cached_image_metadata(&state, src)? else { return None; };
            let profile = image_request_profile(state.dom.as_ref()?, src);
            let origin = if state.sandbox_opaque_origin { String::new() }
                else if state.url.starts_with("file:") { state.url.clone() }
                else { storage_origin(&state).to_string() };
            let image = state.render_resources.canvas_image(&url, profile, &origin)?;
            let target = state.canvas_surfaces.get_mut(&dst)?;
            return drawing.paint(&mut target.pixels, target.width, target.height,
                Some((image.data(), image.width(), image.height())), run.as_ref());
        }
        if source_id != 0 && src != dst {
            let [target, source] = state.canvas_surfaces.get_disjoint_mut([&dst, &src]);
            let target = target?;
            let source = source?;
            let pixels = premultiplied_canvas_pixels(&source.pixels);
            return drawing.paint(&mut target.pixels, target.width, target.height,
                Some((&pixels, source.width, source.height)), run.as_ref());
        }
        let target = state.canvas_surfaces.get_mut(&dst)?;
        let snapshot = (source_id != 0).then(|| target.pixels.to_vec());
        drawing.paint(&mut target.pixels, target.width, target.height,
            snapshot.as_deref().map(|data| (data, target.width, target.height)), run.as_ref())
    })).ok().flatten().is_some()
}

/// Report one coalesced Canvas2D paint at the JavaScript task boundary. Pixel
/// bytes are already live through the retained backing store, so damage wakes
/// screencast/readiness without throwing away otherwise-valid layout.
#[cfg(feature = "render")]
#[op2(fast)]
fn op_canvas_paint_damage(state: &OpState, nid: u32, frame_id: u32) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        frame_canvas_paint_damage(state, nid, frame_id)
    })).unwrap_or(false)
}

#[cfg(feature = "render")]
pub(crate) fn frame_canvas_paint_damage(state: &OpState, nid: u32, frame_id: u32) -> bool {
    let Some(shared) = canvas_frame_state(state, frame_id) else { return false };
    let mut state = shared.borrow_mut();
    canvas_paint_damage(&mut state, NodeId::new(nid))
}

#[cfg(feature = "render")]
pub(crate) fn canvas_paint_damage(state: &mut ObscuraState, node: NodeId) -> bool {
    if !state.canvas_surfaces.contains_key(&node) {
        return false;
    }
    let connected = state
        .dom
        .as_ref()
        .is_some_and(|dom| node_is_connected(dom, node));
    if connected {
        state.activity_generation = state.activity_generation.wrapping_add(1);
        state.note_video_paint(Some(node));
    }
    connected
}

#[cfg(feature = "isolated")]
#[op2]
#[string]
fn op_identity() -> String {
    r#"{"userAgent":"Obscura","platform":"","languages":["en-US"],"brands":[],"fullVersionList":[],"uaPlatform":"","uaPlatformVersion":"","uaFullVersion":"","architecture":"","bitness":"","hardwareConcurrency":1,"deviceMemory":1,"onLine":false,"pdfViewer":false}"#.into()
}

/// The engine identity a page reads (`navigator` and its user-agent data),
/// with the network state at the time of the call.
#[cfg(feature = "browser")]
#[op2]
#[string]
fn op_identity() -> String {
    std::panic::catch_unwind(|| {
        let mut value = obscura_net::identity::identity().page_json();
        value["onLine"] = serde_json::Value::Bool(obscura_net::identity::network_online());
        value.to_string()
    }).unwrap_or_else(|_| {
        tracing::error!("op_identity panicked; returning an empty identity");
        "{}".into()
    })
}

/// Chromium's `QuantizeMemorySize` (core/timing/memory_info.cc): 100 buckets
/// growing geometrically from 10 MB towards 4 GB, each kept to three significant
/// digits; a size reports the first bucket that holds it.
fn quantize_memory_size(size: f64) -> f64 {
    const BUCKETS: i32 = 100;
    let scaling = ((4_000_000_000f32 / 10_000_000f32).ln() / BUCKETS as f32).exp();
    let mut next = 10_000_000f32;
    let mut next_power_of_ten = 100_000_000u64;
    let mut granularity = next_power_of_ten / 1000;
    let mut bucket = 0u64;
    for _ in 0..BUCKETS {
        let current = next as u64;
        bucket = current - current % granularity;
        if size <= bucket as f64 {
            return bucket as f64;
        }
        next *= scaling;
        if next as f64 >= next_power_of_ten as f64 {
            next_power_of_ten *= 10;
            granularity *= 10;
        }
    }
    bucket as f64
}

/// `performance.memory` as Chrome reports it without precise memory info:
/// used and total heap plus external memory, and the heap limit, quantized.
#[op2]
#[string]
fn op_heap_sizes(scope: &mut v8::PinScope) -> String {
    let stats = scope.get_heap_statistics();
    let external = stats.external_memory() as f64;
    serde_json::json!([
        quantize_memory_size(stats.used_heap_size() as f64 + external),
        quantize_memory_size(stats.total_physical_size() as f64 + external),
        quantize_memory_size(stats.heap_size_limit() as f64),
    ]).to_string()
}

#[cfg(feature = "isolated")]
#[op2]
#[string]
fn op_frame_preload_scripts() -> String { "[]".into() }

#[cfg(feature = "browser")]
#[op2]
#[string]
fn op_frame_preload_scripts(state: &OpState) -> String {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let registry = state.borrow::<Rc<RefCell<RealmStates>>>();
        serde_json::to_string(&registry.borrow().frame_preload_scripts).unwrap_or("[]".into())
    })).unwrap_or_else(|_| {
        tracing::error!("op_frame_preload_scripts panicked; returning no scripts");
        "[]".into()
    })
}

#[cfg(feature = "browser")]
#[op2(fast)]
fn op_blob_url_register(state: &mut OpState, #[string] url: String, #[string] mime: String, #[buffer] bytes: &[u8]) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = state.borrow::<SharedState>().clone();
        let registered = if let Ok(mut state) = shared.try_borrow_mut() {
            state.blob_urls.insert(url, (mime, bytes.to_vec()));
            true
        } else { false };
        registered
    })).unwrap_or(false)
}

#[cfg(feature = "browser")]
#[op2(fast)]
fn op_blob_url_revoke(state: &mut OpState, #[string] url: String) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = state.borrow::<SharedState>().clone();
        if let Ok(mut state) = shared.try_borrow_mut() { state.blob_urls.remove(&url); };
    }));
}

#[op2]
#[serde]
fn op_svg_points(#[string] data: &str) -> Vec<(f64,f64)> {
    std::panic::catch_unwind(|| svgtypes::PointsParser::from(data).collect()).unwrap_or_default()
}

#[op2(fast)]
fn op_svg_contains(#[string] data: &str, x: f64, y: f64, evenodd: bool) -> bool {
    std::panic::catch_unwind(|| {
        let (path, _) = obscura_dom::svg_path::parse(data)?;
        Some(path_contains(&path,kurbo::Point::new(x,y),evenodd))
    }).ok().flatten().unwrap_or(false)
}

fn path_contains(path: &kurbo::BezPath, point: kurbo::Point, evenodd: bool) -> bool {
    use kurbo::{ParamCurveNearest, Shape};
    let winding = path.winding(point);
    (if evenodd { winding % 2 != 0 } else { winding != 0 }) ||
        path.segments().any(|seg| seg.nearest(point, 1e-6).distance_sq <= 1e-14)
}

#[op2]
#[serde]
fn op_canvas_path(#[string] data: &str) -> Vec<f64> {
    std::panic::catch_unwind(|| {
        let mut encoded = Vec::new();
        if let Some((path, _)) = obscura_dom::svg_path::parse(data) {
            for element in path.elements() {
                use kurbo::PathEl::*;
                match element {
                    MoveTo(p) => encoded.extend([0.,p.x,p.y]),
                    LineTo(p) => encoded.extend([1.,p.x,p.y]),
                    QuadTo(a,p) => encoded.extend([2.,a.x,a.y,p.x,p.y]),
                    CurveTo(a,b,p) => encoded.extend([3.,a.x,a.y,b.x,b.y,p.x,p.y]),
                    ClosePath => encoded.push(4.),
                }
            }
        }
        encoded
    }).unwrap_or_default()
}

#[op2]
#[serde]
fn op_svg_path_bounds(#[string] data: &str, #[serde] matrix: Vec<f64>) -> Vec<f64> {
    use kurbo::Shape;
    std::panic::catch_unwind(|| {
        let (path, _) = obscura_dom::svg_path::parse(data)?;
        let bounds = (kurbo::Affine::new(matrix.try_into().ok()?) * path).segments()
            .map(|segment| segment.bounding_box()).reduce(|a, b| a.union(b))?;
        Some(vec![bounds.x0, bounds.y0, bounds.width(), bounds.height()])
    }).ok().flatten().unwrap_or_default()
}

type DomMatrixValues = [f64; 16];
type DomPointValues = [f64; 4];
#[cfg(feature = "render")]
type ProjectionValues = [f32; 16];

#[op2]
#[serde]
fn op_css_matrix(#[string] value: &str) -> Option<(DomMatrixValues, bool, bool)> {
    #[cfg(feature = "render")]
    let parsed = std::panic::catch_unwind(|| obscura_render::style::dom_matrix(value)).ok().flatten();
    #[cfg(not(feature = "render"))]
    let parsed = obscura_dom::matrix::parse_css(value, |_| None, |_, _| None);
    parsed.map(|(transform, planar)| (transform.values(), planar, transform.is_axis()))
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_svg_viewport_matrix(state: &OpState, nid: u32, frame_id: u32) -> Option<([f32; 16], f32, f32, bool)> {
    let shared = frame_state(state, frame_id);
    let mut gs = shared.try_borrow_mut().ok()?;
    sample_live_document_animations(&mut gs);
    ensure_resolved_scroll_for_geometry(&mut gs)?;
    let (_, scroll) = gs.resolved_scroll.as_ref()?;
    gs.prepared_render.as_ref()?.svg_viewport_matrix(NodeId::new(nid), scroll)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_svg_css_transform(state: &OpState, nid: u32, frame_id: u32) -> Option<[f32; 6]> {
    let shared = frame_state(state, frame_id);
    let mut gs = shared.try_borrow_mut().ok()?;
    sample_live_document_animations(&mut gs);
    ensure_resolved_scroll_for_geometry(&mut gs)?;
    gs.prepared_render.as_ref()?.svg_css_transform(NodeId::new(nid))
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_unproject_point(#[serde] matrix: ProjectionValues, x: f32, y: f32) -> Option<(f32, f32)> {
    obscura_render::Matrix4(matrix).unproject_point(x, y)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_project_rect(#[serde] matrix: ProjectionValues, x: f32, y: f32, width: f32, height: f32) -> Vec<f32> {
    let rect = obscura_render::Matrix4(matrix).map_rect(obscura_render::Rect { x, y, width, height });
    vec![rect.x, rect.y, rect.width, rect.height]
}

type DomMatrixState = (DomMatrixValues, bool);

fn matrix_step(values: DomMatrixValues, axis: bool, step: obscura_dom::matrix::Step) -> DomMatrixState {
    let mut transform = obscura_dom::matrix::Transform::new(values, axis);
    transform.apply(step);
    (transform.values(), transform.is_axis())
}

#[op2]
#[serde]
fn op_matrix_translate(#[serde] values: DomMatrixValues, axis: bool, x: f64, y: f64, z: f64) -> DomMatrixState {
    matrix_step(values, axis, obscura_dom::matrix::Step::Translate([x as f32, y as f32, z as f32]))
}

#[op2]
#[serde]
fn op_matrix_scale(#[serde] values: DomMatrixValues, axis: bool, x: f64, y: f64, z: f64) -> DomMatrixState {
    matrix_step(values, axis, obscura_dom::matrix::Step::Scale([x as f32, y as f32, z as f32]))
}

#[op2]
#[serde]
fn op_matrix_rotation(#[serde] values: DomMatrixValues, axis: bool, x: f64, y: f64, z: f64, angle: f64) -> DomMatrixState {
    matrix_step(values, axis, obscura_dom::matrix::Step::Rotate([x, y, z], angle))
}

#[op2]
#[serde]
fn op_matrix_skew(#[serde] values: DomMatrixValues, axis: bool, x: f64, y: f64) -> DomMatrixState {
    matrix_step(values, axis, obscura_dom::matrix::Step::Skew(x, y))
}

#[op2]
#[serde]
fn op_matrix_multiply(#[serde] left: DomMatrixValues, #[serde] right: DomMatrixValues) -> DomMatrixValues {
    obscura_dom::matrix::concat_full(&left, &right)
}

#[op2]
#[serde]
fn op_matrix_inverse(#[serde] values: DomMatrixValues, axis: bool) -> Option<DomMatrixState> {
    let inverse = obscura_dom::matrix::Transform::new(values, axis).inverse()?;
    Some((inverse.values(), inverse.is_axis()))
}

#[op2]
#[serde]
fn op_matrix_point(#[serde] matrix: DomMatrixValues, #[serde] point: DomPointValues) -> DomPointValues {
    obscura_dom::matrix::transform(&matrix, &point)
}

#[op2]
#[serde]
fn op_svg_transform(#[string] transform: &str) -> Vec<f64> {
    std::panic::catch_unwind(|| {
        let t = transform.parse::<svgtypes::Transform>().unwrap_or_default();
        [t.a, t.b, t.c, t.d, t.e, t.f]
    }).unwrap_or([1., 0., 0., 1., 0., 0.]).to_vec()
}

#[op2]
#[serde]
fn op_svg_path_metrics(#[string] data: &str, distance: f64) -> Vec<f64> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        obscura_dom::svg_path::PathMetrics::of(data).map_or_else(Vec::new, |metrics| {
            let point = if distance > 0. { metrics.at(distance).0 } else { metrics.first() };
            vec![metrics.total() as f32 as f64, point.x as f32 as f64, point.y as f32 as f64]
        })
    })).unwrap_or_default()
}

#[cfg(feature = "browser")]
#[op2(fast)]
fn op_connect_frame(state: &OpState, parent_frame_id: u32, node_id: u32) -> f64 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let parent = if parent_frame_id == 0 { Some(state.borrow::<SharedState>().clone()) }
            else { state.borrow::<Rc<RefCell<RealmStates>>>().borrow().by_frame_id(parent_frame_id) };
        let id = parent.and_then(|parent|
            state.borrow::<Rc<RefCell<RealmStates>>>().borrow_mut()
                .connect_frame_context(&parent, NodeId::new(node_id)));
        if id.is_none() {
            tracing::warn!(parent_frame_id, node_id, "rejecting inactive frame owner");
        }
        id.map_or(-1.0, f64::from)
    })).unwrap_or_else(|_| {
        tracing::error!("op_connect_frame panicked");
        -1.0
    })
}

#[op2(fast)]
fn op_frame_context(state: &OpState, frame_id: u32) -> f64 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        state.borrow::<Rc<RefCell<RealmStates>>>().borrow()
            .context_for_frame(frame_id).map_or(-1.0, f64::from)
    })).unwrap_or_else(|_| {
        tracing::error!("op_frame_context panicked");
        -1.0
    })
}

// Relations: child count, parent, indexed/named child, liveness, realm, local owner.
#[op2(fast)]
fn op_frame_relation(
    state: &OpState, context_id: u32, relation: u32, index: u32, #[string] name: &str,
) -> f64 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let registry = state.borrow::<Rc<RefCell<RealmStates>>>().borrow();
        let active = registry.frame_context_active(context_id) == Some(true);
        if relation == 4 { return if active { 1.0 } else { 0.0 }; }
        if !active { return if relation == 0 { 0.0 } else { -1.0 }; }
        if relation == 1 {
            return if context_id == 0 { 0.0 } else {
                registry.frame_contexts.get(&context_id).and_then(|context| context.parent)
                    .map_or(-1.0, f64::from)
            };
        }
        if relation == 5 {
            return if context_id == 0 { 0.0 } else {
                registry.frame_contexts.get(&context_id).and_then(|context| context.frame_id)
                    .filter(|id| registry.frame_timers_active(*id) == Some(true))
                    .map_or(-1.0, f64::from)
            };
        }
        if relation == 6 {
            let Some((owner, node, generation)) = registry.frame_contexts.get(&context_id)
                .and_then(|context| context.owner.as_ref()) else { return -1.0 };
            let caller = if index == 0 { Some(state.borrow::<SharedState>().clone()) }
                else { registry.by_frame_id(index) };
            return caller.filter(|caller| owner.as_ptr() == Rc::as_ptr(caller)
                && caller.borrow().document_generation == *generation)
                .map_or(-1.0, |_| node.index() as f64);
        }
        let mut children = registry.frame_context_children.get(&context_id).into_iter().flatten()
            .copied().filter(|id| registry.frame_context_active(*id) == Some(true));
        match relation {
            0 => children.count() as f64,
            2 => children.skip(index as usize).next().map_or(-1.0, f64::from),
            3 if !name.is_empty() => children.find(|id| {
                let context = &registry.frame_contexts[id];
                if context.name != name { return false; }
                let Some((owner, node, _)) = &context.owner else { return false };
                owner.upgrade().is_some_and(|owner|
                    owner.borrow().dom.as_ref().is_some_and(|dom|
                        dom.with_node(*node, |node| node.get_attribute("name") == Some(name))
                            .unwrap_or(false)))
            }).map_or(-1.0, f64::from),
            _ => -1.0,
        }
    })).unwrap_or_else(|_| {
        tracing::error!("op_frame_relation panicked");
        -1.0
    })
}

#[op2]
#[string]
fn op_frame_name(state: &OpState, context_id: u32, #[string] value: Option<String>) -> String {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut registry = state.borrow::<Rc<RefCell<RealmStates>>>().borrow_mut();
        let Some(context) = registry.frame_contexts.get_mut(&context_id) else { return String::new() };
        if let Some(value) = value { context.name = value; }
        context.name.clone()
    })).unwrap_or_else(|_| {
        tracing::error!("op_frame_name panicked");
        String::new()
    })
}

pub fn build_extension() -> Extension {
    let mut ops = vec![
        op_dom(),
        op_dom_mutation_generation(),
        op_dom_link(),
        op_dom_text_content(),
        op_dom_contains(),
        op_form_owner(),
        op_form_cache_buffer(),
        op_create_select_allocator(),
        op_script_mark_started(),
        op_execute_classic_script(),
        op_script_try_start(),
        op_shadow_attach(),
        op_shadow_root_info(),
        op_import_node(),
        op_adopt_node(),
        op_external_stylesheet_set(),
        op_external_stylesheet_remove(),
        op_external_stylesheet_get(),
        op_stylesheet_generation(),
        op_valid_selector(),
        op_set_top_layer(),
        op_top_layer_state(),
        op_keyframe_property(),
        op_animation_sequence(),
        op_stylesheet_selector_text(),
        op_font_feature_name(),
        op_font_feature_values(),
        op_cssom_stylesheet_has(),
        op_cssom_stylesheet_update(),
        op_cssom_stylesheet_clear(),
        op_runtime_events_enabled(),
        op_console_msg(),
        op_report_browser_exception(),
        #[cfg(feature = "browser")]
        op_fetch_url(),
        #[cfg(feature = "browser")]
        op_blob_url_register(),
        #[cfg(feature = "browser")]
        op_blob_url_revoke(),
        op_svg_path_metrics(),
        op_canvas_path(),
        op_svg_points(),
        op_svg_contains(),
        op_svg_path_bounds(),
        op_svg_transform(),
        op_animation_easing(),
        op_css_matrix(),
        op_matrix_multiply(),
        op_matrix_inverse(),
        op_matrix_rotation(),
        op_matrix_translate(),
        op_matrix_scale(),
        op_matrix_skew(),
        op_matrix_point(),
        #[cfg(feature = "browser")]
        op_fetch_cancel_handle(),
        op_abort_signal_state(),
        #[cfg(feature = "browser")]
        op_fetch_body(),
        #[cfg(feature = "browser")]
        op_get_cookies(),
        #[cfg(feature = "browser")]
        op_set_cookie(),
        #[cfg(feature = "browser")]
        op_storage_access(),
        #[cfg(feature = "browser")]
        op_indexed_db(),
        #[cfg(feature = "browser")]
        op_indexed_db_task(),
        #[cfg(feature = "browser")]
        op_local_storage(),
        #[cfg(feature = "browser")]
        op_session_storage(),
        #[cfg(feature = "browser")]
        op_navigate(),
        #[cfg(feature = "browser")]
        op_navigate_post(),
        #[cfg(feature = "browser")]
        op_session_history(),
        #[cfg(feature = "browser")]
        op_history_traverse(),
        #[cfg(feature = "browser")]
        op_frame_document_ready(),
        op_fingerprint_seed(),
        #[cfg(feature = "browser")]
        op_initial_frame(),
        #[cfg(feature = "browser")]
        op_connect_frame(),
        op_frame_context(),
        op_frame_relation(),
        op_frame_name(),
        op_document_realm_member(),
        #[cfg(feature = "browser")]
        op_relay_initial_frame_message(),
        op_register_document_realm(),
        #[cfg(feature = "browser")]
        op_post_frame_message(),
        #[cfg(feature = "browser")]
        op_post_frame_message_with_ports(),
        #[cfg(feature = "browser")]
        op_take_frame_ports(),
        #[cfg(feature = "browser")]
        op_frame_port_transfer_pending(),
        op_sleep(),
        op_async_runtime_available(),
        op_posted_task(),
        op_posted_task_generation(),
        #[cfg(feature = "browser")]
        op_binding_called(),
        #[cfg(feature = "browser")]
        op_rtc_certificate(),
        op_subtle_digest(),
        op_subtle_hmac(),
        op_subtle_aes_gcm(),
        op_subtle_aes_cbc(),
        op_subtle_aes_ctr(),
        op_subtle_aes_kw(),
        op_subtle_jwk_json(),
        op_subtle_jwk_parse(),
        op_subtle_pbkdf2(),
        op_subtle_hkdf(),
        op_random_bytes(),
        op_url_parse(),
        op_url_set(),
        op_url_resolve(),
        op_document_domain_candidate(),
        #[cfg(feature = "browser")]
        op_add_import_map(),
        op_encoding_for_label(),
        op_text_decode(),
        op_begin_render_task(),
    ];
    #[cfg(all(feature = "native-webgl", target_os = "linux"))]
    ops.extend(crate::runtime::native_canvas::declarations());
    // Only registered when the render feature is compiled in. bootstrap.js
    // probes with typeof before calling, so the op's absence is a clean fallback.
    #[cfg(feature = "render")]
    {
        ops.push(op_set_dynamic_fonts());
        #[cfg(feature = "browser")]
        ops.push(op_load_font_face());
        ops.push(op_selected_font_faces());
        ops.push(op_linked_font_faces());
        #[cfg(feature = "browser")]
        ops.push(op_load_linked_font());
        ops.push(op_font_x_height());
        #[cfg(feature = "browser")]
        ops.push(crate::webgl::op_video_webgl_factory());
        #[cfg(feature = "browser")]
        ops.push(crate::webgl::op_video_webgl());
        ops.push(op_canvas_register_surface());
        ops.push(op_canvas_paint_damage());
        ops.push(op_canvas_draw());
        ops.push(op_canvas_font());
        ops.push(op_canvas_measure());
        ops.push(op_canvas_stroke_contains());
        ops.push(op_canvas_color());
        ops.push(op_image_metadata());
        ops.push(op_load_image_metadata());
        ops.push(op_image_queue_active());
        ops.push(op_layout_geometry());
        ops.push(op_layout_box_metrics());
        ops.push(op_layout_offset_parent());
        ops.push(op_layout_text_range());
        ops.push(op_layout_hit_test());
        ops.push(op_layout_hits());
        ops.push(op_layout_caret());
        ops.push(op_layout_caret_rect());
        ops.push(op_resize_observer_measurements());
        ops.push(op_intersection_observer_measurements());
        ops.push(op_computed_style());
        ops.push(op_css_animation_snapshot());
        ops.push(op_sync_animation_viewport());
        ops.push(op_css_keyframe_declarations());
        ops.push(op_transition_update_pending());
        ops.push(op_update_transition_styles());
        ops.push(op_css_transition_snapshot());
        ops.push(op_css_transition_keyframes());
        ops.push(op_css_animation_control());
        ops.push(op_check_visibility());
        ops.push(op_inner_text());
        ops.push(op_set_hovered());
        ops.push(op_css_supports());
        ops.push(op_media_query_matches());
        ops.push(op_serialize_media_queries());
        ops.push(op_css_property_names());
        ops.push(op_css_pseudo_name());
        ops.push(op_css_scope_bounds());
        ops.push(op_css_specified_value());
        ops.push(op_expand_layout_shorthand());
        ops.push(op_serialize_grid());
        ops.push(op_css_value_components());
        ops.push(op_css_numeric_calculation());
        ops.push(op_container_rule_conditions());
        ops.push(op_layer_names());
        ops.push(op_css_declaration_parts());
        ops.push(op_css_property_rule());
        ops.push(op_counter_style_rule());
        ops.push(op_counter_style_descriptor());
        ops.push(op_register_css_property());
        ops.push(op_specified_text_paint_value());
        ops.push(op_specified_declaration_value());
        ops.push(op_canvas_color_style());
        ops.push(op_specified_image_value());
        ops.push(op_image_shorthand_components());
        ops.push(op_keyframe_name());
        ops.push(op_keyframe_selector());
        ops.push(op_keyframe_number());
        ops.push(op_animation_range());
        ops.push(op_animation_component());
        ops.push(op_expand_animation_shorthand());
        ops.push(op_sample_animation_easing());
        ops.push(op_layout_metrics());
        ops.push(op_element_scroll_metrics());
        ops.push(op_element_scroll_to());
        ops.push(op_scroll_offset());
        ops.push(op_scroll_to());
        ops.push(op_document_timeline_time());
        ops.push(scroll_effects::op_scroll_timeline_metrics());
        ops.push(scroll_effects::op_progress_effect_timing());
        ops.push(crate::view_transition::op_view_snapshot());
        ops.push(crate::view_transition::op_view_snapshot_clear());
        ops.push(crate::view_transition::op_view_snapshot_visible());
        ops.push(crate::view_transition::op_view_captured_elements());
        ops.push(crate::view_transition::op_view_animations());
        ops.push(op_svg_timeline());
        ops.push(op_svg_text_cells());
        ops.push(op_svg_animated_value());
        ops.push(op_waapi_create());
        ops.push(op_waapi_commit_values());
        ops.push(op_waapi_control());
        ops.push(op_resize_frame());
        ops.push(op_svg_viewport_matrix());
        ops.push(op_svg_css_transform());
        ops.push(op_project_rect());
        ops.push(op_unproject_point());
    }
    ops.push(op_frame_preload_scripts());
    ops.push(op_identity());
    ops.push(op_heap_sizes());
    #[cfg(feature = "browser")]
    ops.extend(crate::audio::ops());
    Extension {
        name: "obscura_dom",
        ops: std::borrow::Cow::Owned(ops),
        ..Default::default()
    }
}

#[cfg(test)]
mod memory_size_tests {
    #[test]
    fn memory_sizes_are_quantized_to_chromium_buckets() {
        assert_eq!(super::quantize_memory_size(0.0), 10_000_000.0);
        assert_eq!(super::quantize_memory_size(10_000_000.0), 10_000_000.0);
        assert_eq!(super::quantize_memory_size(10_000_001.0), 10_600_000.0);
        assert_eq!(super::quantize_memory_size(3_700_000_000.0), 3_760_000_000.0);
        assert_eq!(super::quantize_memory_size(9e12), 3_760_000_000.0);
    }
}

#[cfg(feature = "render")]
#[path = "scroll_effects.rs"]
mod scroll_effects;

#[cfg(feature = "render")]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WaapiCreateInput {
    default_keyframe_easing: Option<String>,
    scroll: Option<scroll_effects::ScrollSource>,
    #[serde(default)]
    accumulate_iterations: bool,
    pseudo: Option<String>,
    id: u64,
    node: u32,
    keyframes: Vec<WaapiKeyframeInput>,
    #[serde(default)]
    easing: String,
    #[serde(default)]
    iteration_start: f32,
    #[serde(default)]
    end_delay: f32,
    duration: f32,
    delay: f32,
    iterations: f32,
    #[serde(default)]
    iterations_infinite: bool,
    fill: String,
    direction: String,
    easing_bezier: Option<[f32; 4]>,
    linear_easing: Option<Vec<f32>>,
}

#[cfg(feature = "render")]
#[derive(Deserialize)]
struct WaapiKeyframeInput {
    #[serde(default)]
    composite: String,
    #[serde(default)]
    easing: String,
    #[serde(default)]
    properties: std::collections::BTreeMap<String, String>,
    offset: f32,
    opacity: Option<f32>,
    transform: Option<String>,
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_document_timeline_time(state: &OpState, frame_id: u32) -> f64 {
    let shared = frame_state(state, frame_id);
    let time = document_task_time(&shared.borrow());
    time
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_svg_text_cells(state: &OpState, frame_id: u32, node: u32) -> Vec<[f32; 9]> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = frame_state(state, frame_id);
        let mut state = shared.try_borrow_mut().ok()?;
        ensure_prepared_render(&mut state)?;
        Some(state.prepared_render.as_ref()?.svg_text_cells(state.dom.as_ref()?, NodeId::new(node)))
    })).ok().flatten().unwrap_or_default()
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_svg_timeline(state: &OpState, frame_id: u32, node: u32, #[string] action: &str, value: f64) -> f64 {
    let shared = frame_state(state, frame_id);
    let Ok(mut state) = shared.try_borrow_mut() else { return f64::NAN };
    let now = document_task_time(&state) / 1000.;
    let ObscuraState {dom, animation_timeline, ..} = &mut *state;
    let Some(tree) = dom.as_ref() else { return f64::NAN };
    let id = NodeId::new(node);
    if action == "viewScale" { return f64::from(tree.svg_view_scale(id)); }
    if action == "setViewScale" {
        if tree.set_svg_view_scale(id, value as f32) {
            invalidate_cssom_render(&mut state);
            state.activity_generation = state.activity_generation.wrapping_add(1);
        }
        return value;
    }
    let result = animation_timeline.svg.control(tree, NodeId::new(node), action, value, now);
    if matches!(action, "pause" | "unpause" | "seek" | "begin" | "end") {
        invalidate_cssom_render(&mut state);
    }
    result
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_svg_animated_value(state: &OpState, frame_id: u32, node: u32, #[string] name: &str) -> Option<String> {
    let shared = frame_state(state, frame_id);
    let state = shared.try_borrow().ok()?;
    state.animation_timeline.svg.animated_value(state.dom.as_ref()?, NodeId::new(node), name, document_task_time(&state) / 1000.)
}

#[cfg(feature = "render")]
fn document_task_time(gs: &ObscuraState) -> f64 {
    if let Some(time) = gs.frame_clock { return time; }
    if let Some((generation, time)) = gs.timeline_read.get() {
        if generation == gs.animation_task_generation { return time; }
    }
    let time = gs.animation_timeline_origin.elapsed().as_secs_f64() * 1000.0;
    gs.timeline_read.set(Some((gs.animation_task_generation, time)));
    time
}

#[cfg(feature = "render")]
pub(crate) fn waapi_document_time_ms(state: &ObscuraState) -> f32 {
    state.frame_clock.unwrap_or_else(|| state.animation_timeline_origin.elapsed().as_secs_f64() * 1000.0) as f32
}

#[cfg(feature = "render")]
fn invalidate_waapi_render(state: &mut ObscuraState, node: NodeId) {
    // Adding or controlling one effect changes the animation cascade only for
    // its target. Keep the previous style graph available to the
    // retained planner instead of turning every animation setup into a full
    // document cascade. The bounded mutation queue remains the safety valve
    // for genuinely broad animation bursts.
    if state.prepared_render.is_some()
        && !queue_retained_style_mutation(
            &mut state.pending_style_mutations,
            obscura_render::RetainedStyleMutation::WaapiAnimation { node },
        )
    {
        state.prepared_render = None;
        state.pending_style_mutations.clear();
    }
    state.resolved_scroll = None;
    state.activity_generation = state.activity_generation.wrapping_add(1);
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_waapi_create(state: &OpState, frame: u32, #[string] input: &str) -> bool {
    let Ok(mut input) = serde_json::from_str::<WaapiCreateInput>(input) else {
        return false;
    };
    if !input.duration.is_finite()
        || input.duration < 0.0
        || !input.delay.is_finite()
        || !input.iterations.is_finite()
        || input.iterations < 0.0
        || input.keyframes.is_empty()
    {
        return false;
    }
    let shared = frame_state(state, frame);
    let source = input.scroll.as_ref().map(|input| frame_state(state, input.frame));
    let mut state = shared.borrow_mut();
    let node = NodeId::new(input.node);
    if state
        .dom
        .as_ref()
        .and_then(|dom| dom.get_node(node))
        .is_none()
    {
        return false;
    }
    let start_time_ms = document_task_time(&state) as f32;
    let fill_mode = match input.fill.as_str() {
        "forwards" => obscura_render::AnimationFillMode::Forwards,
        "backwards" => obscura_render::AnimationFillMode::Backwards,
        "both" => obscura_render::AnimationFillMode::Both,
        _ => obscura_render::AnimationFillMode::None,
    };
    let direction = match input.direction.as_str() {
        "reverse" => obscura_render::AnimationDirection::Reverse,
        "alternate" => obscura_render::AnimationDirection::Alternate,
        "alternate-reverse" => obscura_render::AnimationDirection::AlternateReverse,
        _ => obscura_render::AnimationDirection::Normal,
    };
    let iterations = if input.iterations_infinite {
        f32::INFINITY
    } else {
        input.iterations
    };
    let properties = input.keyframes.iter_mut().filter(|frame| !frame.properties.is_empty())
        .map(|frame| (frame.offset, std::mem::take(&mut frame.easing), std::mem::take(&mut frame.composite), std::mem::take(&mut frame.properties))).collect();
    state
        .animation_timeline
        .register_waapi_properties(obscura_render::WaapiAnimation {
        id: input.id,
        node,
            keyframes: input
                .keyframes
                .into_iter()
                .map(|frame| obscura_render::WaapiKeyframe {
            offset: frame.offset.clamp(0.0, 1.0),
            opacity: frame.opacity.map(|value| value.clamp(0.0, 1.0)),
            transform: frame.transform,
                })
                .collect(),
        timing: obscura_render::AnimationTiming {
            duration_ms: input.duration,
            delay_ms: input.delay,
            iteration_count: iterations,
            direction,
            fill_mode,
            play_state: obscura_render::AnimationPlayState::Running,
        },
        easing: input.easing_bezier,
        linear_easing: input.linear_easing,
        start_time_ms,
        hold_time_ms: None,
        play_state: obscura_render::WaapiPlayState::Running,
    }, properties, input.iteration_start, input.end_delay, &input.easing, input.pseudo, input.accumulate_iterations);
    if let Some(easing) = input.default_keyframe_easing {
        state.animation_timeline.set_waapi_keyframe_easing(input.id, &easing);
    }
    if let Some((input_scroll, source)) = input.scroll.zip(source) {
        if let Some(effect) = scroll_effects::ScrollEffect::new(input_scroll, &source, &shared, state.document_generation,
            input.duration, input.delay, input.end_delay, iterations) {
            state.animation_timeline.set_progress_sample(input.id, None, None, (false, false), (0., 0., 0.));
            state.scroll_effects.insert(input.id, effect);
        }
    }
    invalidate_waapi_render(&mut state, node);
    true
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_waapi_commit_values(state: &OpState, frame: u32, id: f64, time: f64) -> Option<String> {
    if !time.is_finite() { return None; }
    let shared = frame_state(state, frame);
    let mut state = shared.borrow_mut();
    sample_live_document_animations(&mut state);
    let base = document_base_url_for_javascript_task(&state);
    let id = id as u64;
    let node = state.animation_timeline.waapi_node(id)?;
    let (mut timeline, names) = state.animation_timeline.through_waapi_effect(id, time as f32)?;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let ObscuraState { dom, viewport, render_resources, dynamic_fonts, stylesheet_cache, render_media, animation_sample, .. } = &mut *state;
        let dom = dom.as_ref()?;
        let prepared = obscura_render::prepare_dom_with_dynamic_fonts_and_stylesheet_cache_for_media_with_animation_state(
            dom, *viewport, base.as_deref(), render_resources, dynamic_fonts, stylesheet_cache, *render_media, *animation_sample, &mut timeline
        )?;
        let mut values = prepared.computed_style(node)?;
        if names.iter().any(|name| name == "transform") {
            if let Some(list) = prepared.computed_transform_list(node) { values.insert("transform", list); }
        }
        if let Some(obscura_render::LineHeight::Ratio(ratio)) = prepared.layout().styles.get(&node).and_then(|s| s.line_height) {
            values.insert("line-height", ratio.to_string());
        }
        values.extend(prepared.computed_svg_paint(dom, node));
        prepared.add_resolved_insets(dom, node, &mut values);
        let mut values = values.into_iter().map(|(k,v)| (k.to_owned(),v)).collect::<std::collections::HashMap<_,_>>();
        values.extend(prepared.computed_custom_properties(node).unwrap_or_default());
        let declarations: Vec<_> = names.into_iter().filter_map(|name| values.remove(&name).map(|value| (name, value))).collect();
        serde_json::to_string(&declarations).ok()
    })).ok().flatten()
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_waapi_control(state: &OpState, frame: u32, id: f64, #[string] action: &str, value: f64) -> bool {
    if !id.is_finite() || id < 0.0 {
        return false;
    }
    let shared = frame_state(state, frame);
    let mut state = shared.borrow_mut();
    let id = id as u64;
    let Some(node) = state.animation_timeline.waapi_node(id) else {
        return false;
    };
    let document_time = document_task_time(&state) as f32;
    let changed = match action {
        "anchor" | "align" => state.scroll_effects.get_mut(&id).is_some_and(|effect| effect.align(action == "align")),
        "cancel" => {
            state.scroll_effects.remove(&id);
            state.animation_timeline.cancel_waapi(id)
        }
        "finish" => state.animation_timeline.finish_waapi(id),
        "pause" => state.animation_timeline.set_waapi_play_state(
            id,
            obscura_render::WaapiPlayState::Paused,
            document_time,
        ),
        "play" => state.animation_timeline.set_waapi_play_state(
            id,
            obscura_render::WaapiPlayState::Running,
            document_time,
        ),
        "playbackRate" if value.is_finite() => state.animation_timeline.set_waapi_playback_rate(id, document_time, value as f32),
        "currentTime" if value.is_finite() => {
            state
                .animation_timeline
                .set_waapi_current_time(id, document_time, value as f32)
        }
        _ => false,
    };
    if changed {
        if let Some(effect) = state.scroll_effects.get_mut(&id) { effect.invalidate(); }
        invalidate_waapi_render(&mut state, node);
    }
    changed
}

// Rendering and JS URL reflection share one document-generation cache. Geometry
// and image getters must not run a whole-document selector on every read.
pub(crate) fn document_base_url(state: &ObscuraState) -> Option<String> {
    base_values_memoized(state).0
}

fn resolve_document_base_url(document_url: &str, base_href: Option<&str>) -> Option<String> {
    let document_url = url::Url::parse(document_url).ok()?;
    match base_href {
        // https://html.spec.whatwg.org/multipage/semantics.html#set-the-frozen-base-url
        // A data: or javascript: base falls back to the document URL. Accepting it would instead
        // make every later relative resolution fail.
        Some(href) => match document_url.join(href) {
            Ok(base) if base.scheme() != "data" && base.scheme() != "javascript" => {
                Some(base.to_string())
            }
            _ => Some(document_url.to_string()),
        },
        None => Some(document_url.to_string()),
    }
}

/// The raw `href` attribute of the first `<base href>`, unresolved. The JS layer needs it after
/// `history.pushState`: the document URL has moved, only JS knows the new one, so only JS can
/// resolve a relative base against it.
fn document_base_href(state: &ObscuraState) -> Option<String> {
    state.dom.as_ref().and_then(|dom| {
        dom.query_selector("base[href]")
            .ok()
            .flatten()
            .and_then(|id| {
                dom.get_node(id)
                    .and_then(|node| node.get_attribute("href").map(str::to_string))
            })
    })
}

/// What the cached values were computed from. If any of the three changes, they are recomputed.
pub struct BaseUrlCache {
    activity_generation: u64,
    document_generation: u64,
    #[cfg(feature = "render")]
    task_generation: u64,
    url: String,
    resolved: Option<String>,
    raw_href: Option<String>,
}

/// Both base values behind a cache. Uncached, each one walks the tree and runs the selector
/// engine, which would make `a.href` an O(nodes) read.
fn base_values_memoized(state: &ObscuraState) -> (Option<String>, Option<String>) {
    let document_url = state.about_base_url.as_deref().unwrap_or(&state.url);
    if let Some(cached) = state.base_url_cache.borrow().as_ref() {
        if cached.activity_generation == state.activity_generation
            && cached.document_generation == state.document_generation
            && cached.url == document_url
        {
            return (cached.resolved.clone(), cached.raw_href.clone());
        }
    }
    // Resolve both forms from the same first <base href>. Keep the existing
    // conservative mutation key so reordering/removal and URL changes are seen.
    let raw_href = document_base_href(state);
    let resolved = resolve_document_base_url(document_url, raw_href.as_deref());
    *state.base_url_cache.borrow_mut() = Some(BaseUrlCache {
        activity_generation: state.activity_generation,
        document_generation: state.document_generation,
        #[cfg(feature = "render")]
        task_generation: state.animation_task_generation,
        url: document_url.to_string(),
        resolved: resolved.clone(),
        raw_href: raw_href.clone(),
    });
    (resolved, raw_href)
}

pub(crate) fn document_base_url_memoized(state: &ObscuraState) -> Option<String> {
    base_values_memoized(state).0
}

pub(crate) fn document_base_href_memoized(state: &ObscuraState) -> Option<String> {
    base_values_memoized(state).1
}

#[cfg(feature = "render")]
fn sync_embedded_svg_documents(state: &mut ObscuraState) {
    if state.embedded_svg_documents.is_empty() { return; }
    let mut changed = false;
    state.embedded_svg_documents.retain(|&id, link| {
        let current_owner = state.document_generation == link.owner_generation && state.dom.as_ref().is_some_and(|dom|
            dom.node_allocation_generation(id) == Some(link.allocation) && dom.is_connected(id) && dom.with_node(id, |n| {
                let key = if n.as_element().is_some_and(|e| e.local.as_ref() == "object") { "data" } else { "src" };
                n.get_attribute(key) == Some(link.source.as_str())
            }).unwrap_or(false));
        let Some(child) = link.child.upgrade().filter(|_| current_owner) else {
            state.render_resources.forget_embedded_svg(id);
            changed = true;
            return false;
        };
        let Ok(child) = child.try_borrow() else { return true; };
        if link.generation != Some(child.activity_generation) {
            if let Some(dom) = child.dom.as_ref() { state.render_resources.update_embedded_svg(id, dom); }
            link.generation = Some(child.activity_generation);
            changed = true;
        }
        true
    });
    if changed {
        state.prepared_render = None;
        state.resolved_scroll = None;
        state.frame_layout_generation = state.frame_layout_generation.wrapping_add(1);
    }
}

#[cfg(feature = "render")]
pub(crate) fn ensure_prepared_render(
    state: &mut ObscuraState,
) -> Option<&obscura_render::PreparedRender> {
    let base_url = document_base_url(state);
    ensure_prepared_render_with_base_url(state, base_url)
}

#[cfg(feature = "render")]
fn ensure_prepared_render_with_base_url(
    state: &mut ObscuraState,
    base_url: Option<String>,
) -> Option<&obscura_render::PreparedRender> {
    sync_embedded_svg_documents(state);
    let viewport = state.viewport;
    let render_media = state.render_media;
    let animation_sample = state.animation_sample;
    let incompatible = state.prepared_render.as_ref().is_some_and(|prepared| {
        prepared.viewport() != viewport || prepared.base_url() != base_url.as_deref()
    });
    let needs_rebuild = state.prepared_render.as_ref().map_or(true, |prepared| {
        incompatible || prepared.animation_sample() != animation_sample
    }) || !state.pending_style_mutations.is_empty();
    if needs_rebuild {
        if let Some(dom) = state.dom.as_ref() {
            state.animation_timeline.materialize_start_candidates(dom);
        }
        let previous = (!incompatible && render_media == obscura_render::CssMediaType::Screen)
            .then(|| state.prepared_render.take())
            .flatten();
        let mut paint_nodes = Vec::new();
        let mut scoped_layout = false;
        let mutations = std::mem::take(&mut state.pending_style_mutations);
        // Anti-panic boundary: style and layout run inside a JS op (a geometry
        // read), and deno_core's op callbacks are `extern "C"`, so a panic in
        // the layout engine would abort the process. A page whose layout
        // panics loses its layout for this read instead.
        let prepared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let dom = state.dom.as_ref()?;
            let probe = previous.as_ref().filter(|p| state.observing_video && !p.has_active_css_animations())
                .and_then(|p| obscura_render::frame_change::VideoStyleProbe::capture(dom, p, &mut state.stylesheet_cache, &mutations));
            let next = match previous {
                Some(previous) => obscura_render::prepare_dom_with_retained_styles_with_animation_state(
                    dom,
                    viewport,
                    base_url.as_deref(),
                    &mut state.render_resources,
                    &state.dynamic_fonts,
                    &mut state.stylesheet_cache,
                    previous,
                    &mutations,
                    animation_sample,
                    &mut state.animation_timeline,
                )
                .or_else(|| {
                    obscura_render::prepare_dom_with_dynamic_fonts_and_stylesheet_cache_with_animation_state(
                        dom,
                        viewport,
                        base_url.as_deref(),
                        &mut state.render_resources,
                        &state.dynamic_fonts,
                        &mut state.stylesheet_cache,
                        animation_sample,
                        &mut state.animation_timeline,
                    )
                })?,
                None => match render_media {
                    obscura_render::CssMediaType::Screen => obscura_render::prepare_dom_with_dynamic_fonts_and_stylesheet_cache_with_animation_state(
                        dom,
                        viewport,
                        base_url.as_deref(),
                        &mut state.render_resources,
                        &state.dynamic_fonts,
                        &mut state.stylesheet_cache,
                        animation_sample,
                        &mut state.animation_timeline,
                    )?,
                    _ => obscura_render::prepare_dom_with_dynamic_fonts_and_stylesheet_cache_for_media_with_animation_state(
                        dom,
                        viewport,
                        base_url.as_deref(),
                        &mut state.render_resources,
                        &state.dynamic_fonts,
                        &mut state.stylesheet_cache,
                        render_media,
                        animation_sample,
                        &mut state.animation_timeline,
                    )?,
                },
            };
            let change = if next.advanced_composite_sample() {
                FrameChange::Composite
            } else if let Some(probe) = probe.filter(|_| !next.has_active_css_animations()) {
                let impact = probe.finish_with_raster_changes(&next, |node, effect| paint_nodes.push((node, effect)));
                scoped_layout = impact == FrameChange::Layout && !paint_nodes.is_empty();
                match impact { FrameChange::Nothing => FrameChange::Layout, change => change }
            } else {
                FrameChange::Layout
            };
            Some((next, change))
        }));
        let (prepared, change) = match prepared {
            Ok(prepared) => prepared?,
            Err(_) => {
                tracing::error!("layout panicked; the page has no layout for this read");
                return None;
            }
        };
        if animation_sample.mode == obscura_render::AnimationSampleMode::DocumentTime {
            state.animation_timeline.clear_start_candidates();
        }
        let connected = state.dom.as_ref().map(shadow_including_connected_nodes);
        if let Some(connected) = connected {
            state
                .animation_timeline
                .retain_nodes(|node| connected.contains(&node));
        }
        if state.observing_video {
            state.unscoped_raster_change |= prepared.advanced_composite_sample();
            if change == FrameChange::Layout && !scoped_layout {
                state.drop_video_nodes("layout preparation: no scoped layout");
            } else {
                for (node, effect) in paint_nodes { state.add_frame_paint_node(node, effect); }
            }
        }
        let generation = match change {
            FrameChange::Composite => &mut state.frame_composite_generation,
            FrameChange::Paint => &mut state.frame_paint_generation,
            _ => &mut state.frame_layout_generation,
        };
        *generation = generation.wrapping_add(1);
        state.prepared_render = Some(prepared);
        state.resolved_scroll = None;
    }
    state.prepared_render.as_ref()
}

#[cfg(feature = "render")]
pub use obscura_render::frame_change::{FrameChange, FrameKey};

#[cfg(feature = "render")]
pub(crate) fn view_capture_generation(state: &ObscuraState) -> [u64; 5] {
    [state.frame_composite_generation, state.frame_paint_generation, state.frame_layout_generation,
        state.scroll_generation, state.dom.as_ref().map_or(0, |dom| dom.external_stylesheet_generation())]
}

#[cfg(feature = "render")]
pub(crate) fn prepared_video_frame_key(
    state: &mut ObscuraState, region: obscura_render::CaptureRegion, background: [u8; 4],
) -> Option<FrameKey> {
    sync_embedded_svg_documents(state);
    if state.view_transitions.active() { return None; }
    if !state.observing_video {
        static NEXT_REALM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        state.video_realm = NEXT_REALM.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        state.observing_video = true;
    }
    state.prepared_render.as_ref().zip(state.dom.as_ref()).and_then(|(prepared, dom)| {
        let active = prepared.has_active_css_animations();
        if (active && !prepared.advanced_composite_sample()) || prepared.animation_sample() != state.animation_sample
            || !state.pending_style_mutations.is_empty()
            || !state.render_resource_in_flight.is_empty() || state.render_resources.has_sync_misses()
            || state.animation_timeline.has_pending_start_candidates() {
            return None;
        }
        Some(FrameKey { realm: state.video_realm, document: state.document_generation, activity: state.activity_generation,
            classified_activity: state.frame_classified_activity, composite: state.frame_composite_generation,
            paint: state.frame_paint_generation, active,
            layout: state.frame_layout_generation, stylesheet: dom.external_stylesheet_generation(),
            scroll: state.scroll_generation, viewport: state.viewport, region, background })
    })
}

#[cfg(feature = "render")]
fn document_base_url_for_javascript_task(state: &ObscuraState) -> Option<String> {
    // CSSOM reads in one JS task share base resolution. Refresh next task
    // as native DomTree edits need not increment the JS activity counter.
    if state.base_url_cache.borrow().as_ref().is_some_and(|cached| {
        cached.task_generation != state.animation_task_generation
    }) {
        *state.base_url_cache.borrow_mut() = None;
    }
    document_base_url_memoized(state)
}

/// Prepare enough state for a geometry-only CSSOM consumer. A forward sample
/// with only paint effects may read the retained layout without resampling its
/// styles. `animation_sample` on PreparedRender remains behind intentionally,
/// making a later paint or computed-style consumer take the exact path above.
#[cfg(feature = "render")]
fn ensure_prepared_geometry(state: &mut ObscuraState) -> Option<&obscura_render::PreparedRender> {
    sync_embedded_svg_documents(state);
    let base_url = document_base_url_for_javascript_task(state);
    let reusable = state.pending_style_mutations.is_empty()
        && !state.animation_timeline.has_pending_start_candidates()
        && state.prepared_render.as_ref().is_some_and(|prepared| {
            prepared.viewport() == state.viewport
                && prepared.base_url() == base_url.as_deref()
                && (prepared.animation_sample() == state.animation_sample
                    || prepared.can_reuse_geometry_for_animation_sample(state.animation_sample))
        });
    if reusable {
        return state.prepared_render.as_ref();
    }
    ensure_prepared_render_with_base_url(state, base_url)
}

/// Prepare untransformed CSSOM View box metrics. A pending inline transform
/// must change visual rectangles and paint, but it cannot change client or
/// offset sizes. Keep that narrow distinction so libraries may measure while
/// composing transforms without rebuilding layout after every write.
#[cfg(feature = "render")]
fn ensure_prepared_box_metrics(
    state: &mut ObscuraState,
    target: NodeId,
) -> Option<&obscura_render::PreparedRender> {
    sync_embedded_svg_documents(state);
    let base_url = document_base_url_for_javascript_task(state);
    let target_ancestors = state
        .dom
        .as_ref()
        .map(|dom| dom.ancestors(target))
        .unwrap_or_default();
    let paint_only_inline_styles = !state.pending_style_mutations.is_empty()
        && state.pending_style_mutations.iter().all(|mutation| {
            matches!(
                mutation,
                obscura_render::RetainedStyleMutation::Attribute(attribute)
                    if attribute.name.eq_ignore_ascii_case("style")
                        && !target_ancestors.contains(&attribute.node)
                        && obscura_render::style::inline_style_change_preserves_box_metrics(
                            attribute.old_value.as_deref(),
                            attribute.new_value.as_deref(),
                        )
            )
        });
    let reusable = (!state.animation_timeline.has_pending_start_candidates()
        || paint_only_inline_styles)
        && state.prepared_render.as_ref().is_some_and(|prepared| {
            prepared.viewport() == state.viewport
                && prepared.base_url() == base_url.as_deref()
                && (prepared.animation_sample() == state.animation_sample
                    || prepared.can_reuse_geometry_for_animation_sample(state.animation_sample))
        })
        && (state.pending_style_mutations.is_empty() || paint_only_inline_styles);
    if reusable {
        return state.prepared_render.as_ref();
    }
    ensure_prepared_render_with_base_url(state, base_url)
}

#[cfg(feature = "render")]
pub(crate) fn sample_live_document_animations(state: &mut ObscuraState) {
    sample_document_clock(state);
    if !state.scroll_effects.is_empty() { scroll_effects::update(state); }
}

#[cfg(feature = "render")]
fn sample_document_clock(state: &mut ObscuraState) {
    if state.frame_clock.is_some() || state.animation_sampled_task_generation == state.animation_task_generation {
        return;
    }
    state.animation_sampled_task_generation = state.animation_task_generation;
    let sample = obscura_render::AnimationSample::document(document_task_time(state) as f32);
    if state.animation_sample == sample {
        return;
    }
    if sample.time.milliseconds > state.animation_sample.time.milliseconds
        && state.animation_sample.mode == obscura_render::AnimationSampleMode::DocumentTime
        && state.pending_style_mutations.is_empty()
        && state
            .prepared_render
            .as_mut()
            .is_some_and(|prepared| prepared.advance_inactive_animation_sample_time(sample.time))
    {
        state.animation_sample = sample;
        return;
    }
    let forward_document_sample = sample.mode == obscura_render::AnimationSampleMode::DocumentTime
        && state.animation_sample.mode == obscura_render::AnimationSampleMode::DocumentTime
        && sample.time.milliseconds > state.animation_sample.time.milliseconds;
    state.animation_sample = sample;
    if !forward_document_sample {
        state.prepared_render = None;
        state.pending_style_mutations.clear();
    }
    state.resolved_scroll = None;
}

pub(crate) fn begin_animation_task(state: &mut ObscuraState) {
    state.animation_task_generation = state.animation_task_generation.wrapping_add(1);
}

#[op2(fast)]
fn op_begin_render_task(state: &OpState, frame_id: u32) {
    let shared = frame_state(state, frame_id);
    begin_animation_task(&mut shared.borrow_mut());
}

#[cfg(feature = "render")]
pub(crate) fn ensure_resolved_scroll(state: &mut ObscuraState) -> Option<()> {
    ensure_resolved_scroll_for_consumer(state, false)
}

#[cfg(feature = "render")]
pub(crate) fn ensure_resolved_scroll_for_geometry(state: &mut ObscuraState) -> Option<()> {
    ensure_resolved_scroll_for_consumer(state, true)
}

#[cfg(feature = "render")]
fn ensure_resolved_scroll_for_consumer(
    state: &mut ObscuraState,
    geometry_only: bool,
) -> Option<()> {
    if geometry_only {
        ensure_prepared_geometry(state)?;
    } else {
        ensure_prepared_render(state)?;
    }
    resolve_prepared_scroll(state)
}

#[cfg(feature = "render")]
fn resolve_prepared_scroll(state: &mut ObscuraState) -> Option<()> {
    if state
        .resolved_scroll
        .as_ref()
        .is_some_and(|(generation, _)| *generation == state.scroll_generation)
    {
        return Some(());
    }

    let valid = state
        .prepared_render
        .as_ref()?
        .scroll_container_nodes()
        .collect::<HashSet<_>>();
    let snapshot = {
        let dom = state.dom.as_ref()?;
        state.prepared_render.as_ref()?.resolve_scroll_state(
            dom,
            state.scroll_offset,
            &state.element_scroll_offsets,
        )
    };
    state.scroll_offset = snapshot.root_offset();
    for node in valid {
        let offset = state
            .prepared_render
            .as_ref()?
            .element_scroll_metrics(node, &snapshot)
            .map(|metrics| metrics.offset)
            .unwrap_or((0.0, 0.0));
        if offset == (0.0, 0.0) {
            state.element_scroll_offsets.remove(&node);
        } else {
            state.element_scroll_offsets.insert(node, offset);
        }
    }
    state.resolved_scroll = Some((state.scroll_generation, snapshot));
    Some(())
}

#[cfg(feature = "render")]
fn image_metadata_json(
    current_src: String,
    density: f32,
    known: bool,
    dimensions: Option<(f32, f32)>,
) -> serde_json::Value {
    if !known {
        return serde_json::json!({
            "state": "pending",
            "currentSrc": current_src,
            "density": density,
        });
    }
    match dimensions {
        Some((width, height)) => serde_json::json!({
            "state": "loaded",
            "ok": true,
            "currentSrc": current_src,
            "density": density,
            "width": width,
            "height": height,
        }),
        None => serde_json::json!({
            "state": "error",
            "ok": false,
            "currentSrc": current_src,
            "density": density,
        }),
    }
}

#[cfg(feature = "render")]
pub(crate) fn image_request_profile(dom: &DomTree, node_id: NodeId) -> ImageRequestProfile {
    match dom
        .get_node(node_id)
        .and_then(|node| node.get_attribute("crossorigin").map(str::to_owned))
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("use-credentials") => ImageRequestProfile::CorsInclude,
        Some(_) => ImageRequestProfile::CorsSameOrigin,
        None => ImageRequestProfile::NoCorsInclude,
    }
}

#[cfg(feature = "native-webgl")]
pub(crate) struct WebGlImageProvenance {
    bytes: std::sync::Weak<[u8]>,
    document_generation: u64,
    origin_clean: bool,
}

/// Only the exact successful response bytes carry an origin-clean decision.
/// Cache eviction, replacement, a different request profile, or a new document
/// must not inherit the previous response's permission to expose pixels.
#[cfg(feature = "native-webgl")]
pub(crate) fn webgl_image_origin_clean(
    state: &ObscuraState,
    node: NodeId,
    bytes: &Arc<[u8]>,
) -> bool {
    let Some(dom) = state.dom.as_ref() else { return false; };
    let Some((url, _, known, dimensions)) = profiled_cached_image_metadata(state, node) else {
        return false;
    };
    if !known || dimensions.is_none() { return false; }
    // Data URLs contain their own image bytes and do not expose another origin.
    if url::Url::parse(&url).is_ok_and(|url| url.scheme() == "data") { return true; }
    let profile = image_request_profile(dom, node);
    state.webgl_image_provenance.get(&(url, profile)).is_some_and(|record| {
        record.origin_clean
            && record.document_generation == state.document_generation
            && record.bytes.upgrade().is_some_and(|recorded| Arc::ptr_eq(&recorded, bytes))
    })
}

#[cfg(feature = "native-webgl")]
pub(crate) fn record_webgl_image_provenance(
    state: &mut ObscuraState,
    url: String,
    profile: ImageRequestProfile,
    bytes: std::sync::Weak<[u8]>,
    origin_clean: bool,
) {
    if state.webgl_image_provenance.len() >= 256 {
        state.webgl_image_provenance.retain(|_, record| record.bytes.strong_count() > 0
            && record.document_generation == state.document_generation);
    }
    let key = (url, profile);
    if state.webgl_image_provenance.len() < 256 || state.webgl_image_provenance.contains_key(&key) {
        state.webgl_image_provenance.insert(key, WebGlImageProvenance {
            bytes, document_generation: state.document_generation, origin_clean,
        });
    }
}

#[cfg(all(test, feature = "native-webgl"))]
#[test]
fn webgl_image_provenance_cannot_transfer_to_replaced_bytes_documents_or_frames() {
    let mut state = ObscuraState::new();
    state.url = "https://example.test/page".into();
    state.dom = Some(obscura_dom::parse_html("<img id='image' src='/image.png'>"));
    let node = state.dom.as_ref().unwrap().get_element_by_id("image").unwrap();
    let bytes: Arc<[u8]> = Arc::from(BASE64.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAACCAYAAACZgbYnAAAAEklEQVR4nGM4ocHVwCAS8MEBAA74Aw89gdiZAAAAAElFTkSuQmCC").unwrap());
    let url = "https://example.test/image.png".to_string();
    let profile = ImageRequestProfile::NoCorsInclude;
    state.render_resources.seed_image_shared(url.clone(), profile, bytes.clone());
    assert!(!webgl_image_origin_clean(&state, node, &bytes), "unrecorded responses cannot expose pixels");
    record_webgl_image_provenance(&mut state, url.clone(), profile, Arc::downgrade(&bytes), true);
    assert!(webgl_image_origin_clean(&state, node, &bytes));
    let replacement: Arc<[u8]> = Arc::from(bytes.to_vec());
    state.render_resources.seed_image_shared(url.clone(), profile, replacement.clone());
    assert!(!webgl_image_origin_clean(&state, node, &replacement), "identical contents are not the same response");
    state.render_resources.seed_image_shared(url.clone(), profile, bytes.clone());
    state.document_generation += 1;
    assert!(!webgl_image_origin_clean(&state, node, &bytes), "document identity must match");
    state.document_generation -= 1;
    let mut child = ObscuraState::new();
    child.inherit_resources(&state);
    child.url = state.url.clone();
    child.dom = Some(obscura_dom::parse_html("<img id='image' src='/image.png'>"));
    let child_node = child.dom.as_ref().unwrap().get_element_by_id("image").unwrap();
    child.render_resources.seed_image_shared(url.clone(), profile, bytes.clone());
    assert!(!webgl_image_origin_clean(&child, child_node, &bytes), "frame resource inheritance must not copy provenance");
    state.dom.as_mut().unwrap().with_node_mut(node, |image| image.set_attribute("crossorigin", "anonymous".into()));
    state.render_resources.seed_image_shared(url, ImageRequestProfile::CorsSameOrigin, bytes.clone());
    assert!(!webgl_image_origin_clean(&state, node, &bytes), "request profiles cannot share permission");
}

#[cfg(feature = "render")]
fn profiled_cached_image_metadata(
    gs: &ObscuraState,
    node_id: NodeId,
) -> Option<(String, f32, bool, Option<(f32, f32)>)> {
    let dom = gs.dom.as_ref()?;
    let base_url = document_base_url(gs);
    gs.render_resources.cached_image_element_metadata(
        dom,
        node_id,
        gs.viewport,
        base_url.as_deref(),
    )
}

#[cfg(feature = "render")]
fn cached_image_metadata_for_node(gs: &ObscuraState, node_id: NodeId) -> String {
    let mut metadata = match profiled_cached_image_metadata(gs, node_id) {
        Some((current_src, density, known, dimensions)) => {
            image_metadata_json(current_src, density, known, dimensions)
        }
        None => serde_json::json!({ "ok": false, "currentSrc": "" }),
    };
    if has_page_transport(gs) {
        metadata["pageTransport"] = serde_json::Value::Bool(true);
    }
    metadata.to_string()
}

/// Probe one ordinary `<img>` through the renderer's page-scoped resource
/// cache. This op is intentionally cache-only. Lifecycle getters call it
/// synchronously and must never open a socket or wait on network I/O.
#[cfg(feature = "render")]
#[op2]
#[string]
fn op_image_metadata(state: &OpState, nid: u32, cached_only: bool, frame_id: u32) -> String {
    // Resolve the calling frame's document: a frame's node ids are not the page's.
    let shared = frame_state(state, frame_id);
    let gs = shared.borrow();
    let node_id = NodeId::new(nid);
    let is_image = gs.dom.as_ref().is_some_and(|dom| {
        dom.get_node(node_id).is_some_and(|node| {
            node.as_element()
                .is_some_and(|element| element.local.as_ref() == "img")
        })
    });
    if !is_image {
        return serde_json::json!({ "ok": false, "currentSrc": "" }).to_string();
    }
    if !cached_only {
        // Source assignments may retry failed requests; getters and layout
        // only observe the current outcome and must not restart it.
        let request = gs.dom.as_ref().and_then(|dom| {
            let (url, _, _, _) = profiled_cached_image_metadata(&gs, node_id)?;
            Some((url, image_request_profile(dom, node_id)))
        });
        drop(gs);
        let mut gs = shared.borrow_mut();
        if let Some((url, profile)) = request {
            gs.render_resources.retry_html_image_request(node_id, &url, profile);
        }
        return cached_image_metadata_for_node(&gs, node_id);
    }
    cached_image_metadata_for_node(&gs, node_id)
}

/// Compatibility path for standalone render runtimes which deliberately
/// install an in-memory `RenderResourceLoader` but have no owning page
/// transport. Browser pages install their transport before page script runs;
/// their caches are cache-only (`fresh_render_resources`), so neither this
/// path nor layout/paint can open a synchronous request for them.
#[cfg(feature = "render")]
fn load_image_metadata_without_page_transport(gs: &mut ObscuraState, node_id: NodeId) -> String {
    let base_url = document_base_url(&gs);
    let viewport = gs.viewport;
    let previous_dimensions = gs.dom.as_ref().and_then(|dom| {
        gs.render_resources
            .cached_image_element_metadata(dom, node_id, viewport, base_url.as_deref())
            .and_then(|(_, _, known, dimensions)| known.then_some(dimensions).flatten())
    });
    let Some(dom) = gs.dom.as_ref() else {
        return serde_json::json!({ "ok": false, "currentSrc": "" }).to_string();
    };
    let Some((current_src, density, dimensions)) =
        gs.render_resources
            .image_element_metadata(dom, node_id, viewport, base_url.as_deref())
    else {
        return serde_json::json!({
            "state": "error",
            "ok": false,
            "currentSrc": "",
        })
        .to_string();
    };
    if dimensions.is_some() && dimensions != previous_dimensions {
        invalidate_render_resource_geometry(gs);
    }
    image_metadata_json(current_src, density, true, dimensions).to_string()
}

#[cfg(all(feature = "browser", feature = "render"))]
fn finish_async_image_metadata(
    shared: &SharedState,
    node_id: NodeId,
    document_generation: u64,
    expected_url: &str,
    request_profile: ImageRequestProfile,
) -> String {
    let gs = shared.borrow();
    if gs.document_generation != document_generation {
        return serde_json::json!({ "state": "stale", "currentSrc": expected_url }).to_string();
    }
    let Some(dom) = gs.dom.as_ref() else {
        return serde_json::json!({ "state": "stale", "currentSrc": expected_url }).to_string();
    };
    if image_request_profile(dom, node_id) != request_profile {
        return serde_json::json!({ "state": "stale", "currentSrc": expected_url }).to_string();
    }
    let Some((current_src, density, known, dimensions)) =
        profiled_cached_image_metadata(&gs, node_id)
    else {
        return serde_json::json!({ "state": "stale", "currentSrc": expected_url }).to_string();
    };
    if current_src != expected_url {
        return serde_json::json!({ "state": "stale", "currentSrc": current_src }).to_string();
    }
    image_metadata_json(current_src, density, known, dimensions).to_string()
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_image_queue_active(state: &OpState, frame_id: u32, active: bool) -> Result<(), deno_error::JsErrorBox> {
    let registry = state.try_borrow::<Rc<RefCell<RealmStates>>>()
        .ok_or_else(|| deno_error::JsErrorBox::generic("missing image realm registry"))?;
    let mut realms = registry.try_borrow_mut().map_err(|e| deno_error::JsErrorBox::generic(e.to_string()))?;
    if active {
        realms.pending_image_queues.insert(frame_id);
    } else {
        realms.pending_image_queues.remove(&frame_id);
    }
    Ok(())
}

#[cfg(all(feature = "isolated", feature = "render"))]
#[op2]
#[string]
async fn op_load_image_metadata(state: Rc<RefCell<OpState>>, nid: u32, frame_id: u32) -> String {
    let shared = frame_state(&state.borrow(), frame_id);
    let mut state = shared.borrow_mut();
    load_image_metadata_without_page_transport(&mut state, NodeId::new(nid))
}

/// Load HTMLImageElement bytes through the owning page's async transport.
/// Network runs after every RefCell borrow is released, requests for the same
/// navigation/URL/profile share one fetch, and completion revalidates both the
/// document identity and responsive candidate before exposing lifecycle state.
#[cfg(all(feature = "browser", feature = "render"))]
#[op2]
#[string]
async fn op_load_image_metadata(state: Rc<RefCell<OpState>>, nid: u32, frame_id: u32) -> String {
    // An async op cannot ask V8 which realm called it; the JS side passes its
    // frame id. Without this, an <img> inside an iframe was looked up in the
    // page's DOM, answered "stale" forever, and never fired load/error.
    let shared = {
        let state = state.borrow();
        frame_state(&state, frame_id)
    };
    let node_id = NodeId::new(nid);
    let (document_generation, selected_url, profile) = {
        let gs = shared.borrow();
        let Some(dom) = gs.dom.as_ref() else {
            return serde_json::json!({ "state": "stale", "currentSrc": "" }).to_string();
        };
        let is_image = dom.get_node(node_id).is_some_and(|node| {
            node.as_element()
                .is_some_and(|element| element.local.as_ref() == "img")
        });
        if !is_image {
            return serde_json::json!({ "state": "stale", "currentSrc": "" }).to_string();
        }
        let Some((selected_url, _, known, _)) = profiled_cached_image_metadata(&gs, node_id) else {
            return serde_json::json!({ "state": "error", "ok": false, "currentSrc": "" })
                .to_string();
        };
        if known {
            return cached_image_metadata_for_node(&gs, node_id);
        }
        if !has_page_transport(&gs) {
            drop(gs);
            return load_image_metadata_without_page_transport(&mut shared.borrow_mut(), node_id);
        }
        (gs.document_generation, selected_url, image_request_profile(dom, node_id))
    };

    // URL fragments remain part of currentSrc and SVG raster selection, but
    // the transport shares the URL and credential profile used by layout.
    let mut resource_url = selected_url.clone();
    if let Ok(mut url) = url::Url::parse(&resource_url) {
        url.set_fragment(None);
        resource_url = url.into();
    }
    let key = (resource_url, Some(profile), false);
    let (start, notify, in_flight) = {
        let mut gs = shared.borrow_mut();
        let blocked = gs.blocked_urls.iter().any(|pattern| {
            pattern == "*" || selected_url.contains(pattern) || glob_match(pattern, &selected_url)
        });
        if blocked {
            let generation = gs.render_resources.html_image_request_generation(&key.0, profile);
            crate::runtime::ObscuraJsRuntime::seed_shared_render_image_resource_for_request(
                &mut gs, key.0, profile, None, generation,
            );
            return cached_image_metadata_for_node(&gs, node_id);
        }
        let start = gs.render_resource_in_flight.insert(key.clone());
        gs.page_in_flight.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        (start, gs.render_resource_notify.clone(), Arc::clone(&gs.page_in_flight))
    };
    struct ImageInFlight(Arc<std::sync::atomic::AtomicU32>);
    impl Drop for ImageInFlight {
        fn drop(&mut self) {
            self.0.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let _in_flight = ImageInFlight(in_flight);
    if start {
        crate::runtime::ObscuraJsRuntime::start_resource_loads(&shared, None, vec![key.clone()]);
    }

    // The transport can finish between JS turns. A host command can apply
    // finished bytes too, and promise waiters use the same retained result.
    loop {
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        {
            let mut gs = shared.borrow_mut();
            if gs.document_generation != document_generation {
                break;
            }
            crate::runtime::ObscuraJsRuntime::apply_resource_loads(&mut gs, None);
            if !gs.render_resource_in_flight.contains(&key) {
                break;
            }
        }
        notified.await;
    }
    finish_async_image_metadata(&shared, node_id, document_generation, &selected_url, profile)
}

#[cfg(feature = "render")]
pub(crate) fn clamp_scroll_offset(state: &mut ObscuraState, requested: (f32, f32)) -> (f32, f32) {
    clamp_scroll_offset_for_consumer(state, requested, false)
}

#[cfg(feature = "render")]
fn clamp_scroll_offset_for_geometry(state: &mut ObscuraState, requested: (f32, f32)) -> (f32, f32) {
    clamp_scroll_offset_for_consumer(state, requested, true)
}

#[cfg(feature = "render")]
fn clamp_scroll_offset_for_consumer(
    state: &mut ObscuraState,
    requested: (f32, f32),
    geometry_only: bool,
) -> (f32, f32) {
    let prepared = if geometry_only {
        ensure_prepared_geometry(state)
    } else {
        ensure_prepared_render(state)
    };
    let clamped = prepared
        .map(|prepared| prepared.clamp_scroll(requested))
        .unwrap_or((0.0, 0.0));
    if state.scroll_offset != clamped {
        state.scroll_offset = clamped;
        state.activity_generation = state.activity_generation.wrapping_add(1);
        state.scroll_generation = state.scroll_generation.wrapping_add(1);
        state.resolved_scroll = None;
    }
    state.scroll_offset
}

#[cfg(feature = "render")]
fn bounds_of_fragments(rects: &[obscura_render::Rect]) -> Option<obscura_render::Rect> {
    rects.iter().copied().filter(|r| r.width != 0. && r.height != 0.)
        .reduce(|a, b| a.union(&b)).or_else(|| rects.first().copied())
}

/// Appends `value` as a JSON number, or `null` when JSON cannot represent it,
/// which is what `serde_json` writes for a non-finite float.
#[cfg(feature = "render")]
fn push_json_number(out: &mut String, value: f32) {
    use std::fmt::Write as _;
    if value.is_finite() {
        // Widen first, as `serde_json` does: the shortest decimal for the
        // `f32` is a different `f64` once JavaScript parses it.
        let _ = write!(out, "{}", f64::from(value));
    } else {
        out.push_str("null");
    }
}

/// Real border-box geometry for an element from the obscura-render layout
/// cache. The cache is computed lazily on first read and cleared on navigation
/// (see `set_dom`). Coordinates are viewport-relative after the shared root
/// scroll offset, except for viewport-fixed subtrees. Returns JSON
/// `{"x","y","width","height","clientWidth","clientHeight","clientRects"}`
/// in CSS pixels, or an empty string when the node has no box. The client
/// dimensions are the unscaled padding box used by CSSOM View, `clientRects`
/// retains every inline continuation, and the top-level rect is their visual
/// viewport-relative bounding union. Feature-gated.
#[cfg(feature = "render")]
#[op2]
#[string]
fn op_layout_geometry(state: &OpState, #[string] nid_str: String, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let nid: u32 = nid_str.parse().unwrap_or(0);
    let nid = obscura_dom::tree::NodeId::new(nid);
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    if ensure_prepared_geometry(&mut gs).is_none() { return String::new(); }
    let mut gs = HiddenGeometry::for_node(&mut gs, nid);
    if resolve_prepared_scroll(&mut gs).is_some() {
        let Some((_, scroll)) = gs.resolved_scroll.as_ref() else {
            return String::new();
        };
        let Some(prepared) = gs.prepared_render.as_ref() else {
            return String::new();
        };
        let Some((client_width, client_height)) = prepared.client_size(nid) else {
            return String::new();
        };
        let Some(client_rects) = prepared.viewport_client_rects_with_scroll(nid, scroll) else {
            return String::new();
        };
        let Some(rect) = bounds_of_fragments(&client_rects) else {
            return String::new();
        };
        let viewport_fixed = prepared.viewport_fixed_nodes().contains(&nid);
        let pointer_events_none = prepared.pointer_events_none(nid);
        // Written directly: this runs once per element for every geometry
        // read, and a `serde_json::Value` tree per call cost more than the
        // layout lookup it reports.
        let mut json = String::with_capacity(160 + 64 * client_rects.len());
        json.push_str("{\"x\":");
        push_json_number(&mut json, rect.x);
        json.push_str(",\"y\":");
        push_json_number(&mut json, rect.y);
        json.push_str(",\"width\":");
        push_json_number(&mut json, rect.width);
        json.push_str(",\"height\":");
        push_json_number(&mut json, rect.height);
        json.push_str(",\"clientWidth\":");
        push_json_number(&mut json, client_width);
        json.push_str(",\"clientHeight\":");
        push_json_number(&mut json, client_height);
        json.push_str(",\"clientRects\":[");
        for (index, rect) in client_rects.iter().enumerate() {
            json.push_str(if index == 0 { "{\"x\":" } else { ",{\"x\":" });
            push_json_number(&mut json, rect.x);
            json.push_str(",\"y\":");
            push_json_number(&mut json, rect.y);
            json.push_str(",\"width\":");
            push_json_number(&mut json, rect.width);
            json.push_str(",\"height\":");
            push_json_number(&mut json, rect.height);
            json.push('}');
        }
        json.push_str(if viewport_fixed { "],\"viewportFixed\":true" } else { "],\"viewportFixed\":false" });
        json.push_str(if pointer_events_none { ",\"pointerEventsNone\":true}" } else { ",\"pointerEventsNone\":false}" });
        return json;
    }
    String::new()
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_layout_offset_parent(state: &OpState, node: u32, frame_id: u32, filtered: bool) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = frame_state(state, frame_id);
        let mut state = shared.borrow_mut();
        sample_live_document_animations(&mut state);
        ensure_prepared_geometry(&mut state)?;
        state.prepared_render.as_ref()?.offset_parent(state.dom.as_ref()?, NodeId::new(node), filtered)
    })).ok().flatten().map_or(-1, |node| node.raw() as i32)
}

/// Untransformed padding- and border-box sizes for CSSOM View. Keeping this
/// separate from visual geometry is both spec-correct and lets transform-only
/// style writes retain layout until a visual consumer actually needs them.
#[cfg(feature = "render")]
#[op2]
#[string]
fn op_layout_box_metrics(state: &OpState, #[string] nid_str: String, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let nid = NodeId::new(nid_str.parse().unwrap_or(0));
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    if ensure_prepared_box_metrics(&mut gs, nid).is_none() {
        return String::new();
    }
    let mut gs = HiddenGeometry::for_node(&mut gs, nid);
    let sticky = if gs.prepared_render.as_ref().is_some_and(|prepared| prepared.sticky_layout().affects(nid))
        && ensure_resolved_scroll_for_geometry(&mut gs).is_some() {
        gs.prepared_render.as_ref().zip(gs.resolved_scroll.as_ref())
            .map(|(prepared, (_, scroll))| prepared.sticky_offset(nid, scroll)).unwrap_or_default()
    } else { (0., 0.) };
    let prepared = gs.prepared_render.as_ref().unwrap();
    let Some((client_width, client_height)) = prepared.client_size(nid) else {
        return String::new();
    };
    let layout = prepared.layout();
    let fragments = layout.inline_fragments.get(&nid);
    let Some(rect) = fragments.and_then(|f| f.first()).or_else(|| layout.rects.get(&nid)).copied() else {
        return String::new();
    };
    let size = fragments.and_then(|f| bounds_of_fragments(f))
        .map(|bounds| (bounds.width, bounds.height)).or_else(|| prepared.border_size(nid));
    let Some((offset_width, offset_height)) = size else { return String::new(); };
    serde_json::json!({
        "layoutX": rect.x + sticky.0, "layoutY": rect.y + sticky.1,
        "clientWidth": client_width,
        "clientHeight": client_height,
        "offsetWidth": offset_width,
        "offsetHeight": offset_height,
        "containsPositioned": layout.styles.get(&nid)
            .is_some_and(|style| style.establishes_positioning_containing_block()),
    })
    .to_string()
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_layout_text_range(state: &OpState, node: u32, start: u32, end: u32, frame_id: u32) -> Vec<[f32; 4]> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = frame_state(state, frame_id);
        let mut gs = shared.borrow_mut();
        sample_live_document_animations(&mut gs);
        ensure_resolved_scroll_for_geometry(&mut gs)?;
        let (_, scroll) = gs.resolved_scroll.as_ref()?;
        let prepared = gs.prepared_render.as_ref()?;
        Some(prepared.text_range_rects(gs.dom.as_ref()?, scroll, NodeId::new(node), start as usize, end as usize)
            .into_iter().map(|r| [r.x, r.y, r.width, r.height]).collect())
    })).ok().flatten().unwrap_or_default()
}

/// Renderer-backed CSSOM hit test. Returns the native node id or -1 when the
/// point is outside the viewport or no rendered element contains it.
#[cfg(feature = "render")]
#[op2(fast)]
fn op_layout_hit_test(state: &OpState, x: f64, y: f64, frame_id: u32) -> i32 {
    let shared = frame_state(state, frame_id);
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    if ensure_resolved_scroll_for_geometry(&mut gs).is_none() {
        return -1;
    }
    let Some((_, scroll)) = gs.resolved_scroll.as_ref() else {
        return -1;
    };
    let Some(prepared) = gs.prepared_render.as_ref() else {
        return -1;
    };
    let Some(dom) = gs.dom.as_ref() else {
        return -1;
    };
    prepared
        .hit_test(dom, scroll, x as f32, y as f32)
        .map_or(-1, |id| id.index() as i32)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_layout_hits(state: &OpState, x: f64, y: f64, frame_id: u32) -> Vec<u32> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = frame_state(state, frame_id);
        let mut state = shared.borrow_mut();
        ensure_resolved_scroll_for_geometry(&mut state)?;
        let (_, scroll) = state.resolved_scroll.as_ref()?;
        Some(state.prepared_render.as_ref()?.hit_candidates(state.dom.as_ref()?, scroll, x as f32, y as f32)
            .into_iter().map(NodeId::raw).collect())
    })).ok().flatten().unwrap_or_default()
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_layout_caret(state: &OpState, x: f64, y: f64, frame_id: u32, rescope_shadow: bool) -> String {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = frame_state(state, frame_id);
        let mut gs = shared.borrow_mut();
        sample_live_document_animations(&mut gs);
        ensure_resolved_scroll_for_geometry(&mut gs)?;
        let (_, scroll) = gs.resolved_scroll.as_ref()?;
        let prepared = gs.prepared_render.as_ref()?;
        let dom = gs.dom.as_ref()?;
        let (mut node, mut offset) = prepared.caret_from_point(dom, scroll, x as f32, y as f32)?;
        if rescope_shadow && dom.has_shadow_roots() {
            let mut remaining = dom.len();
            while let Some(root) = dom.containing_shadow_root(node) {
                if remaining == 0 { return None; }
                remaining -= 1;
                let host = dom.shadow_root_info(root)?.host;
                let parent = dom.with_node(host, |node| node.parent).flatten()?;
                offset = dom.children(parent).iter().position(|child| *child == host)?;
                node = parent;
            }
        }
        Some(serde_json::json!([node.raw(), offset]).to_string())
    })).ok().flatten().unwrap_or_default()
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_layout_caret_rect(state: &OpState, #[string] nid: String, offset: u32, frame_id: u32) -> String {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let node = NodeId::new(nid.parse().ok()?);
        let shared = frame_state(state, frame_id);
        let mut gs = shared.borrow_mut();
        sample_live_document_animations(&mut gs);
        ensure_resolved_scroll_for_geometry(&mut gs)?;
        let (_, scroll) = gs.resolved_scroll.as_ref()?;
        let rect = gs.prepared_render.as_ref()?.caret_rect(gs.dom.as_ref()?, scroll, node, offset as usize)?;
        Some(serde_json::json!({"x": rect.x, "y": rect.y,
            "width": rect.width, "height": rect.height}).to_string())
    })).ok().flatten().unwrap_or_default()
}

/// Measure every target in one ResizeObserver rendering opportunity.
///
/// ResizeObserver gathers all observations before it invokes any callback.
/// Crossing the JS/native boundary once per target defeated that batching:
/// each read sampled the document timeline and could rebuild the retained
/// cascade/layout independently.  Accept the complete target list, freeze the
/// animation sample once, prepare/resolve layout once, and return the small
/// computed-style subset needed to derive content/border/device-pixel boxes.
/// The result is index-aligned with the input and contains `null` for targets
/// which currently generate no box (detached, `display:none`, and stale ids).
#[cfg(feature = "render")]
#[op2]
#[string]
fn op_resize_observer_measurements(state: &OpState, #[string] nids_json: String, frame_id: u32) -> String {
    let nids = serde_json::from_str::<Vec<u32>>(&nids_json).unwrap_or_default();
    if nids.is_empty() {
        return "[]".to_string();
    }

    let shared = frame_state(state, frame_id);
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    if ensure_resolved_scroll_for_geometry(&mut gs).is_none() {
        return serde_json::to_string(&vec![serde_json::Value::Null; nids.len()])
            .unwrap_or_else(|_| "[]".to_string());
    }
    let Some((_, scroll)) = gs.resolved_scroll.as_ref() else {
        return serde_json::to_string(&vec![serde_json::Value::Null; nids.len()])
            .unwrap_or_else(|_| "[]".to_string());
    };
    let Some(prepared) = gs.prepared_render.as_ref() else {
        return serde_json::to_string(&vec![serde_json::Value::Null; nids.len()])
            .unwrap_or_else(|_| "[]".to_string());
    };

    let style_value = |snapshot: &std::collections::HashMap<&'static str, String>,
                       name: &'static str| {
            snapshot.get(name).cloned().unwrap_or_default()
        };
    let measurements = nids
        .into_iter()
        .map(|nid| {
            let nid = obscura_dom::tree::NodeId::new(nid);
            let rect = prepared.viewport_rect_with_scroll(nid, scroll)?;
            let (client_width, client_height) = prepared.client_size(nid)?;
            let snapshot = prepared.computed_style(nid)?;
            Some(serde_json::json!({
                "x": rect.x,
                "y": rect.y,
                "clientWidth": client_width,
                "clientHeight": client_height,
                "paddingTop": style_value(&snapshot, "padding-top"),
                "paddingRight": style_value(&snapshot, "padding-right"),
                "paddingBottom": style_value(&snapshot, "padding-bottom"),
                "paddingLeft": style_value(&snapshot, "padding-left"),
                "borderTopWidth": style_value(&snapshot, "border-top-width"),
                "borderRightWidth": style_value(&snapshot, "border-right-width"),
                "borderBottomWidth": style_value(&snapshot, "border-bottom-width"),
                "borderLeftWidth": style_value(&snapshot, "border-left-width"),
                "writingMode": style_value(&snapshot, "writing-mode"),
                "display": style_value(&snapshot, "display"),
            }))
        })
        .collect::<Vec<_>>();
    serde_json::to_string(&measurements).unwrap_or_else(|_| "[]".to_string())
}

/// Measure the complete IntersectionObserver clip graph in one rendering
/// opportunity. The JS side supplies the unique observed targets, element
/// roots, and intervening element ancestors. Sampling animations and preparing
/// layout once here avoids turning each target/ancestor box and style read into
/// a separate retained-layout rebuild.
///
/// Results are index-aligned with the input. A `null` entry means that the node
/// currently generates no layout box (for example, it is detached or hidden).
#[cfg(feature = "render")]
#[op2]
#[string]
fn op_intersection_observer_measurements(state: &OpState, #[string] nids_json: String, frame_id: u32) -> String {
    let nids = serde_json::from_str::<Vec<u32>>(&nids_json).unwrap_or_default();
    if nids.is_empty() {
        return "[]".to_string();
    }

    let shared = frame_state(state, frame_id);
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    if ensure_resolved_scroll_for_geometry(&mut gs).is_none() {
        return serde_json::to_string(&vec![serde_json::Value::Null; nids.len()])
            .unwrap_or_else(|_| "[]".to_string());
    }
    let Some((_, scroll)) = gs.resolved_scroll.as_ref() else {
        return serde_json::to_string(&vec![serde_json::Value::Null; nids.len()])
            .unwrap_or_else(|_| "[]".to_string());
    };
    let Some(prepared) = gs.prepared_render.as_ref() else {
        return serde_json::to_string(&vec![serde_json::Value::Null; nids.len()])
            .unwrap_or_else(|_| "[]".to_string());
    };

    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Measurement {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        client_width: f64,
        client_height: f64,
        border_top_width: f32,
        border_left_width: f32,
        overflow_x: &'static str,
        overflow_y: &'static str,
        position: &'static str,
        contains_positioned: bool,
    }
    let measurements = nids
        .into_iter()
        .map(|nid| {
            let nid = obscura_dom::tree::NodeId::new(nid);
            let rect = prepared.viewport_rect_with_scroll(nid, scroll)?;
            let (client_width, client_height) = prepared.client_size(nid)?;
            let style = prepared.layout().styles.get(&nid)?;
            let (overflow_x, overflow_y) = style.computed_overflow_names();
            Some(Measurement {
                x: rect.x.into(),
                y: rect.y.into(),
                width: rect.width.into(),
                height: rect.height.into(),
                client_width: client_width.into(),
                client_height: client_height.into(),
                border_top_width: style.border.top,
                border_left_width: style.border.left,
                overflow_x, overflow_y,
                position: style.computed_position_name(),
                contains_positioned: style.establishes_positioning_containing_block(),
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_string(&measurements).unwrap_or_else(|_| "[]".to_string())
}

/// CSSOM snapshot and completeness flag. Non-geometric reads can resolve only
/// the ancestor cascade while leaving layout damage pending for geometry/paint.
#[cfg(feature = "render")]
pub(crate) struct StyleQueryCache {
    activity_generation: u64,
    mutation_generation: u64,
    stylesheet_generation: u64,
    base_url: Option<String>,
    viewport: (f32, f32),
    media: obscura_render::CssMediaType,
    cascade: obscura_render::dom::NonGeometricStyleCache,
}

/// The ancestor-cascade cache, taken out of `gs`, when it can answer a read of
/// `property`: the retained render is stale and the property needs no layout.
/// The caller puts it back. `None` leaves `gs` to the prepared-render path.
#[cfg(feature = "render")]
fn take_cascade_style_cache(
    gs: &mut ObscuraState,
    property: &str,
    base_url: Option<&str>,
) -> Option<StyleQueryCache> {
    let needs_style_resolution = gs.prepared_render.as_ref().is_none_or(|prepared| {
        prepared.viewport() != gs.viewport || prepared.base_url() != base_url
    }) || !gs.pending_style_mutations.is_empty();
    // An animation-only time change can resample the existing frame without
    // duplicating its style graph in the ancestor-cascade cache.
    if !(needs_style_resolution && gs.animation_timeline.waapi_nodes().is_empty()
        && obscura_render::dom::NonGeometricStyleCache::supports(property))
    {
        return None;
    }
    let cached = gs.style_query_cache.take();
    let stylesheet_generation = gs.dom.as_ref().map_or(0, |dom| dom.external_stylesheet_generation());
    let mutation_generation = gs.dom.as_ref().map_or(0, |dom| dom.mutation_generation());
    if cached.as_ref().is_some_and(|cache| {
        cache.activity_generation == gs.activity_generation
            && cache.mutation_generation == mutation_generation
            && cache.stylesheet_generation == stylesheet_generation
            && cache.base_url.as_deref() == base_url
            && cache.viewport == gs.viewport && cache.media == gs.render_media
    }) {
        return cached;
    }
    // With no render prepared yet the stylesheets have not been parsed either:
    // parse them here instead of laying the document out for a style read.
    let cold = gs.prepared_render.is_none();
    let cascade = {
        let state = &mut *gs;
        let mut build = || {
            state.dom.as_ref().and_then(|dom| {
                if cold {
                    Some(obscura_render::dom::NonGeometricStyleCache::new_cold(
                        dom, state.viewport, state.render_media, &mut state.stylesheet_cache,
                    ))
                } else {
                    obscura_render::dom::NonGeometricStyleCache::new(
                        dom, state.viewport, state.render_media, &state.stylesheet_cache,
                    )
                }
            })
        };
        // Cold stylesheet parsing runs inside a V8 op.
        if cold {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(build)).ok().flatten()
        } else {
            build()
        }
    };
    cascade.map(|cascade| StyleQueryCache {
        activity_generation: gs.activity_generation,
        mutation_generation, stylesheet_generation, base_url: base_url.map(str::to_owned),
        viewport: gs.viewport, media: gs.render_media, cascade,
    })
}

/// Resolves `property` for one element from the ancestor cascade alone.
#[cfg(feature = "render")]
fn cascade_only_style(
    gs: &mut ObscuraState,
    nid: NodeId,
    property: &str,
    base_url: Option<&str>,
) -> Option<HashMap<&'static str, String>> {
    let cold = gs.prepared_render.is_none();
    let mut cache = take_cascade_style_cache(gs, property, base_url)?;
    let dom = gs.dom.as_ref();
    let mut resolve = || dom.and_then(|dom| cache.cascade.resolve(dom, nid, property));
    // Cold cascade resolution runs inside a V8 op as well. A cache that
    // panicked part-way is dropped, not put back.
    let snapshot = if cold {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut resolve)).ok()?
    } else {
        resolve()
    };
    if snapshot.is_some() {
        cache.cascade.remember_before_change(nid, &mut gs.animation_timeline);
    }
    gs.style_query_cache = Some(cache);
    snapshot
}

/// `innerText` for a rendered element, in one call.
///
/// This is `_renderedInnerText` from `bootstrap.js`, which remains the
/// implementation for builds without a renderer. There, every node cost a
/// wrapper, a child list, a tag name and a style snapshot, each a separate trip
/// across this boundary, and the text was then assembled with a regular
/// expression pass per text node. The two must produce identical strings:
/// `inner_text_matches_the_script_implementation` holds them to that.
///
/// Returns `None` when the renderer has no style for some element in the
/// subtree, so the caller can fall back to the script path and its inline and
/// default style lookups.
#[cfg(feature = "render")]
#[op2]
#[string]
fn op_inner_text(state: &OpState, nid: u32, frame_id: u32) -> Option<String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| inner_text_impl(state, nid, frame_id)))
        .ok().flatten()
}

#[cfg(feature = "render")]
fn inner_text_impl(state: &OpState, nid: u32, frame_id: u32) -> Option<String> {
    let shared = frame_state(state, frame_id);
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    let base_url = document_base_url_for_javascript_task(&gs);
    let mut cache = take_cascade_style_cache(&mut gs, "display", base_url.as_deref());
    if cache.is_none() {
        gs.style_query_cache = None;
        let _ = ensure_prepared_render_with_base_url(&mut gs, base_url);
    }
    let text = gs.dom.as_ref().and_then(|dom| {
        InnerTextStyles { dom, cache: cache.as_mut(), prepared: gs.prepared_render.as_ref(), known: HashMap::new() }
            .collect(NodeId::new(nid))
    });
    if cache.is_some() {
        gs.style_query_cache = cache;
    }
    text.map(InnerText::finish)
}

#[cfg(feature = "render")]
fn is_collapsible_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' ')
}

/// Display and visibility of the elements `innerText` visits, and the table box
/// rules of `bootstrap.js` (`_innerTextLastCell` and its neighbours) over them.
/// Every method returns `None` when an element has no style.
#[cfg(feature = "render")]
struct InnerTextStyles<'a> {
    dom: &'a DomTree,
    cache: Option<&'a mut StyleQueryCache>,
    prepared: Option<&'a obscura_render::PreparedRender>,
    known: HashMap<NodeId, (&'static str, &'static str)>,
}

#[cfg(feature = "render")]
impl InnerTextStyles<'_> {
    fn style(&mut self, id: NodeId) -> Option<(&'static str, &'static str)> {
        if let Some(style) = self.known.get(&id) {
            return Some(*style);
        }
        let style = match self.cache.as_mut() {
            Some(cache) => cache.cascade.resolve_display_and_visibility(self.dom, id),
            None => self.prepared.and_then(|prepared| prepared.computed_display_and_visibility(id)),
        }?;
        self.known.insert(id, style);
        Some(style)
    }

    fn collect(&mut self, root: NodeId) -> Option<InnerText> {
        /// An element whose children are being visited.
        struct Open {
            id: NodeId,
            visible: bool,
            display: &'static str,
            breaks: u8,
        }
        enum Step {
            Visit(NodeId),
            Close(Open),
        }
        enum Kind {
            Text { visible: bool, blank: bool },
            Element { is_br: bool, is_p: bool, descriptive: bool },
            Other,
        }
        let dom = self.dom;
        let mut text = InnerText::default();
        // Text takes the visibility of the element that contains it. The
        // element `innerText` was read on counts as visible.
        let mut parents_visible = vec![true];
        let mut pending: Vec<Step> = dom.children(root).into_iter().rev().map(Step::Visit).collect();
        while let Some(step) = pending.pop() {
            let id = match step {
                Step::Visit(id) => id,
                Step::Close(open) => {
                    parents_visible.pop();
                    if open.visible {
                        if open.display == "table-cell" && !self.last_cell(open.id)? {
                            text.push_separator('\t');
                        }
                        if open.display == "table-row" && !self.last_row(open.id)? {
                            text.push_separator('\n');
                        }
                        text.require_breaks(open.breaks);
                    }
                    continue;
                }
            };
            let kind = dom.with_node(id, |node| match &node.data {
                NodeData::Text { contents } => Kind::Text {
                    visible: parents_visible.last().copied().unwrap_or(true),
                    blank: contents.chars().all(is_collapsible_space),
                },
                NodeData::Element { name, .. } => Kind::Element {
                    is_br: tag_name_is(name, "BR"),
                    is_p: tag_name_is(name, "P"),
                    // Descriptive SVG nodes contribute accessible names, never rendered text.
                    descriptive: name.ns == html5ever::ns!(svg) && matches!(name.local.as_ref(),
                        "title" | "desc" | "metadata" | "defs" | "symbol" | "clipPath" | "mask" | "pattern"),
                },
                _ => Kind::Other,
            })?;
            let (is_br, is_p) = match kind {
                Kind::Text { visible: true, blank } => {
                    if !blank || !self.dropped_space(id)? {
                        dom.with_node(id, |node| if let NodeData::Text { contents } = &node.data {
                            text.push_text(contents);
                        });
                    }
                    continue;
                }
                Kind::Element { is_br, is_p, descriptive: false } => (is_br, is_p),
                _ => continue,
            };
            let (display, visibility) = self.style(id)?;
            if display == "none" {
                continue;
            }
            let visible = visibility == "visible";
            if visible && is_br {
                text.push_separator('\n');
                continue;
            }
            let breaks = match (visible, is_p, display) {
                (false, ..) => 0,
                (true, true, _) => 2,
                (true, false, "block" | "flow-root" | "flex" | "grid" | "list-item" | "table" | "table-caption") => 1,
                (true, false, _) => 0,
            };
            text.require_breaks(breaks);
            parents_visible.push(visible);
            pending.push(Step::Close(Open { id, visible, display, breaks }));
            pending.extend(dom.children(id).into_iter().rev().map(Step::Visit));
        }
        Some(text)
    }

    fn element_parent(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.dom.with_node(id, |node| node.parent).flatten()?;
        self.dom.with_node(parent, |node| node.is_element()).unwrap_or(false).then_some(parent)
    }

    /// Calls `visit` with the display of each box `node` generates among its
    /// parent's boxes ("text" for text) until it returns true; reports whether it did.
    fn visit_boxes(&mut self, node: NodeId, reverse: bool, visit: &mut dyn FnMut(&'static str) -> bool) -> Option<bool> {
        let mut pending = vec![node];
        while let Some(id) = pending.pop() {
            let text = self.dom.with_node(id, |node| match &node.data {
                NodeData::Text { contents } => Some(!contents.chars().all(is_collapsible_space)),
                NodeData::Element { .. } => None,
                _ => Some(false),
            })?;
            let display = match text {
                Some(true) => "text",
                Some(false) => continue,
                None => self.style(id)?.0,
            };
            match display {
                "none" => {}
                "contents" => {
                    let mut children = self.dom.children(id);
                    if !reverse {
                        children.reverse();
                    }
                    pending.extend(children);
                }
                display => if visit(display) { return Some(true); },
            }
        }
        Some(false)
    }

    /// `visit_boxes` over the boxes after `node`, or before it, nearest first.
    fn visit_neighbours(&mut self, mut node: NodeId, before: bool, visit: &mut dyn FnMut(&'static str) -> bool) -> Option<bool> {
        let dom = self.dom;
        let next = |id| dom.with_node(id, |node| if before { node.prev_sibling } else { node.next_sibling }).flatten();
        loop {
            let mut sibling = next(node);
            while let Some(id) = sibling {
                if self.visit_boxes(id, before, visit)? {
                    return Some(true);
                }
                sibling = next(id);
            }
            match self.element_parent(node) {
                Some(parent) if self.style(parent)?.0 == "contents" => node = parent,
                _ => return Some(false),
            }
        }
    }

    fn nearest_box(&mut self, node: NodeId, before: bool) -> Option<Option<&'static str>> {
        let mut nearest = None;
        self.visit_neighbours(node, before, &mut |display| { nearest = Some(display); true })?;
        Some(nearest)
    }

    fn box_parent_display(&mut self, node: NodeId) -> Option<&'static str> {
        let mut parent = self.element_parent(node);
        while let Some(id) = parent {
            let display = self.style(id)?.0;
            if display != "contents" {
                return Some(display);
            }
            parent = self.element_parent(id);
        }
        Some("block")
    }

    fn dropped_space(&mut self, text: NodeId) -> Option<bool> {
        let before = self.nearest_box(text, true)?;
        let after = self.nearest_box(text, false)?;
        let table_box = |display: &str| display.starts_with("table-");
        let parent = self.box_parent_display(text)?;
        Some(if is_table(parent) || is_row_group(parent) || parent == "table-row" {
            before.is_none_or(table_box) && after.is_none_or(table_box)
        } else {
            before.is_some_and(table_box) && after.is_some_and(table_box)
        })
    }

    fn last_cell(&mut self, cell: NodeId) -> Option<bool> {
        let parent = self.box_parent_display(cell)?;
        Some(match self.nearest_box(cell, false)? {
            None => true,
            Some(_) if parent == "table-row" => false,
            Some(display) if is_table(parent) || is_row_group(parent) => is_proper_table_child(display),
            Some(display) => display != "table-cell",
        })
    }

    fn last_row(&mut self, row: NodeId) -> Option<bool> {
        let parent = self.box_parent_display(row)?;
        if !is_row_group(parent) {
            return self.last_row_from(row, is_table(parent));
        }
        if self.nearest_box(row, false)?.is_some() {
            return Some(false);
        }
        let mut group = self.element_parent(row)?;
        while self.style(group)?.0 == "contents" {
            group = self.element_parent(group)?;
        }
        let table = self.box_parent_display(group)?;
        self.last_row_from(group, is_table(table))
    }

    fn last_row_from(&mut self, node: NodeId, in_table: bool) -> Option<bool> {
        let mut last = true;
        self.visit_neighbours(node, false, &mut |display| {
            let proper = is_proper_table_child(display);
            if matches!(display, "table-row" | "table-cell") || is_row_group(display) || (in_table && !proper) {
                last = false;
                return true;
            }
            !in_table && !proper
        })?;
        Some(last)
    }
}

#[cfg(feature = "render")]
fn is_table(display: &str) -> bool {
    matches!(display, "table" | "inline-table")
}

#[cfg(feature = "render")]
fn is_row_group(display: &str) -> bool {
    matches!(display, "table-row-group" | "table-header-group" | "table-footer-group")
}

#[cfg(feature = "render")]
fn is_proper_table_child(display: &str) -> bool {
    is_row_group(display) || matches!(display, "table-row" | "table-column" | "table-column-group" | "table-caption")
}

/// Assembles `innerText` from the text runs and required line breaks of a tree
/// walk: `_renderedInnerText`'s second half.
#[cfg(feature = "render")]
#[derive(Default)]
struct InnerText {
    result: String,
    /// Line breaks owed before the next text, the largest requested so far.
    pending_breaks: u8,
}

#[cfg(feature = "render")]
impl InnerText {
    fn require_breaks(&mut self, breaks: u8) {
        self.pending_breaks = self.pending_breaks.max(breaks);
    }

    /// The line break or tab an element contributes.
    fn push_separator(&mut self, separator: char) {
        self.flush_breaks();
        self.result.push(separator);
    }

    /// One text node, its whitespace collapsed to single spaces.
    fn push_text(&mut self, text: &str) {
        if text.is_empty() || (self.pending_breaks > 0 && text.chars().all(is_collapsible_space)) {
            return;
        }
        self.flush_breaks();
        let mut in_space = false;
        for c in text.chars() {
            if is_collapsible_space(c) {
                if !in_space {
                    self.result.push(' ');
                }
                in_space = true;
            } else {
                self.result.push(c);
                in_space = false;
            }
        }
    }

    fn flush_breaks(&mut self) {
        if !self.result.is_empty() {
            for _ in 0..self.pending_breaks {
                self.result.push('\n');
            }
        }
        self.pending_breaks = 0;
    }

    /// Collapse runs of spaces, drop spaces around newlines, and trim.
    fn finish(self) -> String {
        let mut out = String::with_capacity(self.result.len());
        let mut chars = self.result.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                ' ' => {
                    while chars.peek() == Some(&' ') {
                        chars.next();
                    }
                    // A space run directly before a newline belongs to it.
                    if chars.peek() != Some(&'\n') {
                        out.push(' ');
                    }
                }
                '\n' => {
                    out.push('\n');
                    while chars.peek() == Some(&' ') {
                        chars.next();
                    }
                }
                other => out.push(other),
            }
        }
        out.trim_matches([' ', '\n', '\t']).to_owned()
    }
}

/// Whether `element_tag_name(name)` equals `upper`, an uppercase ASCII name.
#[cfg(feature = "render")]
fn tag_name_is(name: &html5ever::QualName, upper: &str) -> bool {
    name.prefix.is_none()
        && if name.ns == html5ever::ns!(html) {
            name.local.as_ref().eq_ignore_ascii_case(upper)
        } else {
            name.local.as_ref() == upper
        }
}

/// `Element.tagName`: uppercase for an element in the HTML namespace.
fn element_tag_name(name: &html5ever::QualName) -> String {
    let html = name.ns == html5ever::ns!(html);
    match (&name.prefix, html) {
        (Some(prefix), true) => {
            let mut qualified = format!("{}:{}", prefix, name.local);
            qualified.make_ascii_uppercase();
            qualified
        }
        (None, true) => name.local.as_ref().to_ascii_uppercase(),
        (Some(prefix), false) => format!("{}:{}", prefix, name.local),
        (None, false) => name.local.to_string(),
    }
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_computed_style(
    state: &OpState,
    #[string] nid_str: String,
    #[string] pseudo: String,
    #[string] property: String,
    frame_id: u32,
    typed: bool,
) -> String {
    let shared = frame_state(state, frame_id);
    let nid: u32 = nid_str.parse().unwrap_or(0);
    let nid = obscura_dom::tree::NodeId::new(nid);
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    let base_url = document_base_url_for_javascript_task(&gs);
    if property.starts_with("--") && gs.prepared_render.as_ref()
        .is_some_and(|prepared| prepared.custom_sample_needs_refresh(gs.animation_sample.time)) {
        gs.prepared_render = None;
    }
    if pseudo.is_empty() {
        if let Some(snapshot) = cascade_only_style(&mut gs, nid, &property, base_url.as_deref()) {
            return serde_json::json!([false, snapshot]).to_string();
        }
    }
    gs.style_query_cache = None;
    if ensure_prepared_render_with_base_url(&mut gs, base_url).is_none() {
        return String::new();
    }
    let mut gs = HiddenGeometry::for_node(&mut gs, nid);
    let prepared = gs.prepared_render.as_ref().unwrap();
    if matches!(pseudo.as_str(), ":before" | "::before" | ":after" | "::after") {
        let Some((content, display)) =
            prepared.computed_pseudo_content(nid, pseudo.ends_with("before"))
        else {
            return String::new();
        };
        let content = content.map_or_else(
            || "none".to_string(),
            |value| serde_json::to_string(value).unwrap_or_else(|_| "none".to_string()),
        );
        let before = pseudo.ends_with("before");
        let animated = prepared.has_animation_on(nid);
        if matches!(property.as_str(), "content" | "display") {
            return serde_json::json!([false, {"content":content, "display":display}, animated]).to_string();
        }
        let values = prepared.computed_pseudo_style(nid, before);
        let mut values = values.or_else(|| {
            let ObscuraState {prepared_render, dom, stylesheet_cache, animation_timeline, render_media, ..} = &mut *gs;
            prepared_render.as_ref()?.computed_ungenerated_pseudo_style(dom.as_ref()?, nid, before,
                *render_media, stylesheet_cache, animation_timeline)
        }).unwrap_or_default();
        values.insert("content", content);
        values.insert("display", display.to_string());
        return serde_json::json!([true, values, animated]).to_string();
    }
    if let Some(name) = pseudo.strip_prefix("::") {
        let custom = prepared.computed_custom_properties(nid).unwrap_or_default();
        let ObscuraState { prepared_render, dom, stylesheet_cache, animation_timeline, render_media, view_transitions, .. } = &mut *gs;
        if name.starts_with("view-transition") {
            let values = prepared_render.as_ref().zip(dom.as_ref()).and_then(|(prepared, tree)|
                prepared.computed_view_pseudo_style(tree, nid, name, *render_media, stylesheet_cache, animation_timeline, view_transitions.snapshots(nid)));
            if let Some(values) = values { return serde_json::json!([true, values, view_transitions.active()]).to_string(); }
        }
        let values = prepared_render.as_ref().zip(dom.as_ref()).and_then(|(prepared, tree)|
            prepared.computed_named_pseudo_style(tree, nid, name, *render_media, stylesheet_cache, animation_timeline));
        let mut values: std::collections::HashMap<String, String> = values.unwrap_or_default()
            .into_iter().map(|(k,v)| (k.to_owned(),v)).collect();
        values.extend(custom);
        return serde_json::json!([true, values]).to_string();
    }
    let animated = prepared.has_animation_on(nid);
    if pseudo.is_empty() && property.starts_with("animation-") {
        if let Some(value) = prepared.computed_animation_control(nid, &property) {
            return serde_json::json!([false, {property: value}, animated]).to_string();
        }
    }
    if pseudo.is_empty() && obscura_render::dom::NonGeometricStyleCache::supports(&property) {
        if let Some(snapshot) = prepared.computed_non_geometric_style(nid) {
            return serde_json::json!([false, snapshot, animated]).to_string();
        }
    }
    let Some(mut snapshot) = prepared.computed_style(nid) else {
        return String::new();
    };
    if typed { prepared.add_typed_computed_dimensions(nid, &mut snapshot); }
    if let Some(dom) = gs.dom.as_ref() {
        prepared.add_resolved_insets(dom, nid, &mut snapshot);
    }
    let custom = prepared.computed_custom_properties(nid).unwrap_or_default();
    let mut object = serde_json::Map::with_capacity(snapshot.len() + custom.len() + 4);
    for (name, value) in snapshot {
        object.insert(name.to_string(), serde_json::Value::String(value));
    }
    for (name, value) in custom {
        object.insert(name, serde_json::Value::String(value));
    }
    if let (Some(prepared), Some(dom)) = (gs.prepared_render.as_ref(), gs.dom.as_ref()) {
        for (name, value) in prepared.computed_svg_paint(dom, nid) {
            object.insert(name.to_string(), serde_json::Value::String(value));
        }
    }
    serde_json::json!([true, object, animated]).to_string()
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_css_keyframe_declarations(state: &OpState, frame_id: u32, #[string] name: &str) -> String {
    let shared = frame_state(state, frame_id);
    let mut state = shared.borrow_mut();
    let ObscuraState { dom, stylesheet_cache, viewport, render_media, .. } = &mut *state;
    let stops = dom.as_ref().map(|dom|
        stylesheet_cache.css_keyframe_declarations(dom, *viewport, *render_media, name)).unwrap_or_default();
    serde_json::to_string(&stops).unwrap_or_else(|_| "[]".into())
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_css_animation_control(state: &OpState, frame_id: u32, node: u32, id: f64,
    #[string] action: &str, value: f64) -> bool {
    let shared = frame_state(state, frame_id);
    let mut state = shared.borrow_mut();
    sample_live_document_animations(&mut state);
    let time = state.animation_sample.time.milliseconds;
    let node = NodeId::new(node);
    let changed = if let Some(transition) = action.strip_prefix("transition:") {
        let (pseudo,action) = if let Some(action) = transition.strip_prefix("before:") { (Some(true),action) }
            else if let Some(action) = transition.strip_prefix("after:") { (Some(false),action) } else { (None,transition) };
        state.animation_timeline.control_transition_target(node, pseudo, id as u64, time, action, value as f32)
    } else { state.animation_timeline.control_css_animation(node, id as u64, time, action, value as f32) };
    if changed { invalidate_waapi_render(&mut state, node); }
    changed
}

#[cfg(feature = "render")]
fn transition_update_pending(state: &ObscuraState) -> bool {
    state.frame_clock.is_none() && (state.prepared_render.is_none() || !state.pending_style_mutations.is_empty())
        && (state.animation_timeline.has_transition_styles()
            || state.stylesheet_cache.may_start_transition(state.pending_style_mutations.last()))
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_transition_update_pending(state: &OpState, frame_id: u32) -> bool {
    transition_update_pending(&frame_state(state, frame_id).borrow())
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_update_transition_styles(state: &OpState, frame_id: u32) {
    let shared = frame_state(state, frame_id);
    let mut state = shared.borrow_mut();
    if state.frame_clock.is_none() && (state.prepared_render.is_none() || !state.pending_style_mutations.is_empty()) {
        sample_live_document_animations(&mut state);
        ensure_prepared_render(&mut state);
    }
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_css_transition_keyframes(state: &OpState, frame: u32, node: u32, #[string] pseudo: &str, sequence: f64)
    -> Option<(&'static str, String, String, String)> {
    let shared = frame_state(state, frame);
    let state = shared.try_borrow().ok()?;
    let pseudo = match pseudo { "" => None, "::before" => Some(true), "::after" => Some(false), _ => return None };
    state.prepared_render.as_ref()?.transition_keyframes(&state.animation_timeline, NodeId::new(node), pseudo, sequence as u64)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_css_transition_snapshot(state: &OpState, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let mut state = shared.borrow_mut();
    sample_live_document_animations(&mut state);
    if ensure_prepared_render(&mut state).is_none() { return "[]".into(); }
    let now = state.animation_sample.time.milliseconds;
    serde_json::to_string(&state.animation_timeline.css_transition_event_samples(now)).unwrap_or_else(|_| "[]".into())
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_sync_animation_viewport(state: &OpState, frame_id: u32) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let registry = state.try_borrow::<Rc<RefCell<RealmStates>>>()?.try_borrow().ok()?;
        if registry.frame_timers_active(frame_id) != Some(true) { return None; }
        let mut owners = Vec::new();
        let mut current = frame_id;
        while current != 0 && owners.len() < registry.frame_timers.len() {
            let (parent, node, _) = registry.frame_timers.get(&current)?.owner.as_ref()?;
            let parent = parent.upgrade()?;
            let child = registry.by_frame_id(current)?;
            current = parent.try_borrow().ok()?.frame_id;
            owners.push((parent, *node, child));
        }
        if current != 0 { return None; }
        drop(registry);
        let mut changed = false;
        for (parent, node, child) in owners.into_iter().rev() {
            let mut parent = parent.try_borrow_mut().ok()?;
            sample_live_document_animations(&mut parent);
            let size = crate::runtime::with_sync_render_loading_disabled(&mut parent, |parent| {
                let prepared = ensure_prepared_render(parent)?;
                let (width, height) = prepared.client_size(node)?;
                let padding = prepared.layout().styles.get(&node)?.padding;
                Some(((width - padding.left - padding.right).max(0.).round(),
                      (height - padding.top - padding.bottom).max(0.).round()))
            }).unwrap_or_default();
            let mut child = child.try_borrow_mut().ok()?;
            changed |= child.viewport != size;
            child.set_viewport(f64::from(size.0), f64::from(size.1));
        }
        Some(changed)
    })).ok().flatten().unwrap_or(false)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_css_animation_snapshot(state: &OpState, frame_id: u32, check_rules: bool) -> String {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        css_animation_snapshot(state, frame_id, check_rules)
    })).unwrap_or_else(|_| "[]".to_string())
}

#[cfg(feature = "render")]
pub(crate) fn css_animation_fill(timing: obscura_render::AnimationTiming) -> &'static str {
    match timing.fill_mode {
        obscura_render::AnimationFillMode::None => "none",
        obscura_render::AnimationFillMode::Forwards => "forwards",
        obscura_render::AnimationFillMode::Backwards => "backwards",
        obscura_render::AnimationFillMode::Both => "both",
    }
}

#[cfg(feature = "render")]
pub(crate) fn css_animation_direction(timing: obscura_render::AnimationTiming) -> &'static str {
    match timing.direction {
        obscura_render::AnimationDirection::Normal => "normal",
        obscura_render::AnimationDirection::Reverse => "reverse",
        obscura_render::AnimationDirection::Alternate => "alternate",
        obscura_render::AnimationDirection::AlternateReverse => "alternate-reverse",
    }
}

#[cfg(feature = "render")]
fn css_animation_snapshot(state: &OpState, frame_id: u32, check_rules: bool) -> String {
    let shared = frame_state(state, frame_id);
    let mut gs = shared.borrow_mut();
    if check_rules && !gs.dom.as_ref().is_some_and(|dom| {
        obscura_render::dom::document_may_have_keyframes(dom, gs.viewport, gs.render_media)
    }) {
        gs.animation_timeline.clear_css_animations();
        return "null".to_string();
    }
    let viewport = gs.viewport;
    let media = gs.render_media;
    let may_start = {
        let ObscuraState { dom, stylesheet_cache, .. } = &mut *gs;
        dom.as_ref().is_some_and(|dom| obscura_render::dom::document_may_start_css_animation(
            dom, viewport, media, stylesheet_cache,
        ))
    };
    if !may_start {
        gs.animation_timeline.clear_css_animations();
        return "[]".to_string();
    }
    sample_live_document_animations(&mut gs);
    if ensure_prepared_render(&mut gs).is_none() {
        return "[]".to_string();
    }
    let now = document_task_time(&gs) as f32;
    let instances = gs.animation_timeline.css_animation_targets(now);
    let values: Vec<_> = instances.into_iter().map(|(id, index, name, local, timing, pseudo, slot)| {
        serde_json::json!([id, name, local, timing.duration_ms, timing.delay_ms,
            if timing.iteration_count.is_finite() { Some(timing.iteration_count) } else { None },
            timing.play_state == obscura_render::AnimationPlayState::Paused, index,
            css_animation_fill(timing), css_animation_direction(timing), pseudo.map(|b| if b { "::before" } else { "::after" }), slot])
    }).collect();
    serde_json::to_string(&values).unwrap_or_else(|_| "[]".to_string())
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_set_hovered(state: &OpState, nid: u32, frame_id: u32) -> bool {
    let shared = frame_state(state, frame_id);
    let mut state = shared.borrow_mut();
    let changed = state.dom.as_ref().is_some_and(|dom| {
        dom.set_hovered((nid != 0).then(|| NodeId::new(nid)))
    });
    if changed {
        state.activity_generation = state.activity_generation.wrapping_add(1);
        state.prepared_render = None;
        state.pending_style_mutations.clear();
        state.resolved_scroll = None;
    }
    changed
}

/// `Element.checkVisibility()` in one native call. Walking ancestors through
/// `getComputedStyle()` cost a JS proxy per ancestor, and Playwright calls
/// this before every action.
#[cfg(feature = "render")]
#[op2(fast)]
fn op_check_visibility(
    state: &OpState,
    nid: u32,
    check_opacity: bool,
    check_visibility_css: bool,
    frame_id: u32,
) -> bool {
    let shared = frame_state(state, frame_id);
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    if ensure_prepared_render(&mut gs).is_none() {
        return false;
    }
    let (Some(prepared), Some(dom)) = (gs.prepared_render.as_ref(), gs.dom.as_ref()) else {
        return false;
    };
    prepared.check_visibility(
        dom,
        obscura_dom::tree::NodeId::new(nid),
        check_opacity,
        check_visibility_css,
    )
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_sample_animation_easing(#[string] input: &str, t: f64, before: bool) -> f64 {
    obscura_render::css::sample_animation_easing(input, t, before).unwrap_or(f64::NAN)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_animation_component(#[string] name: &str, #[string] value: &str, #[string] requested: &str) -> Option<String> {
    obscura_render::style::serialize_animation_control(name,value,requested)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_expand_animation_shorthand(#[string] value: &str) -> Option<Vec<String>> {
    obscura_render::style::expand_animation_shorthand(value)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_css_specified_value(#[string] name: &str, #[string] value: &str) -> Option<String> {
    obscura_render::style::specified_value(name, value)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_expand_layout_shorthand(#[string] name: &str, #[string] value: &str) -> Option<Vec<String>> {
    obscura_render::style::expand_layout_shorthand(name, value)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_serialize_grid(#[serde] values: Vec<String>) -> Option<String> {
    obscura_render::style::serialize_grid(&values)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_animation_range(#[string] name: &str, #[string] input: &str, #[string] requested: &str) -> Option<String> {
    obscura_render::css::serialize_animation_range(name, input, requested)
}

#[op2(fast)]
fn op_animation_sequence() -> f64 {
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as f64
}

#[op2]
#[string]
fn op_keyframe_property(#[string] name: &str) -> Option<String> {
    crate::animation_properties::keyframe_property(name).map(str::to_owned)
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_keyframe_number(#[string] value: &str) -> f64 {
    obscura_render::style::keyframe_number(value).map_or(f64::NAN, f64::from)
}

#[op2]
#[string]
fn op_animation_easing(#[string] input: &str) -> Option<String> {
    #[cfg(feature = "render")]
    { obscura_render::style::serialize_easing(input) }
    #[cfg(not(feature = "render"))]
    {
        let curve = obscura_dom::easing::parse(input, |_| None)?;
        Some(curve.css(input, false, |n| n.to_string(), |_| None))
    }
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_keyframe_selector(#[string] input: &str) -> Option<String> {
    obscura_render::css::serialize_keyframe_selector(input)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_keyframe_name(#[string] input: &str) -> Option<String> {
    obscura_render::style::keyframe_rule_name(input)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_specified_declaration_value(#[string] name: &str, #[string] value: &str) -> Option<String> {
    obscura_render::style::specified_declaration_value(name, value)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_specified_text_paint_value(#[string] name: &str, #[string] value: &str) -> Option<String> {
    obscura_render::style::specified_text_paint_value(name, value)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_css_scope_bounds(#[string] value: &str) -> Option<(Option<String>, Option<String>)> {
    Some(obscura_dom::selector::StyleScope::parse(value)?.selectors())
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_css_pseudo_name(#[string] value: &str) -> Option<String> {
    obscura_dom::selector::cssom_pseudo(value)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_css_property_names() -> String {
    static REGISTRY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        let names = obscura_render::style::supported_property_names();
        let longhands: Vec<_> = names.iter().filter(|name| obscura_render::style::is_computed_longhand(name)).collect();
        let repeated: Vec<_> = names.iter().filter(|name| obscura_render::style::is_repeated_typed_property(name)).collect();
        let flow = obscura_render::style::computed_flow_aliases();
        let enumerated: Vec<_> = obscura_render::style::computed_property_names().collect();
        let surrogates: Vec<_> = obscura_render::style::computed_property_surrogates().collect();
        let numeric: Vec<_> = names.iter().filter_map(|&name| {
            let types = obscura_render::style::typed_numeric_dimensions(name);
            (!types.is_empty()).then_some((name, types))
        }).collect();
        serde_json::json!([names, longhands, repeated, flow, enumerated, obscura_render::style::SPECIFIED_PROPERTIES, surrogates, numeric]).to_string()
    }).clone()
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_media_query_matches(state: &OpState, frame_id: u32, #[string] query: &str, width: f64, height: f64, resolution: f64) -> bool {
    let media = frame_state(state, frame_id).borrow().render_media;
    obscura_render::css::media_query_matches(query, (width as f32, height as f32), media, resolution)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_serialize_media_queries(#[string] query: &str) -> Vec<String> {
    obscura_render::css::serialize_media_queries(query)
}

#[cfg(feature = "render")]
#[op2(fast)]
fn op_css_supports(#[string] name: &str, #[string] value: &str) -> bool {
    obscura_render::style::supports_declaration(name, value)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_register_css_property(state: &OpState, frame_id: u32, #[string] name: String,
    #[string] syntax: &str, inherits: bool, #[string] initial: Option<String>) -> Option<String> {
    let shared = frame_state(state, frame_id);
    let mut state = shared.borrow_mut();
    let tree = state.dom.as_ref()?;
    if !name.starts_with("--") { return Some("SyntaxError".into()); }
    if tree.registered_properties().is_some_and(|entries| entries.contains_key(&name)) {
        return Some("InvalidModificationError".into());
    }
    let Some(property) = obscura_render::css::registration::descriptors(syntax, inherits, initial.as_deref()) else {
        return Some("SyntaxError".into());
    };
    tree.register_property(name, property);
    state.style_query_cache = None;
    invalidate_cssom_render(&mut state);
    None
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_css_declaration_parts(#[string] text: &str) -> Option<(String, String)> {
    obscura_render::style::declaration_parts(text).map(|(name, value)| (name.into_owned(), value.to_owned()))
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_layer_names(#[string] prelude: &str) -> Option<Vec<String>> {
    obscura_render::css::serialize_layer_names(prelude)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_css_property_rule(#[string] name: &str, #[string] body: &str) -> Option<(String, String, bool, Option<String>, String)> {
    obscura_render::css::css_property_rule(name, body)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_counter_style_rule(#[string] prelude: &str, #[string] body: &str) -> Option<(String,String,Vec<(String,String)>)> {
    obscura_render::css::counter_style::cssom(prelude,body)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_counter_style_descriptor(#[string] key: &str, #[string] value: &str) -> Option<String> {
    obscura_render::css::counter_style::descriptor(key,value)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_container_rule_conditions(#[string] prelude: &str) -> Option<Vec<(String, String)>> {
    obscura_render::css::container_rule_conditions(prelude)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_css_numeric_calculation(#[string] text: &str) -> Option<obscura_render::style::NumericNode> {
    obscura_render::style::typed_calculation(text)
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_css_value_components(#[string] value: &str) -> Option<Vec<obscura_render::css::typed_value::Component>> {
    obscura_render::css::typed_value::parse(value)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_specified_image_value(#[string] name: &str, #[string] value: &str) -> String {
    obscura_render::style::specified_image_value(name, value).unwrap_or_default()
}

#[cfg(feature = "render")]
#[op2]
#[serde]
fn op_image_shorthand_components(
    #[string] name: &str,
    #[string] value: &str,
) -> Option<std::collections::BTreeMap<&'static str, String>> {
    obscura_render::style::image_shorthand_components(name, value)
}

/// Root scrolling overflow in CSS pixels. The JS CSSOM probes this op only in
/// render builds; default scraping builds retain their deliberately unbounded
/// synthetic scrolling behavior.
#[cfg(feature = "render")]
#[op2]
#[string]
fn op_layout_metrics(state: &OpState, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    let viewport = gs.viewport;
    let content = ensure_prepared_geometry(&mut gs)
        .map(|prepared| prepared.content_size())
        .unwrap_or(viewport);
    format!(
        "{{\"scrollWidth\":{},\"scrollHeight\":{},\"clientWidth\":{},\"clientHeight\":{}}}",
        content.0, content.1, viewport.0, viewport.1
    )
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_element_scroll_metrics(state: &OpState, #[string] nid_str: String, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let nid = NodeId::new(nid_str.parse().unwrap_or(0));
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    if ensure_prepared_geometry(&mut gs).is_none() { return String::new(); }
    let mut gs = HiddenGeometry::for_node(&mut gs, nid);
    if resolve_prepared_scroll(&mut gs).is_none() {
        return String::new();
    }
    let Some((_, scroll)) = gs.resolved_scroll.as_ref() else {
        return String::new();
    };
    let Some(metrics) = gs
        .prepared_render
        .as_ref()
        .and_then(|prepared| prepared.element_scroll_metrics(nid, scroll))
    else {
        // The op exists in render builds, so an unboxed/detached node must not
        // fall through to bootstrap's synthetic non-render metrics.
        return r#"{"scrollWidth":0,"scrollHeight":0,"clientWidth":0,"clientHeight":0,"x":0,"y":0,"maxX":0,"maxY":0,"hasBox":false}"#.to_string();
    };
    serde_json::json!({
        "scrollWidth": metrics.content_size.0,
        "scrollHeight": metrics.content_size.1,
        "clientWidth": metrics.client_size.0,
        "clientHeight": metrics.client_size.1,
        "x": metrics.offset.0,
        "y": metrics.offset.1,
        "maxX": metrics.max_offset.0,
        "maxY": metrics.max_offset.1,
        "hasBox": true,
    })
    .to_string()
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_element_scroll_to(state: &OpState, #[string] nid_str: String, x: f64, y: f64, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let nid = NodeId::new(nid_str.parse().unwrap_or(0));
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    if ensure_prepared_geometry(&mut gs).is_none() { return String::new(); }
    let mut gs = HiddenGeometry::for_node(&mut gs, nid);
    if resolve_prepared_scroll(&mut gs).is_none() {
        return String::new();
    }
    let current = gs.resolved_scroll.as_ref().and_then(|(_, scroll)| {
        gs.prepared_render
            .as_ref()?
            .element_scroll_metrics(nid, scroll)
    });
    let Some(current) = current else {
        return String::new();
    };
    let Some(prepared) = &gs.prepared_render else { return String::new() };
    let requested = prepared.element_scroll_destination(nid, (x as f32, y as f32));
    if requested != current.offset {
        if requested == (0.0, 0.0) {
            gs.element_scroll_offsets.remove(&nid);
        } else {
            gs.element_scroll_offsets.insert(nid, requested);
        }
        gs.activity_generation = gs.activity_generation.wrapping_add(1);
        gs.scroll_generation = gs.scroll_generation.wrapping_add(1);
        gs.resolved_scroll = None;
        return format!("{{\"x\":{},\"y\":{}}}", requested.0, requested.1);
    }
    format!("{{\"x\":{},\"y\":{}}}", current.offset.0, current.offset.1)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_scroll_offset(state: &OpState, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    let requested = gs.scroll_offset;
    let (x, y) = clamp_scroll_offset_for_geometry(&mut gs, requested);
    format!("{{\"x\":{},\"y\":{}}}", x, y)
}

#[cfg(feature = "render")]
#[op2]
#[string]
fn op_scroll_to(state: &OpState, x: f64, y: f64, frame_id: u32) -> String {
    let shared = frame_state(state, frame_id);
    let mut gs = shared.borrow_mut();
    sample_live_document_animations(&mut gs);
    let (x, y) = clamp_scroll_offset_for_geometry(&mut gs, (x as f32, y as f32));
    format!("{{\"x\":{},\"y\":{}}}", x, y)
}

#[cfg(all(test, feature = "isolated"))]
#[test]
fn isolated_runtime_registers_document_ops_without_browser_transports() {
    let extension = build_extension();
    let names: HashSet<_> = extension.ops.iter().map(|op| op.name).collect();
    for required in ["op_dom", "op_svg_path_metrics", "op_sleep"] {
        assert!(names.contains(required), "missing {required}");
    }
    #[cfg(feature = "render")]
    assert!(names.contains("op_canvas_draw"));
    for unavailable in [
        "op_fetch_url", "op_fetch_cancel_handle", "op_fetch_body", "op_add_import_map",
        "op_get_cookies", "op_set_cookie", "op_storage_access", "op_local_storage",
        "op_blob_url_register", "op_blob_url_revoke",
        "op_session_storage", "op_indexed_db", "op_indexed_db_task", "op_navigate",
        "op_session_history", "op_history_traverse", "op_frame_document_ready",
        "op_initial_frame", "op_connect_frame", "op_post_frame_message", "op_binding_called",
        "op_rtc_certificate", "op_load_font_face", "op_load_linked_font",
    ] {
        assert!(!names.contains(unavailable), "unexpected {unavailable}");
    }
    assert!(!names.iter().any(|name| name.starts_with("op_audio_") || name.starts_with("op_video_")));
}
