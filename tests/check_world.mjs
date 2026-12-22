// No network. Check the owner's two-space identity and freshness boundaries.
import assert from "node:assert/strict";
import test from "node:test";
import {readFile} from "node:fs/promises";
import {allowed,catalog,inventory,reading,sample} from "../ui/cognition/world/catalog.js";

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
