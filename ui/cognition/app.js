import {$,el,button,actions,notify,problem,show,close,rpc,sameVersion,evidence,describe,verbs} from "./view.js";
import {browse,organize,transfer} from "./dialogs.js";
import {inspector} from "./inspector.js";
import {stage} from "./canvas.js";
import {discover,discoveryPanel,patternEvidence} from "./patterns.js";
import {ask,initial,route,projection,queryScene,trace,examples} from "./projection.js";
import {taskBoard} from "./pilot.js";
import {workspace} from "./world/index.js";

const budget={scans:2048,output:256};
const trail=[];
let state,serial=0,saving=false,lastEntity,lightId,markId,expiry;
const callbacks={
  taskFor:copy=>showTasks(copy),
  pick,visit,submit,local,overview,inspectPoint:n=>pick(n,true),
  discover:scope=>load({mode:"patterns",id:state.selected.id,scope},{push:true}),
  batch:batches=>load({mode:"patterns",id:state.selected.id,scope:"catalog",batches}),
  selectPattern:index=>{state.discovery.index=index;state.discovery.page=0;render()},
  patternProof:id=>patternEvidence(state,id,callbacks,fail),
  compare:omit=>load({...snapshot(),omit}),
  pagePattern:delta=>{state.discovery.page+=delta;render()},
  page:after=>load({mode:"atlas",after},{push:true}),byId:id=>pick(state.nodes.get(id)),proof,light,mark,hover,
  render:()=>render(),run,exit,refresh,ask:()=>ask(state,run),route:()=>route(state,state.selected.id,run),
  impact:()=>run({kind:"impact",root:state.selected.id}),
  transfer:()=>transfer(state,submit).catch(problem),
  fold:id=>{
    const collapsed=new Set(state.folded);
    if(collapsed.has(id))collapsed.delete(id);else collapsed.add(id);
    load({...snapshot(),folded:[...collapsed]});
  },
  layout:layout=>{
    state.query.layout=layout;state.tab="results";render();
  },
  trace:(id,index)=>{
    const scroll=$("inspector").scrollTop;
    trace(state,id,index);render();$("inspector").scrollTop=scroll;
  },
  more:()=>load(snapshot(),{prior:state.scene}),
  findConcept:()=>browse(visit,{caption:"查找概念",at:state.at,plane:"concepts"})
};
const sceneView=stage(callbacks);
let savedCamera;
const world=__WORLD__?workspace({
  fail,refresh,point:sceneView.anchor,
  leaveGraph(){
    serial++;
    $("map").removeAttribute("aria-busy");
    savedCamera=sceneView.capture();
    if(document.body.classList.contains("wide"))sceneView.widen();
    sceneView.dispose();
  },
  openGraph(node,{restore,host,inspect,atlas}={}){
    if(!state||!node||saving)return;
    if(!state.sample.demo&&validUntil()*1000<=Date.now()){scheduleExpiry();return}
    const localItem=node.recordOnly?node.id:null;
    const selected=node.recordOnly?world.anchor(node):node;
    if(restore&&selected.id===state.selected.id&&localItem===(state.localItem??null)&&!!host===(state.mode==="host")){
      render(savedCamera);savedCamera=null;return;
    }
    if(atlas&&state.atlas&&!savedCamera&&state.atlas.nodes.some(n=>n.id===selected.id)){
      return load({...snapshot(),id:selected.id,localItem,tab:"links"});
    }
    if(!host&&!inspect&&!atlas&&!savedCamera&&!state.localItem&&state.plan?.members.has(node.id)){pick(state.nodes.get(node.id));return}
    const equipment=!inspect&&state.equipment&&node.class.entity==="device"&&state.nodes.has(node.id);
    const mode=atlas?"atlas":host?"host":node.class==="concept"?"concept":"space";
    savedCamera=null;
    // The service stack and the globe display the same authorized inventory.
    // Full relations, refreshes and writes still go through the kernel.
    if(host&&world.contains(node,state.at)&&(node.recordOnly||state.sample.inventories&&!$("map").hasAttribute("aria-busy"))){
      serial++;
      const {at,sample,scene,nodes,depth,folded}=state;
      lastEntity=node.anchor??node.id;
      state={at,sample,scene,nodes,selected,localItem,mode,tab:"links",depth,folded};
      $("map").removeAttribute("aria-busy");
      render();
      return;
    }
    return load({id:selected.id,localItem,mode,equipment:mode==="space"&&equipment,settings:{reset:true}},{push:true});
  }
}):null;
const board=taskBoard((mode,id)=>{
  board.hide();
  const req={mode,id};
  if(mode==="projection")req.spec={kind:"dependencies",root:id};
  load(req,{rebase:true});
});
function showTasks(copy){
  clear();
  ready(true);
  for(const b of $("modes").children)b.setAttribute("aria-pressed",String(b.dataset.mode==="tasks"));
  board.open(undefined,undefined,copy);
}

function mark(id){
  if(markId===id)return;
  markId=id;
  for(const item of document.querySelectorAll(".tag[data-object],.relation[data-object]")){
    item.classList.toggle("marked",id!=null&&item.dataset.object===String(id));
  }
}
function light(id){
  if(lightId===id)return;
  lightId=id;sceneView.light(id);
  for(const item of document.querySelectorAll("[data-edge]")){
    item.classList.toggle("hot",id!=null&&item.dataset.edge===String(id));
  }
}
function hover(item,id){
  item.onpointerenter=item.onfocusin=()=>light(id);
  item.onpointerleave=item.onfocusout=()=>light(null);
}
function proof(doc){
  if(doc.fact.count){
    const f=doc.fact;
    const groups=[f.source,f.target].filter(id=>state.scene.folded.includes(id));
    show("折叠后的连接",el("p","",describe(state.nodes,f)+" · "+f.count+" 条汇总"),
      el("p","","展开后可逐条查看原始关系和依据。汇总只用于本次画面。"),
      actions(...groups.map(id=>button("展开"+state.nodes.get(id).name,"Boxes",()=>{close();callbacks.fold(id)}))));
  }else evidence(state,doc,pick);
}
function snapshot(){
  if(!state)return {};
  const {selected,mode,depth,folded,query:q,tab}=state;
  const d=state.discovery;
  return {id:selected.id,mode,localItem:state.localItem,equipment:state.equipment,scope:d?.scope,batches:d?.batches,pattern:d?.index,page:d?.page,omit:d?.report.omitted,after:state.atlas?.start,depth,folded,spec:q?.spec,layout:q?.layout,grouping:q?.grouping,goal:q?.goal?.node.id,
    index:q?.index,tab,settings:sceneView.capture()};
}
function render(settings){
  if(world&&!world.graph()){scheduleExpiry();return}
  world?.beforeRender(state);
  if(world&&state.mode==="host"){
    sceneView.dispose();
    for(const b of $("modes").children)b.setAttribute("aria-pressed",b.dataset.mode==="host");
    world.onGraph(state);
    scheduleExpiry();
    return;
  }
  $("back").disabled=!trail.length;
  $("depth").value=state.depth;
  light(null);mark(null);
  sceneView.render(state,settings);
  $("tabs").hidden=!!state.discovery;
  if(state.discovery)discoveryPanel(state,callbacks);
  else inspector(state,state.tab,callbacks);
  world?.onGraph(state);
  scheduleExpiry();
}

// Demo time is deliberately fixed by the host. A workspace read is only
// valid while all its source rows and its subject's policy are still live.
function validUntil(){
  return Math.min(world?.until()??Infinity,state.sample.until??Infinity,...[state.scene.view,state.details,state.owner,state.atlas,state.discovery?.report,state.discovery?.before].filter(Boolean).map(a=>a.until));
}
function scheduleExpiry(){
  clearTimeout(expiry);
  if(state.sample.demo)return;
  const until=validUntil();
  const wait=until*1000-Date.now();
  if(wait<=0){
    clear();
    $("identity").replaceChildren(el("h1","","资料已过期"),el("p","","请同步内核，重新核对当前登记。"));
  }else if(Number.isSafeInteger(until)){
    expiry=setTimeout(scheduleExpiry,Math.min(wait,2147483647));
  }
}
async function properties(at,selected){
  const object={at,id:selected.id};
  const [{answer:details},responsible]=await Promise.all([
    rpc({read:{op:"details",object,wiki:true}}),
    selected.class.entity==="device"?rpc({read:{op:"owner",object}}):null
  ]);
  const owner=responsible?.answer;
  for(const a of [details,owner].filter(Boolean))sameVersion(a.at,at);
  return {details,owner};
}
function ready(yes){
  for(const id of ["organize","browse","depth","examples","discover"])$(id).disabled=!yes;
  for(const tab of [...$("tabs").children,...$("modes").children])tab.disabled=!yes;
}
function clear(){
  savedCamera=null;
  world?.clear();
  clearTimeout(expiry);
  close();serial++;trail.length=0;lastEntity=null;state=null;sceneView.dispose();ready(false);
  if(document.body.classList.contains("wide"))sceneView.widen();
  for(const id of ["body","identity","content","rev","range","hint","legend","notice","problem"])$(id).replaceChildren();
  $("question").hidden=$("layers").hidden=$("layouts").hidden=$("examples").hidden=true;
  $("notice").hidden=true;$("back").disabled=true;
  $("map").removeAttribute("aria-busy");
}
function fail(err){
  if(["denied","stale","offline"].includes(err.code)){
    clear();
    $("identity").replaceChildren(el("h1","","需要重新同步"),el("p","","请同步内核，重新核对当前身份和版本。"));
  }else if(!state){
    world?.clear("连接失败，请点击右上角重新同步。");
    $("identity").replaceChildren(el("h1","","连接失败"),el("p","","点击右上角同步内核重试。"));
  }
  problem(err);
}

async function load(req={},opts={}){
  if(saving)return;
  const previous=snapshot();
  const turn=++serial;
  $("map").setAttribute("aria-busy","true");
  try{
    const sample=await rpc("workspace");
    if(turn!==serial)return;
    const {at}=sample;
    $("tasks-button").hidden=!sample.pilot;
    if(sample.pilot||sample.published){
      verbs.set("hosted_on",["位于","承载"]);
      verbs.set("builds",sample.relay_builds===true?["登记为构建方","登记的构建方"]:
        ["构建职责待核实","构建职责待核实"]);
    }
    document.querySelector(".source span").textContent=sample.inventories?"设备与服务":sample.discovery?.live?"设备自检":sample.discovery?(sample.discovery.fixture?"隔离样本":"隔离 Linux"):sample.published?"项目快照 · 只读":sample.local_checkout?"本机真实项目":sample.pilot?"本机隔离项目":sample.demo?"本机模拟数据":"本机工作区";
    const params=opts.start?new URLSearchParams(location.search):null;
    if(params&&sample.pilot&&!params.has("view")){
      showTasks();return true;
    }
    if(state&&["subject","workspace","policy"].some(key=>state.at[key]!==at[key])){
      clear();
      return load();
    }
    if(state&&!opts.rebase)sameVersion(state.at,at);
    if(sample.focus==null){
      clear();$("identity").replaceChildren(el("h1","","工作区为空"),el("p","","从本机导入首批登记后同步内核。"));
      return;
    }
    if(params){
      const saved=world?.savedSelection(at);
      const view=params.get(sample.published?"mode":"view"),layout=params.get("layout");
      const example=sample.demo&&sample.info.examples.find(e=>e.kind===params.get("example"));
      if(saved&&world?.graph()&&Number.isInteger(saved.object)&&(saved.local||saved.entity||saved.atlas))
        req={mode:saved.local?"host":saved.atlas?"atlas":"space",id:saved.object,localItem:saved.record,equipment:false};
      else if(view==="patterns")req={mode:"patterns"};
      else if(example)req={spec:example,id:example.root,layout:layout==="flow"?"flow":"space"};
      else if((sample.demo||sample.published)&&view==="concept")req={mode:"concept"};
      else if(sample.demo&&view==="studio")req={mode:"space",id:sample.info.studio,depth:2};
      else if(view==="atlas")req={mode:"atlas",id:sample.demo?sample.info.studio:sample.focus,
        settings:{cloud:{spatial:layout==="layers"||layout==="sphere"||sample.published&&layout!=="flat",unfold:layout==="layers"?1:0}}};
    }
    const spec=req.spec;
    let id=req.id??sample.focus;
    const mode=spec?"projection":req.mode||"space";
    const equipment=sample.published&&mode==="space"&&
      (req.equipment??(opts.start&&params?.get("mode")!=="relations"));
    const depth=equipment?4:mode==="atlas"?1:req.depth??state?.depth??4;
    let atlas;
    if(mode==="atlas"){
      const after=req.after??null;
      if(!opts.rebase&&state?.atlas?.start===after)atlas=state.atlas;
      else{
        const page=await rpc({atlas:{at,after,limit:4096}});
        if(turn!==serial)return;
        atlas=page.atlas;
        sameVersion(atlas.at,at);
        atlas.start=after;
      }
      if(!atlas.nodes.length)throw Error("这一页没有可见对象，请同步内核。");
      if(!atlas.nodes.some(n=>n.id===id))id=atlas.nodes[0].id;
    }
    const folded=req.folded??state?.folded??(sample.demo?[sample.info.group]:[]);
    const hops=mode==="host"?1:mode==="patterns"&&req.scope!=="near"?0:depth;
    const scene=spec?await queryScene(at,spec,opts.prior):
      (await rpc({project:{focus:{id:equipment?sample.focus:id,at},depth:hops,budget:sample.inventories?{scans:4096,output:512}:budget,folded:mode==="concept"||mode==="patterns"||atlas?[]:folded}})).scene;
    if(turn!==serial)return;
    sameVersion(scene.view.at,at);
    const nodes=new Map(scene.view.nodes.map(n=>[n.id,n]));
    if(spec&&!nodes.has(id))id=spec.root;
    let selected=nodes.get(id);
    if(!selected)throw Error("当前范围未返回这个对象。");
    const discovery=mode==="patterns"?await discover(at,sample,scene,req,opts.rebase):null;
    if(turn!==serial)return;
    const directoryOnly=sample.inventories&&world&&!world.graph()&&equipment;
    let detail=discovery||directoryOnly?{}:await properties(at,selected);
    if(turn!==serial)return;
    const prepared=await world?.prepare(sample,scene,selected,detail.details,equipment,opts.rebase);
    if(turn!==serial)return;
    if(mode==="host"&&prepared?.promoted&&prepared.promoted.id===req.localItem){
      selected=prepared.promoted;
      id=selected.id;
    }
    if(equipment&&prepared?.requested&&world.graph()&&nodes.has(prepared.requested.id)){
      id=prepared.requested.id;selected=nodes.get(id);
      detail=await properties(at,selected);
    }
    if(turn!==serial)return;
    const tab=req.tab||(spec?"results":selected.class==="concept"?"fields":"links");
    if(tab==="history"){
      const history=await rpc("history");
      sameVersion(at,history.at);Object.assign(sample,history);
    }
    if(turn!==serial)return;
    if(state&&opts.rebase&&at.revision!==state.at.revision){
      for(const entry of trail)if(entry.spec?.targetName)delete entry.spec.targetName;
      if(spec?.targetName)delete spec.targetName;
    }
    if(opts.back)trail.splice(trail.length-opts.back);
    if(opts.push&&state){
      trail.push(previous);if(trail.length>64)trail.shift();
    }
    if(selected.class!=="concept")lastEntity=id;
    const query=spec?projection(spec,scene,req.layout||"space"):null;
    if(query)query.grouping=req.grouping;
    // A device-only graph can still be viewed on behalf of a local service.
    // Never pass that service's inventory ID to a kernel read.
    let localItem=req.localItem;
    if(localItem===undefined&&state?.selected.id===id)localItem=state.localItem;
    if(id!==req.id||selected.class.entity!=="device")localItem=null;
    state={at,sample,scene,atlas,nodes,selected,mode,tab,query,folded,depth,discovery,equipment,...detail,localItem};
    if(spec){scene.focus=id;trace(state,req.goal,req.index)}
    prepared?.commit();
    $("notice").hidden=true;
    ready(true);
    render(req.settings||{reset:!previous.id||!!previous.spec!==!!spec});
    if(opts.push||opts.back)$("inspector").scrollTop=0;
    return true;
  }catch(err){
    if(turn===serial)fail(err);
  }finally{if(turn===serial)$("map").removeAttribute("aria-busy")}
}

function overview(){
  if(!state||state.mode==="atlas"||$("map").hasAttribute("aria-busy"))return;
  const prior=trail.findLastIndex(entry=>entry.mode==="atlas");
  if(prior<0)load({mode:"atlas",id:state.selected.id},{push:true});
  else load({...trail[prior],id:state.selected.id,localItem:state.localItem},{back:trail.length-prior});
}
function local(n=state.selected){
  if(!n)return;
  load({mode:n.class==="concept"?"concept":"space",id:n.id,depth:2,settings:{reset:true,model:true}},{push:true});
}
function visit(n){
  if(!n)return;
  const mode=n.class==="concept"?"concept":state.mode==="list"?"list":"space";
  if(n.id===state.selected.id&&mode===state.mode&&!state.preview)return;
  load({id:n.id,mode},{push:true});
}
async function pick(n,inPlace=false){
  if(!n||!state||saving)return;
  if(state.plan&&state.plan.members.has(n.id)){
    if(n.id===state.selected.id)return;
    inPlace=true;
  }
  if(state.atlas){
    if(n.id===state.selected.id)return;
    if(!state.atlas.nodes.some(v=>v.id===n.id)){local(n);return}
    load({...snapshot(),id:n.id,localItem:null,tab:"links"});
    return;
  }
  if(!state.query&&!inPlace){visit(n);return}
  if(inPlace&&n.id===state.selected.id)return;
  // Inspect a returned object without moving the original query anchor.
  const turn=++serial;
  $("map").removeAttribute("aria-busy");
  try{
    const detail=await properties(state.at,n);
    if(turn!==serial)return;
    if(n.id!==state.selected.id)state.localItem=null;
    state.selected=n;Object.assign(state,detail);
    if(!state.query){
      state.preview=!state.plan&&n.id!==state.scene.focus;
      state.tab="links";
      render();$("inspector").scrollTop=0;
      return;
    }
    state.scene.focus=n.id;
    if(n.class!=="concept")lastEntity=n.id;
    const q=state.query;
    if(q.analysis.goals.some(g=>g.node.id===n.id)&&!q.path?.ids.includes(n.id))trace(state,n.id);
    else if(q.spec.kind==="shared"){
      const i=q.routes.findIndex(path=>path.ids.includes(n.id));if(i>=0)trace(state,q.goal.node.id,i);
    }
    state.tab="results";
    render();$("inspector").scrollTop=0;
  }catch(err){if(turn===serial)fail(err)}
}
function run(spec){
  load({id:spec.root,spec,layout:state.query?.layout==="flow"?"flow":"space"},{push:true});
}
function back(){
  if(trail.length&&!saving)load(trail.at(-1),{back:1});
}
function exit(){
  const idx=trail.findLastIndex(entry=>!entry.spec);
  if(idx>=0){load(trail[idx],{back:trail.length-idx});return}
  const root=state.nodes.get(state.query.spec.root);
  load({id:root.id,mode:root.class==="concept"?"concept":"space"},{back:trail.length});
}
function refresh(){if(board.active())board.open();else return load(snapshot(),{rebase:true})}
async function submit(message){
  if(saving)return;
  saving=true;serial++;
  $("modal").inert=true;
  try{
    const result=await rpc(message);
    close();saving=false;
    if(await load(snapshot(),{rebase:true}))notify(result.reviewed?"已写入版本 "+result.stamp.revision+"，记录已保留。":
      "修改已写入，后台核对尚未完成。",!result.reviewed);
  }catch(err){
    if(err.code==="denied")fail(err);
    else problem(err);
  }
  finally{saving=false;$("modal").inert=false}
}

function modeChange(mode){
  if(mode==="tasks"){
    if(!saving&&!board.active())showTasks(state?.selected?.class.entity==="replica"?state.selected.id:undefined);
    return;
  }
  if(board.active()){board.graph(mode);return}
  if(!state)return;
  if(mode==="host"){world?.toHost();return}
  if(mode==="projection"){
    if(state.query){callbacks.layout(state.query.layout==="list"?"space":state.query.layout);return}
    run(initial(state.selected));return;
  }
  if(mode==="atlas"&&!state.query){overview();return}
  if(mode==="space"&&state.sample.published&&state.mode!=="space"&&!state.query&&state.selected.class!=="concept"){
    // The atlas reads one hop for its inspector. The local scene needs the
    // whole selected path, including the machine at the far end.
    const equipment=state.mode!=="host"&&state.selected.class.entity==="device"&&!state.resourcePath&&!state.localItem;
    load({mode,id:state.selected.id,depth:4,equipment,settings:{reset:true}},{push:true});return;
  }
  if(mode==="space"&&state.atlas&&state.selected.class!=="concept"){local();return}
  if(mode==="list"&&state.query){callbacks.layout("list");return}
  if(mode==="space"&&state.selected.class==="concept"){
    const mapped=state.scene.view.facts.map(d=>d.fact).filter(f=>f.kind==="concept_of"&&f.target===state.selected.id);
    const previous=mapped.find(f=>f.source===lastEntity);
    if(previous||mapped.length===1){load({id:(previous||mapped[0]).source,mode},{push:true});return}
    notify(mapped.length?"点选下方实例，进入对应的实体网。":"这个概念还没有对应实例。");return;
  }
  if(state.mode!==mode)load({id:state.selected.id,mode,tab:state.tab==="results"||state.discovery?"links":state.tab},{push:true});
}
ready(false);
$("by-machine").onclick=()=>{
  if(state&&!state.plan)load({mode:"space",id:state.selected.id,
    equipment:true,settings:{reset:true}},{push:true});
};
$("by-relation").onclick=()=>{
  if(state?.plan)load({mode:"space",id:state.selected.id,equipment:false,settings:{reset:true}},{push:true});
};
$("refresh").onclick=refresh;
$("depth").onchange=()=>load({...snapshot(),depth:Number($("depth").value)});
$("back").onclick=back;
$("browse").onclick=()=>browse(node=>{
  if(state.plan?.members.has(node.id)){pick(node);return}
  if(!state.atlas?.nodes.some(n=>n.id===node.id)){visit(node);return}
  pick(node);sceneView.locate(node.id);
},{at:state.at});
$("discover").onclick=()=>state.discovery?modeChange("concept"):callbacks.discover();
$("organize").onclick=()=>organize(state,submit).catch(problem);
$("examples").onclick=()=>examples(state,run,()=>local({id:state.sample.info.studio}));
for(const b of $("modes").children)b.onclick=()=>modeChange(b.dataset.mode);
for(const b of $("tabs").children)b.onclick=async()=>{
  if(!state||$("map").hasAttribute("aria-busy"))return;
  const tab=b.dataset.tab;
  const turn=++serial;
  if(tab==="history"&&!state.sample.history){
    try{
      const history=await rpc("history");
      if(turn!==serial)return;
      sameVersion(state.at,history.at);Object.assign(state.sample,history);
    }catch(err){if(turn===serial)fail(err);return}
  }
  state.tab=tab;inspector(state,tab,callbacks);$("inspector").scrollTop=0;
  world?.onGraph(state);
};
document.addEventListener("keydown",event=>{
  if($("modal").open||!state||board.active())return;
  if(world&&(!world.graph()||state.mode==="host")){
    if((event.ctrlKey||event.metaKey)&&event.key.toLowerCase()==="k"){
      event.preventDefault();$("find-object").click();
    }
    return;
  }
  if(event.key==="Escape"&&document.body.classList.contains("wide"))sceneView.widen();
  else if(event.key==="Escape"&&state.query)exit();
  if((event.ctrlKey||event.metaKey)&&event.key.toLowerCase()==="k"){
    event.preventDefault();$("browse").click();
  }
});
window.addEventListener("pagehide",e=>{if(!e.persisted)sceneView.dispose()});
function resetWorkspace(){board.hide();clear();load({},{start:true})}
window.addEventListener("pageshow",e=>{if(e.persisted)resetWorkspace()});
window.addEventListener("hashchange",resetWorkspace);
load({},{start:true});
