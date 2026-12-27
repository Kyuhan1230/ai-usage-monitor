"use strict";

// Opt-in visual design lab. Use in the fixture-only renderer. No sessions or network requests.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

function seed() {
  const when = Date.now();
  const status = {captured_at:new Date(when).toISOString()};
  const cap = (n, h) => ({remaining_percent:n,resetAtMs:when + h*3600000});
  const sample = (limits) => ({connected:true,ageMs:0,status,limits});
  const day = (ago) => new Date(when + 32400000 - 86400000 * ago).toISOString().slice(0,10);
  const rows = Array.from({length:12}, (_,i) => {
    const inputTokens=96532-i*3800, outputTokens=16729-i*935, cachedInputTokens=86412-i*3429;
    return {date:day(i>>1), model:i%2 ? "claude-sonnet-4-5" : "gpt-5.5",provider:i%2?"claude":"codex",
      inputTokens,outputTokens,cachedInputTokens,cacheCreationInputTokens:0,totalTokens:inputTokens+outputTokens,
      estimatedUsd:null};
  });
  window.__meterChanges={
    codex:sample({five_hour:cap(64,2.5),weekly:cap(87,84)}),
    claude:sample({five_hour:cap(14,1.5),seven_day:cap(92,60)}),
    analytics:{generatedAt:status.captured_at,providers:{codex:{comparison:{todayTokens:218413}}},usage:{rows}}
  };
  const report = window.__report;
  window.__report = (query) => {
    const r=report(query);
    const clean=(s)=>s==="input-<img onerror=bad>"?"catalog-api":s;
    if (query.savings) {
      r.count=7;
      r.flagged=3;
      r.reasons.forEach((reason,i)=>{
        reason.count=i===1?2:1;
        reason.example.at=Date.parse(day(1)+"T14:00:00+09:00");
        reason.example.date=day(1);
        reason.example.amount=[8,4,2,93200,5][i];
        if(i===2) {
          reason.example.number=2;
          reason.example.at+=180000;
        }
      });
    } else {
      const extra=1005850;
      r.tokens+=extra;
      if(!query.directory||query.directory==="p1")r.selectedTokens+=extra;
      for (const group of r.projects) {
        group.name=clean(group.name);
        if(group.key==="p1"){group.codex+=extra;group.tokens+=extra;}
        if(query.group==="session") group.name = "Codex · "+day(1)+" · "+["7c432f","4b2a11","91ed3a","601bfc","cee842"][r.projects.indexOf(group)];
      }
      for (const task of r.tasks) {
        task.directory=clean(task.directory);
        if(task.key==="p1"){
          task.date=day(1);
          task.at=Date.parse(day(1)+"T14:00:00+09:00")+(task.number-1)*180000;
        }
        if(task.number===1 && task.key==="p1"){
          task.idle=8; task.waits=9; task.afterIdleTokens=48250; task.tokens+=extra;task.cached+=extra;
          task.longInputs=5;
        }
      }
      if(query.group==="session" && query.directory) r.selectedName=r.projects.find(row=>row.key===query.directory)?.name;
    }
    return r;
  };
}

// Score a rendered, interactive view. Coordinates come from the renderer, not the CSS declarations.
function measure(rootSelector, targetSelector, requiredSelector, ideal) {
  const root=document.querySelector(rootSelector);
  if(!root) throw Error('Missing surface '+rootSelector);
  const targets=[...root.querySelectorAll(targetSelector)].filter(e=>e.getClientRects().length);
  const mustSee=[...root.querySelectorAll(requiredSelector)].filter(e=>e.getClientRects().length);
  if(!targets.length || !mustSee.length) throw Error("Missing control: "+targetSelector);
  const controls=targets.map(e=>e.getBoundingClientRect());
  const minTarget=Math.min(...controls.map(r=>Math.min(r.width,r.height)));
  const clipped=targets.filter(e=>e.scrollWidth>e.clientWidth+1 || e.scrollHeight>e.clientHeight+1).length;
  const collisions=controls.reduce((count,r,i)=>count+controls.slice(i+1).filter(s=>
    Math.min(r.bottom,s.bottom)-Math.max(r.top,s.top)>1 && Math.min(r.right,s.right)-Math.max(r.left,s.left)>1).length,0);
  const overflow=Math.max(0,document.documentElement.scrollWidth-innerWidth);
  const reach=Math.ceil(Math.max(...mustSee.map(e=>e.getBoundingClientRect().bottom)));
  const scroll=Math.max(0,reach-innerHeight);
  const outside=controls.filter(r=>r.left < -1 || r.right>innerWidth+1).length;
  const penalty=1000*(outside+collisions+clipped+overflow) + scroll*2 + 30*Math.max(0,28-minTarget) + Math.abs(ideal-minTarget);
  return {minTarget,clipped,collisions,overflow,outside,reach,scroll,penalty};
}

module.exports = async function design({navigate,evaluate,cdp,wait,output}) {
  const out=path.join(output,"ux");
  fs.mkdirSync(out,{recursive:true});
  await cdp("Page.addScriptToEvaluateOnNewDocument",{source:"("+seed.toString()+")()"});
  const click=async selector=>{await evaluate("document.querySelector("+JSON.stringify(selector)+").click()");await wait(24);};
  const capture=async name=>{
    const snap=await cdp("Page.captureScreenshot",{format:"png",fromSurface:true});
    fs.writeFileSync(path.join(out,name+".png"),Buffer.from(snap.data,"base64"));
  };
  const sizes=(width,height,deviceScaleFactor=1)=>cdp("Emulation.setDeviceMetricsOverride",{width,height,deviceScaleFactor,mobile:false});
  const cases=[
    ["잔량","quota",".shell",".meter-head","#claude-seven-day",36,i=>".meter{padding-block:"+(8+i*2)+"px}.meter-head{min-height:"+(28+i*2)+"px}"],
    ["수신 상태","idle",".shell",".meter-head","#claude-toggle",36,i=>".meter-head{min-height:"+(28+i*2)+"px}.state{font-size:"+(11+i*.5)+"px}"],
    ["보기 설정","options","#options",".actions button",".actions",32,i=>"#options label,.actions button{min-height:"+(24+i*2)+"px}#options{padding:"+(6+i)+"px}"],
    ["절약","savings","#savings-view",".reason-choice","#copy-action",44,i=>".reason-choice{min-height:"+(32+i*2)+"px}.focus-grid{padding-top:"+(16+i*3)+"px}"],
    ["문장 복사","copy","#savings-view","#copy-action","#copy-action",40,i=>"#copy-action{min-height:"+(28+i*2)+"px}.action-snippet{margin-top:"+(12+i*2)+"px}"],
    ["프로젝트","projects","#projects-view",".folder","#open-review",80,i=>".pick-row .folder{padding-block:"+(6+i*2)+"px;gap:"+(4+i)+"px}"],
    ["세션","sessions","#projects-view",".task summary",".task[open]",88,i=>".task summary{padding-block:"+(6+i*2)+"px;gap:"+(4+i)+"px}"],
    ["디렉터리","folders","#projects-view","#project-search","#project-search",36,i=>"#project-search{min-height:"+(26+i*2)+"px}.directories .pane-head{padding-block:"+(8+i*2)+"px}"],
    ["선택 분석","review","#review","footer button:enabled","#copy-review",36,i=>"#review footer button{min-height:"+(26+i*2)+"px}#review footer{padding-block:"+(6+i*2)+"px}"],
    ["날짜·모델","models","#models-view","tbody tr","tbody tr:nth-child(5)",48,i=>"td{padding-block:"+(6+i*2)+"px}"]
  ];
  const journal=[];
  for(const [category,name,root,targets,required,ideal,variant] of cases) {
    const mini=["quota","idle","options"].includes(name);
    const width=mini?448:1180, height=mini?244:760;
    await navigate(mini?"compact.html":"details.html",width,height,1);
    if(name==="idle") await evaluate("Object.assign(window.__meterChanges.codex,{ageMs:6240000});window.__meterChanges.claude.limits={};window.__notify()");
    if(name==="options") await click("#more");
    if(name==="copy") await click("[data-reason=repeat]");
    if(name==="folders") await click("[data-group=directory]");
    if(name==="projects" || name==="review") await click("#show-projects");
    if(name==="sessions") await click("#action-source");
    if(name==="models") await click("#show-models");
    if(name==="review"){await click(".pick input");await click("#open-review");}
    await evaluate("document.fonts.ready.then(()=>true)");
    const inspect="("+measure.toString()+")("+[root,targets,required,ideal].map(x=>JSON.stringify(x)).join(",")+")";
    const baseline=await evaluate(inspect);
    assert.equal(baseline.overflow+baseline.outside+baseline.collisions,0,name+" geometry");
    let best=baseline;
    await evaluate("window.__style=document.head.appendChild(document.createElement('style'))");
    for(let i=0;i<10;i++){
      const css=variant(i);
      await evaluate("window.__style.textContent="+JSON.stringify(css));
      await evaluate("new Promise(done=>requestAnimationFrame(()=>done(true)))");
      const metrics=await evaluate(inspect);
      const accepted=metrics.penalty < best.penalty;
      if(accepted) best=metrics;
      journal.push({step:journal.length+1,category,name,css,metrics,accepted,baseline,best});
    }
    await evaluate("window.__style.remove()");
    await wait(30);
    if(name==="copy") {
      await click("#copy-action");
      assert(await evaluate("window.__copied===document.getElementById('action-copy').value"));
    }
    if(name==="sessions") assert(await evaluate("document.querySelector('.task[open]')?.dataset.target==='true'"));
    if(name==="folders") await click(".task summary");
    const h=mini?Math.max(name==="options"?204:160,await evaluate("window.__fitHeight || 244")):height;
    await sizes(width,h,mini?2:1.5);
    await wait(80);
    assert(await evaluate("!/NaN|undefined|\\[object Object\\]/.test(document.body.innerText)"),name+" invalid copy");
    await capture(name);
    if (name==="models") {
      await click("[data-sort=totalTokens]");
      assert(await evaluate("document.querySelector('th[aria-sort=descending] [data-sort]').dataset.sort==='totalTokens'"));
      await click("[data-sort=totalTokens]");
      assert(await evaluate("document.querySelector('th[aria-sort=ascending] [data-sort]').dataset.sort==='totalTokens'"));
      await evaluate("document.getElementById('period').value='1';document.getElementById('period').dispatchEvent(new Event('change'))");
      assert.equal(await evaluate("document.querySelectorAll('#rows tr').length"),2);
    }
    if(name==="quota" || name==="savings" || name==="folders"){
      await evaluate("document.documentElement.dataset.theme='light'");
      await wait(120);
      await capture(name+"-light");
    }
    if(name==="savings" || name==="quota") {
      await sizes(mini?320:390,mini?272:780,1.5);
      await wait(100);
      await capture(name+"-narrow");
    }
    for(const w of (mini?[320,366,405,448]:[360,650,741,960,1180])){
      await sizes(w,mini?272:760,1);
      await wait(28);
      const check=await evaluate("({width:document.documentElement.scrollWidth,clipped:[...document.querySelectorAll('.switch button,.titlebar button,.reason-choice,#copy-action,#only-flagged,.actions button')].filter(b=>b.getClientRects().length && b.scrollWidth>b.clientWidth+1).map(b=>b.textContent)})");
      assert(check.width<=w && !check.clipped.length, name+" at "+w+" "+JSON.stringify(check));
    }
    assert(await evaluate("!window.__sent.length"));
  }
  assert.equal(journal.length,100);
  fs.writeFileSync(path.join(out,"iterations.json"),JSON.stringify(journal,null,2)+"\n");
  console.log("UX iterations",journal.length);
};
