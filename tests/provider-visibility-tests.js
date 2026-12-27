#!/usr/bin/env node
"use strict";

const assert = require("assert");
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const ui = path.join(__dirname, "..", "src", "ui");
const html = fs.readFileSync(path.join(ui, "compact.html"), "utf8");
const ids = [...html.matchAll(/\bid="([^"]+)"/g)].map((match) => match[1]);

function element() {
  return {
    dataset: {}, style: { setProperty() {} }, listeners: {},
    addEventListener(type, handler) { this.listeners[type] = handler; },
    setAttribute() {}, removeAttribute() {},
  };
}

async function main() {
  const elements = Object.fromEntries(ids.map((id) => [id, element()]));
  assert(elements["show-codex"] && elements["show-claude"], "요약 화면에서 두 도구를 직접 켜고 끌 수 있어야 합니다.");
  const cards = { codex: element(), claude: element() };
  const snapshot = {
    hiddenProviders: [],
    providers: { codex: { authState: "authenticated" }, claude: { authState: "unauthenticated" } },
    codex: { connected: true, ageMs: 0, status: null, limits: {} },
    claude: { connected: true, ageMs: 1000, status: null, limits: {} },
    capture: { codexFreshnessMs: 600000, claudeFreshnessMs: 600000 },
    analytics: null,
    window: { alwaysOnTop: false, opacity: 0.96 },
  };
  let failWrite = false;
  let failSnapshot = false;
  let collections = 0;
  const events = {};
  const browserEvents = {};
  const timers = [];
  snapshot.monitoring = { enabled: true };
  const app = {
    snapshot: async () => { if (failSnapshot) throw new Error("snapshot failed"); return snapshot; },
    onPreferencesChanged: async () => {},
    setActivityMonitoring: async (enabled) => {
      if (failWrite) throw new Error("write failed");
      snapshot.monitoring.enabled = enabled;
      return snapshot.monitoring;
    },
    refreshSnapshot: async () => { collections++; return snapshot; },
    setProviderHidden: async (provider, hidden) => {
      if (failWrite) throw new Error("write failed");
      snapshot.hiddenProviders = snapshot.hiddenProviders.filter((name) => name !== provider);
      if (hidden) snapshot.hiddenProviders.push(provider);
      return snapshot.hiddenProviders;
    },
  };
  const document = {
    addEventListener: (event, handler) => { browserEvents[event] = handler; },
    getElementById: (id) => elements[id],
    querySelector: (selector) => cards[selector.match(/data-tool="(codex|claude)"/)[1]],
  };
  const context = {
    document, setInterval(fn) { timers.push(fn); }, clearInterval() {}, setTimeout, clearTimeout,
    window: {
      __TAURI__: { core: {}, event: { listen: async (name, handler) => { events[name] = handler; } } },
      addEventListener: (name, handler) => { browserEvents[name] = handler; },
      usageProviderView: require(path.join(ui, "provider-view.js")),
      usageStatusHealth: require(path.join(ui, "status-health.js")),
    },
  };
  vm.createContext(context);
  vm.runInContext(fs.readFileSync(path.join(ui, "bridge.js"), "utf8"), context);
  Object.assign(context.window.usageApp, app);
  vm.runInContext(fs.readFileSync(path.join(ui, "compact.js"), "utf8"), context);
  await new Promise((resolve) => setImmediate(resolve));
  assert.strictEqual(elements["show-codex"].checked, true);
  assert.strictEqual(elements["show-claude"].checked, true);
  assert.strictEqual(cards.claude.hidden, false);
  assert.strictEqual(elements["auto-refresh"].checked, true);
  snapshot.codex.limits.five_hour = { remaining_percent: 73 };
  snapshot.refresh = { state: "running", running: ["claude"] };
  await events["usage-changed"]();
  assert.strictEqual(elements["codex-five-hour"].textContent, "73%");
  assert.strictEqual(elements["claude-state"].textContent, "갱신 중");
  assert.strictEqual(elements.refresh.disabled, true);
  snapshot.refresh = { state: "partial", errors: { claude: "usage_unavailable" } };
  snapshot.codex.ageMs = 600001;
  await events["usage-changed"]();
  assert.strictEqual(elements["codex-state"].textContent, "이전 값");
  assert.strictEqual(elements["claude-state"].textContent, "갱신 실패");
  elements["auto-refresh"].checked = false;
  await elements["auto-refresh"].listeners.change();
  assert.strictEqual(snapshot.monitoring.enabled, false);
  await browserEvents.focus();
  await timers[0]();
  assert.strictEqual(collections, 0, "캐시 재표시가 CLI 수집을 실행하면 안 됩니다.");
  await elements.refresh.listeners.click();
  assert.strictEqual(collections, 1);
  document.hidden = true;
  snapshot.codex.limits.five_hour.remaining_percent = 64;
  await events["usage-changed"]();
  assert.strictEqual(elements["codex-five-hour"].textContent, "73%");
  document.hidden = false;
  await browserEvents.visibilitychange();
  assert.strictEqual(elements["codex-five-hour"].textContent, "64%");
  let resolveFirst;
  context.window.usageApp.snapshot = () => new Promise((resolve) => { resolveFirst = resolve; });
  const firstRead = events["usage-changed"]();
  let reads = 0;
  context.window.usageApp.snapshot = async () => { reads++; return app.snapshot(); };
  const burst = Array.from({ length: 10000 }, () => events["usage-changed"]());
  resolveFirst({ ...snapshot, codex: { ...snapshot.codex, limits: {} } });
  await Promise.all([firstRead, ...burst]);
  assert.strictEqual(reads, 1, "대기 중 변경 신호 10,000개는 후속 읽기 한 번으로 처리해야 합니다.");
  assert.strictEqual(collections, 1, "추가 CLI 실행이 없어야 합니다.");
  context.window.usageApp.snapshot = app.snapshot;
  assert.strictEqual(elements["codex-five-hour"].textContent, "64%");

  const now = Date.now();
  const { limitReading } = context.window.usageStatusHealth;
  const reading = (minutes) => limitReading({ remaining_percent: 0, resetAtMs: now + minutes * 60000 }, now);
  assert.strictEqual(reading(61).countdown, "1시간 1분 후 리셋");
  assert.strictEqual(reading(1440).countdown, "1일 0시간 후 리셋");
  assert.strictEqual(reading(0.2).countdown, "1분 후 리셋");
  assert.strictEqual(reading(0.2).percent, 0);
  assert.strictEqual(reading(0).percent, null);
  assert.strictEqual(limitReading({ remaining_percent: 101 }, now), null);
  snapshot.monitoring.enabled = true;
  snapshot.codex.status = { source: "codex_session", captured_at: new Date(now).toISOString() };
  snapshot.codex.ageMs = 100;
  snapshot.codex.limits = { weekly: { remaining_percent: 97, resetAtMs: now + 86400000 } };
  snapshot.analytics = {
    generatedAt: new Date(now).toISOString(),
    providers: { codex: { comparison: { todayTokens: 1234567 }, limits: {} } },
  };
  snapshot.refresh = { state: "partial", errors: { codex: "cli_approval_required" } };
  await events["usage-changed"]();
  assert.strictEqual(elements["codex-five-hour-row"].hidden, true);
  assert.strictEqual(elements["codex-monthly-row"].hidden, true);
  assert.strictEqual(elements["codex-weekly-row"].hidden, false);
  assert.strictEqual(elements["codex-weekly"].textContent, "97%");
  assert.strictEqual(elements["codex-today"].textContent, "오늘 1,234,567 토큰");
  assert.strictEqual(elements["codex-state"].textContent, "");
  assert.strictEqual(elements["codex-detail"].hidden, true);
  snapshot.codex.ageMs = 299999;
  await events["usage-changed"]();
  assert.strictEqual(elements["codex-state"].textContent, "");
  for (const age of [300000, 104 * 60 * 1000]) {
    snapshot.codex.ageMs = age;
    snapshot.codex.status.captured_at = new Date(now - age).toISOString();
    await timers[0]();
    assert.strictEqual(elements["codex-state"].textContent, "이전 값");
    assert.strictEqual(elements["codex-weekly"].textContent, "97%");
    assert.strictEqual(elements["codex-approval"].hidden, false);
    assert.strictEqual(cards.codex.dataset.old, "true");
  }
  elements["codex-toggle"].listeners.click();
  assert.strictEqual(elements["codex-detail"].hidden, false);
  assert.match(elements["codex-stamp"].textContent, /^마지막 수신 \d{2}\/\d{2} \d{2}:\d{2}$/);
  snapshot.refresh.errors.codex = "usage_unavailable";
  await events["usage-changed"]();
  assert.strictEqual(elements["codex-state"].textContent, "조회 실패 · 이전 값");
  snapshot.refresh.errors.codex = "cli_approval_required";
  snapshot.codex.ageMs = 0;
  snapshot.codex.status.captured_at = new Date(now).toISOString();
  await events["usage-changed"]();
  assert.strictEqual(elements["codex-state"].textContent, "");
  assert.strictEqual(elements["codex-detail"].hidden, false, "새 수신으로 열어둔 세부 정보가 닫히면 안 됩니다.");
  elements["codex-toggle"].listeners.click();
  assert.strictEqual(elements["codex-approval"].hidden, true);
  snapshot.analytics.providers.codex.comparison.todayTokens++;
  await timers[0]();
  assert.strictEqual(elements["codex-today"].textContent, "오늘 1,234,568 토큰");
  assert.strictEqual(elements["codex-weekly"].textContent, "97%");
  snapshot.codex.limits.weekly.resetAtMs = now - 1;
  snapshot.analytics.generatedAt = new Date(now - 86400000).toISOString();
  await events["usage-changed"]();
  assert.strictEqual(elements["codex-weekly-row"].hidden, true);
  assert.strictEqual(elements["codex-state"].textContent, "수신 대기");
  assert.strictEqual(elements["codex-weekly-bar"].hidden, true);
  assert.strictEqual(elements["codex-weekly"].textContent, "—");
  assert.strictEqual(elements["codex-today"].hidden, true);
  assert.strictEqual(elements["codex-approval"].hidden, false);
  assert(!elements["codex-decision-action"].textContent.includes("새로고침"));
  snapshot.codex.limits = { monthly: { remaining_percent: 0 } };
  await events["usage-changed"]();
  assert.strictEqual(elements["codex-monthly-row"].hidden, false);
  assert.strictEqual(elements["codex-monthly"].textContent, "0%");
  assert.strictEqual(collections, 1);
  snapshot.monitoring.enabled = false;

  elements["show-claude"].checked = false;
  await elements["show-claude"].listeners.change();
  assert.deepStrictEqual(snapshot.hiddenProviders, ["claude"]);
  assert.strictEqual(cards.claude.hidden, true, "Claude를 끄면 요약 카드가 즉시 사라져야 합니다.");
  assert.strictEqual(cards.codex.hidden, false);
  assert.strictEqual(elements.meters.dataset.providerCount, "1");

  elements["show-claude"].checked = true;
  await elements["show-claude"].listeners.change();
  assert.deepStrictEqual(snapshot.hiddenProviders, []);
  assert.strictEqual(cards.claude.hidden, false, "다시 켜면 저장된 Claude 사용량이 돌아와야 합니다.");

  failWrite = true;
  elements["auto-refresh"].checked = true;
  await elements["auto-refresh"].listeners.change();
  assert.strictEqual(elements["auto-refresh"].checked, false);
  assert.strictEqual(elements["auto-refresh"].disabled, false);
  elements["show-claude"].checked = false;
  await elements["show-claude"].listeners.change();
  assert.strictEqual(elements["show-claude"].checked, true, "저장 실패 시 실제 설정으로 되돌려야 합니다.");
  assert.strictEqual(cards.claude.hidden, false);
  assert(elements["provider-visibility-message"].textContent, "저장 실패를 알려야 합니다.");
  failSnapshot = true;
  elements["show-claude"].checked = false;
  await elements["show-claude"].listeners.change();
  assert.strictEqual(elements["show-claude"].checked, true, "상태 확인까지 실패해도 선택을 되돌려야 합니다.");
  assert.strictEqual(elements["show-claude"].disabled, false);
  failSnapshot = false;

  function classes() {
    const values = new Set();
    return {
      toggle(name, enabled) { if (enabled) values.add(name); else values.delete(name); },
      contains(name) { return values.has(name); },
    };
  }
  const taskbarElements = Object.fromEntries([
    "usage", "codex-icon", "claude-icon", "codex-entry", "claude-entry",
    "codex-value", "claude-value", "empty-value",
  ].map((id) => [id, element()]));
  for (const [id, item] of Object.entries(taskbarElements)) {
    item.id = id;
    item.classList = classes();
    item.toggleAttribute = (name, enabled) => { item[name] = enabled; };
  }
  const body = { classList: classes(), order: [], appendChild(item) { this.order.push(item.id); } };
  let usage = { providers: [
    { provider: "codex", percent: 22, stale: false, tooltip: "Codex" },
    { provider: "claude", percent: 5, stale: false, tooltip: "Claude" },
  ], light: true };
  let preferencesChanged, usageChanged;
  const taskbarContext = {
    document: {
      getElementById: (id) => taskbarElements[id],
      body,
    },
    window: { __TAURI__: {
      core: { invoke: async () => usage },
      event: { listen: async (name, callback) => {
        if (name === "usage-changed") usageChanged = callback;
        if (name === "usage-preferences-changed") preferencesChanged = callback;
      } },
    } },
    setInterval() {},
  };
  vm.runInNewContext(fs.readFileSync(path.join(ui, "taskbar.js"), "utf8"), taskbarContext);
  await new Promise((resolve) => setImmediate(resolve));
  assert.strictEqual(taskbarElements["codex-value"].textContent, "22%");
  assert.strictEqual(taskbarElements["claude-value"].textContent, "5%");
  assert.strictEqual(taskbarElements["codex-entry"].hidden, false);
  assert.strictEqual(taskbarElements["claude-entry"].hidden, false);
  assert.strictEqual(body.classList.contains("dual"), true);
  assert.strictEqual(taskbarElements["claude-value"].classList.contains("critical"), true);
  assert.strictEqual(taskbarElements["codex-value"].classList.contains("critical"), false);
  usage.providers[0].percent = 21;
  await usageChanged();
  assert.strictEqual(taskbarElements["codex-value"].textContent, "21%");
  for (const [percent, expected] of [[16, null], [15, "caution"], [11, "caution"], [10, "warning"], [6, "warning"], [5, "critical"], [0, "critical"]]) {
    usage = { providers: [{ provider: "codex", percent, stale: false, tooltip: "Codex" }], light: true };
    await preferencesChanged();
    for (const level of ["caution", "warning", "critical"]) {
      assert.strictEqual(taskbarElements["codex-value"].classList.contains(level), level === expected);
    }
  }
  usage = { providers: [{ provider: "codex", percent: 100, stale: false, tooltip: "Codex" }], light: false };
  await preferencesChanged();
  assert.strictEqual(taskbarElements["codex-value"].textContent, "100%");
  assert.strictEqual(taskbarElements["codex-entry"].hidden, false);
  assert.strictEqual(taskbarElements["claude-entry"].hidden, true);
  assert.strictEqual(body.classList.contains("dual"), false);
  usage = { providers: [
    { provider: "claude", percent: null, stale: true, tooltip: "Claude" },
    { provider: "codex", percent: 10, stale: true, tooltip: "Codex" },
  ], light: false };
  await preferencesChanged();
  assert.strictEqual(taskbarElements["claude-value"].textContent, "--%");
  assert.strictEqual(taskbarElements["codex-value"].classList.contains("stale"), true);
  assert.strictEqual(taskbarElements["codex-value"].classList.contains("warning"), false);
  assert.deepStrictEqual(body.order.slice(-2), ["claude-entry", "codex-entry"]);
  usage = { providers: [], light: true };
  await preferencesChanged();
  assert.strictEqual(taskbarElements["empty-value"].hidden, false);
  assert.strictEqual(taskbarElements["codex-entry"].hidden, true);
  assert.strictEqual(taskbarElements["claude-entry"].hidden, true);
  process.stdout.write("Provider visibility behavior passed.\n");
}

main().catch((error) => { console.error(error); process.exitCode = 1; });
