import {$,el,button,rpc,sameVersion} from "../view.js";
import {browse} from "../dialogs.js";
import {owner,inventory,catalog,allowed,sample,reading,localHost,attachObservations,serviceGroups} from "./catalog.js";
import {globe,reduced} from "./globe.js";
import {itinerary} from "./walk.js";
import {conversation} from "./chat.js";
import {panels} from "./panels.js";
import {directoryScene} from "./directory.js";
import {connections,passage} from "./connections.js";
import {relations} from "./relations.js";
import {serviceDiscovery} from "./discovery.js";
import {serviceSections} from "./organization.js";
import {bytes} from "../../capacity.js";
import {onboarding} from "./onboarding.js";

const query=()=>new URLSearchParams(location.search);
const digital=()=>query().get("view")==="cognition";

// This module is bundled only for the owner website. Changing space does
// not reload the page or copy any grants into the URL.
export function workspace({openGraph,leaveGraph,fail,refresh,point}) {
  let data,at,expiry,task,graph=digital(),lastGraph,local=false,device,priorPin,lastSite,mode;
  const talk=conversation(afterReply=>checkGrant(afterReply));
  const {connect,checkGrant}=onboarding(()=>device,talk,refresh);
  const map=globe({choose,moved:talk.position,interrupt:()=>{walk.skip();talk.close()}});
  const walk=itinerary(map),motion=passage(point);
  const service=serviceDiscovery({refresh,fail,choose});
  const context=relations({choose,returnToRecord:toHost});
  const stack=connections({choose,ask:service.ask,inspect:node=>openGraph(node,{inspect:true}),
    expand:key=>{
      if(ui.selected()!==device)choose(device.id);
      ui.expand(key);
    }});
  const ui=panels({choose,enter:node=>change(true,node,{local:true}),locate:node=>change(false,node),check,service,
    filtered:()=>{focusQuestion();if(local)drawStack(ui.selected())}});
  function drawStack(node) {
    stack.show(device,node,data.focus,ui.filter(),ui.expanded(),context.path());
  }
  let previewed;
  function preview(node){
    if(previewed===node)return;
    previewed=node;
    const ids=new Set();
    if(node){
      ids.add(node.id);
      for(const p of data.paths.get(node.id)??[])for(const related of p.nodes){
        if(!node.programs||related.class.entity==="project")ids.add(related.id);
      }
      if(node.recordOnly)ids.add(node.anchor);
    }
    for(const b of document.querySelectorAll("#directory .asset,#sites .site-label,#resource-path .path-node"))
      b.classList.toggle("preview",!!node&&(ids.has(Number(b.dataset.id))||ids.has(b.dataset.id)));
  }
  for(const area of [$("directory"),$("sites"),$("resource-path"),$("overview"),$("stack")]){
    function peek(event){
      const ref=event.target.closest("[data-ref],[data-id]")?.dataset;
      const id=ref?.ref??ref?.id;
      const node=data?.entry(Number(id))??data?.entry(id);
      preview(node===ui.selected()?undefined:node);
    }
    area.addEventListener("pointerover",peek);
    area.addEventListener("focusin",peek);
    area.addEventListener("pointerleave",()=>preview());
    area.addEventListener("focusout",()=>preview());
  }
  function focusQuestion(){
    if(!device?.discovery?.node||!ui.selected()?.programs||graph&&!local)return;
    service.focusServices(serviceSections(serviceGroups(device,ui.filter()),ui.expanded()));
  }
  const patrol=$("patrol"),step=$("step"),report=$("report");
  const overview=$("overview"),identity=$("identity"),summary=$("summary");
  if (location.hash) history.replaceState(null,"",location.pathname+location.search);

  function layout() {
    ui.foldRail();
    const advanced=graph&&!local;
    document.body.dataset.space=advanced?"graph":graph?"host":"earth";
    $("real").setAttribute("aria-pressed",!graph);
    $("digital").setAttribute("aria-pressed",graph);
    $("earth").hidden=graph;
    summary.hidden=advanced;
    $("map").hidden=$("inspector").hidden=!advanced;
    $("connections").hidden=!local;
    $("modes").hidden=!graph;
    $("ask-pi").hidden=!!data?.discovery||!graph&&!!data?.home?.location;
    $("find-object").hidden=advanced;
    if(local&&overview.parentElement!==identity) {
      identity.replaceChildren(overview);
      summary.append(identity);
    }else if(!local&&overview.parentElement===identity) {
      summary.append(overview);
      $("inspector").prepend(identity);
    }
    document.title=(graph?"数字空间":"现实空间")+" · ClusterPilot";
    map.show(!graph);
    talk.position();
  }
  function host(node) {return localHost(data,node,device)}
  function serviceHost(node) {
    return host(node)??localHost(data,node,context.path()?.nodes.find(n=>n.programs));
  }
  function remember(node) {
    if(!node||!data)return;
    history.replaceState({object:node.anchor??node.id,record:node.recordOnly?node.id:null,device:device?.id,local,
      atlas:graph&&mode==="atlas",entity:graph&&mode==="space",links:context.path()?.links.map(l=>l.id),
      subject:at.subject,workspace:at.workspace,revision:at.revision,policy:at.policy},"");
  }
  function readInventory(summary,version){
    return rpc({inventory:{id:summary.device,at:version}}).then(detail=>{
      sameVersion(version,detail.at);
      if(detail.device!==summary.device||detail.request!==summary.request||detail.items?.length!==summary.current+summary.history)
        throw Error("未能核对这台设备的清单。");
      if(summary.readOnly){
        detail.bundles=[];
        for(const item of detail.items)item.editable=false;
      }
      return {...summary,...detail};
    });
  }
  // One read per visited device and workspace revision. Only the latest
  // selection may redraw the sheet when two requests finish out of order.
  async function loadInventory(machine) {
    const target=data,version=at,summary=machine.inventorySummary;
    if(!summary||machine.discovery||machine.loading)return;
    machine.loading=true;
    try {
      const detail=await readInventory(summary,version);
      if(data!==target)return;
      attachObservations(data,detail);
      const entry=data.records.get(machine.restore);
      machine.restore=null;
      if(device!==machine||graph&&!local)return;
      const selected=ui.selected();
      select(entry?.anchor===machine.id&&selected===machine?entry:selected,false,true);
    }catch(error){
      if(data===target&&(device===machine||["denied","stale"].includes(error.code)))fail(error);
    }finally{machine.loading=false}
  }
  function select(node,focus,loaded=false,route) {
    if (!node) return;
    device=host(node);
    service.activate(device);
    const {related,cross}=route??context.render(data,node,device,graph&&!local,ui.selected());
    if (graph&&!local)ui.graph(node,node.recordOnly?device:node,related);
    else ui.show(node,device,loaded,related);
    preview();
    if(device&&(!graph||local))loadInventory(device);
    service.view(node,device,graph&&!local);
    focusQuestion();
    if(local)drawStack(node);
    else if(!graph&&!loaded){
      map.select(device?.id,focus&&(node===device||device?.id!==lastSite),related,cross);
      lastSite=device?.id;
    }
    talk.select(node);
    remember(node);
    if(graph&&!local){
      const services=$("modes").querySelector('[data-mode="host"]');
      services.disabled=!serviceHost(node);
      services.title=services.disabled?"当前资源没有可定位的承载设备":"查看承载设备上的服务";
    }
    if(priorPin)motion.arrive(priorPin);
    priorPin=null;
  }
  function subject(state){
    const record=data.records.get(state.localItem);
    return record?.anchor===state.selected.id?record:data.objects.get(state.selected.id) || state.selected;
  }
  function beforeRender(state) {
    const nextMode=state.mode;
    const next=nextMode==="host";
    const node=subject(state);
    if(document.body.dataset.space!=="earth"&&mode!==nextMode&&ui.selected()?.id===node.id){
      priorPin=motion.begin([node.recordOnly?device:node,...(context.path()?.nodes??[])]);
    }
    mode=nextMode;
    if(document.body.dataset.space==="earth")motion.departEarth();
    if(next!==local||document.body.dataset.space==="earth") {
      local=next;
      layout();
    }
    if(!local)service.hide();
    state.route=context.render(data,node,host(node),!local,ui.selected());
    state.resourcePath=["atlas","space"].includes(mode)?state.route.path:null;
  }
  function change(next,node=ui.selected(),{push=true,local:preferLocal,atlas=false}={}) {
    if (!data) return;
    if(next===graph)return;
    if(node?.inventoryOnly&&next){
      const notice=$("space-status");
      notice.textContent=node.name+" 仅在设备目录中，暂时没有服务关系。";
      notice.hidden=false;
      setTimeout(()=>{if(notice.textContent.startsWith(node.name))notice.hidden=true},4000);
      return;
    }
    if(push)remember(ui.selected());
    const machine=host(node);
    const restore=!atlas&&lastGraph?.id===node?.id;
    const useHost=!atlas&&!!machine&&(preferLocal??(!restore||lastGraph.local));
    const sites=node?.class.entity==="project"?data.devices.filter(d=>d.location&&d.projects.some(p=>p.project===node)):[machine];
    priorPin=motion.begin([...sites.slice(0,6),...(context.path()?.nodes??[])]);
    walk.skip();
    if (graph) {
      lastGraph={id:ui.selected()?.id,local};
      leaveGraph();
    }
    graph=next;
    if (push) history.pushState(null,"",graph?"/?view=cognition":"/");
    if (graph) {
      $("digital").setAttribute("aria-pressed","true");
      $("real").setAttribute("aria-pressed","false");
      openGraph(node,{restore,host:useHost,atlas});
    }else {
      local=false;
      layout();
      select(node||data.home||data.projects[0],machine?.id!==lastSite);
    }
    if (innerWidth<=780)window.scrollTo({top:0,behavior:"instant"});
  }
  $("real").onclick=()=>change(false);
  $("digital").onclick=()=>change(true);
  $("earth-atlas").onclick=()=>change(true,ui.selected(),{atlas:true});
  window.addEventListener("popstate",()=>{
    if(!data)return;
    const ref=savedSelection(at);
    context.restore(data,ref);
    if(ref?.device!=null)device=data.objects.get(ref.device);
    change(digital(),data.records.get(ref?.record)||data.objects.get(ref?.object)||ui.selected(),
      {push:false,local:ref?.local,atlas:ref?.atlas});
  });
  function toHost() {
    if(!data||local)return;
    const selected=ui.selected();
    device=serviceHost(selected);
    if(!device)return;
    openGraph(selected,{host:true});
  }
  function choose(id,via) {
    const node=data?.entry(id);
    if (!node) return;
    if(via)device=via;
    if (graph && node.inventoryOnly) change(false,node);
    else if (graph)return openGraph(node,{host:local&&!!host(node),inspect:local&&!host(node),atlas:mode==="atlas"});
    else {
      if (task) walk.skip();
      select(node,true);
      if (innerWidth<=780&&summary.getBoundingClientRect().bottom<0)
        summary.scrollIntoView({block:"start",behavior:reduced.matches?"instant":"smooth"});
    }
  }
  $("find-object").onclick=()=>{
    ui.foldRail();
    if (at) browse(node=>{
      if (data.objects.has(node.id)) choose(node.id);
      else if(graph)openGraph(node,{inspect:true});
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
    if (task || !data || data.discovery || !stops.length) return;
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
    const live=sample.recovery||sample.discovery&&!sample.discovery.live?null:owner("inventory").then(inventory).catch(()=>null);
    if (!equipment) scene=(await rpc({project:{focus:{id:sample.focus,at:sample.at},
      depth:4,budget:sample.inventories?{scans:4096,output:512}:{scans:2048,output:256},folded:[]}})).scene;
    sameVersion(sample.at,scene.view.at);
    async function readPage(read){
      const {answer}=await rpc({read});
      sameVersion(sample.at,answer.at);
      return answer;
    }
    async function batch(directory){
      const {pages,separate}=await rpc({directory});
      if(separate)return Promise.all(directory.map(readPage));
      if(pages?.length!==directory.length)throw Error("设备目录返回不完整");
      for(const page of pages)sameVersion(sample.at,page.at);
      return pages;
    }
    // The opening device is already known. Fetch that one list alongside
    // the directory, without collecting again or preloading other machines.
    if(sample.recovery)for(const report of sample.inventories){report.readOnly=true;report.asking=[]}
    const saved=!data&&savedSelection(sample.at);
    const restore=ui.selected()?.recordOnly?ui.selected().anchor:saved?.record!=null?saved.device:null;
    const opening=sample.inventories?.find(s=>restore!=null?s.device===restore:
      !data&&!graph&&(saved?saved.object===saved.device&&s.device===saved.device:s.node===(query().get("device")??"A")));
    const [directory,devices,initial]=await Promise.all([
      directoryScene(scene,readPage,{batch:sample.inventories?batch:null,depth:4,selected,detail}),
      live,opening&&!opening.items?readInventory(opening,sample.at):null
    ]);
    scene=directory;
    const {details}=scene;
    const next=catalog(scene,details,devices);
    next.at=sample.at;
    next.recovery=sample.recovery;
    if(!sample.recovery)next.profiles=sample.profiles;
    next.focus=sample.focus;
    if(sample.inventories){
      next.inventories=sample.inventories;
      for(const report of sample.inventories){
        const machine=next.objects.get(report.device);
        if(!machine||machine.key!==report.node)throw Error("清单与设备登记不一致");
        if(initial&&report===opening)attachObservations(next,initial);
        else if(report.items)attachObservations(next,report);
        else machine.inventorySummary=report;
      }
    }else if(sample.discovery?.live||document.body.hasAttribute("data-service-lab"))attachObservations(next,sample.discovery);
    next.until=Math.min(scene.view.until,...[...details.values()].map(a=>a.until));
    if(saved?.record&&!next.records.has(saved.record)&&next.objects.has(saved.device))next.objects.get(saved.device).restore=saved.record;
    const requested=!data&&(next.records.get(saved?.record)||next.objects.get(saved?.object)||next.devices.find(d=>d.key===query().get("device"))||
      next.devices.find(d=>d.discovery&&!d.discovery.live));
    // Confirmation can turn a catalog entry into a graph object in place.
    // Follow it only when the new inventory and deployment agree.
    const prior=ui.selected();
    const promoted=prior?.recordOnly?next.objects.get(prior.id):null;
    const registered=promoted&&promoted.observation?.object===prior.id&&next.hosts.get(prior.id)?.some(d=>d.id===prior.anchor);
    return {requested,promoted:registered?promoted:null,commit(){
      end();
      if(prior?.recordOnly&&!registered&&next.objects.has(prior.anchor))next.objects.get(prior.anchor).restore=prior.id;
      at=sample.at;
      data=next;
      context.restore(data,savedSelection(at));
      expiry=next.until;
      device=data.objects.get(saved?.device??device?.id);
      service.bind(data,at);
      ui.directory(data);
      connect(data,sample);
      map.bind(data);
      $("digital").disabled=$("real").disabled=$("find-object").disabled=false;
      $("ask-pi").hidden=!!data.discovery||!graph&&!!data.home?.location;
      $("dashboard-link").hidden=$("trip").hidden=$("speech").inert=$("person").inert=!!data.discovery;
      controls();
      if (!graph) select(requested||data.entry(prior?.id)||data.objects.get(prior?.anchor)||data.home||data.projects[0]||data.devices[0],!!requested);
    }};
  }
  function clear(message="请重新同步项目与设备目录。") {
    end();talk.clear();
    preview();
    expiry=at=data=lastGraph=device=priorPin=lastSite=null;
    motion.cancel();stack.clear();service.clear();context.clear();
    local=false;layout();
    map.bind(null);
    ui.directory(null);
    connect(null);
    $("map-status").textContent=message;
    $("map-status").hidden=false;
    $("digital").disabled=$("real").disabled=$("find-object").disabled=true;
    step.textContent="";
    patrol.disabled=true;
  }
  function onGraph(state) {
    if (graph && data) {
      select(subject(state),false,false,state.route);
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
  function savedSelection(version) {
    const ref=history.state;
    if(ref&&["subject","workspace","revision","policy"].every(key=>ref[key]===version[key]))return ref;
  }
  return {prepare,clear,beforeRender,onGraph,toHost,savedSelection,anchor:node=>data.objects.get(node.anchor),until:()=>expiry??Infinity,graph:()=>graph,
    contains:(node,version)=>data?.entry(node.id)===node&&["subject","workspace","revision","policy"].every(k=>at[k]===version[k])};
}
