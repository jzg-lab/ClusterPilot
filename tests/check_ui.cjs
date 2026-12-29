// Run after npm run build --prefix ui and npm run preview --prefix ui.
// Use the same locked dev dependency as the UI build, without a global NODE_PATH.
const {createRequire}=require("node:module");
const {chromium}=createRequire(require.resolve("../ui/package.json"))("playwright");
const {pathToFileURL}=require("node:url");
const assert=require("node:assert/strict");
const {resolve}=require("node:path");

// Optional visual evidence only uses the offline demo and the local fixture.
async function capture(page, view) {
  if (!process.env.CP_UI_SCREENSHOTS) return;
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({
    path:resolve(process.env.CP_UI_SCREENSHOTS, "clusterpilot-" + view + ".png"),
    fullPage:true, animations:"disabled"
  });
}

async function main() {
  const browser=await chromium.launch({channel:"chrome",args:["--enable-unsafe-swiftshader"]});
  try {
    const preview=pathToFileURL(resolve("ui/preview.html")).href;
    const page=await browser.newPage({viewport:{width:1420,height:1010},deviceScaleFactor:1});
    const faults=[],traffic=[];
    page.on("pageerror",reason=>faults.push(String(reason)));
    page.on("request",r=>{if(/^https?:/.test(r.url()))traffic.push(r.url())});
    await page.goto(preview);
    const detail=page.locator("#detail-name");
    const choose=id=>page.locator(`#rows button[data-device="${id}"]`);
    await detail.waitFor();
    assert.equal(await detail.textContent(),"东京 C");
    assert.match(await page.locator("#result").textContent(),/未收到.*上次成功/);
    assert.equal(await page.locator("#query").isDisabled(),true);
    assert.match(await page.locator("#capacity").textContent(),/Linux.*1 线程.*可用内存.*可用根盘/);
    await capture(page,"map");
    await page.locator("#projects-open").click();
    assert.equal(await page.locator(".branch-name").textContent(),"main");
    assert.ok(await page.locator(".read-revision").isDisabled());
    await page.locator(".project-trail > summary").click();
    await page.getByText("提交变化",{exact:true}).waitFor();
    await capture(page,"projects");
    await page.keyboard.press("Escape");
    await page.locator("#compare-open").click();
    assert.match(await page.locator("#compare-status").textContent(),/2 \/ 3/);
    assert.match(await page.locator("#matches").textContent(),/东京 C磁盘不足/);
    await capture(page,"compare");
    await page.locator('[name=arch]').selectOption("aarch64");
    await page.locator("#compare-run").click();
    assert.match(await page.locator("#compare-status").textContent(),/1 \/ 3/);
    await page.keyboard.press("Escape");
    await page.locator("#ask").click();
    assert.match(await page.locator("#reference").textContent(),/A → C · 未收到.*请求 [a-f0-9]{32}/);
    await page.locator("#remove-ref").click();
    assert.equal(await page.locator("#reference").isHidden(),true);
    await page.keyboard.press("Escape");
    await choose("B").focus();
    await page.keyboard.press("Enter");
    assert.equal(await detail.textContent(),"香港 B");
    await page.locator("#preview").click();
    assert.match(await page.locator("#impact").textContent(),/暂缓移除.*东京 C 上的构建继续.*需要重连/s);
    await page.keyboard.press("Escape");

    await page.locator("[data-view=space]").click();
    const canvas=page.locator("#world canvas");
    await canvas.waitFor();
    await page.waitForFunction(()=>document.querySelector('#lines').children.length===3);
    assert.equal(await detail.textContent(),"香港 B");
    await capture(page,"3d");
    await page.locator("#metric").selectOption("memory");
    assert.match(await page.locator("#devices").textContent(),/8\.5 GiB/);
    await capture(page,"memory");
    await page.locator("#metric").selectOption("disk");
    assert.match(await page.locator("#devices").textContent(),/243 GiB/);
    await page.locator("#metric").selectOption("cpu");
    assert.match(await page.locator("#devices").textContent(),/10 线程/);
    await page.locator("#metric").selectOption("path");
    if(process.env.CP_UI_SCREENSHOTS){
      await page.setViewportSize({width:1280,height:720});
      await capture(page,"compact");
      await page.setViewportSize({width:1420,height:1010});
    }
    await page.locator("#rotate").click();
    await page.locator("#larger").click();
    await page.locator("#reset").click();
    await page.locator("#source").selectOption("B");
    assert.equal(await page.locator("#source").inputValue(),"B");
    assert.equal(await choose("Mac").getByText("未知").count(),1);
    await choose("C").click();
    await canvas.evaluate(el=>el.dispatchEvent(new Event("webglcontextlost")));
    await page.waitForFunction(()=>document.querySelector('[data-view=map]').getAttribute("aria-pressed")==="true");
    assert.equal(await detail.textContent(),"东京 C");

    await page.setViewportSize({width:390,height:844});
    await page.reload();
    await capture(page,"mobile");
    if(process.env.CP_UI_SCREENSHOTS){
      await page.locator("[data-view=space]").click();
      await canvas.waitFor();
      await page.waitForFunction(()=>document.querySelector("#lines").children.length===3);
      await capture(page,"phone3d");
      await page.locator("[data-view=list]").click();
    }
    await choose("Mac").click();
    assert.match(await page.locator("#grant-info").textContent(),/单独授予/);
    assert.equal(await detail.textContent(),"家中 Mac");
    assert.equal(await page.locator("#world canvas").count(),0);
    await capture(page,"mobile-detail");
    await page.locator("#cp-back").click();
    await page.locator("#filter").fill("东京");
    assert.equal(await page.locator("#rows button").count(),1);
    assert.equal(await page.locator("#rows button").first().getAttribute("data-device"),"C");
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
    assert.deepEqual(faults,[]);
    assert.deepEqual(traffic,[]);
    console.log("offline preview: desktop, 3D, context loss, mobile, keyboard, request reference, source, filters and no network passed");

    if(process.env.CP_UI_HTTP)await liveSurface(browser);
  } finally {await browser.close()}
}

async function liveSurface(browser) {
  const page=await browser.newPage({viewport:{width:1280,height:900}});
  const errors=[];
  page.on("pageerror",reason=>errors.push(String(reason)));
  await page.goto(process.env.CP_UI_HTTP+"#"+(process.env.CP_UI_TOKEN||"local-demo"));
  await page.locator("#detail-name").waitFor();
  assert.equal(await page.locator("#demo").isHidden(),true);
  assert.equal(await page.locator("#source").isEnabled(),true);
  assert.equal(new URL(page.url()).hash,"");
  assert.equal(await page.locator("#query").isEnabled(),true);
  await page.locator("#capacity").getByText(/Linux/).waitFor();
  if(process.env.CP_UI_FIXTURE==="1"){
    assert.match(await page.locator("#node-projects").textContent(),/ClusterPilot/);
    await page.locator("#read-windows summary").click();
    assert.match(await page.locator("#read-windows").textContent(),/已确认.*主机名、资源.*6{32}/);
    await capture(page,"read-window");
    await page.locator("#node-projects").click();
    await page.locator(".read-revision").click();
    await page.locator(".branch-name").getByText("feature/测试").waitFor();
    await page.locator(".revision summary").click();
    assert.match(await page.locator(".revision").textContent(),/5{32}/);
    await page.locator(".project-trail > summary").click();
    await page.getByText("分支和提交变化",{exact:true}).waitFor();
    assert.equal(await page.locator(".past-query").count(),3);
    assert.match(await page.locator(".history-rows").textContent(),/过期，目标没有执行/);
    await capture(page,"project-live");
    await page.locator(".revision .link").click();
    assert.match(await page.locator("#reference").textContent(),/ClusterPilot.*f{40}.*5{32}/);
    await page.locator("#chat-input").fill("先留在草稿里");
    await page.locator("#chat-model").click();
    await page.locator("#drawer-back").click();
    assert.equal(await page.locator("#chat-input").inputValue(),"先留在草稿里");
    await page.locator("#remove-ref").click();
    await page.keyboard.press("Escape");
    await page.locator(".revision .link").waitFor();
    assert.equal(await page.locator(".project-trail").evaluate(el=>el.open),true);
    assert.equal(await page.locator(".revision .link").evaluate(el=>document.activeElement===el),true);
    assert.equal(await page.locator(".past-query").count(),3);
    // A directory change behind the chat must remove inaccessible copies
    // and their request references before returning to the project.
    await page.locator(".revision .link").click();
    await page.route("**/api/inventory",route=>route.fulfill({json:{
      source:"A",agent:"management",at:Date.now()/1000,names:{},nodes:[]
    }}));
    await page.locator("#refresh").evaluate(button=>button.click());
    await page.locator("#reference").waitFor({state:"hidden"});
    assert.equal(await page.locator("#ref-text").innerText(),"");
    await page.keyboard.press("Escape");
    await page.locator("#project-summary").getByText(/没有授权/).waitFor();
    assert.equal(await page.locator(".past-query").count(),0);
    await page.keyboard.press("Escape");
    await page.unroute("**/api/inventory");
    await page.locator("#refresh").click();
    await page.locator("#node-projects").waitFor();
    await page.locator("#preview").click();
    assert.match(await page.locator("#impact").textContent(),/唯一登记/);
    await page.keyboard.press("Escape");
  }
  await page.locator("#compare-open").click();
  await page.locator("#matches").getByText(/磁盘不足/).waitFor();
  await page.keyboard.press("Escape");
  await page.locator("#query").click();
  await page.locator("#result").getByText("验证节点").waitFor();
  await page.locator("#ask").click();
  assert.match(await page.locator("#reference").textContent(), /A → C · 成功/);
  await page.locator("#chat-input").fill("请解释这次查询");
  await page.locator("#chat-send").click();
  await page.locator("#chat-log .mine").getByText("请解释这次查询",{exact:true}).waitFor();
  assert.match(await page.locator("#chat-log .mine small").last().textContent(),/引用.*A → C/);
  await page.keyboard.press("Escape");
  await page.locator("#source").selectOption("B");
  await page.locator("#peer-panel").getByText("采样一致").waitFor();
  assert.equal(await page.locator("#query").isVisible(),false);
  assert.equal(await page.locator("#compare-open").isDisabled(),true);
  assert.equal(await page.locator("#projects-open").isDisabled(),true);
  assert.equal(await page.locator("#rename-open").isVisible(),false);
  assert.equal(await page.locator("#metric").isVisible(),false);
  assert.equal(await page.locator("#rows button").count(),1);
  assert.match(await page.locator("#facts").textContent(),/B \/ observer.*未知/);
  assert.equal(await page.locator("#peer-panel").getByText("缺目标记录").count(),1);
  assert.equal(await page.locator("#peer-records details").count(),2);
  assert.equal(await page.locator("#peer-records input").last().inputValue(),"3".repeat(32));
  if(process.env.CP_UI_FIXTURE==="1")await capture(page,"history");
  await page.locator("#refresh").click();
  await page.locator("[data-view=list]").click();
  assert.equal(await page.locator("#source").inputValue(),"B");
  assert.equal(await page.locator("#live-panel").isVisible(),false);
  await page.locator("#source").selectOption("A");
  assert.equal(await page.locator("#peer-records details").count(),0);
  assert.equal(await page.locator("#query").isEnabled(),true);
  await page.locator("#config-open").click();
  await page.locator("#feedback").getByText("先测试连接",{exact:false}).waitFor();
  await page.keyboard.press("Escape");
  await page.route("**/api/inventory",route=>route.abort());
  await page.locator("#refresh").click();
  await page.locator("#snapshot").getByText("当前路径未知").waitFor();
  assert.equal(await page.locator("#query").isDisabled(),true);
  await page.unroute("**/api/inventory");
  await page.locator("#refresh").click();
  await page.waitForFunction(()=>!document.querySelector("#query").disabled);
  await checkLargeDirectories(page);
  assert.deepEqual(errors,[]);
  console.log("owner UI: real authenticated HTTP handlers, hostname, request-context send, settings, stale/recover passed");
}


async function checkLargeDirectories(page) {
  const route="**/api/inventory";
  const sampleSize=[40,400];
  for (const count of sampleSize) {
    const rows=Array.from({length:count},(_,i)=>({
      source:"A",id:"Test"+i,kind:i%5===0?"desktop":"server",agents:["management"],
      private_host:"test-"+i+".invalid",link:"unknown"
    }));
    await page.route(route,r=>r.fulfill({json:{source:"A",agent:"management",at:Date.now()/1000,names:{},nodes:rows}}));
    await page.locator("#filter").fill("");
    await page.locator("[data-view=map]").click();
    const started=Date.now();
    await page.locator("#refresh").click();
    await page.waitForFunction(n=>document.querySelectorAll("#rows button").length===n,count);
    const drawn=Date.now()-started;
    assert.match(await page.locator("#blank").textContent(),/设备较多/);
    await page.locator("#filter").fill("test-"+(count-1)+".invalid");
    assert.equal(await page.locator("#rows button").count(),1);
    assert.equal(await page.locator("#devices button").count(),2);
    await page.locator("#rows button").first().click();
    assert.equal(await page.locator("#detail-name").textContent(),"Test"+(count-1));
    await page.locator("[data-view=list]").click();
    assert.equal(await page.locator("#detail-name").textContent(),"Test"+(count-1));
    await page.unroute(route);
    console.log(`${count} simulated entries: table after ${drawn}ms, graph filtering and selection preserved`);
  }
}

main().catch(error=>{console.error(error);process.exitCode=1});
