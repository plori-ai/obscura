use std::sync::Arc;
use obscura_net::{CookieJar, ObscuraHttpClient};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn request(socket: &mut tokio::net::TcpStream) -> (String, Vec<u8>) {
    let mut data = Vec::new(); let mut chunk = [0; 4096];
    loop {
        let n = socket.read(&mut chunk).await.unwrap(); assert!(n > 0);
        data.extend_from_slice(&chunk[..n]);
        if let Some(end) = data.windows(4).position(|v| v == b"\r\n\r\n") {
            let head = String::from_utf8(data[..end].to_vec()).unwrap();
            let size = head.lines().filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .map(|(_, value)| value.trim().parse::<usize>().unwrap()).unwrap_or(0);
            if data.len() >= end + 4 + size { return (head, data[end+4..end+4+size].to_vec()); }
        }
    }
}

async fn redirects_preserve_method_and_body(stealth: bool) {
    for cross_origin in [false, true] {
    for (status, method, expected) in [(301,"PUT","PUT"),(302,"PUT","PUT"),(303,"HEAD","HEAD"),(303,"PUT","GET"),(302,"POST","GET"),(307,"POST","POST"),(308,"POST","POST")] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = url::Url::parse(&format!("http://{}/start", listener.local_addr().unwrap())).unwrap();
        let other = if cross_origin { Some(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap()) } else { None };
        let target = if let Some(other) = &other { format!("http://{}/finish", other.local_addr().unwrap()) } else { "/finish".into() };
        let fixture = tokio::spawn(async move {
            let (mut first, _) = listener.accept().await.unwrap();
            let (head, _) = request(&mut first).await; assert!(head.starts_with(method));
            assert!(head.to_ascii_lowercase().contains("x-routed: retained"));
            first.write_all(format!("HTTP/1.1 {status} Redirect\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
            let (mut second, _) = other.as_ref().unwrap_or(&listener).accept().await.unwrap();
            let (head, bytes) = request(&mut second).await;
            assert!(head.starts_with(&format!("{expected} /finish ")), "{status}: {head}");
            let lower = head.to_ascii_lowercase();
            assert!(lower.contains("x-routed: retained"));
            assert_eq!(lower.contains("authorization: bearer test"), !cross_origin, "credentials must not cross origins: {head}");
            assert_eq!(lower.contains("content-type: application/octet-stream"), expected != "GET", "body headers follow the redirect method: {head}");
            assert_eq!(bytes, if expected == "GET" || expected == "HEAD" { vec![] } else { b"abc".to_vec() });
            second.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await.unwrap();
        });
        let body = (method != "HEAD").then(|| b"abc".to_vec());
        let headers = Some([("x-routed".into(),"retained".into()),("Authorization".into(),"Bearer test".into()),
            ("content-type".into(),"application/octet-stream".into())].into());
        #[cfg(feature = "stealth")]
        let response = if stealth {
            obscura_net::StealthHttpClient::with_proxy(Arc::new(CookieJar::new()),None,true)
                .fetch_navigation_request(&url, method, body, headers, None).await.unwrap()
        } else {
            ObscuraHttpClient::with_full_options(Arc::new(CookieJar::new()),None,true)
                .fetch_navigation_request(&url, method, body, headers, None).await.unwrap()
        };
        #[cfg(not(feature = "stealth"))]
        let response = {
            assert!(!stealth);
            ObscuraHttpClient::with_full_options(Arc::new(CookieJar::new()),None,true)
                .fetch_navigation_request(&url, method, body, headers, None).await.unwrap()
        };
        assert_eq!(response.status,200); fixture.await.unwrap();
    }
    }
}

#[tokio::test]
async fn navigation_interception_redirects_preserve_method_and_body() {
    tokio::time::timeout(std::time::Duration::from_secs(10),redirects_preserve_method_and_body(false)).await.unwrap();
}

#[cfg(feature = "stealth")]
#[tokio::test]
async fn navigation_interception_redirects_preserve_method_and_body_in_stealth() {
    tokio::time::timeout(std::time::Duration::from_secs(10),redirects_preserve_method_and_body(true)).await.unwrap();
}

#[cfg(feature = "stealth")]
#[tokio::test]
async fn stealth_navigation_preserves_chrome_header_order() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let fixture = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let (head, _) = request(&mut socket).await;
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        head
    });
    let jar = Arc::new(CookieJar::new());
    jar.set_cookie("test=value; Path=/", &url);
    obscura_net::StealthHttpClient::with_proxy(jar, None, true)
        .fetch_navigation_request(&url, "GET", None,
            Some([("referer".into(), "https://example.com/".into())].into()), None).await.unwrap();
    let head = fixture.await.unwrap();
    let identity = obscura_net::identity::identity();
    assert!(head.contains(&format!("User-Agent: {}\r\n", identity.user_agent)), "unexpected UA: {head}");
    assert!(head.contains(&format!("sec-ch-ua: {}\r\n", identity.sec_ch_ua())), "unexpected client hints: {head}");
    assert!(head.contains(&format!("sec-ch-ua-platform: {}\r\n", identity.sec_ch_ua_platform())), "unexpected platform: {head}");
    assert!(head.contains(&format!("Accept-Language: {}\r\n", identity.accept_language())), "unexpected language: {head}");
    let names: Vec<_> = head.lines().skip(1).filter_map(|line| line.split_once(':').map(|(name, _)| name)).collect();
    for pair in [
        ("sec-ch-ua-platform", "Upgrade-Insecure-Requests"),
        ("Upgrade-Insecure-Requests", "User-Agent"),
        ("User-Agent", "Accept"), ("Accept", "Sec-Fetch-Site"),
        ("Sec-Fetch-Site", "Sec-Fetch-Mode"), ("Sec-Fetch-Mode", "Sec-Fetch-User"),
        ("Sec-Fetch-User", "Sec-Fetch-Dest"), ("Sec-Fetch-Dest", "Referer"),
        ("Referer", "Accept-Encoding"),
        ("Accept-Language", "Cookie"), ("Cookie", "priority"),
    ] {
        let first = names.iter().position(|name| *name == pair.0).unwrap();
        let second = names.iter().position(|name| *name == pair.1).unwrap();
        assert!(first < second, "unexpected header order: {head}");
    }
}

#[cfg(feature = "stealth")]
#[test]
fn chrome149_transport_uses_chromium_settings_and_priority() {
    use wreq::IntoEmulation;
    let profile = wreq_util::Emulation::builder()
        .profile(wreq_util::Profile::Chrome149)
        .platform(wreq_util::Platform::Windows)
        .build().into_emulation();
    let tls = profile.tls_options.unwrap();
    assert_eq!(tls.curves_list.as_deref(), Some("X25519MLKEM768:X25519:P-256:P-384"));
    assert!(tls.alps_use_new_codepoint && tls.enable_ech_grease);
    assert_eq!(tls.permute_extensions, Some(true));
    assert!(tls.certificate_compressors.is_some());
    let h2 = profile.http2_options.unwrap();
    assert_eq!(h2.header_table_size, Some(65536));
    assert_eq!(h2.enable_push, Some(false));
    assert_eq!(h2.initial_window_size, 6291456);
    assert_eq!(h2.max_header_list_size, Some(262144));
    assert_eq!(h2.headers_stream_dependency,
        Some(wreq::http2::StreamDependency::new(wreq::http2::StreamId::zero(), 255, true)));
}
