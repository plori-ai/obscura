#![cfg(feature = "render")]

use std::sync::Arc;

use base64::Engine;
use obscura_browser::{BrowserContext, Page, RenderOptions, RenderSession};

const FRAMES: u64 = 72;

async fn session() -> RenderSession {
    let mut page = Page::new("smil".into(), Arc::new(BrowserContext::new("smil".into())));
    page.set_viewport((200.0, 120.0));
    let source = include_str!("../../../render-repros/svg-smil-seek-order.html");
    let encoded = base64::engine::general_purpose::STANDARD.encode(source);
    page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
    RenderSession::new(page, RenderOptions { measure: false, verify_repaint: true }).await.unwrap()
}

async fn frames(order: &[u64]) -> Vec<Vec<u8>> {
    let mut session = session().await;
    let mut pictures = vec![Vec::new(); FRAMES as usize];
    for &index in order {
        pictures[index as usize] = session.frame(index).await.unwrap().premultiplied_rgba().to_vec();
    }
    pictures
}

#[tokio::test(flavor = "current_thread")]
async fn smil_frames_depend_only_on_document_time() {
    let forward: Vec<u64> = (0..FRAMES).collect();
    let backward: Vec<u64> = (0..FRAMES).rev().collect();
    let strided: Vec<u64> = (0..FRAMES).map(|i| i * 17 % FRAMES).collect();
    let expected = frames(&forward).await;
    assert!(expected.windows(2).filter(|pair| pair[0] != pair[1]).count() > FRAMES as usize / 2);
    for order in [&backward, &strided] {
        let pictures = frames(order).await;
        for (index, (picture, reference)) in pictures.iter().zip(&expected).enumerate() {
            assert!(picture == reference, "frame {index} differs after seeking in order {order:?}");
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn document_time_stays_at_zero_until_the_document_loads() {
    let mut page = Page::new("smil".into(), Arc::new(BrowserContext::new("smil".into())));
    let source = "<svg id='s'><rect><animate id='a' attributeName='x' from='0' to='10' dur='1s' begin='indefinite'/></rect></svg>\
        <script>const start = performance.now(); while (performance.now() - start < 40) {}\
        const s = document.getElementById('s'); window.parsed = s.getCurrentTime(); s.pauseAnimations();\
        document.getElementById('a').beginElementAt(0.25);</script>";
    let encoded = base64::engine::general_purpose::STANDARD.encode(source);
    page.navigate(&format!("data:text/html;base64,{encoded}")).await.unwrap();
    let times = page.evaluate("(() => { const svg = document.getElementById('s'), paused = svg.getCurrentTime(); \
        svg.setCurrentTime(0.75); return [window.parsed, paused, svg.querySelector('rect').x.animVal.value]; })()");
    assert_eq!(times, serde_json::json!([0, 0, 5]));
}
