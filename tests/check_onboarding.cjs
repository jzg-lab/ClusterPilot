// Exercise the owner UI on the local web fixture. Only device progress is
// simulated here. tests/pair_linux.py runs the actual two-node protocol.
const assert=require("node:assert/strict");

module.exports=async function checkOnboarding(page){
  const modal=page.locator("#modal");
  const click=name=>page.getByRole("button",{name,exact:true}).click();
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
    await click("完成");
    assert.match(await page.locator("#resource-count").innerText(),/^6 台设备/);
    await page.locator(".connect-devices button").filter({hasText:"备用机"}).click();
    await modal.getByText(/未开放自检/).waitFor();
    await click("关闭");
  }finally{
    await page.unroute(api);
  }
  console.log("Owner connections: three MCP templates, scoped grants, revocation and pairing progress passed");
};
