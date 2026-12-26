"use strict";

// 백엔드 구현과 무관하게 동일한 snapshot 계약만 사용한다.

const { stateText } = window.usageStatusHealth;
const {
  activeProviders,
  providerDecisionCopy,
  providerPresentation,
  providerAuthNotice,
} = window.usageProviderView;

const ids = [
  "meters",
  "no-provider",
  "no-provider-title",
  "no-provider-detail",
  "show-codex",
  "show-claude",
  "provider-visibility-message",
  "codex-state",
  "codex-auth-notice",
  "codex-auth-notice-text",
  "codex-auth-notice-action",
  "codex-decision",
  "codex-decision-status",
  "codex-decision-action",
  "codex-five-hour",
  "codex-five-hour-bar",
  "codex-five-hour-rate",
  "codex-weekly",
  "codex-weekly-bar",
  "codex-weekly-rate",
  "codex-reset",
  "codex-stamp",
  "claude-state",
  "claude-auth-notice",
  "claude-auth-notice-text",
  "claude-auth-notice-action",
  "claude-decision",
  "claude-decision-status",
  "claude-decision-action",
  "claude-five-hour",
  "claude-five-hour-bar",
  "claude-five-hour-rate",
  "claude-seven-day",
  "claude-seven-day-bar",
  "claude-seven-day-rate",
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

function resetText(limit) {
  if (!limit || typeof limit.reset_text !== "string" || !limit.reset_text) {
    return "reset 정보 없음";
  }
  return normalizeResetText(limit.reset_text);
}

function firstResetText(...limits) {
  const limit = limits.find((candidate) => (
    candidate && typeof candidate.reset_text === "string" && candidate.reset_text
  ));
  return resetText(limit);
}

function normalizeResetText(value) {
  const isoMatch = value.match(/^resets?\s+(\d{4})-(\d{2})-(\d{2})[ T](\d{1,2}):(\d{2})/i);
  if (isoMatch) {
    return `resets ${isoMatch[2]}/${isoMatch[3]} ${isoMatch[4].padStart(2, "0")}:${isoMatch[5]}`;
  }

  const shortMatch = value.match(/^resets?\s+(\d{1,2})\/(\d{1,2})\s+(\d{1,2}):(\d{2})/i);
  if (shortMatch) {
    return `resets ${shortMatch[1].padStart(2, "0")}/${shortMatch[2].padStart(2, "0")} ${shortMatch[3].padStart(2, "0")}:${shortMatch[4]}`;
  }

  return value;
}

function ageText(ageMs) {
  if (!Number.isFinite(ageMs)) {
    return "갱신 기록 없음";
  }
  const minutes = Math.floor(ageMs / 60000);
  if (minutes < 1) {
    return "방금 갱신";
  }
  if (minutes < 60) {
    return `${minutes}분 전 갱신`;
  }
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return rest ? `${hours}시간 ${rest}분 전 갱신` : `${hours}시간 전 갱신`;
}

function renderLimitBar(id, limit) {
  const percent = limit && Number.isInteger(limit.remaining_percent) ? limit.remaining_percent : null;
  el[id].textContent = percent === null ? "--" : `${percent}%`;
  el[id].dataset.level = level(percent);
  const bar = el[`${id}-bar`];
  bar.style.setProperty("--pct", percent === null ? 0 : percent);
  if (percent === null) {
    bar.removeAttribute("aria-valuenow");
    bar.setAttribute("aria-valuetext", "수집 중");
  } else {
    bar.setAttribute("aria-valuenow", String(percent));
    bar.setAttribute("aria-valuetext", `${percent}% 남음`);
  }
}

function renderLimitRate(id, limit, stale) {
  if (stale) {
    el[id].textContent = "속도 갱신 필요";
    return;
  }
  const rate = limit && limit.depletionRatePercentPerHour;
  el[id].textContent = Number.isFinite(rate)
    ? `시간당 ${rate}%p`
    : "속도 계산 전";
}

function staleProviders(snapshot, providers) {
  return new Set(providers.filter((provider) => {
    const state = snapshot[provider];
    const freshness = snapshot.capture[`${provider}FreshnessMs`];
    return state.connected && Number.isFinite(state.ageMs) && state.ageMs > freshness;
  }));
}

function renderProviderDecision(provider, analytics, stale) {
  const container = el[`${provider}-decision`];
  const status = el[`${provider}-decision-status`];
  const action = el[`${provider}-decision-action`];
  const copy = providerDecisionCopy(provider, analytics, stale.has(provider));
  container.dataset.tone = copy.tone;
  status.textContent = copy.status;
  action.textContent = copy.action;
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

function renderState(snapshot, provider) {
  const state = snapshot[provider];
  const label = el[`${provider}-state`];
  const running = snapshot.refresh?.running?.includes(provider);
  const failed = Boolean(snapshot.refresh?.errors?.[provider]);
  const text = stateText({
    connected: state.connected,
    ageMs: state.ageMs,
    staleText: "오래됨",
    captureState: state.status?.capture?.state,
    freshnessMs: snapshot.capture[`${provider}FreshnessMs`],
  });
  label.dataset.state = running ? "running" : failed ? "failed" : text === "최신" ? "live" : "idle";
  const approval = snapshot.refresh?.errors?.[provider] === "cli_approval_required";
  label.textContent = running ? "갱신 중" : approval ? "설정에서 파일 확인" : failed ? "갱신 실패" : text;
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

  const codexFiveHour = snapshot.codex.limits.five_hour;
  const codexWeekly = snapshot.codex.limits.weekly;
  const codexLimit = codexFiveHour || codexWeekly || snapshot.codex.limits.monthly;
  const claudeFiveHour = snapshot.claude.limits.five_hour;
  const claudeSevenDay = snapshot.claude.limits.seven_day;
  const claudeLimit = claudeFiveHour || claudeSevenDay;
  const analytics = snapshot.analytics;
  const stale = staleProviders(snapshot, providers);
  const codexAnalytics = analytics && analytics.providers && analytics.providers.codex
    ? analytics.providers.codex.limits
    : {};
  const claudeAnalytics = analytics && analytics.providers && analytics.providers.claude
    ? analytics.providers.claude.limits
    : {};

  if (hasCodex) {
    renderLimitBar("codex-five-hour", codexFiveHour);
    renderLimitBar("codex-weekly", codexWeekly);
    renderLimitRate("codex-five-hour-rate", codexAnalytics.five_hour, stale.has("codex"));
    renderLimitRate("codex-weekly-rate", codexAnalytics.weekly, stale.has("codex"));
    renderState(snapshot, "codex");
    el["codex-reset"].textContent = resetText(codexLimit);
    el["codex-stamp"].textContent = ageText(snapshot.codex.ageMs);
    renderProviderDecision("codex", analytics, stale);
  }

  if (hasClaude) {
    renderLimitBar("claude-five-hour", claudeFiveHour);
    renderLimitBar("claude-seven-day", claudeSevenDay);
    renderLimitRate("claude-five-hour-rate", claudeAnalytics.five_hour, stale.has("claude"));
    renderLimitRate("claude-seven-day-rate", claudeAnalytics.seven_day, stale.has("claude"));
    renderState(snapshot, "claude");
    el["claude-reset"].textContent = firstResetText(claudeLimit, claudeSevenDay, claudeFiveHour);
    el["claude-stamp"].textContent = ageText(snapshot.claude.ageMs);
    renderProviderDecision("claude", analytics, stale);
  }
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
  const decision = el[`${provider}-decision`];
  decision.addEventListener("click", () => window.usageApp.openInsights(provider));
  decision.addEventListener("keydown", (event) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      window.usageApp.openInsights(provider);
    }
  });
}
