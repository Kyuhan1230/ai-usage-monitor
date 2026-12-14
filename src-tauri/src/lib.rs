mod analytics;
mod collector;
mod hook;
mod storage;
mod taskbar_widget;
mod tray_usage;
mod update;
mod usage;

use crate::analytics::{STATUS_FRESHNESS_MS, build_analytics};
use crate::collector::{
    AuthProbe, CliState, capture_claude, capture_codex, claude_cli_state, codex_cli_state,
    probe_claude_auth, probe_codex_auth, resolve_claude_command, resolve_codex_command,
};
#[cfg(windows)]
use crate::collector::{inspect_trusted_cli, save_cli_approval};
use crate::storage::{data_dir, read_history, read_json, write_json};
use serde_json::{Map, Value, json};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_notification::NotificationExt;

struct RuntimeState {
    refresh_guard: Mutex<()>,
    refresh: Mutex<Value>,
    window: Mutex<WindowState>,
    provider_auth: Mutex<ProviderAuthCache>,
    last_alert_signature: Mutex<String>,
    last_claude_collection_ms: Mutex<i64>,
}

#[derive(Clone, Default)]
struct ProviderAuthCache {
    codex: Option<AuthProbe>,
    claude: Option<AuthProbe>,
}

#[derive(Clone)]
struct WindowState {
    always_on_top: bool,
    opacity: f64,
}

impl Default for RuntimeState {
    fn default() -> Self {
        Self {
            refresh_guard: Mutex::new(()),
            refresh: Mutex::new(json!({"state":"idle","completedAt":Value::Null,"errors":{}})),
            window: Mutex::new(WindowState {
                always_on_top: false,
                opacity: 0.96,
            }),
            provider_auth: Mutex::new(ProviderAuthCache::default()),
            last_alert_signature: Mutex::new(stored_notification_signature()),
            last_claude_collection_ms: Mutex::new(0),
        }
    }
}

const ACTIVITY_CHECK_INTERVAL: Duration = Duration::from_secs(60);
const CODEX_REFRESH_INTERVAL: Duration = Duration::from_secs(180);
const AUTH_PROBE_TIMEOUT: Duration = Duration::from_secs(25);
const CLAUDE_REFRESH_COOLDOWN_MS: i64 = 5 * 60 * 1000;
const UPDATE_MONITOR_MAX_SLEEP: Duration = Duration::from_secs(60 * 60);
const UPDATE_MONITOR_BUSY_SLEEP: Duration = Duration::from_secs(60);
const UPDATE_MONITOR_ERROR_SLEEP: Duration = Duration::from_secs(15 * 60);
// 기존 설치본의 자동 실행 설정을 잃지 않기 위한 내부 레지스트리 값이다.
const LAUNCH_AT_LOGIN_REGISTRY_VALUE: &str = "Codex Claude Usage";
static UPDATE_MENU_ITEM: OnceLock<MenuItem<tauri::Wry>> = OnceLock::new();
static PREFERENCES_LOCK: Mutex<()> = Mutex::new(());

fn activity_monitoring_enabled() -> bool {
    read_json(&data_dir().join("monitoring.json"))
        .and_then(|value| value.get("enabled").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn monitoring_snapshot() -> Value {
    json!({
        "enabled": activity_monitoring_enabled(),
        "mode": "codex_periodic_claude_activity",
        "codexIntervalMs": CODEX_REFRESH_INTERVAL.as_millis() as u64,
        "checkIntervalMs": ACTIVITY_CHECK_INTERVAL.as_millis() as u64,
        "minimumRefreshIntervalMs": CLAUDE_REFRESH_COOLDOWN_MS,
    })
}

fn codex_refresh_due(next_check: Option<Instant>, now: Instant) -> bool {
    next_check.is_none_or(|deadline| now >= deadline)
}

fn has_new_activity(previous: Option<u64>, current: Option<u64>) -> bool {
    match (previous, current) {
        (Some(before), Some(after)) => after > before,
        (None, Some(_)) => true,
        _ => false,
    }
}

fn claude_refresh_cooldown_elapsed(last_claude_collection_ms: i64, now_ms: i64) -> bool {
    now_ms - last_claude_collection_ms >= CLAUDE_REFRESH_COOLDOWN_MS
}

fn automatic_refresh_decision(
    pending_activity: bool,
    changed: bool,
    cooldown_elapsed: bool,
) -> (bool, bool) {
    let pending_activity = pending_activity || changed;
    if pending_activity && cooldown_elapsed {
        (false, true)
    } else {
        (pending_activity, false)
    }
}

fn status_age_ms(status: Option<&Value>) -> Value {
    let captured = status
        .and_then(|value| value.get("captured_at"))
        .and_then(Value::as_str)
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok());
    captured
        .map(|value| (chrono::Utc::now().timestamp_millis() - value.timestamp_millis()).max(0))
        .map(Value::from)
        .unwrap_or(Value::Null)
}

fn limits_by_type(status: Option<&Value>) -> Value {
    let mut result = Map::new();
    if let Some(limits) = status
        .and_then(|value| value.get("limits"))
        .and_then(Value::as_array)
    {
        for limit in limits {
            if let Some(kind) = limit.get("type").and_then(Value::as_str) {
                result.insert(kind.to_string(), limit.clone());
            }
        }
    }
    Value::Object(result)
}

#[cfg(windows)]
fn launch_at_login() -> bool {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
        .ok()
        .and_then(|key| {
            key.get_value::<String, _>(LAUNCH_AT_LOGIN_REGISTRY_VALUE)
                .ok()
        })
        .is_some()
}

#[cfg(not(windows))]
fn launch_at_login() -> bool {
    false
}

#[cfg(windows)]
fn update_launch_at_login(enabled: bool) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = current_user
        .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
        .map_err(|error| error.to_string())?;
    if enabled {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        key.set_value(
            LAUNCH_AT_LOGIN_REGISTRY_VALUE,
            &format!("\"{}\" --background", executable.display()),
        )
        .map_err(|error| error.to_string())
    } else {
        match key.delete_value(LAUNCH_AT_LOGIN_REGISTRY_VALUE) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(not(windows))]
fn update_launch_at_login(_enabled: bool) -> Result<(), String> {
    Ok(())
}

/// 이 앱에서만 공급자를 숨긴다. CLI 인증은 건드리지 않으므로 다른 작업에 영향이 없다.
fn hidden_providers() -> Vec<String> {
    read_json(&data_dir().join("preferences.json"))
        .and_then(|value| {
            value
                .get("hiddenProviders")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .filter(|name| *name == "codex" || *name == "claude")
                        .map(str::to_string)
                        .collect()
                })
        })
        .unwrap_or_default()
}

fn is_hidden(provider: &str) -> bool {
    hidden_providers().iter().any(|name| name == provider)
}

fn update_hidden_provider(provider: &str, hidden: bool) -> Result<Vec<String>, String> {
    if provider != "codex" && provider != "claude" {
        return Err(format!("알 수 없는 공급자입니다: {provider}"));
    }
    let _guard = PREFERENCES_LOCK.lock().map_err(|error| error.to_string())?;
    let path = data_dir().join("preferences.json");
    let mut preferences = read_json(&path).unwrap_or_else(|| json!({}));
    let mut list = hidden_providers();
    list.retain(|name| name != provider);
    if hidden {
        list.push(provider.to_string());
    }
    if !preferences.is_object() {
        preferences = json!({});
    }
    preferences["hiddenProviders"] = json!(list);
    write_json(&path, &preferences)?;
    Ok(list)
}

fn taskbar_preferred_provider() -> &'static str {
    let preferences = read_json(&data_dir().join("preferences.json"));
    if preferences
        .as_ref()
        .and_then(|value| value.get("taskbarProvider"))
        .and_then(Value::as_str)
        == Some("claude")
    {
        "claude"
    } else {
        "codex"
    }
}

fn snapshot_value(app: &AppHandle) -> Value {
    let state = app.state::<RuntimeState>();
    let directory = data_dir();
    let codex = read_json(&directory.join("status.json"));
    let claude = read_json(&directory.join("claude-status.json"));
    let analytics = read_json(&directory.join("analytics.json"));
    let window = state.window.lock().expect("window state lock").clone();
    let refresh = state.refresh.lock().expect("refresh state lock").clone();
    let provider_auth = state
        .provider_auth
        .lock()
        .expect("provider auth state lock")
        .clone();
    json!({
        "capturedAt": chrono::Utc::now().to_rfc3339(),
        "details": {"running": app.get_webview_window("details").is_some(), "mode": "embedded"},
        "capture": {"mode":"on_demand", "codexFreshnessMs":STATUS_FRESHNESS_MS, "claudeFreshnessMs":STATUS_FRESHNESS_MS},
        "monitoring": monitoring_snapshot(),
        "refresh": refresh,
        "analytics": analytics,
        "codex": {
            "connected": codex.as_ref().and_then(|value| value.get("parse_status")).and_then(Value::as_str) == Some("ok"),
            "ageMs": status_age_ms(codex.as_ref()),
            "status": codex,
            "limits": limits_by_type(codex.as_ref())
        },
        "claude": {
            "connected": claude.as_ref().and_then(|value| value.get("parse_status")).and_then(Value::as_str) == Some("ok"),
            "hookInstalled": hook::hook_installed(),
            "ageMs": status_age_ms(claude.as_ref()),
            "status": claude,
            "limits": limits_by_type(claude.as_ref())
        },
        "providers": {
            "codex": {"authState": cached_auth_state(&provider_auth.codex), "hidden": is_hidden("codex")},
            "claude": {"authState": cached_auth_state(&provider_auth.claude), "hidden": is_hidden("claude")}
        },
        "hiddenProviders": hidden_providers(),
        "taskbarProvider": taskbar_preferred_provider(),
        "window": {"alwaysOnTop":window.always_on_top,"opacity":window.opacity},
        "launchAtLogin": launch_at_login()
    })
}

fn setup_snapshot_value(app: &AppHandle) -> Value {
    let codex_state = codex_cli_state();
    let claude_state = claude_cli_state();
    let (codex_auth, claude_auth) = std::thread::scope(|scope| {
        // 8초는 백신·EDR이 CLI 첫 실행을 검사하는 환경에서 부족해 오탐을 만든다.
        // 확인이 늦는 것보다 확인하지 못했다고 잘못 단정하는 쪽이 해롭다.
        let codex = scope.spawn(|| probe_codex_auth(AUTH_PROBE_TIMEOUT));
        let claude = scope.spawn(|| probe_claude_auth(AUTH_PROBE_TIMEOUT));
        (
            codex.join().unwrap_or_else(|_| AuthProbe {
                state: crate::collector::AuthState::Error,
                error: Some("Codex 인증 확인 작업이 중단됐습니다.".into()),
                detail: Some("확인 작업이 중단됐습니다.".into()),
            }),
            claude.join().unwrap_or_else(|_| AuthProbe {
                state: crate::collector::AuthState::Error,
                error: Some("Claude 인증 확인 작업이 중단됐습니다.".into()),
                detail: Some("확인 작업이 중단됐습니다.".into()),
            }),
        )
    });
    {
        let state = app.state::<RuntimeState>();
        let mut cached = state
            .provider_auth
            .lock()
            .expect("provider auth state lock");
        cached.codex = Some(codex_auth.clone());
        cached.claude = Some(claude_auth.clone());
    }
    let mut snapshot = snapshot_value(app);
    snapshot.as_object_mut().expect("snapshot object").insert("setup".into(), json!({
        "codexCommand": codex_state == CliState::Ready,
        "codexCommandState": codex_state.as_str(),
        "codexAuth": auth_probe_value(&codex_auth),
        "claudeCommand": claude_state == CliState::Ready,
        "claudeCommandState": claude_state.as_str(),
        "claudeAuth": auth_probe_value(&claude_auth),
        "onboardingComplete": onboarding_complete(),
        "hiddenProviders": hidden_providers(),
        "hookCommand": format!("\"{}\" --claude-status-hook", std::env::current_exe().map(|path| path.display().to_string()).unwrap_or_default())
    }));
    snapshot
}

fn auth_probe_value(probe: &AuthProbe) -> Value {
    json!({
        "state": probe.state.as_str(),
        "error": probe.error,
        "detail": probe.detail,
    })
}

fn cached_auth_state(probe: &Option<AuthProbe>) -> &'static str {
    probe
        .as_ref()
        .map(|value| value.state.as_str())
        .unwrap_or("unknown")
}

fn onboarding_complete() -> bool {
    read_json(&data_dir().join("onboarding.json"))
        .and_then(|value| value.get("completed").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn notification_state_path() -> std::path::PathBuf {
    data_dir().join("notification-state.json")
}

fn stored_notification_signature() -> String {
    read_json(&notification_state_path())
        .and_then(|value| {
            value
                .get("signature")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default()
}

fn persist_notification_signature(signature: &str) {
    let _ = write_json(
        &notification_state_path(),
        &json!({
            "schemaVersion": 1,
            "signature": signature,
            "updatedAt": chrono::Utc::now().to_rfc3339(),
        }),
    );
}

fn notification_payload(report: &Value) -> Option<(String, String)> {
    let alerts = report
        .get("alerts")
        .and_then(Value::as_array)
        .map(|alerts| {
            alerts
                .iter()
                .filter(|alert| {
                    alert.get("reason").and_then(Value::as_str) != Some("forecast_before_reset")
                        || alert.get("confidence").and_then(Value::as_str) != Some("low")
                })
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let anomalies = ["codex", "claude"]
        .iter()
        .filter(|provider| {
            report
                .get("anomalies")
                .and_then(|value| value.get(**provider))
                .and_then(|value| value.get("detected"))
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .map(|provider| {
            json!({
                "provider": provider,
                "date": report["anomalies"][*provider]["date"],
                "multiplier": report["anomalies"][*provider]["multiplier"]
            })
        })
        .collect::<Vec<_>>();
    if alerts.is_empty() && anomalies.is_empty() {
        return None;
    }
    let alert_episodes = alerts
        .iter()
        .map(|alert| {
            json!({
                "provider": alert.get("provider"),
                "limitType": alert.get("limitType"),
                "severity": alert.get("severity"),
                "reason": alert.get("reason"),
                "resetAt": alert.get("resetAt"),
            })
        })
        .collect::<Vec<_>>();
    let anomaly_episodes = anomalies
        .iter()
        .map(|anomaly| {
            json!({
                "provider": anomaly.get("provider"),
                "date": anomaly.get("date"),
            })
        })
        .collect::<Vec<_>>();
    let signature = serde_json::to_string(&json!({
        "alerts": alert_episodes,
        "anomalies": anomaly_episodes,
    }))
    .unwrap_or_default();
    let mut messages = alerts
        .iter()
        .map(|alert| {
            let provider = if alert.get("provider").and_then(Value::as_str) == Some("codex") {
                "Codex"
            } else {
                "Claude"
            };
            let limit = match alert.get("limitType").and_then(Value::as_str) {
                Some("five_hour") => "5시간",
                Some("weekly") | Some("seven_day") => "주간",
                Some("monthly") => "월간",
                _ => "한도",
            };
            let reason = match alert.get("reason").and_then(Value::as_str) {
                Some("forecast_before_reset") => "리셋 전 고갈 예상",
                Some("limit_exhausted") => "한도 소진",
                Some("threshold_critical") => "위험 임계치",
                _ => "주의 임계치",
            };
            format!(
                "{provider} {limit}: {:.0}% 남음 · {reason}",
                alert
                    .get("remainingPercent")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
            )
        })
        .collect::<Vec<_>>();
    messages.extend(anomalies.iter().map(|anomaly| {
        let provider = if anomaly.get("provider").and_then(Value::as_str) == Some("codex") {
            "Codex"
        } else {
            "Claude"
        };
        let multiplier = anomaly
            .get("multiplier")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        format!("{provider} 오늘 토큰 {multiplier:.1}배 급증")
    }));
    messages.truncate(3);
    Some((signature, messages.join(" · ")))
}

fn update_notification_signature(previous: &mut String, next: Option<&str>) -> bool {
    let next = next.unwrap_or_default();
    if previous == next {
        return false;
    }
    next.clone_into(previous);
    true
}

fn notify_alerts(app: &AppHandle, report: &Value) {
    let payload = notification_payload(report);
    let state = app.state::<RuntimeState>();
    let mut previous = state.last_alert_signature.lock().expect("alert state lock");
    if !update_notification_signature(
        &mut previous,
        payload.as_ref().map(|(signature, _)| signature.as_str()),
    ) {
        return;
    }
    persist_notification_signature(&previous);
    let Some((_, body)) = payload else {
        return;
    };
    drop(previous);
    let _ = app
        .notification()
        .builder()
        .title("AI 사용량 확인 필요")
        .body(body)
        .show();
}

fn refresh_all(app: &AppHandle) -> Value {
    refresh_providers(app, true, true, false)
}

fn refresh_providers(app: &AppHandle, codex: bool, claude: bool, automatic: bool) -> Value {
    let state = app.state::<RuntimeState>();
    let _guard = state.refresh_guard.lock().expect("refresh lock");
    if automatic && !activity_monitoring_enabled() {
        return snapshot_value(app);
    }
    *state.refresh.lock().expect("refresh state lock") =
        json!({"state":"running","completedAt":Value::Null,"errors":{}});
    let directory = data_dir();
    let history_dir = directory.join("history");
    let codex_status = directory.join("status.json");
    let claude_status = directory.join("claude-status.json");
    // 이 앱에서 숨긴 공급자는 CLI를 아예 실행하지 않는다.
    let codex = codex && !is_hidden("codex");
    let claude = claude && !is_hidden("claude");
    let codex_ready = codex && codex_cli_state() == CliState::Ready;
    let claude_ready = claude && claude_cli_state() == CliState::Ready;
    let (codex_result, claude_result) = std::thread::scope(|scope| {
        let codex = codex_ready.then(|| {
            scope.spawn(|| capture_codex(&codex_status, &history_dir, Duration::from_secs(20)))
        });
        let claude = claude_ready.then(|| {
            scope.spawn(|| capture_claude(&claude_status, &history_dir, Duration::from_secs(60)))
        });
        (
            codex.map(|thread| {
                thread
                    .join()
                    .unwrap_or_else(|_| Err("Codex 수집 작업이 중단됐습니다.".into()))
            }),
            claude.map(|thread| {
                thread
                    .join()
                    .unwrap_or_else(|_| Err("Claude 수집 작업이 중단됐습니다.".into()))
            }),
        )
    });
    let mut errors = Map::new();
    if let Some(Err(error)) = codex_result {
        errors.insert("codex".into(), Value::String(error));
    }
    if let Some(Err(error)) = claude_result {
        errors.insert("claude".into(), Value::String(error));
    }
    if !codex_ready && !claude_ready {
        let message = if is_hidden("codex") && is_hidden("claude") {
            "표시할 도구를 모두 숨겼습니다. Setup에서 하나 이상 다시 표시하세요."
        } else {
            "사용량을 확인할 Codex 또는 Claude CLI가 필요합니다."
        };
        errors.insert("providers".into(), Value::String(message.into()));
    }
    let rows = usage::scan_token_usage();
    let history = read_history(&history_dir, 30);
    let report = build_analytics(&history, &rows, chrono::Utc::now().timestamp_millis());
    let _ = write_json(&directory.join("analytics.json"), &report);
    notify_alerts(app, &report);
    *state.refresh.lock().expect("refresh state lock") = json!({
        "state": if errors.is_empty() { "completed" } else { "partial" },
        "completedAt": chrono::Utc::now().to_rfc3339(),
        "errors": errors
    });
    if claude {
        *state
            .last_claude_collection_ms
            .lock()
            .expect("collection state lock") = chrono::Utc::now().timestamp_millis();
    }
    update_usage_tray(app);
    snapshot_value(app)
}

fn start_activity_monitor(app: AppHandle) {
    thread::spawn(move || {
        let mut last_activity = usage::latest_claude_session_activity_ms();
        let mut pending_activity = false;
        let mut next_codex_check = None;
        let mut next_claude_scan = Instant::now() + ACTIVITY_CHECK_INTERVAL;
        loop {
            let wake = next_codex_check.map_or(next_claude_scan, |deadline: Instant| {
                deadline.min(next_claude_scan)
            });
            thread::sleep(wake.saturating_duration_since(Instant::now()));
            let now = Instant::now();
            let scan_due = now >= next_claude_scan;
            if scan_due {
                next_claude_scan = now + ACTIVITY_CHECK_INTERVAL;
            }
            if !activity_monitoring_enabled() {
                pending_activity = false;
                next_codex_check = None;
                continue;
            }

            // Schedule from the start of the attempt, including failed attempts.
            // An idle session, wall-clock changes or an unchanged percentage cannot block it.
            let codex_due = codex_refresh_due(next_codex_check, now);
            if codex_due {
                next_codex_check = Some(now + CODEX_REFRESH_INTERVAL);
            }
            let codex = codex_due && !is_hidden("codex") && codex_cli_state() == CliState::Ready;

            let mut claude = false;
            if scan_due && !is_hidden("claude") {
                let current_activity = usage::latest_claude_session_activity_ms();
                let changed = has_new_activity(last_activity, current_activity);
                last_activity = current_activity.or(last_activity);
                let last_collection = *app
                    .state::<RuntimeState>()
                    .last_claude_collection_ms
                    .lock()
                    .expect("collection state lock");
                (pending_activity, claude) = automatic_refresh_decision(
                    pending_activity,
                    changed,
                    claude_refresh_cooldown_elapsed(
                        last_collection,
                        chrono::Utc::now().timestamp_millis(),
                    ),
                );
            }
            if codex || claude {
                refresh_providers(&app, codex, claude, true);
            }
        }
    });
}

#[tauri::command]
fn snapshot(app: AppHandle) -> Value {
    snapshot_value(&app)
}

#[tauri::command]
async fn refresh_snapshot(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || refresh_all(&app))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn setup_snapshot(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || setup_snapshot_value(&app))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn refresh_setup_snapshot(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        refresh_all(&app);
        setup_snapshot_value(&app)
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
fn complete_onboarding(skipped: bool) -> Result<Value, String> {
    let value = json!({
        "schemaVersion": 1,
        "completed": true,
        "skipped": skipped,
        "completedAt": chrono::Utc::now().to_rfc3339(),
    });
    write_json(&data_dir().join("onboarding.json"), &value)?;
    Ok(value)
}

#[tauri::command]
fn set_activity_monitoring(enabled: bool) -> Result<Value, String> {
    let value = json!({
        "schemaVersion": 1,
        "enabled": enabled,
        "mode": "codex_periodic_claude_activity",
        "updatedAt": chrono::Utc::now().to_rfc3339(),
    });
    write_json(&data_dir().join("monitoring.json"), &value)?;
    Ok(monitoring_snapshot())
}

#[tauri::command]
fn set_always_on_top(app: AppHandle, enabled: bool) -> Result<Value, String> {
    let window = app
        .get_webview_window("compact")
        .ok_or_else(|| "compact window missing".to_string())?;
    window
        .set_always_on_top(enabled)
        .map_err(|error| error.to_string())?;
    app.state::<RuntimeState>()
        .window
        .lock()
        .expect("window state lock")
        .always_on_top = enabled;
    Ok(snapshot_value(&app))
}

#[cfg(windows)]
fn apply_window_opacity(window: &WebviewWindow, opacity: f64) -> Result<(), String> {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongW, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongW,
        WS_EX_LAYERED,
    };

    let hwnd = window.hwnd().map_err(|error| error.to_string())?;
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if style & WS_EX_LAYERED.0 as i32 == 0 {
            SetWindowLongW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as i32);
        }
        SetLayeredWindowAttributes(
            hwnd,
            COLORREF(0),
            (opacity * 255.0).round() as u8,
            LWA_ALPHA,
        )
        .map_err(|error| error.to_string())
    }
}

#[cfg(not(windows))]
fn apply_window_opacity(_window: &WebviewWindow, _opacity: f64) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
fn set_opacity(app: AppHandle, value: f64) -> Result<Value, String> {
    let opacity = value.clamp(0.55, 1.0);
    let window = app
        .get_webview_window("compact")
        .ok_or_else(|| "compact window missing".to_string())?;
    apply_window_opacity(&window, opacity)?;
    app.state::<RuntimeState>()
        .window
        .lock()
        .expect("window state lock")
        .opacity = opacity;
    Ok(snapshot_value(&app))
}

#[tauri::command]
fn minimize_window(window: WebviewWindow) -> Result<(), String> {
    window.minimize().map_err(|error| error.to_string())
}

#[tauri::command]
fn close_window(window: WebviewWindow) -> Result<(), String> {
    window.destroy().map_err(|error| error.to_string())
}

fn sync_update_tray_text(app: &AppHandle) {
    if let Some(item) = UPDATE_MENU_ITEM.get() {
        let _ = item.set_text(update::tray_menu_text(app));
    }
}

async fn check_and_present_update(
    app: AppHandle,
    manual: bool,
) -> Result<update::UpdateCheckResult, String> {
    let result = match update::check_for_update(app.clone(), manual).await {
        Ok(result) => result,
        Err(error) => {
            sync_update_tray_text(&app);
            return Err(error);
        }
    };
    sync_update_tray_text(&app);
    if result.should_notify {
        let version = result
            .available
            .as_ref()
            .map(|available| update::display_version(&available.version))
            .unwrap_or("새 버전");
        let _ = app
            .notification()
            .builder()
            .title("새 버전이 있습니다")
            .body(format!(
                "v{version} 업데이트를 사용할 수 있습니다. 트레이 메뉴에서 확인하세요."
            ))
            .show();
    }
    if result.should_open_window {
        result
            .available
            .as_ref()
            .ok_or_else(|| "업데이트 창에 표시할 버전 정보가 없습니다.".to_string())?;
        let window_app = app.clone();
        tauri::async_runtime::spawn_blocking(move || show_window_by_label(&window_app, "update"))
            .await
            .map_err(|error| error.to_string())??;
    }
    Ok(result)
}

#[tauri::command]
async fn check_for_update(
    app: AppHandle,
    manual: bool,
) -> Result<update::UpdateCheckResult, String> {
    check_and_present_update(app, manual).await
}

#[tauri::command]
fn get_update_state(app: AppHandle) -> update::UpdateViewState {
    update::view_state(&app)
}

#[tauri::command]
fn postpone_update(app: AppHandle, version: String) -> Result<update::UpdateViewState, String> {
    update::postpone_update(&app, &version)
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    expected_version: String,
    on_progress: Channel<update::UpdateProgress>,
) -> Result<update::UpdateInstallResult, String> {
    update::install_update(app, expected_version, on_progress).await
}

fn start_update_monitor(app: AppHandle) {
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(update::AUTO_CHECK_DELAY_SECONDS));
        loop {
            let wait = update::automatic_check_wait(&app);
            if !wait.is_zero() {
                thread::sleep(wait.min(UPDATE_MONITOR_MAX_SLEEP));
                continue;
            }

            match tauri::async_runtime::block_on(check_and_present_update(app.clone(), false)) {
                Ok(result) if result.status == "busy" => thread::sleep(UPDATE_MONITOR_BUSY_SLEEP),
                Err(_) => {
                    // State persistence can fail independently of the network check. Always
                    // keep a local delay so an unwritable state file cannot create a tight loop.
                    thread::sleep(UPDATE_MONITOR_ERROR_SLEEP);
                }
                Ok(_) => {}
            }
        }
    });
}

fn start_tray_update_check(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        match check_and_present_update(app.clone(), true).await {
            Ok(result) if result.status == "up_to_date" => {
                let _ = app
                    .notification()
                    .builder()
                    .title("업데이트 확인")
                    .body("현재 최신 버전을 사용하고 있습니다.")
                    .show();
            }
            Ok(result) if result.status == "busy" => {
                let _ = app
                    .notification()
                    .builder()
                    .title("업데이트 확인 중")
                    .body("이미 진행 중인 확인이 끝날 때까지 잠시 기다려 주세요.")
                    .show();
            }
            Ok(_) => {}
            Err(error) => {
                let _ = app
                    .notification()
                    .builder()
                    .title("업데이트 확인 실패")
                    .body(format!("네트워크를 확인한 뒤 다시 시도하세요. {error}"))
                    .show();
            }
        }
    });
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct WindowMetrics {
    width: f64,
    height: f64,
    min_width: f64,
    min_height: f64,
}

fn fitted_window_metrics(
    preferred: (f64, f64),
    minimum: (f64, f64),
    work_area: (f64, f64),
) -> WindowMetrics {
    fn fit_dimension(preferred: f64, minimum: f64, available: f64, margin: f64) -> (f64, f64) {
        let maximum = (available - margin).max(1.0);
        let fitted_minimum = minimum.min(maximum);
        (preferred.min(maximum).max(fitted_minimum), fitted_minimum)
    }

    let (width, min_width) = fit_dimension(preferred.0, minimum.0, work_area.0, 48.0);
    let (height, min_height) = fit_dimension(preferred.1, minimum.1, work_area.1, 64.0);
    WindowMetrics {
        width,
        height,
        min_width,
        min_height,
    }
}

fn primary_work_area(app: &AppHandle) -> (f64, f64) {
    app.primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| {
            let scale = monitor.scale_factor();
            let scale = if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            };
            let size = &monitor.work_area().size;
            (
                f64::from(size.width) / scale,
                f64::from(size.height) / scale,
            )
        })
        .unwrap_or((1920.0, 1080.0))
}

fn create_secondary_window(app: &AppHandle, label: &str) -> Result<WebviewWindow, String> {
    let (url, title, width, height, min_width, min_height, decorations) = match label {
        "compact" => (
            "compact.html",
            "Codex Claude Usage",
            560.0,
            320.0,
            340.0,
            320.0,
            false,
        ),
        "insights" => (
            "insights.html",
            "Usage Insights",
            820.0,
            1000.0,
            360.0,
            480.0,
            true,
        ),
        "details" => (
            "details.html",
            "Local Token Details",
            1180.0,
            760.0,
            360.0,
            440.0,
            true,
        ),
        "setup" => ("setup.html", "Setup", 680.0, 820.0, 360.0, 480.0, true),
        "update" => (
            "update.html",
            "새 버전이 있습니다",
            520.0,
            440.0,
            340.0,
            360.0,
            true,
        ),
        _ => return Err("unknown window label".to_string()),
    };
    let metrics = fitted_window_metrics(
        (width, height),
        (min_width, min_height),
        primary_work_area(app),
    );
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(url.into()))
        .title(title)
        .inner_size(metrics.width, metrics.height)
        .min_inner_size(metrics.min_width, metrics.min_height)
        .resizable(true)
        .maximizable(decorations)
        .decorations(decorations)
        .center()
        .build()
        .map_err(|error| error.to_string())
}

fn show_window_by_label(app: &AppHandle, label: &str) -> Result<(), String> {
    let window = match app.get_webview_window(label) {
        Some(window) => window,
        None => create_secondary_window(app, label)?,
    };
    window.show().map_err(|error| error.to_string())?;
    window.unminimize().map_err(|error| error.to_string())?;
    window.set_focus().map_err(|error| error.to_string())
}

fn show_window_on_worker(app: AppHandle, label: String) {
    // Windows WebView2 can deadlock when a WebviewWindow is built directly
    // inside a synchronous Tauri command or tray event handler.
    let _ = std::thread::spawn(move || {
        let _ = show_window_by_label(&app, &label);
    });
}

#[tauri::command]
async fn show_window(app: AppHandle, label: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || show_window_by_label(&app, &label))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
fn install_claude_hook(force: bool) -> Result<Value, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    hook::install_hook(&executable, force)
}

#[tauri::command]
fn open_login_terminal(provider: String) -> Result<Value, String> {
    let (executable, arguments) = match provider.as_str() {
        "codex" => (resolve_codex_command(), &["login"][..]),
        "claude" => (resolve_claude_command(), &["auth", "login"][..]),
        _ => return Err("지원하지 않는 로그인 제공자입니다.".into()),
    };
    let executable =
        executable.ok_or("승인한 실행 파일을 확인할 수 없습니다. 설정에서 다시 지정해 주세요.")?;
    let mut command = Command::new(executable.path());
    command.args(arguments);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0000_0010); // CREATE_NEW_CONSOLE
    }
    command
        .spawn()
        .map(|_| json!({ "status": "opened" }))
        .map_err(|error| error.to_string())
}

#[cfg(windows)]
fn confirm_cli_approval(provider: &str, path: &std::path::Path) -> Result<(), String> {
    use windows::{
        Win32::UI::WindowsAndMessaging::{
            IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO, MessageBoxW,
        },
        core::{PCWSTR, w},
    };
    let cli = inspect_trusted_cli(provider, path)?;
    let message = format!(
        "사용량 확인과 로그인에 이 프로그램을 실행합니다.\n공식 경로에서 설치한 파일인지 먼저 확인해 주세요.\n\n{}\n\nSHA-256: {}\n\n이 파일만 승인할까요?",
        cli.path().display(),
        cli.sha256()
    );
    let message: Vec<_> = message.encode_utf16().chain([0]).collect();
    let accepted = unsafe {
        MessageBoxW(
            None,
            PCWSTR(message.as_ptr()),
            w!("사용량 모니터 · 실행 파일 확인"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    if accepted != IDYES {
        return Err("실행 파일 승인을 취소했습니다.".into());
    }
    save_cli_approval(provider, &cli)
}

#[cfg(not(windows))]
fn confirm_cli_approval(_provider: &str, _path: &std::path::Path) -> Result<(), String> {
    Err("실행 파일 승인은 Windows에서만 지원합니다.".into())
}

#[tauri::command]
async fn approve_trusted_cli(
    window: WebviewWindow,
    provider: String,
    path: String,
) -> Result<(), String> {
    if window.label() != "setup" {
        return Err("설정 화면에서만 실행 파일을 승인할 수 있습니다.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        confirm_cli_approval(&provider, std::path::Path::new(path.trim()))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn open_official_guide(provider: String) -> Result<(), String> {
    let url = match provider.as_str() {
        "codex" => "https://learn.chatgpt.com/docs/codex/cli",
        "claude" => "https://code.claude.com/docs/en/setup",
        _ => return Err("지원하지 않는 설치 안내 제공자입니다.".to_string()),
    };
    open_https_guide(url)
}

#[cfg(windows)]
fn open_https_guide(url: &str) -> Result<(), String> {
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    use windows::core::{PCWSTR, w};

    let url = url
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    // The caller supplies a fixed HTTPS URL; there is no executable name lookup.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(url.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err("Could not open the official guide.".into())
    }
}

#[cfg(not(windows))]
fn open_https_guide(_url: &str) -> Result<(), String> {
    Err("Opening the official guide is supported only on Windows.".into())
}

#[tauri::command]
fn set_launch_at_login(enabled: bool) -> Result<bool, String> {
    update_launch_at_login(enabled)?;
    Ok(launch_at_login())
}

/// 이 앱의 표시에서만 공급자를 빼거나 되돌린다. CLI 로그아웃은 하지 않는다.
#[tauri::command]
fn set_provider_hidden(
    app: AppHandle,
    provider: String,
    hidden: bool,
) -> Result<Vec<String>, String> {
    let result = update_hidden_provider(&provider, hidden)?;
    update_usage_tray(&app);
    let _ = app.emit("usage-preferences-changed", ());
    Ok(result)
}

#[tauri::command]
fn set_taskbar_provider(app: AppHandle, provider: String) -> Result<String, String> {
    if provider != "codex" && provider != "claude" {
        return Err(format!("알 수 없는 공급자입니다: {provider}"));
    }
    let _guard = PREFERENCES_LOCK.lock().map_err(|error| error.to_string())?;
    let path = data_dir().join("preferences.json");
    let mut preferences = read_json(&path).unwrap_or_else(|| json!({}));
    if !preferences.is_object() {
        preferences = json!({});
    }
    preferences["taskbarProvider"] = json!(provider);
    write_json(&path, &preferences)?;
    let _ = app.emit("usage-preferences-changed", ());
    Ok(provider)
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

fn update_usage_tray(app: &AppHandle) {
    let Some(tray) = app.tray_by_id("usage") else {
        return;
    };
    let directory = data_dir();
    let codex = read_json(&directory.join("status.json"));
    let claude = read_json(&directory.join("claude-status.json"));
    let usage = tray_usage::select_usage(codex.as_ref(), claude.as_ref(), &hidden_providers());
    if let Some(percent) = usage.percent {
        let mut pixels = tray_usage::render_percent(percent);
        if usage.stale {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                if *pixel == [255, 255, 255, 255] {
                    pixel[..3].copy_from_slice(&[170, 170, 170]);
                }
            }
        }
        let _ = tray.set_icon(Some(tauri::image::Image::new_owned(pixels, 32, 32)));
    } else if let Some(icon) = app.default_window_icon() {
        let _ = tray.set_icon(Some(icon.clone()));
    }
    let tooltip: String = usage.tooltip.chars().take(120).collect();
    let _ = tray.set_tooltip(Some(tooltip));
}

#[tauri::command]
fn taskbar_usage() -> Value {
    let directory = data_dir();
    let codex = read_json(&directory.join("status.json"));
    let claude = read_json(&directory.join("claude-status.json"));
    let usages = tray_usage::select_taskbar_usage(
        codex.as_ref(),
        claude.as_ref(),
        &hidden_providers(),
        taskbar_preferred_provider(),
    )
    .into_iter()
    .map(|(provider, usage)| {
        json!({
            "provider": provider,
            "percent": usage.percent,
            "stale": usage.stale,
            "tooltip": usage.tooltip
        })
    })
    .collect::<Vec<_>>();
    #[cfg(windows)]
    let light = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .ok()
        .and_then(|key| key.get_value::<u32, _>("SystemUsesLightTheme").ok())
        .unwrap_or(1)
        != 0;
    #[cfg(not(windows))]
    let light = true;
    json!({"providers": usages, "light": light})
}

fn start_usage_tray_monitor(app: AppHandle) {
    thread::spawn(move || {
        loop {
            update_usage_tray(&app);
            thread::sleep(Duration::from_secs(30));
        }
    });
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let compact = MenuItem::with_id(app, "compact", "사용량 요약", true, None::<&str>)?;
    let insights = MenuItem::with_id(app, "insights", "사용량 인사이트", true, None::<&str>)?;
    let details = MenuItem::with_id(app, "details", "토큰 상세", true, None::<&str>)?;
    let setup = MenuItem::with_id(app, "setup", "설정", true, None::<&str>)?;
    let check_update = MenuItem::with_id(
        app,
        "check_update",
        update::tray_menu_text(app.handle()),
        true,
        None::<&str>,
    )?;
    let _ = UPDATE_MENU_ITEM.set(check_update.clone());
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "종료", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &compact,
            &insights,
            &details,
            &setup,
            &check_update,
            &separator,
            &quit,
        ],
    )?;
    let mut builder = TrayIconBuilder::with_id("usage")
        .tooltip("Codex, Claude Usage")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "quit" => app.exit(0),
            "check_update" => start_tray_update_check(app.clone()),
            label => {
                show_window_on_worker(app.clone(), label.to_string());
            }
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show_window_on_worker(tray.app_handle().clone(), "compact".to_string());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

pub fn run() {
    if std::env::args().any(|argument| argument == "--claude-status-hook") {
        if let Err(error) = hook::run_cli_hook() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let label = if onboarding_complete() {
                "compact"
            } else {
                "setup"
            };
            show_window_on_worker(app.clone(), label.to_string());
        }))
        .manage(RuntimeState::default())
        .manage(update::UpdateRuntime::default())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            build_tray(app)?;
            start_usage_tray_monitor(app.handle().clone());
            taskbar_widget::start(app.handle().clone());
            start_activity_monitor(app.handle().clone());
            start_update_monitor(app.handle().clone());
            if !std::env::args().any(|argument| argument == "--background") {
                let first_window = if onboarding_complete() {
                    "compact"
                } else {
                    "setup"
                };
                show_window_by_label(app.handle(), first_window).map_err(std::io::Error::other)?;
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if window.label() == "update" {
                    if update::installation_in_progress(window.app_handle()) {
                        return;
                    }
                    update::postpone_pending_on_close(window.app_handle());
                }
                let _ = window.destroy();
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            taskbar_usage,
            refresh_snapshot,
            setup_snapshot,
            refresh_setup_snapshot,
            complete_onboarding,
            set_activity_monitoring,
            set_always_on_top,
            set_opacity,
            minimize_window,
            close_window,
            show_window,
            check_for_update,
            get_update_state,
            postpone_update,
            install_update,
            install_claude_hook,
            open_login_terminal,
            approve_trusted_cli,
            open_official_guide,
            set_launch_at_login,
            set_provider_hidden,
            set_taskbar_provider,
            quit_app
        ])
        .build(tauri::generate_context!())
        .expect("error while building Codex Claude Usage")
        .run(|_app, event| {
            if let tauri::RunEvent::ExitRequested { code, api, .. } = event
                && code.is_none()
            {
                api.prevent_exit();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_windows_fit_inside_the_logical_work_area() {
        assert_eq!(
            fitted_window_metrics((820.0, 1000.0), (360.0, 480.0), (1366.0, 728.0)),
            WindowMetrics {
                width: 820.0,
                height: 664.0,
                min_width: 360.0,
                min_height: 480.0,
            }
        );
        assert_eq!(
            fitted_window_metrics((520.0, 440.0), (340.0, 360.0), (320.0, 240.0)),
            WindowMetrics {
                width: 272.0,
                height: 176.0,
                min_width: 272.0,
                min_height: 176.0,
            }
        );
    }

    #[test]
    fn codex_periodic_refresh_does_not_require_session_activity() {
        let now = Instant::now();
        assert!(codex_refresh_due(None, now));
        assert_eq!(CODEX_REFRESH_INTERVAL, Duration::from_secs(180));
        let next = now + CODEX_REFRESH_INTERVAL;
        assert!(!codex_refresh_due(
            Some(next),
            now + Duration::from_secs(179)
        ));
        assert!(codex_refresh_due(Some(next), next));
        assert!(codex_refresh_due(Some(next), next + Duration::from_secs(1)));
    }

    #[test]
    fn activity_monitor_requires_a_new_or_changed_session_file() {
        assert!(!has_new_activity(None, None));
        assert!(has_new_activity(None, Some(10)));
        assert!(!has_new_activity(Some(10), Some(10)));
        assert!(has_new_activity(Some(10), Some(11)));
    }

    #[test]
    fn automatic_collection_respects_the_cooldown() {
        assert!(!claude_refresh_cooldown_elapsed(
            1_000,
            1_000 + CLAUDE_REFRESH_COOLDOWN_MS - 1
        ));
        assert!(claude_refresh_cooldown_elapsed(
            1_000,
            1_000 + CLAUDE_REFRESH_COOLDOWN_MS
        ));
        assert_eq!(
            automatic_refresh_decision(false, true, false),
            (true, false)
        );
        assert_eq!(automatic_refresh_decision(true, false, true), (false, true));
    }

    #[test]
    fn notification_payload_includes_limit_reason_and_token_spike() {
        let report = json!({
            "alerts": [
                {
                    "provider": "codex",
                    "limitType": "five_hour",
                    "remainingPercent": 22,
                    "reason": "forecast_before_reset",
                    "severity": "warning",
                    "resetAt": "2026-07-19T09:00:00Z"
                },
                {
                    "provider": "claude",
                    "limitType": "five_hour",
                    "remainingPercent": 0,
                    "reason": "limit_exhausted",
                    "severity": "critical",
                    "resetAt": "2026-07-19T10:00:00Z"
                }
            ],
            "anomalies": {
                "codex": {"detected": true, "date": "2026-07-19", "multiplier": 2.4},
                "claude": {"detected": false}
            }
        });
        let (signature, body) = notification_payload(&report).expect("notification payload");
        assert!(signature.contains("forecast_before_reset"));
        assert!(!signature.contains("multiplier"));
        assert!(body.contains("Codex 5시간: 22% 남음 · 리셋 전 고갈 예상"));
        assert!(body.contains("Claude 5시간: 0% 남음 · 한도 소진"));
        assert!(body.contains("Codex 오늘 토큰 2.4배 급증"));
    }

    #[test]
    fn notification_payload_supports_anomaly_only_and_healthy_reports() {
        let anomaly = json!({
            "alerts": [],
            "anomalies": {
                "codex": {"detected": false},
                "claude": {"detected": true, "date": "2026-07-19", "multiplier": 1.9}
            }
        });
        assert!(
            notification_payload(&anomaly)
                .expect("anomaly notification")
                .1
                .contains("Claude 오늘 토큰 1.9배 급증")
        );
        assert!(
            notification_payload(&json!({
                "alerts": [],
                "anomalies": {
                    "codex": {"detected": false},
                    "claude": {"detected": false}
                }
            }))
            .is_none()
        );

        let mut signature = String::new();
        assert!(update_notification_signature(&mut signature, Some("risk")));
        assert!(!update_notification_signature(&mut signature, Some("risk")));
        assert!(update_notification_signature(&mut signature, None));
        assert!(signature.is_empty());
        assert!(update_notification_signature(&mut signature, Some("risk")));

        let low_confidence_forecast = json!({
            "alerts": [{
                "provider": "codex",
                "limitType": "five_hour",
                "remainingPercent": 40,
                "reason": "forecast_before_reset",
                "confidence": "low"
            }],
            "anomalies": {
                "codex": {"detected": false},
                "claude": {"detected": false}
            }
        });
        assert!(notification_payload(&low_confidence_forecast).is_none());
    }

    #[test]
    fn notification_signature_tracks_an_episode_not_live_measurements() {
        let report = |remaining, multiplier| {
            json!({
                "alerts": [{
                    "provider": "codex",
                    "limitType": "five_hour",
                    "remainingPercent": remaining,
                    "reason": "threshold_warning",
                    "severity": "warning",
                    "resetAt": "2026-07-19T09:00:00Z"
                }],
                "anomalies": {
                    "codex": {"detected": true, "date": "2026-07-19", "multiplier": multiplier},
                    "claude": {"detected": false}
                }
            })
        };
        let first = notification_payload(&report(24, 2.0))
            .expect("first episode")
            .0;
        let updated = notification_payload(&report(19, 2.7))
            .expect("updated episode")
            .0;
        assert_eq!(first, updated);

        let next_cycle = json!({
            "alerts": [{
                "provider": "codex",
                "limitType": "five_hour",
                "remainingPercent": 24,
                "reason": "threshold_warning",
                "severity": "warning",
                "resetAt": "2026-07-20T09:00:00Z"
            }],
            "anomalies": {
                "codex": {"detected": true, "date": "2026-07-20", "multiplier": 2.0},
                "claude": {"detected": false}
            }
        });
        assert_ne!(
            first,
            notification_payload(&next_cycle).expect("next episode").0
        );
    }
}
