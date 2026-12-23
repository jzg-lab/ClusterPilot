import {$,el,button,icon,rpc,show,close} from "../view.js";
import {artwork,person} from "./art.js";
import {reduced} from "./globe.js";

const clock=seconds=>new Date(seconds*1000).toLocaleString("zh-CN",{month:"numeric",day:"numeric",hour:"2-digit",minute:"2-digit",hour12:false});
const nameList=nodes=>nodes.map(n=>n.name).join(nodes.length===2?" 和 ":"、");
const sources={docker:"Docker 容器",compose:"Docker Compose",systemd:"系统服务"};
export function serviceDiscovery({fail,refresh,choose}) {
  const bubble=$("intent"),banner=$("self-check"),status=$("space-status");
  let catalog,at,scan,busy=false,active,noticeTimer,poll;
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
    clearInterval(poll);
    hide();catalog=at=scan=active=null;
    clearTimeout(noticeTimer);
    for(const part of [bubble,banner,status]){part.hidden=true;part.replaceChildren()}
    document.body.removeAttribute("data-discovery");
  }
  function bind(data,version) {
    clear();
    const source=data.serviceInventory??data.discovery;
    if(!source||(!source.live&&!document.body.hasAttribute("data-service-lab")))return;
    catalog=data;at=version;scan=source;
    if(!scan.live)document.body.dataset.discovery=scan.fixture?"sample":"linux";
    else if(scan.automatic)poll=setInterval(async()=>{
      if(busy||document.hidden||$("modal").open||!$("conversation").hidden)return;
      try{
        const next=await rpc("workspace");
        if(scan===source&&!busy&&!$("modal").open&&
          (next.at.revision!==at.revision||next.discovery?.unavailable!==scan.unavailable))await refresh();
      }catch{ /* Keep the dated observation until its normal expiry. */ }
    },60000);
    scanButton.lastChild.textContent=scan.request?"重新自检":"发现服务";
    if(scan.asking.length)question(scan.asking.map(id=>catalog.objects.get(id)).filter(Boolean));
  }
  function view(node,device,advanced,previous) {
    hide();
    if(!scan||advanced||device?.id!==scan.device)return;
    scanButton.hidden=!!scan.live;
    if(!scan.live&&!scan.request) {
      banner.replaceChildren(el("b","","这台设备还没自检"),el("p","fine","仅查看获准的服务名称、来源、状态和实例数。"),
        button("发现服务","RefreshCw",()=>write("inspect")));
      banner.hidden=false;
    }
    if(!active?.length||(!node.programs&&!active.includes(node)))return;
    const parent=document.body.dataset.space==="host"?$("overview").firstElementChild:$("earth");
    const before=parent===$("earth")?null:parent.firstElementChild.nextSibling;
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
    const action=button("立即自检","RefreshCw",async()=>{
      action.disabled=true;action.lastChild.textContent="核对中…";
      try{await write("inspect")}finally{action.disabled=false;action.lastChild.textContent="立即自检"}
    },"inspect-live");
    const detail=sample.unavailable?"未取得最新摘要":sample.coverage.some(c=>!c.ok)?"部分来源不可用，见自检范围":sample.observed?"采集于 "+clock(sample.observed):"尚无服务摘要";
    return el("div","live-check",el("div","",el("b","",sample.automatic?"自动自检 · 每 5 分钟":"服务自检"),el("p","fine",detail)),action);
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
    if(!obs.editable)return el("p","fine",obs.identity?"这项服务沿用项目登记。":"缺少稳定的部署标识，暂不沿用业务归属。");
    const current=assigned(node);
    const transient=scan?.live&&/^(batch|run)-/.test(obs.identity);
    const holder=el("div","ownership",el("p","fine",current.length?"已确认用途 · "+nameList(current):"用途待补充"),
      button(current.length?"调整归属":"关联项目","FolderOpen",()=>editor([node])));
    if(transient)holder.append(el("p","fine","仅关联这批实例。实例更换后会重新核对。"));
    if(obs.receipt)holder.append(el("details","receipt",el("summary","","确认记录"),el("code","",obs.receipt)));
    return holder;
  }
  function receipt(sample) {
    const times=sample.observed?clock(sample.observed)+" 自检":"尚未自检";
    const description=el("details","range-detail",el("summary","",times,el("span","","自检范围",icon("ChevronDown"))));
    for(const scope of sample.coverage)description.append(el("p","fine",sources[scope.source]+" · "+(scope.ok?scope.count+" 项":"未取得本次记录")));
    description.append(el("p","fine","仅含已授权的服务摘要。不含个人服务、定时任务或执行命令。"),
      el("p","fine",sample.live?"立即自检会取回设备最近 75 秒内发布的摘要。":sample.fixture?"隔离样本，未连接真实设备。":"本次仅连接一台隔离 Linux。"));
    if(sample.request)description.append(el("code","",sample.request));
    return description;
  }
  function editor(nodes) {
    const list=el("div","project-choice");
    const shared=nodes.length===1?assigned(nodes[0]):[];
    const checked=new Set(shared);
    const field=el("input","project-name");
    field.placeholder="新项目名称，如「客户相册」";field.maxLength=60;
    field.setAttribute("aria-label","新项目名称");
    field.oninput=sync;
    const submit=button("确认关联","Check",()=>write("assign",nodes,[...checked],field.value.trim()),"confirm-uses");
    function sync() {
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
    show("关联项目",el("p","",nodes[0].observation.scope+" · "+nameList(nodes)),
      el("p","fine","可以多选。只更新这次列出的服务。"),list,submit);
  }
  function question(nodes) {
    if(!nodes.length)return;
    active=nodes;
    const first=nodes[0],scope=first.observation.scope;
    const title=nameList(nodes)+" 给哪个项目用？";
    const note=nodes.length>1?"它们都来自 "+scope+"，可以一起选。":scope+" · "+first.name;
    const actions=el("div","answers");
    for(const project of catalog.projects.filter(p=>p.id!==catalog.focus).slice(0,2)) {
      const b=button(project.name,"FolderOpen",()=>write("assign",nodes,[project]),"choose-project");
      b.title="将 "+nameList(nodes)+" 关联到 "+project.name;
      actions.append(b);
    }
    if(nodes.length>1)actions.append(button("分开选",null,()=>{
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
  return {bind,view,clear,hide,edit,receipt,ask,position,controls};
}
