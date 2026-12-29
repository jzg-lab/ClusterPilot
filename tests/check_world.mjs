// No network. Check the owner's two-space identity and freshness boundaries.
import assert from "node:assert/strict";
import test from "node:test";
import {readFile} from "node:fs/promises";
import {allowed,catalog,inventory,reading,sample,localHost,serviceGroups,attachObservations} from "../ui/cognition/world/catalog.js";
import {applicationTier,organizedGroups,matchesService,purpose,projectLead,serviceSections,containsGroup,serviceTitle} from "../ui/cognition/world/organization.js";
import {directoryScene} from "../ui/cognition/world/directory.js";
import {adminReceipt,chatRequest} from "../ui/chat-request.js";

test("one administrator keeps the user's words and optional selection distinct",()=>{
  const prompt="新服务和机器应该找谁加？", selection="土耳其 D";
  const first=chatRequest(prompt,selection,true);
  assert.equal(first.prompt,prompt);
  assert.equal(first.selection,selection);
  assert.equal(chatRequest(prompt,selection,true,first),first);
  assert.notEqual(chatRequest(prompt,null,true,first).id,first.id);
  const old=chatRequest(prompt,selection,undefined);
  assert.match(old.prompt,/仅供参考.*土耳其 D/);
  assert.equal(chatRequest(prompt,selection,undefined,old),old);
  assert.equal(chatRequest("a".repeat(3000),selection,true),null);
});

test("administrator receipts reflect the authorized operation, independently of reply text",async()=>{
  const element={ownerDocument:{createElement:()=>({})},append(_,link){this.link=link}};
  const row={client:"管理员",node:"B",live:"assign_project",expires:Date.now()/1000+600};
  const grants=[{...row,client:"Orca",node:"C"},row];
  const receipt=adminReceipt(async()=>({grants}),element);
  await receipt.read();
  assert.match(element.textContent,/B · 关联项目 · 尚未使用/);
  assert.equal(element.link.href,"/?device=B");
  row.started=1;
  await receipt.read();
  assert.match(element.textContent,/已发起，结果待核对/);
  row.outcome="ok";row.receipt="cf".repeat(16);
  assert.equal(await receipt.read(),row);
  assert.ok(element.textContent.endsWith("已核实 · 回执 "+row.receipt));
  const pending=receipt.read();
  receipt.clear();
  assert.equal(await pending,undefined);
  assert.equal(element.textContent,"");
  grants.pop();
  await receipt.read();
  assert.equal(element.textContent,"");
});

const registry=JSON.parse(await readFile(new URL("../deploy/web/workspace/project.json",import.meta.url),"utf8"));
const scene={view:{
  nodes:registry.filter(f=>f.type==="object").map(f=>({...f,layers:registry.filter(d=>d.type==="layer"&&d.object===f.id).map(d=>d.layer)})),
  facts:registry.filter(f=>f.type==="link").map(fact=>({fact}))
}};
function details(){
  const result=new Map();
  for (const fact of registry.filter(f=>f.type==="attribute")) {
    if (!result.has(fact.object)) result.set(fact.object,{fields:{}});
    result.get(fact.object).fields[fact.field]={value:{fact}};
  }
  return result;
}
const row=id=>({id,resource_agents:["management"]});
const list={source:"A",agent:"management",nodes:["Mac","C","B","D","A","extra"].map(row),
  names:{B:"东京 C",C:"香港 B",extra:"香港 B"}};
const make=(info=details())=>catalog(scene,info,inventory(structuredClone(list)));
test("directory identity survives reordering, renames, duplicate labels, missing and added devices",()=>{
  const {devices,objects,home,hosts}=make();
  assert.equal(home.key,"A");
  assert.equal(objects.get(31).row.id,"B");
  assert.equal(objects.get(32).row.id,"C");
  assert.equal(devices.length,6);
  assert.equal(devices.filter(d=>d.location).length,4);
  assert.equal(objects.get(33).location.area,"国家");
  assert.equal(objects.get(21).location,null);
  assert.equal(objects.get("inventory:extra").inventoryOnly,true);
  assert.equal(allowed(home),false);
  assert.equal(allowed(objects.get(33)),false);
  assert.deepEqual(hosts.get(44).map(n=>n.key),["B"]);
  assert.deepEqual(objects.get(31).projects[0].via.map(n=>n.id),[41,44]);
  assert.deepEqual(objects.get(31).programs.map(n=>n.id),[41,44]);
  assert.equal(catalog(scene,details(),null).devices.filter(allowed).length,0);
});
test("reject conflicting identifiers, invalid coordinates and a foreign directory",()=>{
  const info=details();
  info.get(31).fields["设备编号"].value={fact:{...info.get(31).fields["设备编号"].value.fact,value:"C"}};
  info.get(32).fields["示意纬度"].conflict=true;
  const {objects}=make(info);
  for(const id of [31,32])assert.equal(allowed(objects.get(id)),false);
  assert.equal(objects.get(32).location,null);
  for(const change of [{source:"B"},{agent:"observer"},{nodes:[row("C"),row("C")]},{nodes:[{...row("C"),source:"B"}]}])
    assert.throws(()=>inventory({...list,...change}));
});
const resources={cpu_threads:2,os:"linux",arch:"x86_64",memory_available_bytes:4,memory_total_bytes:8,
  disk_available_bytes:5,disk_total_bytes:10};
test("capacity is scoped to one target, grant, clock and valid measurements",()=>{
  const device=make().objects.get(32),now=Date.now();
  const stamp=new Date(now).toISOString();
  const record={agent:"management",node:"C",action:"resources",source:"A",request_id:"fixture",
    result:"ok",sampled_at:stamp,at:stamp,resources};
  device.row.capacity=record;
  assert.deepEqual(reading(device,now),resources);
  assert.equal(reading(device,now+120000),null);
  assert.equal(reading(device,now-10001),null);
  for (const change of [{source:"B"},{node:"B"},{agent:"observer"},{action:"hostname"},{sampled_at:"invalid"},
    {request_id:null},{result:"forbidden"},{resources:{...resources,memory_available_bytes:64}}]) {
    device.row.capacity={...record,...change};
    assert.equal(reading(device,now),null);
  }
  device.row.capacity=record;
  device.row.resource_agents=[];
  assert.equal(reading(device,now),null);
});
test("a broken device connection never repeats a capacity request",async t=>{
  const fake=t.mock.method(globalThis,"fetch",async()=>{throw new TypeError("disconnected")});
  const device=make().objects.get(31);
  assert.equal(await sample(device,new AbortController().signal),"未取得有效采样");
  assert.equal(fake.mock.callCount(),1);
  assert.equal(reading(device),null);
});
test("refuse mismatched, revoked, failed, stale and cancelled replies",async t=>{
  const device=make().objects.get(31),controller=new AbortController();
  let reply,remove=false;
  const fake=t.mock.method(globalThis,"fetch",async(path,request)=>{
    assert.equal(path,"/api/resources");
    assert.deepEqual(JSON.parse(request.body),{node:"B"});
    if(remove)device.row.resource_agents=[];
    return Response.json(reply);
  });
  const ok={node:"B",request_id:"local",sampled_at:new Date().toISOString(),resources};
  for (const mismatch of [{node:"C"},{source:"B"},{agent:"observer"},{error:"forbidden"},{sampled_at:"1999-01-01"}]) {
    reply={...ok,...mismatch};
    assert.ok(await sample(device,controller.signal));
    assert.equal(reading(device),null);
  }
  reply=ok;
  assert.equal(await sample(device,controller.signal),"");
  assert.deepEqual(reading(device),resources);
  remove=true;
  assert.ok(await sample(device,controller.signal));
  assert.equal(reading(device),null);
  assert.ok(await sample(device,controller.signal));
  assert.equal(fake.mock.callCount(),7);
  device.row.resource_agents=["management"];
  controller.abort();
  assert.ok(await sample(device,controller.signal));
});

test("local focus follows an unambiguous host, projects with multiple hosts keep their starting point",()=>{
  const data=make(),tokyo=data.objects.get(32),project=data.objects.get(1);
  assert.equal(localHost(data,data.objects.get(42)),tokyo);
  assert.equal(localHost(data,project),null);
  assert.equal(localHost(data,project,tokyo),tokyo);
  assert.equal(localHost(data,data.objects.get(41),tokyo),data.objects.get(31));
  assert.equal(localHost(data,{id:493},tokyo),null);
});

test("devices and projects expose the same witnessed paths without inventing host links",()=>{
  const data=make(),paths=id=>data.paths.get(id)??[];
  const ids=path=>path.nodes.map(n=>n.id);
  const tokyo=paths(32),project=paths(1);
  assert.deepEqual(tokyo.map(ids),[[1,42,32],[31,44,42,32]]);
  assert.deepEqual(tokyo[1].links.map(l=>l.kind),["hosted_on",{related:"获准查询"},"hosted_on"]);
  assert.equal(tokyo[1].links[0].source,44);
  assert.deepEqual(project.find(p=>p.nodes.includes(data.entry(42))),tokyo[0]);
  assert.deepEqual(new Set(project.flatMap(ids).filter(id=>data.entry(id).programs)),new Set([21,31,32,33,data.home.id]));
  assert.deepEqual(paths("inventory:extra"),[]);
  // Another placement makes the endpoints of the cross-site link ambiguous.
  const extra={fact:{type:"link",source:44,target:32,kind:"hosted_on"}};
  const shared=catalog({view:{...scene.view,facts:[...scene.view.facts,extra]}},details(),null);
  assert.ok(!shared.paths.get(32).some(p=>p.nodes.length===4));
  assert.ok(shared.paths.get(44).some(p=>ids(p).join()==="44,42"));
});

test("unverified scopes and old records never join a current deployment",()=>{
  const data=make(),device=data.objects.get(32),other=data.objects.get(31);
  device.programs.push(...[109,110,111,112].map(id=>({id,name:"web",layers:["services"]})));
  const item=(id,identity,current=true,running=1)=>({id,scope:"studio",source:"compose",identity,current,running});
  const items=[item(109,"one"),item(110,"two",true,0),item(111,null),item(112,"old",false),item(41,"foreign")];
  attachObservations(data,{device:32,items});
  assert.equal(other.programs.find(n=>n.id===41).observation,undefined);
  const list=filter=>serviceGroups(device,filter).map(g=>g.items.map(n=>n.id));
  assert.deepEqual(list(),[[109],[110],[111],[42]]);
  assert.deepEqual(list("running"),[[109],[111]]);
  assert.deepEqual(list("stopped"),[[110]]);
  assert.deepEqual(list("history"),[[112]]);
});

test("raw observations can be opened without changing graph identities, hosts or project edges",()=>{
  const data=make(),host=data.objects.get(32);
  const ids=[...data.objects.keys()],edges=structuredClone(data.links),hosts=[...data.hosts.keys()];
  const obs=(id,role,scope="gallery")=>({id,object:null,role,scope,source:scope==="system"?"systemd":"compose",
    state:"running",instances:1,running:1,current:true,projects:[]});
  const items=[obs(70000,"web"),obs(70010,"worker"),obs(70020,"web","gallery-shop"),
    {...obs(70030,"cron.service","system"),state:"failed",running:0},obs(70040,"unfamiliar.service","system"),
    {...obs(42,"clusterpilot-member-node.service","system"),object:42,projects:[1]}];
  const scan={device:32,node:"C",live:true,items};
  for(const wrong of [obs(41,"duplicate"),{...obs(70100,"fake"),projects:[1]},items[0]])
    assert.throws(()=>attachObservations(data,{...scan,items:[...items,wrong]}));
  assert.equal(data.records.size,0);
  attachObservations(data,scan);
  assert.deepEqual([...data.objects.keys()],ids);
  assert.deepEqual([...data.hosts.keys()],hosts);
  assert.deepEqual(data.links,edges);
  assert.equal(data.records.size,5);
  assert.equal(localHost(data,data.entry(70000)),host);
  assert.equal(data.entry(70000).recordOnly,true);
  assert.equal(data.paths.has(70000),false);
  assert.equal(data.entry(42),data.objects.get(42));
  assert.deepEqual(host.projects[0].via.map(n=>n.id),[42]);
  const groups=serviceGroups(host,"overview");
  const cards=applicationTier(groups).flatMap(g=>g.items);
  assert.deepEqual(cards.map(c=>c.name).sort(),["ClusterPilot","gallery"]);
  const gallery=cards.find(c=>c.name==="gallery");
  assert.equal(gallery.parts,2);
  assert.equal(data.entry(gallery.id),undefined);
  const parts=applicationTier(groups,gallery.groupKey)[0].items;
  assert.deepEqual(parts.map(p=>p.members.length),[2,1]);
  assert.deepEqual(applicationTier(groups,parts[0].groupKey)[0].items.map(n=>n.id),[70000,70010]);
  assert.equal(serviceGroups(host,"failed")[0].items[0].id,70030);
  assert.equal(serviceGroups(host,"current").flatMap(g=>g.items).length,items.length);
});

test("an interrupted local continuation is marked as partial, not an empty host",async()=>{
  const view={nodes:[scene.view.nodes.find(n=>n.id===32)],facts:[],until:90,at:{}};
  const output=await directoryScene({view},async req=>({nodes:[],facts:[],until:60,truncated:req.op==="explore"}));
  assert.equal(output.view.partial,true);
  assert.equal(output.view.truncated,true);
  assert.equal(output.view.until,60);
});

test("only complete inner rings avoid re-reading edges, page cursors and expiry survive batching",async()=>{
  const device=id=>({id,class:{entity:"device"}});
  const edge=(source,target)=>({fact:{id:target,type:"link",source,target}});
  const view={at:{},nodes:[{id:1,class:{entity:"project"}},device(2),device(3)],
    facts:[edge(1,2),edge(2,3)],until:90,truncated:false};
  for(const [folded,truncated] of [[[],false],[[2],false],[[],true]]){
    const roots=[],continued=[];
    const page={nodes:[],facts:[],until:85,truncated:false};
    async function batch(queries){
      assert.ok(queries.length<=8);
      return queries.map(req=>{
        if(req.plane?.layer==="hosts")return {...page,truncated:true,after:{id:3}};
        if(req.op==="explore"){
          roots.push(req.walk.root.id);
          if(req.walk.root.id===3)return {...page,truncated:true,cursor:"continue"};
        }
        return page;
      });
    }
    async function read(req){
      continued.push(req.after?.id??req.cursor);
      return {...page,nodes:[device(req.after?4:5)],until:req.after?80:50};
    }
    const result=await directoryScene({focus:1,folded,view:{...view,truncated}},read,{batch,depth:2});
    assert.deepEqual(roots,truncated||folded.length?[1,2,3,4]:[3,4]);
    assert.deepEqual(continued,[3,"continue"]);
    assert.deepEqual([...result.details.keys()],[2,3,4,5]);
    assert.equal(result.view.until,50);
    assert.equal(result.view.partial,false);
  }
});

test("the live directory reader includes an independent machine and continues through 1001 programs",async t=>{
  const {existsSync}=await import("node:fs");
  if(!existsSync(new URL("../node-rs/target/debug/clusterpilot-cognition",import.meta.url))) {
    t.skip("Build clusterpilot-cognition for the SQLite fixture");return;
  }
  const {inspect}=await import("../docs/experiments/self-project/discovery/reader.mjs");
  const extra=[];
  const add=(id,entity,level)=>extra.push({type:"object",id,name:"sample "+id,class:{entity},aliases:[]},
    {type:"layer",object:id,layer:level});
  const link=(id,source,kind,target)=>extra.push({type:"link",id,source,target,kind,until:null});
  for(let i=0;i<1000;i++){add(10000+i,"service","services");link(12000+i,10000+i,"hosted_on",32)}
  add(14000,"device","hosts");add(14001,"project","projects");add(14002,"service","services");
  link(14003,14002,"hosted_on",14000);link(14004,14001,{related:"使用"},14002);
  await inspect(extra,async({at,read,home})=>{
    assert.ok(home.objects.get(32).programs.length<1001);
    const view={nodes:scene.view.nodes,facts:scene.view.facts,at,until:Infinity};
    const actual=catalog(await directoryScene({view},read),details(),null);
    assert.equal(actual.partial,false);
    assert.equal(actual.objects.get(32).programs.length,1001);
    const independent=actual.objects.get(14000);
    assert.deepEqual(independent.programs.map(n=>n.id),[14002]);
    assert.equal(independent.projects[0].project.id,14001);
    assert.equal(independent.projects[0].via[0].id,14002);
  });
});

test("fleet overview separates observations from graph facts and never invents ownership",()=>{
  const projects=[{project:{name:"相册",id:77}},{project:{name:"共享",id:78}}];
  const item=(id,role,options={})=>({id,name:role,observation:{id,role,scope:"gallery",source:"compose",
    running:1,instances:1,state:"running",current:true,projects:[],...options}});
  const system={source:"systemd",scope:"system"};
  const programs=[
    item(2,"web",{projects:[77]}),item(3,"redis",{projects:[78,77]}),item(4,"postgres"),
    item(5,"migrate",{state:"exited",running:0}),item(6,"web",{scope:"gallery-alt"}),
    item(7,"worker",{projects:[77],current:false}),item(8,"db",{source:"docker",scope:"docker"}),
    item(9,"ssh.service",system),item(10,"nginx.service",system),item(11,"clusterpilot-inventory.service",system),
    item(12,"cron.service",{...system,state:"failed",running:0}),item(13,"zz-22.service",system),
    item(14,"redis.service",{...system,projects:[78,77]}),item(15,"nginx.service",{...system,projects:[77,78]}),
    {id:16,name:"仅登记"}];
  const device={discovery:{node:"B"},programs,projects};
  const original=structuredClone(device);
  const groups=serviceGroups(device,"overview"),gallery=groups.find(g=>g.group==="gallery");
  assert.equal(gallery.assigned,2);
  assert.deepEqual(gallery.related.sort(),["共享","相册"]);
  assert.match(gallery.summary,/数据库.*缓存.*网页界面/);
  assert.deepEqual(groups.find(g=>g.kind==="project").items.map(n=>n.id).sort(),[14,15]);
  assert.deepEqual(groups.find(g=>g.kind==="system").items.map(n=>n.id),[12,9]);
  assert.deepEqual(groups.find(g=>g.kind==="other").items.map(n=>n.id).sort((a,b)=>a-b),[8,10,13]);
  assert.deepEqual(groups.flatMap(g=>g.items.map(n=>n.id)).sort((a,b)=>a-b),[2,3,4,5,6,8,9,10,11,12,13,14,15,16]);
  const all=key=>organizedGroups(device,key).flatMap(g=>g.items.map(n=>n.id)).sort((a,b)=>a-b);
  assert.deepEqual(all("history"),[7]);
  assert.deepEqual(all("containers"),[2,3,4,5,6,8]);
  assert.deepEqual(all("system"),[9,12]);
  assert.deepEqual(all("stopped"),[5,12]);
  assert.deepEqual(all("failed"),[12]);
  assert.deepEqual(all("unknown"),[4,5,6,8,9,10,11,12,13]);
  assert.deepEqual(device,original);
  const other={...device,programs:[item(17,"worker")]};
  assert.deepEqual(organizedGroups(other)[0].related,[]);
  assert.deepEqual(organizedGroups(other)[0].items.map(n=>n.id),[17]);
});

test("service names remain hints, generic containers and misleading substrings are not host infrastructure",()=>{
  for(const [source,role,expected] of [
    ["systemd","clusterpilot-web.service","网页网关"],["systemd","systemd-journald.service","系统日志"],
    ["systemd","systemd-fsck@volume.service","文件系统维护"],["systemd","nginx.service","网站入口"],
    ["systemd","docker.service","容器运行环境"],["docker","docker","用途待识别"],["compose","systemd-journald","用途待识别"],
    ["systemd","not-a-redistribution.service","用途待识别"],["compose","gallery-redis","缓存"],
    ["compose","migrate","数据迁移"],["docker","constructor","用途待识别"],["compose","__proto__","用途待识别"]
  ])assert.equal(purpose({source,role}).title,expected,role);
  assert.equal(matchesService({current:false,source:"systemd",role:"ssh.service",state:"failed"},"failed"),false);
});
test("only current, unambiguous project leads are shown, never prefix matches",()=>{
  const item={role:"web",scope:"albums",source:"compose",current:true,projects:[]};
  const similar={...item,scope:"albums-shop",projects:[2]};
  const linked={...item,role:"worker",projects:[2]};
  const projects=[{id:2,name:"相册"},{id:3,name:"其他"}];
  const lead=(items,p=projects)=>projectLead(item,{items},p);
  assert.equal(lead([similar]),null);
  assert.equal(lead([{...linked,current:false}]),null);
  assert.equal(lead([{...linked,source:"docker"}]),null);
  assert.equal(lead([linked]).project.name,"相册");
  assert.equal(lead([{...linked,projects:[2,3]}]),null);
  assert.equal(lead([linked,{...linked,projects:[3]}]),null);
  const exact=[...projects,{id:5,name:"Albums"}];
  assert.equal(lead([],exact).project.id,5);
  assert.equal(lead([linked],exact),null);
  assert.equal(lead([],[...exact,{id:6,name:"albums"}]),null);
  assert.equal(projectLead({...item,skipped:true},{items:[linked]},projects),null);
  assert.deepEqual(item.projects,[]);
  const programs=["albums-shop","demo","demo-api","albums","different","common-frontend","common-db"].map((scope,id)=>
    ({id,name:"web",observation:{...item,scope}}));
  const groups=organizedGroups({programs,projects:[]});
  assert.equal(groups.length,programs.length-1);
  assert.deepEqual(groups.find(g=>g.group==="albums").children.map(g=>g.group),["albums","albums-shop"]);
  assert.ok(serviceSections(groups).every(g=>!g.assigned&&g.items.length===1));
});

test("one application folder keeps the different scopes, raw IDs and selection boundaries",()=>{
  const programs=[];
  const add=(scope,roles,options={})=>{
    for(const role of roles.split(" ")){
      const id=programs.length+1;
      programs.push({id,name:role,observation:{id,scope,role,source:"compose",projects:[],current:true,running:1,state:"running",...options}});
    }
  };
  add("remnawave-edge","nginx");
  add("remnawave-node","remnanode");
  add("remnawave","remnawave postgres redis");
  add("remnawave-minishop","frontend backend postgres redis worker");
  add("remnawave-minishop","migrate",{running:0,state:"exited"});
  add("ai_chat_web","chat");
  add("system","clusterpilot-member-node.service",{source:"systemd",projects:[50]});
  add("system","clusterpilot-links.service clusterpilot-link-local.service clusterpilot-inventory.service clusterpilot-member-mesh.service clusterpilot-standby.service",{source:"systemd"});
  const device={programs,projects:[{project:{id:50,name:"ClusterPilot"}}]};
  const original=structuredClone(device);
  const groups=organizedGroups(device);
  const network=groups.find(g=>g.group==="Remnawave");
  assert.equal(groups.length,3);
  assert.equal(network.items.length,11);
  assert.deepEqual(network.children.map(g=>[g.label,g.items.length]),[["管理后台",3],["小商店",6],["访问入口",1],["网络连接",1]]);
  const shop=network.children[1];
  assert.equal(containsGroup(network,shop.key),true);
  assert.deepEqual(serviceSections(groups,network.key),network.children);
  assert.deepEqual(serviceSections(groups,shop.key),[shop]);
  assert.equal(serviceSections(groups,"missing").length,0);
  assert.ok(shop.items.every(n=>n.observation.scope==="remnawave-minishop"));
  const host=groups.find(g=>g.group==="ClusterPilot");
  assert.equal(host.assigned,1);
  assert.equal(host.items.length,6);
  assert.equal(host.children,undefined);
  assert.equal(groups.find(g=>g.group==="聊天应用").items.length,1);
  assert.equal(organizedGroups(device,"containers").filter(g=>g.source==="compose").length,5);
  assert.deepEqual(serviceSections(groups).flatMap(g=>g.items.map(n=>n.id)).sort((a,b)=>a-b),programs.map(n=>n.id));
  assert.deepEqual(device,original);
  add("docker","remnanode",{source:"docker"});
  const combined=organizedGroups(device).find(g=>g.group==="Remnawave");
  assert.equal(combined.items.length,12);
  assert.equal(combined.children.length,4);
  const connections=combined.children.find(g=>g.label==="网络连接");
  assert.deepEqual(connections.items.map(n=>n.observation.source).sort(),["compose","docker"]);
  assert.deepEqual(connections.items.map(n=>serviceTitle(n,purpose(n.observation),connections)).sort(),
    ["网络连接 · 应用内","网络连接 · 独立"].sort());
  assert.deepEqual(serviceSections([combined]).flatMap(g=>g.items.map(n=>n.id)).sort((a,b)=>a-b),
    [1,2,3,4,5,6,7,8,9,10,11,programs.length]);
  // A backup managed outside the containers belongs in its own section.
  programs.pop();
  add("system","remnawave-backup.service",{source:"systemd"});
  const backup=organizedGroups(device).find(g=>g.group==="Remnawave");
  assert.equal(backup.items.length,12);
  assert.equal(backup.children.length,5);
  const section=backup.children.find(g=>g.label==="备份任务");
  assert.deepEqual(serviceSections([backup],section.key).flatMap(g=>g.items),[programs.at(-1)]);
  assert.equal(backup.assigned,0);
});

test("standalone network programs, conflicting owners and cross-deployment projects stay distinct",()=>{
  const row=(id,source,scope,role,projects=[])=>({id,name:role,observation:{id,source,scope,role,projects,current:true,running:1,state:"running"}});
  const programs=[row(1,"docker","docker","remnanode"),row(2,"systemd","system","remnanode.service"),
    row(3,"systemd","system","x-ui.service"),row(4,"docker","docker","another-remnanode"),
    row(5,"compose","remnawave-edge","web",[81]),row(6,"compose","store","worker",[81]),
    row(7,"compose","store-web","web",[82]),row(8,"systemd","system","nginx.service",[81]),
    row(9,"compose","store-test","db"),row(10,"compose","store-api","api",[81,82])];
  const device={programs,projects:[{project:{id:81,name:"商店"}},{project:{id:82,name:"主页"}}]};
  const groups=organizedGroups(device);
  const ids=name=>groups.find(g=>g.group===name).items.map(n=>n.id).sort((a,b)=>a-b);
  assert.deepEqual(ids("Remnawave"),[1,2]);
  assert.match(groups.find(g=>g.group==="Remnawave").summary,/接收和转发/);
  assert.match(purpose(programs[0].observation).explanation,/清单里看不到/);
  assert.deepEqual(ids("其他程序"),[3,4]);
  assert.deepEqual(ids("商店"),[5,6,8]);
  assert.deepEqual(ids("主页"),[7]);
  assert.deepEqual(ids("store-test"),[9]);
  assert.deepEqual(ids("store-api"),[10]);
  assert.deepEqual(organizedGroups({...device,programs:[programs[0]]})[0].items,[programs[0]]);
  const entry=row(11,"compose","store-edge","nginx");
  const renamed=organizedGroups({...device,programs:[programs[5],entry]});
  assert.deepEqual(renamed.map(g=>[g.group,g.items.length,g.assigned]),[["商店",2,1]]);
  const conflict=organizedGroups({...device,programs:[programs[5],programs[6],entry]});
  assert.equal(conflict.length,3);
  assert.deepEqual(entry.observation.projects,[]);
});

test("a custom application uses the same folders on every machine, across service sources",()=>{
  for(const key of ["A","B","C","D","future-host"]){
    const programs=[];
    const add=(source,role,scope=source,projects=[],current=true)=>{
      const id=programs.length+1;
      programs.push({id,name:role,observation:{id,source,scope,role,projects,current,state:"running",running:1}});
    };
    add("compose","api","oak-lab",[55]);
    add("compose","postgres","oak-lab");
    add("compose","web","oak-lab-edge");
    add("systemd","oak-lab-worker.service");
    add("docker","oak-lab-redis");
    add("systemd","oak-lab-next.service");
    add("docker","oak-laboratory-redis");
    add("systemd","systemd-networkd.service");
    add("systemd","oak-lab-api.service","system",[],false);
    add("docker","oak-lab-backup","docker",[56]);
    add("systemd","northwind.service");
    add("systemd","northwind-web.service");
    add("systemd","prod.service");
    add("systemd","prod-worker.service");
    add("docker","nginx-web");
    add("systemd","nginx.service");
    const projects=[{project:{id:55,name:"茶社"}},{project:{id:56,name:"单独备份"}}];
    const device={key,discovery:{node:key},projects,programs},before=structuredClone(device);
    const groups=serviceGroups(device,"overview");
    const folder=name=>groups.find(g=>g.group===name);
    const ids=g=>g.items.map(n=>n.id).sort((a,b)=>a-b);
    const app=folder("茶社");
    assert.deepEqual(ids(app),[1,2,3,4,5],key);
    assert.deepEqual(app.children.map(g=>g.label).sort(),["主应用","访问入口","后台任务","缓存"].sort());
    assert.equal(app.assigned,1);
    assert.deepEqual(ids(folder("系统服务")),[8]);
    assert.deepEqual(ids(folder("单独备份")),[10]);
    assert.deepEqual(ids(folder("northwind")),[11,12]);
    assert.equal(folder("northwind").summary,"网页界面");
    assert.deepEqual(ids(folder("其他程序")),[6,7,13,14,15,16]);
    assert.deepEqual(serviceGroups(device,"history").flatMap(g=>g.items.map(n=>n.id)),[9]);
    assert.deepEqual(serviceSections(groups).flatMap(g=>ids(g)).sort((a,b)=>a-b),programs.filter(n=>n.observation.current).map(n=>n.id));
    assert.deepEqual(device,before);
    assert.equal(serviceGroups(device,"overview"),groups);
  }
});
