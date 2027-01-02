"use strict";

(() => {
  const el = (id) => document.getElementById(id);
  const api = window.usageApp;
  const en = window.usageLanguage.readLanguage() === "en";
  const t = (ko, english) => en ? english : ko;
  const root = el("meter");
  const panel = el("panel");
  const trigger = el("trigger");
  const pin = el("pin");
  const rail = el("providers");
  const source = window.taskbarData;
  const settings = el("settings");
  const form = el("sources");
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const amount = el("amount");
  const motion = createTaskbarMotion({
    root, trigger, amount, shape: el("shape"), number: el("number"), mark: el("mark"),
    panel, providers: rail, arrow: trigger.firstElementChild, suffix: el("suffix"),
    setRegion: api.setTaskbarRegion,
  });
  const compact = new Intl.NumberFormat("en-US", { notation: "compact", maximumFractionDigits: 1 });
  const periods = {
    five_hour: t("5시간 한도", "5h quota"), weekly: t("주간 한도", "Weekly"),
    seven_day: t("주간 한도", "Weekly"), monthly: t("월간 한도", "Monthly"),
  };
  const alerts = {
    stale: t("이전 기록", "Old reading"), auth: t("로그인 확인", "Check sign-in"),
    failed: t("갱신 실패", "Refresh failed"), missing: t("기록 없음", "No data"),
  };
  let prefs = source.preferences();
  try { prefs = source.preferences(JSON.parse(localStorage.getItem(source.key))); } catch { /* Defaults */ }
  let snapshot, selected, failed = false, pendingHome;
  let demoStart = null, editing = false, tools = [], buttons = [];
  let toolTimer, lastList, lastChip;
  let animations = [];
  let draftCsv = null, fileVersion = 0;
  const quotaKey = "ai-usage-monitor-quotas-v1";
  const linkKey = "ai-usage-monitor-cursor-v1";
  let scopes = {}, exampleScopes = {}, linked = null;
  try {
    const saved = JSON.parse(localStorage.getItem(quotaKey));
    for (const id of ["codex", "claude", "cursor"]) {
      if (typeof saved?.[id] === "string") scopes[id] = saved[id];
    }
    linked = source.cursorReading(JSON.parse(localStorage.getItem(linkKey)));
  } catch { /* Missing or unavailable storage */ }
  let cursorBusy = false, missed = Boolean(linked), refreshing = false, nextCursorRead = 0;
  let toastTimer, cursorTimer;
  let open = false, pinned = false, openTimer, closeTimer, hoverAt = -Infinity;
  let rowTimer, focusedRow = null;
  const rows = [...el("details").querySelectorAll("button")];

  function focusRow(button) {
    clearTimeout(rowTimer);
    for (const row of rows) row.setAttribute("aria-pressed", String(button === row));
    const highlight = el("highlight");
    if (button) highlight.style.transform = "translateY(" + rows.indexOf(button) * 36 + "px)";
    highlight.style.opacity = button ? 1 : 0;
  }

  for (const row of rows) {
    row.append(el("line").content.cloneNode(true), el("line").content.cloneNode(true));
    row.addEventListener("pointerenter", (event) => {
      if (event.pointerType !== "mouse") return;
      clearTimeout(rowTimer);
      rowTimer = setTimeout(() => focusRow(row), 90);
    });
    row.addEventListener("pointerleave", () => focusRow(focusedRow));
    row.onclick = () => {
      focusedRow = focusedRow === row ? null : row;
      focusRow(focusedRow);
    };
  }
  focusRow(null);
  function line(id, label, primary, other, secondary) {
    const button = el(id);
    const parts = button.querySelectorAll(".line");
    for (const [i, pair] of [[label, primary], [other, secondary]].entries()) {
      parts[i].firstElementChild.textContent = pair[0];
      parts[i].lastElementChild.textContent = pair[1];
    }
    button.setAttribute("aria-label", [label, primary, other, secondary].join(" · "));
  }

  function duration(ms) {
    if (!Number.isFinite(ms) || ms < 0) return "—";
    const minutes = Math.floor(ms / 60000);
    const hours = Math.floor(minutes / 60);
    const days = Math.floor(hours / 24);
    if (days) return days + t("일 ", "d ") + (hours % 24) + t("시간", "h");
    if (hours) return hours + t("시간 ", "h ") + (minutes % 60) + t("분", "m");
    return minutes ? minutes + t("분", "m") : t("1분 미만", "<1m");
  }

  function persist(next) {
    try {
      localStorage.setItem(source.key, JSON.stringify(next));
      prefs = next;
      return true;
    } catch {
      return false;
    }
  }

  // Setup and the taskbar share one default. Hover is always transient.
  async function rememberTool(id) {
    if (demoStart != null || (pendingHome ?? snapshot?.taskbarProvider) === id) return;
    pendingHome = id;
    try {
      const saved = await api.setTaskbarProvider(id);
      if (pendingHome === id && snapshot) snapshot.taskbarProvider = saved;
    } catch {
      toast(t("기본 도구를 저장하지 못했습니다.", "Could not save the default tool."), true);
    } finally {
      if (pendingHome === id) {
        pendingHome = undefined;
        render();
      }
    }
  }

  function choose(id, remember) {
    clearTimeout(toolTimer);
    if (remember) rememberTool(id);
    else if (id === selected) return;
    selected = id;
    render();
  }

  function poolName(kind, short = false) {
    if (kind === "cursor_native") return short ? t("자체", "Own") : t("자체 모델", "Cursor models");
    return short ? t("외부", "Other") : t("외부 모델", "Other models");
  }

  function savedPool(q) {
    return !q || Boolean(q.cached || q.warning || (demoStart == null && missed));
  }

  function showPair(button, row) {
    const pair = button.querySelector(".pool-pair");
    button.querySelector(".gauge").hidden = Boolean(row.linked);
    pair.hidden = !row.linked;
    if (!row.linked) return "";
    return ["cursor_native", "cursor_other"].map((kind, index) => {
      const q = row.quotas.find((option) => option.kind === kind);
      const part = pair.children[index];
      const value = q ? q.remaining + "%" : "—";
      part.dataset.saved = String(savedPool(q));
      part.firstElementChild.textContent = poolName(kind, true);
      part.querySelector("b").textContent = value;
      part.style.setProperty("--left", q ? value : "0%");
      return poolName(kind) + " " + value + (q && savedPool(q) ? t(" (저장값)", " (saved)") : "");
    }).join(" · ");
  }

  function toolButton(tool) {
    const button = el("tool").content.firstElementChild.cloneNode(true);
    button.dataset.tool = tool.id;
    button.querySelector(".tool-name").textContent = tool.name;
    button.onpointerenter = (event) => {
      if (event.pointerType !== "mouse") return;
      clearTimeout(toolTimer);
      toolTimer = setTimeout(() => choose(tool.id, false), 32);
    };
    button.onpointerleave = () => clearTimeout(toolTimer);
    button.onclick = () => choose(tool.id, true);
    button.onkeydown = (event) => {
      if (!["ArrowUp", "ArrowDown"].includes(event.key)) return;
      event.preventDefault();
      const direction = event.key === "ArrowUp" ? -1 : 1;
      const next = buttons[(buttons.indexOf(button) + buttons.length + direction) % buttons.length];
      next.focus({ preventScroll: true });
      choose(next.dataset.tool, false);
    };
    rail.append(button);
    return button;
  }

  function showTools(active, home) {
    const visible = !editing && tools.length > 1;
    motion.showProviders(visible);
    rail.inert = !visible;
    if (!visible) return;
    const list = tools.map((r) => r.id).join();
    if (lastList !== list) {
      clearTimeout(toolTimer);
      for (const b of buttons) b.remove();
      buttons = tools.map(toolButton);
      lastList = list;
    }
    buttons.forEach((button, index) => {
      const r = tools[index];
      const text = r.remaining == null ? r.csv ? "CSV" : "—" : r.remaining + "%";
      const status = alerts[r.warning] || (r.manual ? t("직접 입력", "Manual") : "");
      const isHome = demoStart == null && home === r.id;
      const label = [r.name, showPair(button, r) || text, status, isHome && t("작업표시줄에 표시 중", "On taskbar")].filter(Boolean).join(" · ");
      button.setAttribute("aria-label", label);
      button.title = demoStart == null ? label + t(" · 클릭해서 기본으로 설정", " · Click to set as default") : label;
      button.setAttribute("aria-current", String(r.id === active));
      button.dataset.default = String(isHome);
      button.dataset.stale = String(Boolean(r.warning));
      button.querySelector("b").textContent = text;
      const arc = button.querySelector("path:last-child");
      arc.style.strokeDasharray = (r.remaining || 0) + " 100";
      arc.style.opacity = r.remaining ? 1 : 0;
      if (r.id === active) {
        // The selector is centered. Use its own height to avoid a layout read.
        const step = index - (tools.length - 1) / 2;
        el("selection").style.transform = "translateY(" + step * 100 + "%)";
      }
    });
  }

  function timestamp(time) {
    if (!Number.isFinite(time)) return "—";
    const d = new Date(time);
    const pair = (n) => String(n).padStart(2, "0");
    return pair(d.getMonth() + 1) + "/" + pair(d.getDate()) + " " + pair(d.getHours()) + ":" + pair(d.getMinutes());
  }

  function toast(message, error = false) {
    clearTimeout(toastTimer);
    const node = el("toast");
    node.hidden = !message || !open;
    node.textContent = message;
    node.dataset.error = String(error);
    if (!node.hidden) toastTimer = setTimeout(() => { node.hidden = true; }, error ? 3600 : 1800);
  }

  function changeQuota(kind) {
    if (!selected) return;
    if (demoStart != null) exampleScopes[selected] = kind;
    else {
      scopes[selected] = kind;
      rememberTool(selected);
      try { localStorage.setItem(quotaKey, JSON.stringify(scopes)); } catch {
        toast(t("이번 실행에만 적용됩니다.", "Saved for this session only."), true);
      }
    }
    render();
  }

  function showQuotas(row) {
    const target = el("quotas");
    const options = row?.quotas || [];
    const key = [row?.id, ...options.map((q) => q.kind)].join("/");
    if (target.dataset.key !== key) {
      target.dataset.key = key;
      target.replaceChildren();
      if (!options.length) {
        const button = document.createElement("button");
        button.type = "button";
        button.className = "guide";
        button.textContent = row?.manual ? t("Cursor 잔여율 수정", "Edit Cursor usage") : t("도구 연결하기", "Connect a tool");
        button.onclick = row?.manual ? () => setEditing(true) : () => launch(api.openSetup);
        target.append(button);
      }
      for (const option of options) {
        const button = document.createElement("button");
        button.type = "button";
        button.append(document.createElement("span"), document.createElement("b"));
        button.onclick = () => changeQuota(option.kind);
        button.disabled = options.length === 1;
        target.append(button);
      }
    }
    options.forEach((q, index) => {
      const button = target.children[index];
      const label = row.linked ? poolName(q.kind) : periods[q.kind].replace(" 한도", "").replace(" quota", "");
      const countdown = options.length === 1 && Number.isFinite(q.resetAt) && q.resetAt > Date.now();
      button.firstChild.textContent = countdown ? t("리셋까지", "Time to reset") : label;
      button.lastChild.textContent = countdown ? duration(q.resetAt - Date.now()) : q.remaining + "%";
      button.setAttribute("aria-pressed", String(q.kind === row.kind));
      button.dataset.low = String(q.remaining <= 15);
      button.dataset.empty = String(q.remaining === 0);
      button.dataset.saved = String(Boolean(row.linked && savedPool(q)));
      button.title = [q.label || label, q.remaining + t("% 남음", "% left"),
        row.linked ? timestamp(q.updatedAt || row.updatedAt) : q.reset || timestamp(q.resetAt)].join(" · ");
      button.setAttribute("aria-label", [button.firstChild.textContent, button.lastChild.textContent,
        row.linked && savedPool(q) && t("저장값", "Saved")].filter(Boolean).join(" "));
    });
  }

  function render() {
    const demo = demoStart != null;
    tools = source.view(snapshot, prefs.cursor, demoStart, failed, Date.now(), demo ? exampleScopes : scopes, linked);
    const preferred = pendingHome ?? snapshot?.taskbarProvider ?? prefs.selected;
    const home = (!demo && tools.find((r) => r.id === preferred)) || tools[0];
    const row = (open && tools.find((r) => r.id === selected)) || home;
    // Background events often update timestamps alone. Avoid touching
    // the hidden panel (or measuring glyphs) if the button is unchanged.
    if (!open) {
      const chip = [row?.id, row?.kind, row?.warning, row?.remaining, row?.csv?.tokens,
        failed, tools.length].join("/");
      if (chip === lastChip) return;
      lastChip = chip;
    } else {
      lastChip = undefined;
    }
    const previous = root.dataset.tool;
    const switched = previous !== row?.id || root.dataset.quota !== (row?.kind || "");
    selected = row?.id;
    root.dataset.tool = selected || "";
    root.dataset.quota = row?.kind || "";
    showTools(selected, home?.id);
    showQuotas(row);
    const value = row?.remaining ?? null;
    const tokensOnly = value === null && row?.csv;
    const warning = row?.warning || (!row && (failed ? "failed" : "missing"));
    const otherEmpty = row?.quotas?.find((q) => q.kind !== row.kind && q.remaining === 0 && !q.warning
      && !(row.linked && savedPool(q)));
    const risk = !warning && (value === 0 || row?.forecast === "risk" || otherEmpty);
    const outlook = el("outlook");
    outlook.dataset.tone = risk ? "risk" : row?.forecast === "safe" ? "safe" : "";
    outlook.textContent = alerts[warning] || (value === 0 ? t("한도 소진", "Depleted")
      : otherEmpty ? (row.linked ? poolName(otherEmpty.kind, true) : periods[otherEmpty.kind]) + t(" 소진", " empty")
      : risk ? t("조기 소진 예상", "At risk")
      : row?.forecast === "safe" ? t("리셋까지 여유", "On track")
      : row?.linked ? savedPool(row) ? t("이전 기록", "Last reading")
        : row.source === "chat" ? t("채팅 표시", "Chat summary") : t("플랜 한도", "Plan limits")
      : row?.manual ? t("수동 갱신", "Manual updates")
      : t("예측 대기", "No forecast"));
    const age = row?.ageMs;
    const last = !Number.isFinite(age) || age < 0 ? "" : age < 60000
      ? t("방금 확인", "Just checked") : duration(age) + t(" 전", " ago");
    el("checked").textContent = demo ? t("예시 데이터", "Sample data")
      : refreshing ? t("갱신 중…", "Refreshing…")
      : row?.linked && savedPool(row) ? t("저장값 · ", "Saved · ") + last : last;
    const cursor = selected === "cursor";
    el("refresh").hidden = demo;
    el("refresh").disabled = refreshing || (cursor && cursorBusy) || snapshot?.refresh?.state === "running";
    el("refresh").title = cursor
      ? linked ? t("Cursor 한도 다시 읽기", "Read Cursor limits") : t("Cursor 사용량 수정", "Edit Cursor usage")
      : t("사용량 새로고침 (R)", "Refresh usage (R)");
    el("refresh").setAttribute("aria-label", el("refresh").title);
    el("insights").hidden = el("detail-view").hidden = cursor || demo || !row;
    el("manage").hidden = !el("insights").hidden;
    el("manage").textContent = demo ? t("내 사용량으로 돌아가기", "Back to my usage")
      : cursor ? t("Cursor 연동 관리", "Manage Cursor") : t("설정 열기", "Open settings");
    root.dataset.level = tokensOnly && !warning ? "normal" : source.level(row, Boolean(warning));
    settings.hidden = demo;
    el("leave-demo").hidden = !demo;
    el("name").textContent = row?.name || t("사용량", "Usage");
    el("period").textContent = row?.linked ? poolName(row.kind)
      : tokensOnly ? t("CSV 합계", "CSV total") : row?.manual ? t("직접 입력", "Manual")
      : periods[row?.kind] || t("한도 없음", "No quota");
    el("suffix").textContent = tokensOnly ? t("토큰", "tokens") : t("남음", "left");
    const text = tokensOnly ? compact.format(row.csv.tokens) : value === null ? "—" : value + "%";
    if (amount.textContent !== text) {
      amount.textContent = text;
      motion.layout();
    }
    if (switched || !open) {
      for (const animation of animations) animation.cancel();
      animations = [];
    }
    if (previous && switched && open && !editing && !reduced.matches) {
      const from = tools.findIndex((r) => r.id === previous);
      const dy = tools.indexOf(row) > from ? 9 : -9;
      const nodes = [amount, outlook, ...panel.querySelectorAll(".line b")];
      animations = nodes.map((node) => node.animate([
        { transform: "translateY(" + dy + "px)", opacity: .42 },
        { transform: "translateY(0)", opacity: 1 },
      ], { duration: 185, easing: "cubic-bezier(.16,.87,.26,1)" }));
    }
    el("scale").firstElementChild.style.transform = "scaleX(" + (value ?? 0) / 100 + ")";
    const summary = [demo && t("예시", "Demo"), el("name").textContent, el("period").textContent,
      text, el("suffix").textContent, alerts[warning]].filter(Boolean).join(" ");
    panel.setAttribute("aria-label", summary);
    trigger.setAttribute("aria-label", open ? t("메뉴 접기", "Collapse menu") : summary + t(" · 펼치기", " · Expand"));
    if (row?.linked) {
      line("reset", t("다음 리셋", "Next reset"), row.reset || "—",
        t("리셋 기준", "Reset source"), "Plan & Usage");
      line("rate", t("사용한 비율", "Used"), (100 - value) + "%", t("선택한 한도", "Selected pool"), row.label);
      line("tokens", t("마지막 확인", "Last checked"), timestamp(row.updatedAt),
        t("확인 경로", "Source"), row.source === "chat" ? "Usage Summary" : "Plan & Usage");
      return;
    }
    if (row?.manual) {
      const csv = row.csv;
      line("reset", t("저장 시각", "Saved"), timestamp(row.updatedAt),
        t("저장 후 경과", "Time since save"), duration(Date.now() - row.updatedAt));
      line("rate", t("사용한 비율", "Used"), value === null ? "—" : (100 - value) + "%",
        t("잔여율 입력", "Edit quota"), t("상단 조절 버튼", "Use sliders above"));
      line("tokens", t("CSV 전체 토큰", "CSV total tokens"), csv ? compact.format(csv.tokens) : "—",
        t("CSV 기록 수", "CSV rows"), csv ? csv.count.toLocaleString() : "—");
      return;
    }
    line("reset", t("다음 리셋", "Next reset"), row?.reset || timestamp(row?.resetAt),
      t("리셋까지", "Time left"), duration(row?.resetAt - Date.now()));
    line("rate", t("사용 속도", "Usage rate"),
      Number.isFinite(row?.rate) ? row.rate + t("%p/시간", " pp/h") : warning ? t("갱신 필요", "Refresh needed") : t("기록 수집 중", "Pending"),
      t("사용한 비율", "Used"), value === null ? "—" : (100 - value) + "%");
    const cost = row?.cost;
    const price = !Number.isFinite(cost) ? "—" : cost > 0 && cost < .01 ? "<$0.01" : "$" + cost.toFixed(2);
    line("tokens", t("오늘 토큰", "Tokens today"), row?.tokens == null ? "—" : compact.format(row.tokens),
      t("API 정가 환산", "Est. API cost"), row?.truncated ? t("일부 기록만 집계", "Partial records") : price);
  }

  // Bursts of usage and preference events share a single IPC read. The
  // collapsed button never polls the analytics report or launches a CLI.
  const refresh = api.watchUsage((data) => {
    if (!data || refreshing) return;
    snapshot = data;
    failed = false;
    if (demoStart == null) render();
  }, {
    load: () => demoStart == null && !refreshing ? api.taskbarSnapshot(open) : null,
    interval: 60000,
    onError() {
      failed = true;
      if (demoStart == null) render();
    },
  });

  function linkStatus(message = "", error = false) {
    el("manual").hidden = Boolean(linked);
    el("linked-info").hidden = el("unlink-cursor").hidden = !linked;
    el("link-cursor").disabled = el("unlink-cursor").disabled = cursorBusy;
    el("link-cursor").textContent = cursorBusy ? t("확인 중…", "Reading…")
      : linked ? t("다시 읽기", "Read now") : t("자동 확인 연결", "Link Cursor");
    el("link-hint").dataset.error = String(error);
    el("link-hint").textContent = message || (linked
      ? t("채팅 중인 모델 한도를 30초마다 확인합니다.\n두 한도를 함께 갱신하려면 Plan & Usage를 여세요.", "Checks the active model every 30s.\nOpen Plan & Usage to update both pools.")
      : t("Cursor 설정 → Agents → Usage Summary를\nAlways로 바꾸고 채팅 화면에서 연결하세요.", "In Cursor, set Agents → Usage Summary to Always.\nReturn to chat and link Cursor."));
    el("linked-info").textContent = linked ? ["cursor_native", "cursor_other"].map((kind) => {
      const q = linked.pools.find((p) => p.kind === kind);
      return poolName(kind) + (q ? "    " + q.remaining + "%   ·   " + timestamp(q.updatedAt) : t("    확인 전", "    Not seen yet"));
    }).join("\n") : "";
  }

  async function readCursor(connect = false, silent = false) {
    if (cursorBusy || (!connect && !linked) || demoStart != null) return;
    clearTimeout(cursorTimer);
    nextCursorRead = performance.now() + 30000;
    cursorBusy = true;
    if (open) {
      linkStatus();
      render();
    }
    let message = "", error = false;
    try {
      const reading = await api.cursorLimits();
      const result = source.cursorReading(reading, Date.now(), linked);
      if (!result) {
        missed = true;
        error = true;
        message = t("채팅의 Usage 표시를 확인하세요.\n두 한도는 Plan & Usage에서 읽을 수 있습니다.", "Show Usage in chat or open Plan & Usage for both pools.");
      } else {
        linked = result;
        missed = false;
        message = reading.source === "chat" ? poolName(reading.pools[0].kind) + t(" 한도를 확인했습니다.", " updated.")
          : t("Cursor 한도를 확인했습니다.", "Cursor usage updated.");
        try { localStorage.setItem(linkKey, JSON.stringify(result)); } catch {
          error = true;
          message = t("이번 실행에만 연결됩니다.", "Linked for this session only.");
        }
      }
    } catch {
      missed = true;
      error = true;
      message = t("Cursor 한도를 읽지 못했습니다.", "Could not read Cursor usage.");
    } finally {
      cursorBusy = false;
      if (linked) cursorTimer = setTimeout(() => readCursor(false, true), Math.max(1000, nextCursorRead - performance.now()));
      if (editing) linkStatus(error && !silent ? message : "", error && !silent);
      if (!silent && demoStart == null) {
        if (connect && !error && open && editing) {
          selected = "cursor";
          setEditing(false);
        }
        if (!editing) toast(message, error);
      }
      render();
    }
  }

  async function collect() {
    if (demoStart != null || refreshing || el("refresh").disabled) return;
    if (selected === "cursor") {
      if (!linked) return setEditing(true);
      return readCursor();
    }
    refreshing = true;
    render();
    try {
      snapshot = await api.refreshSnapshot();
      failed = false;
      const partial = snapshot.refresh?.state === "partial";
      if (demoStart == null) toast(partial ? t("갱신에 실패한 도구가 있어요. 설정을 확인하세요.", "Some tools failed to update. Check settings.")
        : t("사용량을 새로 확인했습니다.", "Usage refreshed."), partial);
    } catch {
      failed = true;
      toast(t("새로고침 실패 · 마지막 기록을 표시합니다.", "Refresh failed. Showing last reading."), true);
    } finally {
      refreshing = false;
      render();
    }
  }

  async function launch(action) {
    if (demoStart != null) return;
    try {
      await action();
      setOpen(false);
    } catch {
      toast(t("창을 열 수 없습니다. 다시 시도하세요.", "Could not open the window. Try again."), true);
    }
  }

  function setPinned(value) {
    pinned = value;
    if (pinned) clearTimeout(closeTimer);
    pin.setAttribute("aria-pressed", String(value));
    pin.title = value ? t("고정 해제", "Unpin") : t("메뉴 고정", "Pin menu");
    pin.setAttribute("aria-label", pin.title);
  }

  function report(message, error = false) {
    el("report").textContent = message;
    el("report").dataset.error = String(error);
  }

  function reportCsv() {
    report(draftCsv
      ? draftCsv.count.toLocaleString() + t("건 · ", " rows · ") + draftCsv.tokens.toLocaleString() + t(" 토큰", " tokens")
      : t("CSV는 토큰 합계만 가져옵니다.", "CSV adds token totals only."));
  }

  function setEditing(value) {
    toast("");
    clearTimeout(closeTimer);
    clearTimeout(toolTimer);
    fileVersion++;
    editing = value;
    root.dataset.edit = String(value);
    form.inert = !value;
    el("reading").inert = value;
    el("csv").value = "";
    if (value) {
      linkStatus();
      el("remaining").value = prefs.cursor?.remaining ?? "";
      draftCsv = prefs.cursor?.csv || null;
      el("save").disabled = false;
      el("remove").hidden = !prefs.cursor;
      el("source-note").textContent = window.usageProviderView.isHiddenProvider(snapshot, "claude")
        ? t("Claude Code는 설정에서 숨김 상태입니다.", "Claude Code is hidden in settings.")
        : t("Codex와 Claude Code는 로컬 기록을 사용합니다.", "Codex and Claude Code use local data.");
      reportCsv();
    }
    render();
    if (open) (value ? el("back") : demoStart == null ? settings : el("leave-demo")).focus({ preventScroll: true });
  }

  function saveCursor(cursor) {
    const next = { cursor, selected: !cursor && prefs.selected === "cursor" ? null : prefs.selected };
    if (!persist(next)) {
      report(t("로컬 저장소에 저장하지 못했어요.", "Could not save locally."), true);
      return;
    }
    selected = cursor ? "cursor" : null;
    setEditing(false);
  }

  rail.setAttribute("aria-label", t("도구 선택", "Select a tool"));
  el("quotas").setAttribute("aria-label", t("한도별 잔여율", "Remaining by quota"));
  el("setup").textContent = t("도구 연결 설정", "Accounts");
  el("compact").textContent = t("요약 창 열기", "Summary window");
  el("setup").onclick = () => launch(api.openSetup);
  el("compact").onclick = () => launch(api.openCompact);
  el("refresh").onclick = collect;
  el("insights").querySelector("span").textContent = t("사용량 분석", "Insights");
  el("insights").onclick = () => launch(() => api.openInsights(selected));
  el("detail-view").querySelector("span").textContent = t("토큰 상세", "Token details");
  el("detail-view").onclick = () => launch(api.openDetails);
  el("manage").onclick = () => demoStart != null ? el("leave-demo").click() : setEditing(true);
  el("link-cursor").onclick = () => readCursor(true);
  el("unlink-cursor").textContent = t("연결 해제", "Unlink");
  el("unlink-cursor").onclick = () => {
    if (cursorBusy) return;
    try { localStorage.removeItem(linkKey); } catch {
      linkStatus(t("저장된 연결을 지울 수 없습니다.", "Could not remove connection."), true);
      return;
    }
    clearTimeout(cursorTimer);
    linked = null;
    linkStatus();
    render();
  };
  settings.title = t("도구 설정 · 세 도구 미리보기", "Tools and preview");
  settings.setAttribute("aria-label", settings.title);
  el("sources-title").textContent = t("도구 설정", "Tools");
  el("back").setAttribute("aria-label", t("설정 닫기", "Close settings"));
  el("demo-title").textContent = t("세 도구 미리보기", "Preview all three tools");
  el("leave-demo").textContent = t("예시 ×", "Demo ×");
  el("leave-demo").title = t("내 사용량으로 돌아가기", "Return to my usage");
  el("cursor-label").textContent = t("Cursor 잔여율 · 직접 입력", "Cursor remaining · manual");
  el("import").textContent = t("사용량 CSV 선택", "Choose usage CSV");
  el("remove").textContent = t("Cursor 삭제", "Remove Cursor");
  el("save").textContent = t("Cursor 저장", "Save Cursor");
  settings.onclick = () => setEditing(true);
  el("back").onclick = () => setEditing(false);
  function previewAll() {
    exampleScopes = {};
    demoStart = Date.now();
    selected = "codex";
    if (!open) setOpen(true);
    setEditing(false);
  }
  el("demo").onclick = previewAll;
  el("leave-demo").onclick = () => {
    demoStart = selected = null;
    setEditing(false);
    refresh();
    if (linked && performance.now() >= nextCursorRead) readCursor(false, true);
  };
  el("remove").onclick = () => saveCursor(null);
  el("import").onclick = () => el("csv").click();
  el("csv").onchange = async (event) => {
    const file = event.target.files[0];
    if (!file) return;
    const version = ++fileVersion;
    el("save").disabled = true;
    try {
      if (file.size > 8 * 1024 * 1024) {
        report(t("8MB 이하의 CSV를 선택하세요.", "Choose a CSV up to 8 MB."), true);
        return;
      }
      const text = await file.text();
      if (version !== fileVersion) return;
      draftCsv = source.cursorTotals(text);
      reportCsv();
    } catch {
      if (version === fileVersion) report(t("Total Tokens 열과 숫자를 확인하세요.", "Check the Total Tokens column."), true);
    } finally {
      if (version === fileVersion) {
        event.target.value = "";
        el("save").disabled = false;
      }
    }
  };
  form.onsubmit = (event) => {
    event.preventDefault();
    if (!editing || linked || cursorBusy || el("save").disabled) return;
    const field = el("remaining");
    const remaining = field.value ? field.valueAsNumber : null;
    if (remaining === null && !draftCsv) {
      report(t("잔여율을 입력하거나 CSV를 선택하세요.", "Enter a percentage or choose a CSV."), true);
      return;
    }
    saveCursor({ remaining, csv: draftCsv, updatedAt: Date.now() });
  };

  function setOpen(value) {
    clearTimeout(openTimer);
    clearTimeout(closeTimer);
    if (open === value) return;
    open = value;
    if (!open) {
      toast("");
      clearTimeout(toolTimer);
      const leavingPreview = demoStart != null;
      demoStart = selected = null;
      if (leavingPreview) {
        refresh();
        if (linked && performance.now() >= nextCursorRead) readCursor(false, true);
      }
      if (editing) setEditing(false);
      setPinned(false);
      focusedRow = null;
      focusRow(null);
    }
    panel.inert = !open;
    trigger.setAttribute("aria-expanded", String(open));
    motion.expand(open);
    render();
    if (open) {
      refresh();
      if (linked && performance.now() >= nextCursorRead - 20000) readCursor(false, true);
    }
  }

  root.addEventListener("pointerenter", (event) => {
    clearTimeout(closeTimer);
    if (!open && event.pointerType === "mouse" && !event.buttons) {
      hoverAt = performance.now();
      openTimer = setTimeout(() => setOpen(true), 32);
    }
  });
  root.addEventListener("pointerleave", (event) => {
    clearTimeout(openTimer);
    if (open && !pinned && !editing && event.pointerType !== "touch") {
      closeTimer = setTimeout(() => setOpen(false), 175);
    }
  });
  trigger.title = t("Shift + 클릭으로 세 도구 미리보기", "Shift + click to preview all three tools");
  trigger.onclick = (event) => {
    if (event.shiftKey) return previewAll();
    // A click that lands just after the hover delay still means "open".
    if (open && !pinned && performance.now() - hoverAt < 320) {
      setPinned(true);
    } else {
      setOpen(!open);
    }
  };
  pin.onclick = () => setPinned(!pinned);
  api.onCollapseTaskbar(() => setOpen(false));
  api.onOpenTaskbar(() => {
    setOpen(true);
    setPinned(true);
  });
  document.addEventListener("keydown", (event) => {
    if (open && !editing && !event.ctrlKey && !event.altKey && !event.metaKey) {
      const quotas = tools.find((tool) => tool.id === selected)?.quotas;
      if (quotas?.length > 1 && ["ArrowLeft", "ArrowRight"].includes(event.key)) {
        event.preventDefault();
        const active = quotas.findIndex((q) => q.kind === root.dataset.quota);
        const index = (active + (event.key === "ArrowLeft" ? -1 : 1) + quotas.length) % quotas.length;
        changeQuota(quotas[index].kind);
        el("quotas").children[index].focus({ preventScroll: true });
      }
      if (event.key.toLowerCase() === "r" && !event.repeat) collect();
    }
    if (event.key === "Escape") {
      if (editing) return setEditing(false);
      setOpen(false);
      trigger.focus({ preventScroll: true });
    }
    if (event.key === "ArrowUp" && !open) {
      setOpen(true);
      const active = !rail.inert && rail.querySelector('[aria-current="true"]');
      (active || settings).focus({ preventScroll: true });
    }
  });
  setPinned(false);
  if (linked) readCursor(false, true);
})();
