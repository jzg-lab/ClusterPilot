import {currentCapacity, reasons} from "../../capacity.js";
import {organizedGroups} from "./organization.js";
import {isDesktop} from "../../topology.js";

// Only read the management service via the existing, logged-in owner session.
export async function owner(action, data = {}, signal) {
  const response = await fetch("/api/" + action, {
    method: "POST", headers: {"Content-Type":"application/json"}, redirect: "error",
    body: JSON.stringify(data), signal: signal ?? AbortSignal.timeout(16000)
  });
  if (response.status === 401) {
    location.replace("/");
    throw Error("登录已到期");
  }
  const reply = await response.json();
  if (!response.ok) throw Error(reply.error || "管理机未返回结果");
  return reply;
}

export function inventory(reply) {
  if (reply.source !== "A" || reply.agent !== "management" || !Array.isArray(reply.nodes))
    throw Error("设备目录的来源不符");
  const rows = new Map();
  for (const node of reply.nodes) {
    if (!/^[A-Za-z0-9_-]{1,64}$/.test(node.id) || typeof node.id !== "string" ||
        rows.has(node.id) || node.source != null && node.source !== "A")
      throw Error("设备目录的编号或来源不符");
    rows.set(node.id, node);
  }
  return {rows, names:reply.names ?? {}, observed:reply.observed_at, at:reply.at};
}

function field(answer, id, name) {
  const entry = answer?.fields?.[name], fact = entry?.value?.fact;
  if (!entry?.conflict && fact?.object === id && fact.type === "attribute") return fact.value;
}

// Device identity comes from the reviewed release, never a name, nickname,
// position in a list, or a URL supplied by the browser.
export function catalog(scene, details, live) {
  const objects = new Map(scene.view.nodes.map(node => [node.id, node]));
  const devices = [], projects = [], counts = new Map();
  for (const node of objects.values()) {
    if (node.class.entity === "project") projects.push(node);
    if (node.class.entity !== "device") continue;
    const get = name => field(details.get(node.id), node.id, name);
    const key = get("设备编号"), role = get("设备职责");
    const lon = get("示意经度"), lat = get("示意纬度"), place = get("地区"), area = get("定位范围");
    const located = typeof place === "string" && place && Number.isFinite(lon) && Math.abs(lon) <= 180 &&
      Number.isFinite(lat) && Math.abs(lat) <= 90;
    const device = {...node, key, role, computer:node.layers.includes("computers"),
      location:located ? {lon,lat,place,area} : null, programs:[], projects:[]};
    counts.set(key, (counts.get(key) ?? 0) + 1);
    devices.push(device);
    objects.set(node.id, device);
  }
  const matched = new Set();
  for (const device of devices) {
    if (counts.get(device.key) !== 1 || typeof device.key !== "string") {
      device.key = null;
      continue;
    }
    matched.add(device.key);
    device.home = device.key === "A";
    device.relay = device.role === "备用中继";
    device.row = live?.rows.get(device.key);
  }
  for (const [key,row] of live?.rows ?? []) {
    if (matched.has(key)) continue;
    const extra = {id:"inventory:"+key, name:Object.hasOwn(live.names,key) && typeof live.names[key]==="string" ? live.names[key] : key,
      class:{entity:"device"}, computer:isDesktop(row.kind), row, key, inventoryOnly:true, programs:[], projects:[]};
    devices.push(extra);
    objects.set(extra.id, extra);
  }
  devices.sort((a,b)=>Number(b.home===true)-Number(a.home===true) ||
    Number(a.computer)-Number(b.computer) || String(a.key).localeCompare(String(b.key),"en",{numeric:true}));

  const documents=new Map(scene.view.facts.filter(({fact:f})=>
    f.type==="link"&&objects.has(f.source)&&objects.has(f.target)).map(doc=>[doc.fact,doc]));
  const links=[...documents.keys()];
  const hosts = new Map(),placements=new Map();
  for (const link of links) {
    const {source,kind,target}=link;
    const device = objects.get(target), app = objects.get(source);
    if (kind !== "hosted_on" || !device.programs || app.class.entity === "device") continue;
    if (!hosts.has(source)) {hosts.set(source,[]);placements.set(source,[])}
    placements.get(source).push(link);
    if (!hosts.get(source).includes(device)) {
      hosts.get(source).push(device);
      device.programs.push(app);
    }
  }
  // Keep the intermediate program to explain why a project appears on a host.
  const uses = new Map(projects.map(project=>[project.id,new Map()]));
  for (const {source,target} of links) {
    const indexed=uses.get(source);
    if (!indexed) continue;
    const item=objects.get(target);
    for (const device of item.programs?[item]:hosts.get(target)??[]) {
      if (!indexed.has(device)) indexed.set(device,new Set());
      indexed.get(device).add(item);
    }
  }
  for (const project of projects) {
    for (const [device,via] of uses.get(project.id)) device.projects.push({project,via:[...via]});
  }
  const records=new Map(),paths=indexPaths(objects,links,placements);
  return {objects,records,entry:id=>objects.get(id)??records.get(id),devices,projects,links,documents,paths,hosts,live,
    home:devices.find(d=>d.home),truncated:scene.view.truncated,partial:scene.view.partial};
}

// A sync creates new device records. Share only the current record's
// overview between the tooltip, service list, prompt and digital space.
const overviews=new WeakMap();
export function serviceGroups(device,filter="current") {
  if(device.discovery?.node){
    if(filter!=="overview")return organizedGroups(device,filter);
    if(!overviews.has(device))overviews.set(device,organizedGroups(device));
    return overviews.get(device);
  }
  const groups=new Map();
  for(const node of device.programs) {
    const observation=node.observation;
    if(filter==="history"?(!observation||observation.current):observation&&!observation.current)continue;
    if(filter==="containers"&&!["compose","docker"].includes(observation?.source))continue;
    if(filter==="failed"&&observation?.state!=="failed")continue;
    if(filter==="unknown"&&(!observation?.current||observation.projects.length))continue;
    if(filter==="running"&&!observation?.running)continue;
    if(filter==="stopped"&&(!observation||observation.running))continue;
    const scope=observation?.scope,source=observation?.source;
    const group=source==="compose"?scope:source==="docker"?"Docker 容器":source==="systemd"?"系统服务":
      node.layers.includes("resources")?"其他资源":"已登记程序";
    // The isolated exercise still groups by deployment identity.
    const key=JSON.stringify([source,group,source==="compose"?observation?.identity:null]);
    if(!groups.has(key))groups.set(key,{key,group,source,items:[]});
    groups.get(key).items.push(node);
  }
  const order=g=>g.source==="compose"?0:g.source==="docker"?1:g.source==="systemd"?2:g.group==="其他资源"?4:3;
  const sorted=[...groups.values()].sort((a,b)=>order(a)-order(b));
  for(const g of sorted)if(g.source==="systemd")g.items.sort((a,b)=>
    Number(!!b.observation.running)-Number(!!a.observation.running)||a.name.localeCompare(b.name,"en"));
  return sorted;
}

export function localHost(data,node,previous) {
  if(node?.programs)return node;
  if(node?.recordOnly)return data.objects.get(node.anchor);
  const hosts=data.hosts.get(node?.id);
  if(hosts)return hosts.find(d=>d.id===previous?.id)??(hosts.length===1?hosts[0]:null);
  const related=data.devices.filter(d=>d.projects.some(({project})=>project.id===node?.id));
  return related.find(d=>d.id===previous?.id)??(related.length===1?related[0]:null);
}

// Keep the original predicates and direction. Sharing a project or a host
// never creates a connection between two services.
function indexPaths(objects,links,placements) {
  const paths=new Map(),covered=new Set();
  function add(ids,steps) {
    const path={nodes:ids.map(id=>objects.get(id)),links:steps};
    for(const id of new Set(ids)){
      if(!paths.has(id))paths.set(id,[]);
      paths.get(id).push(path);
    }
  }
  for(const link of links){
    const {source,target,kind}=link;
    if(kind==="hosted_on")continue;
    const from=placements.get(source),to=placements.get(target);
    if(objects.get(source).class.entity==="project"&&to){
      for(const seat of to){
        add([source,target,seat.target],[link,seat]);
        covered.add(seat);
      }
    }else if(from?.length===1&&to?.length===1&&from[0].target!==to[0].target){
      add([from[0].target,source,target,to[0].target],[from[0],link,to[0]]);
    }else add([source,target],[link]);
  }
  for(const seats of placements.values())for(const seat of seats){
    if(!covered.has(seat))add([seat.source,seat.target],[seat]);
  }
  return paths;
}

export function attachObservations(data,sample) {
  if(!sample)return;
  const device=data.objects.get(sample.device);
  if(!device?.programs||device.inventoryOnly)return;
  if(sample.node&&sample.node!==device.key)throw Error("清单与设备登记不一致");
  const seen=new Set();
  for(const item of sample.items){
    if(seen.has(item.id)||item.object!=null&&item.object!==item.id||
        item.object===null&&(data.entry(item.id)||item.projects.length))throw Error("清单编号与资源登记冲突");
    seen.add(item.id);
  }
  if(!sample.live)data.discovery=sample;
  else if(!sample.node)data.serviceInventory=sample;
  device.discovery=sample;
  overviews.delete(device);
  const registered=new Map(device.programs.map(node=>[node.id,node]));
  for(const item of sample.items){
    let node=registered.get(item.id);
    if(item.object===null){
      // A local card is addressable inside this device only. Never append a
      // graph link or send a catalog ID to the kernel as a graph reference.
      const name=sample.fixture&&item.role==="redis.service"?"Redis":
        item.source==="systemd"?item.role.replace(/\.service$/,""):item.role;
      node={id:item.id,name,class:{entity:"service"},layers:[],recordOnly:true,anchor:device.id};
      device.programs.push(node);
      data.records.set(item.id,node);
    }
    if(node)node.observation=sample.live&&item.current?{...item,status_at:sample.status_at}:item;
  }
}

export function allowed(device) {
  return !!device?.row && device.key!=="A" && !device.relay && device.row.id===device.key &&
    Array.isArray(device.row.resource_agents) && device.row.resource_agents.includes("management");
}

export function reading(device, now = Date.now()) {
  if (!allowed(device)) return null;
  const data = currentCapacity(device.row,"A","management",now);
  if (!data || !Number.isInteger(data.cpu_threads) || data.cpu_threads < 1 || !device.row.capacity.request_id) return null;
  for (const kind of ["memory","disk"]) {
    const available=data[kind+"_available_bytes"], total=data[kind+"_total_bytes"];
    if (!Number.isFinite(available) || !Number.isFinite(total) || available<0 || total<=0 || available>total) return null;
  }
  return data;
}

export async function sample(device, signal) {
  if (signal.aborted) return "本次采样已取消";
  if (!allowed(device)) return "未获资源读取授权";
  const row=device.row;
  try {
    const result=await owner("resources",{node:device.key},signal);
    if (signal.aborted || row!==device.row || !allowed(device)) return "本次结果已失效";
    if (result.node!==device.key || !result.request_id || result.agent!=null && result.agent!=="management" ||
        result.source!=null && result.source!=="A" || result.action!=null && result.action!=="resources")
      throw Error("无法核实采样回执");
    row.capacity={...result,source:"A",agent:"management",action:"resources",
      result:result.error || result.result || "ok",at:new Date().toISOString()};
    if (row.capacity.result!=="ok") return reasons[row.capacity.result] || "采样失败";
    if (!reading(device)) return "样本已过期或不完整";
    return "";
  } catch (error) {
    return error.name==="TimeoutError" ? "采样超时" : "未取得有效采样";
  }
}
