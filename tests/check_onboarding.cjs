// Exercise the owner UI on the local web fixture. Only device progress is
// simulated here. tests/pair_linux.py runs the actual two-node protocol.
const assert=require("node:assert/strict");
async function capture(page,name){
  const dir=process.env.CP_WEB_SCREENSHOTS;
  if(dir)await page.screenshot({path:require("node:path").resolve(dir,name+".png"),animations:"disabled",fullPage:true});
}

module.exports=async function checkOnboarding(page){
  const modal=page.locator("#modal");
  const click=name=>page.getByRole("button",{name,exact:true}).click();
  const messages=[];
  await page.route("**/api/chat",route=>route.fulfill({json:{supports_selection:true,turns:messages}}));
  await page.route("**/api/chat/send",route=>{
    messages.push({...route.request().postDataJSON(),state:"done",reply:"回执"});
    return route.fulfill({json:{}});
  });
  await page.locator("#speech").click();
  await page.locator("#send-talk:enabled").waitFor();
  const draft="把现有服务关联到新项目";
  const input=page.locator("#prompt");
  await input.fill(draft);
  await click("服务权限");
  await modal.getByText("允许只读").waitFor();
  assert.equal(await modal.getByLabel("允许读取").inputValue(),"");
  assert.equal(await modal.locator("select").count(),3);
  assert.ok(await modal.getByText("允许只读").isDisabled());
  await page.keyboard.press("Escape");
  await modal.waitFor({state:"hidden"});
  assert.ok(await page.locator("#conversation").isVisible());
  assert.equal(await input.inputValue(),draft);
  await click("服务权限");
  await modal.getByLabel("允许读取").selectOption("32");
  await click("允许只读");
  await modal.getByText(/已授权管理员 · 东京 C/).waitFor();
  await click("返回对话");
  assert.match(await page.locator("#talk-context").innerText(),/东京 C/);
  await page.locator("#conversation>small").getByText(/C · 只读/).waitFor();
  assert.equal(await page.getByRole("link",{name:"核对服务清单"}).getAttribute("href"),"/?device=C");
  assert.equal(await input.inputValue(),draft);
  await click("服务权限");
  await modal.getByLabel("允许读取").selectOption("31");
  assert.equal(await modal.getByLabel("允许的操作").inputValue(),"");
  await modal.getByLabel("允许的操作").selectOption("assign_project");
  await capture(page,"admin-permission");
  const response=page.waitForResponse(r=>r.url().endsWith("/api/assistant")&&r.request().postDataJSON().op==="grant");
  await click("授权一次关联项目");
  assert.deepEqual(Object.keys(await (await response).json()).sort(),["expires","id"]);
  await modal.getByText(/已授权管理员 · 香港 B/).waitFor();
  assert.doesNotMatch(await modal.innerText(),/访问令牌|[0-9a-f]{64}/);
  await click("返回对话");
  assert.equal(await input.inputValue(),draft);
  assert.match(await page.locator("#talk-context").innerText(),/香港 B/);
  assert.equal(messages.length,0);
  await page.locator("#send-talk:enabled").click();
  await page.locator("#conversation>small").getByText(/B · 关联项目 · 尚未使用/).waitFor();
  assert.equal(await page.getByRole("link",{name:"去服务清单手动关联"}).getAttribute("href"),"/?device=B");
  assert.equal(messages[0].prompt,draft);
  assert.equal(messages[0].selection,"香港 B");
  await click("服务权限");
  await modal.getByText("关联项目 · 尚未使用").waitFor();
  await modal.getByRole("button",{name:/^撤销 管理员/}).click();
  await modal.getByText("关联项目 · 尚未使用").waitFor({state:"detached"});
  await click("关闭");
  assert.equal(await page.locator("#conversation>small").innerText(),"");
  messages.length=0;
  await input.fill("");
  await page.locator("#close-talk").click();
  await click("接入 AI");
  await modal.getByText("生成只读授权").waitFor();
  assert.equal(await modal.getByLabel("允许读取").inputValue(),"31");
  assert.equal(await modal.getByLabel("可见内容").inputValue(),"summary");
  for(const client of ["Codex","Claude Code","MCP"]){
    await modal.getByLabel("使用的助手").selectOption(client);
    await click("生成只读授权");
    await modal.getByText("访问令牌",{exact:true}).waitFor();
    assert.doesNotMatch(await modal.innerText(),/[0-9a-f]{64}/);
    const config=await modal.locator("code").last().innerText();
    assert.ok(config.includes(new URL(page.url()).origin+"/mcp"));
    if(client==="Claude Code")assert.equal(JSON.parse(config).mcpServers.clusterpilot.headers.Authorization,"Bearer ${CLUSTERPILOT_TOKEN}");
    if(client==="Codex")assert.match(config,/bearer_token_env_var = "CLUSTERPILOT_TOKEN"/);
    await click("管理授权");
    await modal.getByText("尚未读取").waitFor();
    await modal.getByRole("button",{name:/^撤销 /}).click();
    await modal.getByText("尚未读取").waitFor({state:"detached"});
  }
  await modal.getByLabel("可见内容").selectOption("services");
  await modal.getByLabel("现场操作").selectOption("inspect_device");
  await click("授权一次现场操作");
  await modal.getByText("访问令牌",{exact:true}).waitFor();
  await click("管理授权");
  await modal.getByText("立即自检 · 尚未使用").waitFor();
  await modal.getByRole("button",{name:/^撤销 /}).click();
  await modal.getByText("尚未读取").waitFor({state:"detached"});
  if(process.env.CP_HARNESS_TEST==="1"){
    await click("项目与知识");
    await modal.getByLabel("允许做什么").waitFor();
    assert.equal(await modal.getByLabel("允许做什么").inputValue(),"view");
    await modal.getByLabel("允许做什么").selectOption("learn");
    await modal.getByText(/允许修改并生成授权/).waitFor();
    assert.match(await modal.textContent(),/write_knowledge/);
    await modal.getByLabel("允许做什么").selectOption("copy-101");
    assert.doesNotMatch(await modal.textContent(),/write_knowledge/);
    assert.match(await modal.textContent(),/read_copy/);
    await capture(page,"project-permission");
    await click("生成只读授权");
    await modal.getByText("访问令牌",{exact:true}).waitFor();
    assert.match(await modal.innerText(),/CLUSTERPILOT_PROJECT_TOKEN/);
    assert.match(await modal.innerText(),/\/mcp\/project/);
    assert.doesNotMatch(await modal.innerText(),/[0-9a-f]{64}/);
    await click("管理授权");
    await modal.getByRole("button",{name:/^撤销 /}).click();
    await modal.getByText("尚未读取").waitFor({state:"detached"});
  }
  await click("关闭");
  await click("备份与恢复");
  if(process.env.CP_RECOVERY_BROWSER==="1"){
    assert.equal(await modal.getByLabel("备份频率").inputValue(),"1");
    await modal.getByLabel("备份频率").selectOption("0");
    await click("保存计划");
    await modal.getByText("仅手动备份",{exact:true}).waitFor();
    await click("立即备份");
    await modal.getByText("已备份",{exact:true}).waitFor();
    await click("演练恢复");
    const checked=modal.locator(".check-line").filter({hasText:"上次演练通过"});
    await checked.getByText(/\d{1,2}:\d{2}/).waitFor();
    await modal.getByText("已备份",{exact:true}).waitFor();
    await capture(page,"standby-plan");
    assert.doesNotMatch(await modal.innerText(),/[0-9a-f]{64}/);
  }else await modal.getByText("尚未配置备用机").waitFor();
  await click("关闭");
  await click("添加设备");
  await modal.getByText("这台中枢尚未启用设备配对。").waitFor();
  await click("关闭");

  let state={enabled:true,network:"studio",devices:[],pending:null};
  const api="**/api/pairing";
  await page.route(api,async route=>{
    const req=route.request().postDataJSON();
    if(req.op==="invite"){
      state.pending={name:req.name,phase:"issued",id:"test",address:"10.213.54.2",expires:Math.floor(Date.now()/1000)+600};
      return route.fulfill({json:{pending:state.pending,code:"only-used-in-this-test",command:"fixture-installer"}});
    }
    if(req.op==="cancel")state.pending=null;
    if(req.op==="approve"){
      assert.equal(req.fingerprint,state.pending.fingerprint);
      state.pending.phase="approved";
    }
    return route.fulfill({json:state});
  });
  try{
    await click("添加设备");
    await modal.getByRole("textbox").fill("工作室");
    await click("生成安装命令");
    await click("查看命令");
    await modal.getByText("fixture-installer").waitFor();
    await click("取消邀请");
    await modal.getByRole("textbox").fill("备用机");
    await click("生成安装命令");
    await modal.getByText("一次性配对码",{exact:true}).waitFor();
    await click("关闭");
    await click("添加设备");
    await modal.getByText(/配对码只显示一次/).waitFor();
    assert.equal(await modal.locator("code").count(),0);
    state.pending.phase="review";
    state.pending.fingerprint="sample-fingerprint";
    await modal.getByText("sample-fingerprint").waitFor();
    await click("确认连接");
    await modal.getByText(/已批准，等待/).waitFor();
    state.pending.phase="connected";
    state.devices=[{...state.pending,verified:Math.floor(Date.now()/1000)}];
    await modal.getByText(/备用机 已验证连接/).waitFor();
    await click("带进度问管理员");
    await page.locator("#talk-context").getByText(/已验证连接/).waitFor();
    assert.equal(messages.length,0);
    await input.fill("下一步做什么？");
    await page.locator("#send-talk:enabled").click();
    await page.locator("#chat-feed").getByText("回执",{exact:true}).waitFor();
    assert.equal(messages[0].selection,"新设备配对 · 已验证连接，未开启自检");
    assert.doesNotMatch(JSON.stringify(messages),/only-used|fixture-installer|fingerprint|10\.213|备用机/);
    await page.locator("#close-talk").click();
    assert.match(await page.locator("#resource-count").innerText(),/^6 台设备/);
    await page.locator(".connect-devices button").filter({hasText:"备用机"}).click();
    await modal.getByText(/未开放自检/).waitFor();
    await click("关闭");
  }finally{
    await page.unroute(api);
    await page.unroute("**/api/chat");
    await page.unroute("**/api/chat/send");
  }
  console.log("Owner connections: administrator, three MCP templates, scoped grants, revocation and pairing handoff passed");
};

// Run directly for the HTTPS recovery host. The owner page uses this file as a module.
if(require.main===module)(async()=>{
  const {createRequire}=require("node:module");
  const {chromium}=createRequire(require.resolve("../ui/package.json"))("playwright");
  const {site,password}=JSON.parse(require("node:fs").readFileSync(0,"utf8"));
  assert.match(site,/^https:\/\/127\.0\.0\.1:\d+$/);
  const browser=await chromium.launch({channel:"chrome"});
  try{
    for(const viewport of [{width:1280,height:890},{width:375,height:812}]){
      const context=await browser.newContext({viewport,ignoreHTTPSErrors:true,httpCredentials:{username:"owner",password,origin:site}});
      const page=await context.newPage(),failures=[];
      page.setDefaultTimeout(8000);
      page.on("pageerror",err=>failures.push(err.name));
      page.on("response",r=>{if(r.status()>=400&&r.status()!==401)failures.push(new URL(r.url()).pathname)});
      await context.route("**/*",route=>new URL(route.request().url()).origin===site?route.continue():route.abort());
      await page.goto(site+"/?device=B");
      const banner=page.locator(".recovery-banner");
      await banner.getByText("B 只读备用站").waitFor();
      assert.match(await banner.innerText(),/A 无法访问/);
      await page.locator("#overview").getByText("上次自检记录").waitFor();
      assert.equal(await page.locator("#trip:visible,#ask-pi:visible,#dashboard-link:visible,.connect-actions:visible,.ownership button:visible").count(),0);
      await capture(page,"standby-"+viewport.width);
      await page.locator("#digital").click();
      await page.locator("#stack .base-card").filter({hasText:"香港"}).waitFor();
      assert.ok(await banner.isVisible());
      assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
      await page.getByText("查看状态",{exact:true}).click();
      await page.getByText("已启动只读备用站").waitFor();
      assert.match(await page.locator("body").innerText(),/C 的检查[\s\S]*D 的检查/);
      assert.deepEqual(failures,[]);
      await context.close();
    }
    console.log("Standby: independent HTTPS login, desktop, phone, inventory, digital space and witness status passed");
  }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
