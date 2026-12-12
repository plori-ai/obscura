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
