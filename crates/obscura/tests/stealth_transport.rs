#![cfg(feature = "stealth")]

use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::Duration;

use obscura::Browser;


fn spawn_server() -> (String, mpsc::Receiver<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (request_tx, request_rx) = mpsc::sync_channel(1);

    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();

        let mut request = Vec::new();
        let mut chunk = [0u8; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            let read = stream.read(&mut chunk).unwrap();
            if read == 0 {
                break;
            }
            request.extend_from_slice(&chunk[..read]);
        }
        request_tx
            .send(String::from_utf8(request).unwrap())
            .unwrap();

        let body = "<!doctype html><html><body>ok</body></html>";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body,
        );
        stream.write_all(response.as_bytes()).unwrap();
    });

    (format!("http://{}", addr), request_rx)
}

async fn navigation_request(stealth: bool) -> String {
    let (url, request_rx) = spawn_server();

    let browser = Browser::builder().stealth(stealth).build().unwrap();
    let mut page = browser.new_page().await.unwrap();
    page.goto(&url).await.unwrap();

    request_rx.recv_timeout(Duration::from_secs(5)).unwrap().to_ascii_lowercase()
}

// Only the stealth transport adds the emulated Chrome priority header.
#[tokio::test(flavor = "current_thread")]
async fn stealth_transport_requires_compile_time_and_runtime_opt_in() {
    std::env::set_var("OBSCURA_ALLOW_PRIVATE_NETWORK", "1");
    let user_agent = format!("user-agent: {}\r\n", obscura_net::identity::identity().user_agent).to_ascii_lowercase();

    let stealth = navigation_request(true).await;
    assert!(stealth.contains(&user_agent) && stealth.contains("priority: u=0, i\r\n"), "{stealth}");
    let ordinary = navigation_request(false).await;
    assert!(ordinary.contains(&user_agent) && !ordinary.contains("priority:"), "{ordinary}");
}
