"use strict";

(function expose(root, factory) {
  if (typeof module === "object" && module.exports) module.exports = factory(require("./provider-view"));
  else root.taskbarData = factory(root.usageProviderView);
}(globalThis, ({ activeProviders, providerPresentation }) => {
  const key = "ai-usage-monitor-taskbar-v1";
  const day = 86400000;

  function preferences(raw) {
    const selected = ["codex", "claude", "cursor"].includes(raw?.selected) ? raw.selected : null;
    const input = raw?.cursor;
    const valid = (n) => Number.isSafeInteger(n) && n >= 0;
    const remaining = valid(input?.remaining) && input.remaining <= 100 ? input.remaining : null;
    const csv = valid(input?.csv?.tokens) && valid(input.csv.count) && input.csv.count > 0
      ? { tokens: input.csv.tokens, count: input.csv.count } : null;
    const cursor = valid(input?.updatedAt) && input.updatedAt < 8640000000000000 && (csv || remaining !== null)
      ? { remaining, csv, updatedAt: input.updatedAt } : null;
    return { selected, cursor };
  }

  // Only aggregate Total Tokens. Neither the file nor per-request details
  // are stored. A token count says nothing about a subscription percentage.
  function cursorTotals(text) {
    const invalid = () => { throw new Error("Invalid Cursor usage CSV"); };
    let column, width, count = 0, tokens = 0;
    for (const line of text.replace(/^\uFEFF/, "").split(/\r?\n/)) {
      if (!line.trim()) continue;
      const cells = [];
      const field = /(?:"((?:[^"]|"")*)"|([^",]*))(?:,|$)/y;
      do {
        const match = field.exec(line);
        if (!match) invalid();
        cells.push((match[1] ?? match[2]).trim());
        if (!match[0].endsWith(",")) break;
      } while (field.lastIndex <= line.length);
      if (column === undefined) {
        const names = cells.map((name) => name.toLowerCase());
        column = names.indexOf("total tokens");
        if (column < 0 || names.lastIndexOf("total tokens") !== column) invalid();
        width = names.length;
        continue;
      }
      const value = cells[column];
      if (cells.length !== width || !/^(?:\d+|\d{1,3}(?:,\d{3})+)$/.test(value)) invalid();
      tokens += Number(value.replaceAll(",", ""));
      if (!Number.isSafeInteger(tokens)) invalid();
      count++;
    }
    if (!count) invalid();
    return { tokens, count };
  }

  function sameCycle(previous, now) {
    if (!previous || now < previous.updatedAt || now - previous.updatedAt > 31 * day) return false;
    if (!previous.reset) return now - previous.updatedAt < day;
    const [month, date] = previous.reset.split("/").map(Number);
    const start = new Date(previous.updatedAt);
    const reset = new Date(start.getFullYear(), month - 1, date);
    if (reset.getMonth() !== month - 1 || reset.getDate() !== date) return false;
    if (reset < start && start.getMonth() === 11 && month === 1) reset.setFullYear(start.getFullYear() + 1);
    // The app only supplies a calendar day, not a reset hour.
    return now < reset.getTime();
  }

  // The chat toolbar reports only its selected model's allowance. Never
  // advance the other pool's timestamp or add the percentages together.
  function cursorReading(raw, updatedAt = raw?.updatedAt, previous = null) {
    if (!Number.isSafeInteger(updatedAt) || updatedAt <= 0 || updatedAt >= 8640000000000000
        || !Array.isArray(raw?.pools) || !raw.pools.length || raw.pools.length > 2) return null;
    const validNames = {
      cursor_native: ["SpaceX Models", "Cursor Models", "Auto + Composer"],
      cursor_other: ["Other Models", "API Models"],
    };
    const chat = raw.source === "chat";
    if (chat && raw.pools.length !== 1) return null;
    const pools = [];
    for (const item of raw.pools) {
      const label = item?.label ?? item?.name;
      if (!Object.hasOwn(validNames, item?.kind) || !validNames[item.kind].includes(label)
          || !Number.isInteger(item.remaining) || item.remaining < 0 || item.remaining > 100
          || pools.some((pool) => pool.kind === item.kind)) return null;
      const time = item.updatedAt ?? updatedAt;
      if (!Number.isSafeInteger(time) || time <= 0 || time > updatedAt) return null;
      pools.push({ kind: item.kind, label, remaining: item.remaining, updatedAt: time,
        source: chat || item.source === "chat" ? "chat" : "plan" });
    }
    let reset = typeof raw.reset === "string" && /^(0[1-9]|1[0-2])\/(0[1-9]|[12]\d|3[01])$/.test(raw.reset) ? raw.reset : "";
    if (chat && sameCycle(previous, updatedAt)) {
      reset = previous.reset;
      for (const prior of previous.pools) {
        if (prior.kind === pools[0].kind) pools[0].label = prior.label;
        else if (reset || updatedAt - prior.updatedAt < day) pools.push(prior);
      }
    }
    pools.sort((a, b) => Number(a.kind === "cursor_other") - Number(b.kind === "cursor_other"));
    return { pools, reset, updatedAt };
  }

  function level(row, failed = false) {
    if (!row || failed || row.warning || row.remaining == null) return "stale";
    if (row.remaining <= 5) return "critical";
    if (row.remaining <= 10) return "warning";
    if (row.remaining <= 15) return "caution";
    return "normal";
  }

  // Multiple tool/period switches share the same immutable analytics report.
  // Scan its rows only once per Korean calendar date.
  const daily = new WeakMap();
  function totals(report, now) {
    const records = report?.usage?.rows;
    if (!Array.isArray(records)) return {};
    const date = new Date(now + 9 * 3600000).toISOString().slice(0, 10);
    const cached = daily.get(report);
    if (cached?.date === date) return cached.values;
    const values = {};
    for (const row of records) {
      if (row?.date !== date || !["codex", "claude"].includes(row.provider)
          || !Number.isFinite(row.totalTokens) || row.totalTokens < 0) continue;
      const data = values[row.provider] ??= { tokens: 0, cost: 0 };
      data.tokens += row.totalTokens;
      data.cost = data.cost !== null && Number.isFinite(row.estimatedUsd) && row.estimatedUsd >= 0
        ? data.cost + row.estimatedUsd : null;
    }
    daily.set(report, { date, values });
    return values;
  }

  function statusWarning(snapshot, id) {
    const { ageMs, status, connected } = snapshot[id] || {};
    const stale = !Number.isFinite(ageMs) || ageMs > (snapshot.capture?.[id + "FreshnessMs"] ?? 600000);
    // A live reading from the installed monitor can supersede the last
    // manual refresh in this window. Unknown timestamps cannot clear errors.
    const recovered = connected && status?.parse_status === "ok"
      && Date.parse(status.captured_at) > Date.parse(snapshot.refresh?.completedAt);
    const failed = Boolean(status?.last_failed_status || (!recovered && snapshot.refresh?.errors?.[id]));
    const degraded = providerPresentation(snapshot, id).degraded;
    return degraded ? "auth" : failed ? "failed" : stale ? "stale" : "";
  }

  function quota(snapshot, id, kind, status, now) {
    const limit = snapshot[id]?.limits?.[kind];
    const left = limit?.remaining_percent;
    if (!snapshot[id]?.connected || !Number.isFinite(left) || left < 0 || left > 100) return null;
    const remaining = Math.round(left);
    const analysis = snapshot.analytics?.providers?.[id]?.limits?.[kind];
    const same = analysis?.remainingPercent === remaining
      && (!limit.resets_at || Date.parse(analysis.resetAt) === limit.resets_at * 1000);
    const resetAt = limit.resets_at ? limit.resets_at * 1000 : same ? Date.parse(analysis.resetAt) : NaN;
    const reset = typeof limit.reset_text === "string" ? limit.reset_text.replace(/^resets?\s+/i, "") : "";
    const warning = status || (resetAt <= now ? "stale" : "");
    return {
      kind, remaining, reset, resetAt, warning,
      forecast: !warning && same && remaining > 0 ? analysis.forecastStatus : null,
      rate: !warning && same ? analysis.depletionRatePercentPerHour : null,
    };
  }

  function withQuota(row, preferred) {
    const current = row.quotas?.find((item) => item.kind === preferred)
      || row.quotas?.find((item) => item.kind === row.kind) || row.quotas?.[0];
    return { ...row, ...current };
  }

  // The preview is a whole, ephemeral dataset. It cannot supply missing
  // fields to an account, or inherit actual forecasts or token counts.
  function examples(start) {
    const hour = 3600000;
    return [
      { id: "codex", name: "Codex", kind: "weekly", tokens: 2320000, cost: 4.38, quotas: [
        { kind: "five_hour", remaining: 92, forecast: "safe", resetAt: start + 2.8 * hour, rate: 3.2 },
        { kind: "weekly", remaining: 83, forecast: "safe", resetAt: start + 4 * day, rate: 0.28 },
      ] },
      { id: "claude", name: "Claude Code", tokens: 846000, cost: 2.71, quotas: [
        { kind: "five_hour", remaining: 37, forecast: "risk", resetAt: start + 2.5 * hour, rate: 18.6 },
        { kind: "seven_day", remaining: 71, forecast: "safe", resetAt: start + 3 * day, rate: 0.65 },
      ] },
      { id: "cursor", name: "Cursor", linked: true, reset: "01/13", updatedAt: start - 2 * 60000,
        quotas: [{ kind: "cursor_native", label: "SpaceX Models", remaining: 64 },
          { kind: "cursor_other", label: "Other Models", remaining: 28 }] },
    ];
  }

  function view(snapshot, cursor, previewStart, failed, now = Date.now(), scopes = {}, linked = null) {
    if (previewStart != null) return examples(previewStart).map((row) => withQuota(row, scopes[row.id]));
    const report = snapshot?.analytics;
    const dailyUsage = totals(report, now);
    const truncated = report?.usageRowCount > report?.usage?.rows?.length;
    const rows = activeProviders(snapshot).map((id) => {
      const kinds = id === "codex" ? ["five_hour", "weekly", "monthly"] : ["five_hour", "seven_day"];
      const warning = failed ? "failed" : statusWarning(snapshot, id);
      const quotas = kinds.map((kind) => quota(snapshot, id, kind, warning, now)).filter(Boolean);
      const limiting = quotas.reduce((min, q) => !min || q.remaining < min.remaining ? q : min, null);
      return withQuota({
        id, name: id === "claude" ? "Claude Code" : "Codex", kind: limiting?.kind,
        remaining: null, warning: failed ? "failed" : "missing", ...dailyUsage[id],
        ageMs: snapshot[id]?.ageMs, quotas, truncated,
      }, scopes[id]);
    });
    if (linked) {
      const quotas = linked.pools.map((pool) => {
        const ageMs = now - pool.updatedAt;
        return { ...pool, ageMs, cached: pool.updatedAt !== linked.updatedAt,
          warning: ageMs < 0 || ageMs >= 600000 ? "stale" : "" };
      });
      rows.push(withQuota({
        id: "cursor", name: "Cursor", linked: true, quotas, reset: linked.reset,
      }, scopes.cursor));
    } else if (cursor) {
      const age = now - cursor.updatedAt;
      rows.push({
        id: "cursor", name: "Cursor", manual: true, ...cursor, ageMs: age,
        warning: age < 0 || age >= day ? "stale" : "",
      });
    }
    return rows;
  }

  return { key, level, preferences, cursorTotals, cursorReading, view };
}));
