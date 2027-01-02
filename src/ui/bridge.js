"use strict";

// Tauri 명령을 기존 renderer가 사용하는 작은 계약으로 감싼다.
const invoke = window.__TAURI__.core.invoke;
const INSIGHTS_PROVIDER_KEY = "ai-usage-monitor-insights-provider";

function openInsights(provider = null) {
  const requestedProvider = provider === "codex" || provider === "claude"
    ? provider
    : "all";
  try {
    // Insights가 이미 열려 있으면 storage 이벤트로, 새 창이면 초기 로드에서 이 요청을 받는다.
    window.localStorage.setItem(INSIGHTS_PROVIDER_KEY, requestedProvider);
  } catch (_error) {
    // 저장소를 사용할 수 없어도 전역 Insights 창은 계속 열 수 있다.
  }
  return invoke("show_window", { label: "insights" });
}

// Events are invalidations only. Read the local snapshot once for a burst of events,
// and discard any response superseded while the IPC call was in flight.
function watchUsage(render, { button, onError, interval = 30000, initial = true, load } = {}) {
  let pending = null;
  let dirty = false;
  let collecting = false;
  const label = button?.textContent;
  let lastBusy;
  function busy(running) {
    if (!button || (running === lastBusy && button.disabled === running)) return;
    lastBusy = running;
    button.disabled = running;
    button.setAttribute("aria-busy", String(running));
    button.textContent = running ? "갱신 중" : label;
  }
  function read() {
    dirty = true;
    if (pending) return pending;
    pending = (async () => {
      try {
        while (dirty) {
          dirty = false;
          try {
            const snapshot = await (load || window.usageApp.snapshot)();
            if (!dirty) {
              busy(collecting || snapshot?.refresh?.state === "running");
              render(snapshot);
            }
          } catch (_error) {
            if (!dirty) {
              busy(collecting);
              onError?.();
            }
          }
        }
      } finally {
        pending = null;
      }
    })();
    return pending;
  }
  function visibleRead() {
    if (!document.hidden) return read();
  }
  const events = ["usage-preferences-changed", "usage-changed"];
  Promise.allSettled(events.map((event) => window.__TAURI__.event.listen(event, visibleRead)))
    .then(() => { if (initial) read(); });
  window.addEventListener("focus", visibleRead);
  document.addEventListener("visibilitychange", visibleRead);
  // Repair a missed notification on any visible page. This only reads the
  // local snapshot and never starts a provider command or an auth probe.
  if (interval) setInterval(visibleRead, interval);
  button?.addEventListener("click", async () => {
    if (button.disabled || collecting) return;
    collecting = true;
    busy(true);
    try {
      await window.usageApp.refreshSnapshot();
    } catch (_error) {
      onError?.();
    } finally {
      collecting = false;
      await read();
    }
  });
  return read;
}

window.usageApp = {
  watchUsage,
  taskbarSnapshot: (detailed) => invoke("taskbar_snapshot", { detailed }),
  cursorLimits: () => invoke("cursor_limits"),
  setTaskbarRegion: (rects) => invoke("set_taskbar_region", { rects }),
  onOpenTaskbar: (callback) => window.__TAURI__.event.listen("open-taskbar-menu", callback),
  onCollapseTaskbar: (callback) => window.__TAURI__.event.listen("collapse-taskbar-menu", callback),
  snapshot: () => invoke("snapshot"),
  projectUsage: (query) => invoke("project_usage", { query }),
  prepareReview: (selection) => invoke("prepare_usage_review", { selection }),
  requestReview: (id) => invoke("request_usage_review", { id }),
  refreshSnapshot: () => invoke("refresh_snapshot"),
  setupSnapshot: () => invoke("setup_snapshot"),
  refreshSetupSnapshot: () => invoke("refresh_setup_snapshot"),
  setAlwaysOnTop: (enabled) => invoke("set_always_on_top", { enabled }),
  setOpacity: (value) => invoke("set_opacity", { value }),
  minimize: () => invoke("minimize_window"),
  close: () => invoke("close_window"),
  fitCompact: (height) => invoke("fit_compact", { height }),
  startResize: () => window.__TAURI__.window.getCurrentWindow().startResizeDragging("SouthEast"),
  openCompact: () => invoke("show_window", { label: "compact" }),
  openDetails: () => invoke("show_window", { label: "details" }),
  openInsights,
  openSetup: () => invoke("show_window", { label: "setup" }),
  checkForUpdate: (manual = true) => invoke("check_for_update", { manual }),
  getUpdateState: () => invoke("get_update_state"),
  postponeUpdate: (version) => invoke("postpone_update", { version }),
  installUpdate: (expectedVersion, onProgress) => {
    const channel = new window.__TAURI__.core.Channel();
    channel.onmessage = onProgress;
    return invoke("install_update", { expectedVersion, onProgress: channel });
  },
  ensureClaudeHook: () => invoke("install_claude_hook"),
  openCodexLogin: () => invoke("open_login_terminal", { provider: "codex" }),
  openClaudeAuth: () => invoke("open_login_terminal", { provider: "claude" }),
  approveTrustedCli: (provider, path) => invoke("approve_trusted_cli", { provider, path }),
  openOfficialGuide: (provider) => invoke("open_official_guide", { provider }),
  completeOnboarding: (skipped) => invoke("complete_onboarding", { skipped }),
  setActivityMonitoring: (enabled) => invoke("set_activity_monitoring", { enabled }),
  setLaunchAtLogin: (enabled) => invoke("set_launch_at_login", { enabled }),
  setProviderHidden: (provider, hidden) => invoke("set_provider_hidden", { provider, hidden }),
  setTaskbarProvider: (provider) => invoke("set_taskbar_provider", { provider }),
};
