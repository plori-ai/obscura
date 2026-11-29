#[cfg(all(feature = "render", unix))]
#[test]
fn video_command_contract() {
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/video_contract.py");
    let result = std::process::Command::new("python3")
        .arg(tests)
        .arg("-v")
        .env("OBSCURA_BIN", env!("CARGO_BIN_EXE_obscura"))
        .output()
        .expect("start video contract tests");
    eprint!("{}", String::from_utf8_lossy(&result.stderr));
    assert!(
        result.status.success(),
        "video contract tests exited {}",
        result.status
    );
}
