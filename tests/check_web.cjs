// Local HTTPS fixture only. Each context and authenticator is disposable.
const {createRequire} = require("node:module");
const {chromium} = createRequire(require.resolve("../ui/package.json"))("playwright");
const {resolve} = require("node:path");
const fs = require("node:fs");
const assert = require("node:assert/strict");
const {site, ticket, code} = JSON.parse(fs.readFileSync(0, "utf8"));
assert(/^https:\/\/localhost:\d+$/.test(site));
const shots = process.env.CP_WEB_SCREENSHOTS;
const faults = [];
const capture = async (page, view) => {
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), view + " overflow");
  if (shots) await page.screenshot({path:resolve(shots, view + ".png"), fullPage:true, animations:"disabled"});
};

async function testPage(browser, mobile, origin=site) {
  const context = await browser.newContext({
    ignoreHTTPSErrors:true, viewport:mobile ? {width:375,height:812} : {width:1280,height:890}
  });
  const page = await context.newPage();
  page.setDefaultTimeout(8000);
  page.on("pageerror", error => faults.push(error.name));
  page.on("dialog", dialog => dialog.accept());
  await context.route("**/*", route => {
    const url = new URL(route.request().url());
    if (url.origin === origin) return route.continue();
    if (url.origin === "https://example.invalid")
      return route.fulfill({contentType:"text/html",body:'<a href="' + site + '/">open</a>'});
    faults.push("external request");
    return route.abort();
  });
  return page;
}

async function post(page, path) {
  return await page.evaluate(async path => (await fetch(path,{
    method:"POST",headers:{"Content-Type":"application/json"},body:"{}"
  })).status, path);
}

async function openManagement(page) {
  await page.locator("#dashboard-link").click();
  await page.locator("#logout").waitFor();
  assert.equal(new URL(page.url()).search,"?view=devices");
}

// Exercise the owner build with a real read-only kernel and loopback inventory.
// Model messages are intercepted here, never delivered to a live Pi.
async function checkSpaces(page,label) {
  const reads=[],prompts=[];
  const observe=request=>{
    if(new URL(request.url()).pathname==="/api/resources")reads.push(request.postDataJSON().node);
  };
  page.on("request",observe);
  await page.route("**/api/chat",route=>route.fulfill({json:{supports_selection:true,turns:prompts.map(p=>({...p,state:"done",reply:"本机对话回执"}))}}));
  await page.route("**/api/chat/send",route=>{
    prompts.push(route.request().postDataJSON());
    return route.fulfill({json:{}});
  });
  const ready=()=>page.locator('#sites button:visible').first().waitFor();
  const detail=name=>page.locator("#overview h1").filter({hasText:name}).waitFor();
  const pick=(id)=>page.locator('.asset[data-id="'+id+'"]').click();
  const siteButton=(id)=>page.locator('.site-label[data-id="'+id+'"]');
  const digital=name=>page.locator("#identity h1").filter({hasText:name}).waitFor();
  await page.locator(".globe-link").click();
  await ready();
  await detail("管理机 A");
  assert.equal(await page.locator("#resource-count").innerText(),"5 台设备 · 1 个项目");
  assert.equal(await page.locator("#sites button:visible").count(),4);
  assert.equal(await page.locator("#sites [data-id='21']").count(),0);
  assert.equal(await page.locator("#overview .read-capacity").count(),0);
  assert.equal(await page.locator(".inspect-services:visible,#intent:visible").count(),0);
  await capture(page,label+"-earth");
  assert.deepEqual(reads,[]);
  assert.deepEqual(prompts,[]);
  if(label==="small"){
    await page.locator("#catalog-toggle").click();
    await page.locator("#resources.drawer").waitFor();
    await pick(21);
    await detail("本机 Mac");
    assert.equal(await page.locator("#catalog-toggle").getAttribute("aria-expanded"),"false");
  }
  await siteButton(31).click();
  await detail("香港 B");
  assert.match(await page.locator("#overview").innerText(),/观察端 获准查询 东京节点服务/);
  assert.equal(await page.locator(".asset[aria-pressed=true]").getAttribute("data-id"),"31");
  const route=page.locator("#resource-path");
  await route.locator(".path-more").click();
  await page.locator(".path-choice").filter({hasText:"获准查询"}).click();
  await detail("观察端");
  await page.locator("#site-route:not([hidden]) path[d]").waitFor();
  await page.locator('#sites .related[data-id="32"]').waitFor();
  assert.deepEqual(await route.locator(".path-node").allTextContents(),["香港 B","观察端","东京节点服务","东京 C"]);
  await route.locator(".path-verb").filter({hasText:"获准查询"}).click();
  await page.locator("#modal-title").getByText("关系依据").waitFor();
  assert.match(await page.locator("#modal .statement").innerText(),/观察端\s*获准查询\s*东京节点服务/);
  await page.locator("#close").click();
  if(label==="desktop"){
    for(const width of [320,390,768,820,1024,1280]){
      await page.setViewportSize({width,height:890});
      assert.ok(await route.evaluate(bar=>bar.scrollWidth<=bar.clientWidth&&[...bar.querySelectorAll("button span")].every(s=>s.clientWidth>12)),width+"px cross-site path");
    }
    await route.locator('[data-id="42"]').hover();
    assert.equal(await page.locator("#sites .preview").count(),2);
    await page.locator("#earth-atlas").hover();
    assert.equal(await page.locator("#sites .preview").count(),0);
    // Observe the real handoff, even if the browser finishes it before
    // the next test step. Only positions visible in both views can travel.
    await page.evaluate(()=>{
      window.travelled=[];
      new MutationObserver(entries=>{
        for(const entry of entries)for(const n of entry.addedNodes)
          if(n.classList?.contains("moving-place")&&n.getAnimations().length)window.travelled.push(n.textContent);
      }).observe(document.body,{childList:true});
    });
  }
  await capture(page,label+"-path-earth");
  await page.locator("#earth-atlas").click();
  await page.locator('#network canvas[data-selected="44"]').waitFor();
  if(label==="desktop"){
    assert.deepEqual(await page.evaluate(()=>window.travelled.sort()),["东京 C","香港 B"]);
    await route.locator('[data-id="42"]').evaluate(b=>b.focus());
    assert.equal(await page.locator("#directory .asset.preview").count(),3);
    await page.keyboard.press("Enter");
  }else await route.locator('[data-id="42"]').click();
  await page.locator('#network canvas[data-selected="42"]').waitFor();
  await route.getByText("获准查询").waitFor();
  if(label==="desktop"){
    assert.equal(await page.evaluate(()=>document.activeElement.dataset.id),"42");
    assert.equal(await page.locator("#directory .asset.preview").count(),0);
    await page.reload();
    await page.locator('#network canvas[data-selected="42"]').waitFor();
    await route.getByText("获准查询").waitFor();
  }
  await capture(page,label+"-path-atlas");
  await page.locator('#modes [data-mode="space"]').click();
  await page.locator('#tags .tag[aria-current="true"][data-object="42"]').waitFor();
  assert.ok(await page.locator("#tags .tag.linked").count()>=4);
  await capture(page,label+"-path-entity");
  if(label==="desktop"){
    await page.reload();
    await page.locator('#tags .tag[aria-current="true"][data-object="42"]').waitFor();
    await route.getByText("获准查询").waitFor();
    await route.locator('[data-id="32"]').click();
    await page.locator('#tags .tag[aria-current="true"][data-object="32"]').waitFor();
    await route.getByText("获准查询").waitFor();
    assert.equal(await page.locator("#by-relation").getAttribute("aria-pressed"),"true");
    await route.locator('[data-id="42"]').click();
    await page.locator('#tags .tag[aria-current="true"][data-object="42"]').waitFor();
  }
  await page.locator("#real").click();
  await detail("东京节点服务");
  await route.locator(".path-more").click();
  await page.locator(".path-choice").filter({hasText:"ClusterPilot"}).click();
  await detail("ClusterPilot");
  assert.equal(await page.locator("#directory .asset.related").count(),5);
  assert.equal(await page.locator("#sites .related,#sites [aria-pressed=true]").count(),4);
  assert.equal(await page.locator("#site-route:not([hidden])").count(),0);
  assert.equal(await page.locator("#directory .asset.preview").count(),0);
  await capture(page,label+"-path-project");
  await siteButton(31).click();
  await detail("香港 B");
  assert.deepEqual(reads,[]);
  assert.deepEqual(prompts,[]);
  await page.locator("#speech").click();
  await page.locator("#send-talk:enabled").waitFor();
  assert.match(await page.locator("#talk-context").innerText(),/香港 B/);
  assert.deepEqual(prompts,[]);
  await capture(page,label+"-bubble");
  await page.locator("#prompt").fill("查看这台机器");
  await page.locator("#send-talk").click();
  await page.locator("#chat-feed").getByText("本机对话回执").waitFor();
  assert.equal(prompts.length,1);
  assert.equal(prompts[0].prompt,"查看这台机器");
  assert.equal(prompts[0].selection,"香港 B");
  assert.equal(await page.locator("#talk-context").getAttribute("aria-pressed"),"false");
  await page.locator("#chat-feed small").getByText(/香港 B/).waitFor();
  if(label==="desktop"){
    const sent=[];
    await page.unroute("**/api/chat/send");
    await page.route("**/api/chat/send",route=>{sent.push(route.request().postDataJSON());return route.abort()});
    await page.locator("#prompt").fill("选错了，我要接入新服务器");
    await page.locator("#send-talk").click();
    await page.locator("#talk-status").getByText(/未确认接收/).waitFor();
    assert.equal(sent.length,1);
    assert.equal(sent[0].selection,null);
    await page.locator("#send-talk").click();
    await page.locator("#send-talk:enabled").waitFor();
    assert.deepEqual(sent[1],sent[0]);
    await page.locator("#talk-context").click();
    await page.locator("#send-talk").click();
    await page.locator("#send-talk:enabled").waitFor();
    assert.equal(sent[2].selection,"香港 B");
    assert.notEqual(sent[2].id,sent[0].id);
  }
  await page.keyboard.press("Escape");
  await page.locator("#conversation").waitFor({state:"hidden"});
  // The first graph read can lose its connection while switching spaces.
  // Keep the very same object and revision during a single recovery.
  const detailAttempts=[];
  if(label==="desktop")await page.route("**/api/cognition",route=>{
    const message=route.request().postDataJSON();
    if(message?.read?.op==="details" && message.read.object.id===31) {
      detailAttempts.push(message);
      if(detailAttempts.length===1)return route.abort();
    }
    return route.continue();
  });
  await page.locator("#overview .cross").click();
  await digital("香港 B");
  if(label==="desktop"){
    assert.equal(detailAttempts.length,2);
    assert.deepEqual(detailAttempts[1],detailAttempts[0]);
    await page.unroute("**/api/cognition");
  }
  assert.equal(await page.locator("#digital").getAttribute("aria-pressed"),"true");
  await page.locator(".tag.machine").filter({hasText:"香港 B"}).waitFor();
  await page.locator("#connections").waitFor();
  assert.deepEqual(await page.locator("#stack .service-card b").allTextContents(),["香港节点服务","观察端"]);
  assert.equal(await page.locator("#stack .pending-project").count(),0);
  assert.equal(await page.locator("#stack path").count(),4);
  assert.equal(await page.locator("#stack path.traced").count(),2);
  assert.equal(await page.locator("#summary #identity .cross:visible").count(),0);
  await capture(page,label+"-host");
  if(label==="desktop"){
    const app=page.locator("#stack .service-card").filter({hasText:"观察端"});
    await app.hover();
    assert.equal(await page.locator("#overview .app-link.lit").count(),1);
    assert.equal(await page.locator('#directory .asset.preview[data-id="32"]').count(),1);
    await page.locator("#ask-pi").click();
    await page.locator("#prompt").fill("对照这台设备的关系");
    await page.locator("#real").click();
    await detail("香港 B");
    await page.locator("#conversation:visible").waitFor();
    assert.ok(await page.evaluate(()=>document.querySelector("#conversation").getBoundingClientRect().top>=
      document.querySelector("#spaces").getBoundingClientRect().bottom),"chat covered the space switch");
    await page.locator("#digital").click();
    await digital("香港 B");
    assert.equal(await page.locator("#prompt").inputValue(),"对照这台设备的关系");
    assert.deepEqual(prompts.map(p=>p.prompt),["查看这台机器"]);
    await page.keyboard.press("Escape");
  }
  await page.locator("#real").click();
  await detail("香港 B");
  await ready();
  await pick(33);
  await detail("土耳其 D");
  assert.match(await page.locator("#overview").innerText(),/国家级位置/);
  assert.equal(await page.locator("#overview .read-capacity").count(),0);
  await pick(21);
  await detail("本机 Mac");
  assert.match(await page.locator("#overview").innerText(),/未登记位置/);
  assert.equal(await page.locator(".site-label[aria-pressed=true]").count(),0);
  await pick(31);
  await detail("香港 B");
  if(label==="small") await page.emulateMedia({reducedMotion:"reduce"});
  await page.locator("#patrol").click();
  if(label==="desktop") {
    await page.locator("#runner:not([hidden])").waitFor();
    await page.waitForFunction(()=>Number(document.querySelector("#journey path").getAttribute("stroke-dashoffset"))<.65);
    await capture(page,label+"-walk");
    await page.locator("#skip").click();
  }
  await page.locator("#report:visible").waitFor();
  assert.equal(await page.locator("#runner:not([hidden])").count(),0);
  assert.deepEqual(reads,["B","C"]);
  assert.match(await page.locator("#report").innerText(),/2 台取得容量/);
  assert.match(await page.locator("#overview").innerText(),/3 GiB \/ 8 GiB/);
  await capture(page,label+"-inspected");
  await page.locator("#digital").click();
  await digital("香港 B");
  assert.match(await page.locator("#identity").innerText(),/12 GiB \/ 20 GiB/);
  await page.locator(".device-home").click();
  await digital("ClusterPilot");
  await pick(32);
  await digital("东京 C");
  await page.locator("#identity .to-earth").click();
  await detail("东京 C");
  await page.locator("#overview .object-link").filter({hasText:"东京节点服务"}).first().click();
  await detail("东京节点服务");
  assert.equal(await siteButton(32).getAttribute("aria-pressed"),"true");
  await page.locator("#enlarge").click();
  await page.locator('#enlarge[aria-pressed="true"]').waitFor();
  await page.locator("#digital").click();
  await digital("东京节点服务");
  assert.equal(await page.locator('#stack .service-card[aria-pressed="true"] b').innerText(),"东京节点服务");
  assert.equal(await page.locator("#stack .base-card b").innerText(),"东京 C");
  await page.goBack();
  await detail("东京节点服务");
  assert.equal(await page.locator("#enlarge").getAttribute("aria-pressed"),"true");
  await page.goForward();
  await digital("东京节点服务");
  await page.locator("#real").click();
  await ready();
  await page.locator("#enlarge").click();
  await page.locator('#enlarge[aria-pressed="false"]').waitFor();
  if(label==="desktop"){
    // A rapid reversal invalidates the outstanding graph request and
    // preserves the most recent request instead of reopening the canvas.
    await page.evaluate(()=>{for(const id of ["digital","real","digital","real"])document.getElementById(id).click()});
    await detail("东京节点服务");
    assert.equal(await page.locator("#real").getAttribute("aria-pressed"),"true");
    assert.equal(await page.locator("#connections:visible").count(),0);
    // Permission may change while this tab is open. An old sample or an
    // old grant must not survive the next preflight.
    await pick(31);
    await page.route("**/api/inventory",async route=>{
      const current=await (await route.fetch()).json();
      current.nodes.find(n=>n.id==="B").resource_agents=[];
      return route.fulfill({json:current});
    });
    await page.locator("#overview .read-capacity").click();
    await page.locator("#skip").click();
    await page.locator("#overview").getByText(/尚未授权/).waitFor();
    await page.locator("#patrol:enabled").waitFor();
    assert.equal(await page.locator("#overview .gauge").count(),0);
    assert.deepEqual(reads,["B","C"]);
    await page.unroute("**/api/inventory");
    await page.route("**/api/inventory",route=>route.abort());
    await page.locator("#refresh").click();
    await page.locator("#directory-note").getByText(/目录暂不可用/).waitFor();
    await detail("香港 B");
    assert.equal(await page.locator("#sites button").count(),4);
    assert.equal(await page.locator("#overview .read-capacity").count(),0);
    await page.unroute("**/api/inventory");
    for(const status of [0,403,503]){
      let attempts=0;
      await page.route("**/api/cognition",route=>{
        attempts++;
        return status?route.fulfill({status,json:{}}):route.abort();
      });
      await page.locator("#refresh").click();
      await page.locator("#map-status").getByText(/重新同步/).waitFor();
      assert.equal(attempts,status?1:2);
      assert.equal(await page.locator("#sites button").count(),0);
      await page.unroute("**/api/cognition");
      await page.locator("#refresh").click();
      await ready();
    }
    assert.deepEqual(reads,["B","C"]);
    console.log("Graph read recovers once, persistent outage and HTTP errors clear the view, chat sent once");
  }
  await page.emulateMedia({reducedMotion:"no-preference"});
  await page.unroute("**/api/chat");
  await page.unroute("**/api/chat/send");
  page.off("request",observe);
  await openManagement(page);
  await page.locator("#projects-open:enabled").waitFor();
  console.log("Four mapped sites, owner chat, graph handoff, capacity grants and patrol passed",label);
}

async function checkGlobe(page, label) {
  assert.equal(new URL(page.url()).search,"");
  await page.locator("#viewport canvas[data-ready=true]").waitFor();
  await openManagement(page);
  const reads=[];
  const observe=request=>{if(new URL(request.url()).pathname.startsWith("/api/"))reads.push(request.url())};
  const link=page.locator(".globe-link");
  await link.waitFor();
  assert.equal(await link.getAttribute("href"),"/");
  await page.locator("#projects-open:enabled").waitFor();
  await capture(page,label+"-dashboard");
  if(process.env.CP_COGNITION_BROWSER==="1"){
    await page.locator(".graph-link").click();
    await page.locator("#identity h1").filter({hasText:"ClusterPilot"}).waitFor();
    assert.equal(await page.evaluate(()=>performance.getEntriesByType("resource")
      .some(e=>new URL(e.name).pathname==="/static/terrain.bin")),false);
    assert.equal(await page.locator("#range").innerText(),"全部关系 · 17 个对象");
    assert.equal(await page.locator("#organize:visible,#tasks-button:visible,#lab-button:visible,[data-tab=history]:visible").count(),0);
    await page.locator(".tag.machine").first().waitFor();
    assert.equal(await page.locator(".machine-name").count(),5);
    assert.deepEqual(await page.locator(".machine-count span").allTextContents(),["4 台服务器","1 台电脑"]);
    const levels=await page.locator(".floor-title").evaluateAll(items=>items.map(e=>[e.textContent,e.getBoundingClientRect().top]));
    assert.deepEqual(levels.map(([name])=>name),["L1设备","L2程序","L3应用","L4项目"]);
    for(let i=1;i<levels.length;i++)assert(levels[i][1]<levels[i-1][1]);
    const tags=await page.locator(".tag[data-hosts]").evaluateAll(items=>items.map(e=>({
      host:e.dataset.hosts,id:e.dataset.object,x:e.dataset.x,y:Number(e.dataset.y)
    })));
    assert.equal(tags.filter(n=>n.id===n.host).length,label==="small"?2:5);
    for(const n of tags.filter(n=>n.id!==n.host)){
      const base=tags.find(t=>t.id===n.host);
      assert(base&&n.x===base.x&&n.y>base.y);
    }
    await capture(page,label+"-cognition");
    if(label==="small"){
      assert(await page.locator("#machine-pages span").evaluate(e=>e.clientHeight<25&&e.scrollWidth<=e.clientWidth));
      for(const name of ["东京 C","本机 Mac"]){
        await page.locator('[aria-label="下一组设备"]').click();
        await page.locator(".tag.machine").filter({hasText:name}).waitFor();
      }
      assert(await page.locator('[aria-label="下一组设备"]').isDisabled());
      await page.locator(".device-home").click();
      await page.locator(".machine-name").first().waitFor();
    }
    await page.locator(".machine-name").filter({hasText:"香港 B"}).click();
    await page.locator("#identity h1").filter({hasText:"香港 B"}).waitFor();
    assert.match(await page.locator("#content").innerText(),/香港节点服务/);
    await capture(page,label+"-hongkong");
    await page.locator(".device-home").click();
    await page.locator(".machine-name").first().waitFor();
    await page.locator(".programs button").filter({hasText:"香港节点服务"}).click();
    await page.locator(".host-link").filter({hasText:"位于 香港 B"}).click();
    await page.locator("#identity h1").filter({hasText:"香港 B"}).waitFor();
    await page.locator(".device-home").click();
    await page.locator(".machine-name").first().waitFor();
    await page.locator("#by-relation").click();
    await page.locator("#depth").waitFor();
    await page.locator("#by-machine").click();
    await page.locator(".machine-name").first().waitFor();
    await page.locator('[data-mode="atlas"]').click();
    await page.locator("#network canvas[data-spatial=true]").waitFor();
    await capture(page,label+"-orb");
    await page.locator('[data-mode="list"]').click();
    await page.locator("#listing").waitFor();
    assert.match(await page.locator("#listing").innerText(),/认知引擎/);
    await page.locator('[data-mode="concept"]').click();
    await page.locator("#discover").click();
    await page.locator("#patterns").waitFor();
    await page.locator('[data-mode="projection"]').click();
    await page.locator('[data-tab="results"]').waitFor();
    await openManagement(page);
    await page.locator("#projects-open:enabled").waitFor();
    await checkSpaces(page,label);
    console.log("Protected project, atlas, catalog, patterns, query and return passed",label);
  }
  page.on("request",observe);
  if(process.env.CP_COGNITION_BROWSER==="1")await page.goto(site+"/?view=preview");
  else await link.click();
  await page.locator("#viewport canvas[data-ready=true]").waitFor();
  assert.equal(await page.locator("#node-count").innerText(),"4");
  assert.equal(await page.locator("#devices").count(),0);
  await capture(page,label+"-globe");
  await page.locator(".map-label.tokyo").click();
  await page.waitForFunction(()=>!document.body.dataset.flight);
  await page.locator('[data-view="project"]').click();
  assert.equal(await page.locator(".project-row:visible").count(),3);
  await capture(page,label+"-projects");
  await page.locator("#open-portfolio").click();
  await page.waitForFunction(()=>!document.body.dataset.flight);
  assert.match(await page.locator("#insight .brief-actions .primary").innerText(),/核对版本/);
  await capture(page,label+"-atelier");
  await page.locator('#insight [data-go="preview"]').click();
  assert.match(await page.locator("#dialog-body").innerText(),/6b037ad.*尚未发布/);
  await page.waitForFunction(()=>{
    const c=document.querySelector("#art-view canvas");
    const strip=c.getContext("2d").getImageData(0,250,c.width,1).data;
    return new Set(strip.filter((_,i)=>i%4===0)).size>40;
  });
  await page.keyboard.press("Escape");
  await page.locator("#world-dialog").waitFor({state:"hidden"});
  await page.locator('[data-lens="agents"]').click();
  await page.waitForFunction(()=>!document.querySelector("#viewport").dataset.arranging);
  assert.match(await page.locator("#insight").innerText(),/构建助手/);
  await capture(page,label+"-agent");
  assert.deepEqual(reads,[],"the globe preview must not initialize the management app");
  page.off("request",observe);
  await openManagement(page);
  console.log("Globe landing, isolated preview and management return passed",label);
}

// Same UI, isolated kernel and synthetic registry only. No release cookie,
// service grant or agent prompt is shared with the HTTPS test fixtures.
async function checkSample(browser){
  const {spawn}=require("node:child_process"),{once}=require("node:events");
  const movie=process.env.CP_SERVICE_LAB_FRAMES;
  let recording,frames;
  // Only the opt-in screencast pauses for the viewer to read each frame.
  const hold=ms=>new Promise(resolve=>setTimeout(resolve,ms));
  const child=spawn("python3",["-B",resolve(__dirname,"../scripts/service_spaces.py")],
    {stdio:["ignore","pipe","inherit"],timeout:movie?80000:30000});
  const ended=once(child,"close");
  try{
    const line=await Promise.race([once(child.stdout,"data").then(([s])=>s.toString().trim()),ended.then(()=>"")]);
    assert(/^http:\/\/127\.0\.0\.1:\d+\/#\w{32}$/.test(line),"missing temporary service page");
    const page=await testPage(browser,false,new URL(line).origin),writes=[];
    page.on("request",r=>{
      const path=new URL(r.url()).pathname;
      if(!path.startsWith("/api/"))return;
      assert.equal(path,"/api/cognition");
      const message=r.postDataJSON();
      if(message.service)writes.push(message.service);
    });
    await page.setViewportSize({width:1200,height:915});
    await page.emulateMedia({reducedMotion:"reduce"});
    await page.goto(line);
    await page.locator("#overview #intent:visible").waitFor();
    await page.locator("#viewport canvas[data-ready=true]").waitFor();
    assert.equal(new URL(page.url()).hash,"");
    assert.match(await page.locator("#overview").innerText(),/4 项服务，5 个实例/);
    assert.equal(await page.locator(".app-link").count(),4);
    assert.equal(await page.locator(".app-link.awaiting").count(),2);
    await capture(page,"sample-earth");
    await page.locator("#digital").click();
    await page.locator("#identity #intent:visible").waitFor();
    assert.equal(await page.locator("#stack path.pending").count(),2);
    assert.equal(await page.locator("#stack .project-card").count(),1);
    assert.equal(await page.locator("#stack .service-card").count(),4);
    await capture(page,"sample-graph");
    await page.locator(".service-card").filter({hasText:"Redis"}).click();
    await page.locator("#identity h1").filter({hasText:"Redis"}).waitFor();
    await page.locator(".pending-project").click();
    await page.locator("#identity h1").filter({hasText:"web"}).waitFor();
    const trail=page.locator("#resource-path");
    const localId=await page.evaluate(()=>history.state.record);
    assert.ok(localId>0);
    await page.locator("#stack-trail").getByText("完整关系").click();
    await trail.getByRole("button",{name:"返回 web"}).waitFor();
    await page.locator("#identity h1").getByText("东京 C").waitFor();
    assert.match(await trail.innerText(),/仅见于清单/);
    assert.deepEqual(await page.evaluate(()=>[history.state.object,history.state.record]),[32,localId]);
    await capture(page,"sample-path-record");
    await page.locator('#modes [data-mode="atlas"]').click();
    await page.locator('#network canvas[data-selected="32"]').waitFor();
    assert.equal(await page.locator(".moving-place").count(),0);
    await page.reload();
    await page.locator('#network canvas[data-selected="32"]').waitFor();
    await trail.getByRole("button",{name:"返回 web"}).click();
    await page.locator('#stack .service-card[aria-pressed="true"] b').getByText("web").waitFor();
    await page.locator("#real").click();
    await page.locator("#overview h1").getByText("web").waitFor();
    await page.locator("#earth-atlas").click();
    await page.locator('#network canvas[data-selected="32"]').waitFor();
    await page.locator("#catalog-toggle").click();
    await page.locator('#directory [data-id="31"]').click();
    await page.locator("#identity h1").getByText("香港 B").waitFor();
    assert.equal(await page.evaluate(()=>history.state.record),null);
    assert.doesNotMatch(await trail.innerText(),/web/);
    await page.locator("#catalog-toggle").click();
    await page.locator('#directory [data-id="32"]').click();
    await page.locator("#identity h1").getByText("东京 C").waitFor();
    await page.locator('#modes [data-mode="host"]').click();
    await page.locator("#stack .service-card").filter({hasText:"web"}).click();
    await page.locator("#identity h1").getByText("web").waitFor();
    await page.reload();
    await page.locator("#identity h1").filter({hasText:"web"}).waitFor();
    for(const width of [320,390,768,1024,1440]){
      await page.setViewportSize({width,height:850});
      await page.waitForFunction(w=>document.querySelectorAll("#stack .service-card").length===(w<400?2:4),width);
      assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
      assert.ok(await trail.evaluate(bar=>[...bar.children].every(n=>{
        const box=n.getBoundingClientRect();
        return box.width>0&&box.left>=0&&box.right<=innerWidth;
      })),width+"px path");
      if(width===320){
        await page.locator('[aria-label="下一组服务"]').click();
        await page.locator(".service-card").filter({hasText:"Redis"}).waitFor();
        await page.locator('[aria-label="上一组服务"]').click();
      }
      if(width===390)await capture(page,"sample-mobile");
    }
    await page.locator("#stack .base-card").click();
    await page.locator("#identity h1").filter({hasText:"东京 C"}).waitFor();
    assert.deepEqual(writes,[]);
    if(movie){
      const size={width:1440,height:924};
      await page.setViewportSize(size);
      await page.locator("#real").click();
      await page.locator("#sites button[aria-pressed=true]").filter({hasText:"东京 C"}).waitFor();
      await page.emulateMedia({reducedMotion:"no-preference"});
      fs.mkdirSync(movie);
      frames=[];
      recording=(async()=>{
        while(frames){
          const start=performance.now();
          const file="img-"+String(frames.length).padStart(4,"0")+".jpg";
          const data=await page.screenshot({type:"jpeg",quality:97});
          if(!frames)break;
          frames.push({file,ms:(performance.now()+start)/2});
          fs.writeFileSync(resolve(movie,file),data);
        }
      })().catch(error=>faults.push(error.name));
      await hold(1350);
      await trail.locator(".path-more").click();
      const across=page.locator(".path-choice").filter({hasText:"获准查询"});
      await across.hover();
      await hold(1250);
      await across.click();
      await page.locator("#site-route:not([hidden]) path[d]").waitFor();
      await hold(2150);
      await trail.locator(".path-verb").filter({hasText:"获准查询"}).click();
      await hold(1900);
      await page.locator("#close").click();
      await page.locator("#earth-atlas").click();
      await page.locator('#network canvas[data-selected="44"]').waitFor();
      await hold(2000);
      await trail.locator('[data-id="42"]').click();
      await page.locator('#network canvas[data-selected="42"]').waitFor();
      await hold(1400);
      await page.locator('#modes [data-mode="space"]').click();
      await page.locator('#tags .tag[aria-current="true"][data-object="42"]').waitFor();
      await hold(1900);
      await trail.locator('[data-id="32"]').click();
      await page.locator("#identity h1").getByText("东京 C").waitFor();
      await hold(1150);
      await page.locator("#real").click();
      await page.locator("#sites button[aria-pressed=true]").filter({hasText:"东京 C"}).waitFor();
      await hold(1450);
      await page.locator("#overview .cross").hover();
      await hold(520);
      await page.locator("#overview .cross").click();
      await page.locator("#stack .service-card").first().waitFor();
      await hold(1400);
      for(const title of ["web","worker"]){
        await page.locator(".app-link").filter({hasText:title}).hover();
        await page.locator(".service-card.lit").filter({hasText:title}).waitFor();
        await hold(860);
      }
    }
    await page.locator(".service-card").filter({hasText:"web"}).click();
    await page.locator("#identity h1").getByText("web").waitFor();
    if(movie){
      await hold(1500);
      await page.locator("#stack-trail").getByText("完整关系").click();
      await trail.getByRole("button",{name:"返回 web"}).waitFor();
      await hold(2200);
      await page.locator('#modes [data-mode="atlas"]').click();
      await page.locator('#network canvas[data-selected="32"]').waitFor();
      await hold(1900);
      await trail.getByRole("button",{name:"返回 web"}).hover();
      await hold(460);
      await trail.getByRole("button",{name:"返回 web"}).click();
      await page.locator('#stack .service-card[aria-pressed="true"] b').getByText("web").waitFor();
      await hold(1300);
      await page.locator("#intent .choose-project").filter({hasText:"客户相册"}).hover();
      await hold(720);
    }
    await page.locator("#intent .choose-project").filter({hasText:"客户相册"}).click();
    await page.locator(".project-card").filter({hasText:"客户相册"}).waitFor();
    await trail.getByText("客户相册").waitFor();
    assert.deepEqual(await trail.locator(".path-node").allTextContents(),["客户相册","web","东京 C"]);
    assert.deepEqual(await page.evaluate(()=>[history.state.object,history.state.record]),[localId,null]);
    assert.equal(await page.locator("#stack path.traced").count(),2);
    assert.equal(writes.length,1);
    assert.equal(writes[0].op,"assign");
    assert.equal(writes[0].services.length,2);
    assert.equal(await page.locator("#stack path.pending").count(),0);
    await page.locator("#digital").hover();
    await capture(page,"sample-path-bound");
    if(movie)await hold(2100);
    await page.locator("#stack-trail").getByText("完整关系").click();
    await page.locator("#identity h1").getByText("web").waitFor();
    assert.doesNotMatch(await trail.innerText(),/仅见于清单/);
    if(movie)await hold(2100);
    await page.locator('#modes [data-mode="host"]').click();
    await page.locator('#stack .service-card[aria-pressed="true"] b').getByText("web").waitFor();
    await trail.locator('[data-id="32"]').click();
    await page.locator("#identity h1").getByText("东京 C").waitFor();
    await trail.getByText("客户相册").waitFor();
    if(movie){
      await hold(950);
      await page.locator("#overview .to-earth").hover();
      await hold(510);
      await page.locator("#overview .to-earth").click();
      await page.locator("#earth #sites button[aria-pressed=true]").filter({hasText:"东京 C"}).waitFor();
      await page.locator("#space-status").waitFor({state:"hidden"});
      await hold(1350);
      fs.writeFileSync(resolve(movie,"timing.json"),JSON.stringify(frames));
      frames=null;
      await recording;
      await page.emulateMedia({reducedMotion:"reduce"});
      await page.setViewportSize({width:1440,height:850});
      await page.locator("#digital").click();
      await page.locator("#identity h1").filter({hasText:"东京 C"}).waitFor();
    }
    await page.locator(".inspect-services").click();
    await page.locator("#space-status").filter({hasText:"自检完成"}).waitFor();
    assert.deepEqual(writes.map(w=>w.op),["assign","inspect"]);
    assert.equal(await page.locator(".app-link").filter({hasText:"客户相册"}).count(),2);
    assert.equal(await page.locator("#intent:visible").count(),0);
    await page.locator("#space-status").waitFor({state:"hidden"});
    await capture(page,"sample-bound");
    // A narrow screen only shows two services. Following a project brings
    // its service back into view, even from an overflow group.
    await page.setViewportSize({width:390,height:850});
    await page.locator('[aria-label="下一组服务"]').click();
    await page.locator("#stack .service-card").filter({hasText:"Redis"}).waitFor();
    await page.locator('#directory .asset').filter({hasText:"客户相册"}).click();
    await page.locator('#stack .project-card[aria-pressed="true"]').filter({hasText:"客户相册"}).waitFor();
    await page.locator("#stack .service-card").filter({hasText:"web"}).click();
    await page.locator("#identity .ownership button").click();
    for(const option of ["工作室官网","ClusterPilot"])
      await page.locator("#modal .project-choice label").filter({hasText:option}).click();
    await page.locator("#modal .confirm-uses").click();
    await page.locator("#stack .more-projects").click();
    const hidden=await page.locator("#modal .object-link b").allTextContents();
    assert.equal(hidden.length,3);
    const target=hidden.find(name=>name!=="客户相册"&&name!=="ClusterPilot");
    assert.equal(target,"工作室官网");
    await page.locator("#modal .object-link").filter({hasText:target}).click();
    await page.locator('#stack .project-card[aria-pressed="true"]').filter({hasText:target}).waitFor();
    assert.deepEqual(writes.map(w=>w.op),["assign","inspect","assign"]);
    assert.equal(writes[2].services.length,1);
    assert.equal(writes[2].projects.length,3);
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
    await page.context().close();
    console.log("Isolated shared selection, responsive services, explicit confirmation and refresh passed");
  }finally{
    frames=null;
    child.kill("SIGINT");await ended;
  }
}

async function checkSchedule(owner,phone){
  const plan=page=>page.locator(".service-plan");
  const interval=page=>plan(page).locator("select[name=frequency]");
  const value=(page,text)=>page.locator(".live-check").filter({hasText:text}).waitFor();
  const open=async page=>{await page.locator(".check-settings").click();await plan(page).waitFor()};
  const save=async page=>{await plan(page).getByRole("button",{name:"保存设置"}).click()};
  const fits=async page=>assert.ok(await page.locator("#modal").evaluate(el=>el.scrollWidth<=el.clientWidth+1));
  await owner.goto(site+"/?view=devices&node=C");
  await owner.getByRole("button",{name:"服务自检设置"}).click();
  await plan(owner).waitFor();
  assert.equal(await interval(owner).inputValue(),"1440");
  assert.equal(await plan(owner).locator("input[name=at]").inputValue(),"04:00");
  await fits(owner);await capture(owner,"plan-desktop");
  await phone.goto(site+"/?device=C");
  await value(phone,"每天一次");
  await open(phone);
  await interval(owner).selectOption("720");
  await plan(owner).locator("input[name=at]").fill("05:15");
  await save(owner);await value(owner,"每 12 小时");
  await interval(phone).selectOption("0");await save(phone);
  await phone.locator("#problem").filter({hasText:"设置已变更"}).waitFor();
  await phone.keyboard.press("Escape");
  await open(phone);
  assert.equal(await interval(phone).inputValue(),"720");
  assert.equal(await plan(phone).locator("input[name=at]").inputValue(),"05:15");
  await plan(phone).getByRole("button",{name:"全局默认",exact:true}).click();
  await interval(phone).selectOption("10080");
  await plan(phone).locator("select[name=weekday]").selectOption("7");
  await fits(phone);
  assert.ok(await phone.locator("#modal").evaluate(el=>el.scrollHeight<=el.clientHeight+2),"weekly options clipped");
  await capture(phone,"plan-small");
  await save(phone);
  await phone.locator("#space-status").filter({hasText:"已保存全局默认"}).waitFor();
  await value(phone,"每 12 小时");
  await open(phone);
  await plan(phone).getByRole("button",{name:"恢复全局默认"}).click();
  await value(phone,"每周一次");
  await open(phone);
  await plan(phone).getByRole("button",{name:"全局默认",exact:true}).click();
  assert.equal(await plan(phone).locator("select[name=weekday]").inputValue(),"7");
  await interval(phone).selectOption("1440");
  await save(phone);await value(phone,"每天一次");
  await owner.reload();
  await open(owner);
  await interval(owner).selectOption("-1");
  const minutes=plan(owner).locator("input[name=minutes]");
  await minutes.fill("0");
  await save(owner);
  assert.ok(await minutes.evaluate(e=>!e.validity.valid));
  await minutes.fill("37");
  await plan(owner).locator("[name=afterChange]").uncheck();
  await save(owner);await value(owner,"每 37 分钟");
  await open(owner);
  assert.equal(await plan(owner).locator("[name=afterChange]").isChecked(),false);
  await interval(owner).selectOption("0");
  assert.equal(await plan(owner).locator("[name=afterChange]:visible").count(),0);
  await plan(owner).locator("[name=ask]").uncheck();
  await save(owner);await value(owner,"仅手动");
  assert.match(await owner.locator(".live-check").textContent(),/尚未自检/);
  assert.doesNotMatch(await owner.locator(".live-check").textContent(),/下次/);
  console.log("Schedule settings passed across management, desktop and 320px phone, including concurrent saves");
}

async function checkRotation(page,quality){
  const result=await page.evaluate(async()=>{
    const canvas=document.querySelector("#viewport canvas"),ctx=canvas.getContext("2d");
    const ellipse=ctx.ellipse,drawImage=ctx.drawImage;
    let center,offset,sharp=false;
    const frame=()=>new Promise(requestAnimationFrame);
    // Compare the selected rack's actual locating ring with the earth's centre.
    ctx.ellipse=function(x,y,r,h,...args){
      if(r===525)center=this.getTransform();
      if(r===74&&x===0&&y===0){
        const m=this.getTransform();
        offset=Math.hypot(m.e-center.e,m.f-center.f);
      }
      return ellipse.call(this,x,y,r,h,...args);
    };
    ctx.drawImage=function(source,...args){
      if(args[0]===-500&&args[1]===-500)sharp=source instanceof ImageBitmap&&source.width>=960;
      return drawImage.call(this,source,...args);
    };
    const rows=[];
    try{
      for(const name of ["北京","东京","土耳其","香港"]){
        if(name==="香港"){
          // Interrupt an in-flight turn twice. Only the last target should win.
          for(const id of [32,4294967295]){
            document.querySelector('#directory [data-id="'+id+'"]').click();
            await frame();
          }
        }
        const chosen=[...document.querySelectorAll("#directory .asset")].find(b=>b.textContent.includes(name));
        const start=performance.now(),positions=new Set();
        sharp=false;offset=Infinity;
        chosen.click();
        let error=0,frames=0;
        do{
          await frame();
          const {width,height}=canvas.getBoundingClientRect();
          error=Math.max(error,Math.abs(width*canvas.height/(height*canvas.width)-1),Math.abs(center.a/center.d-1));
          positions.add(Math.round(offset));
          frames++;
        }while((offset>.01||!sharp)&&performance.now()-start<3500);
        rows.push({name,positions:positions.size,offset:Math.round(offset*100)/100,error,frames,sharp,
          selected:document.querySelector("#sites [aria-pressed=true]:not([hidden])")?.dataset.id===chosen.dataset.id,
          folders:[...document.querySelectorAll("#overview .organized-list > .folder > button .group-label b")].map(b=>b.textContent)});
      }
    }finally{ctx.ellipse=ellipse;ctx.drawImage=drawImage}
    return rows;
  });
  for(const r of result){
    assert.ok(r.error<.005&&r.positions>=3&&r.offset===0&&r.selected&&r.sharp,JSON.stringify(r));
    assert.equal(r.folders.filter(name=>name==="ClusterPilot").length,1,r.name);
  }
  console.log("Four selected racks centered, round throughout, settled raster restored",quality,JSON.stringify(result));
}

async function checkFleet(owner,phone,cdp){
  if(process.env.CP_NAV_PROFILE==="1"||process.env.CP_NAV_BANDWIDTH==="1")await require("../docs/experiments/self-project/discovery/navigation.cjs")(owner,site+"/?device=B",cdp);
  const check=page=>page.locator("#overview .live-check");
  let release,reads=0,batches=0;
  const visited=[];
  const held=new Promise(resolve=>{release=resolve});
  await owner.route("**/static/terrain.bin",async route=>{await held;return route.continue()});
  await owner.route("**/api/cognition",route=>{
    reads++;
    const detail=route.request().postDataJSON()?.inventory;
    if(detail)visited.push(detail.id);
    if(route.request().postDataJSON()?.directory&&++batches===1)return route.abort();
    return route.continue();
  });
  try{
    await owner.goto(site+"/?device=B");
    await check(owner).filter({hasText:"每天一次"}).waitFor();
    await require("./check_onboarding.cjs")(owner);
    assert.deepEqual(visited,[31]);
    await owner.waitForSelector('#viewport canvas[data-ready=preview]');
    await owner.waitForSelector('#sites [aria-pressed=true][data-id="31"]');
    await checkRotation(owner,"preview");
    assert.deepEqual(visited,[31,4294967295,32,33]);
    await capture(owner,"earth-preview");
    assert.ok(batches>=3);
    const before=reads;
    await owner.locator("#digital").click();
    await owner.locator("#stack .base-card").filter({hasText:"香港"}).waitFor();
    assert.equal(await owner.locator("#stack .service-card:not(.application-card)").count(),0);
    const folder=owner.getByRole("button",{name:/展开 gallery · 2 个用途/});
    await folder.waitFor();
    assert.doesNotMatch(await owner.locator("#stack").innerText(),/系统服务|old-job|时间同步|远程登录/);
    await capture(owner,"catalog-overview");
    await folder.click();
    await owner.getByRole("button",{name:/展开 相册 · 6 项程序/}).waitFor();
    assert.equal(await owner.locator("#stack .application-card").count(),2);
    await capture(owner,"catalog-features");
    await owner.locator("#stack-trail").getByText("应用概览").click();
    await folder.waitFor();
    await owner.locator('#directory [data-id="32"]').click();
    await owner.locator("#stack .base-card").filter({hasText:"东京"}).waitFor();
    await owner.locator("#real").click();
    await owner.locator("#overview h1").getByText("东京 C").waitFor();
    assert.equal(reads,before);
  }finally{release()}
  await owner.waitForSelector("#viewport canvas[data-ready=true]");
  await owner.waitForSelector('#sites [aria-pressed=true][data-id="32"]');
  await owner.unroute("**/static/terrain.bin");
  await owner.unroute("**/api/cognition");
  console.log("Recovered a dropped batch. Directory and both spaces usable before full terrain, without repeated graph reads");
  await checkRotation(owner,"full");
  await capture(owner,"earth-original");
  {
    const card=owner.locator("#overview .profile-link");
    await card.click();
    const modal=owner.locator("#modal");
    await modal.getByText("登记资料").click();
    await modal.getByLabel("供应商").fill("示例云");
    await modal.getByLabel("到期日期").fill("2020-03-15");
    await modal.getByLabel("续费金额").fill("360");
    await modal.getByLabel("计费周期").selectOption("年");
    await modal.getByLabel("币种").selectOption("CNY");
    await modal.getByText("自定义属性").click();
    await modal.getByLabel("属性名称").fill("维护窗口");
    await modal.getByLabel("属性值").fill("周五");
    await modal.getByText("确认保存").click();
    await modal.getByText("周五",{exact:true}).waitFor();
    await owner.locator("#close").click();
    await owner.locator("#directory .profile-link").click();
    await modal.getByText("CNY 30.00",{exact:true}).waitFor();
    await owner.locator("#close").click();
    await card.click();
    await modal.getByText("示例云",{exact:true}).waitFor();
    await owner.locator("#close").click();
    console.log("Verified owner profile, custom field, renewal and monthly cost");
  }
  const layout=await owner.evaluate(async()=>{
    const canvas=document.querySelector("#viewport canvas"),samples=[];
    function sample(){
      const {width,height}=canvas.getBoundingClientRect();
      samples.push({height,ratio:width*canvas.height/(height*canvas.width)});
    }
    sample();
    for(const name of ["东京","北京","香港","东京","香港"]){
      [...document.querySelectorAll("#directory .asset")].find(b=>b.textContent.includes(name)).click();
      sample();
      await new Promise(requestAnimationFrame);
      sample();
    }
    return samples;
  });
  assert.ok(layout.every(s=>s.height===layout[0].height&&Math.abs(s.ratio-1)<.005),JSON.stringify(layout));
  assert.equal(await owner.locator("#earth #intent").count(),0);
  await owner.locator("#overview #intent:visible").waitFor();
  console.log("Globe stayed round across five sidebar switches, including back-to-back prompts");
  const groups=owner.locator("#overview .organized-list");
  const album=groups.locator(".folder").filter({has:owner.getByText("gallery",{exact:true})});
  const gallery=album.locator(".compose").filter({has:owner.getByText("相册",{exact:true})});
  const root=album.locator(":scope > .fold-button");
  assert.match(await root.innerText(),/8 项/);
  assert.equal(await groups.locator(".fold-button[aria-expanded=true]").count(),0);
  assert.equal(await groups.locator(".service-row").count(),0);
  assert.ok(await groups.locator(".fold").evaluateAll(folds=>folds.every(f=>f.inert&&f.offsetHeight===0)));
  assert.equal(await groups.locator(".group-label b").getByText("ClusterPilot",{exact:true}).count(),1);
  assert.doesNotMatch(await groups.innerText(),/按部署|独立容器|独立服务|ClusterPilot 相关/);
  await groups.getByText("系统服务",{exact:true}).waitFor();
  await capture(owner,"inventory-b");
  await phone.route("**/api/chat",route=>route.fulfill({json:{turns:[],supports_selection:true}}));
  await phone.goto(site+"/?view=chat");
  const permissions=phone.locator("#chat-services");
  await permissions.waitFor();
  assert.ok(!await phone.locator("#chat-pairing").isVisible());
  const draft="已有的项目可以直接关联吗？";
  await phone.locator("#chat-input").fill(draft);
  const [setup]=await Promise.all([phone.waitForEvent("popup"),permissions.click()]);
  const modal=setup.locator("#modal");
  await modal.getByText("允许只读").waitFor();
  assert.ok(!new URL(setup.url()).searchParams.has("admin"));
  assert.ok(await modal.evaluate(el=>el.scrollWidth<=el.clientWidth+1));
  await setup.close();
  assert.equal(await phone.locator("#chat-input").inputValue(),draft);
  await phone.goto(site+"/");
  await phone.locator("#speech").click();
  await phone.locator("#send-talk:enabled").waitFor();
  await capture(phone,"admin-chat-phone");
  await phone.unroute("**/api/chat");
  await phone.goto(site+"/?device=B");
  await check(phone).waitFor();
  await phone.locator("#overview .profile-link").click();
  await phone.getByText("编辑档案",{exact:true}).click();
  assert.ok(await phone.locator("#modal").evaluate(el=>el.scrollWidth<=el.clientWidth+1));
  await phone.locator("#modal summary").filter({hasText:"用一句话填写"}).click();
  let draftID;
  await phone.route("**/api/chat/send",route=>{
    const req=route.request().postDataJSON();
    assert.equal(req.selection,"香港 B");
    draftID=req.id;
    return route.fulfill({json:{}});
  });
  await phone.route("**/api/chat",route=>route.fulfill({json:{turns:[{id:draftID,state:"done",
    reply:JSON.stringify({"供应商":"测试云","用途":"开发","不存在":"忽略"})}]}}));
  await phone.getByLabel("待整理的资料").fill("测试云的开发机");
  await phone.getByText("请管理员整理").click();
  await phone.getByText(/已填入草稿/).waitFor();
  assert.equal(await phone.getByLabel("供应商").inputValue(),"测试云");
  await phone.locator("#modal").getByText("取消",{exact:true}).click();
  await phone.getByText("示例云",{exact:true}).waitFor();
  await phone.locator("#close").click();
  await phone.unroute("**/api/chat/send");
  await phone.unroute("**/api/chat");
  await phone.locator("#digital").click();
  await phone.getByRole("button",{name:/展开 gallery · 2 个用途/}).waitFor();
  await capture(phone,"catalog-phone");
  await phone.locator("#real").click();
  await phone.locator(".organized-list .group-label").getByText("gallery",{exact:true}).click();
  await phone.locator(".subfolders .group-label").getByText("工作室",{exact:true}).click();
  await phone.locator(".subfolders .service-row").getByText("网页界面",{exact:true}).last().waitFor();
  await capture(phone,"inventory-folders-phone");
  await root.click();
  await album.getByText("工作室",{exact:true}).waitFor();
  assert.equal(await album.locator(".subfolders .fold-button").count(),2);
  assert.equal(await album.locator(".bundle").count(),0);
  await capture(owner,"inventory-folders");
  await gallery.locator(".fold-button").click();
  await gallery.getByText("网页界面",{exact:true}).waitFor();
  await gallery.getByText("已退出",{exact:true}).waitFor();
  assert.doesNotMatch(await gallery.innerText(),/postgres|backend|redis/);
  await capture(owner,"inventory-b-expanded");
  await owner.locator("#overview .cross").click();
  await owner.locator("#connections:visible").waitFor();
  await owner.locator("#stack .deployment").getByText("相册").waitFor();
  assert.equal(await owner.locator("#stack .project-card").count(),0);
  assert.match(await owner.locator("#stack .base-card").textContent(),/图中 6 项/);
  await capture(owner,"inventory-gallery-stack");
  await gallery.getByText("数据库",{exact:true}).click();
  await owner.locator("#overview h1").getByText("数据库",{exact:true}).waitFor();
  assert.match(await owner.locator("#overview .explanation").textContent(),/gallery \/ postgres/);
  assert.match(await owner.locator("#overview").innerText(),/尚无独立的项目登记/);
  const selection=await owner.evaluate(()=>history.state);
  assert.equal(selection.object,31);
  assert.ok(selection.record>=40000);
  await owner.reload();
  await owner.locator("#overview .explanation").filter({hasText:"gallery / postgres"}).waitFor();
  await owner.locator("#stack-trail").getByText("完整关系").click();
  await owner.waitForFunction(()=>document.body.dataset.space==="graph");
  assert.equal(await owner.evaluate(()=>history.state.object),31);
  assert.equal(await owner.evaluate(()=>history.state.record),selection.record);
  await owner.locator("#resource-path").getByText(/仅见于清单/).waitFor();
  await owner.reload();
  await owner.locator("#resource-path").getByText(/仅见于清单/).waitFor();
  await owner.locator('#modes [data-mode="host"]').click();
  await owner.locator("#overview .explanation").filter({hasText:"gallery / postgres"}).waitFor();
  assert.equal(await owner.evaluate(()=>history.state.record),selection.record);
  await owner.locator(".return-to-host").click();
  await owner.locator("#overview .organized-list").waitFor();
  await gallery.getByText("数据库",{exact:true}).click();
  await owner.locator(".return-to-host").click();
  await album.waitFor();
  assert.equal(await album.locator(".fold-button[aria-expanded=true]").count(),2);
  await album.getByText("工作室",{exact:true}).click();
  await owner.locator("#stack .base-card").filter({hasText:"图中 2 项"}).waitFor();
  assert.equal(await gallery.locator(".fold-button").getAttribute("aria-expanded"),"false");
  assert.equal(await owner.locator("#intent:visible").count(),0);
  await root.click();
  assert.equal(await album.locator(".fold-button[aria-expanded=true]").count(),0);
  await root.click();
  await owner.locator("#stack .base-card").filter({hasText:"2 个用途"}).waitFor();
  await gallery.locator(".fold-button").click();
  await gallery.locator(".bundle").click();
  assert.equal(await owner.locator(".bundle-roles input:checked").count(),5);
  await owner.locator(".bundle-roles label").filter({hasText:"redis"}).click();
  await owner.getByLabel("新项目名称").fill("共享相册");
  await capture(owner,"inventory-confirm");
  await owner.keyboard.press("Escape");
  await owner.locator("#real").click();
  await owner.locator("#overview .service-options").selectOption("containers");
  assert.equal(await groups.locator(".app-link").count(),9);
  await owner.locator("#overview .service-options").selectOption("system");
  assert.equal(await groups.locator(".service-row").count(),20);
  assert.match(await groups.innerText(),/系统服务/);
  assert.equal(await owner.locator("#intent:visible").count(),0);
  await groups.getByRole("button",{name:"下一页服务"}).click();
  await owner.locator("#overview .failed-filter").click();
  assert.match(await groups.innerText(),/业务是否受影响还需核实/);
  await groups.locator(".service-row").getByText("old-job",{exact:true}).waitFor();
  await groups.locator(".service-row").getByText("曾报错",{exact:true}).click();
  assert.match(await owner.locator("#overview").innerText(),/自检已读到这条记录/);
  await owner.locator(".return-to-host").click();
  await owner.locator("#overview .service-options").selectOption("containers");
  await owner.locator("#intent").getByText("选择或新建项目").click();
  await owner.locator(".bundle-roles label").filter({hasText:"redis"}).click();
  await owner.getByLabel("新项目名称").fill("共享相册");
  await owner.getByRole("button",{name:"创建项目并关联"}).click();
  const assigned=groups.locator(".compose").filter({hasText:"部分关联 · 共享相册"});
  await assigned.waitFor();
  assert.equal(await assigned.locator(".app-link .assignment").count(),4);
  assert.equal(await groups.locator(".app-link .assignment").count(),4);
  assert.equal(await assigned.locator(".app-link").filter({hasText:"redis"}).locator(".assignment").count(),0);
  await capture(owner,"inventory-associated");
  assert.match(await owner.locator("#intent").innerText(),/同一部署中已有服务关联.*共享相册/);
  await owner.locator("#overview .filter-services").getByText("按用途",{exact:true}).click();
  const renamed=groups.locator(".folder").filter({has:owner.locator(".group-label b").getByText("共享相册",{exact:true})});
  await renamed.locator(":scope > .fold-button").click();
  await renamed.getByText("4 项已确认，其余 4 项按名称归类。").waitFor();
  await renamed.getByText("工作室",{exact:true}).waitFor();
  await renamed.getByText("相册",{exact:true}).click();
  assert.equal(await renamed.locator(".service-row .assignment").count(),4);
  await owner.locator('#directory [data-id="32"]').click();
  await owner.locator("#overview h1").getByText("东京 C").waitFor();
  assert.doesNotMatch(await owner.locator("#intent").innerText(),/共享相册/);
  await owner.locator("#intent").getByText("选择或新建项目").click();
  await owner.locator(".project-choice label").filter({hasText:"共享相册"}).click();
  await owner.getByRole("button",{name:"确认关联 1 个项目"}).click();
  await groups.locator(".group-label").getByText("共享相册",{exact:true}).waitFor();
  await owner.locator("#overview .cross").click();
  await owner.locator("#connections:visible").waitFor();
  await capture(owner,"inventory-service-stack");
  await phone.goto(site+"/?device=C&settings=services");
  await phone.locator(".service-plan").waitFor();
  assert.equal(await phone.locator('select[name="frequency"] option[value="720"]').count(),0);
  await phone.locator('select[name="frequency"]').selectOption("0");
  await phone.locator(".service-plan button.primary").click();
  await check(phone).filter({hasText:"仅手动"}).waitFor();
  await capture(phone,"inventory-c-phone");
  await phone.goto(site+"/?device=D");
  await check(phone).filter({hasText:"一次性清单"}).waitFor();
  assert.equal(await phone.locator(".check-settings,.inspect-live").count(),0);
  await phone.locator("#overview .group-name .assignment").filter({hasText:"新发现"}).first().waitFor();
  await capture(phone,"inventory-d-phone");
  await owner.goto(site+"/?device=A");
  await check(owner).filter({hasText:"每天一次"}).waitFor();
  await owner.locator('#directory [data-id="32"]').click();
  await check(owner).filter({hasText:"仅手动"}).waitFor();
  await groups.locator(".group-label").getByText("共享相册",{exact:true}).waitFor();
  console.log("Four devices, failed units, dated snapshot, shared projects and independent schedules passed");
  let denied=0;
  await owner.route("**/api/cognition",route=>{
    if(!route.request().postDataJSON()?.directory)return route.continue();
    denied++;
    return route.fulfill({json:{error:"denied"}});
  });
  await owner.locator("#refresh").click();
  await owner.locator("#map-status").getByText(/重新同步/).waitFor();
  assert.equal(denied,1);
  assert.equal(await owner.locator("#sites button,#directory .asset,#overview .organized-list,#resource-path button,#site-route [d],.moving-place").count(),0);
  await owner.unroute("**/api/cognition");
  await owner.locator("#refresh").click();
  await check(owner).waitFor();
  console.log("Directory denial clears the prior inventory without replay and sync restores it");
  // A failed full terrain request must leave the preview usable until the next sync.
  await owner.route("**/static/terrain.bin",route=>route.fulfill({status:503,body:""}));
  await owner.goto(site+"/?device=C");
  await owner.waitForFunction(()=>document.querySelector("#geography").textContent.includes("地形预览"));
  await owner.waitForSelector('#viewport canvas[data-ready=preview]');
  await owner.waitForSelector('#sites [aria-pressed=true][data-id="32"]');
  await check(owner).waitFor();
  await owner.unroute("**/static/terrain.bin");
  await owner.locator("#refresh").click();
  await owner.waitForSelector('#viewport canvas[data-ready=true]');
  await owner.waitForSelector('#sites [aria-pressed=true][data-id="32"]');
  console.log("Failed terrain leaves inventory usable and sync restores the selected site");
}

async function main() {
  const browser = await chromium.launch({channel:"chrome"});
  try {
    const owner = await testPage(browser, false);
    const second = await testPage(browser, true);
    const cdp = await owner.context().newCDPSession(owner);
    await cdp.send("WebAuthn.enable");
    await cdp.send("WebAuthn.addVirtualAuthenticator", {options:{
      protocol:"ctap2", transport:"internal", hasResidentKey:true,
      hasUserVerification:true, isUserVerified:true, automaticPresenceSimulation:true
    }});
    await owner.goto(site);
    await owner.locator("#passkey").waitFor();
    await owner.goto(site+"/?view=devices");
    await owner.locator("#passkey").waitFor();
    assert.equal(await owner.locator("#viewport").count(),0);
    await owner.goto(site);
    await capture(owner, "login");
    assert.equal(await owner.isChecked("#remember"), false);
    await owner.goto(site + "/access#connect=" + ticket);
    await owner.locator("#create").waitFor();
    assert(!owner.url().includes("#"));
    await capture(owner, "welcome");
    await owner.click("#create");
    await owner.locator("#dashboard-link").waitFor();
    console.log("Mac sign-in and creation of a discoverable key passed");
    await owner.reload();
    await checkGlobe(owner,"desktop");
    assert.equal(await post(owner, "/api/inventory"), 200);
    await owner.locator("#projects-open").click();
    await owner.locator(".read-revision").click();
    await owner.locator(".branch-name").getByText("main").waitFor();
    await owner.keyboard.press("Escape");
    await owner.click(".access-link");
    await owner.locator("#access").waitFor();
    assert.equal(await owner.locator("#keys .action").count(), 1);

    await second.goto(site);
    await second.locator("#passkey").waitFor();
    await capture(second, "new-phone");
    assert.equal(await post(second, "/api/inventory"), 401);
    assert.equal(await post(second, "/api/revision"),401);
    if(process.env.CP_INVENTORY_BROWSER==="1")assert.equal(await post(second,"/api/services/schedule"),401);
    await second.click("summary");
    await capture(second, "recovery");
    await second.fill("#code", code);
    await second.click("#signin [type=submit]");
    await second.locator("#dashboard-link").waitFor();
    await capture(second, "phone");
    await second.setViewportSize({width:320,height:690});
    await capture(second, "small");
    await checkGlobe(second,"small");
    await second.locator("#projects-open").click();
    await second.locator(".read-revision").click();
    await second.locator(".branch-name").getByText("main").waitFor();
    await second.locator(".project-trail > summary").click();
    await second.getByText("提交变化",{exact:true}).waitFor();
    assert.equal(await second.locator(".past-query").count(),2);
    await capture(second,"project-phone");
    await second.locator(".past-proof summary").first().click();
    assert.match(await second.locator(".past-proof").first().textContent(),/a{32}/);
    assert.ok(await second.locator("#drawer").evaluate(el=>el.scrollWidth<=el.clientWidth+2));
    await second.keyboard.press("Escape");
    await second.click(".access-link");
    await second.locator("#trust").waitFor();
    await second.click("#browsers .rename");
    await second.fill("#alias","外出用的笔记本");
    await second.click("#edit-form [type=submit]");
    await second.getByText("外出用的笔记本",{exact:false}).first().waitFor();
    await capture(second, "trust");
    await second.click("#trust");
    await second.locator("#trust").waitFor({state:"hidden"});
    await owner.reload();
    await owner.locator("#others").waitFor();
    await capture(owner, "access");
    assert.equal(await owner.locator("#browsers li").count(), 2);
    assert.equal(await post(owner, "/fixture-restart"), 204);
    if(process.env.CP_FLEET_BROWSER==="1")await checkFleet(owner,second,cdp);
    if(process.env.CP_INVENTORY_BROWSER==="1"){
      await checkSchedule(owner,second);
      await owner.getByRole("button",{name:"立即自检"}).click();
      await owner.locator(".live-check").filter({hasText:"有变化"}).waitFor();
      assert.equal(await owner.locator("#intent:visible").count(),0);
      await owner.locator(".check-settings").click();
      await owner.getByRole("button",{name:"恢复全局默认"}).click();
      await owner.locator(".live-check").filter({hasText:"每天一次"}).waitFor();
      await owner.locator("#intent").getByText("选择或新建项目").click();
      await owner.getByLabel("新项目名称").fill("相册项目");
      await owner.getByRole("button",{name:"创建项目并关联"}).click();
      await owner.locator("#overview .assignment").getByText("相册项目").waitFor();
      await owner.reload();
      await owner.locator("#overview .assignment").getByText("相册项目").waitFor();
      assert.equal(await owner.locator("#intent:visible").count(),0);
      assert.equal(await owner.locator("#dashboard-link:visible").count(),1);
      await second.goto(site+"/?device=C");
      await second.locator(".inspect-live").waitFor();
      await second.locator("#overview .assignment").getByText("相册项目").waitFor();
      await capture(second,"enrolled-phone");
      await owner.locator(".inspect-live").click();
      await owner.locator(".live-check").filter({hasText:"未取得摘要"}).waitFor();
      await owner.locator(".live-check").filter({hasText:"仍显示"}).waitFor();
      await owner.locator("#overview .assignment").getByText("相册项目").waitFor();
      await owner.locator(".inspect-live").click();
      await owner.locator(".live-check").filter({hasText:"无变化"}).waitFor();
      await owner.locator("#overview .assignment").getByText("相册项目").waitFor();
      await owner.locator(".range-detail summary").click();
      assert.equal(await owner.locator(".range-detail code").textContent(),"3".padStart(32,"0"));
      await owner.locator(".range-detail summary").click();
      await capture(owner,"plan-unchanged");
      console.log("Unavailable read preserved the last dated sample, next receipt refreshed with no graph change");
      console.log("Enrolled service check, owner-created project and second browser readback passed");
    }
    for (const page of [owner,second]) {
      await page.goto(site);
      await openManagement(page);
    }
    await owner.goto("https://example.invalid/");
    await owner.click("a");
    await openManagement(owner);
    await owner.click(".access-link");
    await owner.locator("#unlock").waitFor();
    assert.match(await owner.locator("#browsers").textContent(),/外出用的笔记本/);
    await capture(owner, "verify");
    await owner.click("#unlock");
    await owner.locator("#others").waitFor();
    await owner.locator("#browsers li").last().locator(".action").click();
    await owner.locator("#others").waitFor({state:"hidden"});
    assert.equal(await post(second, "/api/inventory"), 401);
    await second.reload();
    await second.locator("#signin").waitFor();
    console.log("Temporary sign-in, trust, restart, external link, re-verification and remote removal passed");

    await owner.click("#browsers .action");
    await owner.locator("#passkey").waitFor();
    assert.equal(await post(owner, "/api/inventory"), 401);
    // Exercise byte-array conversions for older browsers.
    await owner.evaluate(() => {
      PublicKeyCredential.parseRequestOptionsFromJSON = undefined;
      PublicKeyCredential.prototype.toJSON = undefined;
    });
    await owner.click("#passkey");
    await openManagement(owner);
    await owner.click(".access-link");
    await owner.locator("#trust").waitFor();
    await owner.click("#keys .action");
    await owner.locator("#passkey").waitFor();
    assert.equal(await post(owner, "/api/inventory"), 401);
    if(process.env.CP_SERVICE_LAB_BROWSER==="1")await checkSample(browser);
    assert.deepEqual(faults, []);
    console.log("Passkey sign-in, explicit logout and passkey removal passed");
  } finally {
    await browser.close();
  }
}
main().catch(error => {
  console.error(String(error).replace(/#connect=[^\s]+/g,"#connect=[redacted]").replace(/#[a-f0-9]{32}/g,"#[redacted]"));
  process.exitCode=1;
});
