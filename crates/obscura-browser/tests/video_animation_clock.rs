#![cfg(feature = "render")]

use std::sync::Arc;
use obscura_browser::{BrowserContext, Page, RenderOptions, RenderSession};

#[tokio::test(flavor = "current_thread")]
async fn frame_clock_drives_css_waapi_and_one_callback_batch() {
    let mut context = BrowserContext::new("test".into());
    context.set_allow_file_access(true);
    let mut page = Page::new("clock".into(), Arc::new(context));
    page.set_viewport((128.0, 64.0));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../render-repros/video-animation-clock.html").canonicalize().unwrap();
    page.navigate(url::Url::from_file_path(path).unwrap().as_str()).await.unwrap();
    let js = page.js.as_mut().unwrap();
    js.execute_script("callbacks", r#"
        let samples = [];
        function tick(t) { samples.push([t, document.timeline.currentTime]); requestAnimationFrame(tick); }
        requestAnimationFrame(tick);
        window.seek = t => {
            const sample = samples.shift();
            if (samples.length || !sample || sample.some(ms => Math.abs(ms - 1000*t) > 0.000001))
                throw Error('unexpected animation frame sample: ' + JSON.stringify(sample));
        };
    "#).unwrap();
    let mut session = RenderSession::new(page, RenderOptions { measure:false, verify_repaint:true }).await.unwrap();
    let mut pictures = std::collections::HashMap::new();
    for index in [0, 15, 30, 15, 0, 30] {
        let frame = session.frame(index).await.unwrap();
        let rgba = frame.premultiplied_rgba();
        let end = 20 + (80 * index / 30) as usize;
        let pixel = |x: usize, y: usize| &rgba[(y*128+x)*4..(y*128+x)*4+4];
        assert_eq!(pixel(end-1, 10), [0, 0, 255, 255]);
        assert_eq!(pixel(end, 10), [255; 4]);
        assert_eq!(pixel(end-20, 30), [0, 0, 255, 255]);
        let left = (40 * index / 30) as usize;
        assert_eq!(pixel(left, 50), [0, 0, 255, 255]);
        assert_eq!(pixel(left+40, 50), [255; 4]);
        if let Some(previous) = pictures.insert(index, rgba.to_vec()) {
            assert_eq!(previous, rgba);
        }
    }
}
