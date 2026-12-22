import {$,el,button,rpc,sameVersion} from "../view.js";
import {browse} from "../dialogs.js";
import {owner,inventory,catalog,allowed,sample,reading} from "./catalog.js";
import {globe,reduced} from "./globe.js";
import {itinerary} from "./walk.js";
import {conversation} from "./chat.js";
import {panels} from "./panels.js";
import {bytes} from "../../capacity.js";

const query=()=>new URLSearchParams(location.search);
const digital=()=>query().get("view")==="cognition";

async function deviceDetails(scene,at,selected,detail) {
  const result=new Map();
  const todo=scene.view.nodes.filter(node=>node.class.entity==="device");
  async function collect() {
    while (todo.length) {
      const {id}=todo.shift();
      const answer=selected.id===id && detail ? detail :
        (await rpc({read:{op:"details",object:{id,at},wiki:false}})).answer;
      sameVersion(at,answer.at);
      result.set(id,answer);
    }
  }
  await Promise.all(Array.from({length:Math.min(todo.length,4)},collect));
  return result;
}

// This module is bundled only for the owner website. Changing space does
// not reload the page or copy any grants into the URL.
export function workspace({openGraph,leaveGraph,fail}) {
  let data,at,expiry,task,graph=digital(),lastGraph;
  const talk=conversation();
  const map=globe({choose,moved:talk.position,interrupt:()=>{walk.skip();talk.close()}});
  const walk=itinerary(map);
  const ui=panels({choose,enter:node=>change(true,node),locate:node=>change(false,node),check});
  const patrol=$("patrol"),step=$("step"),report=$("report");
  if (location.hash) history.replaceState(null,"",location.pathname+location.search);

  function layout() {
    ui.foldRail();
    document.body.dataset.space=graph?"graph":"earth";
    $("real").setAttribute("aria-pressed",!graph);
    $("digital").setAttribute("aria-pressed",graph);
    $("earth").hidden=$("summary").hidden=graph;
    $("map").hidden=$("inspector").hidden=$("modes").hidden=!graph;
    $("ask-pi").hidden=!graph && !!data?.home?.location;
    $("find-object").hidden=graph;
    document.title=(graph?"数字空间":"现实空间")+" · ClusterPilot";
    map.show(!graph);
  }
  function host(node) {
    if (node?.programs) return node;
    const hosts=data.hosts.get(node?.id);
    return hosts?.length===1?hosts[0]:null;
  }
  function select(node, focus) {
    if (!node) return;
    if (graph) ui.graph(node);
    else {
      ui.show(node);
      map.select(host(node)?.id,focus);
    }
    talk.select(node);
  }
  function change(next,node=ui.selected(),push=true) {
    if (!data) return;
    if (node?.inventoryOnly && next) node=data.objects.get(data.focus);
    if (next===graph) return;
    talk.close();
    walk.skip();
    if (graph) {lastGraph=ui.selected();leaveGraph()}
    graph=next;
    if (push) history.pushState(null,"",graph?"/?view=cognition":"/");
    layout();
    if (graph) openGraph(node,node?.id===lastGraph?.id);
    else select(node||data.home||data.projects[0],true);
    if (innerWidth<=780) window.scrollTo({top:0,behavior:"instant"});
  }
  $("real").onclick=()=>change(false);
  $("digital").onclick=()=>change(true);
  window.addEventListener("popstate",()=>change(digital(),ui.selected(),false));
  function choose(id) {
    const node=data?.objects.get(id);
    if (!node) return;
    talk.close();
    if (graph && node.inventoryOnly) change(false,node);
    else if (graph) openGraph(node,false);
    else {
      if (task) walk.skip();
      select(node,true);
      if (innerWidth<=780 && $("summary").getBoundingClientRect().bottom<0)
        $("summary").scrollIntoView({block:"start",behavior:reduced.matches?"instant":"smooth"});
    }
  }
  $("find-object").onclick=()=>{
    ui.foldRail();
    if (at) browse(node=>{
      if (data.objects.has(node.id)) choose(node.id);
      else change(true,node);
    },{at});
  };
  function controls() {
    const targets=data?.devices.filter(d=>d.location && !d.home && !d.relay)??[];
    patrol.disabled=!targets.length || !!task;
    patrol.title=targets.length?"核对 "+targets.map(n=>n.name).join("、")+" 的项目登记，仅读取已授权的资源容量。":"暂无可巡查的机房";
    if (!task) step.textContent=targets.length?"只读 · "+targets.map(n=>n.location.place).join("、"):"暂无可巡查的机房";
    return targets;
  }
  patrol.onclick=()=>check(controls(),true);
  function result(rows) {
    const list=el("div","report-rows");
    const count=rows.filter(({value})=>value).length;
    for (const {d,text,value} of rows) {
      const b=button(el("span","",d.name,el("small","",value?"可用内存 "+bytes(value.memory_available_bytes):text)),
        value?"Check":"BookOpen",()=>choose(d.id));
      list.append(b);
    }
    const dismiss=button("","X",()=>report.hidden=true);
    dismiss.setAttribute("aria-label","关闭巡查结果");
    report.replaceChildren(el("div","report-title","巡查记录",dismiss),
      el("p","fine","从 A 发起 · "+count+" 台取得容量 · "+new Date().toLocaleTimeString("zh-CN",{hour12:false})),list);
    report.hidden=false;
    $("summary").scrollTop=0;
  }
  async function check(stops,tour) {
    if (task || !data || !stops.length) return;
    const run=task=new AbortController(), rows=[];
    const dancing=!graph && stops.every(n=>n.location) && !!data.home?.location;
    const cancelled=()=>run.signal.aborted || task!==run;
    talk.close();
    $("trip").classList.add("active");
    patrol.hidden=true;
    if (tour) report.hidden=true;
    ui.update(true);
    step.textContent="正在核对设备…";
    try {
      // Re-read the owner directory before a device call. Never carry a
      // cached grant over an unavailable directory or a revoked target.
      const fresh=await owner("inventory",{},AbortSignal.any([run.signal,AbortSignal.timeout(16000)]))
        .then(inventory).catch(()=>null);
      if (cancelled()) return;
      data.live=fresh;
      for (const device of data.devices) {
        const last=device.row?.capacity;
        device.row=fresh?.rows.get(device.key);
        if (allowed(device) && last && Date.parse(last.at)>(Date.parse(device.row.capacity?.at)||0))
          device.row.capacity=last;
        device.failure="";
      }
      if (!fresh) $("directory-note").textContent="设备目录暂不可用，已暂停采样。请重新同步。";
      ui.update(true);
      if (dancing) await walk.begin(stops);
      for (const [index,d] of stops.entries()) {
        if (cancelled()) return;
        step.textContent="巡查 "+(index+1)+" / "+stops.length+" · "+d.name;
        $("trip").style.setProperty("--progress",100*index/stops.length+"%");
        if (dancing) await walk.visit(d.id);
        if (cancelled()) return;
        const start=performance.now();
        d.pending=true;
        ui.update(true);
        if (tour) {
          const {answer}=await rpc({read:{op:"details",object:{at,id:d.id},wiki:false}});
          if (cancelled()) return;
          sameVersion(at,answer.at);
        }
        if (allowed(d)) {
          step.textContent=d.name+" · 读取容量";
          d.failure=await sample(d,AbortSignal.any([run.signal,AbortSignal.timeout(16000)]));
        }
        if (cancelled()) return;
        d.pending=false;
        const value=d.failure?null:reading(d);
        const text=d.failure || (!fresh?"目录暂不可用":d.row?"仅核对登记 · 未授权采样":"仅核对登记 · 未接入目录");
        rows.push({d,text,value});
        ui.update(true);
        $("trip").style.setProperty("--progress",100*(index+1)/stops.length+"%");
        if (dancing) await walk.pause(start);
      }
      if (cancelled()) return;
      if (dancing) {
        step.textContent="正在汇总巡查结果";
        await walk.back();
      }
      if (!cancelled() && tour) result(rows);
    } catch (error) {
      if (!cancelled()) fail(error);
    } finally {
      if (!cancelled()) {
        for (const d of stops) d.pending=false;
        end();
        if (tour && !report.hidden) step.textContent="已核对 "+rows.length+" 台 · "+rows.filter(r=>r.value).length+" 份容量";
      }
    }
  }
  function end() {
    task?.abort();
    task=null;
    walk.skip();
    $("trip").classList.remove("active");
    $("trip").style.removeProperty("--progress");
    patrol.hidden=false;
    ui.update(false);
    controls();
  }
  // Prepare in isolation. Only the caller with the newest graph revision
  // may commit the result, including device samples and their permissions.
  async function prepare(sample,scene,selected,detail,equipment,refresh) {
    if (data && !refresh) {sameVersion(sample.at,at);return}
    const live=owner("inventory").then(inventory).catch(()=>null);
    if (!equipment) scene=(await rpc({project:{focus:{id:sample.focus,at:sample.at},
      depth:4,budget:{scans:2048,output:256},folded:[]}})).scene;
    sameVersion(sample.at,scene.view.at);
    const details=await deviceDetails(scene,sample.at,selected,detail);
    const next=catalog(scene,details,await live);
    next.focus=sample.focus;
    next.until=Math.min(scene.view.until,...[...details.values()].map(a=>a.until));
    const requested=!data && next.devices.find(d=>d.key===query().get("device"));
    return {requested,commit(){
      end();
      const prior=ui.selected();
      at=sample.at;
      data=next;
      expiry=next.until;
      ui.directory(data);
      map.bind(data);
      $("digital").disabled=$("real").disabled=$("find-object").disabled=false;
      $("ask-pi").hidden=!graph && !!data.home?.location;
      $("map-status").textContent="正在加载地球…";
      controls();
      if (!graph) select(requested||data.objects.get(prior?.id)||data.home||data.projects[0]||data.devices[0],true);
    }};
  }
  function clear(message="请重新同步项目与设备目录。") {
    end();talk.clear();
    expiry=at=data=lastGraph=null;
    map.bind(null);
    ui.directory(null);
    $("map-status").textContent=message;
    $("map-status").hidden=false;
    $("digital").disabled=$("real").disabled=$("find-object").disabled=true;
    step.textContent="";
    patrol.disabled=true;
  }
  function onGraph(state) {
    if (graph && data) {
      const node=data.objects.get(state.selected.id) || state.selected;
      select(node,false);
    }
  }
  $("digital").disabled=$("real").disabled=$("find-object").disabled=true;
  layout();
  document.addEventListener("keydown",e=>{
    if (e.key==="Escape" && task) walk.skip();
  });
  const checkAge=()=>ui.update(!!task);
  setInterval(checkAge,1000);
  document.addEventListener("visibilitychange",checkAge);
  window.addEventListener("pagehide",()=>{clear();map.show(false)});
  window.addEventListener("pageshow",e=>{if(e.persisted)layout()});
  return {prepare,clear,onGraph,until:()=>expiry??Infinity,graph:()=>graph};
}
