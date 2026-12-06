#![cfg(feature = "render")]

use std::sync::Arc;

use base64::Engine;
use obscura_browser::{BrowserContext, Page};
use serde_json::json;

#[tokio::test(flavor = "current_thread")]
async fn svg_transforms_use_the_local_fill_and_stroke_bounds() {
    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    let source = include_str!("../../../render-repros/svg-transform-reference.html");
    let encoded = base64::engine::general_purpose::STANDARD.encode(source);
    page.navigate(&format!("data:text/html;base64,{encoded}"))
        .await
        .unwrap();
    let result = page.evaluate(
        r#"(() => {
        const bounds = el => {
            const r = el.getBoundingClientRect();
            return [r.x, r.y, r.width, r.height].map(Math.round);
        };
        const path = document.querySelector('path'), group = document.querySelector('g');
        const before = bounds(path);
        path.style.transformOrigin = 'left top';
        return [before, bounds(path), bounds(group)];
    })()"#,
    );
    assert_eq!(
        result,
        json!([[32, 2, 36, 20], [50, 12, 36, 20], [92, 16, 21, 14]])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn embedded_svg_loads_before_its_parent_and_resizes_after_mutation() {
    use obscura_browser::InterceptResolution;

    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    let mut requests = page.enable_interception();
    {
        let navigation = page.navigate("http://127.0.0.1:9/page.html");
        tokio::pin!(navigation);
        loop {
            tokio::select! {
                result = &mut navigation => {
                    result.unwrap();
                    break;
                }
                request = requests.recv() => {
                    let request = request.unwrap();
                    let (mime, body) = if request.url.ends_with("/drawing.svg") {
                        ("image/svg+xml", r#"<svg xmlns="http://www.w3.org/2000/svg" width="26" height="11"/>"#)
                    } else {
                        ("text/html", r#"<!doctype html><object data="drawing.svg"></object><script>
                            onload = () => {
                                const host = document.querySelector('object');
                                const root = host.getSVGDocument().documentElement;
                                const size = () => [host.offsetWidth, host.offsetHeight];
                                const before = size();
                                root.setAttribute('width', '39');
                                window.sample = [root.namespaceURI, before, size()];
                            };
                        </script>"#)
                    };
                    request.resolver.send(InterceptResolution::Fulfill {
                        status: 200,
                        headers: [("Content-Type".into(), mime.into())].into(),
                        body: body.into(),
                        body_base64: base64::engine::general_purpose::STANDARD.encode(body),
                    }).unwrap();
                }
            }
        }
    }
    assert_eq!(
        page.evaluate("window.sample"),
        json!(["http://www.w3.org/2000/svg", [26, 11], [39, 11]])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn svg_image_dimensions_preserve_zero_and_use_a_nondegenerate_viewbox_ratio() {
    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    let mut html = String::from("<style>img { width: 42px }</style>");
    for attrs in ["width='0' height='19' viewBox='0 0 3 2'", "width='0' height='0'"] {
        let xml = format!("<svg xmlns='http://www.w3.org/2000/svg' {attrs}/>");
        let encoded = base64::engine::general_purpose::STANDARD.encode(xml);
        html.push_str(&format!("<img src='data:image/svg+xml;base64,{encoded}'>"));
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(html);
    page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
    assert_eq!(
        page.evaluate("Array.from(document.images, e => [e.getBoundingClientRect().height, e.naturalWidth, e.naturalHeight])"),
        json!([[28, 0, 19], [0, 0, 0]])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn individual_transforms_and_initial_origins_use_the_svg_reference_box() {
    let context =
        BrowserContext::with_storage_and_network("svg".into(), None, false, None, None, true);
    let mut page = Page::new("svg".into(), Arc::new(context));
    let source = format!(
        "{}{}",
        include_str!("../../../render-repros/svg-individual-transforms.html"),
        r#"<svg width="300" height="200" viewBox="0 0 300 200">
          <svg x="10" y="10" width="50%" height="25%"><rect id="nested" style="transform: rotate(90deg)" width="10" height="10"/></svg>
          <rect id="initial" x="50" y="50" width="10" height="10" style="transform: scale(2)"/>
          <rect id="viewbox" x="50" y="50" width="10" height="10" style="transform-origin: 50% 50%; scale: 2"/>
        </svg>"#
    );
    let encoded = base64::engine::general_purpose::STANDARD.encode(source);
    page.navigate(&format!("data:text/html;base64,{encoded}"))
        .await
        .unwrap();
    let result = page.evaluate(
        r#"['rotate', 'scale', 'translate', 'combined', 'image', 'nested', 'initial', 'viewbox'].map(id => {
            const el = document.getElementById(id), r = el.getBoundingClientRect();
            return [[r.x, r.y, r.width, r.height].map(v => Math.round(v * 100) / 100), getComputedStyle(el).transformOrigin];
        })"#,
    );
    assert_eq!(
        result,
        json!([
            [[-10, 10, 20, 40], "0px 0px"],
            [[90, 0, 80, 40], "20px 10px"],
            [[230, 40, 40, 20], "0px 0px"],
            [[308.79, 12.93, 42.43, 42.43], "20px 10px"],
            [[15, 65, 20, 40], "10px 15px"],
            [[0, 110, 10, 10], "0px 0px"],
            [[100, 200, 20, 20], "0px 0px"],
            [[-50, 100, 20, 20], "150px 100px"]
        ])
    );
}
