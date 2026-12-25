#![cfg(feature = "isolated")]

use base64::{engine::general_purpose::STANDARD, Engine};
use obscura_js::Pixmap;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

struct Pipe {
    child: Child,
    output: BufReader<ChildStdout>,
}

impl Pipe {
    fn new() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_obscura-isolated"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, output }
    }

    fn send(&mut self, command: Value) -> Value {
        writeln!(self.child.stdin.as_mut().unwrap(), "{command}").unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("invalid reply: {line:?}"))
    }

    fn ok(&mut self, command: Value) {
        assert_eq!(self.send(command), json!({"ok":true}));
    }

    fn capture(&mut self) -> Pixmap {
        let response = self.send(json!({"op":"capture"}));
        assert_eq!(response["ok"], true, "{response}");
        let png = STANDARD.decode(response["png"].as_str().unwrap()).unwrap();
        Pixmap::decode_png(&png).unwrap()
    }

    fn reject(&mut self, command: Value) {
        assert_eq!(self.send(command)["ok"], false);
        assert!(!self.child.wait().unwrap().success());
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn load(html: &str) -> Value {
    json!({"op":"load","html":html,"width":80,"height":40,"scale":1})
}

fn rgb(image: &Pixmap) -> [u8; 3] {
    let p = image.pixel(10, 10).unwrap();
    [p.red(), p.green(), p.blue()]
}

#[test]
fn document_persists_through_input_resize_and_scale() {
    let mut pipe = Pipe::new();
    pipe.ok(load(
        r#"<!doctype html>
        <style>body{margin:0}div{width:100vw;height:100vh;background:red}</style>
        <div tabindex="0"></div>
        <script>const box=document.querySelector("div");</script>
        <script>
          document.addEventListener("DOMContentLoaded",()=>{
            if (typeof _host==="undefined" && typeof Deno==="undefined" && devicePixelRatio===1)
              box.style.background="blue";
          });
          box.addEventListener("click",()=>box.style.background="lime");
          window.addEventListener("resize",()=>{
            if(innerWidth===100 && devicePixelRatio===2) box.style.background="cyan";
          });
        </script>"#,
    ));
    assert_eq!(rgb(&pipe.capture()), [0, 0, 255]);
    for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
        pipe.ok(json!({"op":"input","event":{"type":kind,"x":10,"y":10,"button":"left"}}));
    }
    assert_eq!(rgb(&pipe.capture()), [0, 255, 0]);
    pipe.ok(json!({"op":"scale","scale":2}));
    pipe.ok(json!({"op":"resize","width":100,"height":60}));
    let image = pipe.capture();
    assert_eq!((image.width(), image.height()), (200, 120));
    assert_eq!(rgb(&image), [0, 255, 255]);
    pipe.ok(json!({"op":"stop"}));
    assert!(pipe.child.wait().unwrap().success());
}

#[test]
fn timers_and_animation_frames_between_commands() {
    let mut pipe = Pipe::new();
    pipe.ok(load(
        r#"<body style="margin:0;background:red"><script>
        setTimeout(()=>requestAnimationFrame(()=>document.body.style.background="blue"),20);
    </script>"#,
    ));
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        std::thread::sleep(Duration::from_millis(50));
        if rgb(&pipe.capture()) == [0, 0, 255] {
            break;
        }
        assert!(Instant::now() < end, "timer or animation frame did not run");
    }
}

#[test]
fn rejects_invalid_size_unrecognized_fields_and_second_document() {
    for command in [
        json!({"op":"load","width":32768,"height":32768,"scale":2,"html":""}),
        json!({"op":"load","width":10,"height":10,"scale":1,"html":"","url":"about:blank"}),
        json!({"op":"eval","source":"1"}),
        load(&"a".repeat(8 * 1024 * 1024 + 1)),
    ] {
        Pipe::new().reject(command);
    }
    for command in [
        load("another"),
        json!({"op":"input","event":{"type":"mousePressed","x":1,"y":2,"script":"1"}}),
        json!({"op":"scale","scale":0}),
        json!({"op":"inspect","source":"document.body"}),
        json!({"op":"input","event":{"type":"wheel","x":1,"y":2,"deltaY":12}}),
        json!({"op":"input","event":{"type":"wheel","x":1,"y":2,"deltaX":0,"deltaY":12,"script":"1"}}),
    ] {
        let mut pipe = Pipe::new();
        pipe.ok(load("<p>one"));
        pipe.reject(command);
    }
}

#[test]
fn open_documents_outlive_the_hang_check() {
    let mut busy = Pipe::new();
    busy.ok(load("<script>setInterval(()=>{},0)</script>"));
    let mut quiet = Pipe::new();
    quiet.ok(load("<p>quiet"));
    std::thread::sleep(Duration::from_secs(35));
    busy.capture();
    quiet.capture();
}

#[test]
fn stalled_pipe_ends_the_process() {
    let mut pipe = Pipe::new();
    pipe.ok(load("<p>stalled"));
    let mut input = pipe.child.stdin.take().unwrap();
    std::thread::spawn(move || while writeln!(input, r#"{{"op":"capture"}}"#).is_ok() {});
    let end = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = pipe.child.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < end, "the process still runs");
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(status.code(), Some(124));
}

#[test]
fn truncated_command_at_eof_is_a_protocol_error() {
    let mut pipe = Pipe::new();
    let mut input = pipe.child.stdin.take().unwrap();
    write!(input, "{}", load("<p>no newline")).unwrap();
    drop(input);
    let mut line = String::new();
    pipe.output.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["ok"], false);
    assert!(!pipe.child.wait().unwrap().success());
}

#[test]
fn keyboard_focus_and_activation_share_the_document() {
    let mut pipe = Pipe::new();
    pipe.ok(load(
        r#"<body style="background:red"><button style="opacity:0">Activate</button>
        <script>
        const button = document.querySelector('button');
        button.onfocus = () => document.body.style.background = 'blue';
        let clicks = 0;
        button.onclick = () => document.body.style.background = ++clicks === 1 ? 'lime' : 'cyan';
        </script>"#,
    ));
    for (key, expected) in [
        ("Tab", [0, 0, 255]),
        ("Enter", [0, 255, 0]),
        (" ", [0, 255, 255]),
    ] {
        for kind in ["keyDown", "keyUp"] {
            pipe.ok(json!({"op":"input","event":{"type":kind,"key":key}}));
        }
        assert_eq!(rgb(&pipe.capture()), expected, "after {key:?}");
    }
    pipe.ok(json!({"op":"stop"}));
}

#[test]
fn document_cannot_open_transports_persist_data_or_navigate() {
    let mut pipe = Pipe::new();
    pipe.ok(load(
        r#"<body style="background:red"><script>
        const missing = ['WebSocket', 'XMLHttpRequest', 'Worker', 'SharedWorker',
            'BroadcastChannel', 'EventSource', 'WebTransport', 'RTCPeerConnection',
            'indexedDB', 'caches', 'WebGLRenderingContext', 'WebGL2RenderingContext',
            'AudioContext', 'OfflineAudioContext'];
        const denied = op => {
            try { op(); } catch (e) { return e.name === 'SecurityError'; }
            return false;
        };
        const start = location.href;
        const blocked = denied(() => location.href = 'https://example.invalid/');
        fetch('https://example.invalid/').catch(error => {
            if (error instanceof TypeError && missing.every(k => typeof window[k] === 'undefined')
                && !navigator.sendBeacon('https://example.invalid/')
                && denied(() => localStorage) && denied(() => sessionStorage)
                && denied(() => document.cookie='a=b') && document.cookie === ''
                && blocked && location.href === start && !window.open('about:blank')
                && !document.createElement('canvas').getContext('webgl'))
                document.body.style.background = 'lime';
        });
    </script>"#,
    ));
    assert_eq!(rgb(&pipe.capture()), [0, 255, 0]);
    pipe.ok(json!({"op":"stop"}));
}

impl Pipe {
    fn inspect(&mut self) -> Value {
        let r = self.send(json!({"op":"inspect"}));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["version"], 1);
        r
    }

    fn wheel(&mut self, x: i32, y: i32, dx: i32, dy: i32) -> Value {
        let r = self.send(json!({"op":"input","event":{"type":"wheel",
            "x":x,"y":y,"deltaX":dx,"deltaY":dy,"modifiers":8}}));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["version"], 1);
        r
    }
}

fn labels(snapshot: &Value) -> Vec<&str> {
    snapshot["text"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["text"].as_str().unwrap())
        .collect()
}

#[test]
fn device_scale_resolves_half_pixel_svg_details_without_reflow() {
    let mut pipe = Pipe::new();
    pipe.ok(load(r#"<body style="margin:0;overflow:hidden">
        <svg width="80" height="40" style="display:block">
          <g transform="translate(4 0)">
            <rect x="0.5" width="0.5" height="20"/>
            <text x="4" y="32" font-size="11">Total</text>
          </g>
        </svg>"#));
    let labels = pipe.inspect()["text"].clone();
    let original = pipe.capture();
    pipe.ok(json!({"op":"scale","scale":2}));
    let image = pipe.capture();
    assert_eq!((image.width(), image.height()), (160, 80));
    assert_eq!(pipe.inspect()["text"], labels);
    let red = |x| image.pixel(x, 10).unwrap().red();
    assert_eq!([red(8), red(9), red(10)], [255, 0, 255]);
    pipe.ok(json!({"op":"scale","scale":1}));
    assert_eq!(pipe.capture().data(), original.data());
}

#[test]
fn inspect_transformed_svg_and_html_at_device_scale() {
    let mut pipe = Pipe::new();
    pipe.ok(json!({"op":"load","width":300,"height":160,"scale":2,"html":r#"
        <!doctype html><body style="margin:0">
        <div style="position:absolute;left:12px;top:4px">ABC 42</div>
        <svg style="position:absolute;left:10px;top:40px" width="200" height="100" viewBox="0 0 100 50">
          <g tabindex="0" aria-label="chart" transform="translate(10 5)">
            <rect aria-valuenow="13" aria-valuetext="13 USD" x="2" y="7" width="10" height="15"><title>Total</title></rect>
            <text x="5" y="20" transform="translate(3 1)" aria-label="mark">42.5</text>
          </g>
        </svg>"#}));
    let r = pipe.inspect();
    assert_eq!(
        r["viewport"],
        json!({"width":300.,"height":160.,"scale":2.})
    );
    assert_eq!(labels(&r), ["ABC 42", "42.5"]);
    let html = &r["text"][0]["box"];
    assert_eq!(html["x"], 12.);
    assert_eq!(html["y"], 4.);
    let svg = &r["text"][1]["box"];
    assert_eq!(svg["x"], 46.);
    assert!((60.0..68.).contains(&svg["y"].as_f64().unwrap()));
    assert!((48.0..66.).contains(&svg["width"].as_f64().unwrap()));
    assert!((30.0..42.).contains(&svg["height"].as_f64().unwrap()));
    assert_eq!(r["elements"][0]["ariaLabel"], "chart");
    assert_eq!(
        r["elements"][1],
        json!({"tag":"rect","title":"Total","ariaLabel":null,
        "ariaValueNow":"13","ariaValueText":"13 USD","box":{"x":34.,"y":64.,"width":20.,"height":30.}})
    );
    assert_eq!(r["elements"][2]["box"], *svg);
    pipe.ok(json!({"op":"input","event":{"type":"keyDown","key":"Tab"}}));
    assert_eq!(
        pipe.inspect()["focus"],
        json!({"tag":"g","label":"chart","box":r["elements"][0]["box"]})
    );
    let image = pipe.capture();
    assert!((128..198).any(|y| (112..204).any(|x| image.pixel(x, y).unwrap().red() < 128)));
}

#[test]
fn inspect_excludes_hidden_and_clipped_text_and_labels() {
    let mut pipe = Pipe::new();
    pipe.ok(load(
        r#"<!doctype html><style>body{margin:0}div,svg{position:absolute;top:0}</style>
        <div style="display:none"><span aria-label="a">hidden</span></div>
        <div aria-label="b" style="visibility:hidden">hidden</div>
        <div aria-label="c" style="width:0;height:0;overflow:hidden">clipped</div>
        <div aria-label="d" style="opacity:0">transparent</div>
        <div style="top:80px" title="below">offscreen</div>
        <svg width="80" height="40"><defs><text y="18">template</text></defs>
          <text y="18" visibility="hidden" aria-label="svg">invisible</text>
          <rect width="0" height="30"><title>empty</title></rect>
        </svg>
        <div style="text-transform:uppercase">ok</div><script>const unpainted=888;</script>"#,
    ));
    let r = pipe.inspect();
    assert_eq!(labels(&r), ["OK"], "{r}");
    assert_eq!(r["elements"], json!([]));
    assert_eq!(r["focus"], Value::Null);
}

#[test]
fn inspect_and_tab_ignore_author_dom_and_serialization_overrides() {
    let mut pipe = Pipe::new();
    let html = r#"<!doctype html><body style="margin:0"><button aria-label="real">42</button>"#;
    pipe.ok(load(html));
    let clean = pipe.inspect();
    let mut hostile = Pipe::new();
    hostile.ok(load(&format!(
        "{html}{}",
        r#"<script>
        Element.prototype.getBoundingClientRect = () => ({x:999,y:999,width:999,height:999});
        Element.prototype.getClientRects = () => [];
        Object.defineProperty(Node.prototype,'textContent',{get(){return 'forged'}});
        Object.defineProperty(document,'activeElement',{get(){throw Error('poison')}});
        document.createRange = () => null;
        document.querySelectorAll = () => [];
        Object.defineProperty(window,'scrollY',{get(){return 999}});
        JSON.stringify = () => '"forged"';
        </script>"#
    )));
    assert_eq!(hostile.inspect(), clean);
    assert_eq!(clean["focus"], Value::Null);
    for p in [&mut pipe, &mut hostile] {
        p.ok(json!({"op":"input","event":{"type":"keyDown","key":"Tab"}}));
    }
    let focused = hostile.inspect();
    assert_eq!(focused, pipe.inspect());
    assert_eq!(
        focused["focus"],
        json!({"tag":"button","label":"real","box":focused["elements"][0]["box"]})
    );
}

#[test]
fn wheel_clamps_document_and_reports_unconsumed_axes() {
    let mut pipe = Pipe::new();
    pipe.ok(load(
        r#"<!doctype html><body style="margin:0"><div style="height:240px">top</div>
        <div style="position:absolute;top:210px">end</div>"#,
    ));
    let r = pipe.wheel(10, 10, 4, 250);
    assert_eq!(r["scrolled"], true);
    assert_eq!(r["prevented"], false);
    assert_eq!(r["remainingDeltaY"], 50.);
    assert_eq!(r["remainingDeltaX"], 4.);
    assert_eq!(r["scroll"], json!({"x":0.,"y":200.,"maxX":0.,"maxY":200.}));
    let s = pipe.inspect();
    assert_eq!(s["scroll"], r["scroll"]);
    assert_eq!(labels(&s), ["end"]);
    assert_eq!(s["text"][0]["box"]["y"], 10.);
    let r = pipe.wheel(10, 10, 0, 8);
    assert_eq!(r["scrolled"], false);
    assert_eq!(r["remainingDeltaY"], 8.);
    assert_eq!(pipe.wheel(10, 10, 0, -205)["remainingDeltaY"], -5.);
}

#[test]
fn wheel_chains_from_hit_scroller_and_moves_its_direct_text() {
    let mut pipe = Pipe::new();
    pipe.ok(load(r#"<!doctype html><body style="margin:0">
        <div style="width:60px;height:20px;overflow:auto;line-height:20px">One<br>Two<br>Three<br>Four</div>
        <div style="height:120px"></div>"#));
    assert_eq!(labels(&pipe.inspect()), ["One"]);
    let before = pipe.capture();
    let r = pipe.wheel(8, 8, 0, 20);
    assert_eq!(r["scroll"]["y"], 0.);
    assert_eq!(r["containers"][0]["y"], 20.);
    assert_eq!(labels(&pipe.inspect()), ["Two"]);
    assert_ne!(before.data(), pipe.capture().data());
    let max = r["containers"][0]["maxY"].as_f64().unwrap();
    let r = pipe.wheel(8, 8, 0, 200);
    assert_eq!(r["containers"][0]["y"], max);
    assert_eq!(r["scroll"]["y"], 100.);
    assert_eq!(r["remainingDeltaY"], 120. - max);
}

#[test]
fn trusted_wheel_bubbles_and_cancellation_consumes_the_gesture() {
    let mut pipe = Pipe::new();
    pipe.ok(load(
        r#"<!doctype html><body style="margin:0">
        <div style="height:200px" id="hit">before</div><script>
        const Wheel = WheelEvent;
        window.addEventListener("wheel", e => {
            if (e.target === hit && e instanceof Wheel && e.isTrusted && e.cancelable && e.bubbles
                && e.clientX === 7 && e.clientY === 9 && e.deltaX === -3 && e.deltaY === 51
                && e.deltaMode === 0 && e.shiftKey) {
                hit.textContent = "seen";
                e.preventDefault();
            }
        }, {passive:false});
        document.elementFromPoint = () => null;
        window.WheelEvent = function(){throw Error('forged')};
        </script>"#,
    ));
    let r = pipe.wheel(7, 9, -3, 51);
    assert_eq!(r["prevented"], true);
    assert_eq!(r["scrolled"], false);
    assert_eq!(r["scroll"]["y"], 0.);
    assert_eq!(r["remainingDeltaX"], 0.);
    assert_eq!(r["remainingDeltaY"], 0.);
    assert_eq!(labels(&pipe.inspect()), ["seen"]);
}

#[test]
fn wheel_updates_both_axes_and_notifies_the_nested_scroll_target() {
    let mut pipe = Pipe::new();
    pipe.ok(load(
        r#"<!doctype html><body style="margin:0">
        <div style="width:60px;height:30px;overflow:auto" id="pane">
          <div style="width:140px;height:120px">hello</div>
        </div>
        <script>
        pane.addEventListener("scroll", e => {
            if (e.isTrusted && pane.scrollLeft === 80 && pane.scrollTop === 30)
                pane.setAttribute("aria-label","moved");
        });
        </script>"#,
    ));
    let r = pipe.wheel(10, 10, 84, 30);
    assert_eq!(
        r["containers"],
        json!([{"x":80.,"y":30.,"maxX":80.,"maxY":90.}])
    );
    assert_eq!(r["remainingDeltaX"], 4.);
    assert_eq!(r["remainingDeltaY"], 0.);
    assert_eq!(r["scroll"]["y"], 0.);
    let until = Instant::now() + Duration::from_secs(2);
    loop {
        let snapshot = pipe.inspect();
        if snapshot["elements"][0]["ariaLabel"] == "moved" {
            break;
        }
        assert!(Instant::now() < until, "missing scroll event: {snapshot}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn wheel_does_not_scroll_overflow_hidden_or_clear_offscreen_focus() {
    let mut pipe = Pipe::new();
    pipe.ok(load(
        r#"<!doctype html><body style="margin:0">
        <div style="height:30px;overflow:hidden">
            <button aria-label="keep">keep</button><div style="height:200px"></div>
        </div><div style="height:150px"></div>"#,
    ));
    pipe.ok(json!({"op":"input","event":{"type":"keyDown","key":"Tab"}}));
    let r = pipe.wheel(5, 6, 0, 65);
    assert_eq!(r["containers"], json!([]));
    assert_eq!(r["scroll"]["y"], 65.);
    let snapshot = pipe.inspect();
    assert_eq!(snapshot["focus"]["label"], "keep");
    assert!(snapshot["focus"]["box"]["y"].as_f64().unwrap() < 0.);
    assert_eq!(snapshot["elements"], json!([]));
    assert_eq!(labels(&snapshot).len(), 0);
}

#[test]
fn inspect_uses_current_line_breaks_and_scrollport_clip() {
    let mut pipe = Pipe::new();
    pipe.ok(load(
        r#"<!doctype html><body style="margin:0">
        <div style="width:50vw;line-height:20px;overflow:hidden;height:40px">1234 5678 9012</div>"#,
    ));
    let narrow = pipe.inspect();
    assert_eq!(labels(&narrow), ["1234", "5678"]);
    assert_eq!(
        narrow["text"][1]["box"]["y"].as_f64().unwrap()
            - narrow["text"][0]["box"]["y"].as_f64().unwrap(),
        20.
    );
    pipe.ok(json!({"op":"resize","width":320,"height":60}));
    let wide = pipe.inspect();
    assert_eq!(labels(&wide), ["1234 5678 9012"]);
    assert_eq!(wide["viewport"]["width"], 320.);
}
