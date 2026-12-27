"use strict";

window.usageReview = function usageReview({query,t,n,english,time,node,folder}) {
  const $ = id => document.getElementById(id);
  const picked = new Set();
  const box = $("review");
  const open = $("open-review");
  const run = $("send-review");
  const copy = $("copy-review");
  const setup = $("review-setup");
  const status = $("review-status");
  let epoch = 0, draft = null, running = false, recent = null;
  // One response in this window only. Compare the full local snapshot, including
  // private labels, without putting those labels in the outbound prompt.
  function sameReview(a,b) {
    return a && a.prompt === b.prompt && a.scope === b.scope && a.local === b.local;
  }
  function showAnswer(answer){
    $("review-answer").textContent = answer;
    $("review-result").hidden = false;
  }
  const visible = () => document.querySelectorAll("#project-list .pick input");
  $("clear-review").textContent = t("해제","Clear");
  $("close-review").textContent = t("닫기","Close");
  $("review-title").textContent = t("토큰 낭비 점검","Review token usage");
  $("review-payload").querySelector("summary").textContent = t("Codex에 보낼 내용 확인","Inspect the Codex request");
  $("review-result").querySelector("h3").textContent = t("Codex의 개선 제안","Codex recommendations");
  copy.textContent = t("요청문 복사","Copy request");
  setup.textContent = t("Codex 설정 열기","Open Codex setup");
  run.textContent = t("Codex에 분석 요청","Ask Codex");
  $("review-notice").textContent = t("전송 전까지 이 PC에서만 분석합니다. 요청하면 항목 번호와 집계 수치를 Codex CLI로 보냅니다. 폴더명, 파일 경로, 대화와 명령 원문은 요청에서 제외하며 계정 사용량이 차감될 수 있습니다.",
    "This preview is local. Asking Codex sends aliases and metrics through the CLI and can use your quota. Names, paths, messages and commands are excluded.");
  function sync(){
    open.textContent = t("선택 분석","Review selection");
    open.disabled = !picked.size || running;
    $("clear-review").hidden = !picked.size;
    $("pick-hint").textContent = picked.size ? t(`${picked.size} / 5개 선택`,`${picked.size} / 5 selected`) : t("최대 5개 체크","Pick up to 5");
    for (const input of visible()) {
      input.checked = picked.has(input.dataset.key);
      input.disabled = !input.checked && picked.size >= 5;
    }
  }
  function wrap(button,item) {
    const row = node("div","pick-row");
    const label = node("label","pick");
    const check = node("input");
    check.type = "checkbox";
    check.dataset.key = item.key;
    check.setAttribute("aria-label", t(folder(item.name) + " 분석 대상으로 선택","Select " + folder(item.name) + " for review"));
    check.onchange = () => {
      if (check.checked && picked.size < 5) picked.add(item.key);
      else picked.delete(item.key);
      sync();
    };
    label.append(check);
    row.append(label,button);
    return row;
  }
  function advice(m) {
    const a = [];
    if (m.emptyWaits >= 3) a.push(t(`빈 대기 ${n(m.emptyWaits)}회. 확인 간격을 늘리고 상태가 바뀔 때만 보고하세요.`,`${n(m.emptyWaits)} empty waits. Increase intervals and notify on changes only.`));
    if (m.longInputs >= 5) a.push(t(`20만 토큰 이상 입력 ${n(m.longInputs)}회. 다음 단계는 짧은 인계 메모로 새 세션에서 시작하세요.`,`${n(m.longInputs)} inputs over 200k. Start the next phase with a short handoff.`));
    if (m.failures >= 2) a.push(t(`실패 ${n(m.failures)}회. 첫 오류의 원인부터 확인하고 실패한 단계만 다시 실행하세요.`,`${n(m.failures)} failures. Fix the first error and rerun just that step.`));
    if (m.maxIdentical >= 3) a.push(t(`동일 입력 최대 ${n(m.maxIdentical)}회. 이전 결과를 재사용하고 변경분만 요청하세요.`,`Up to ${n(m.maxIdentical)} identical calls. Reuse previous results and ask for changes only.`));
    if (m.records >= 5 && m.freshInput >= 50000 && m.freshInput >= m.output * 20)
      a.push(t("새 입력이 출력의 20배 이상입니다. 필요한 파일과 로그 구간만 포함하세요.","Fresh input is at least 20× output. Narrow the file and log ranges."));
    return a.length ? a.join(" ") : t("뚜렷한 낭비 신호가 없습니다. 캐시 사용량은 따로 비교하세요.","No strong signal. Compare cache reads separately.");
  }
  function evidence(m) {
    const notes = [];
    if (m.emptyWaits >= 3) notes.push(t(`빈 대기 ${n(m.emptyWaits)}회`,`${n(m.emptyWaits)} empty waits`));
    if (m.longInputs >= 5) notes.push(t(`긴 입력 ${n(m.longInputs)}회`,`${n(m.longInputs)} long inputs`));
    if (m.maxIdentical >= 3) notes.push(t(`동일 입력 ${n(m.maxIdentical)}회`,`${n(m.maxIdentical)} identical calls`));
    if (m.failures >= 2) notes.push(t(`실패 ${n(m.failures)}회`,`${n(m.failures)} failures`));
    if (m.records >= 5 && m.freshInput >= 50000 && m.freshInput >= m.output * 20) notes.push(t("입력 집중","Input heavy"));
    return notes.join(" · ");
  }
  function groupView(group) {
    const section = node("section","review-group");
    const s = group.stats;
    const title = node("h3");
    title.append(node("span","alias",group.id), node("bdi","",folder(group.name)), node("span","digits",n(s.tokens)));
    const amounts = node("div","review-metrics");
    for (const [name,amount] of [[t("비캐시 입력","Fresh input"),s.freshInput],[t("캐시 읽기","Cache read"),s.cacheRead],[t("출력","Output"),s.output]]) {
      const metric = node("div","",name);
      metric.append(node("strong","digits",n(amount)));
      amounts.append(metric);
    }
    section.append(title,amounts,node("p","suggestion",advice(s)));
    const detail = node("details","review-samples");
    detail.open = true;
    detail.append(node("summary","",t(`작업 ${n(s.tasks)}개 중 ${group.tasks.length}개 · 후보 우선`,`${group.tasks.length} of ${n(s.tasks)} tasks · flagged first`)));
    for (const task of group.tasks) {
      const entry = node("div","review-sample");
      const when = task.at == null ? task.date : task.date + " " + time(task.at);
      entry.append(node("strong","alias",task.id),
        node("span","",`${task.provider === "codex" ? "Codex" : "Claude"} · ${when} · #${task.number} · ${task.session}`),
        node("strong","digits",n(task.stats.tokens)));
      if (task.stats.flagged) entry.append(node("p","",evidence(task.stats)));
      detail.append(entry);
    }
    section.append(detail);
    return section;
  }
  function discard(){
    epoch++;
    draft = null;
    $("review-prompt").textContent = "";
    $("review-answer").textContent = "";
    $("review-result").hidden = true;
    $("review-groups").replaceChildren();
    $("review-payload").hidden = true;
    $("review-payload").open = false;
    status.textContent = "";
    copy.disabled = run.disabled = true;
    setup.hidden = true;
  }
  function reset() {
    if (box.open) box.close();
    discard();
    picked.clear();
    recent = null;
    sync();
  }
  $("clear-review").onclick = reset;
  $("close-review").onclick = () => box.close();
  box.addEventListener("close", () => { if (!box.open) discard(); });
  open.onclick = async () => {
    if (!picked.size || running || box.open) return;
    discard();
    const stamp = epoch;
    const {group,provider,days} = query;
    const unit = $("scope-picker").querySelector('[aria-pressed="true"]').textContent;
    $("review-context").textContent = [unit,provider === "all" ? t("전체","All") : provider === "codex" ? "Codex" : "Claude",
      $("period").selectedOptions[0].textContent,t("선택 시점 기준 · 작업 전체 사용량","Snapshot · full task usage")].join(" · ");
    status.textContent = t("선택한 기록을 집계하고 있습니다.","Preparing local metrics…");
    box.showModal();
    $("review-scroll").scrollTop = 0;
    try {
      const response = await window.usageApp.prepareReview({group,provider,days,keys:[...picked],english});
      if (stamp !== epoch || !box.open) return;
      $("review-groups").replaceChildren(...response.groups.map(groupView));
      $("review-prompt").textContent = response.prompt;
      $("review-payload").hidden = false;
      draft = {...response,scope:JSON.stringify([group,provider,days,[...picked]]),local:JSON.stringify(response.groups)};
      const reuse = sameReview(recent,draft) && performance.now()-recent.at < 600000;
      if (reuse) showAnswer(recent.answer);
      run.disabled = !response.ready || reuse;
      copy.disabled = false;
      setup.hidden = response.ready;
      status.textContent = reuse ? t("같은 기록의 최근 답변입니다. 다시 요청하지 않았습니다.","Reused the recent answer. No new request.")
        : response.ready ? t("여기까지 추가 토큰 0개 · Codex 요청은 선택 사항입니다.","No tokens used. Asking Codex is optional.")
        : response.codexHidden ? t("설정에서 Codex 표시를 켜세요.","Enable Codex in setup.")
        : t("직접 요청하려면 설정에서 Codex CLI를 승인한 뒤 다시 여세요. 요청문을 복사해 직접 사용할 수도 있습니다.","Approve the Codex CLI in setup and reopen, or copy the request.");
    } catch {
      if (stamp === epoch) status.textContent=t("기록이 바뀌었습니다. 닫고 항목을 다시 선택하세요.","Records changed. Close and select again.");
    }
  };
  copy.onclick = async () => {
    if (!draft) return;
    const stamp=epoch;
    try {
      await navigator.clipboard.writeText(draft.prompt);
      if(stamp===epoch) status.textContent=t("요청문을 복사했습니다. 원하는 Codex 채팅에 붙여 넣으세요.","Request copied. Paste it in a Codex chat.");
    } catch {
      if (stamp!==epoch) return;
      $("review-payload").open = true;
      const pre=$("review-prompt");
      pre.focus();
      window.getSelection().selectAllChildren(pre);
      status.textContent=t("선택된 요청문을 Ctrl+C로 복사하세요.","Press Ctrl+C to copy the selected request.");
    }
  };
  setup.onclick = () => {box.close(); window.usageApp.openSetup();};
  run.onclick = async () => {
    if (!draft?.ready || running || run.disabled) return;
    const stamp = epoch;
    running = true;
    run.disabled = true;
    copy.disabled = true;
    sync();
    status.textContent=t("확인 후 한 번만 요청합니다. 창을 닫아도 전송한 요청은 취소되지 않습니다.","One request after confirmation. Closing does not cancel a sent request.");
    try {
      const answer = await window.usageApp.requestReview(draft.id);
      if (stamp!==epoch || !box.open) return;
      recent = {prompt:draft.prompt,scope:draft.scope,local:draft.local,at:performance.now(),answer};
      showAnswer(answer);
      status.textContent=t("분석이 끝났습니다. 제안을 검토한 뒤 적용하세요.","Review complete. Check suggestions before acting.");
      $("review-result").scrollIntoView({block:"start"});
    } catch (error) {
      if (stamp!==epoch || !box.open) return;
      const errors = {
        approval:t("Codex CLI 승인이 필요합니다.","Approve the Codex CLI in setup."),
        cancelled:t("전송을 취소했습니다.","Request cancelled."),
        expired:t("미리보기가 만료됐습니다. 닫고 다시 여세요.","Preview expired. Close and reopen."),
        busy:t("다른 분석이 실행 중입니다.","Another review is running."),
        timeout:t("응답 시간이 초과됐습니다. 자동으로 다시 요청하지 않습니다.","Timed out. No automatic retry."),
      };
      status.textContent = Object.hasOwn(errors,error) ? errors[error] : t("분석을 완료하지 못했습니다. CLI 버전과 로그인을 확인하거나 요청문을 복사하세요.","Check CLI version and login or copy the request.");
      setup.hidden = error !== "approval";
    } finally {
      running=false;
      if (stamp===epoch) {
        copy.disabled = false;
        status.scrollIntoView({block:"nearest"});
      }
      sync();
    }
  };
  sync();
  return {wrap,reset,sync};
};
