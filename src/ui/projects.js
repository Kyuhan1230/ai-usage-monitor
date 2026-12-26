"use strict";
// Directory labels cross IPC only on the details screen.
(function projectView() {
  const $ = (id) => document.getElementById(id);
  const english = window.usageLanguage.readLanguage() === "en";
  const t = (ko, en) => english ? en : ko;
  const n = new Intl.NumberFormat(window.usageLanguage.locale()).format;
  const time = new Intl.DateTimeFormat("en-GB", {timeZone: "Asia/Seoul", hour: "2-digit", minute: "2-digit", second: "2-digit"}).format;
  const folder = (text) => text || t("미분류", "Unassigned");
  const kind = {
    run: t("도구 실행", "Execution"), edit: t("파일 수정", "Editing"),
    read: t("파일 읽기", "Reading"), search: t("검색", "Search"),
    chat: t("대화", "Conversation"), other: t("기타 도구", "Other tools"),
  };
  const query = {provider: "all", days: 0, directory: null, onlyFlagged: false,
    projectPage: 0, taskPage: 0, reveal: false, search: ""};
  let revision = 0;
  let busy = false;
  let pending = false;
  let monitoring = false;
  let visibility = "";
  let last = "";
  const list = $("project-list");
  const tasks = $("task-list");

  function node(tag, style, text) {
    const el = document.createElement(tag);
    if (style) el.className = style;
    if (text !== undefined) el.textContent = text;
    return el;
  }

  function heading(report) {
    $("project-summary").replaceChildren(node("strong", "", n(report.tokens)), node("span", "",
      t(`토큰 · 폴더 ${n(report.projectCount)}개 · 작업 ${n(report.count)}개`,
        `tokens · ${n(report.projectCount)} folders · ${n(report.count)} tasks`)));
    const focus = query.directory === null ? t("전체 작업", "All tasks") : folder(report.selectedName);
    $("task-heading").textContent = focus;
    $("task-heading").title = focus;
    $("task-scope").textContent = t(`${n(report.selectedTokens)} 토큰 · 작업 ${n(report.selectedCount)}개 · 사용량순`,
      `${n(report.selectedTokens)} tokens · ${n(report.selectedCount)} tasks · highest usage first`);
    $("all-projects").disabled = query.directory === null;
    $("only-flagged").setAttribute("aria-pressed", String(query.onlyFlagged));
    $("only-flagged").textContent = query.onlyFlagged
      ? t("모든 작업 보기", "Show all tasks")
      : t(`점검 후보 ${n(report.selectedFlagged)}개 보기`, `Review flagged · ${n(report.selectedFlagged)}`);
  }

  function pages(id, field, count, size) {
    const box = $(id);
    const page = query[field];
    const length = Math.ceil(count / size);
    box.hidden = length <= 1;
    const prev = node("button", "", t("이전", "Previous"));
    const next = node("button", "", t("다음", "Next"));
    prev.disabled = !page;
    next.disabled = page >= length - 1;
    const go = (step) => {
      query[field] += step;
      (field === "projectPage" ? list : tasks).scrollTop = 0;
      load();
    };
    prev.onclick = () => go(-1);
    next.onclick = () => go(1);
    box.replaceChildren(prev, node("span", "", `${page + 1} / ${length}`), next);
  }

  function select(key) {
    query.directory = key;
    query.taskPage = 0;
    tasks.scrollTop = 0;
    load();
  }

  function folderRow(item, report) {
    const button = node("button", "folder");
    button.dataset.key = item.key;
    button.setAttribute("aria-pressed", String(query.directory === item.key));
    button.onclick = () => select(query.directory === item.key ? null : item.key);
    const head = node("span", "row-head");
    const name = node("bdi", "folder-name", folder(item.name));
    name.title = name.textContent;
    head.append(name, node("strong", "digits", n(item.tokens)));
    const bar = node("span", "split");
    const scale = Math.max(report.tokens, 1);
    for (const provider of ["codex", "claude"]) {
      const part = node("span", provider);
      part.style.width = `${100 * item[provider] / scale}%`;
      bar.appendChild(part);
    }
    const breakdown = ["codex","claude"].filter(p => item[p]).map(p =>
      `${p === "codex" ? "Codex" : "Claude"} ${n(item[p])}`).join(" · ");
    bar.title = breakdown;
    bar.setAttribute("role", "img");
    bar.setAttribute("aria-label", breakdown);
    const sub = node("span", "row-foot");
    const share = 100 * item.tokens / scale;
    const pct = share < 0.1 ? "<0.1%" : `${share.toFixed(1)}%`;
    sub.append(node("span", "", t(`${pct} · 작업 ${n(item.count)}개`, `${pct} · ${n(item.count)} tasks`)));
    if (item.flagged) sub.append(node("span", "flag", t(`점검 ${n(item.flagged)}`, `${n(item.flagged)} to review`)));
    button.append(head, bar, sub);
    return button;
  }

  function evidence(task) {
    const reasons = [];
    if (task.failures) reasons.push([
      t(`실패 ${n(task.errors)}회`, `${n(task.errors)} failures`),
      t("다시 시도하기 전에 경로와 오류 원인을 먼저 확인하세요.", "Check the failing command and path before retrying."),
    ]);
    if (task.repeated) reasons.push([
      t(`동일 입력 ${n(task.maxSame)}회`, `Same input ×${n(task.maxSame)}`),
      t(`${kind[task.sameKind]}에 같은 입력이 반복됐습니다. 결과가 같다면 이전 결과를 재사용하세요.`,
        `${kind[task.sameKind]} used identical inputs. Reuse the previous result if it is still valid.`),
    ]);
    if (task.largeInput) reasons.push([
      t("입력 집중", "Input heavy"),
      t(`캐시를 제외한 입력 ${n(task.uncached)}토큰, 출력 ${n(task.output)}토큰입니다. 필요한 파일과 로그 구간으로 범위를 좁혀 보세요.`,
        `${n(task.uncached)} uncached input vs ${n(task.output)} output tokens. Limit context to relevant files and log excerpts.`),
    ]);
    return reasons;
  }

  function taskRow(task, opened) {
    const row = node("details", "task");
    const key = [task.key, task.provider, task.at, task.number, task.date].join("-");
    row.dataset.key = key;
    row.open = opened.has(key);
    const summary = node("summary");
    const header = node("span", "row-head");
    const name = node("bdi", "task-name", folder(task.directory));
    const provider = task.provider === "codex" ? "Codex" : "Claude";
    header.append(node("span", `tool ${task.provider}`, provider), name, node("strong", "digits", n(task.tokens)));
    const meta = node("span", "task-meta");
    const stamp = task.at == null ? task.date : `${task.date} ${time(task.at)}`;
    meta.append(node("span", "", `${stamp} · #${task.number}`),
      node("span", "", kind[task.kind]), node("bdi", "model", task.model));
    const reasons = evidence(task);
    summary.append(header, meta);
    if (reasons.length) {
      const badges = node("span", "signals");
      for (const [reason] of reasons) badges.append(node("span", "flag", reason));
      summary.append(badges);
    }
    const body = node("div", "task-details");
    const values = node("dl");
    for (const [label, value] of [
      [t("비캐시 입력", "Uncached input"), task.uncached],
      [t("캐시 읽기", "Cache read"), task.cached],
      [t("출력", "Output"), task.output],
      [t("도구 호출", "Tool calls"), task.calls],
      [t("사용 기록", "Usage events"), task.events],
    ]) {
      const group = node("div");
      group.append(node("dt", "", label), node("dd", "digits", n(value)));
      values.append(group);
    }
    body.append(values);
    for (const [,advice] of reasons) body.append(node("p", "", advice));
    if (!reasons.length) body.append(node("p", "", t("점검 기준에 해당하지 않습니다.", "No review threshold was reached.")));
    row.append(summary, body);
    return row;
  }

  function clear(message) {
    last = "";
    $("project-summary").textContent = "";
    $("project-status").textContent = message;
    $("project-status").hidden = !message;
    $("workspace").hidden = true;
    $("task-heading").textContent = "";
    $("task-heading").removeAttribute("title");
    list.replaceChildren();
    tasks.replaceChildren();
  }

  function render(report) {
    if (!report) {
      clear(monitoring
        ? t("로컬 세션을 집계하고 있습니다.", "Indexing local sessions.")
        : t("지금 다시 계산을 누르거나 자동 갱신을 켜세요.", "Recalculate now or enable auto-refresh."));
      return;
    }
    if (!report.projectCount) {
      clear(t("이 기간에 표시할 사용 기록이 없습니다.", "No usage records for this period."));
      return;
    }
    if (query.directory !== null && report.selectedName == null) {
      select(null);
      return;
    }
    query.projectPage = report.projectPage;
    query.taskPage = report.taskPage;
    const signature = JSON.stringify([query, report]);
    if (signature === last) return;
    const active = document.activeElement.closest("[data-key]");
    const opened = new Set([...tasks.querySelectorAll("[open]")].map(el => el.dataset.key));
    const wasFocused = active && active.dataset.key;
    const group = active && active.parentNode;
    $("project-status").hidden = true;
    $("workspace").hidden = false;
    heading(report);
    list.replaceChildren(...report.projects.map(item => folderRow(item, report)));
    if (!report.projects.length) list.append(node("p", "empty", t("일치하는 폴더가 없습니다.", "No matching folders.")));
    tasks.replaceChildren(...report.tasks.map(task => taskRow(task, opened)));
    if (!report.tasks.length) tasks.append(node("p", "empty", t("점검 기준에 해당하는 작업이 없습니다.", "No tasks reached the review thresholds.")));
    pages("project-pages","projectPage",report.matched,report.pageSize);
    pages("task-pages","taskPage",report.taskCount,report.pageSize);
    if (group) {
      const item = [...group.children].find(el => el.dataset.key === wasFocused);
      (item?.querySelector("summary") || item)?.focus({preventScroll:true});
    }
    last = signature;
  }

  function error() {
    revision++;
    clear(t("프로젝트 기록을 읽지 못했습니다. 잠시 후 자동으로 다시 확인합니다.", "Could not load projects. Retrying automatically."));
  }

  // Coalesce change events. Ignore a response after a scope or privacy change.
  async function load() {
    revision++;
    if ($("projects-view").hidden) return;
    pending = true;
    if (busy) return;
    busy = true;
    try {
      while (pending) {
        pending = false;
        const ticket = revision;
        try {
          const report = await window.usageApp.projectUsage({...query});
          if (ticket === revision) render(report);
        } catch (_) {
          if (ticket === revision) error();
        }
      }
    } finally {
      busy = false;
    }
  }

  function reset() {
    clear("");
    query.projectPage = 0;
    query.onlyFlagged = false;
    list.scrollTop = 0;
    select(null);
  }

  function update(provider, snapshot) {
    monitoring = Boolean(snapshot.monitoring?.enabled);
    const hidden = JSON.stringify(snapshot.hiddenProviders || []);
    if (query.provider !== provider || hidden !== visibility) {
      query.provider = provider;
      visibility = hidden;
      reset();
    } else {
      load();
    }
  }

  function showProjects(show) {
    $("show-projects").setAttribute("aria-pressed", String(show));
    $("show-models").setAttribute("aria-pressed", String(!show));
    $("projects-view").hidden = !show;
    $("models-view").hidden = show;
    $("period").hidden = !show;
    if (!show) {
      pending = false;
      query.reveal = $("reveal-paths").checked = false;
      query.search = $("project-search").value = "";
      clear("");
    }
    load();
  }
  $("show-projects").onclick = () => showProjects(true);
  $("show-models").onclick = () => showProjects(false);
  $("period").onchange = (event) => { query.days = Number(event.target.value); reset(); };
  $("reveal-paths").onchange = (event) => {
    query.reveal = event.target.checked;
    query.search = $("project-search").value = "";
    query.projectPage = 0;
    clear("");
    load();
  };
  $("all-projects").onclick = () => select(null);
  $("only-flagged").onclick = () => {
    query.onlyFlagged = !query.onlyFlagged;
    select(query.directory);
  };
  let debounce;
  $("project-search").oninput = () => {
    clearTimeout(debounce);
    debounce = setTimeout(() => {
      query.search = $("project-search").value;
      query.projectPage = 0;
      list.scrollTop = 0;
      load();
    }, 150);
  };
  $("review-hint").textContent = t("작업을 펼쳐 점검 근거를 보세요. 표시된 토큰은 작업 전체 사용량입니다.",
    "Expand a task to see the evidence. Counts are total usage per task.");
  $("criteria").textContent = t(
    "세션의 작업 폴더를 기준으로 집계합니다. Codex의 작업 시작과 Claude의 사용자 요청을 기준으로 구분하며 폴더나 날짜가 바뀌면 나눕니다. 시각은 한국 시간이며 번호는 세션 내 순서입니다. 폴더가 없으면 미분류로 표시합니다.\n같은 도구에 동일한 입력을 3회 이상 전달하거나, 실패가 2회 이상 기록되면 점검 후보로 표시합니다. 사용 기록이 5회 이상이고 캐시 읽기를 제외한 입력이 5만 토큰 이상이면서 출력의 20배 이상인 경우도 포함합니다. 필요한 반복이나 분석일 수 있으므로 실제 낭비량을 의미하지 않습니다.",
    "Usage follows the working folder in the session. Codex turns and Claude user requests split at folder or date changes. Times use KST. Numbers follow session order. Missing folders are unassigned.\nReview flags indicate three or more identical calls to a tool, at least two recorded failures, or at least five usage events with 50,000 or more uncached input tokens and at least 20 times the output. These can be legitimate operations. The totals do not measure wasted tokens.");
  window.usageProjects = {update, error};
}());
