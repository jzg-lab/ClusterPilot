import {
  createElement, Search, X, ChevronRight, Clock3, ArrowLeft, ArrowRight, Globe2, Cpu, Building2, PanelsTopLeft,
  Bot, Laptop, Server, HardDrive, CircleCheck, TriangleAlert, FileText, Expand, Play, MessageCircle, GitBranch,
  Folder, BriefcaseBusiness, ScanEye, CircleDashed, MemoryStick, MapPin
} from "lucide";
import {nodes, deviceIDs, projects, projectIDs, agents, customers, byCustomer, titles, resourceRows} from "./world-data.js";
import {artwork} from "./artwork.js";

const icons={Search, X, ChevronRight, Clock3, ArrowLeft, ArrowRight, Globe2, Cpu, Building2, PanelsTopLeft,
  Bot, Laptop, Server, HardDrive, CircleCheck, TriangleAlert, FileText, Expand, Play, MessageCircle, GitBranch,
  Folder, BriefcaseBusiness, ScanEye, CircleDashed, MemoryStick, MapPin};
const $=id=>document.getElementById(id);
const icon=name=>`<i data-icon="${name}"></i>`;
const glyph=id=>({workspace:"HardDrive",laptop:"Laptop"})[id]||"Server";
const action=(go,label,symbol,style="secondary")=>
  `<button class="cp-action ${style}" data-go="${go}">${icon(symbol)}${label}</button>`;
const row=(go,label,hint,symbol,selected=false)=>`<button data-go="${go}" class="info-row" ${selected?'aria-current="true"':""}>
  ${icon(symbol)}<span><b>${label}</b><small>${hint}</small></span>${icon("ChevronRight")}</button>`;
const brief=(status,title,hint,actions,more="")=>`<section class="scene-brief">
  <p class="scene-status">${status}</p>
  <h1 id="insight-title" tabindex="-1">${title}</h1><p class="panel-copy">${hint}</p>
  ${actions}${more}</section>`;
const link=(go,symbol,label)=>`<button class="brief-link" data-go="${go}">${icon(symbol)}
  <span>${label}</span>${icon("ChevronRight")}</button>`;
const commands=(...buttons)=>`<div class="brief-actions">${buttons.join("")}</div>`;
function hydrate(parent) {
  for (const el of parent.querySelectorAll("i[data-icon]")) {
    const svg=createElement(icons[el.dataset.icon]);
    svg.setAttribute("aria-hidden","true");
    el.replaceWith(svg);
  }
}

// The selected request and a decision still awaiting the owner are distinct.
// Every stop has a text label, including the non-executing review at the end.
function workLog(p, selected, offerAsk=false) {
  const steps=p.steps.map(r=>{
    const badge=r.state==="执行中"?"progress":r.state==="未通过"?"issue":"done";
    return `<button class="work-row ${badge}" data-go="record:${r.id}" ${selected===r.id?'aria-current="step"':""}>
      ${icon(badge==="done"?"CircleCheck":badge==="progress"?"CircleDashed":"TriangleAlert")}
      <span>${r.name} <small>${r.id}</small></span><em>${r.state}</em></button>`;
  });
  if (p.artifact) steps.push(`<button class="work-row pending" data-go="review">${icon("Clock3")}
    <span>发布</span><em>待本人确认</em></button>`);
  const extras=(p.artifact?action("replay","回放 q2","Play"):"")+(offerAsk?action("ask","问 Pi","MessageCircle"):"");
  return `<section class="scene-strip work-log" aria-label="工作记录 ${p.task}">
    <div class="work-steps">${steps.join("")}</div>
    ${extras?`<div class="strip-actions">${extras}</div>`:""}</section>`;
}
function projectPanel({project,request,device}) {
  const p=projects[project];
  const preview=action("preview",p.action,project==="store"?"FileText":"Expand",p.artifact?"secondary":"primary");
  const assistant=link("agents:"+p.agent,"Bot",agents[p.agent].name+" · "+p.work);
  const copy=p.devices[device]?"":link("resources:"+device,glyph(device),nodes[device].name+" · "+nodes[device].copies[project]);
  return brief(p.status,p.title,p.artifact?"预览 a1 已通过测试，与小银盒上的代码版本不同。":p.summary,
    commands(p.artifact?action("versions","核对版本","GitBranch","primary"):"",preview),assistant+copy)+
    workLog(p,request,true);
}
function related(rows) {
  return `<section class="scene-strip related" aria-label="关联项目"><h2>关联项目<small>${rows.length}</small></h2>
    ${rows.join("")}</section>`;
}
function orgPanel({project}) {
  const p=projects[project], ids=byCustomer(p.customer);
  const target=projects[project];
  return brief('<button data-go="clients">松林工作室 '+icon("ChevronRight")+'</button>所有者视角',customers[p.customer],ids.length+" 个项目 · "+ids.length+" 位受托助手",
    commands(action("projects:"+project,"查看"+target.name,"PanelsTopLeft","primary")),
    ids.map(id=>{
      const {agent,name}=projects[id];
      return link("agents:"+agent,"Bot",agents[agent].name+" · "+name);
    }).join(""))+
    related(ids.map(id=>{
      const item=projects[id];
      return row("projects:"+id,item.name,agents[item.agent].name+" · "+item.status,"Folder",id===project);
    }));
}
function agentDevice(r) {
  return link("resources:"+r.device,glyph(r.device),nodes[r.device].name+" · "+r.name+" "+r.id+" · "+r.at);
}
function agentPanel({project,request}) {
  const p=projects[project], a=agents[p.agent];
  const r=p.steps.find(s=>s.id===request);
  return brief(p.work,a.name,"仅受托"+a.role+"，没有发布权限。",
    commands(action("ask","问 Pi 这项工作","MessageCircle","primary")),
    link("projects:"+project,"PanelsTopLeft",p.title+" · "+p.status)+agentDevice(r))+
    workLog(p,request);
}
function resourcePanel({device,project}) {
  const n=nodes[device];
  const meters=resourceRows(device).map(([k,v,percent,hint],i)=>
    `<button class="meter" data-go="metric:${i}">${icon(["Cpu","MemoryStick","HardDrive"][i])}
      <b>${k} <small>${hint}</small></b><span>${v}</span><meter min="0" max="100" value="${percent}">${Math.round(percent)}%</meter></button>`).join("");
  const stats=meters?`<div class="measurements">${meters}</div>`:`<p class="note">没有可用的资源采样，当前容量未知。</p>`;
  return brief(n.kind,n.name,n.role+(n.observed?" · 采样 "+n.observed:" · 当前位置未知"),
    stats+commands(action("compare","比较设备","Search","primary"),action("node:"+device,"进入空间","MapPin")),
    link("impact","ScanEye","移除预演"))+
    related(Object.entries(n.copies).map(([id,label])=>row("projects:"+id,projects[id].title,label,"Folder",id===project)));
}
function picker({lens,project,device}) {
  const p=projects[project];
  const [list,chosen]={
    projects:[projectIDs.map(id=>[id,projects[id].name]),project],
    resources:[deviceIDs.map(id=>[id,id==="laptop"?"MacBook":nodes[id].name]),device],
    org:[Object.entries(customers),p.customer],
    agents:[Object.entries(agents).map(([id,a])=>[id,a.name]),p.agent]
  }[lens];
  return list.map(([id,name])=>`<button data-go="${lens}:${id}" aria-pressed="${chosen===id}">${name}</button>`).join("");
}

function compareDevices(device,filters) {
  const ram=$("ram-limit"), disk=$("disk-limit");
  ram.value=filters?.ram??0;
  disk.value=filters?.disk??0;
  function update() {
    const describe=(id)=>{
      const {resources,observed,name}=nodes[id];
      if(!resources) return {id,rank:2,html:row("resources:"+id,name,"采样未知 · 不参与比较",glyph(id),id===device)};
      const available=resources.available;
      const reasons=[];
      if(available.ram<Number(ram.value))reasons.push("内存");
      if(available.disk<Number(disk.value))reasons.push("根盘");
      const rank=reasons.length?1:0;
      const reason=rank?reasons.join("、")+"不足":"符合";
      const amount=(part)=>'<span>'+available[part]+' GiB</span>';
      return {id,rank,html:`<button class="comparison" data-go="resources:${id}" ${id===device?'aria-current="true"':""}>
        <b>${name}<small>${observed}</small></b>${amount("ram")}${amount("disk")}
        <em class="${rank?"short":""}">${reason}</em></button>`};
    };
    const items=deviceIDs.map(describe).sort((a,b)=>a.rank-b.rank);
    const sampled=items.filter(r=>r.rank!==2);
    const ok=sampled.filter(r=>!r.rank).length;
    $("comparison-count").textContent=ok+" 台符合 · "+(sampled.length-ok)+" 台不足 · "+(items.length-sampled.length)+" 台未知";
    $("comparison-list").innerHTML=items.map(r=>r.html).join("");
    hydrate($("comparison-list"));
  }
  ram.onchange=disk.onchange=update;
  update();
}
function searchResults(query) {
  const term=query.trim().toLowerCase();
  const options=[
    ...projectIDs.map(id=>["projects:"+id,projects[id].title,"项目 · "+projects[id].status,"PanelsTopLeft"]),
    ...deviceIDs.map(id=>["resources:"+id,nodes[id].name,"设备 · "+nodes[id].role,glyph(id)]),
    ...Object.entries(customers).map(([id,name])=>["org:"+id,name,"松林工作室 · 客户","BriefcaseBusiness"]),
    ...projectIDs.map(id=>{
      const p=projects[id];
      return ["agents:"+p.agent,agents[p.agent].name,"Agent · "+p.title,"Bot"];
    }),
    ...projectIDs.flatMap(id=>projects[id].steps.map(r=>["find:"+r.id,r.name+" "+r.id,projects[id].title+" · "+nodes[r.device].name,"FileText"]))
  ];
  const matches=options.filter(item=>item.slice(1,3).join(" ").toLowerCase().includes(term));
  const parent=$("search-results");
  parent.innerHTML=matches.map(item=>row(...item)).join("")||'<p class="note">没有匹配项。试试项目名、设备名或请求编号。</p>';
  hydrate(parent);
}

const impacts={
  tokyo:["预览需要交接","预览 a1 只登记在东京。先从其他设备取回并核对。","画册 q5 仍在执行，先核对结果，避免重复渲染。"],
  hongkong:["需要验证替代路径","q2 已完成。历史上经香港中继，当前路径未知。","其他设备能否直接互通、备用中继能否接手仍待核对。"],
  workspace:["本地代码需要交接","官网本地 8c24df1 与东京 6b037ad 不同。","画册源文件和商店素材还需单独核对备份。"],
  laptop:["草稿需要核对","画册有本地草稿，未确认其他设备已同步。","官网为只读副本。当前位置和资源采样未知。"]
};
export function inspector(navigate) {
  const dialog=$("world-dialog"), body=$("dialog-body"), panel=$("insight");
  const drafts=new Map();
  hydrate(document);
  function update(state) {
    const {lens}=state;
    const active=lens!=="geo";
    for(const btn of document.querySelectorAll("[data-lens]"))btn.setAttribute("aria-pressed",String(btn.dataset.lens===lens));
    for(const id of ["insight","anchors","asset-picker"]) $(id).hidden=!active;
    if(!active) {
      panel.replaceChildren();
      $("asset-picker").replaceChildren();
      $("announcement").textContent="";
      return;
    }
    // A full scene arrival already fades the text with the camera.
    panel.classList.toggle("changing",panel.childElementCount>0);
    $("asset-picker").setAttribute("aria-label","选择"+titles[lens]+"对象");
    panel.innerHTML=({projects:projectPanel, resources:resourcePanel, org:orgPanel, agents:agentPanel})[lens](state);
    hydrate(panel);
    $("asset-picker").innerHTML=picker(state);
    $("announcement").textContent=titles[lens]+"视角 · "+$("insight-title").textContent;
  }
  function selectRequest({lens,project,request}) {
    for(const button of panel.querySelectorAll(".work-row")) {
      if(button.dataset.go==="record:"+request)button.setAttribute("aria-current","step");
      else button.removeAttribute("aria-current");
    }
    if(lens==="projects")panel.querySelector('[data-go^="resources:"]')?.remove();
    if(lens==="agents") {
      const step=projects[project].steps.find(r=>r.id===request);
      panel.querySelector('[data-go^="resources:"]').outerHTML=agentDevice(step);
      hydrate(panel);
    }
  }
  function show(title,html,mode) {
    dialog.dataset.mode=mode;
    $("dialog-heading").textContent=title;
    body.innerHTML=html;
    hydrate(body);
    if(!dialog.open)dialog.showModal();
    $("dialog-dismiss").focus({preventScroll:true});
    body.scrollTop=0;
  }
  function open(kind,id,state,filters) {
    const {device,project,request}=state;
    const p=projects[project], n=nodes[device];
    const r=p.steps.find(s=>s.id===request);
    if(kind==="clients") {
      const list=Object.entries(customers).map(([id,name])=>{
        const items=byCustomer(id).map(k=>projects[k].name+" · "+projects[k].status);
        return row("org:"+id,name,items.join("，"),"BriefcaseBusiness",id===p.customer);
      });
      show("松林工作室",'<p class="note">按客户查看项目和受托助手。切换客户时仍以所有者身份查看。</p>'+list.join(""),kind);
    }
    if(kind==="search") {
      show("在我的世界里查找",`<label class="world-search">${icon("Search")}<input type="search" id="world-search" aria-label="搜索" placeholder="项目、设备、客户、Agent 或请求编号" autocomplete="off"></label>
        <div id="search-results"></div>`,kind);
      const input=$("world-search");
      input.focus();
      input.addEventListener("input",()=>searchResults(input.value));
      input.addEventListener("keydown",e=>{
        if(e.isComposing)return;
        if(e.key==="Enter") {
          // Focus moves to the destination immediately. Do not let the
          // same Enter key activate the newly focused close button.
          e.preventDefault();
          $("search-results").querySelector("button")?.click();
        } else if(e.key==="Escape") {
          e.preventDefault();
          navigate("back");
        }
      });
      searchResults("");
    }
    if(kind==="preview"){
      show(p.title+" · "+({website:"预览 a1",store:"素材清单",folio:"封面设计稿"})[project],
        `<figure id="art-view"></figure><p class="note">${p.artifact?"东京 C · 构建 q2 · 6b037ad · 尚未发布":p.summary}</p>`,kind);
      const art=artwork(project);
      art.setAttribute("role","img");
      art.setAttribute("aria-label",({website:"野径网站，山林落日。慢下来，往山里走。",folio:"山河之间画册封面设计稿",store:"缺少背包和水壶两张商品主图"})[project]);
      $("art-view").append(art);
    }
    if(kind==="versions"||kind==="review") {
      show(kind==="review"?"发布前核对":"官网版本对照",
        `<p>甲客户 · 官网</p><dl class="detail-list">
        <div><dt>预览 a1 · 东京 C</dt><dd>6b037ad</dd></div>
        <div><dt>本地代码 · 小银盒</dt><dd>8c24df1</dd></div>
        <div><dt>测试 q3</dt><dd>仅预览 a1 已通过</dd></div>
        <div><dt>目标环境</dt><dd>甲客户官网 · 正式站</dd></div></dl>
        <p>两个版本不同。发布 a1 会替换正式站页面，不会包含小银盒上的其他改动。</p>
        <p class="note">未获发布授权。这里只核对模拟记录。</p>${action("preview","查看预览 a1","Expand","primary")}`,kind);
    }
    if(kind==="compare"){
      const select=(key,label,limits)=>`<label>${label}<select id="${key}-limit">
        ${limits.map(n=>`<option value="${n}">${n?n+" GiB":"不限"}</option>`).join("")}</select></label>`;
      show("比较设备",`<div class="limits">
        ${select("ram","最低可用内存",[0,4,8,12,16])}
        ${select("disk","最低可用根盘",[0,100,200,500,1000])}</div>
        <p id="comparison-count" role="status"></p>
        <div class="comparison"><span>设备</span><span>可用内存</span><span>可用根盘</span><span>结果</span></div>
        <div id="comparison-list"></div>
        <p class="note">使用采样返回的可用量，已扣除系统预留。点击设备可看详情。比较结果不代表任务授权。</p>`,kind);
      compareDevices(device,filters);
    }
    if(kind==="metric"){
      const [k,v,,hint,available]=resourceRows(device)[id];
      const title=n.name+" · "+k;
      if(available==null) {
        show(title,`<p>${hint} · 使用率 ${v}</p>
          <p class="note">模拟采样于 ${n.observed}。线程总数不能直接当作空闲核数。</p>`,kind);
      } else {
        // Show the same sampled capacity used by the comparison. The
        // arithmetic difference between total and used includes reserves.
        show(title,`<p>可用 <strong>${available} GiB</strong></p>
          <dl class="detail-list"><div><dt>已用 / 总量</dt><dd>${v}</dd></div>
          <div><dt>模拟采样</dt><dd>${n.observed}</dd></div></dl>
          <p class="note">可用量已扣除系统预留。${id==="2"?"仅包含根文件系统，未采集项目卷和外接存储。":""}</p>
          ${action("compare","比较设备","Search","primary")}`,kind);
      }
    }
    if(kind==="impact"){
      const [title,...lines]=impacts[device];
      show("预演移除 · "+n.name,`<p><b>${title}</b></p>${lines.map(line=>`<p>${line}</p>`).join("")}
        <p class="note">只读模拟。未停止工作、修改授权或移除设备。</p>`,kind);
    }
    if(kind==="record") {
      show(r.name+" · "+r.id,`<p>${p.title} · ${r.state}</p>
        <dl class="detail-list"><div><dt>受托 Agent</dt><dd>${agents[p.agent].name}</dd></div>
        <div><dt>执行设备</dt><dd>${nodes[r.device].name}</dd></div>
        <div><dt>记录时间</dt><dd>12 月 14 日 ${r.at}</dd></div></dl>
        <p>${r.detail}</p><div class="cp-options">${r.id==="q2"?action("replay","回放 q2","Play"):""}
          ${action("ask","问 Pi","MessageCircle","primary")}</div>`,kind);
    }
    if(kind==="ask"){
      show("问 Pi · 模拟对话",`<p class="question-ref">${p.title} · ${r.name} ${r.id} · ${nodes[r.device].name}</p>
        <textarea id="ask-draft" rows="3" maxlength="1000" aria-label="问题草稿" placeholder="写下想追问的内容"></textarea>
        <p class="note">仅在本页保留草稿，不发送消息。可查看以下示例追问。</p>
        <details class="example"><summary>示例 · 这一步发生了什么？</summary><p>${r.detail}</p></details>`,kind);
      const input=$("ask-draft");
      input.value=drafts.get(r.id)??"";
      input.oninput=()=>drafts.set(r.id,input.value);
      input.focus();
    }
  }
  document.addEventListener("click",e=>{
    const btn=e.target.closest("[data-lens],[data-go]");
    if(btn) navigate(btn.dataset.lens||btn.dataset.go);
  });
  dialog.addEventListener("cancel",e=>{e.preventDefault();navigate("back");});
  $("dialog-dismiss").onclick=()=>navigate("back");
  dialog.addEventListener("click",e=>{
    if (e.target!==dialog)return;
    const box=dialog.getBoundingClientRect();
    if(e.clientX<box.left||e.clientX>box.right||e.clientY<box.top||e.clientY>box.bottom)navigate("back");
  });
  return {update,open,selectRequest};
}
