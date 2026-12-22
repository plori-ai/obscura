The `obscura` crate embeds the engine in a Rust program with a `Browser` / `Page` / `Element` API plus a cookie store, no CDP round-trips. It builds V8 from source, so it is a git dependency rather than a crates.io release.

## Add the dependency

```toml
[dependencies]
obscura = { git = "https://github.com/h4ckf0r0day/obscura", features = ["stealth"] }
tokio = { version = "1", features = ["rt", "macros"] }
anyhow = "1"
```

The first build compiles V8 from source, so it is slow and needs the same build tools as [Build from source](Build-from-source.md). Pin the full commit SHA you tested for reproducible builds. Replace the
placeholder below with that SHA:

```toml
obscura = { git = "https://github.com/h4ckf0r0day/obscura", rev = "<full commit SHA>", features = ["stealth"] }
```

The experimental Linux WebGL 1 binding requires the `native-webgl` feature,
a separately built helper, and its runtime environment variables. It starts a
sandboxed helper process on the first WebGL context. See
[WebGL preview](WebGL-preview.md) before enabling it in an embedded app.

## Quickstart

```rust
use obscura::Browser;
use std::time::Duration;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let browser = Browser::builder()
        .stealth(true)
        .build()?;

    let mut page = browser.new_page().await?;
    page.goto("https://example.com").await?;

    println!("URL: {}", page.url());
    println!("HTML bytes: {}", page.content().len());

    let el = page.wait_for_selector("h1", Duration::from_secs(5)).await?;
    println!("Heading: {}", el.text());

    let title = page.evaluate("document.title");
    println!("Title: {}", title);

    Ok(())
}
```

## API surface

`Browser::builder()` configures the engine: `.stealth(bool)`, `.proxy(url)`, `.user_agent(ua)`, `.storage_dir(dir)`, then `.build()`. `Browser::new()` uses defaults.

`Page`:
- `goto(url).await` navigate and wait for load
- `content()` rendered HTML
- `url()` current URL
- `evaluate(js)` run JavaScript, returns a `serde_json::Value`
- `query_selector(css)` first match as an `Element`, or `None`
- `wait_for_selector(css, Duration).await` poll until present
- `settle(max_ms).await` drive the event loop so async work (`fetch`, timers) completes
- `on_request(cb)` / `on_response(cb)` passive callbacks for every request and response
- `enable_interception()` channel to block, mock, or rewrite requests
- `add_preload_script(js)` run a script before the page's own scripts

`Element`: `text()`, `attribute(name)`, `click()`.

`CookieStore`: `set`, `get_all`, `get_for_url`, `save_to_file`, `load_from_file`.

Low-level `obscura-browser` users must call `BrowserContext::set_allow_file_access(true)`
before sharing the context to read local files. Assigning `allow_file_access` directly
does not enable the transport. Standalone `obscura-net` clients refuse `file://` by
default; use their file-access setting only for trusted local-file workflows.

## Intercept requests

The interception API observes, blocks, mocks, and rewrites the requests a page makes, including JavaScript `fetch()` and XHR. Use it to capture API payloads while crawling, block trackers, or mock responses in tests.

### Passive callbacks

`on_request` and `on_response` fire for every request and response (navigation and JS `fetch()`/XHR) and are non-blocking. `on_response` is the main path for capturing the JSON an SPA loads asynchronously. Both return a stable id; pass it to `off_request` / `off_response` to detach the callback when a crawl phase is done. Callbacks are scoped to the page that registered them: they never fire for another page's requests and are dropped with the page.

```rust
use obscura::{Browser, ResourceType};
use std::sync::Arc;

let browser = Browser::new()?;
let mut page = browser.new_page().await?;

page.on_response(Arc::new(|info, resp| {
    if info.resource_type == ResourceType::Fetch {
        println!("{} -> {} bytes", info.url, resp.body.len());
    }
}));

page.goto("https://example.com").await?;
page.settle(2000).await;   // let in-page fetch() calls resolve
```

### Active interception

`enable_interception()` returns a channel of intercepted navigation and JS
`fetch()`/XHR requests. Resolve each through its `resolver` to pass, block, mock, or rewrite it.

```rust
use obscura::{Browser, InterceptResolution};

let mut page = browser.new_page().await?;
let mut rx = page.enable_interception();

tokio::spawn(async move {
    while let Some(req) = rx.recv().await {
        let action = if req.url.contains("/ads") {
            InterceptResolution::Fail { reason: "blocked".into() }
        } else if req.url.ends_with("/api/flags") {
            InterceptResolution::Fulfill {
                status: 200,
                headers: Default::default(),
                body: r#"{"newDashboard":true}"#.into(),
            }
        } else {
            // Pass through, or rewrite by setting url/method/headers/body.
            InterceptResolution::Continue { url: None, method: None, headers: None, body: None }
        };
        let _ = req.resolver.send(action);
    }
});

page.goto("https://example.com").await?;
page.settle(2000).await;
```

A `Continue` with `url: Some(...)` rewrites the target. The new URL is re-checked against the SSRF / private-network gate, so a rewrite cannot reach an internal address that would otherwise need `--allow-private-network`.

`Continue.body` takes raw bytes as `Option<Vec<u8>>`, not a base64 string. Migrate text overrides from `Some(text)` to `Some(text.into_bytes())`. `None` preserves the original request body; `Some(Vec::new())` replaces it with an empty body. CDP clients still send base64 `postData` as specified by the protocol; Obscura decodes it before sending the request.

### Preload scripts

`add_preload_script` runs a script before any of the page's own `<script>` tags (the CDP `Page.addScriptToEvaluateOnNewDocument` contract), so it can install hooks before the page bootstraps. Call it before `goto`.

```rust
let mut page = browser.new_page().await?;
page.add_preload_script("window.__patched = true;");
page.goto("https://example.com").await?;
```

`resource_type` reports `Fetch` for JS-initiated requests and does not yet split `Xhr` from `Fetch`.

## When to use which interface

- Embedding the engine in a Rust service: this crate.
- Driving from Node/Python with existing Puppeteer/Playwright code: the [CDP server](Connect-Puppeteer-or-Playwright.md).
- Giving an AI agent browser tools: the [MCP server](Use-the-MCP-server.md).
- One-off fetches and scraping from the shell: the [CLI](CLI-reference.md).

## Capture a sequence of raw frames

With the `render` feature, `obscura_browser::RenderSession` takes ownership of a loaded
`obscura_browser::Page`. Set its viewport and network policy before navigation. The
page supplies a positive finite duration in `window.DUR`, a rate from 1 through 60 in
`window.FPS`, and a `window.READY` promise for its visual resources. The session waits
for readiness once. At each absolute frame index it calls the current `window.seek`
with the window receiver and the timestamp in seconds, then awaits completion.
The document timeline starts at zero when the session binds. Before each seek the session
sets the timeline to `1000 * i / FPS` milliseconds and runs the pending animation-frame
callbacks once with that timestamp. A callback registered by another callback waits for
the next capture. CSS effects and Web Animations sample the frame time. Pages should
produce the same picture for a timestamp in any call order, including after a backward seek.
The session takes over after readiness, so initialization has already run on wall time.

Use `RenderSession::new_sequential(page, options)` when the caller requests frames in
nondecreasing order. This lets the renderer release completed view-transition snapshots
during export. A request for an earlier frame returns an error. For editing or scrubbing,
`RenderSession::new(page, options)` supports seeking in either direction.

The animation fixture combines a CSS width animation, a margin transition and a Web Animations transform. Capture the same frame before and after a backward seek with the release binary.

```sh
obscura video-frames render-repros/video-animation-clock.html --width 128 --height 64 --frames 0,15,30,15,0,30 --oracle > frames.rgba
```

```rust
use obscura_browser::{Page, RenderOptions, RenderSession};
use std::io::Write;

async fn write_frames(page: Page, output: &mut impl Write) -> anyhow::Result<()> {
    let mut session = RenderSession::new(page, RenderOptions::default()).await?;
    for i in 0..session.frame_count() {
        let frame = session.frame(i).await?;
        output.write_all(frame.premultiplied_rgba())?;
    }
    Ok(())
}
```

Each `VideoFrame` owns its surface. Its byte slice borrows the frame and remains valid
across subsequent seeks. Rows run top to bottom with `stride()` bytes per row, four
bytes per pixel in red, green, blue, alpha order, with premultiplied color channels.
The dimensions are output pixels. `duration()` returns seconds and `fps()` returns
frames per second. A failed seek, navigation, missing picture or repaint mismatch
ends the session and reports the absolute frame index and timestamp.
