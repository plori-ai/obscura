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
    ] {
        let mut pipe = Pipe::new();
        pipe.ok(load("<p>one"));
        pipe.reject(command);
    }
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
