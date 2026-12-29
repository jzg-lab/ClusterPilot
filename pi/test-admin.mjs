import assert from "node:assert/strict";
import register from "./clusterpilot.ts";

let start;
let active = ["clusterpilot_nodes"];
const tools = new Map();
const pi = {
  on(event, handler) { assert.equal(event, "before_agent_start"); start = handler; },
  registerTool(tool) { tools.set(tool.name, tool); },
  getActiveTools() { return active; },
};
const endpoint = "https://gateway.invalid/mcp";
const token = "a".repeat(64);
const schema = {type:"object",properties:{scope:{type:"string"}},additionalProperties:false};
const connection = endpoint + " " + Buffer.from(JSON.stringify({
  node: "B", token, tools:["list_services","assign_project","action_status","shell","bootstrap"].map(name=>({name,description:"清单",inputSchema:schema}))
})).toString("base64");
process.env.CLUSTERPILOT_PEER_ONLY = "1";
process.env.CLUSTERPILOT_WEB_SERVICES = connection;
delete process.env.CLUSTERPILOT_WEB_CHAT;
register(pi);
assert.equal(start, undefined);
assert(!tools.has("clusterpilot_list_services"));
delete process.env.CLUSTERPILOT_WEB_SERVICES;
process.env.CLUSTERPILOT_WEB_CHAT = "1";
register(pi);
const prompt = (pairing=false) => start({systemPrompt:"原有约束",
  prompt:JSON.stringify({pairing,prompt:"新服务器和新项目该找谁？",selection:"土耳其 D"})}).systemPrompt;
assert.match(prompt(), /^原有约束[\s\S]*资源管理员/);
assert.match(prompt(), /clusterpilot_nodes/);
assert.doesNotMatch(prompt(), /土耳其 D|clusterpilot_bootstrap|服务权限|添加设备/);
assert.match(prompt(true), /添加设备/);
assert.match(prompt(), /没有外部 Harness 也能办/);
assert.doesNotMatch(prompt("true"), /添加设备/);
assert.doesNotMatch(start({systemPrompt:"",prompt:"旧版消息"}).systemPrompt, /添加设备/);
active = ["clusterpilot_bootstrap"];
assert.match(prompt(), /clusterpilot_bootstrap/);
assert.match(prompt(), /站点运维准备新机/);
assert.match(prompt(), /不提节点 ID 或仓库地址/);
assert.doesNotMatch(prompt(true), /站点运维准备新机/);
assert.doesNotMatch(prompt(), /clusterpilot_nodes/);
for (const value of [connection.replace("https:", "http:"), endpoint + " malformed", endpoint]) {
  process.env.CLUSTERPILOT_WEB_SERVICES = value;
  register(pi);
  assert(!tools.has("clusterpilot_list_services"));
  assert.equal(prompt().includes("服务权限"),value===endpoint);
}
process.env.CLUSTERPILOT_WEB_SERVICES = connection;
register(pi);
assert.equal(process.env.CLUSTERPILOT_WEB_SERVICES, undefined);
active = ["clusterpilot_list_services"];
assert(!tools.has("clusterpilot_bootstrap") && !tools.has("clusterpilot_shell"));
assert.doesNotMatch(prompt(), /clusterpilot_assign_project|clusterpilot_inspect_device|添加设备/);
assert.match(prompt(), /逐项核对 role 和 state/);
assert.match(prompt(true), /添加设备/);
active.push("clusterpilot_action_status","clusterpilot_assign_project");
assert.match(prompt(), /clusterpilot_assign_project 提交/);
assert.doesNotMatch(prompt(true), /clusterpilot_inspect_device/);
active.pop();
assert.doesNotMatch(prompt(), /clusterpilot_assign_project|create=true/);
const list = tools.get(active[0]);
assert.match(list.description, /仅限设备 B/);
assert.deepEqual(list.parameters, schema);
assert(!JSON.stringify([prompt(),list]).includes(token));
const args = {scope:"gallery"};
const content = [{type:"text",text:"受限结果"}];
let response = {id:"list",result:{content,isError:false}};
let status = 200;
globalThis.fetch = async (url,init) => {
  assert.equal(url,endpoint);
  assert.equal(init.redirect,"error");
  assert.equal(init.headers.Authorization,"Bearer "+token);
  assert.deepEqual(JSON.parse(init.body),{jsonrpc:"2.0",id:"list",method:"tools/call",params:{name:"list_services",arguments:args}});
  return Response.json(response,{status});
};
assert.deepEqual((await list.execute("list",args)).content,content);
response.result.isError = true;
await assert.rejects(list.execute("list",args), /受限结果/);
response.id = "different";
await assert.rejects(list.execute("list",args), /核对授权/);
status = 401;
await assert.rejects(list.execute("list",args), /授权已失效/);
console.log("Administrator prompt, active tools, scoped MCP calls and revocation passed");
