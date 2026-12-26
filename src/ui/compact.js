"use strict";

// 백엔드 구현과 무관하게 동일한 snapshot 계약만 사용한다.

const { stateText, isFresh, limitReading } = window.usageStatusHealth;
const {
  activeProviders,
  providerDecisionCopy,
  providerPresentation,
  providerAuthNotice,
} = window.usageProviderView;

const limitTypes = { codex: ["five_hour", "weekly", "monthly"], claude: ["five_hour", "seven_day"] };
const ids = [
  "meters",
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
  for (const type of types) {
    const id = provider + "-" + type.replace("_", "-");
    ids.push(id, id + "-bar", id + "-rate", id + "-row", id + "-timer");
  }
}

const el = Object.fromEntries(ids.map((id) => [id, document.getElementById(id)]));

function level(percent) {
  if (!Number.isInteger(percent)) {
    return "neutral";
  }
  if (percent <= 10) {
    return "critical";
  }
  if (percent <= 50) {
    return "warning";
  }
  return "neutral";
}

function ageText(state) {
  const { ageMs, status } = state;
  if (!Number.isFinite(ageMs)) return "갱신 기록 없음";
  const minutes = Math.floor(ageMs / 60000);
  if (minutes < 1) {
    const stamp = Date.parse(status?.captured_at);
    return Number.isFinite(stamp) ? `${clock.format(stamp)} 수신` : "방금 갱신";
  }
  if (minutes < 60) return `${minutes}분 전 갱신`;
  if (minutes >= 1440) return `${Math.floor(minutes / 1440)}일 전 갱신`;
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return rest ? `${hours}시간 ${rest}분 전 갱신` : `${hours}시간 전 갱신`;
}

const clock = new Intl.DateTimeFormat("en-GB", {
  hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23",
});
const calendar = new Intl.DateTimeFormat("en-GB", {
  month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hourCycle: "h23",
});
const tokenFormat = new Intl.NumberFormat("en-US");
const usageDay = new Intl.DateTimeFormat("en-CA", { timeZone: "Asia/Seoul" });

function renderToday(analytics, provider, now) {
  const count = analytics?.providers?.[provider]?.comparison?.todayTokens;
  const generated = Date.parse(analytics?.generatedAt);
  const show = Number.isSafeInteger(count) && count > 0 && Number.isFinite(generated)
    && usageDay.format(generated) === usageDay.format(now);
  const label = el[`${provider}-today`];
  label.hidden = !show;
  label.textContent = show ? `오늘 ${tokenFormat.format(count)} 토큰` : "";
}

function nextReset(time) {
  if (!Number.isFinite(time)) return "리셋 정보 없음";
  const parts = Object.fromEntries(calendar.formatToParts(time).map(part => [part.type, part.value]));
  return `리셋 ${parts.month}/${parts.day} ${parts.hour}:${parts.minute}`;
}

function renderLimitBar(id, reading) {
  const row = el[`${id}-row`];
  row.hidden = !reading;
  if (!reading) return;
  const { percent, countdown } = reading;
  row.dataset.expired = String(percent === null);
  el[`${id}-timer`].textContent = countdown;
  el[id].textContent = percent === null ? "—" : `${percent}%`;
  el[id].dataset.level = level(percent);
  const bar = el[`${id}-bar`];
  bar.hidden = percent === null;
  bar.style.setProperty("--pct", percent ?? 0);
  if (percent === null) {
    bar.removeAttribute("aria-valuenow");
    bar.removeAttribute("aria-valuetext");
  } else {
    bar.setAttribute("aria-valuenow", String(percent));
    bar.setAttribute("aria-valuetext", `${percent}% 남음`);
  }
}

function renderLimitRate(id, limit, fresh) {
  const rate = limit?.depletionRatePercentPerHour;
  const show = fresh && Number.isFinite(rate);
  el[id].hidden = !show;
  el[id].textContent = show ? `시간당 ${rate}%p` : "";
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
  container.dataset.tone = copy.tone;
  if (status.textContent !== copy.status) status.textContent = copy.status;
  if (action.textContent !== copy.action) action.textContent = copy.action;
}

// 인증 판정이 흔들려도 카드를 지우지 않는다. 대신 무엇을 확인하지 못했는지 카드 안에서 밝힌다.
function renderAuthNotice(snapshot, provider) {
  const { degraded, reason } = providerPresentation(snapshot, provider);
  const card = document.querySelector(`[data-tool="${provider}"]`);
  el[`${provider}-auth-notice`].hidden = !degraded;
  card.dataset.degraded = degraded ? "true" : "false";
  if (degraded) {
    el[`${provider}-auth-notice-text`].textContent = providerAuthNotice(provider, reason);
  }
}

let savingAuto = false;
let opacityTimer = null;

function renderProvider(snapshot, provider, now) {
  renderToday(snapshot.analytics, provider, now);
  const state = snapshot[provider];
  const limits = snapshot.analytics?.providers?.[provider]?.limits;
  const freshnessMs = snapshot.capture[`${provider}FreshnessMs`];
  const fresh = state.connected && isFresh(state.ageMs, freshnessMs);
  let available = false;
  let reset = Infinity;
  for (const type of limitTypes[provider]) {
    const id = `${provider}-${type.replace("_", "-")}`;
    const reading = limitReading(state.limits[type], now);
    renderLimitBar(id, reading);
    if (!reading || reading.percent === null) {
      el[`${id}-rate`].hidden = true;
      continue;
    }
    if (Number.isFinite(reading.resetMs)) reset = Math.min(reset, reading.resetMs);
    available = true;
    renderLimitRate(`${id}-rate`, limits?.[type], fresh);
  }
  const current = fresh && available;
  const running = snapshot.refresh?.running?.includes(provider);
  const error = snapshot.refresh?.errors?.[provider];
  const needsApproval = !running && !current && error === "cli_approval_required";
  const label = el[`${provider}-state`];
  label.hidden = needsApproval;
  el[`${provider}-approval`].hidden = !needsApproval;
  document.querySelector(`[data-tool="${provider}"]`).dataset.old = String(!current);
  const text = stateText({
    connected: state.connected, ageMs: state.ageMs, staleText: "오래됨",
    captureState: state.status?.capture?.state, freshnessMs,
  });
  if (running) {
    label.dataset.state = "running";
    label.textContent = "갱신 중";
  } else if (current) {
    const source = state.status?.source;
    label.dataset.state = "live";
    label.textContent = source === "codex_session" || source === "claude_statusline_hook"
      ? "세션 수신" : text;
  } else {
    label.dataset.state = error ? "failed" : "idle";
    label.textContent = error ? "갱신 실패" : !available ? "수신 대기" : text;
  }
  el[`${provider}-reset`].textContent = nextReset(reset);
  el[`${provider}-stamp`].textContent = ageText(state);
  renderProviderDecision(provider, snapshot, current, needsApproval);
}

function render(snapshot) {
  if (el["provider-visibility-message"].dataset.transient === "true") {
    el["provider-visibility-message"].textContent = "";
    delete el["provider-visibility-message"].dataset.transient;
  }
  if (!savingAuto) {
    el["auto-refresh"].checked = Boolean(snapshot.monitoring?.enabled);
    el["auto-refresh"].disabled = false;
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
  document.querySelector('[data-tool="codex"]').hidden = !hasCodex;
  document.querySelector('[data-tool="claude"]').hidden = !hasClaude;
  renderAuthNotice(snapshot, "codex");
  renderAuthNotice(snapshot, "claude");
  el.meters.hidden = !providers.length;
  el["no-provider"].hidden = providers.length > 0;
  const allHidden = hidden.includes("codex") && hidden.includes("claude");
  const loading = !allHidden && snapshot.refresh?.state === "running";
  el["no-provider-title"].textContent = loading ? "사용량 확인 중" : allHidden ? "표시할 도구가 없습니다." : "연결된 도구가 없습니다.";
  el["no-provider-detail"].textContent = allHidden
    ? "위에서 표시할 도구를 선택하세요."
    : loading ? "확인한 도구부터 표시합니다." : "Setup에서 Codex 또는 Claude Code에 로그인한 뒤 사용량을 확인하세요.";
  // 열 수는 표시 대상 공급자 수에서 파생한다. 한쪽이 빈 2열 그리드를 남기지 않는다.
  el.meters.dataset.providerCount = String(providers.length);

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
  window.usageApp.startResize().catch(() => {});
});
el["open-setup"].addEventListener("click", () => window.usageApp.openSetup());
// 경고를 봤을 때 바로 조치할 수 있어야 한다. 로그인은 Setup에서만 실행한다.
el["codex-auth-notice-action"].addEventListener("click", () => window.usageApp.openSetup());
el["claude-auth-notice-action"].addEventListener("click", () => window.usageApp.openSetup());
el["open-insights"].addEventListener("click", () => window.usageApp.openInsights());
el["open-details"].addEventListener("click", () => window.usageApp.openDetails());
for (const provider of ["codex", "claude"]) {
  el[provider + "-approval"].addEventListener("click", () => window.usageApp.openSetup());
  const decision = el[`${provider}-decision`];
  decision.addEventListener("click", () => window.usageApp.openInsights(provider));
  decision.addEventListener("keydown", (event) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      window.usageApp.openInsights(provider);
    }
  });
}
