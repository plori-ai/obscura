// fontconfig 2.13.1 (Ubuntu 22.04) does not resolve `<dir prefix="relative">`, so the test
// runs with a copy of the config whose font directories are absolute paths.
pub fn path(config: &str) -> std::path::PathBuf {
    let source_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../obscura-render/tests/fontconfig")
        .canonicalize()
        .unwrap();
    let text = std::fs::read_to_string(source_dir.join(config))
        .unwrap()
        .replace(r#"<dir prefix="relative">"#, &format!("<dir>{}/", source_dir.display()));
    let dir = std::env::current_exe().unwrap().with_file_name("obscura-fontconfig");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(config);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let temporary = dir.join(format!("{config}.{}", std::process::id()));
        std::fs::write(&temporary, &text).unwrap();
        std::fs::rename(&temporary, &path).unwrap();
    }
    path
}

pub fn rerun(test: &str, configs: &[&str]) -> bool {
    let configs: Vec<_> = configs.iter().map(|config| path(config)).collect();
    if let Some(active) = std::env::var_os("FONTCONFIG_FILE") {
        if configs.iter().any(|config| config.as_os_str() == active.as_os_str()) {
            return false;
        }
    }
    for config in configs {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env("FONTCONFIG_FILE", &config)
            .status()
            .unwrap();
        assert!(status.success(), "{test} with {}", config.display());
    }
    true
}
