use crate::storage::{append_history_if_changed, data_dir, now_kst_iso, read_json, write_json};
use chrono::{FixedOffset, TimeZone};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliState {
    Ready,
    NeedsReapproval,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthState {
    Authenticated,
    Unauthenticated,
    Unavailable,
    Error,
}

impl AuthState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Authenticated => "authenticated",
            Self::Unauthenticated => "unauthenticated",
            Self::Unavailable => "unavailable",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AuthProbe {
    pub state: AuthState,
    pub error: Option<String>,
    /// 판정 근거를 사람이 읽을 수 있게 남긴다. 종료 코드만 담으므로
    /// 계정 정보가 섞일 수 있는 stdout/stderr는 그대로 버린다.
    pub detail: Option<String>,
}

impl CliState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::NeedsReapproval => "needs_reapproval",
            Self::Missing => "missing",
        }
    }
}

#[cfg(windows)]
fn hide_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_window(_command: &mut Command) {}

fn is_protected_codex_desktop_resource(path: &Path) -> bool {
    let normalized = path
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    normalized.contains("\\windowsapps\\openai.codex_")
        && normalized.contains("\\app\\resources\\codex")
}

pub struct TrustedCli {
    path: PathBuf,
    sha256: String,
    // Keep the read-only handle alive through process creation.
    _file: File,
}

impl TrustedCli {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

fn cli_name(provider: &str) -> Option<&'static str> {
    match provider {
        "codex" => Some("codex.exe"),
        "claude" => Some("claude.exe"),
        _ => None,
    }
}

fn cli_approval_path(provider: &str) -> PathBuf {
    data_dir().join(format!("{provider}-cli-approval.json"))
}

#[cfg(windows)]
fn is_local_absolute(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    path.is_absolute()
        && matches!(
            path.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        )
}

#[cfg(not(windows))]
fn is_local_absolute(path: &Path) -> bool {
    path.is_absolute()
}

fn has_cli_name(path: &Path, expected: &str) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(expected))
}

pub fn inspect_trusted_cli(provider: &str, path: &Path) -> Result<TrustedCli, String> {
    let name = cli_name(provider).ok_or("지원하지 않는 CLI입니다.")?;
    if !is_local_absolute(path) || !has_cli_name(path, name) {
        return Err(format!(
            "{name}의 로컬 전체 경로를 입력해 주세요. 스크립트는 지원하지 않습니다."
        ));
    }
    let path = path
        .canonicalize()
        .map_err(|_| "실행 파일을 찾지 못했습니다.")?;
    if !is_local_absolute(&path)
        || !has_cli_name(&path, name)
        || is_protected_codex_desktop_resource(&path)
    {
        return Err("독립 실행 CLI의 로컬 실행 파일만 지정할 수 있습니다.".into());
    }
    let metadata = path
        .metadata()
        .map_err(|_| "실행 파일을 읽지 못했습니다.")?;
    if !metadata.is_file() || metadata.len() > 512 * 1024 * 1024 {
        return Err("일반 실행 파일만 지정할 수 있습니다.".into());
    }

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // FILE_SHARE_READ: reject other writers/deleters while held.
    }
    let mut file = options
        .open(&path)
        .map_err(|_| "실행 파일을 읽지 못했습니다.")?;
    let mut header = [0_u8; 2];
    file.read_exact(&mut header)
        .map_err(|_| "Windows 실행 파일이 아닙니다.")?;
    if header != *b"MZ" {
        return Err("Windows 실행 파일이 아닙니다.".into());
    }
    let mut hasher = Sha256::new();
    hasher.update(header);
    let mut reader = BufReader::new(&mut file);
    loop {
        let bytes = reader
            .fill_buf()
            .map_err(|_| "실행 파일을 읽지 못했습니다.")?;
        if bytes.is_empty() {
            break;
        }
        hasher.update(bytes);
        let count = bytes.len();
        reader.consume(count);
    }
    Ok(TrustedCli {
        path,
        sha256: format!("{:x}", hasher.finalize()),
        _file: file,
    })
}

pub fn save_cli_approval(provider: &str, cli: &TrustedCli) -> Result<(), String> {
    let path = cli.path.to_str().ok_or("실행 경로를 저장할 수 없습니다.")?;
    write_json(
        &cli_approval_path(provider),
        &json!({ "path": path, "sha256": cli.sha256 }),
    )
}

fn resolve_approved_cli(provider: &str, approval: &Value) -> Option<TrustedCli> {
    let recorded_path = Path::new(approval.get("path")?.as_str()?);
    let recorded_hash = approval.get("sha256")?.as_str()?;
    let actual = inspect_trusted_cli(provider, recorded_path).ok()?;
    (actual.path == recorded_path && actual.sha256 == recorded_hash).then_some(actual)
}

fn resolve_trusted_cli(provider: &str) -> Option<TrustedCli> {
    let approval = read_json(&cli_approval_path(provider))?;
    resolve_approved_cli(provider, &approval)
}

pub fn resolve_codex_command() -> Option<TrustedCli> {
    resolve_trusted_cli("codex")
}

pub fn resolve_claude_command() -> Option<TrustedCli> {
    resolve_trusted_cli("claude")
}

fn cli_state(provider: &str) -> CliState {
    if resolve_trusted_cli(provider).is_some() {
        CliState::Ready
    } else if cli_approval_path(provider).exists() {
        CliState::NeedsReapproval
    } else {
        CliState::Missing
    }
}

pub fn codex_cli_state() -> CliState {
    cli_state("codex")
}

pub fn claude_cli_state() -> CliState {
    cli_state("claude")
}

fn auth_state_from_success(success: bool) -> AuthState {
    if success {
        AuthState::Authenticated
    } else {
        AuthState::Unauthenticated
    }
}

/// 종료 코드는 계정 정보를 담지 않으면서 판정 근거를 설명한다.
/// 이 값이 없으면 사용자는 왜 로그인이 필요하다고 나오는지 확인할 방법이 없다.
fn exit_detail(status: std::process::ExitStatus) -> Option<String> {
    if status.success() {
        return None;
    }
    Some(match status.code() {
        Some(code) => format!("종료 코드 {code}"),
        None => "비정상 종료".to_string(),
    })
}

fn probe_auth_command(
    executable: Option<TrustedCli>,
    arguments: &[&str],
    timeout: Duration,
) -> AuthProbe {
    let Some(executable) = executable else {
        return AuthProbe {
            state: AuthState::Unavailable,
            error: None,
            detail: Some("실행 파일을 찾지 못했습니다.".to_string()),
        };
    };
    let mut command = Command::new(executable.path());
    command.args(arguments).stdin(Stdio::null());
    match command_output_with_timeout(command, timeout) {
        Ok(output) => AuthProbe {
            // 계정 이메일이나 조직명이 포함될 수 있는 stdout/stderr는 판정 후 즉시 버립니다.
            state: auth_state_from_success(output.status.success()),
            error: None,
            detail: exit_detail(output.status),
        },
        Err(error) => AuthProbe {
            state: AuthState::Error,
            detail: Some(error.clone()),
            error: Some(error),
        },
    }
}

pub fn probe_codex_auth(timeout: Duration) -> AuthProbe {
    probe_auth_command(resolve_codex_command(), &["login", "status"], timeout)
}

pub fn probe_claude_auth(timeout: Duration) -> AuthProbe {
    probe_auth_command(resolve_claude_command(), &["auth", "status"], timeout)
}

fn write_rpc(stdin: &mut impl Write, message: &Value) -> Result<(), String> {
    writeln!(
        stdin,
        "{}",
        serde_json::to_string(message).map_err(|error| error.to_string())?
    )
    .map_err(|error| error.to_string())?;
    stdin.flush().map_err(|error| error.to_string())
}

fn stop_child(child: &mut Child) {
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
}

fn clamp_percent(value: f64) -> i64 {
    value.round().clamp(0.0, 100.0) as i64
}

fn reset_text(epoch_seconds: i64) -> Option<String> {
    let offset = FixedOffset::east_opt(9 * 60 * 60)?;
    let date = offset.timestamp_opt(epoch_seconds, 0).single()?;
    Some(format!("resets {}", date.format("%m/%d %H:%M")))
}

fn codex_limit(window: &Value, index: usize) -> Option<Value> {
    let used = window.get("usedPercent")?.as_f64().map(clamp_percent)?;
    let duration = window.get("windowDurationMins").and_then(Value::as_i64);
    let kind = match duration {
        Some(minutes) if minutes <= 6 * 60 => "five_hour",
        Some(minutes) if minutes <= 8 * 24 * 60 => "weekly",
        Some(_) => "monthly",
        None if index == 0 => "five_hour",
        None => "weekly",
    };
    let resets_at = window.get("resetsAt").and_then(Value::as_i64);
    Some(json!({
        "type": kind,
        "used_percent": used,
        "remaining_percent": 100 - used,
        "reset_text": resets_at.and_then(reset_text),
        "resets_at": resets_at,
        "window_duration_mins": duration,
    }))
}

pub fn build_codex_status(rate_result: &Value) -> Value {
    let rate_limits = rate_result.get("rateLimits").and_then(Value::as_object);
    let limits = ["primary", "secondary"]
        .iter()
        .enumerate()
        .filter_map(|(index, key)| {
            rate_limits?
                .get(*key)
                .and_then(|value| codex_limit(value, index))
        })
        .collect::<Vec<_>>();
    let captured_at = now_kst_iso();
    let ok = !limits.is_empty();
    json!({
        "schema_version": 1,
        "captured_at": captured_at,
        "source": "codex_app_server",
        "capture_method": "codex_app_server",
        "parse_status": if ok { "ok" } else { "failed" },
        "limits": limits,
        "raw_status_text": "",
        "rate_limit_reset_credits": rate_result.get("rateLimitResetCredits"),
        "spend_control_reached": rate_result.get("spendControlReached"),
        "capture": {
            "state": if ok { "on_demand_ok" } else { "on_demand_failed" },
            "detail": "official Codex app-server account snapshot",
            "heartbeat_at": captured_at,
            "mode": "on_demand"
        }
    })
}

pub fn capture_codex(
    status_path: &Path,
    history_dir: &Path,
    timeout: Duration,
) -> Result<Value, String> {
    let executable = resolve_codex_command().ok_or_else(|| {
        "Codex CLI의 승인된 파일을 확인할 수 없습니다. 설정에서 다시 지정해 주세요.".to_string()
    })?;
    let mut command = Command::new(executable.path());
    command
        .args(["app-server", "--listen", "stdio://"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_window(&mut command);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Codex stdin을 열 수 없습니다.".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Codex stdout을 열 수 없습니다.".to_string())?;
    let stderr = child.stderr.take();
    let (sender, receiver) = mpsc::channel::<String>();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = sender.send(line);
        }
    });
    let stderr_thread = thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_string(&mut text);
        }
        text
    });

    write_rpc(
        &mut stdin,
        &json!({
            "method": "initialize",
            "id": 1,
            "params": {"clientInfo": {"name": "ai_usage_monitor", "title": "AI Usage Monitor", "version": env!("CARGO_PKG_VERSION")}}
        }),
    )?;

    let deadline = Instant::now() + timeout;
    let mut rate_result = None;
    let mut initialized = false;
    while Instant::now() < deadline && rate_result.is_none() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let line = match receiver.recv_timeout(remaining.min(Duration::from_millis(250))) {
            Ok(line) => line,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        let message = match serde_json::from_str::<Value>(&line) {
            Ok(message) => message,
            Err(_) => continue,
        };
        match message.get("id").and_then(Value::as_i64) {
            Some(1) if message.get("error").is_none() => {
                initialized = true;
                write_rpc(&mut stdin, &json!({"method": "initialized"}))?;
                write_rpc(
                    &mut stdin,
                    &json!({"method": "account/rateLimits/read", "id": 2}),
                )?;
            }
            Some(1) => break,
            Some(2) => rate_result = message.get("result").cloned(),
            _ => {}
        }
    }
    drop(stdin);
    stop_child(&mut child);
    let stderr = stderr_thread.join().unwrap_or_default();
    if !initialized {
        return Err(format!(
            "Codex app-server 초기화에 실패했습니다. {}",
            stderr.trim()
        ));
    }
    let rate_result =
        rate_result.ok_or_else(|| "Codex 계정 한도 응답 시간이 초과됐습니다.".to_string())?;
    let status = build_codex_status(&rate_result);
    let previous = read_json(status_path);
    write_json(status_path, &status)?;
    append_history_if_changed(history_dir, &status, previous.as_ref())?;
    Ok(status)
}

fn command_output_with_timeout(mut command: Command, timeout: Duration) -> Result<Output, String> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_window(&mut command);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait().map_err(|error| error.to_string())? {
            Some(_) => return child.wait_with_output().map_err(|error| error.to_string()),
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "명령 실행 시간이 {}초를 넘었습니다.",
                    timeout.as_secs()
                ));
            }
            None => thread::sleep(Duration::from_millis(50)),
        }
    }
}

pub fn parse_claude_usage(raw: &str) -> Vec<Value> {
    let pattern = Regex::new(
        r"(?i):\s*(\d{1,3})%\s+used(?:\s+[·•]\s+resets\s+([A-Za-z]{3})\s+(\d{1,2}),\s+(\d{1,2})(?::(\d{2}))?(am|pm))?",
    )
    .expect("valid Claude usage pattern");
    raw.lines()
        .filter_map(|line| {
            let kind = if line.starts_with("Current session:") {
                "five_hour"
            } else if line.starts_with("Current week (all models):") {
                "seven_day"
            } else {
                return None;
            };
            let captures = pattern.captures(line)?;
            let used = captures.get(1)?.as_str().parse::<i64>().ok()?.clamp(0, 100);
            let reset = captures.get(2).and_then(|month| {
                let month_number = match month.as_str().to_ascii_lowercase().as_str() {
                    "jan" => 1,
                    "feb" => 2,
                    "mar" => 3,
                    "apr" => 4,
                    "may" => 5,
                    "jun" => 6,
                    "jul" => 7,
                    "aug" => 8,
                    "sep" => 9,
                    "oct" => 10,
                    "nov" => 11,
                    "dec" => 12,
                    _ => return None,
                };
                let day = captures.get(3)?.as_str().parse::<u32>().ok()?;
                let mut hour = captures.get(4)?.as_str().parse::<u32>().ok()?;
                let minute = captures.get(5).map_or("00", |value| value.as_str());
                let meridiem = captures.get(6)?.as_str().to_ascii_lowercase();
                if meridiem == "pm" && hour < 12 {
                    hour += 12;
                }
                if meridiem == "am" && hour == 12 {
                    hour = 0;
                }
                Some(format!(
                    "resets {month_number:02}/{day:02} {hour:02}:{minute}"
                ))
            });
            Some(json!({
                "type": kind,
                "used_percent": used,
                "remaining_percent": 100 - used,
                "reset_text": reset
            }))
        })
        .collect()
}

pub fn build_claude_status(raw: &str, error: Option<&str>) -> Value {
    let limits = if error.is_none() {
        parse_claude_usage(raw)
    } else {
        Vec::new()
    };
    let summary = error.is_none()
        && raw
            .to_ascii_lowercase()
            .contains("using your subscription to power your claude code usage");
    let captured_at = now_kst_iso();
    let ok = !limits.is_empty() || summary;
    json!({
        "schema_version": 1,
        "captured_at": captured_at,
        "source": "claude_usage_command",
        "capture_method": "claude_usage_command",
        "parse_status": if ok { "ok" } else { "failed" },
        "error": error,
        "limits": limits,
        "summary_status": if summary { Some("subscription_usage_summary") } else { None },
        "raw_status_text": "",
        "capture": {
            "state": if ok { "on_demand_ok" } else { "on_demand_failed" },
            "heartbeat_at": captured_at,
            "mode": "on_demand"
        }
    })
}

pub fn capture_claude(
    status_path: &Path,
    history_dir: &Path,
    timeout: Duration,
) -> Result<Value, String> {
    let executable = resolve_claude_command().ok_or_else(|| {
        "Claude Code를 찾을 수 없습니다.".to_string()
    })?;
    let mut command = Command::new(executable.path());
    command.arg("/usage");
    let output = command_output_with_timeout(command, timeout)?;
    let raw = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let error =
        (!output.status.success()).then(|| format!("Claude /usage 종료 코드: {}", output.status));
    let attempted = build_claude_status(&raw, error.as_deref());
    let previous = read_json(status_path);
    if attempted.get("parse_status").and_then(Value::as_str) == Some("ok") {
        write_json(status_path, &attempted)?;
        append_history_if_changed(history_dir, &attempted, previous.as_ref())?;
        return Ok(attempted);
    }
    if let Some(mut previous) =
        previous.filter(|value| value.get("parse_status").and_then(Value::as_str) == Some("ok"))
    {
        if let Some(object) = previous.as_object_mut() {
            object.insert(
                "capture".into(),
                attempted.get("capture").cloned().unwrap_or(Value::Null),
            );
            object.insert(
                "last_failed_status".into(),
                json!({
                    "captured_at": attempted.get("captured_at"),
                    "error": attempted.get("error")
                }),
            );
        }
        write_json(status_path, &previous)?;
    } else {
        write_json(status_path, &attempted)?;
    }
    Err(attempted
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("Claude /usage 출력을 해석하지 못했습니다.")
        .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_windows_become_remaining_limits() {
        let status = build_codex_status(&json!({"rateLimits": {
            "primary": {"usedPercent": 27, "windowDurationMins": 300, "resetsAt": 1784334600},
            "secondary": {"usedPercent": 61, "windowDurationMins": 10080, "resetsAt": 1784766600}
        }}));
        assert_eq!(status["limits"][0]["remaining_percent"], 73);
        assert_eq!(status["limits"][1]["type"], "weekly");
        assert_eq!(status["raw_status_text"], "");
    }

    #[test]
    fn claude_usage_text_keeps_only_numbers() {
        let raw = "Current session: 42% used · resets Jul 18, 9:30pm\nCurrent week (all models): 71% used • resets Jul 20, 12am";
        let limits = parse_claude_usage(raw);
        assert_eq!(limits[0]["remaining_percent"], 58);
        assert_eq!(limits[0]["reset_text"], "resets 07/18 21:30");
        assert_eq!(limits[1]["remaining_percent"], 29);
    }

    // 사용자가 앱의 판정을 직접 검증하려면 근거가 필요하다.
    // 종료 코드는 계정 정보를 담지 않으므로 그대로 보여줄 수 있다.
    #[test]
    fn failed_auth_probe_reports_its_exit_code() {
        let mut failing = Command::new("cmd.exe");
        failing.args(["/D", "/C", "exit 3"]);
        let output = command_output_with_timeout(failing, Duration::from_secs(10))
            .expect("명령이 실행돼야 합니다");
        assert_eq!(exit_detail(output.status).as_deref(), Some("종료 코드 3"));
    }

    #[test]
    fn successful_auth_probe_reports_no_failure_detail() {
        let mut succeeding = Command::new("cmd.exe");
        succeeding.args(["/D", "/C", "exit 0"]);
        let output = command_output_with_timeout(succeeding, Duration::from_secs(10))
            .expect("명령이 실행돼야 합니다");
        assert_eq!(exit_detail(output.status), None);
    }

    #[test]
    fn missing_cli_probe_explains_why_it_could_not_check() {
        let probe = probe_auth_command(None, &["login", "status"], Duration::from_secs(1));
        assert_eq!(probe.state, AuthState::Unavailable);
        assert!(probe.detail.is_some(), "확인하지 못한 이유를 남겨야 합니다");
    }

    #[test]
    fn packaged_codex_desktop_binary_is_not_a_standalone_cli() {
        let packaged = Path::new(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_26.707.9981.0_x64__example\app\resources\codex.exe",
        );
        let standalone = Path::new(r"C:\Users\tester\AppData\Roaming\npm\codex.cmd");
        assert!(is_protected_codex_desktop_resource(packaged));
        assert!(!is_protected_codex_desktop_resource(standalone));
    }

    #[test]
    fn approved_identity_rejects_change_or_removal_without_fallback() {
        let folder = std::env::temp_dir().join(format!(
            "usage-monitor-cli-identity-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("codex.exe");
        std::fs::write(&path, b"MZ-approved-fixture").unwrap();
        let cli = inspect_trusted_cli("codex", &path).unwrap();
        let approval = json!({ "path": cli.path(), "sha256": cli.sha256() });
        drop(cli);
        assert!(resolve_approved_cli("codex", &approval).is_some());
        assert!(resolve_approved_cli("claude", &approval).is_none());
        assert!(resolve_approved_cli("codex", &json!({})).is_none());
        std::fs::write(&path, b"MZ-modified-fixture").unwrap();
        assert!(resolve_approved_cli("codex", &approval).is_none());
        std::fs::remove_file(&path).unwrap();
        assert!(resolve_approved_cli("codex", &approval).is_none());
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn absolute_native_path_is_required() {
        assert!(inspect_trusted_cli("codex", Path::new("codex.exe")).is_err());
        assert!(inspect_trusted_cli("codex", Path::new("codex.cmd")).is_err());
    }

    #[test]
    fn auth_exit_status_is_reduced_to_a_boolean_state() {
        assert_eq!(auth_state_from_success(true), AuthState::Authenticated);
        assert_eq!(auth_state_from_success(false), AuthState::Unauthenticated);
        assert_eq!(AuthState::Unavailable.as_str(), "unavailable");
        assert_eq!(AuthState::Error.as_str(), "error");
    }
}
