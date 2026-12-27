"use strict";

// 백엔드 구현과 무관하게 동일한 snapshot 계약만 사용한다.

const { isFresh, limitReading } = window.usageStatusHealth;
const {
  activeProviders,
  providerDecisionCopy,
  providerPresentation,
  providerAuthNotice,
} = window.usageProviderView;

const limitTypes = { codex: ["five_hour", "weekly", "monthly"], claude: ["five_hour", "seven_day"] };
const ids = [
  "meters",
  "options",
  "no-provider",
  "no-provider-title",
  "no-provider-detail",
  "show-codex",
  "show-claude",
  "provider-visibility-message",
  "codex-state",
  "codex-today",
  "codex-auth-notice",
  "codex-auth-notice-text",
  "codex-auth-notice-action",
  "codex-decision",
  "codex-decision-status",
  "codex-decision-action",
  "codex-approval",
  "codex-reset",
  "codex-stamp",
  "claude-state",
  "claude-today",
  "claude-auth-notice",
  "claude-auth-notice-text",
  "claude-auth-notice-action",
  "claude-decision",
  "claude-decision-status",
  "claude-decision-action",
  "claude-approval",
  "claude-reset",
  "claude-stamp",
  "auto-refresh",
  "always-on-top",
  "opacity",
  "minimize",
  "close",
  "resize-grip",
  "refresh",
  "open-setup",
  "open-insights",
  "open-details",
];

for (const [provider, types] of Object.entries(limitTypes)) {
  ids.push(provider + "-toggle", provider + "-detail");
  for (const type of types) {
    const id = provider + "-" + type.replace("_", "-");
    ids.push(id, id + "-bar", id + "-rate", id + "-row", id + "-timer");
  }
}

const el = Object.fromEntries(ids.map((id) => [id, document.getElementById(id)]));

// Rendering is driven by local invalidations, including changes that only affect
// another window. Avoid resetting translated text, accessibility nodes or focus.
const textValues = new WeakMap();
function textIfChanged(target, value) {
  if (textValues.get(target) === value) return;
  textValues.set(target, value);
  target.textContent = value;
}

function setHidden(node, hidden) {
  if (node.hidden !== hidden) node.hidden = hidden;
}

function setData(node, name, value) {
  if (node.dataset[name] !== value) node.dataset[name] = value;
}

function level(percent) {
  if (!Number.isInteger(percent)) {
    return "neutral";
  }
  if (percent <= 10) {
    return "critical";
  }
  if (percent <= 20) {
    return "warning";
  }
  return "neutral";
}

// A new snapshot is not evidence that the provider sent new limits.
const idleAfter = 5 * 60 * 1000;
const english = window.usageLanguage?.readLanguage() === "en";
// The compact panel has a fixed numeric format in both languages. Avoid
// loading the locale database on its first frame. The usage day is KST,
// while reset and reception times are in the user's local clock.
function twoDigits(n) { return String(n).padStart(2, "0"); }
function localClock(date) {
  return twoDigits(date.getHours()) + ":" + twoDigits(date.getMinutes());
}
function localStamp(ms) {
  const date = new Date(ms);
  return twoDigits(date.getMonth() + 1) + "/" + twoDigits(date.getDate()) + " " + localClock(date);
}
function receivedAt(status) {
  const ms = Date.parse(status?.captured_at);
  if (!Number.isFinite(ms)) return "";
  return (english ? "Last received " : "마지막 수신 ") + localStamp(ms);
}
function resetLabel(ms, now) {
  if (!Number.isFinite(ms)) return "";
  const d = new Date(ms);
  const today = d.toDateString() === new Date(now).toDateString();
  const date = today ? localClock(d) : (d.getMonth() + 1) + "/" + d.getDate();
  return english ? "Resets " + date : date + " 리셋";
}
function kstDay(ms) { return Math.floor((ms + 9 * 3600000) / 86400000); }

function renderToday(analytics, provider, now) {
  const count = analytics?.providers?.[provider]?.comparison?.todayTokens;
  const generated = Date.parse(analytics?.generatedAt);
  const show = Number.isSafeInteger(count) && count > 0 && Number.isFinite(generated)
    && kstDay(generated) === kstDay(now);
  const label = el[`${provider}-today`];
  setHidden(label, !show);
  textIfChanged(label, show ? `오늘 ${String(count).replace(/\B(?=(\d{3})+(?!\d))/g, ",")} 토큰` : "");
}

function nextReset(time) {
  if (!Number.isFinite(time)) return "리셋 정보 없음";
  return (english ? "Resets " : "리셋 ") + localStamp(time);
}

// Cache only displayed primitives, never a mutable snapshot or session text.
const lastBars = new Map();
function renderLimitBar(id, reading, now) {
  const row = el[`${id}-row`];
  const { percent = null, resetMs } = reading || {};
  const last = lastBars.get(id);
  const day = Number.isFinite(resetMs) ? new Date(now).toDateString() : "";
  if (last && last.percent === percent && last.resetMs === resetMs && last.day === day) return;
  lastBars.set(id, { percent, resetMs, day });
  setHidden(row, percent === null);
  // The timer is literal. The translation observer caches titles on translated nodes.
  const timer = el[id + "-timer"];
  timer.textContent = percent === null ? "" : resetLabel(resetMs, now);
  timer.title = percent !== null && Number.isFinite(resetMs) ? nextReset(resetMs) : "";
  el[id].textContent = percent === null ? "—" : `${percent}%`;
  el[id].dataset.level = level(percent);
  const bar = el[`${id}-bar`];
  setHidden(bar, percent === null);
  bar.style.setProperty("--pct", percent ?? 0);
  if (percent === null) {
    bar.removeAttribute("aria-valuenow");
    bar.removeAttribute("aria-valuetext");
  } else {
    bar.setAttribute("aria-valuenow", String(percent));
    bar.setAttribute("aria-valuetext", english ? percent + "% remaining" : `${percent}% 남음`);
  }
}

function renderLimitRate(id, limit, fresh, type) {
  const rate = limit?.depletionRatePercentPerHour;
  const show = fresh && Number.isFinite(rate);
  setHidden(el[id], !show);
  if (!show) return;
  const name = {
    five_hour: english ? "5h" : "5시간",
    weekly: english ? "Week" : "주간",
    seven_day: english ? "Week" : "주간",
    monthly: english ? "Month" : "월간",
  }[type];
  textIfChanged(el[id], name + " " + (english ? rate + "pp/h" : `시간당 ${rate}%p`));
}

function renderProviderDecision(provider, snapshot, current, needsApproval) {
  const container = el[`${provider}-decision`];
  const status = el[`${provider}-decision-status`];
  const action = el[`${provider}-decision-action`];
  const copy = providerDecisionCopy(provider, snapshot.analytics, !current);
  if (!current) {
    copy.tone = "neutral";
    copy.status = snapshot.monitoring?.enabled ? "새 사용량 대기 중" : "자동 갱신 꺼짐";
    copy.action = !snapshot.monitoring?.enabled
      ? "자동 갱신을 켜면 새 기록을 반영합니다."
      : needsApproval
        ? "세션 기록은 자동 반영됩니다. CLI 조회는 파일 확인이 필요합니다."
        : "새 사용 기록이 도착하면 자동으로 반영됩니다.";
  }
  setData(container, "tone", copy.tone);
  textIfChanged(status, copy.status);
  textIfChanged(action, copy.action);
}

// 인증 판정이 흔들려도 카드를 지우지 않는다. 대신 무엇을 확인하지 못했는지 카드 안에서 밝힌다.
function renderAuthNotice(snapshot, provider) {
  const { degraded, reason } = providerPresentation(snapshot, provider);
  const card = document.querySelector(`[data-tool="${provider}"]`);
  setHidden(el[`${provider}-auth-notice`], !degraded);
  setData(card, "degraded", String(degraded));
  if (degraded) {
    textIfChanged(el[`${provider}-auth-notice-text`], providerAuthNotice(provider, reason));
  }
}

let savingAuto = false;
let opacityTimer = null;
let followHeight = true;
let sizeObserver;
function fitContent() {
  if (!followHeight || sizeObserver || typeof ResizeObserver !== "function") return;
  sizeObserver = new ResizeObserver(([entry]) => {
    if (document.hidden || !followHeight) return;
    const height = Math.ceil(entry.target.getBoundingClientRect().height);
    if (height > 0) window.usageApp.fitCompact(height).catch(() => {});
  });
  sizeObserver.observe(document.querySelector(".shell"));
}

function renderProvider(snapshot, provider, now) {
  renderToday(snapshot.analytics, provider, now);
  const state = snapshot[provider];
  const limits = snapshot.analytics?.providers?.[provider]?.limits;
  const freshnessMs = snapshot.capture[`${provider}FreshnessMs`];
  const fresh = state.connected && state.ageMs < idleAfter && isFresh(state.ageMs, freshnessMs);
  let available = false;
  let reset = Infinity;
  for (const type of limitTypes[provider]) {
    const id = `${provider}-${type.replace("_", "-")}`;
    const reading = limitReading(state.limits[type], now);
    renderLimitBar(id, reading, now);
    if (!reading || reading.percent === null) {
      setHidden(el[`${id}-rate`], true);
      continue;
    }
    if (Number.isFinite(reading.resetMs)) reset = Math.min(reset, reading.resetMs);
    available = true;
    renderLimitRate(`${id}-rate`, limits?.[type], fresh, type);
  }
  const current = fresh && available;
  const running = snapshot.refresh?.running?.includes(provider);
  const error = snapshot.refresh?.errors?.[provider];
  const needsApproval = !running && !current && error === "cli_approval_required";
  const failed = !running && !!error && !needsApproval && !current;
  const card = document.querySelector(`[data-tool="${provider}"]`);
  const label = el[provider + "-state"];
  setData(card, "old", String(!current));
  setHidden(el[provider + "-approval"], !needsApproval);
  // A missing optional CLI approval must not turn a quiet session into an error.
  const off = !snapshot.monitoring?.enabled;
  const badAuth = card.dataset.degraded === "true" && !current;
  const text = running && !current ? (available ? "갱신 중 · 이전 값" : "갱신 중")
    : failed ? (available ? "조회 실패 · 이전 값" : "갱신 실패")
    : badAuth ? (available ? "연결 확인 · 이전 값" : "연결 확인")
    : off ? (!current && available ? "자동 갱신 꺼짐 · 이전 값" : "자동 갱신 꺼짐")
    : current ? ""
    : available ? "이전 값" : "수신 대기";
  setData(label, "state", running ? "running" : failed ? "failed" : current ? "live" : "idle");
  textIfChanged(label, text);
  const stamp = receivedAt(state.status);
  textIfChanged(el[provider + "-stamp"], stamp);
  setHidden(el[provider + "-stamp"], !stamp);
  setHidden(el[provider + "-reset"], !Number.isFinite(reset));
  textIfChanged(el[provider + "-reset"], nextReset(reset));
  renderProviderDecision(provider, snapshot, current, needsApproval);
}

function render(snapshot) {
  if (el["provider-visibility-message"].dataset.transient === "true") {
    el["provider-visibility-message"].textContent = "";
    delete el["provider-visibility-message"].dataset.transient;
  }
  if (!savingAuto) {
    el["auto-refresh"].checked = Boolean(snapshot.monitoring?.enabled);
    if (el["auto-refresh"].disabled) el["auto-refresh"].disabled = false;
  }
  const providers = activeProviders(snapshot);
  const hidden = Array.isArray(snapshot.hiddenProviders) ? snapshot.hiddenProviders : [];
  for (const provider of ["codex", "claude"]) {
    if (!el[`show-${provider}`].disabled) {
      el[`show-${provider}`].checked = !hidden.includes(provider);
    }
  }
  const hasCodex = providers.includes("codex");
  const hasClaude = providers.includes("claude");
  setHidden(document.querySelector('[data-tool="codex"]'), !hasCodex);
  setHidden(document.querySelector('[data-tool="claude"]'), !hasClaude);
  renderAuthNotice(snapshot, "codex");
  renderAuthNotice(snapshot, "claude");
  setHidden(el.meters, !providers.length);
  setHidden(el["no-provider"], providers.length > 0);
  const allHidden = hidden.includes("codex") && hidden.includes("claude");
  const loading = !allHidden && snapshot.refresh?.state === "running";
  textIfChanged(el["no-provider-title"], loading ? "사용량 확인 중" : allHidden ? "표시할 도구가 없습니다." : "연결된 도구가 없습니다.");
  textIfChanged(el["no-provider-detail"], allHidden
    ? "더보기에서 표시할 도구를 선택하세요."
    : loading ? "확인한 도구부터 표시합니다." : "Setup에서 Codex 또는 Claude Code에 로그인한 뒤 사용량을 확인하세요.");

  if (el.meters.dataset.providerCount !== String(providers.length)) el.meters.dataset.providerCount = String(providers.length);

  fitContent();
  const now = Date.now();
  for (const provider of providers) renderProvider(snapshot, provider, now);
  el["always-on-top"].checked = Boolean(snapshot.window.alwaysOnTop);
  if (!opacityTimer) el.opacity.value = Math.round((snapshot.window.opacity || 0.96) * 100);
}

const refresh = window.usageApp.watchUsage(render, {
  button: el.refresh,
  interval: 30000,
  onError() {
    el["provider-visibility-message"].dataset.transient = "true";
    el["provider-visibility-message"].textContent = "사용량을 갱신하지 못했습니다.";
  },
});

el["auto-refresh"].addEventListener("change", async () => {
  const input = el["auto-refresh"];
  const enabled = input.checked;
  savingAuto = true;
  input.disabled = true;
  el["provider-visibility-message"].textContent = "";
  try {
    input.checked = (await window.usageApp.setActivityMonitoring(enabled)).enabled;
  } catch (_error) {
    input.checked = !enabled;
    el["provider-visibility-message"].textContent = "자동 갱신 설정을 저장하지 못했습니다.";
  } finally {
    savingAuto = false;
    input.disabled = false;
  }
});

for (const provider of ["codex", "claude"]) {
  el[`show-${provider}`].addEventListener("change", async () => {
    const hidden = !el[`show-${provider}`].checked;
    el["show-codex"].disabled = true;
    el["show-claude"].disabled = true;
    el["provider-visibility-message"].textContent = "";
    try {
      await window.usageApp.setProviderHidden(provider, hidden);
    } catch (_error) {
      el[`show-${provider}`].checked = hidden;
      el["provider-visibility-message"].textContent = "표시 설정을 저장하지 못했습니다.";
    } finally {
      el["show-codex"].disabled = false;
      el["show-claude"].disabled = false;
      await refresh();
    }
  });
}

el["always-on-top"].addEventListener("change", async () => {
  render(await window.usageApp.setAlwaysOnTop(el["always-on-top"].checked));
});

el.opacity.addEventListener("input", () => {
  clearTimeout(opacityTimer);
  const timer = opacityTimer = setTimeout(async () => {
    try {
      await window.usageApp.setOpacity(Number(el.opacity.value) / 100);
    } finally {
      if (opacityTimer === timer) opacityTimer = null;
    }
  }, 120);
});

el.minimize.addEventListener("click", () => window.usageApp.minimize());
el.close.addEventListener("click", () => window.usageApp.close());
el["resize-grip"].addEventListener("pointerdown", (event) => {
  if (event.button !== 0) {
    return;
  }
  event.preventDefault();
  followHeight = false;
  sizeObserver?.disconnect();
  window.usageApp.startResize().catch(() => {});
});
el.options.addEventListener("click", event => {
  if (event.target.closest("button")) el.options.hidePopover?.();
});
el["open-setup"].addEventListener("click", () => window.usageApp.openSetup());
// 경고를 봤을 때 바로 조치할 수 있어야 한다. 로그인은 Setup에서만 실행한다.
el["codex-auth-notice-action"].addEventListener("click", () => window.usageApp.openSetup());
el["claude-auth-notice-action"].addEventListener("click", () => window.usageApp.openSetup());
el["open-insights"].addEventListener("click", () => window.usageApp.openInsights());
el["open-details"].addEventListener("click", () => window.usageApp.openDetails());
for (const provider of ["codex", "claude"]) {
  el[provider + "-approval"].addEventListener("click", () => window.usageApp.openSetup());
  const toggle = el[provider + "-toggle"];
  const detail = el[provider + "-detail"];
  detail.hidden = true;
  toggle.addEventListener("click", () => {
    detail.hidden = !detail.hidden;
    toggle.setAttribute("aria-expanded", String(!detail.hidden));
  });
  el[`${provider}-decision`].addEventListener("click", () => window.usageApp.openInsights(provider));
}
