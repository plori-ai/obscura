#![cfg(feature = "render")]

use std::fmt::Write;
use std::fs;
use std::process::Command;
use std::sync::Arc;

use obscura_browser::{BrowserContext, Page};
use serde_json::{json, Value};
use url::Url;

fn fixture(dir: &std::path::Path, pause: u32, external: bool) -> Url {
    let mut script = String::from("globalThis.reports = []; const target = document.querySelector('div');\n");
    for index in 0..96 {
        if index == 48 && pause != 0 {
            writeln!(script, "Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, {pause});").unwrap();
        }
        let distance = (index % 17 + 1) * 4;
        let time = index % 5 * 250;
        writeln!(script, "{{ const effect = target.animate([{{transform:'translateX(0px)'}},{{transform:'translateX({distance}px)'}}], {{duration:1000,fill:'both'}}); effect.pause(); effect.currentTime={time}; reports.push(new DOMMatrixReadOnly(getComputedStyle(target).transform).m41); effect.cancel(); }}").unwrap();
    }
    let script = if external {
        fs::write(dir.join("animation.js"), script).unwrap();
        "<script src='animation.js'></script>".to_owned()
    } else {
        format!("<script>{script}</script>")
    };
    let file = dir.join("registration.html");
    fs::write(&file, format!("<!doctype html><body><div></div>{script}</body>")).unwrap();
    Url::from_file_path(file).unwrap()
}

fn fetch(url: &Url, script_budget_ms: Option<u32>) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_obscura"));
    command.args(["fetch", url.as_str(), "--wait", "0", "--timeout", "20", "--eval", "globalThis.reports"]);
    if let Some(budget) = script_budget_ms {
        command.env("OBSCURA_SCRIPT_DEADLINE_MS", budget.to_string());
    }
    command.output().expect("run a fresh browser process")
}

fn expected() -> Value {
    json!((0..96).map(|index| (index % 17 + 1) * (index % 5)).collect::<Vec<_>>())
}

#[tokio::test(flavor = "current_thread")]
async fn document_transform_samples_are_complete_across_repeated_navigations() {
    let dir = tempfile::tempdir().unwrap();
    let mut context = BrowserContext::new("registration".into());
    context.set_allow_file_access(true);
    let mut page = Page::new("registration".into(), Arc::new(context));
    for index in 0..8 {
        let url = fixture(dir.path(), if index == 3 { 5100 } else { 0 }, index % 2 == 0);
        page.navigate(url.as_str()).await.unwrap();
        assert_eq!(page.evaluate("globalThis.reports"), expected(), "navigation {index}");
    }
}

#[test]
fn document_transform_samples_are_complete_in_fresh_processes() {
    let dir = tempfile::tempdir().unwrap();
    for index in 0..6 {
        let url = fixture(dir.path(), if index == 2 { 5100 } else { 0 }, index % 2 == 0);
        let output = fetch(&url, None);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let observed: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(observed, expected(), "fresh process {index}");
    }
}

#[test]
fn a_document_beyond_its_script_budget_is_delivered_as_built_with_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let url = fixture(dir.path(), 500, false);
    let output = fetch(&url, Some(150));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("navigation script budget"), "{stderr}");
    let observed: Value = serde_json::from_slice(&output.stdout).unwrap();
    let observed = observed.as_array().unwrap();
    assert!(!observed.is_empty() && observed[..] == expected().as_array().unwrap()[..observed.len()], "{observed:?}");
}
