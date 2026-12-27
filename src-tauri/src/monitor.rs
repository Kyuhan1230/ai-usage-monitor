//! One worker owns the session index and the refresh queue for every window.
//! Slow provider commands run independently and post their results back here.
use crate::activity::Watch;
use crate::analytics::{LimitHistory, STATUS_FRESHNESS_MS, build_analytics};
use crate::collector::{capture_claude, capture_codex, captured_ms, is_newer};
use crate::storage::{append_history_if_changed, data_dir, read_json, write_json};
use crate::usage::{Provider, UsageIndex};
use crate::{
    ACTIVITY_CHECK_INTERVAL, AUTO_REFRESH_COOLDOWN_MS, CODEX_REFRESH_INTERVAL, RuntimeState,
    activity_monitoring_enabled, hidden_providers, notify_alerts, update_usage_tray,
};
use serde_json::{Map, Value, json};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, Manager};

pub enum Request {
    Preferences,
    #[cfg(windows)]
    Activity,
    Focus(bool),
    Manual(Sender<()>),
    Finished(Provider, Result<Value, String>),
}

pub fn start(app: AppHandle) {
    let (tx, rx) = mpsc::sync_channel(16);
    let _ = app.state::<RuntimeState>().monitor.set(tx);
    thread::spawn(move || run(app, rx));
}

pub fn send(app: &AppHandle, request: Request) {
    if let Some(sender) = app.state::<RuntimeState>().monitor.get() {
        if matches!(request, Request::Focus(_)) {
            let _ = sender.try_send(request);
        } else {
            let _ = sender.send(request);
        }
    }
}

pub fn refresh(app: &AppHandle) -> Result<(), String> {
    // One manual refresh covers all windows. Bound queued IPC work even during slow CLI calls.
    let state = app.state::<RuntimeState>();
    let _guard = state
        .manual_check
        .try_lock()
        .map_err(|_| "이미 사용량을 확인하고 있습니다.")?;
    let (tx, rx) = mpsc::channel();
    send(app, Request::Manual(tx));
    rx.recv_timeout(Duration::from_secs(90))
        .map_err(|_| "사용량 확인을 완료하지 못했습니다.".to_string())
}

#[derive(Default)]
struct Track {
    watch: Watch,
    #[cfg(windows)]
    wake: Option<crate::activity::Wake>,
    status: Option<Value>,
    modified: Option<SystemTime>,
    at_launch: Option<SystemTime>,
    pending: Option<Instant>,
    last_attempt: Option<Instant>,
    running: bool,
    failed: bool,
    approval_required: bool,
    visible: bool,
}

fn has_limits(status: &Value) -> bool {
    status["parse_status"] == "ok" && status["limits"].as_array().is_some_and(|v| !v.is_empty())
}

impl Track {
    fn reload(&mut self, provider: Provider, force: bool) -> bool {
        let path = data_dir().join(provider.status_file());
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if !force && self.modified == modified {
            return false;
        }
        let status = read_json(&path);
        if status.is_none() && modified.is_some() {
            return false;
        }
        self.modified = modified;
        self.status = status;
        if self.status.as_ref().is_some_and(has_limits) {
            self.failed = false;
            self.pending = None;
        }
        true
    }

    fn save(&mut self, provider: Provider, status: Value) -> Result<(), String> {
        let path = data_dir().join(provider.status_file());
        let _guard = crate::storage::lock_status(&path)?;
        let old = read_json(&path);
        if self.modified != std::fs::metadata(&path).and_then(|m| m.modified()).ok() {
            self.reload(provider, true);
            return Ok(());
        }
        if !has_limits(&status) {
            return Err("한도 정보가 없습니다.".into());
        }
        if status["source"] == "codex_session" && !is_newer(&status, old.as_ref()) {
            return Ok(());
        }
        write_json(&path, &status)?;
        self.reload(provider, true);
        append_history_if_changed(&data_dir().join("history"), &status, old.as_ref())?;
        Ok(())
    }

    fn due(&self, provider: Provider, now: Instant, now_ms: i64, foreground: bool) -> bool {
        if !self.visible || self.running {
            return false;
        }
        if provider == Provider::Codex {
            return self
                .last_attempt
                .is_none_or(|last| now.duration_since(last) >= CODEX_REFRESH_INTERVAL);
        }
        let age = self
            .status
            .as_ref()
            .filter(|s| s["parse_status"] == "ok")
            .and_then(captured_ms)
            .map(|time| now_ms - time)
            .filter(|age| *age >= 0)
            .unwrap_or(i64::MAX);
        let active = self.pending.is_some_and(|at| now >= at);
        if !active && !foreground {
            return false;
        }
        let cooled_down = self.last_attempt.is_none_or(|last| {
            now.duration_since(last).as_millis() >= AUTO_REFRESH_COOLDOWN_MS as u128
        });
        cooled_down
            && ((active && age >= AUTO_REFRESH_COOLDOWN_MS)
                || (foreground && age >= STATUS_FRESHNESS_MS))
    }

    fn launch(&mut self, app: &AppHandle, provider: Provider) {
        self.pending = None;
        self.running = true;
        self.at_launch = self.modified;
        self.approval_required = false;
        self.failed = false;
        self.last_attempt = Some(Instant::now());
        let app = app.clone();
        thread::spawn(move || {
            let result = match provider {
                Provider::Codex => capture_codex(Duration::from_secs(20)),
                Provider::Claude => capture_claude(Duration::from_secs(60)),
            };
            send(&app, Request::Finished(provider, result));
        });
    }
}

fn publish(app: &AppHandle, tracks: &[Track; 2]) {
    let mut errors = Map::new();
    let mut running = Vec::new();
    for provider in Provider::ALL {
        let track = &tracks[provider as usize];
        if track.visible && track.failed {
            // Never pass through provider stdout, stderr or file paths.
            let code = if track.approval_required {
                crate::collector::APPROVAL_REQUIRED
            } else {
                "usage_unavailable"
            };
            errors.insert(provider.name().into(), json!(code));
        }
        if track.visible && track.running {
            running.push(provider.name());
        }
    }
    *app.state::<RuntimeState>()
        .refresh
        .lock()
        .expect("refresh state") = json!({
        "state": if !running.is_empty() { "running" } else if errors.is_empty() { "completed" } else { "partial" },
        "running": running,
        "errors": errors,
        "completedAt": running.is_empty().then(|| crate::datetime::iso(time::OffsetDateTime::now_utc()))
    });
    update_usage_tray(app);
    let _ = app.emit("usage-changed", ());
}

fn rebuild(
    app: &AppHandle,
    index: &UsageIndex,
    tracks: &[Track; 2],
    history: &mut LimitHistory,
    force: bool,
) {
    let directory = data_dir();
    let visible = |provider: Provider| tracks[provider as usize].visible;
    *app.state::<RuntimeState>()
        .project_books
        .lock()
        .expect("projects") = index
        .projects_ready()
        .then(|| std::sync::Arc::new(index.books(visible)));
    let rows: Vec<_> = Provider::ALL
        .into_iter()
        .filter(|&p| visible(p))
        .flat_map(|p| index.rows(p).iter().cloned())
        .collect();
    history.refresh(
        &directory.join("history"),
        Provider::ALL.map(visible),
        force,
    );
    let current = tracks
        .iter()
        .filter(|track| track.visible)
        .filter_map(|track| track.status.as_ref())
        .collect::<Vec<_>>();
    let report = build_analytics(history, &current, &rows, crate::datetime::now_ms());
    if write_json(&directory.join("analytics.json"), &report).is_ok() {
        notify_alerts(app, &report);
    }
}

fn run(app: AppHandle, rx: Receiver<Request>) {
    let mut tracks: [Track; 2] = Default::default();
    let mut waiters = Vec::new();
    let mut enabled = false;
    let mut focused = false;
    let mut index = None;
    let mut history = LimitHistory::default();
    let cache = data_dir().join("token-usage-cache.json");
    let mut saved = Instant::now();
    let mut tray = Instant::now();
    let mut request = Some(Request::Preferences);
    loop {
        let mut preferences = false;
        let mut manual = false;
        let mut changed = false;
        let mut analyze = false;
        let mut check_stale = false;
        match request {
            Some(Request::Preferences) => {
                preferences = true;
                enabled = activity_monitoring_enabled();
                let hidden = hidden_providers();
                for provider in Provider::ALL {
                    let track = &mut tracks[provider as usize];
                    track.visible = !hidden.iter().any(|name| name == provider.name());
                    if !enabled || !track.visible {
                        track.watch = Watch::default();
                        track.pending = None;
                    }
                    #[cfg(windows)]
                    if !enabled || !track.visible {
                        track.wake = None;
                    } else if track.wake.is_none()
                        && let Some(tx) = app.state::<RuntimeState>().monitor.get().cloned()
                    {
                        track.wake = crate::activity::Wake::start(&provider.root(), move || {
                            let _ = tx.try_send(Request::Activity);
                        });
                    }
                    track.reload(provider, true);
                }
                check_stale = focused;
                changed = true;
            }
            #[cfg(windows)]
            Some(Request::Activity) => {}
            Some(Request::Focus(value)) => {
                focused = value;
                check_stale = value;
            }
            Some(Request::Manual(done)) => {
                manual = waiters.is_empty();
                waiters.push(done);
            }
            Some(Request::Finished(provider, result)) => {
                let track = &mut tracks[provider as usize];
                track.running = false;
                // A live session or hook update that arrived during the CLI call wins.
                if track.visible
                    && !track.reload(provider, false)
                    && track.modified == track.at_launch
                {
                    track.approval_required = result
                        .as_ref()
                        .is_err_and(|e| e == crate::collector::APPROVAL_REQUIRED);
                    track.failed = result
                        .and_then(|value| track.save(provider, value))
                        .is_err();
                }
                changed = true;
                analyze = true;
            }
            None => {}
        }

        let maintenance = tray.elapsed() >= Duration::from_secs(30);
        let mut hydrate = false;
        if enabled || manual {
            let current = index.get_or_insert_with(|| UsageIndex::summary(&cache));
            if !current.projects_ready() && (manual || app.get_webview_window("details").is_some())
            {
                // The worker is the sole index owner. Publish every visible
                // provider together, even if no token totals changed.
                current.enable_projects();
                hydrate = true;
                analyze = true;
            }
        }
        for provider in Provider::ALL {
            let track = &mut tracks[provider as usize];
            if !track.visible {
                continue;
            }
            if track.reload(provider, false) {
                changed = true;
                analyze |= enabled;
            }
            if !enabled && !manual {
                continue;
            }
            let root = provider.root();
            let notified = enabled && track.watch.due(&root);
            let Some(index) = index.as_mut() else {
                continue;
            };
            if let Some(scan) =
                index.refresh(provider, &root, notified, manual || preferences || hydrate)
            {
                analyze |= scan.changed || manual || preferences;
                if enabled && scan.activity && !preferences && !track.running {
                    // Give the local token event / statusLine a chance to arrive first.
                    track
                        .pending
                        .get_or_insert(Instant::now() + Duration::from_secs(2));
                }
                if let Some(status) = scan.limits
                    && is_newer(&status, track.status.as_ref())
                {
                    track.failed = track.save(provider, status).is_err();
                    changed = true;
                    analyze = true;
                }
            }
            let foreground = check_stale || (focused && maintenance);
            if !track.running
                && (manual
                    || track.due(
                        provider,
                        Instant::now(),
                        crate::datetime::now_ms(),
                        foreground,
                    ))
            {
                // Preferences may have changed during the first, longer session scan.
                if (!manual && !activity_monitoring_enabled())
                    || hidden_providers()
                        .iter()
                        .any(|name| name == provider.name())
                {
                    continue;
                }
                track.launch(&app, provider);
                changed = true;
            }
        }
        if let Some(current) = &mut index {
            if analyze {
                rebuild(
                    &app,
                    current,
                    &tracks,
                    &mut history,
                    manual || preferences || maintenance,
                );
                changed = true;
            }
            if saved.elapsed() >= Duration::from_secs(60) || manual || !enabled {
                current.save(&cache);
                saved = Instant::now();
            }
        }
        if !enabled && waiters.is_empty() {
            index = None;
            history = LimitHistory::default();
        }
        if changed {
            publish(&app, &tracks);
        } else if maintenance {
            update_usage_tray(&app);
        }
        if maintenance {
            tray = Instant::now();
        }
        if !tracks.iter().any(|track| track.running) {
            for done in waiters.drain(..) {
                let _ = done.send(());
            }
        }
        // Settings and manual refresh arrive via the channel. When monitoring
        // is disabled there is no session writer to poll every half second.
        let timeout = if enabled {
            ACTIVITY_CHECK_INTERVAL
        } else {
            Duration::from_secs(30)
        };
        request = match rx.recv_timeout(timeout) {
            Ok(request) => Some(request),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_periodic_refresh_does_not_require_session_activity() {
        let now = Instant::now();
        let mut track = Track {
            visible: true,
            ..Track::default()
        };
        assert!(track.due(Provider::Codex, now, 0, false));
        track.last_attempt = Some(now);
        for elapsed in 0..1_000 {
            let due = track.due(
                Provider::Codex,
                now + Duration::from_millis(elapsed * 180),
                0,
                true,
            );
            assert!(!due);
        }
        let next = now + Duration::from_secs(180);
        assert!(track.due(Provider::Codex, next, 0, false));
        track.running = true;
        assert!(!track.due(Provider::Codex, next, 0, true));
        track.running = false;
        track.visible = false;
        assert!(!track.due(Provider::Codex, next, 0, true));
    }

    #[test]
    fn background_is_idle_until_activity_and_cooldown_is_per_provider() {
        let now = Instant::now();
        let mut active = Track {
            visible: true,
            ..Track::default()
        };
        let claude = Track {
            visible: true,
            ..Track::default()
        };
        assert!(!active.due(Provider::Claude, now, 0, false));
        assert!(active.due(Provider::Claude, now, 0, true));
        active.last_attempt = Some(now);
        active.pending = Some(now + Duration::from_secs(2));
        assert!(!active.due(Provider::Claude, now, 0, true));
        assert!(claude.due(Provider::Claude, now, 0, true));
        let later = now + Duration::from_secs(300);
        assert!(active.due(Provider::Claude, later, 300_000, false));
        active.running = true;
        assert!(!active.due(Provider::Claude, later, 300_000, true));
        active.running = false;
        active.visible = false;
        assert!(!active.due(Provider::Claude, later, 300_000, true));
    }

    #[test]
    fn fresh_local_limits_prevent_cli_calls_until_stale() {
        let now = Instant::now();
        let track = Track {
            visible: true,
            status: Some(json!({"captured_at":"1970-01-01T00:00:00Z","parse_status":"ok"})),
            ..Track::default()
        };
        assert!(!track.due(Provider::Claude, now, STATUS_FRESHNESS_MS - 1, true));
        assert!(track.due(Provider::Claude, now, STATUS_FRESHNESS_MS, true));
        assert!(!track.due(Provider::Claude, now, STATUS_FRESHNESS_MS, false));
    }
}
