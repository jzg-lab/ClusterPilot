import {$,el,button,icon,rpc,show,close} from "../view.js";
import {owner} from "./catalog.js";
import {organizedGroups,purpose,projectLead} from "./organization.js";
import {checkDate,checkDetails,scheduleDialog} from "./schedule.js";
import {artwork,person} from "./art.js";
import {reduced} from "./globe.js";

const clock=seconds=>new Date(seconds*1000).toLocaleString("zh-CN",{month:"numeric",day:"numeric",hour:"2-digit",minute:"2-digit",hour12:false});
const nameList=nodes=>nodes.map(n=>n.name).join(nodes.length===2?" 和 ":"、");
const sources={docker:"Docker 容器",compose:"Docker Compose",systemd:"系统服务"};
export function serviceDiscovery({fail,refresh,choose}) {
  const bubble=$("intent"),banner=$("self-check"),status=$("space-status");
  let catalog,at,scan,busy=false,active,noticeTimer,poll,checking=false,deferred=false;
  let seenDevice,lastSync=0;
  let settingsRequested=new URLSearchParams(location.search).get("settings")==="services";
  const scanButton=button("发现服务","RefreshCw",()=>write("inspect"),"inspect-services");
  scanButton.hidden=true;
  document.querySelector(".source").append(scanButton);
  function message(text) {
    clearTimeout(noticeTimer);
    status.textContent=text;status.hidden=false;
    noticeTimer=setTimeout(()=>status.hidden=true,4900);
  }
  function hide() {banner.hidden=bubble.hidden=scanButton.hidden=true}
  function clear(){
    clearTimeout(poll);deferred=false;
    hide();catalog=at=scan=active=seenDevice=null;
    clearTimeout(noticeTimer);
    for(const part of [bubble,banner,status]){part.hidden=true;part.replaceChildren()}
    document.body.removeAttribute("data-discovery");
  }
  function bind(data,version) {
    clear();
    catalog=data;at=version;
    if(!data.inventories)activate(null);
  }
  function activate(device) {
    if(!catalog)return;
    const source=catalog.inventories?device?.discovery:catalog.serviceInventory??catalog.discovery;
    if(scan===source)return;
    clearTimeout(poll);
    hide();scan=active=seenDevice=null;deferred=false;
    if(!source||(!source.live&&!document.body.hasAttribute("data-service-lab")))return;
    scan=source;
    if(!scan.live)document.body.dataset.discovery=scan.fixture?"sample":"linux";
    else if(scan.schedule) {
      lastSync=Date.now();expectCheck();
      if(settingsRequested&&new URLSearchParams(location.search).get("device")===scan.schedule.node){
        settingsRequested=false;
        const url=new URL(location.href);
        url.searchParams.delete("settings");
        history.replaceState(history.state,"",url);
        queueMicrotask(()=>openSettings(source));
      }
    }
    scanButton.lastChild.textContent=scan.request?"重新自检":"发现服务";
    if(scan.asking.length){
      const nodes=scan.asking.map(id=>catalog.objects.get(id));
      if(nodes.every(n=>n?.observation?.current))question(nodes);
    }
  }
  function expectCheck() {
    clearTimeout(poll);
    const s=scan?.schedule;
    if(!s)return;
    const due=Math.min(s.until*1000+500,s.last?.outcome==="started"?Date.now()+4000:s.next?s.next*1000+10000:Infinity);
    if(due)poll=setTimeout(syncSchedule,Math.max(4000,due-Date.now()));
  }
  function editing(){
    return busy||document.hidden||$("modal").open||!$("conversation").hidden||
      $("trip").classList.contains("active")||$("map").hasAttribute("aria-busy");
  }
  function postpone(){
    deferred=true;
    clearTimeout(poll);
    // Hidden pages and dialogs already have an explicit resume event.
    if(!document.hidden&&!$("modal").open)poll=setTimeout(syncSchedule,4000);
  }
  // A cheap schedule read never asks a device to collect. Re-read the
  // graph only if the last check or the owner's preferences changed.
  async function syncSchedule() {
    const batch=scan;
    if(!batch?.schedule||checking)return;
    if(editing()){postpone();return}
    checking=true;deferred=false;
    try{
      if(Date.now()>=batch.schedule.until*1000){await refresh();return}
      const next=await owner("services/schedule",batch.node?{node:batch.node}:{});
      if(scan!==batch)return;
      if(editing()){postpone();return}
      lastSync=Date.now();
      const old=batch.schedule;
      if(next.version!==old.version||next.next!==old.next||next.until!==old.until||
        next.automatic!==old.automatic||next.events!==old.events||
        JSON.stringify(next.last)!==JSON.stringify(old.last))await refresh();
      else expectCheck();
    }catch{
      if(scan===batch){
        clearTimeout(poll);
        poll=setTimeout(syncSchedule,60000);
      }
    }finally{checking=false}
  }
  window.addEventListener("focus",syncSchedule);
  document.addEventListener("visibilitychange",()=>{if(!document.hidden)syncSchedule()});
  $("modal").addEventListener("close",()=>{if(deferred)syncSchedule()});
  async function openSettings(sample){
    if(!sample?.schedule||sample!==scan||busy)return;
    busy=true;
    try{
      const current=await owner("services/schedule",sample.node?{node:sample.node}:{});
      if(scan!==sample||$("modal").open)return;
      if(current.node!==sample.schedule.node){message("设备授权已变化，请重新同步。");return}
      scheduleDialog(current,catalog.objects.get(sample.device).name,async text=>{
        if(scan===sample&&await refresh())message(text);
      });
    }catch(err){if(scan===sample)message(err.message)}
    finally{busy=false}
  }
  function focusServices(lists) {
    if(!scan?.node||!active?.length)return;
    const visible=lists.some(g=>g.items.some(n=>active.includes(n)));
    bubble.hidden=!visible;
  }
  function view(node,device,advanced,previous) {
    hide();
    const entered=seenDevice!==device?.id;
    seenDevice=device?.id;
    if(!scan||advanced||device?.id!==scan.device)return;
    if(entered&&scan.schedule&&Date.now()-lastSync>30000)syncSchedule();
    scanButton.hidden=!!scan.live;
    if(!scan.live&&!scan.request) {
      banner.replaceChildren(el("b","","这台设备还没自检"),el("p","fine","仅查看获准的服务名称、来源、状态和实例数。"),
        button("发现服务","RefreshCw",()=>write("inspect")));
      banner.hidden=false;
    }
    if(!active?.length||(!node.programs&&!active.includes(node)))return;
    // Keep fleet questions with the inventory so switching devices never resizes the globe.
    const parent=scan.node||document.body.dataset.space==="host"?$("overview").firstElementChild:$("earth");
    const before=parent===$("earth")?null:(parent.querySelector(".organized-list")??parent.firstElementChild).nextSibling;
    if(bubble.parentElement!==parent) {
      parent.insertBefore(bubble,before);
      bubble.hidden=false;
      if(previous?.width&&innerWidth>780) {
        const dest=bubble.getBoundingClientRect();
        const entering=parent!==$("earth");
        bubble.animate([{transform:"translate("+(previous.x-dest.x)*.04+"px,0) scale(.98)",opacity:0},
          {transform:"none",opacity:1}],{duration:250,delay:entering?160:0,fill:"backwards",easing:"cubic-bezier(.27,.75,.32,1)"});
        const list=$("overview").querySelector(".programs-on-host");
        if(list&&previous.list){
          const dy=previous.list.top-list.getBoundingClientRect().top;
          for(let part=list;part;part=part.nextElementSibling) {
            if(part.offsetHeight)part.animate([{translate:"0 "+dy+"px"},{translate:"0 0"}],
              {duration:210,easing:"cubic-bezier(.2,.75,.32,1)"});
          }
        }
      }
    }
    bubble.hidden=false;
  }
  function controls(sample){
    if(!sample.schedule)return el("section","live-check",
      el("div","check-heading",el("b","",sample.until?"服务自检已到期":"一次性清单")),
      el("p","fine",checkDate(sample.observed)+" 采集 · 北京时间。仅保留当时的记录。"));
    const action=button("立即自检","RefreshCw",async()=>{
      action.disabled=true;action.lastChild.textContent="核对中…";
      try{await write("inspect")}finally{action.disabled=false;action.lastChild.textContent="立即自检"}
    },"inspect-live");
    return checkDetails(sample,action,()=>openSettings(sample));
  }
  async function write(op,nodes=[],projects=[],newProject="") {
    if(busy||!scan)return;
    const batch=scan,request={op,at,device:scan.device,request:scan.request,
      services:nodes.map(n=>n.id),projects:projects.map(p=>p.id)};
    if(newProject)request.new_project=newProject;
    busy=true;
    bubble.inert=banner.inert=scanButton.disabled=true;
    try{
      const result=await rpc({service:request});
      if(scan!==batch)return;
      close();
      if(await refresh())message(result.message);
    }catch(err) {
      if(scan!==batch)return;
      if(["stale","denied","offline"].includes(err.code))fail(err);
      else if(err.code==="inventory_unavailable"&&scan.live) {
        if(await refresh())message(err.message);
      }
      else if($("modal").open)fail(err);
      else message(err.message+" 请同步后核对记录。");
    }finally{
      busy=false;
      bubble.inert=banner.inert=scanButton.disabled=false;
    }
  }
  function assigned(item) {
    return catalog.projects.filter(project=>item.observation.projects.includes(project.id));
  }
  function edit(node) {
    const obs=node.observation;
    if(!obs.current)return el("p","fine","仅有历史记录，当前状态未知。");
    if(!obs.editable)return el("p","fine",obs.identity?"这项服务沿用项目登记。":"未记录可用于关联的实例标识。");
    const current=assigned(node);
    const transient=scan?.live&&/^(batch|run)-/.test(obs.identity);
    const holder=el("div","ownership",el("p","fine",current.length?"已关联项目 · "+nameList(current):"尚未关联项目"),
      button(current.length?"调整归属":"关联项目","FolderOpen",()=>editor([node])));
    if(transient)holder.append(el("p","fine","仅关联这批实例。实例更换后会重新核对。"));
    if(obs.receipt)holder.append(el("details","receipt",el("summary","","确认记录"),el("code","",obs.receipt)));
    return holder;
  }
  function receipt(sample) {
    const times=sample.observed?(sample.live?checkDate(sample.observed):clock(sample.observed))+" 自检":"尚未自检";
    const description=el("details","range-detail",el("summary","",times,el("span","","自检范围",icon("ChevronDown"))));
    for(const scope of sample.coverage)description.append(el("p","fine",sources[scope.source]+" · "+(scope.ok?scope.count+" 项":"未取得本次记录")));
    description.append(el("p","fine","仅含已授权的服务摘要。不含个人服务、定时任务或执行命令。"),
      el("p","fine",sample.live?(sample.schedule?"立即自检会现场读取一次。":"")+"清单中的状态仅代表采集时刻，时间均为北京时间。":sample.fixture?"隔离样本，未连接真实设备。":"本次仅连接一台隔离 Linux。"));
    if(sample.request)description.append(el("code","",sample.last_request??sample.request));
    return description;
  }
  function editor(nodes) {
    const list=el("div","project-choice");
    const shared=nodes.length===1?assigned(nodes[0]):[];
    const checked=new Set(shared);
    const picked=new Set(nodes);
    const roles=el("div","project-choice bundle-roles");
    if(scan.node&&nodes.length>1)for(const node of nodes){
      const check=el("input");check.type="checkbox";check.checked=true;
      check.onchange=()=>{if(check.checked)picked.add(node);else picked.delete(node);sync()};
      roles.append(el("label","",check,el("span","",node.name,el("small","",purpose(node.observation).title))));
    }
    const field=el("input","project-name");
    field.placeholder="新项目名称，如「客户相册」";field.maxLength=60;
    field.setAttribute("aria-label","新项目名称");
    field.oninput=sync;
    const submit=button("确认关联","Check",()=>write("assign",nodes.filter(n=>picked.has(n)),[...checked],field.value.trim()),"confirm-uses");
    function sync() {
      if(!picked.size){submit.disabled=true;submit.lastChild.textContent="请选择服务";return}
      const unchanged=checked.size===shared.length&&shared.every(p=>checked.has(p));
      if(field.value.trim()){
        const duplicate=catalog.projects.some(p=>p.name===field.value.trim());
        submit.disabled=busy||duplicate;
        submit.lastChild.textContent=duplicate?"请勾选上方已有项目":"创建项目并关联";
        return;
      }
      submit.disabled=busy||unchanged;
      submit.lastChild.textContent=checked.size?"确认关联 "+checked.size+" 个项目":shared.length?"移除已确认的关联":"请选择项目";
    }
    for(const project of catalog.projects) {
      const check=el("input");check.type="checkbox";check.checked=checked.has(project);
      check.onchange=()=>{if(check.checked)checked.add(project);else checked.delete(project);sync()};
      list.append(el("label","",check,artwork(project),project.name));
    }
    if(scan.live)list.append(field);
    sync();
    if(roles.childElementCount){
      show("关联项目",el("b","",nodes[0].observation.scope+" · 选择服务"),roles,
        el("p","fine","只关联勾选的实例。共用的服务可以选择多个项目，实例更换后需重新确认。"),list,submit);
      return;
    }
    show("关联项目",el("p","",nodes[0].observation.scope+" · "+nameList(nodes)),
      el("p","fine","可以多选。只更新这次列出的服务。"),list,submit);
  }
  function question(nodes) {
    if(!nodes.length)return;
    active=nodes;
    const first=nodes[0],scope=first.observation.scope;
    const multiple=scan.node&&nodes.length>1;
    const lead=scan.node&&projectLead(first.observation,scan,catalog.projects);
    const folder=scan.node&&organizedGroups(catalog.objects.get(scan.device)).find(g=>g.items.includes(first));
    const part=folder?.children?.find(g=>g.items.includes(first));
    const target=!lead&&folder?.kind==="folder"?folder.group+(part?" · "+part.label:""):first.name;
    const title=scan.node?"哪个项目在用「"+target+"」？":nameList(nodes)+" 给哪个项目用？";
    const note=lead?lead.reason+"「"+lead.project.name+"」，可核对后关联。":
      multiple?nodes.length+" 项可以一起关联，也可以只选其中几项。":
      scan.node?"可以先跳过，之后再从详情里关联。":
      nodes.length>1?"它们都来自 "+scope+"，可以一起选。":scope+" · "+first.name;
    const actions=el("div","answers");
    if(!scan.node)for(const project of catalog.projects.filter(p=>p.id!==catalog.focus).slice(0,2)) {
      const b=button(project.name,"FolderOpen",()=>write("assign",nodes,[project]),"choose-project");
      b.title="将 "+nameList(nodes)+" 关联到 "+project.name;
      actions.append(b);
    }
    if(nodes.length>1&&!multiple)actions.append(button("分开选",null,()=>{
      show("分开关联",...nodes.map(node=>button(node.name,"Package",()=>editor([node]),"single-use")));
    }));
    actions.append(button(scan.live?"选择或新建项目":"更多项目",null,()=>editor(nodes)),button("先跳过",null,()=>write("skip",nodes),"skip-use"));
    bubble.replaceChildren(el("div","request-use",person(),el("div","",el("b","",title),el("p","fine",note))),actions);
  }
  async function ask(item) {
    if(!scan||!scan.asking.includes(item.id))return;
    if(!bubble.isConnected||bubble.hidden)await choose(item.id);
    if(!bubble.isConnected||bubble.hidden)return;
    bubble.scrollIntoView({block:"nearest",behavior:reduced.matches?"instant":"smooth"});
    bubble.querySelector("button")?.focus({preventScroll:true});
  }
  function position(){
    if(reduced.matches||bubble.hidden)return null;
    const {x,width}=bubble.getBoundingClientRect();
    return {x,width,list:$("overview").querySelector(".programs-on-host")?.getBoundingClientRect()};
  }
  return {bind,activate,view,clear,hide,edit,editor,receipt,ask,position,controls,focusServices};
}
