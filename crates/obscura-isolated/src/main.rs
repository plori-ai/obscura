//! One document per process. Each newline-terminated JSON command receives
//! one JSON reply. A protocol error ends the session.
mod inspect;

use base64::{engine::general_purpose::STANDARD, Engine};
use obscura_js::{runtime::ObscuraJsRuntime, validate_capture_region, CaptureRegion};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::mpsc;

const MAX_HTML: usize = 8 * 1024 * 1024;
const MAX_LOAD_LINE: usize = 6 * MAX_HTML + 1024; // Includes JSON unicode escaping.
const MAX_CONTROL_LINE: usize = 4096;
const COMMAND_BUDGET: Duration = Duration::from_secs(4);
const BEAT: Duration = Duration::from_secs(2);
const HANG_CHECK: Duration = Duration::from_secs(10);

static ALIVE: AtomicBool = AtomicBool::new(false);
const JS_BUDGET: Duration = Duration::from_secs(5);
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Command {
    Load {
        html: String,
        width: u32,
        height: u32,
        scale: f32,
    },
    Input {
        event: Input,
    },
    Resize {
        width: u32,
        height: u32,
    },
    Scale {
        scale: f32,
    },
    Inspect {},
    Capture {},
    Stop {},
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Input {
    Wheel(Wheel),
    MouseMoved(Mouse),
    MousePressed(Mouse),
    MouseReleased(Mouse),
    KeyDown(Key),
    RawKeyDown(Key),
    KeyUp(Key),
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wheel {
    x: f32,
    y: f32,
    delta_x: f32,
    delta_y: f32,
    #[serde(default)]
    modifiers: u8,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Mouse {
    x: f64,
    y: f64,
    button: Option<Button>,
    buttons: Option<u8>,
    modifiers: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    click_count: Option<u8>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Button {
    None,
    Left,
    Middle,
    Right,
    Back,
    Forward,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Key {
    key: Option<String>,
    code: Option<String>,
    windows_virtual_key_code: Option<u16>,
    modifiers: Option<u8>,
    auto_repeat: Option<bool>,
}

fn region(width: u32, height: u32, scale: f32) -> Result<CaptureRegion> {
    let region = CaptureRegion::new(0., 0., width as f32, height as f32, scale);
    validate_capture_region(region).map_err(|_| "invalid viewport")?;
    Ok(region)
}

fn host(js: &mut ObscuraJsRuntime, source: &str) -> Result<()> {
    js.execute_host_with_timeout("<session>", source, JS_BUDGET)
        .map_err(|_| "document event failed")
}

fn load(js: &mut ObscuraJsRuntime, html: &str, view: CaptureRegion) -> Result<()> {
    let dom = obscura_dom::parse_html(html);
    let scripts = dom
        .query_selector_all("script")
        .map_err(|_| "invalid document")?;
    let ids: Vec<u32> = scripts.iter().map(|id| id.raw()).collect();
    js.set_dom(dom);
    js.set_window_size(view.width.into(), view.height.into());
    js.set_viewport(view.width.into(), view.height.into());
    js.run_page_init();
    host(js, &format!(
        "_host.__documentReadyState__='loading';globalThis.devicePixelRatio={};_host.__markParserScripts({});",
        view.scale, json!(ids)
    ))?;
    for id in scripts {
        let source = js
            .with_dom(|dom| {
                if !dom.is_connected(id) || dom.parser_script_already_started(id) {
                    return None;
                }
                let node = dom.get_node(id)?;
                if node.get_attribute("src").is_some() || node.get_attribute("nomodule").is_some() {
                    return None;
                }
                let kind = node
                    .get_attribute("type")
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                matches!(
                    kind.as_str(),
                    "" | "text/javascript"
                        | "application/javascript"
                        | "text/ecmascript"
                        | "application/ecmascript"
                )
                .then(|| dom.text_content(id))
            })
            .flatten();
        let Some(source) = source else { continue };
        host(js, &format!("_host.__currentScriptNid={};", id.raw()))?;
        // Never include authored JavaScript in a host program.
        js.execute_script_with_timeout("<inline>", &source, JS_BUDGET)
            .map_err(|_| "inline script failed")?;
        host(js, "_host.__currentScriptNid=0;")?;
    }
    js.record_navigation_timing("domInteractive");
    host(js, "_host.__documentReadyState__='interactive';
        _host.__obscura_dispatchDomEvent(document, _host.__obscura_markTrusted(new Event('readystatechange')));")?;
    js.record_navigation_timing("domContentLoadedEventStart");
    host(
        js,
        "document.dispatchEvent(new Event('DOMContentLoaded',{bubbles:true}));",
    )?;
    js.record_navigation_timing("domContentLoadedEventEnd");
    host(js, "_host.__obscura_finishDocumentLoad();")
}

fn apply(
    js: &mut ObscuraJsRuntime,
    view: &mut CaptureRegion,
    command: Command,
) -> Result<Value> {
    match command {
        Command::Inspect {} => return inspect::snapshot(js, *view),
        Command::Input { event: Input::Wheel(event) } => return inspect::wheel(js, event),
        Command::Input { event } => {
            host(js, &format!("_host.input({});", json!(event)))?;
        }
        Command::Resize { width, height } => {
            *view = region(width, height, view.scale)?;
            js.set_window_size(width.into(), height.into());
            js.set_viewport(width.into(), height.into());
            host(js, "window.dispatchEvent(new Event('resize'));")?;
        }
        Command::Scale { scale } => {
            *view = region(view.width as u32, view.height as u32, scale)?;
            host(js, &format!("globalThis.devicePixelRatio={scale};_host.__obscura_recompute_media_queries();"))?;
        }
        Command::Capture {} => {
            js.set_animation_sample(js.live_animation_sample());
            let (x, y) = js.scroll_offset();
            let mut capture = *view;
            capture.x = x;
            capture.y = y;
            let png = js
                .screenshot_prepared_region(capture.with_device_scale())
                .map_err(|_| "capture failed")?;
            return Ok(json!({"ok":true,"png":STANDARD.encode(png)}));
        }
        Command::Load { .. } => return Err("document already loaded"),
        Command::Stop {} => unreachable!(),
    }
    Ok(json!({"ok":true}))
}

// Bound reads before allocating the next buffer. Keep blocking stdin off
// the V8 thread so timers and animation frames run between commands.
fn read_commands(tx: mpsc::Sender<Result<Command>>) {
    let mut input = io::stdin().lock();
    let mut limit = MAX_LOAD_LINE;
    loop {
        let mut line = Vec::new();
        let command = match (&mut input).take(limit as u64).read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) if line.last() == Some(&b'\n') => {
                serde_json::from_slice(&line).map_err(|_| "invalid command")
            }
            _ => Err("oversized or incomplete command"),
        };
        limit = MAX_CONTROL_LINE;
        let failed = command.is_err();
        if tx.blocking_send(command).is_err() || failed {
            break;
        }
    }
}

fn reply(value: Value) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{value}")
        .and_then(|_| out.flush())
        .map_err(|_| "pipe closed")
}

// Backstop for hangs outside V8, including a stalled pipe. Two checks in a row
// must miss the session, so that waking from system sleep does not count as one.
fn exit_on_hang() {
    let mut missed = 0;
    while missed < 2 {
        std::thread::sleep(HANG_CHECK);
        missed = if ALIVE.swap(false, Ordering::Relaxed) {
            0
        } else {
            missed + 1
        };
    }
    std::process::exit(124);
}

async fn session() -> Result<()> {
    let (tx, mut rx) = mpsc::channel(1);
    std::thread::spawn(move || read_commands(tx));
    let Some(first) = rx.recv().await else {
        return Ok(());
    };
    std::thread::spawn(exit_on_hang);
    let Command::Load {
        html,
        width,
        height,
        scale,
    } = first?
    else {
        return Err("expected load");
    };
    if html.len() > MAX_HTML {
        return Err("document too large");
    }
    let mut view = region(width, height, scale)?;
    let mut js = ObscuraJsRuntime::new();
    // The outer token also detects timeouts which browser-compatible
    // per-script execution would otherwise recover from and swallow.
    let token = js.arm_watchdog(COMMAND_BUDGET);
    let result = load(&mut js, &html, view);
    if js.disarm_watchdog(token) {
        return Err("document timeout");
    }
    result?;
    drop(html);
    reply(json!({"ok":true}))?;
    let mut idle = false;
    let mut beat = tokio::time::interval(BEAT);
    loop {
        ALIVE.store(true, Ordering::Relaxed);
        let next = tokio::select! {
            command = rx.recv() => command,
            _ = beat.tick() => continue,
            turn = js.run_autonomous_event_loop_turn(), if !idle => {
                idle = turn.map_err(|_| "event loop failed")?;
                continue;
            }
        };
        let Some(command) = next else { return Ok(()) };
        let command = command?;
        if matches!(command, Command::Stop {}) {
            return reply(json!({"ok":true}));
        }
        let token = js.arm_watchdog(COMMAND_BUDGET);
        let result = apply(&mut js, &mut view, command);
        if js.disarm_watchdog(token) {
            return Err("command timeout");
        }
        idle = false;
        reply(result?)?;
    }
}

fn main() {
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("timer runtime")
        .block_on(session());
    if let Err(error) = result {
        let _ = reply(json!({"ok":false,"error":error}));
        std::process::exit(1);
    }
}
