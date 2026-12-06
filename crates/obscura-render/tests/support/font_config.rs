fn path(config: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../obscura-render/tests/fontconfig")
        .join(config)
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
