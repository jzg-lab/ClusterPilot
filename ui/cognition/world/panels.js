import {profile,renewals} from "./profiles.js";
import {$,el,button,icon,type,verb,pageRows} from "../view.js";
import {bytes,processor,reasons} from "../../capacity.js";
import {pathNames} from "../../topology.js";
import {allowed,reading,serviceGroups} from "./catalog.js";
import {artwork,observationText} from "./art.js";
import {explanation,shelf} from "./shelf.js";
import {containsGroup,purpose,serviceSections} from "./organization.js";
import {checkDate} from "./schedule.js";
import {reduced} from "./globe.js";

const glyph=node=>node.computer?"Monitor":node.class.entity==="project"?"FolderOpen":type(node)[0];
const time=value=>new Date(typeof value==="number"?value*1000:value).toLocaleTimeString("zh-CN",{hour12:false});
const name=node=>node.home && node.location ? node.location.place+" "+node.key : node.name;
const note=text=>el("p","fine",text);
const short=node=>node.role || (node.inventoryOnly?"仅目录":type(node)[1]);

function group(title,items,count,className="",open=true) {
  const body=el("div",""),panel=el("div","fold",body);
  function fill(){
    if(!body.hasChildNodes())body.append(...(typeof items==="function"?items():items));
  }
  if(open)fill();
  const toggle=button(title,"ChevronDown",()=>{
    panel.inert=!panel.inert;
    if(!panel.inert)fill();
    panel.classList.toggle("arrive",!panel.inert);
    toggle.setAttribute("aria-expanded",!panel.inert);
  },"fold-button");
  panel.inert=!open;
  toggle.setAttribute("aria-expanded",open);
  if (count!=null) toggle.append(el("small","",String(count)));
  if (className!=="category") toggle.append(toggle.firstChild);
  return el("section","group "+className,toggle,panel);
}

function preview(node,data) {
  const tip=$("peek");
  const desc=node.location ? node.location.place+" · "+node.location.area+"级示意位置" :
    node.programs?"未登记位置":"项目登记";
  const lines=[el("strong","",node.name),note(desc)];
  if(node.inventorySummary&&!node.discovery){
    lines.push(note("服务清单 · "+node.inventorySummary.current+" 项"));
    tip.replaceChildren(...lines);
    return;
  }
  if(node.discovery?.node){
    const labels=serviceGroups(node,"overview").filter(g=>!g.background).map(g=>g.group);
    lines.push(note(labels.slice(0,3).join("、")+(labels.length>3?" 等 "+labels.length+" 组":"")||"查看服务清单"));
    tip.replaceChildren(...lines);
    return;
  }
  const rows=node.programs ?? data.devices.filter(d=>d.projects.some(r=>r.project.id===node.id));
  if (rows.length) lines.push(note(rows.slice(0,3).map(name).join("、")+(rows.length>3?" 等 "+rows.length+" 项":"")));
  if (node.inventoryOnly) lines.push(note("暂未关联项目图"));
  tip.replaceChildren(...lines);
}

export function panels({choose,enter,locate,check,service,filtered}) {
  const list=$("directory"),tip=$("peek"),overview=$("overview");
  const rail=$("resources"),trigger=$("catalog-toggle");
  function foldRail(open=false) {
    rail.classList.toggle("drawer",open);
    trigger.setAttribute("aria-expanded",open);
    if(open) rail.querySelector(".asset[aria-pressed=true],.asset.related")?.focus({preventScroll:true});
    else hide();
  }
  trigger.onclick=()=>foldRail(!rail.classList.contains("drawer"));
  document.addEventListener("pointerdown",event=>{
    if (!rail.contains(event.target) && !trigger.contains(event.target)) foldRail();
  });
  document.addEventListener("keydown",event=>{
    if (event.key==="Escape" && rail.classList.contains("drawer")) {
      foldRail();trigger.focus({preventScroll:true});event.stopImmediatePropagation();
    }
  },true);
  window.addEventListener("resize",()=>foldRail());
  let renew,items=new Map(),data,timer,selected,capacityTarget,run,sheet,filterDevice,filter="current",expanded=null;
  function hide() {clearTimeout(timer);tip.hidden=true}
  function peek(target,node) {
    hide();
    if (innerWidth<780 || !$("conversation").hidden) return;
    timer=setTimeout(()=>{
      const pos=target.getBoundingClientRect();
      preview(node,data);
      tip.hidden=false;
      tip.style.left=(pos.right+10)+"px";
      tip.style.top=Math.max(8,Math.min(innerHeight-tip.offsetHeight-8,pos.top+(pos.height-tip.offsetHeight)/2))+"px";
    },330);
  }
  $("resources").onscroll=hide;
  window.addEventListener("resize",hide);
  document.addEventListener("keydown",event=>{if(event.key==="Escape")hide()});
  document.addEventListener("pointerdown",hide,true);

  function directory(catalog) {
    hide();
    items.clear();
    list.replaceChildren();
    data=catalog;
    sheet=selected=capacityTarget=null;
    if(!data){filterDevice=null;filter="current";expanded=null}
    overview.replaceChildren();
    $("report").hidden=true;
    $("report").replaceChildren();
    $("directory-note").textContent="";
    if (!data) {
      $("resource-count").textContent="等待同步";
      $("geography").textContent="";
      return;
    }
    renew=data.profiles?renewals(data,id=>{foldRail();choose(id)}):null;
    if(renew)list.append(renew);
    const {devices,projects}=data;
    $("resource-count").textContent=devices.length+" 台设备 · "+projects.length+" 个项目";
    function entry(node,index) {
      const row=button(el("span","asset-name",name(node)),glyph(node),()=>{foldRail();choose(node.id)},"asset");
      row.setAttribute("aria-pressed","false");
      row.dataset.id=node.id;
      row.style.setProperty("--i",Math.min(index,8));
      if (node.programs) {
        const scan=node.discovery;
        const label=scan?.live&&!scan.node&&scan.asking.length?"待确认 "+scan.asking.length:short(node);
        row.append(el("small","role",label));
      }
      row.onpointerenter=event=>{if(event.pointerType==="mouse")peek(row,node)};
      row.onfocus=()=>{if(row.matches(":focus-visible"))peek(row,node)};
      row.onpointerleave=row.onblur=hide;
      items.set(node.id,row);
      return row;
    }
    for (const [label,rows] of [["服务器",devices.filter(d=>!d.computer)],["个人设备",devices.filter(d=>d.computer)],["项目",projects]]) {
      if (rows.length) list.append(group(label,rows.map(entry),rows.length,"category"));
    }
    $("directory-note").textContent=[data.recovery?"仅显示备份中的登记和清单，现场状态请回主站核实。":data.discovery?"仅限隔离工作区":!data.live?"设备目录暂不可用，仅显示项目登记。":"",
      data.partial?"设备与项目目录仅取回一部分。":data.truncated?"其他关系仅显示项目图的一部分。":""].filter(Boolean).join(" ");
  }
  function mark(node,related) {
    hide();
    selected=node;
    for (const [id,row] of items) {
      row.setAttribute("aria-pressed",id===node.id);
      row.classList.toggle("related",related.has(id));
      if(related.has(id))row.setAttribute("aria-description","与 "+node.name+" 关联");
      else row.removeAttribute("aria-description");
    }
  }
  function link(node,detail) {
    const title=el("span","",el("b","",node.name));
    if (detail) title.append(el("small","",detail));
    const b=button(title,glyph(node),()=>choose(node.id),"object-link");
    b.dataset.ref=node.id;
    b.append(icon("ChevronRight"));
    return b;
  }
  function capacity(device) {
    const content=el("div","sample");
    capacityTarget={device,content};
    update(run);
    return group("资源容量",[content],null,"capacity",!device.discovery?.node);
  }
  function update(pending) {
    run=pending;
    if (!capacityTarget) return;
    const {device:d,content}=capacityTarget;
    const value=d.failure?null:reading(d),record=d.row?.capacity;
    const permission=allowed(d);
    const why=data.recovery?"备用站无法读取实时容量。":d.home?"管理机是采样来源，未提供本机容量。":d.relay?"仅作备用中继，未开放资源读取。":
      !data.live?"设备目录暂不可用。":!d.row?"当前目录没有这台目标设备。":!permission?"尚未授权管理员读取容量。":
      d.pending?"正在读取容量…":d.failure || (value?"采样于 "+time(record.sampled_at):
        reasons[record?.result] || (record?"无有效样本，请重新采样。":"尚未采样"));
    const key=JSON.stringify([why,value,record?.request_id,!!pending]);
    if (key===content.dataset.key) return;
    content.dataset.key=key;
    const status=el("div","sample-line",note(why));
    if (permission) {
      const read=button(value?"重新采样":"读取容量","RefreshCw",()=>check([d],false),"read-capacity");
      read.disabled=!!pending;
      status.append(read);
    }
    content.replaceChildren();
    if (value) {
      content.append(el("div","processor",icon("Cpu"),processor(value)));
      for (const [kind,label] of [["memory","可用内存"],["disk","可用根盘"]]) {
        const free=value[kind+"_available_bytes"],total=value[kind+"_total_bytes"];
        const fill=el("i");
        fill.style.width=100*free/total+"%";
        content.append(el("div","measure",label,el("b","",bytes(free)+" / "+bytes(total))),el("div","gauge",fill));
      }
    }
    content.append(status);
    if (permission && record?.request_id && record.node===d.key && record.source==="A" && record.agent==="management" && record.action==="resources") {
      content.append(el("details","receipt",el("summary","",d.failure?"上次收到的回执":"采样记录"),el("code","",record.request_id)));
    }
  }
  function manage(device) {
    const anchor=el("a","manage-link",icon("SlidersHorizontal"),"设备管理",icon("ArrowUpRight"));
    anchor.href="/?view=devices"+(device?.row?"&node="+encodeURIComponent(device.key):"");
    return anchor;
  }
  function programList(device,{group:label,source,items}) {
    const row=node=>{
      const obs=node.observation;
      const related=device.projects.filter(({via})=>via.includes(node));
      const pending=device.discovery?.asking.includes(node.id);
      const amount=obs?.instances>1?el("small","multiplicity","× "+obs.instances):null;
      const fresh=device.discovery?.live&&device.discovery.added.includes(node.id)&&obs?.current&&
        (!device.discovery.node||obs.source!=="systemd");
      const caption=related.length?related.map(({project})=>project.name).join("、"):pending?"待确认":fresh?"新发现":obs&&(!device.discovery?.node||obs.source!=="systemd")?"暂未关联":"";
      const state=obs&&(!obs.current||!obs.running||obs.running!==obs.instances)?
        el("small","program-status",observationText(obs)):null;
      const title=el("span","program-name",el("span","",el("b","",node.name),state),amount);
      const b=button(title,null,()=>choose(node.id),"object-link app-link");
      b.dataset.ref=node.id;
      b.classList.toggle("awaiting",!!pending||!!fresh);
      b.prepend(artwork(node));
      if(caption)b.append(el("span","assignment",related.length?icon("Folder"):pending?icon("MessageCircle"):null,el("span","",caption)));
      b.append(icon("ChevronRight"));
      b.title=[label,node.name,obs?observationText(obs):"",caption].filter(Boolean).join(" · ");
      return b;
    };
    const section=group(label,[pageRows(items,row,"服务")],items.length,"program-list");
    if(source)section.querySelector("small").textContent=source==="compose"?"Docker Compose":source==="docker"?"Docker":"systemd";
    return section;
  }
  function chooseFilter(node,holder) {
    const scan=node.discovery;
    const bar=el("div","filter-services");
    const filters=[["current",scan.live?"上次清单":"本次",scan.items.filter(n=>n.current).length],
      ["running",scan.live?"当时运行":"运行中",scan.items.filter(n=>n.current&&n.running).length],
      ["stopped",scan.live?"当时未运行":"未运行",scan.items.filter(n=>n.current&&!n.running).length],
      ["history","历史",scan.items.filter(n=>!n.current).length]];
    if(scan.live)filters.splice(1,0,["unknown","未归属",scan.items.filter(n=>n.current&&!n.projects.length).length]);
    for (const [key,label,count] of filters) {
      if(!count&&key!=="current")continue;
      const toggle=button(label+" "+count,null,()=>{
        filter=key;
        const lists=serviceGroups(node,filter);
        holder.replaceChildren(...lists.map(list=>programList(node,list)));
        if(!lists.length)holder.append(note("没有匹配的服务。"));
        for(const child of bar.children)child.setAttribute("aria-pressed",child===toggle);
        filtered();
      });
      toggle.setAttribute("aria-pressed",filter===key);
      bar.append(toggle);
    }
    return bar;
  }
  function expand(key){
    const rows=[...overview.querySelectorAll(".organized-list [data-group]")];
    const toggle=rows.find(b=>b.dataset.group===key);
    if(toggle){
      if(toggle.getAttribute("aria-expanded")!=="true")toggle.click();
    }else if(key==null){
      const open=rows.find(b=>b.getAttribute("aria-expanded")==="true");
      if(open)open.click();
    }
  }
  function show(node,host,loaded,related) {
    mark(node,related);
    const scan=host?.discovery;
    if(node.inventorySummary&&!scan){
      capacityTarget=null;
      sheet=node;
      const waiting=note("正在读取已保存的清单 · "+node.inventorySummary.current+" 项");
      waiting.setAttribute("role","status");
      overview.replaceChildren(el("div","detail-sheet fleet-sheet",el("h1","",node.name),waiting));
      return;
    }
    const initial=scan?.node?"overview":"current";
    if(filterDevice!==host?.id||!scan){filter=initial;expanded=null}
    filterDevice=host?.inventorySummary&&!scan?null:host?.id;
    if(node.observation&&!node.observation.current)filter="history";
    let lists=host?serviceGroups(host,filter):[];
    if(!lists.length||host?.programs.includes(node)&&!lists.some(g=>g.items.includes(node))){
      filter=initial;expanded=null;
      lists=host?serviceGroups(host,filter):[];
    }
    if(filter==="overview"){
      if(host.programs.includes(node))expanded=serviceSections(lists).find(g=>g.items.includes(node))?.key;
      if(!lists.some(g=>containsGroup(g,expanded)))expanded=null;
    }else expanded=null;
    if(sheet===node&&!loaded)return;
    const changed=sheet&&sheet.id!==node.id;
    sheet=node;
    capacityTarget=null;
    const device=!!node.programs,isProject=node.class.entity==="project";
    const place=node.location;
    const obs=node.observation;
    const usage=obs&&scan?.node&&purpose(obs);
    const current=node.discovery?.items.filter(item=>item.current);
    const caption=scan?.node&&device&&scan.request?
      "清单 "+current.length+" 项 · 采集时运行 "+current.filter(n=>n.running).length+" 项":
      current&&scan.request?[current.length?(scan.live?"上次自检 ":"本次 ")+current.length+" 项服务，"+current.reduce((sum,n)=>sum+n.instances,0)+" 个实例":"暂无有效样本",
      scan.items.length>current.length?"另有 "+(scan.items.length-current.length)+" 项历史记录":""].filter(Boolean).join(" · "):
      device?[short(node),place?place.place+" · "+place.area+"级位置":"未登记位置"].join(" · "):
      usage?observationText(obs):
      obs?[obs.source==="systemd"?"系统服务":obs.scope,obs.source==="compose"?"Docker Compose":obs.source==="docker"?"Docker":"systemd",observationText(obs)].filter(Boolean).join(" · "):
      isProject?(data.discovery||data.inventories?"项目":"项目 · 只读快照"):type(node)[1];
    const head=el("div","object-head",el("span","object-icon",artwork(node)),
      el("div","",el("h1","",usage&&usage.kind!=="unknown"?usage.title:node.name),note(caption)));
    if(current?.length&&!scan.live)head.append(el("span","running",current.filter(n=>n.running>0).length+" 项运行中"));
    const parts=[head];
    const card=profile(data,node,()=>renew?.refresh());
    if(card)parts.push(card);
    if (device) {
      if (!scan?.node && node.row && data.live.observed) {
        const path=pathNames[node.row.link] || pathNames.unknown;
        parts.push(note("A 观察到的路径 · "+path+" · "+time(data.live.observed)));
      }
      if(scan?.live)parts.push(service.controls(scan));
      else if(!data.discovery&&!node.computer&&!node.relay&&!node.inventoryOnly)
        parts.push(note("服务自检未授权 · 仅显示项目登记"));
      if(!data.discovery&&!scan?.node)parts.push(capacity(node));
      if (node.inventoryOnly) parts.push(note("仅在设备目录中，暂未关联项目图。"));
      else {
        if(scan?.node){
          if(scan.coverage.some(c=>!c.ok))parts.push(note("本次部分来源未返回，旧记录可在「更多 → 历史」查看。"));
          if(scan.items.length>node.programs.filter(n=>n.observation).length)parts.push(note("设备关系未取全，部分服务暂未显示。"));
          parts.push(...shelf(node,{group,service,choose,filter,expanded,change:(key,opened)=>{
            filter=key;expanded=opened;filtered();
          }}));
          parts.push(capacity(node));
          if(node.row&&data.live?.observed)parts.push(note("A 观察到的路径 · "+(pathNames[node.row.link]||pathNames.unknown)+" · "+time(data.live.observed)));
        }else{
          const holder=el("div","programs-on-host",...lists.map(list=>programList(node,list)));
          if(scan?.request&&(scan.live||current.length>8||current.length<scan.items.length))parts.push(chooseFilter(node,holder));
          if(!lists.length)holder.append(group("已登记程序",[note("未登记程序")],0));
          parts.push(holder);
        }
        if (node.projects.length) parts.push(group("关联项目",node.projects.map(({project,via})=>
          link(project,"经 "+via.map(n=>n.name).join("、"))),node.projects.length,"",!scan));
        const installed=new Set(node.programs.map(n=>n.id));
        const between=data.links.filter(f=>f.kind!=="hosted_on" &&
          installed.has(f.source)!==installed.has(f.target) && data.hosts.has(f.source) && data.hosts.has(f.target));
        if (between.length) parts.push(group("跨设备关系",between.map(f=>{
          const a=data.objects.get(f.source),b=data.objects.get(f.target);
          return link(installed.has(f.source)?b:a,a.name+" "+verb(f.kind)+" "+b.name);
        }),between.length,"",!scan));
      }
    } else {
      if(usage)parts.push(button("返回 "+host.name+" 的清单","ArrowLeft",()=>choose(host.id),"return-to-host"),explanation(obs,usage));
      const rows=data.links.filter(f=>f.source===node.id || f.target===node.id);
      if (isProject) {
        const devices=data.devices.filter(d=>d.projects.some(r=>r.project.id===node.id));
        parts.push(group("关联设备",devices.map(d=>link(d,d.projects.find(r=>r.project.id===node.id).via.map(p=>p.name).join("、"))),devices.length));
      }
      if (rows.length) parts.push(group("直接关系",rows.map(f=>{
        const reverse=f.target===node.id;
        return link(data.objects.get(reverse?f.source:f.target),reverse && f.kind.related?"来自对方 · "+verb(f.kind):verb(f.kind,reverse));
      }),rows.length));
      else if(node.recordOnly)parts.push(note("来自 "+host.name+" 的服务清单，尚无独立的项目登记。"));
      else parts.push(note("当前项目范围未返回直接关系。"));
      if(obs?.current&&obs.state==="failed")parts.push(note("自检已读到这条记录。程序当时报告失败，是否影响使用还需核实。"));
      if(obs?.status_at)parts.push(note("采集于 "+checkDate(obs.status_at)+"（北京时间）"));
      if(obs)parts.push(service.edit(node));
    }
    if (!node.inventoryOnly) {
      const open=button(device?"查看服务关系":"在数字空间查看","Waypoints",()=>enter(node),"cross");
      open.append(icon("ArrowRight"));
      if(device&&scan?.node){
        const title=el("div","shelf-title",el("h2","","项目与应用"),open);
        parts.splice(parts.findIndex(p=>p.classList.contains("organized-filters")),0,title);
      }
      else parts.push(open);
      parts.push(button(node.location?"在地球上定位":"回到现实空间","Globe",()=>locate(node),"to-earth"));
    }
    if(node.discovery)parts.push(service.receipt(scan));
    if (!data.discovery&&device && (node.row || node.home)) parts.push(manage(node));
    const detail=el("div","detail-sheet"+(device&&scan?.node?" fleet-sheet":""),...parts);
    overview.replaceChildren(detail);
    if(changed&&!reduced.matches)detail.animate([{opacity:.6,translate:"0 4px"},{opacity:1,translate:"0 0"}],
      {duration:220,easing:"ease-out"});
    $("summary").scrollTop=0;
  }
  function graph(node,anchor,related) {
    sheet=null;
    mark(node,related);
    capacityTarget=null;
    const extra=el("div","graph-actions");
    if (anchor.programs&&!data.discovery) extra.append(capacity(anchor));
    extra.append(button(node.location?"在地球上定位":"回到现实空间","Globe",()=>locate(node),"to-earth"));
    if (anchor.row) extra.append(manage(anchor));
    $("identity").append(extra);
  }
  return {directory,show,graph,update,foldRail,expand,selected:()=>selected,filter:()=>filter,expanded:()=>expanded};
}
