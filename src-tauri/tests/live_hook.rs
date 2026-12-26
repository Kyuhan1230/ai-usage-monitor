#![cfg(not(feature = "updater-e2e"))]

use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

// Run the real hook entry point with an isolated home. It must never open the
// desktop app, run a provider CLI or touch the developer's own Claude files.
fn deliver(home: &Path, input: Value) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_codex-claude-usage"))
        .env("USERPROFILE", home)
        .env("HOME", home)
        .arg("--claude-status-hook")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{input}").unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn live_limits_replace_a_recent_summary_but_empty_events_do_not_erase_them() {
    let home = std::env::temp_dir().join(format!("live-hook-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let data = home.join(".codex-usage-wrapper");
    fs::create_dir(&data).unwrap();
    let path = data.join("claude-status.json");
    fs::write(
        &path,
        json!({
            "capture_method":"claude_usage_command","captured_at":time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap(),
            "parse_status":"ok","limits":[]
        })
        .to_string(),
    )
    .unwrap();
    deliver(
        &home,
        json!({
            "rate_limits":{"five_hour":{"used_percentage":35}},
            "prompt":"sensitive fixture"
        }),
    );
    let first = fs::read_to_string(&path).unwrap();
    let status: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(status["limits"][0]["remaining_percent"], 65);
    assert!(!first.contains("sensitive fixture"));
    deliver(&home, json!({"rate_limits":null}));
    assert_eq!(fs::read_to_string(path).unwrap(), first);
    let history = fs::read_dir(data.join("history"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let line = fs::read_to_string(history).unwrap();
    assert_eq!(line.lines().count(), 1);
    assert!(!line.contains("sensitive fixture"));
    fs::remove_dir_all(home).unwrap();
}
