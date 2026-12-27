"use strict";

// Only the copy library below can supply clipboard text. No paths, messages,
// metrics, command text or generated answers are interpolated into instructions.
window.tokenSavings = function tokenSavings({t, n, time, node, openTask}) {
  const $ = id => document.getElementById(id);
  const ideas = {
    idle: [
      t("결과 없는 대기", "Empty waits"),
      t("작업이 끝날 때 한 번만 확인", "Wait for the result"),
      m => t(`같은 작업에서 ${n(m.amount)}번 기다렸지만 새 출력이 없었습니다.`, `${n(m.amount)} waits in one task returned no output.`),
      t("빌드와 테스트는 완료 또는 실패할 때까지 기다려. 상태를 반복 조회하지 말고 실패한 단계와 관련 로그만 확인해.", "Wait for builds and tests to finish. Avoid polling. Inspect only failed steps and relevant logs."),
    ],
    repeat: [
      t("동일 입력 반복", "Repeated calls"),
      t("같은 요청은 이전 결과 재사용", "Reuse previous results"),
      m => t(`한 작업에서 같은 도구에 같은 입력을 ${n(m.amount)}번 보냈습니다.`, `One task called the same tool with identical input ${n(m.amount)} times.`),
      t("바뀌지 않은 파일과 이전 명령 결과는 다시 읽지 말고 재사용해. 변경된 부분과 필요한 검사만 확인해.", "Reuse unchanged files and prior command results. Read the diff and run necessary checks."),
    ],
    errors: [
      t("실패 반복", "Repeated failures"),
      t("첫 오류를 고친 뒤 다시 실행", "Start with the first failure"),
      m => t(`한 작업에 실패가 ${n(m.amount)}건 기록됐습니다. 같은 원인인지 먼저 확인하세요.`, `One task recorded ${n(m.amount)} failures. Check whether they share a cause.`),
      t("실패한 명령을 그대로 반복하지 마. 첫 오류와 관련된 부분만 읽고 원인을 고친 뒤 해당 검사부터 재실행해.", "Avoid unchanged retries. Read only the first relevant error, fix the cause and rerun the affected check first."),
    ],
    input: [
      t("큰 입력", "Heavy fresh input"),
      t("파일은 변경된 부분부터 읽기", "Read smaller excerpts"),
      m => t(`한 작업에 새 입력 ${n(m.uncached)}토큰, 출력 ${n(m.output)}토큰이 기록됐습니다.`, `One task used ${n(m.uncached)} fresh input and ${n(m.output)} output tokens.`),
      t("파일 전체 대신 관련 함수와 변경분부터 읽어. 긴 로그는 실패 지점 주변 20줄만 보고 필요할 때 범위를 넓혀.", "Read relevant functions and diffs first. Start with 20 lines around a failure and expand only if needed."),
    ],
    long: [
      t("긴 대화", "Long context"),
      t("다음 단계는 새 대화에서 시작", "Start the next phase in a new chat"),
      m => t(`한 작업에서 캐시를 포함해 20만 토큰 이상인 입력이 ${n(m.amount)}회 있었습니다.`, `One task had ${n(m.amount)} inputs of 200k+ tokens, including cache.`),
      t("새 대화에서 이어갈 수 있게 목표, 변경 파일, 검사 결과, 남은 작업만 5줄로 정리해. 원문과 민감 정보는 빼줘.", "Write a 5-line handoff with the goal, changed files, test results and remaining work. Omit raw logs and sensitive data."),
    ],
    clear: [
      t("점검 완료", "No strong signals"),
      t("반복 작업이 눈에 띄지 않습니다", "No repeated work stands out"),
      () => t("이 기간에 점검 기준을 넘은 작업이 없습니다.", "No tasks crossed a review threshold for this period."),
      t("필요한 파일과 변경분부터 읽고, 중복 조회는 줄여줘. 필수 검사는 유지하고 결과와 남은 문제만 짧게 알려줘.", "Read relevant files and diffs first. Avoid duplicate lookups, keep required checks and report only results and remaining issues."),
    ],
  };
  const status = $("saving-status");
  const body = $("saving-body");
  const choices = $("signal-choices");
  const picker = $("signal-picker");
  picker.onchange=()=>{
    const choice=options.find(o=>o.kind===picker.value);
    if(choice){pinned=true;show(choice);}
  };
  const note = $("copy-note");
  const field = $("action-copy");
  const copy = $("copy-action");
  const initial = t("로컬 분석 · 추가 토큰 0개", "Local analysis · 0 tokens");
  const copyText = t("문장 복사", "Copy instruction");
  let selected = "", generation = 0, signature = "", options = [];
  let pinned = false;
  let returningTo = "";
  $("savings-title").textContent=t("점검 항목", "What can I reduce?");
  $("token-label").textContent=t("사용 토큰", "Total tokens");
  $("copy-label").textContent=t("다음 요청에 쓸 문장", "Paste into your next request");
  function resetCopy() {
    generation++;
    copy.disabled=false;
    note.textContent=initial;
    copy.textContent=copyText;
  }
  function show(option) {
    const [label,title,proof,snippet] = ideas[option.kind];
    if (option.kind !== selected) {
      resetCopy();
      field.value=snippet;
      selected=option.kind;
    }
    picker.value=selected;
    for (const button of choices.children) {
      button.setAttribute("aria-pressed",String(button.dataset.reason===selected));
    }
    $("action-eyebrow").textContent=label;
    $("action-title").textContent=title;
    const eg = option.example;
    $("action-proof").textContent=proof(eg);
    const source = $("action-source");
    source.hidden = !eg;
    source.disabled = !eg?.session;
    source.onclick = eg?.session ? () => { returningTo = selected; openTask(eg); } : null;
    source.title = eg?.session ? t("세션에서 해당 작업 열기", "Open this task in its session") : "";
    source.replaceChildren();
    if (eg) {
      const provider=eg.provider==="codex" ? "Codex" : "Claude";
      const stamp = eg.at == null ? eg.date : eg.date+" "+time(eg.at).slice(0,5);
      source.append(node("span","",provider),node("bdi","",eg.name||t("미분류","Unassigned")),node("span","",`${stamp} · #${eg.number}`));
    }
  }
  function clear(message="") {
    selected=signature="";
    pinned=false;
    options=[];
    field.value="";
    resetCopy();
    choices.replaceChildren();
    picker.replaceChildren();
    $("action-source").onclick=null;
    $("action-source").replaceChildren();
    status.hidden=!message;
    status.textContent=message;
    body.hidden=true;
  }
  function render(report) {
    if (!report.count) {
      clear(t("이 기간에는 기록이 없습니다. 전체 기간을 선택해 보세요.", "No records in this period. Try All time."));
      return;
    }
    const next = JSON.stringify(report);
    if (signature === next) return;
    signature=next;
    status.hidden=true;
    body.hidden=false;
    $("token-total").textContent=n(report.tokens);
    const parts=[report.fresh,report.output,report.cache];
    const base=parts.reduce((a,b)=>a+b,0)||1;
    const tokenLabels=[t("새 입력","Fresh input"),t("출력","Output"),t("캐시 읽기","Cache read")];
    const pct = Math.min(100,report.cache / Math.max(1,report.tokens)*100);
    const share=pct>99.9&&pct<100 ? ">99.9" : pct.toFixed(1);
    $("token-cache").textContent=t(`캐시 읽기 ${share}%`,`${share}% cache reads`);
    $("token-parts").replaceChildren(...parts.map((value,i)=>{
      $("composition").children[i].style.flexGrow=String(value/base);
      const part=node("span","",tokenLabels[i]+" ");
      part.append(node("b","",n(value)));
      return part;
    }));
    options=report.reasons;
    const previousFocus=document.activeElement?.dataset.reason;
    const buttons=options.map(option=>{
      const btn=node("button","reason-choice");
      btn.type="button";
      btn.dataset.reason=option.kind;
      btn.append(node("span","",ideas[option.kind][0]),node("strong","",t(`${n(option.count)}건`,option.count===1 ? "1 task" : `${n(option.count)} tasks`)));
      btn.onclick=()=>{pinned=true;show(option);};
      return btn;
    });
    choices.replaceChildren(...buttons);
    picker.hidden=!options.length;
    const labels=buttons.map(b=>b.firstChild.textContent+" · "+b.lastChild.textContent);
    if (picker.options.length !== labels.length || labels.some((title,i)=>picker.options[i].textContent!==title)) {
      picker.replaceChildren(...labels.map((text,i)=>new Option(text,options[i].kind)));
    }
    if (previousFocus) buttons.find(b=>b.dataset.reason===previousFocus)?.focus({preventScroll:true});
    $("signal-note").textContent=t(`작업 ${n(report.count)}개 중 ${n(report.flagged)}개 점검 · 항목 중복 가능`,`${n(report.flagged)} of ${n(report.count)} tasks flagged · signals may overlap`);
    $("savings-title").textContent=options.length?t("점검 항목", "What can I reduce?"):t("점검 완료", "Review complete");
    const prior = returningTo || (pinned && selected);
    const restore = options.find(o=>o.kind===prior);
    returningTo="";
    pinned=Boolean(restore);
    show(restore || options[0] || {kind:"clear"});
  }
  copy.onclick=async()=>{
    if (!selected || copy.disabled) return;
    const ticket=generation;
    copy.disabled=true;
    try{
      await navigator.clipboard.writeText(ideas[selected][3]);
      if (ticket!==generation) return;
      copy.textContent=t("복사 완료","Copied");
      note.textContent=t("다음 요청에 붙여 넣으면 됩니다.", "Paste it into your next request.");
    } catch {
      if (ticket!==generation) return;
      field.focus();
      field.select();
      note.textContent=t("Ctrl+C로 복사하세요.", "Press Ctrl+C to copy.");
    } finally {
      if(ticket===generation){
        copy.disabled=false;
        setTimeout(()=>{if(ticket===generation) resetCopy();},3500);
      }
    }
  };
  return {render,clear};
};
