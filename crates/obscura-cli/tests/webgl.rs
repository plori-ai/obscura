use std::process::Command;

#[test]
fn fetch_leaves_webgl_unavailable() {
    let output = Command::new(env!("CARGO_BIN_EXE_obscura"))
        .args([
            "fetch",
            "data:text/html,<body></body>",
            "--wait",
            "0",
            "--eval",
            "['webgl','webgl2','experimental-webgl'].every(name => document.createElement('canvas').getContext(name) === null)",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "true");
}

#[cfg(feature = "render")]
#[test]
fn browsing_file_page_rejects_sibling_fetch() {
    let tmp = tempfile::tempdir().unwrap();
    let page = tmp.path().join("index.html");
    std::fs::write(tmp.path().join("asset.txt"), "local").unwrap();
    std::fs::write(&page, r#"<!doctype html><script>
window.blocked = false;
fetch('asset.txt').catch(error => { window.blocked = error instanceof TypeError; });
</script>"#).unwrap();
    let url = url::Url::from_file_path(page).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_obscura"))
        .args(["fetch", url.as_str(), "--wait", "0", "--eval", "window.blocked"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "true");
}

#[cfg(all(feature = "render", unix))]
#[test]
fn offline_video_fetch_and_xhr_read_only_local_assets() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("scene");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("bytes.bin"), [0, 255, 128]).unwrap();
    std::fs::create_dir(root.join("assets")).unwrap();
    std::fs::write(root.join("assets/data.json"), r#"{"name":"café"}"#).unwrap();
    std::fs::write(root.join("large.bin"), [0; 33]).unwrap();
    std::fs::write(tmp.path().join("outside"), [1]).unwrap();
    std::os::unix::fs::symlink("../outside", root.join("link")).unwrap();
    let page = root.join("index.html");
    std::fs::write(&page, r#"<!doctype html><style>body{margin:0;width:64px;height:64px}</style><body>
<script>
window.DUR = window.FPS = 1;
window.seek = () => {};
function read(path) {
  return new Promise(resolve => {
    const x = new XMLHttpRequest();
    x.open('GET', path);
    x.responseType = 'arraybuffer';
    x.onload = () => resolve(String(new Uint8Array(x.response)));
    x.onerror = () => resolve('blocked');
    x.send();
  });
}
async function expectBlocked(input, init) {
  try {
    await fetch(input, init);
  } catch (error) {
    if (error instanceof TypeError) return;
    throw error;
  }
  throw Error('Unexpected access to ' + input);
}
window.READY = (async () => {
  if (await read('bytes.bin') !== '0,255,128') throw Error('binary');
  for (const path of ['../outside', 'link', 'missing', 'assets/', 'large.bin']) {
    if (await read(path) !== 'blocked') throw Error(path);
    await expectBlocked(path);
  }
  await expectBlocked(new URL('../outside', location.href).href);
  await expectBlocked('bytes.bin', {method: 'POST'});
  await expectBlocked(new Request('bytes.bin', {method: 'HEAD'}));
  const url = new URL('bytes.bin', location.href).href;
  const response = await fetch('bytes.bin');
  if (!(response instanceof Response) || !response.ok || response.status !== 200 || response.url !== url)
    throw Error('response metadata');
  if (!(response.body instanceof ReadableStream)) throw Error('body');
  const reader = response.body.getReader();
  const bytes = [];
  for (;;) {
    const {done, value} = await reader.read();
    if (done) break;
    bytes.push(...value);
  }
  if (String(bytes) !== '0,255,128' || !response.bodyUsed) throw Error('stream');
  const buffer = await (await fetch(new Request(url))).arrayBuffer();
  if (String(new Uint8Array(buffer)) !== '0,255,128') throw Error('arrayBuffer');
  const blob = await (await fetch(url, {method: 'GET'})).blob();
  if (String(new Uint8Array(await blob.arrayBuffer())) !== '0,255,128') throw Error('blob');
  const data = await fetch(new Request('assets/data.json'));
  if ((await data.json()).name !== 'café') throw Error('json');
  if (await (await fetch('assets/data.json')).text() !== '{"name":"café"}') throw Error('text');
})();
</script>"#).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_obscura"))
        .env("OBSCURA_FETCH_MAX_BODY_BYTES", "32")
        .args(["render", "--check", "--width", "64", "--height", "64"])
        .arg(page).output().unwrap();
    assert!(result.status.success(), "{result:?}");
}
