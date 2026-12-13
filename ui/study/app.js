import {createElement, Search, ChevronDown, ChevronRight, Layers, Box, List, Minus, Plus, Scan, X, ArrowLeft, ArrowRight, Moon, Sun, Globe2, House, Server, Pencil, Undo2, Check, CircleCheck, PackageOpen, Laptop, Folder, Waypoints, Bookmark, Clock, FileText, LockKeyhole} from "lucide";
import {defaults, placeTypes, storeKey, validate, snapshot, sortProjects, removalImpact} from "./data.js";
import {makeStage} from "./stage.js";

const icons={Search,ChevronDown,ChevronRight,Layers,Box,List,Minus,Plus,Scan,X,ArrowLeft,ArrowRight,Moon,Sun,Globe2,House,Server,Pencil,Undo2,Check,CircleCheck,PackageOpen,Laptop,Folder,Waypoints,Bookmark,Clock,FileText,LockKeyhole};
const $=id=>document.getElementById(id);
const esc=s=>String(s).replace(/[&<>"']/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"})[c]);
const icon=name=>`<span data-icon="${name}"></span>`;
function hydrate(){
  for(const el of document.querySelectorAll("[data-icon]")){
    const svg=createElement(icons[el.dataset.icon]);
    svg.setAttribute("aria-hidden","true");
    el.replaceWith(svg);
  }
}
const saved=()=>validate(JSON.parse(localStorage.getItem(storeKey) || "null")??defaults);
let prefs={...defaults}, scope="all", mode="3d", daylight=false, canRender=true, draft=null;
let route={name:"room"}, views=[route], index=0, favorites=[], lastToast;
let searchReturn=null, epoch=performance.timeOrigin, extraBuild=false, traceFrame;
const inspector=$("inspector"), dialog=$("search");
function notify(message){
  clearTimeout(lastToast);
  $("status").textContent=message;
  lastToast=setTimeout(()=>$("status").textContent="",4000);
}
try{prefs=saved();}catch{notify("本机设置不可用，先使用默认布置");}
const stage=makeStage($("stage"),select,(available)=>{
  canRender=available;
  if(!available){mode="list";notify("三维显示暂停，已切至列表");}
  render();
});
if(!stage){mode="list";canRender=false;}
const sceneLight=()=>daylight?"day":({room:"study",project:"focus",earth:"porcelain"})[route.name];
const placeLabel=device=>device.space+" · "+placeTypes[device.type];
const current=()=>snapshot(scope,draft??prefs,extraBuild);
const place=slot=>slot==="left"?"桌面左侧":"桌面右侧";
const finishNames={silver:"雾银",sage:"青绿",copper:"暖铜"};
const label=p=>p.customer+" · "+p.title;
const btn=(action,title,symbol="ArrowRight",cls="primary")=>`<button data-action="${action}" class="${cls}">${title}${icon(symbol)}</button>`;
const eyebrow=(text,symbol)=>`<div class="eyebrow">${icon(symbol)}${text}</div>`;
const item=(value,title,detail,image,selected=false)=>`<button class="row" data-pick="${value}"${selected?' aria-current="true"':""}>
  ${image}<span><strong>${esc(title)}</strong><small>${esc(detail)}</small></span>${icon("ChevronRight")}</button>`;
const thumb=p=>`<span class="thumb ${p.preview}"><i></i></span>`;
const projectRow=p=>item(p.id,label(p),p.role,thumb(p),p.id===route.project);
const glyph=name=>`<span class="symbol">${icon(name)}</span>`;
const listing=rows=>`<div class="rows">${rows.join("")}</div>`;
function searchRows(query=""){
  const {device,items,own}=current(), q=query.trim().toLowerCase();
  const list=[[device.id,device.name,own?placeLabel(device):"项目设备",glyph("Laptop")]];
  if(own)list.push(["B","香港 B","模拟中继",glyph("Waypoints")],["C","东京 C","构建 · 甲客户官网",glyph("Server")]);
  return [...list.filter(row=>row.slice(0,3).join(" ").toLowerCase().includes(q)).map(row=>item(...row)),
    ...sortProjects(items,favorites).sorted.filter(p=>[label(p),p.id,p.role].join(" ").toLowerCase().includes(q)).map(projectRow)];
}
function fillSearch(){
  const matches=searchRows($("keyword").value);
  $("hits").innerHTML=matches.length?listing(matches):'<p class="empty">当前范围内没有匹配项</p>';
  hydrate();
}
function search(restored){
  if(draft)return notify("请先保存或取消布置");
  searchReturn=document.activeElement;
  $("keyword").value=restored?.query??"";
  fillSearch();
  dialog.showModal();
  const match=restored?.pick && $("hits").querySelector('[data-pick="'+restored.pick+'"]');
  (match||$("keyword")).focus({preventScroll:true});
  dialog.scrollTop=restored?.scroll??0;
}
function closeSearch(){
  dialog.close();$("keyword").value="";$("hits").replaceChildren();
  if(searchReturn?.isConnected)searchReturn.focus();
}
function remember(){
  if(mode==="3d")route.position=stage?.position();
  route.scroll=inspector.scrollTop;
  route.catalog=$("catalog").scrollTop;
  route.page=scrollY;
  const focus=document.activeElement;
  route.focus=[focus?.dataset.pick,focus?.dataset.action,focus?.dataset.anchor,focus?.closest("#catalog")!=null,focus?.id];
}
function navigate(next){
  if(draft)return notify("请先保存或取消布置");
  if(route.name===next.name && route.project===next.project && route.site===next.site && route.impact===next.impact && route.trace===next.trace){
    if(dialog.open)closeSearch();
    if(mode==="3d" && route.name==="project")stage.reopen();
    return;
  }
  if(dialog.open){
    next.search={query:$("keyword").value,pick:document.activeElement.dataset.pick,scroll:dialog.scrollTop};
    closeSearch();
  }
  const animateOpen=route.name!=="project" && next.name==="project";
  remember();
  $("status").textContent="";
  if(route.name===next.name){
    next.position=route.position;
    next.order=route.order;
  }
  route=next;
  index++;
  views.splice(index,views.length,next);
  history.pushState({epoch,index},"");
  inspector.scrollTop=0;
  render(animateOpen);
  if(matchMedia("(max-width: 800px)").matches && (next.project||next.site||next.impact||next.trace))inspector.scrollIntoView({block:"start"});
  inspector.focus({preventScroll:true});
}
function select(id){
  const {own,items}=current();
  if(own&&id==="home")return goRoom();
  if(id==="d1")return navigate({name:"project"});
  if(own&&["C","B"].includes(id))return navigate({name:"earth",site:id});
  if(items.some(p=>p.id===id))return navigate({name:"project",project:id});
}
function pop(){
  if(draft)return cancelEdit();
  if(index>0)history.back();
}
function goBack(){
  if(draft)return cancelEdit();
  if(route.name==="project"&&!route.project&&mode==="3d"&&views[index-1]?.name==="room")stage.close(pop);
  else pop();
}
history.scrollRestoration="manual";
history.replaceState({epoch,index},"");
window.addEventListener("popstate",event=>{
  if(dialog.open)closeSearch();
  const next=event.state?.index;
  if(event.state?.epoch!==epoch || !Number.isInteger(next)||!views[next]){
    // Browser entries from another scope contain only opaque navigation coordinates.
    history.replaceState({epoch,index},"");return;
  }
  if(next===index)return;
  draft=null;
  remember();
  const restoreSearch=next===index-1 && route.search;
  index=next;
  route=views[index];
  render();
  inspector.scrollTop=route.scroll??0;
  $("catalog").scrollTop=route.catalog??0;
  scrollTo(0,route.page??0);
  const [pick,action,anchor,inList,id]=route.focus??[];
  const focus=pick?(inList?$("catalog"):inspector).querySelector('[data-pick="'+pick+'"]'):
    action?document.querySelector('[data-action="'+action+'"]'):anchor?document.querySelector('[data-anchor="'+anchor+'"]'):id?$(id):null;
  (focus&&!focus.closest("[hidden]")?focus:inspector).focus({preventScroll:true});
  if(restoreSearch)search(restoreSearch);
});
function editForm(){
  return `${eyebrow("布置我的空间","Pencil")}<h2>空间与设备</h2>
  <p class="description">只更新这份模拟布置。设备编号 d1 与项目记录保持不变。</p>
  <form id="edit-form">
  <label for="space">空间名称</label>
  <input id="space" type="text" maxlength="24" required autocomplete="off" value="${esc(draft.space)}">
  <label for="place-type">场所类型</label>
  <select id="place-type">${Object.entries(placeTypes).map(([value,text])=>`<option value="${value}" ${value===draft.type?"selected":""}>${text}</option>`).join("")}</select>
  <label for="alias">设备名称</label>
  <input type="text" id="alias" maxlength="24" required autocomplete="off" value="${esc(draft.name)}">
  <fieldset><legend>桌面位置</legend><div class="choice">
  ${["left","right"].map(key=>`<label><input type="radio" name="slot" value="${key}" ${draft.slot===key?"checked":""}><span>${place(key)}</span></label>`).join("")}
  </div></fieldset>
  <fieldset><legend>机身颜色</legend><div class="choice">
  ${Object.entries(finishNames).map(([key,name])=>`<label><input type="radio" name="finish" value="${key}" ${draft.finish===key?"checked":""}><span><i class="swatch ${key}"></i>${name}</span></label>`).join("")}
  </div></fieldset>
  <p class="warning" id="feedback" role="alert"></p>
  <div class="form-buttons"><button class="secondary" type="button" data-action="cancel">取消</button><button class="primary">保存布置 ${icon("Check")}</button></div>
  </form>${btn("defaults","恢复默认布置","Undo2","text")}`;
}
function cancelEdit(){
  draft=null;render();inspector.querySelector('[data-action="edit"]')?.focus();
}
function save(){
  try{
    const latest=saved();
    if(draft.version!==latest.version){
      $("feedback").textContent="另一处已改为「"+latest.name+"」· "+placeLabel(latest)+" · "+place(latest.slot)+" · "+finishNames[latest.finish]+"。检查草稿后再保存，或取消使用新值。";
      prefs=latest;draft.version=latest.version;return;
    }
    const next=validate({...draft,version:draft.version+1});
    localStorage.setItem(storeKey,JSON.stringify(next));
    prefs=next;cancelEdit();notify("布置已保存在此浏览器");
  }catch(err){
    $("feedback").textContent=err.message.startsWith("请检查")?err.message:"无法写入浏览器存储，草稿仍在";
  }
}
function editor(){
  const edit=$("edit-form");
  edit.onsubmit=e=>{e.preventDefault();save();};
  edit.oninput=()=>{
    draft.name=$("alias").value;
    draft.space=$("space").value;
    draft.type=$("place-type").value;
    $("overview").querySelector("h1").textContent=draft.space.trim()||prefs.space;
    $("overview").querySelector("p").textContent=placeTypes[draft.type]+" · 1 台设备";
    draft.slot=edit.elements.slot.value;
    draft.finish=edit.elements.finish.value;
    const device=current().device;
    if(mode==="3d"){
      route.position=stage.position();
      draw({...device,name:device.name.trim()||prefs.name},[]);
    }
    else {$("catalog").innerHTML=listing(searchRows());hydrate();}
  };
}

function devicePanel(data,sorted){
  const {device,own}=data;
  const opened=route.name==="project";
  const placement=opened?"项目托盘":place(device.slot);
  return `<div class="small-head">${eyebrow(opened?"项目托盘":"当前设备",opened?"Layers":"Box")}
  ${own&&!opened?btn("edit","布置","Pencil","text"):""}</div>
  <div class="device-head">
    <span class="computer ${device.finish??"silver"}"><i></i></span>
    <div><h2>${esc(device.name)}</h2><p>Mac mini · ${placement}</p></div>
  </div>
  ${!opened ? btn("open","打开"+esc(device.name),"PackageOpen") : own?btn("fold","收拢设备","Undo2","secondary"):""}
  <div class="section-title"><h3>关联项目 <em>${sorted.length}</em></h3>${btn("find","全部项目","Search","text")}</div>
  ${listing(sorted.map(projectRow))}
  ${sorted.some(p=>p.id==="p1")?`<div class="section-title"><h3>最近工作</h3></div>
    ${data.running?'<button class="note" data-pick="p1"><span data-icon="Clock"></span><span><strong>官网新构建进行中</strong><small>东京 C · 构建 q4</small></span></button>':""}
    <button class="note" data-pick="p1">${icon("CircleCheck")}<span><strong>官网预览已生成</strong><small>东京 C · 构建 q2 · 产物 a1</small></span>${icon("ChevronRight")}</button>`:""}
  ${own&&!opened?previewButton():""}
  <div class="foot">${icon("LockKeyhole")}仅供模拟体验，不会连接真实设备</div>`;
}
function workbench(row,device){
  const pinned=favorites.includes(row.id);
  const primary=row.id==="p1";
  const records=primary ? `<div class="output"><div class="landscape"><i></i><b>野径</b><small>慢下来，往山里走。</small></div>
  <div class="caption">${icon("FileText")} 预览 a1 <span>来自构建 q2</span></div></div>
  <h3>项目位置</h3>
  <div class="lines"><p>${icon("Laptop")} ${esc(device.name)}<span>代码 · 8c24df1</span></p>
  <p>${icon("Server")} 东京 C<span>构建 · 6b037ad</span></p></div>
  <p class="diff">两个登记位置的版本不同</p>
  <h3>任务 t1</h3>
  <ol class="steps"><li>检查 q1 <span>版本已核对</span></li><li>构建 q2 <span>生成预览 a1</span></li><li>测试 q3 <span>已通过</span></li></ol>
  <p class="guard">${icon("LockKeyhole")} 尚未获得部署许可</p>
  ${scope==="all"?traceButton():""}
  ${row.running?'<p class="diff">另有任务 t2 · 东京正在执行构建 q4</p>':""}` :
  `<div class="empty-detail">${thumb(row)}<h3>暂无可见产物</h3><p>登记位置为${esc(device.name)}，项目角色待登记。</p></div>`;
  return `<div class="small-head">${btn("back","返回","ArrowLeft","text reverse")}<button class="text" data-action="favorite" aria-pressed="${pinned}">${icon("Bookmark")}${pinned?"已常用":"设为常用"}</button></div><h2>${label(row)}</h2>
    <p class="description">项目工作台 · ${row.id} · 模拟记录</p>${records}`;
}
function previewButton(){
  return '<div class="preview-link">'+btn("preview","预演移除","Waypoints","text reverse")+'</div>';
}
function impactPanel(data){
  const id=route.impact;
  const name=id==="d1"?data.device.name:id==="C"?"东京 C":"香港 B";
  const back=btn("back","返回","ArrowLeft","text reverse");
  const heading=`<div class="small-head">${back}${eyebrow("模拟预演","Waypoints")}</div>
    <h2>如果${esc(name)}离线</h2>`;
  if(route.revision!==data.revision){
    return heading+`<div class="changed" role="status"><h3>预演已过期</h3>
      <p>东京刚接下了新的模拟构建 q4。请按最新任务重新核对。</p>
      ${btn("recheck","重新预演","Scan")}</div>`;
  }
  const path=id==="B"?`<div class="paths">
    <p>构建 q2 的历史路径</p><div><span>Mac</span><i></i><b>香港 B</b><i></i><span>东京 C</span></div>
    <p>候选路径 · 尚未验证</p><div class="candidate"><span>Mac</span><i></i><b>备用中继</b><i></i><span>东京 C</span></div>
    </div>`:"";
  const items=removalImpact(data,id);
  return heading+`<p class="description">只检查示例中的依赖，不会断开设备。</p>${path}
    <dl class="effects">${items.map(([title,detail])=>`<div><dt>${title}</dt><dd>${detail}</dd></div>`).join("")}</dl>
    ${listing([item("p1","甲客户 · 官网","查看任务和登记位置",glyph("Folder"))])}
    ${data.running?"":btn("extra","模拟东京接到新任务","Plus","secondary")}`;
}
function traceButton(){
  return '<div class="preview-link">'+btn("trace","回放构建 q2 的路径","Waypoints","secondary")+'</div>';
}
function tracePanel(device){
  return `<div class="small-head">${btn("back","返回","ArrowLeft","text reverse")}${eyebrow("模拟回放","Clock")}</div>
    <h2>构建 q2 的路径</h2>
    <p class="description">按上次记录回放，不查询当前连接。设备位置未登记，地图只标出香港至东京这一段。</p>
    <ol class="trace">
      <li data-step="home"><span>发起</span>${esc(device.name)}</li>
      <li data-step="B"><span>中继</span>香港 B</li>
      <li data-step="C"><span>执行</span>东京 C</li>
    </ol>
    <p id="trace-status" role="status"></p>
    ${btn("replay","重新播放","Undo2","secondary")}
    <div class="foot">${icon("FileText")}构建 q2 已生成预览 a1</div>`;
}
function playTrace(animate){
  cancelAnimationFrame(traceFrame);
  if(!route.trace||scope!=="all")return;
  const start=performance.now();
  const skip=!animate||matchMedia("(prefers-reduced-motion: reduce)").matches;
  const steps=inspector.querySelectorAll("[data-step]");
  const messages={home:"由本地设备发起",B:"请求经香港转发",C:"回放完成 · 东京执行构建"};
  let active;
  function tick(now){
    const elapsed=skip?2200:Math.max(0,now-start);
    const id=elapsed<680?"home":elapsed<2200?"B":"C";
    if(id!==active){
      active=id;
      for(const step of steps){
        if(step.dataset.step===id)step.setAttribute("aria-current","step");
        else step.removeAttribute("aria-current");
      }
      $("trace-status").textContent=messages[id];
    }
    if(mode==="3d")stage.trace(id,Math.max(0,(elapsed-680)/1520));
    if(id!=="C")traceFrame=requestAnimationFrame(tick);
  }
  tick(start);
}
function worldPanel(data){
  const {device,items}=data;
  if(route.trace)return tracePanel(device);
  const site=route.site;
  if(site)return `${btn("back","返回","ArrowLeft","text reverse")}<h2>${site==="C"?"东京 C":"香港 B"}</h2>
    ${site==="C"?'<p class="description">负责官网构建 · 模拟记录</p>'+listing(items.filter(p=>p.id==="p1").map(p=>item(p.id,label(p),"构建",thumb(p)))):
    '<p class="description">模拟请求 q2 曾经由这里转发到东京。该记录没有提供当前路径。</p>'}${previewButton()}`;
  return `${eyebrow("设备位置","Globe2")}<h2>我的世界</h2><p class="description">两个登记地点 · 一台设备尚未定位</p>
    ${listing([item("B","香港 B","上次中继 · 模拟路径",glyph("Waypoints")),item("C","东京 C","项目构建",glyph("Server"))])}
    <div class="section-title"><h3>位置未登记</h3></div>
    ${listing([item("home",device.space,placeTypes[device.type]+" · "+device.name,glyph("House"))])}
    ${traceButton()}
    <div class="foot">${icon("Clock")}橙色弧线表示构建 q2 的模拟路径</div>`;
}
function draw(device,trays,animateOpen=false){
  if(!canRender||mode==="list")return;
  try{
    stage.show({name:route.name,items:trays,device,active:route.project,light:sceneLight(),position:route.position,animateOpen});
  }catch(err){
    console.error("Unable to draw the study",err);
    canRender=false;mode="list";stage.clear();render();
  }
}
function render(animateOpen=false){
  cancelAnimationFrame(traceFrame);
  const data=current();
  const {device,items,own}=data;
  const selected=items.find(p=>p.id===route.project);
  if(!route.order)route.order=sortProjects(items,favorites,route.project).sorted.map(p=>p.id);
  const rows=route.order.map(id=>items.find(p=>p.id===id)).filter(Boolean);
  const list=mode==="list";
  const name=route.name;
  const panels={earth:["我的世界","香港 · 东京"],room:[device.space,placeTypes[device.type]+" · 1 台设备"],project:[device.name,rows.length+" 个关联项目"]};
  const [title,subtitle]=panels[name];
  const crumb=(op,text,symbol)=>`<button data-action="${op}">${icon(symbol)}${esc(text)}</button>`;
  const crumbs=own?[crumb("earth","我的世界","Globe2")]:[];
  if(own&&name!=="earth")crumbs.push(crumb("home",device.space,"House"));
  if(name==="project")crumbs.push(crumb("open",device.name,"Box"));
  $("crumbs").innerHTML=crumbs.join(icon("ChevronRight"));
  $("overview").innerHTML=`<h1>${esc(title)}</h1><p>${esc(subtitle)}</p>`;
  $("overview").hidden=list;
  $("stage").hidden=list;
  $("tools").hidden=list;
  $("catalog").hidden=!list;
  $("catalog").innerHTML=list?`<h1>空间清单</h1><p>${canRender?"当前范围的设备与项目":"当前浏览器无法显示三维模型，仍可以查看清单"}</p>${listing(searchRows())}`:"";
  inspector.innerHTML=draft?editForm():own&&route.impact?impactPanel(data):selected?workbench(selected,device):name==="earth"?worldPanel(data):devicePanel(data,rows);
  const light=sceneLight();
  const lightName={day:"晴日",study:"窗光",focus:"暖光",porcelain:"柔光"}[light];
  $("light").innerHTML=icon(daylight?"Sun":"Moon")+lightName;
  $("light").setAttribute("aria-label","当前"+lightName+"，切换至"+(daylight?"场景光照":"晴日"));
  document.body.dataset.light=light;
  document.body.dataset.scene=name;
  for(const b of document.querySelectorAll("[data-mode]")){
    b.setAttribute("aria-pressed",String(b.dataset.mode===mode));
    b.disabled=b.dataset.mode==="3d"&&!canRender;
  }
  hydrate();
  if(draft)editor();
  if(list)stage?.clear();
  else {
    const trays=rows.slice(0,3);
    if(selected&&!trays.includes(selected))trays[2]=selected;
    draw(device,trays,animateOpen);
    if(name==="earth"&&!route.trace)stage.trace(null);
  }
  if(route.trace)playTrace(false);
}
function goRoom(){
  if(views[index-1]?.name==="room"&&!route.project&&route.name==="project")return goBack();
  navigate({name:"room"});
}
function action(which){
  if(which==="find")return search();
  if(which==="cancel")return cancelEdit();
  if(which==="defaults"&&draft){draft={...defaults,version:draft.version};render();return;}
  if(draft)return notify("请先保存或取消布置");
  switch(which){
    case "trace":
      if(scope!=="all")return;
      navigate({name:"earth",trace:true});
      if(mode==="3d")stage.control("reset");
      playTrace(true);break;
    case "replay":
      if(mode==="3d")stage.control("reset");
      playTrace(true);break;
    case "preview":
      if(scope==="all")navigate({name:route.name,site:route.site,impact:route.site??"d1",revision:current().revision});
      break;
    case "extra":case "recheck":
      if(scope!=="all"||!route.impact)return;
      if(which==="extra")extraBuild=true;
      else route.revision=current().revision;
      if(mode==="3d")route.position=stage.position();
      render();inspector.scrollTop=0;inspector.focus();break;
    case "edit":
      remember();draft={...prefs};render();$("space").focus();break;
    case "favorite":
      favorites=favorites.includes(route.project)?favorites.filter(v=>v!==route.project):[...favorites,route.project];
      notify("再次打开设备时应用常用顺序");
      if(mode==="3d")route.position=stage.position();
      render();inspector.querySelector('[data-action="favorite"]').focus();break;
    case "back": goBack();break;
    case "fold":case "home": if(scope==="all")goRoom();break;
    case "open": select("d1");break;
    case "earth": if(scope==="all")navigate({name:"earth"});break;
  }
}
document.addEventListener("click",event=>{
  const button=event.target.closest("button");
  if(!button||button.disabled)return;
  const {action:op,pick,mode:display,camera,close}=button.dataset;
  if(close!==undefined)return closeSearch();
  if(pick)return pick==="home"?goRoom():select(pick);
  if(op)return action(op);
  if(camera)return stage?.control(camera);
  if(button.id==="find")return search();
  if(button.id==="light"||display){
    if(mode==="3d")route.position=stage?.position();
    if(display)mode=display;
    else daylight=!daylight;
    render();
  }
});
$("keyword").addEventListener("input",fillSearch);
$("keyword").addEventListener("keydown",event=>{
  if(event.key==="Enter"&&!event.isComposing)$("hits").querySelector("button")?.click();
});
dialog.addEventListener("cancel",e=>{e.preventDefault();closeSearch();});
$("scope").addEventListener("change",e=>{
  if(dialog.open)closeSearch();
  scope=e.target.value;epoch++;extraBuild=false;
  stage?.clear();favorites=[];index=0;draft=null;searchReturn=null;
  $("status").textContent="";inspector.scrollTop=0;
  route={name:scope==="all"?"room":"project"};
  views=[route];scrollTo(0,0);$("catalog").scrollTop=0;
  history.replaceState({epoch,index},"");render();
});
document.addEventListener("keydown",event=>{
  if(event.isComposing)return;
  if(dialog.open){
    if(event.key==="Escape"){event.preventDefault();closeSearch();}
    return;
  }
  if(event.key==="Escape"){event.preventDefault();goBack();return;}
  if(event.target.matches("input,select,textarea")||event.ctrlKey||event.altKey||event.metaKey)return;
  if(event.key==="/"){event.preventDefault();search();}
});
render();
