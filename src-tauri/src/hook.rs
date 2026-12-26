use crate::storage::{
    append_history_if_changed, data_dir, home_dir, now_kst_iso, read_json, write_json,
};
use serde_json::{Map, Value, json};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

fn clamp_percent(value: &Value) -> Option<i64> {
    value
        .as_f64()
        .map(|number| number.round().clamp(0.0, 100.0) as i64)
}

fn read_percent(limit: &Map<String, Value>) -> Option<(i64, i64)> {
    for key in [
        "used_percentage",
        "usedPercentage",
        "used_percent",
        "usedPercent",
    ] {
        if let Some(used) = limit.get(key).and_then(clamp_percent) {
            return Some((used, 100 - used));
        }
    }
    for key in [
        "remaining_percentage",
        "remainingPercentage",
        "remaining_percent",
        "remainingPercent",
    ] {
        if let Some(remaining) = limit.get(key).and_then(clamp_percent) {
            return Some((100 - remaining, remaining));
        }
    }
    None
}

fn reset_epoch(limit: &Map<String, Value>) -> Option<i64> {
    [
        "resets_at",
        "resetsAt",
        "reset_at",
        "resetAt",
        "reset_time",
        "resetTime",
    ]
    .iter()
    .find_map(|key| {
        let value = limit.get(*key)?;
        let epoch = value.as_i64().or_else(|| {
            let text = value.as_str()?;
            text.parse::<i64>()
                .ok()
                .or_else(|| crate::datetime::parse(text).map(|t| t.unix_timestamp()))
        })?;
        let seconds = if epoch > 1_000_000_000_000 {
            epoch / 1000
        } else {
            epoch
        };
        crate::collector::reset_text(seconds).map(|_| seconds)
    })
}

pub fn build_hook_status(raw: &str) -> Value {
    let payload = serde_json::from_str::<Value>(raw).unwrap_or_else(|_| json!({}));
    let rate_limits = ["rate_limits", "rateLimits", "limits"]
        .iter()
        .find_map(|key| payload.get(*key).and_then(Value::as_object));
    let limits = ["five_hour", "seven_day"]
        .iter()
        .filter_map(|kind| {
            let limit = rate_limits?.get(*kind)?.as_object()?;
            let (used, remaining) = read_percent(limit)?;
            let reset = reset_epoch(limit);
            Some(json!({
                "type": kind,
                "used_percent": used,
                "remaining_percent": remaining,
                "resets_at": reset,
                "reset_text": reset.and_then(crate::collector::reset_text)
            }))
        })
        .collect::<Vec<_>>();
    json!({
        "schema_version": 1,
        "captured_at": now_kst_iso(),
        "source": "claude_statusline_hook",
        "capture_method": "claude_statusline_hook",
        "parse_status": if limits.is_empty() { "failed" } else { "ok" },
        "limits": limits,
        "raw_status_text": ""
    })
}

fn summary(status: &Value) -> String {
    let Some(limits) = status.get("limits").and_then(Value::as_array) else {
        return "Claude limits: N/A".to_string();
    };
    if limits.is_empty() {
        return "Claude limits: N/A".to_string();
    }
    limits
        .iter()
        .filter_map(|limit| {
            let label = match limit.get("type").and_then(Value::as_str) {
                Some("five_hour") => "5h",
                Some("seven_day") => "7d",
                _ => return None,
            };
            let used = limit.get("used_percent").and_then(Value::as_i64)?;
            Some(format!("{label}:{used}% used"))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn run_cli_hook() -> Result<(), String> {
    let status_path = data_dir().join("claude-status.json");
    let history_dir = data_dir().join("history");
    let mut raw = String::new();
    io::stdin()
        .take(1024 * 1024)
        .read_to_string(&mut raw)
        .map_err(|error| error.to_string())?;
    let status = build_hook_status(&raw);
    // A real statusLine limit supersedes even a recent /usage summary.
    // Keep the last good sample if Claude sends an event with no quota.
    if status["parse_status"] == "ok" {
        let _guard = crate::storage::lock_status(&status_path)?;
        let previous = read_json(&status_path);
        write_json(&status_path, &status)?;
        append_history_if_changed(&history_dir, &status, previous.as_ref())?;
    }
    println!("{}", summary(&status));
    Ok(())
}

pub fn settings_path() -> PathBuf {
    home_dir().join(".claude").join("settings.json")
}

fn hook_command(executable: &Path) -> Option<String> {
    let path = executable.to_str()?;
    // Claude executes the status line through a shell. Do not interpolate shell syntax.
    if path.contains(['"', '$', '`', '%', '!', '\r', '\n']) {
        return None;
    }
    Some(format!("\"{path}\" --claude-status-hook"))
}

pub fn hook_installed() -> bool {
    let Some(command) = std::env::current_exe().ok().and_then(|p| hook_command(&p)) else {
        return false;
    };
    read_json(&settings_path()).is_some_and(|s| s["statusLine"]["command"] == command)
}

pub fn install_hook(executable: &Path) -> Result<Value, String> {
    let path = settings_path();
    let command = hook_command(executable).ok_or("앱 경로로 안전한 명령을 만들 수 없습니다.")?;
    let mut settings = if path
        .try_exists()
        .map_err(|_| "Claude 설정을 확인하지 못했습니다.")?
    {
        read_json(&path).ok_or("Claude 설정을 읽을 수 없어 원본을 유지했습니다.")?
    } else {
        json!({})
    };
    let object = settings
        .as_object_mut()
        .ok_or("Claude 설정 형식을 확인해 주세요.")?;
    if let Some(existing) = object.get("statusLine") {
        let status = if existing["command"] == command {
            "installed"
        } else {
            "replacement_required"
        };
        return Ok(json!({"status":status}));
    }
    object.insert(
        "statusLine".into(),
        json!({"type": "command", "command": command}),
    );
    write_json(&path, &settings)?;
    Ok(json!({"status":"installed"}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_fields_cannot_store_arbitrary_text() {
        let status = build_hook_status(
            r#"{"rate_limits":{"five_hour":{"used_percentage":25,"resets_at":"private","reset_custom":"private"}}}"#,
        );
        assert!(!status.to_string().contains("private"));
        assert!(status["limits"][0]["reset_text"].is_null());
        assert!(hook_command(Path::new("$(unknown)/monitor.exe")).is_none());
    }

    #[test]
    fn statusline_retains_exact_reset_seconds() {
        let status = build_hook_status(
            r#"{"rate_limits":{"five_hour":{"used_percentage":35,"resets_at":1800000045000},"seven_day":{"used_percentage":5,"resetsAt":1800000045}}}"#,
        );
        for item in status["limits"].as_array().unwrap() {
            assert_eq!(item["resets_at"], 1_800_000_045);
        }
    }

    #[test]
    fn statusline_payload_drops_raw_content() {
        let status = build_hook_status(
            r#"{"rate_limits":{"five_hour":{"used_percentage":35},"seven_day":{"remaining_percentage":22}}}"#,
        );
        assert_eq!(status["limits"][0]["remaining_percent"], 65);
        assert_eq!(status["limits"][1]["remaining_percent"], 22);
        assert_eq!(status["raw_status_text"], "");
    }
}
