"use strict";

// 로컬 집계 결과만 표시하며 원본 세션 본문은 다루지 않는다.

const { detailProviders } = window.usageProviderView;
const PROVIDER_LABELS = { codex: "Codex", claude: "Claude" };

let allRows = [];
let selectedProvider = "all";
let sortField = "date";
let ascending = false;
const english = window.usageLanguage.readLanguage() === "en";
const localDay = new Intl.DateTimeFormat("en-CA", {timeZone:"Asia/Seoul"});
let lastRows = "";
let lastProviders = "";
let latestSnapshot = null;
const numberFormat = new Intl.NumberFormat(window.usageLanguage.locale());

function formatNumber(value) {
  return numberFormat.format(Number(value || 0));
}

function cell(text, className = "") {
  const element = document.createElement("td");
  element.textContent = text;
  element.className = className;
  return element;
}

function renderRows() {
  const body = document.getElementById("rows");
  const days = Number(document.getElementById("period").value);
  const today = Date.now();
  const first = days ? localDay.format(today - (days - 1) * 86400000) : "";
  const last = localDay.format(today);
  const rows = allRows.filter(row =>
    (selectedProvider === "all" || row.provider === selectedProvider) &&
    (!days || (row.date >= first && row.date <= last)));
  rows.sort((a,b) => {
    const delta = sortField === "date" ? a.date.localeCompare(b.date) : a.totalTokens - b.totalTokens;
    return (ascending ? delta : -delta) || b.totalTokens - a.totalTokens;
  });
  const fragment = document.createDocumentFragment();
  const total = rows.reduce((n, row) => n + Number(row.totalTokens || 0), 0);
  const limited = allRows.length >= 500;
  document.getElementById("summary").textContent = english
    ? formatNumber(total) + " tokens across " + rows.length + " rows" + (limited ? " · latest 500 rows only" : "")
    : formatNumber(total) + " 토큰 · " + rows.length + "건" + (limited ? " · 최근 500건 기준" : "");
  for (const row of rows) {
    const tableRow = document.createElement("tr");
    tableRow.dataset.literal = "";
    const cost = Number.isFinite(row.estimatedUsd) ? `$${row.estimatedUsd.toFixed(4)}` : "--";
    tableRow.append(
      cell(row.date),
      cell(PROVIDER_LABELS[row.provider] || row.provider),
      cell(row.model, "model"),
      cell(formatNumber(row.totalTokens), "number"),
      cell(formatNumber(row.inputTokens), "number"),
      cell(formatNumber(row.cachedInputTokens), "number"),
      cell(formatNumber(row.cacheCreationInputTokens), "number"),
      cell(formatNumber(row.outputTokens), "number"),
      cell(cost, "number"),
    );
    fragment.appendChild(tableRow);
  }
  body.replaceChildren(fragment);
  document.getElementById("empty").hidden = rows.length > 0;
}

function renderFilters(snapshot) {
  const toolbar = document.querySelector(".toolbar");
  const providers = detailProviders(snapshot);
  if (providers.length <= 1) {
    selectedProvider = providers[0] || "all";
    toolbar.hidden = true;
    toolbar.replaceChildren();
    return;
  }

  if (selectedProvider !== "all" && !providers.includes(selectedProvider)) {
    selectedProvider = "all";
  }
  toolbar.hidden = false;
  toolbar.replaceChildren();
  for (const provider of ["all", ...providers]) {
    const button = document.createElement("button");
    button.className = `filter${provider === selectedProvider ? " is-active" : ""}`;
    button.type = "button";
    button.dataset.provider = provider;
    button.setAttribute("aria-pressed", String(provider === selectedProvider));
    button.textContent = provider === "all" ? "전체" : PROVIDER_LABELS[provider];
    button.addEventListener("click", () => {
      selectedProvider = provider;
      for (const filter of toolbar.children) {
        const active = filter.dataset.provider === selectedProvider;
        filter.classList.toggle("is-active",active);
        filter.setAttribute("aria-pressed",String(active));
      }
      if (!document.getElementById("models-view").hidden) renderRows();
      window.usageProjects.update(selectedProvider, latestSnapshot);
    });
    toolbar.appendChild(button);
  }
}

// Don't rebuild a hidden table or replace focused filters on each token event.
document.getElementById("show-models").addEventListener("click", renderRows);
document.getElementById("period").addEventListener("change", () => {
  if (!document.getElementById("models-view").hidden) renderRows();
});
for (const button of document.querySelectorAll("th [data-sort]")) {
  button.addEventListener("click", () => {
    ascending = button.dataset.sort === sortField && !ascending;
    sortField = button.dataset.sort;
    document.querySelector("th[aria-sort]")?.removeAttribute("aria-sort");
    button.parentElement.setAttribute("aria-sort", ascending ? "ascending" : "descending");
    renderRows();
  });
}
function render(snapshot) {
  latestSnapshot = snapshot;
  const analytics = snapshot.analytics;
  const providers = detailProviders(snapshot);
  const members = providers.join(",");
  if (lastProviders !== members || !lastRows) {
    renderFilters(snapshot);
    lastProviders = members;
    document.getElementById("rows").replaceChildren();
  }
  const rows = analytics && analytics.usage && Array.isArray(analytics.usage.rows)
    ? analytics.usage.rows.filter((row) => providers.includes(row.provider))
    : [];
  const signature = JSON.stringify([providers, rows, localDay.format(Date.now())]);
  if (signature !== lastRows) {
    lastRows = signature;
    allRows = rows;
    if (!document.getElementById("models-view").hidden) renderRows();
  }
  window.usageProjects.update(selectedProvider, snapshot);
}

window.usageApp.watchUsage(render, {
  button: document.getElementById("refresh"),
  onError() {
    lastRows = "";
    allRows = [];
    document.getElementById("rows").replaceChildren();
    document.querySelector(".toolbar").replaceChildren();
    window.usageProjects.error();
    document.getElementById("summary").textContent = "사용량을 갱신하지 못했습니다.";
  },
});
