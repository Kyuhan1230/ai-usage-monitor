"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const root = path.join(__dirname, "..");
const source = fs.readFileSync(path.join(root, "src/ui/taskbar-motion.js"), "utf8");
for (const [dpi, hz] of [[1, 60], [1.25, 90], [1.5, 120], [2, 144]]) {
  const media = { matches: false };
  let pending = null, time = 0, area, outline, resize;
  const requests = [];
  const ctx = {
    innerWidth: 456, innerHeight: 394 + Math.round(40 / dpi), devicePixelRatio: dpi,
    matchMedia: () => media, performance: { now: () => time },
    window: { addEventListener(name, fn) { if (name === "resize") resize = fn; } },
    requestAnimationFrame(fn) {
      assert.equal(pending, null, "There should only be one frame loop");
      pending = fn;
      return 1;
    },
  };
  vm.runInNewContext(source, ctx);
  const element = () => ({ style: { setProperty(name, value) { this[name] = value; } } });
  const meter = element(), number = element(), panel = element(), providers = element();
  const motion = ctx.createTaskbarMotion({
    root: meter, number, panel, providers, arrow: element(), suffix: element(), mark: element(), trigger: element(), amount: { offsetWidth: 84 },
    shape: { setAttribute(_, d) { outline = d; } },
    setRegion: async (rects) => {
      area = rects;
      requests.push(rects);
      for (const [x, y, end, bottom] of rects) {
        assert(x >= 0 && x < end && end <= Math.round(ctx.innerWidth * dpi));
        assert(y >= 0 && y < bottom && bottom <= Math.round(ctx.innerHeight * dpi));
      }
    },
  });
  function tick(frames, rate = 120) {
    while (frames-- > 0 && pending) {
      const fn = pending;
      pending = null;
      fn(time += 1000 / rate);
      assert(!/NaN|Infinity/.test(outline + number.style.transform));
      assert(panel.style.opacity >= 0 && panel.style.opacity <= 1);
    }
  }
  const closed = number.style.transform;
  const slot = JSON.stringify(area);
  assert.equal(area.length, 1);
  assert.equal(area[0][2] - area[0][0], 104);
  assert.equal(area[0][0] + 52, 456 * dpi - 58, "The chip should cover the original reading");
  assert.equal(area[0][1], Math.round(394 * dpi + 2));
  motion.expand(true);
  tick(8);
  const middle = number.style.transform;
  assert.notEqual(middle, closed);
  motion.expand(false);
  assert.equal(number.style.transform, middle, "Reversal starts at the current glyph position");
  tick(4);
  motion.expand(true);
  tick(120);
  assert.equal(pending, null);
  assert.equal(area.length, 2);
  assert.equal(requests.length, 2, "Do not dispatch a native region command on every animation frame");
  assert.equal(number.style.transform, "translate3d(132px,56px,0) scale(1)");
  assert.equal(area[0][0], Math.round(106 * dpi), "Single-provider mode must release the left column");
  motion.showProviders(true);
  assert.equal(area[0][0], Math.round(2 * dpi));
  tick(9);
  const partial = providers.style.opacity;
  assert(partial > 0 && partial < 1);
  motion.showProviders(false);
  assert.equal(providers.style.opacity, partial, "A change of direction cannot jump the active rail");
  tick(120);
  assert.equal(area[0][0], Math.round(106 * dpi));
  assert.equal(requests.length, 4);
  motion.showProviders(true);
  tick(120);
  assert.equal(providers.style.opacity, 1);
  assert.equal(number.style.transform, "translate3d(132px,56px,0) scale(1)", "The heading stays put");
  motion.expand(false);
  motion.showProviders(false);
  tick(120);
  assert.equal(pending, null);
  assert.equal(number.style.transform, closed);
  assert.equal(JSON.stringify(area), slot, "Transparent space must go back to the desktop");
  // Use a synthetic frame clock. No assumptions about the test host's GPU.
  for (const expand of [true, false]) {
    const start = time;
    motion.expand(expand);
    tick(hz, hz);
    assert.equal(pending, null, "The animation must stop scheduling frames at rest");
    assert.equal(panel.style.opacity, Number(expand));
    const ms = Math.round(time - start);
    assert(ms >= 200 && ms <= (expand ? 300 : 267), "Unexpected settling time " + ms);
    console.log(hz + "Hz " + (expand ? "open " : "close ") + ms + "ms");
  }
  motion.expand(true);
  tick(3);
  tick(1, .5);
  assert.equal(pending, null, "A slow or suspended frame should settle without replay");
  motion.expand(false);
  tick(120);
  media.matches = true;
  motion.expand(true);
  assert.equal(panel.style.opacity, 1);
  assert.equal(pending, null);
  motion.showProviders(true);
  assert.equal(providers.style.opacity, 1);
  assert.equal(pending, null);
  ctx.innerHeight -= 6;
  resize();
  motion.expand(false);
  assert.equal(panel.style.opacity, 0);
  assert.equal(area[0][3], Math.round(ctx.innerHeight * dpi - 2));
}
console.log("PASS taskbar glyph travel, native click-through bounds, DPI changes and reduced motion");

const data = require("../src/ui/taskbar-data");
const now = Date.UTC(2027, 0, 2, 1, 10);
const local = {
  codex: { connected: true, ageMs: 1000, limits: {
    weekly: { remaining_percent: 72, resets_at: now / 1000 + 3600 },
  } },
  claude: { connected: true, ageMs: 1000, limits: {
    five_hour: { remaining_percent: 11 }, seven_day: { remaining_percent: 35 },
  } },
  analytics: { providers: { codex: { limits: { weekly: {
    remainingPercent: 72, resetAt: new Date(now + 3600000).toISOString(),
    depletionRatePercentPerHour: 1.2, forecastStatus: "safe",
  } } } } },
};
const csv = data.cursorTotals('\uFEFF"Model","Total Tokens",Date\r\n"a, b","1,212",2027-01-01\r\n"c""d",0,2027-01-02\n');
assert.deepEqual(csv, { tokens: 1212, count: 2 });
for (const bad of [
  "Date,Tokens\nx,5", "Total Tokens\n", "Total Tokens,Total Tokens\n12,13", 'Total Tokens\n"123',
  "Total Tokens\n-1", "Total Tokens\n=1+1", 'Total Tokens\n"7,8"', "Total Tokens\n9007199254740991\n1",
  "Total Tokens,Date\n32,x\n4", "Total Tokens\n612\nno",
]) assert.throws(() => data.cursorTotals(bad), /Invalid/);

const manual = { remaining: 0, updatedAt: now, csv };
assert.deepEqual(data.preferences({ selected: "cursor", cursor: { ...manual, filename: "private" }, demo: true }),
  { selected: "cursor", cursor: manual }, "Never retain example state, file names or raw CSV");
for (const invalid of [NaN, -1, 101, 12.3, "91", undefined]) {
  assert.equal(data.preferences({ cursor: { remaining: invalid, updatedAt: now } }).cursor, null);
}
assert.equal(data.preferences({ cursor: { csv, updatedAt: now } }).cursor.remaining, null);
assert.equal(data.preferences({ selected: "demo" }).selected, null);
const withUsage = { ...local, analytics: { usage: { rows: [
  { provider: "codex", totalTokens: 5, date: "2027-01-02", estimatedUsd: .02 },
  { provider: "codex", totalTokens: 7, date: "2027-01-02", estimatedUsd: null },
  { provider: "claude", totalTokens: 13, date: "2027-01-02", estimatedUsd: .01 },
  { provider: "codex", totalTokens: 15, date: "2027-01-03", estimatedUsd: .04 },
] } } };
const today = data.view(withUsage, null, null, false, now);
assert.deepEqual(today.map(r => [r.tokens, r.cost]), [[12, null], [13, .01]]);
assert.equal(data.view(withUsage, null, null, false, Date.UTC(2027, 0, 2, 15))[0].tokens, 15);
assert.equal(data.view({providers:{codex:{authState:"authenticated"}}}, null, null, false, now)[0].warning, "missing");
const rows = data.view(local, manual, null, false, now);
assert.deepEqual(rows.map((row) => row.name), ["Codex", "Claude Code", "Cursor"]);
assert.deepEqual(rows.map((row) => row.remaining), [72, 11, 0]);
assert.equal(rows[0].rate, 1.2);
assert.equal(rows[2].rate, undefined);
assert.equal(rows[2].cost, undefined);
assert.equal(data.view(local, manual, null, true, now)[2].warning, "", "Reading a snapshot is independent of manual data");
assert.equal(data.view(local, manual, null, true, now)[0].warning, "failed");
const expired = data.view(local, manual, null, false, now + 86400000);
assert.equal(expired[0].warning, "stale");
assert.equal(expired[0].rate, null);
assert.equal(expired[2].warning, "stale");
const hidden = { ...local, hiddenProviders: ["claude"] };
assert.deepEqual(data.view(hidden, null, null, false, now).map((r) => r.id), ["codex"]);
assert.deepEqual(data.view(hidden, manual, now, true, now), data.view(undefined, null, now, false, now));
assert.deepEqual(data.view(hidden, manual, now, true, now).map((r) => r.remaining), [83, 37, 64]);
assert.deepEqual(data.view(hidden, manual, null, false, now).map((r) => r.remaining), [72, 0]);
assert.deepEqual(data.view(undefined, null, null, false, now), []);
console.log("PASS three-provider selection, isolated examples, freshness, manual Cursor and CSV validation");

const pools = [
  { kind: "cursor_native", name: "SpaceX Models", remaining: 15 },
  { kind: "cursor_other", name: "Other Models", remaining: 0 },
];
const linked = data.cursorReading({ pools, reset: "01/13", account: "discard" }, now);
assert.deepEqual(data.cursorReading(JSON.parse(JSON.stringify(linked))), linked);
assert.equal(linked.account, undefined);
for (const invalid of [
  [], [null], [pools[0], pools[0]], [{ ...pools[0], remaining: 101 }],
  [{ ...pools[0], name: "Context" }], [{ ...pools[1], kind: "unknown" }],
]) assert.equal(data.cursorReading({ pools: invalid }, now), null);
const selected = data.view(local, manual, null, false, now, { cursor: "cursor_other", claude: "seven_day" }, linked);
assert.deepEqual(selected[1].quotas.map((q) => q.remaining), [11, 35]);
assert.equal(selected[1].remaining, 35);
assert.equal(selected[2].remaining, 0);
assert.equal(selected[2].label, "Other Models");
assert.equal(selected[2].manual, undefined);
assert.equal(selected[2].reset, "01/13");
assert.equal(data.view(local, manual, null, false, now + 600001, {}, linked)[2].warning, "stale");
assert.equal(data.view(local, manual, null, false, now, { claude: "monthly" })[1].remaining, 11);
assert.equal(data.view(local, manual, now, false, now, {}, linked)[2].remaining, 64);
console.log("PASS Cursor pool validation, zero remaining, quota selection, stale cache, preview isolation");

const started = new Date(2027, 0, 2, 11).getTime();
const plan = data.cursorReading({ pools, reset: "01/13" }, started);
const ownChat = { source: "chat", pools: [{ ...pools[0], remaining: 14 }] };
const otherChat = { source: "chat", pools: [pools[1]] };
const own = data.cursorReading(ownChat, started + 670000, plan);
assert.deepEqual(own.pools.map(q => [q.remaining, q.source, q.updatedAt]), [
  [14, "chat", started + 670000], [0, "plan", started],
]);
const fromCache = data.cursorReading(JSON.parse(JSON.stringify(own)));
assert.deepEqual(fromCache, own, "Restart must not refresh the last observed time of either pool");
const saved = data.view(local, null, null, false, started + 680000, {cursor: "cursor_other"}, fromCache).at(-1);
assert.equal(saved.updatedAt, started);
assert.equal(saved.warning, "stale");
assert.equal(saved.quotas[0].warning, "");
assert.equal(saved.quotas[1].cached, true);
const switched = data.cursorReading(otherChat, started + 710000, fromCache);
assert.deepEqual(switched.pools.map(q => [q.kind, q.remaining, q.updatedAt]), [
  ["cursor_native", 14, started + 670000], ["cursor_other", 0, started + 710000],
]);
assert.equal(switched.reset, "01/13");
assert.equal(data.cursorReading({ ...ownChat, pools }, started + 720000, switched), null);
assert.equal(data.cursorReading(null, started + 720000, switched), null);
const resetDay = data.cursorReading(ownChat, new Date(2027, 0, 13, 1).getTime(), switched);
assert.equal(resetDay.pools.length, 1, "Do not carry the previous cycle's other quota across the reset");
assert.equal(resetDay.reset, "");
const fresh = data.cursorReading(otherChat, started);
assert.equal(fresh.pools.length, 1);
assert.equal(fresh.pools[0].kind, "cursor_other");
assert.equal(data.cursorReading(ownChat, started + 86400001, fresh).pools.length, 1);
console.log("PASS independent Cursor toolbar readings, separate timestamps, persistence and reset rollover");
