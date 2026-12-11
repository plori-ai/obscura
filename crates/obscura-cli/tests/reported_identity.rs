//! What a page reads, what the DevTools protocol answers and what a server
//! receives describe one browser, and that browser is the host it runs on.
#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[path = "support/server_ready.rs"]
mod server_ready;

struct Server(Child, std::path::PathBuf);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

type Seen = Arc<Mutex<HashMap<String, HashMap<String, String>>>>;

#[cfg(feature = "render")]
const SUBRESOURCES: &[&str] = &["/pixel.gif", "/frame"];
#[cfg(not(feature = "render"))]
const SUBRESOURCES: &[&str] = &["/frame"];

/// Serves the page, an image and a fetch target; records each request's headers.
fn site() -> (u16, Seen, Arc<tokio::sync::Notify>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let record = seen.clone();
    let requested = Arc::new(tokio::sync::Notify::new());
    let notify = requested.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let record = record.clone();
            let notify = notify.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).map_or(false, |n| n == 1) {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                let headers = head.lines().skip(1).filter_map(|line| line.split_once(':'))
                    .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
                    .collect();
                record.lock().unwrap().insert(path.clone(), headers);
                notify.notify_one();
                let (kind, body): (&str, &[u8]) = match path.as_str() {
                    "/page" => ("text/html", b"<!doctype html><title>p</title><img src=\"/pixel.gif\"><iframe src=\"/frame\"></iframe>"),
                    "/frame" => ("text/html", b"<!doctype html><title>f</title><p>frame</p>"),
                    "/pixel.gif" => ("image/gif", b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;"),
                    _ => ("text/plain", b"ok"),
                };
                let _ = stream.write_all(format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                ).as_bytes());
                let _ = stream.write_all(body);
            });
        }
    });
    (port, seen, requested)
}

fn affinity_cpu_count() -> u32 {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    assert_eq!(unsafe { libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) }, 0);
    unsafe { libc::CPU_COUNT(&set) as u32 }
}

fn mem_total_bytes() -> u64 {
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap();
    let kib: u64 = meminfo.lines().find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok()).unwrap();
    kib * 1024
}

type Probe = (Value, Value, HashMap<String, HashMap<String, String>>);

/// Starts the server with `extra` arguments, loads the page and returns the
/// protocol's version answer, the page's values and the recorded requests.
async fn probe(label: &str, extra: &[&str]) -> Probe {
    let (site_port, seen, requested) = site();
    let root = std::env::temp_dir().join(format!("obscura-reported-identity-{label}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let ready = root.join("ready.json");
    let mut server = Server(Command::new(env!("CARGO_BIN_EXE_obscura"))
        .args(["serve", "--host", "127.0.0.1", "--port", "0", "--workers", "1", "--allow-private-network", "--ready-file"])
        .arg(&ready).args(extra)
        .env_remove("LANGUAGE").env_remove("LC_ALL").env_remove("LC_MESSAGES").env_remove("OBSCURA_TIMEZONE")
        .env("LANG", "pt_BR.UTF-8").env("TZ", "Asia/Tokyo")
        .stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(), root);
    let address: Value = server_ready::read(&mut server.0, &ready).await;
    let (socket, _) = connect_async(format!("ws://127.0.0.1:{}/devtools/browser", address["port"])).await.unwrap();
    let mut cdp = Cdp { socket, next_id: 0 };

    let version = cdp.call(None, "Browser.getVersion", json!({})).await;
    let target = cdp.call(None, "Target.createTarget", json!({"url": "about:blank"})).await;
    let attached = cdp.call(None, "Target.attachToTarget", json!({"targetId": target["targetId"], "flatten": true})).await;
    let session = attached["sessionId"].as_str().unwrap().to_string();
    let page_url = format!("http://127.0.0.1:{site_port}/page");
    cdp.call(Some(&session), "Page.navigate", json!({"url": page_url})).await;
    tokio::time::timeout(server_ready::HANG_TIMEOUT, async {
        loop {
            {
                let requests = seen.lock().unwrap();
                if SUBRESOURCES.iter().all(|path| requests.contains_key(*path)) {
                    break;
                }
            }
            requested.notified().await;
        }
    }).await.expect("the page did not request its subresources");
    let evaluated = cdp.call(Some(&session), "Runtime.evaluate", json!({
        "expression": r#"(async () => {
            await fetch('/fetched');
            const high = await navigator.userAgentData.getHighEntropyValues(['platformVersion', 'architecture', 'bitness', 'uaFullVersion', 'fullVersionList']);
            return JSON.stringify({
                userAgent: navigator.userAgent, appVersion: navigator.appVersion, platform: navigator.platform,
                brands: navigator.userAgentData.brands, uaPlatform: navigator.userAgentData.platform, high,
                language: navigator.language, languages: navigator.languages,
                intlLocale: Intl.DateTimeFormat().resolvedOptions().locale,
                timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone, offset: new Date(2024, 0, 1).getTimezoneOffset(),
                cpus: navigator.hardwareConcurrency, memory: navigator.deviceMemory,
                screen: [screen.width, screen.height, screen.availWidth, screen.availHeight],
                outer: [outerWidth, outerHeight], inner: [innerWidth, innerHeight],
                plugins: navigator.plugins.length, pdf: navigator.pdfViewerEnabled, webdriver: navigator.webdriver,
                frame: [frames[0].navigator.userAgent, frames[0].navigator.platform, JSON.stringify(frames[0].navigator.userAgentData.brands),
                    frames[0].navigator.languages.join(), frames[0].navigator.hardwareConcurrency, frames[0].screen.width, frames[0].outerWidth],
            });
        })()"#,
        "awaitPromise": true, "returnByValue": true,
    })).await;
    let page: Value = serde_json::from_str(evaluated["result"]["value"].as_str().expect("probe result")).unwrap();
    let seen = seen.lock().unwrap().clone();
    println!("protocol: {version}\npage: {page}\nrequests: {seen:?}");
    (version, page, seen)
}

#[tokio::test(flavor = "current_thread")]
async fn page_protocol_and_requests_report_the_same_host_identity() {
    let (version, page, seen) = probe("default", &[]).await;

    assert_eq!(version["userAgent"], page["userAgent"]);
    assert_eq!(page["appVersion"].as_str().unwrap(), page["userAgent"].as_str().unwrap().trim_start_matches("Mozilla/"));
    let ua = page["userAgent"].as_str().unwrap();
    let chrome_major = ua.split("Chrome/").nth(1).unwrap().split('.').next().unwrap();
    assert_eq!(version["product"], json!(format!("Chrome/{chrome_major}.0.0.0")));
    let chromium = page["brands"].as_array().unwrap().iter().find(|b| b["brand"] == "Chromium").unwrap();
    assert_eq!(chromium["version"], json!(chrome_major));
    let chromium_full = page["high"]["fullVersionList"].as_array().unwrap().iter().find(|b| b["brand"] == "Chromium").unwrap();
    assert_eq!(page["high"]["uaFullVersion"], chromium_full["version"]);
    assert!(chromium_full["version"].as_str().unwrap().starts_with(&format!("{chrome_major}.")));

    let brands = page["brands"].as_array().unwrap().iter()
        .map(|b| format!("\"{}\";v=\"{}\"", b["brand"].as_str().unwrap(), b["version"].as_str().unwrap()))
        .collect::<Vec<_>>().join(", ");
    let languages: Vec<&str> = page["languages"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
    let mut expanded: Vec<String> = Vec::new();
    for language in &languages {
        for entry in [language.to_string(), language.split('-').next().unwrap().to_string()] {
            if !expanded.contains(&entry) { expanded.push(entry); }
        }
    }
    let accept_language = expanded.iter().enumerate()
        .map(|(i, l)| if i == 0 { l.to_string() } else { format!("{l};q=0.{}", 10 - i.min(9)) })
        .collect::<Vec<_>>().join(",");
    assert_eq!(page["frame"], json!([ua, page["platform"], serde_json::to_string(&page["brands"]).unwrap(),
        languages.join(","), page["cpus"], page["screen"][0], page["outer"][0]]));
    for &path in ["/page", "/fetched"].iter().chain(SUBRESOURCES) {
        let headers = &seen[path];
        assert_eq!(headers["user-agent"], ua, "{path}");
        assert_eq!(headers["sec-ch-ua"], brands, "{path}");
        assert_eq!(headers["sec-ch-ua-mobile"], "?0", "{path}");
        assert_eq!(headers["sec-ch-ua-platform"], format!("\"{}\"", page["uaPlatform"].as_str().unwrap()), "{path}");
        assert_eq!(headers["accept-language"], accept_language, "{path}");
    }

    let uname = String::from_utf8(Command::new("uname").arg("-m").output().unwrap().stdout).unwrap();
    assert_eq!(page["platform"], json!(format!("Linux {}", uname.trim())));
    assert!(ua.contains("(X11; Linux x86_64)"), "{ua}");
    assert_eq!(page["uaPlatform"], json!("Linux"));
    assert_eq!(page["high"]["platformVersion"], json!(""));
    assert_eq!((page["language"].clone(), page["intlLocale"].clone()), (json!("pt-BR"), json!("pt-BR")));
    assert_eq!((languages.clone(), accept_language.as_str()), (vec!["pt-BR"], "pt-BR,pt;q=0.9"));
    assert_eq!((page["timeZone"].clone(), page["offset"].clone()), (json!("Asia/Tokyo"), json!(-540)));
    assert_eq!(page["cpus"], json!(affinity_cpu_count()));
    assert_eq!(page["memory"].as_f64(), Some(obscura_net::identity::device_memory_gib(mem_total_bytes())));

    assert_eq!(page["screen"][0], page["outer"][0]);
    assert_eq!(page["screen"][1], page["outer"][1]);
    assert_eq!(page["screen"][2], page["screen"][0]);
    assert_eq!(page["screen"][3], page["screen"][1]);
    assert_eq!(page["outer"], page["inner"]);
    assert_eq!((page["plugins"].clone(), page["pdf"].clone(), page["webdriver"].clone()), (json!(5), json!(true), json!(false)));
}

struct Cdp {
    socket: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    next_id: u64,
}

impl Cdp {
    async fn call(&mut self, session: Option<&str>, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        self.socket.send(Message::Text(message.to_string().into())).await.unwrap();
        loop {
            let frame = tokio::time::timeout(server_ready::HANG_TIMEOUT, self.socket.next()).await
                .expect("CDP response timeout").expect("CDP stream").expect("CDP frame");
            let Message::Text(text) = frame else { continue };
            let value: Value = serde_json::from_str(&text).unwrap();
            if value["id"] == json!(id) {
                assert!(value.get("error").is_none(), "{value}");
                return value["result"].clone();
            }
        }
    }
}

// Chrome's --user-agent switch: the string changes everywhere, the client hints do not.
#[tokio::test(flavor = "current_thread")]
async fn command_line_user_agent_replaces_only_the_user_agent_string() {
    let chosen = "ExampleAgent/3.1 (X11; Linux x86_64)";
    let (version, page, seen) = probe("switch", &["--user-agent", chosen]).await;
    let (_, reference, reference_seen) = probe("switch-reference", &[]).await;
    assert_eq!((version["userAgent"].as_str(), page["userAgent"].as_str()), (Some(chosen), Some(chosen)));
    assert_eq!(page["brands"], reference["brands"]);
    for &path in ["/page", "/fetched"].iter().chain(SUBRESOURCES) {
        assert_eq!(seen[path]["user-agent"], chosen, "{path}");
        assert_eq!(seen[path]["sec-ch-ua"], reference_seen[path]["sec-ch-ua"], "{path}");
    }
}
