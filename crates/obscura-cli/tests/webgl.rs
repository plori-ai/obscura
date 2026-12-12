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

#[cfg(all(feature = "render", unix))]
#[test]
fn offline_video_xhr_reads_only_local_assets() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("scene");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("bytes.bin"), [0, 255, 128]).unwrap();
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
window.READY = (async () => {
  if (await read('bytes.bin') !== '0,255,128') throw Error('binary');
  for (const path of ['../outside', 'link', 'missing']) {
    if (await read(path) !== 'blocked') throw Error(path);
  }
  if (await fetch('bytes.bin').then(() => true, () => false)) throw Error('fetch');
})();
</script>"#).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_obscura"))
        .args(["render", "--check", "--width", "64", "--height", "64"])
        .arg(page).output().unwrap();
    assert!(result.status.success(), "{result:?}");
}
