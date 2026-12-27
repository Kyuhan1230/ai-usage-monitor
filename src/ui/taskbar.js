"use strict";
const entries = {
  codex: { root: document.getElementById("codex-entry"), value: document.getElementById("codex-value") },
  claude: { root: document.getElementById("claude-entry"), value: document.getElementById("claude-value") },
};
const emptyValue = document.getElementById("empty-value");

function renderValue(label, percent, stale) {
  label.textContent = percent == null ? "--%" : `${percent}%`;
  label.classList.toggle("stale", stale);
  label.classList.toggle("caution", !stale && percent != null && percent > 10 && percent <= 15);
  label.classList.toggle("warning", !stale && percent != null && percent > 5 && percent <= 10);
  label.classList.toggle("critical", !stale && percent != null && percent <= 5);
}

let requestId = 0;
let lastView = null;
async function refresh() {
  const id = ++requestId;
  try {
    const usage = await window.__TAURI__.core.invoke("taskbar_usage");
    if (id !== requestId) return;
    const view = JSON.stringify([usage.providers, usage.light]);
    if (view === lastView) return;
    const visible = usage.providers.filter((item) => entries[item.provider]);
    for (const [provider, entry] of Object.entries(entries)) {
      const item = visible.find((candidate) => candidate.provider === provider);
      entry.root.hidden = !item;
      if (item) {
        renderValue(entry.value, item.percent, item.stale);
        entry.root.title = item.tooltip;
      }
    }
    for (const item of visible) document.body.appendChild(entries[item.provider].root);
    emptyValue.hidden = visible.length > 0;
    document.body.classList.toggle("dual", visible.length === 2);
    document.body.classList.toggle("dark", !usage.light);
    lastView = view;
  } catch (_) {
    if (id !== requestId) return;
    lastView = null;
    for (const entry of Object.values(entries)) {
      if (!entry.root.hidden) renderValue(entry.value, null, false);
    }
  }
}
refresh();
window.__TAURI__.event.listen("usage-changed", refresh).catch(() => {});
window.__TAURI__.event.listen("usage-preferences-changed", refresh).catch(() => {});
setInterval(refresh, 30000);
