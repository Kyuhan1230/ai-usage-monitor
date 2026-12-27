"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

function fixture() {
  window.__usageDelta = 0;
  Object.defineProperty(navigator,"clipboard",{value:{writeText:async s=>{
    if(window.__blockCopy) throw new Error("denied");
    window.__copied=s;
  }}, configurable:true});
  window.__sent=[];
  window.__previews=0;
  window.__ready=true;
  window.__draft=selection=>{
    window.__previews++;
    window.__selection=selection;
    const stats={tasks:2,tokens:700240,cacheRead:620000,freshInput:80200,output:40,
      records:13,longInputs:5,emptyWaits:4,maxIdentical:1,failures:0,flagged:1};
    return {ready:window.__ready,id:14,prompt:"Only aggregate counts for G1",groups:[{
      id:"G1",name:window.__ready ? "Codex · 2026-12-26 · 4a967f" : "<img src=x onerror=bad>",stats,
      tasks:[{id:"G1.1",provider:"codex",session:"4a967f",at:null,date:"2026-12-26",number:3,stats}]
    }]};
  };
  window.__requestReview=id=>{window.__sent.push(id);return "<img src=x> no HTML";};
  window.__projectCalls = [];
  window.__report = (q) => {
    window.__projectCalls.push(q);
    if(q.savings) {
      const eg={provider:"codex",name:window.__badLabel?"<img onerror=bad>":"weather-station",at:Date.UTC(2026,11,26,8,34,12),date:"2026-12-26",number:5,amount:8,uncached:93200,output:2300};
      const reasons=["idle","repeat","errors","input","long"].map((kind,i)=>({kind,count:i%3+1,total:14,example:{...eg,amount:8+i}}));
      return {tokens:1483200+window.__usageDelta,cache:1120000,fresh:290000+window.__usageDelta,output:73200,count:window.__noRecords?0:24,flagged:window.__clean?0:6,reasons:window.__clean?[]:reasons};
    }
    const folders = [
      ["p1", "weather-station", 264830 + window.__usageDelta, 12400, 2],
      ["p2", "설계 도구", 48120, 74200, 0],
      ["p3", "studio", 45100, 0, 1],
      ["p4", "input-<img onerror=bad>", 0, 32100, 0],
      ["", "", 600, 0, 0],
    ].map(([key, name, codex, claude, flagged]) => ({
      key, name: q.reveal && name ? "D:/work/" + name : name,
      codex, claude, flagged, tokens: codex+claude, count: key === "p1" ? 3 : 1,
    }));
    const tasks = folders.flatMap((dir, idx) => Array.from({length: dir.count}, (_, i) => ({
      provider: i === 2 || !dir.codex ? "claude" : "codex", key:dir.key,
      directory:dir.name, number:i+1, model:i===2 || !dir.codex ? "claude-sonnet-4-5" : "gpt-5.5",
      at:Date.UTC(2026,11,26-idx,5,i*3+idx), date:`2026-12-2${6-idx}`,
      tokens:dir.count === 1 ? dir.tokens : [201410 + window.__usageDelta, 63420, 12400][i],
      output:2310, uncached:93200, cached:105900, calls:14, errors:2, events:8, maxSame:4,
      kind:["run","edit","read"][i], sameKind:"run", largeInput:idx === 0 && i===0,
      repeated:i===0 && dir.flagged>0, failures:i===1,
    }))).filter(task => q.directory===null || task.key===q.directory);
    const flags = tasks.filter(task => task.largeInput || task.repeated || task.failures);
    const projects = folders.filter(dir => dir.name.includes(q.search));
    return {
      tokens:folders.reduce((a,b)=>a+b.tokens,0), projectCount:folders.length, count:7, matched:projects.length,
      selectedName:folders.find(dir=>dir.key===q.directory)?.name ?? null,
      selectedTokens:tasks.reduce((a,b)=>a+b.tokens,0), selectedFlagged:flags.length, selectedCount:tasks.length,
      projects, tasks:q.onlyFlagged ? flags : tasks, taskCount:tasks.length, taskPage:0, projectPage:0, pageSize:20,
    };
  };
}

async function testProjects({navigate, evaluate, cdp, wait, output}) {
  await cdp("Page.addScriptToEvaluateOnNewDocument", {source:`(${fixture.toString()})();`});
  await navigate("details.html",1180,760,1);
  const read = (selector,property="textContent") => evaluate(`document.querySelector(${JSON.stringify(selector)}).${property}`);
  const click = async selector => {
    await evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
    await wait(40);
  };
  const capture = async name => {
    const result=await cdp("Page.captureScreenshot",{format:"png"});
    fs.writeFileSync(path.join(output, name+".png"),Buffer.from(result.data,"base64"));
  };
  assert.equal(await read("#savings-view","hidden"),false);
  assert.equal(await read("#period","value"),"7");
  assert.equal(await read("#token-total"),"1,483,200");
  assert.equal(await evaluate("window.__projectCalls.at(-1).savings"),true);
  assert.equal(await read("#refresh","hidden"),true);
  await capture("savings");
  await click("#copy-action");
  assert.equal(await evaluate("window.__copied"),await read("#action-copy","value"));
  assert(!(await evaluate("window.__copied")).includes("weather-station"));
  await click("[data-reason=long]");
  const before=await evaluate("window.__projectCalls.length");
  await evaluate("window.__badLabel=true; (async()=>{for(let i=0;i<100;i++){window.__usageDelta++;await window.__notify(); await Promise.resolve();}})()");
  await wait(65);
  assert.equal(await read("#token-total"),"1,483,300");
  assert.equal(await evaluate("window.__projectCalls.length")-before,100);
  assert.equal(await evaluate("document.querySelectorAll('#action-source img').length"),0);
  assert.match(await read("#action-copy","value"),/새 대화/);
  await evaluate("window.__blockCopy=true");
  await click("#copy-action");
  assert.match(await read("#copy-note"),/Ctrl\+C/);
  await evaluate("window.__clean=true; window.__notify()");
  await wait(30);
  assert.equal(await evaluate("document.querySelectorAll('.reason-choice').length"),0);
  await evaluate("window.__noRecords=true; window.__notify()");
  await wait(30);
  assert.equal(await read("#saving-body","hidden"),true);
  assert.equal(await read("#action-copy","value"),"");
  assert.equal(await evaluate("window.__sent.length"),0);
  assert.equal(await evaluate("Boolean(window.__selection)"),false);
  await evaluate("window.__badLabel=window.__blockCopy=window.__noRecords=window.__clean=false; window.__usageDelta=0");
  await click("#show-projects");
  assert.strictEqual(await evaluate("document.querySelectorAll('.folder').length"),5);
  assert.strictEqual(await evaluate("document.querySelectorAll('#project-list img').length"),0);
  assert(!(await read("#project-list")).includes("D:/work"));
  await click("#scope-picker [data-group=project]");
  assert.equal(await evaluate("window.__projectCalls.at(-1).group"),"project");
  await click(".pick input");
  assert.equal(await read("#open-review","disabled"),false);
  await evaluate("window.__usageDelta=100;window.__notify()");
  await wait(60);
  assert.equal(await read(".pick input","checked"),true);
  await click("#scope-picker [data-group=session]");
  assert.equal(await read("#path-option","hidden"),true);
  assert.equal(await read("#project-search","placeholder"),"세션 검색");
  assert.equal(await read("#open-review","disabled"),true);
  await click(".pick input");
  await click("#open-review");
  assert.equal(await read("#review","open"),true);
  assert.equal(await evaluate("window.__sent.length"),0);
  assert.equal(await evaluate("window.__selection.group"),"session");
  assert.equal(await evaluate("window.__selection.keys.join()"),"p1");
  assert.equal(await evaluate("document.querySelectorAll('#review img').length"),0);
  assert((await read("#review-groups")).includes("빈 대기"));
  await capture("selected-review");
  await click("#send-review");
  await click("#send-review");
  assert.equal(await evaluate("window.__sent.join()"),"14");
  assert.equal(await evaluate("document.querySelectorAll('#review img').length"),0);
  assert((await read("#review-answer")).includes("<img"));
  await click("#close-review");
  await click("#open-review");
  assert.equal(await read("#send-review","disabled"),true);
  assert.equal(await read("#review-result","hidden"),false);
  await click("#send-review");
  // Preview, close and reopen the same selection 100 times in total.
  await evaluate(`(async()=>{for(let i=0;i<98;i++){
    document.querySelector('#close-review').click();
    document.querySelector('#open-review').click();
    await Promise.resolve();await Promise.resolve();await Promise.resolve();
    document.querySelector('#send-review').click();
  }})()`);
  await wait(40);
  assert.equal(await read("#review-result","hidden"),false);
  assert.equal(await evaluate("window.__sent.length"),1);
  assert.equal(await evaluate("window.__previews"),100);
  await click("#close-review");
  await evaluate("window.__ready=false");
  await click("#open-review");
  assert.equal(await read("#send-review","disabled"),true);
  assert.equal(await read("#review-setup","hidden"),false);
  assert.equal(await evaluate("document.querySelectorAll('#review img').length"),0);
  assert((await read("#review-groups")).includes("<img"));
  assert.equal(await read("#copy-review","disabled"),false);
  await click("#close-review");
  await click("#scope-picker [data-group=directory]");
  assert.equal(await read("#open-review","disabled"),true);
  await click(".task summary");
  await capture("project-list");
  await click(".folder");
  await click("#only-flagged");
  assert.strictEqual(await evaluate("document.querySelectorAll('.task').length"),2);
  assert.strictEqual(await read("#task-heading"),"weather-station");
  await evaluate("window.__usageDelta=300; window.__notify()");
  await wait(60);
  assert.strictEqual(await read(".task","open"),true);
  assert.strictEqual(await read(".task .digits"),"201,710");
  await click("#reveal-paths");
  assert((await read("#project-list")).includes("D:/work"));
  await click("#reveal-paths");
  assert(!(await read("#project-list")).includes("D:/work"));
  await click("#all-projects");
  await click(".filter[data-provider=codex]");
  assert.strictEqual(await evaluate("window.__projectCalls.at(-1).provider"),"codex");
  await evaluate("const sel=document.querySelector('#period');sel.value='7';sel.dispatchEvent(new Event('change'))");
  assert.strictEqual(await evaluate("window.__projectCalls.at(-1).days"),7);
  await evaluate("const box=document.querySelector('#project-search');box.value='studio';box.dispatchEvent(new Event('input'))");
  await wait(300);
  assert.strictEqual(await evaluate("document.querySelectorAll('.folder').length"),1);
  await click("#show-models");
  assert.strictEqual(await read("#models-view","hidden"),false);
  await click("#show-projects");
  assert.strictEqual(await read("#projects-view","hidden"),false);
  await evaluate("localStorage.setItem(window.usageLanguage.STORAGE_KEY,'en')");
  await navigate("details.html",360,740,1);
  await evaluate("document.documentElement.dataset.theme='light'");
  await wait(60);
  assert(await evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth"));
  assert(await evaluate("document.querySelector('#copy-action').getBoundingClientRect().bottom < innerHeight"));
  await capture("savings-mobile");
  await evaluate("const pick=document.querySelector('#signal-picker');pick.value='repeat';pick.dispatchEvent(new Event('change'));window.__monitor=false;window.__notify()");
  await wait(30);
  assert.match(await read("#action-copy","value"),/Reuse unchanged/);
  assert.equal(await read("#refresh","hidden"),false);
  assert((await read("#copy-note")).includes("0 tokens"));
  await click("#show-projects");
  assert((await read("#project-summary")).includes("tokens"));
  await capture("project-mobile");
  await click(".pick input");
  await click("#open-review");
  assert(await evaluate("document.querySelector('#review').scrollWidth <= document.querySelector('#review').clientWidth"));
  await capture("selected-mobile");
  await click("#close-review");
  await evaluate("localStorage.setItem(window.usageLanguage.STORAGE_KEY,'ko')");
  await navigate("compact.html",340,680,1);
  assert.equal(await read("#open-details"),"토큰 절약");
  assert(await evaluate("const action=document.getElementById('open-details');action.scrollWidth<=action.clientWidth&&action.getBoundingClientRect().right<=innerWidth"));
  await capture("savings-entry");
}

module.exports = testProjects;
