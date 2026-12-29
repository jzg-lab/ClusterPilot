import {createElement,Settings,MessageSquare,RefreshCw,Network,Box,List,Eye,ChevronDown,
  GitBranch,Rotate3d,Plus,Minus,Scan,Search,ChevronLeft,Pencil,Server,Monitor,Activity,ScanLine,X,ShieldCheck} from "lucide";
import {topology,pathNames,isDesktop} from "./topology.js";
import {previewSnapshot} from "./demo.js";
import {readMessages,drawWindows} from "./record_states.js";
import {projectPanel} from "./projects.js";
import {adminReceipt,chatRequest} from "./chat-request.js";
import {demoImpact} from "./impact.js";
import {peerView,drawReceipts,matched} from "./history.js";
import {bytes,processor,reasons,currentCapacity,previewMatches} from "./capacity.js";

const demo=__PREVIEW__;
const byId=id=>document.getElementById(id);
const iconNames={branch:GitBranch,settings:Settings,message:MessageSquare,refresh:RefreshCw,network:Network,box:Box,list:List,
  eye:Eye,down:ChevronDown,rotate:Rotate3d,plus:Plus,minus:Minus,focus:Scan,search:Search,left:ChevronLeft,
  edit:Pencil,server:Server,desktop:Monitor,activity:Activity,scan:ScanLine,close:X};
function icon(name){
  const el=createElement(iconNames[name]);
  el.setAttribute("aria-hidden","true");
  return el;
}
for(const el of document.querySelectorAll("[data-icon]"))el.replaceWith(icon(el.dataset.icon));
function element(tag,className,text){
  const el=document.createElement(tag);
  el.className=className;
  if(text)el.textContent=text;
  return el;
}
const token=__DOMAIN__||demo?null:location.hash.slice(1)||sessionStorage.getItem("owner");
if(!__DOMAIN__&&!demo&&location.hash){
  sessionStorage.setItem("owner",token);
  history.replaceState(null,"",location.pathname+location.search);
}
if(__DOMAIN__){
  if(location.hash)history.replaceState(null,"",location.pathname+location.search);
  const access=element("a","access-link");
  access.href="/access";
  access.title="登录与设备";
  access.setAttribute("aria-label",access.title);
  const shield=createElement(ShieldCheck);
  shield.setAttribute("aria-hidden","true");
  access.append(shield,element("span","",access.title));
  const out=element("button","subtle","退出");
  out.id="logout";
  out.title="退出并取消对此浏览器的信任";
  out.onclick=async()=>{
    out.disabled=true;
    try{
      const answer=await fetch("/logout",{method:"POST",headers:{"Content-Type":"application/json"},
        body:"{}",signal:AbortSignal.timeout(10000)});
      if(!answer.ok)throw new Error();
      location.replace("/");
    }catch{
      out.disabled=false;
      notice("退出未确认，请检查连接后重试。");
    }
  };
  document.querySelector("header nav").append(access,out);
  window.addEventListener("pageshow",event=>{if(event.persisted)location.reload()});
}
async function api(name,data={}){
  if(demo)throw new Error("预览模式不连接实际设备。");
  let response;
  try{
    response=await fetch("/api/"+name,{
      method:"POST",headers:__DOMAIN__?{"Content-Type":"application/json"}:{"Content-Type":"application/json",Authorization:"Bearer "+token},
      body:JSON.stringify(data),signal:AbortSignal.timeout(name==="test"?65000:16000)
    });
  }catch{throw new Error("未收到 A 的回复，请检查管理连接。")}
  if(__DOMAIN__&&response.status===401){location.replace("/");throw new Error("请重新登录。")}
  const result=await response.json();
  if(!response.ok)throw new Error(result.error||"请求失败，请重试。");
  return result;
}
let directory,selectedID,sourceID="A",names={},agent="management",devices=new Map();
let initialDevice=__DOMAIN__?new URLSearchParams(location.search).get("node"):null;
let snapshot,view=matchMedia("(max-width:640px)").matches?"list":"map";
let inventoryFresh=false,queryNode,syncing=false,graphTimer,pendingSync=false,previewVersion;
const pendingResults=new Map();
const sampling=new Map(),sampleErrors=new Map(),lastAttempt=new Map();
const resourceGrant=n=>n?.resource_agents?.includes(agent);
const freshResources=n=>inventoryFresh&&resourceGrant(n)?currentCapacity(n,sourceID,agent,demo?snapshot.at*1000:Date.now()):null;
const drawer=byId("drawer");
const narrow=matchMedia("(max-width:900px)");
const nodeName=id=>Object.hasOwn(names,id)?names[id]:id;
const localTime=(value,short=false)=>{
  if(!value)return "未知";
  const d=new Date(typeof value==="number"?value*1000:value);
  return Number.isNaN(d.valueOf())?"未知":short?d.toLocaleTimeString("zh-CN",{hour12:false}):d.toLocaleString("zh-CN",{hour12:false});
};
const errors={
  ...readMessages,
  unreachable:"未收到主机名服务的有效回复", forbidden:"读取请求被拒绝", node_error:"目标未返回有效结果",
  node_identity_error:"无法核实目标服务身份",service_identity_error:"目标拒绝了调用身份",unauthenticated:"未通过身份验证",
  audit_unavailable:"本机未能保存操作记录"
};
const describeFailure=row=>({
  name_resolution:"来源没有解析出目标的私网名称",
  transport_timeout:"未在时限内收到主机名服务的有效回复",
  incomplete_response:"目标连接已建立，回复未完整返回",
  tls_identity:errors.node_identity_error
})[row.failure_phase]||errors[row.result]||"查询失败";
const canQuery=node=>node?.agents.includes(agent);
const currentLink=node=>inventoryFresh&&pathNames[node.link]?node.link:"unknown";
const agentLabel=()=>agent==="management"?"管理员":agent;
const graphic=topology({select,fallback:text=>{setView("map");notice(text)}});
function notice(message=""){
  byId("notice").hidden=!message;
  byId("notice").textContent=message;
}
const reducedMotion=matchMedia("(prefers-reduced-motion: reduce)");
function reveal(element) {
  if(reducedMotion.matches)return;
  element.animate([{opacity:.38,transform:"translateY(6px)"},{opacity:1,transform:"none"}],
    {duration:230,easing:"ease-out"});
}
function setView(value){
  const changed=view!==value;
  view=value;
  for(const b of document.querySelectorAll("[data-view]"))b.setAttribute("aria-pressed",String(value===b.dataset.view));
  document.querySelector(".canvas").classList.toggle("list",value==="list");
  renderGraph();
  if(changed)reveal(byId(value==="list"?"directory":"stage"));
}
for(const b of document.querySelectorAll("[data-view]"))b.onclick=()=>setView(b.dataset.view);
function select(id){
  if(id===sourceID){
    if(demo){notice("这是当前观察来源。可在上方切换模拟来源。");return}
    if(sourceID==="A")openModel();
    else notice("这里只能核对已汇总的历史记录，不能使用该来源发起新调用。");
    return;
  }
  if(!devices.has(id))return;
  if(selectedID!==id&&!narrow.matches)reveal(byId("detail"));
  selectedID=id;
  if(__DOMAIN__&&document.body.hasAttribute("data-cognition")&&sourceID==="A"){
    document.querySelector(".globe-link").href="/?device="+encodeURIComponent(id);
    document.querySelector(".graph-link").href="/?view=cognition&device="+encodeURIComponent(id);
  }
  byId("rename-form").hidden=true;
  byId("rename-status").textContent="";
  byId("query-status").textContent="";
  if(narrow.matches)byId("inspector").classList.add("open");
  renderGraph();
  detail();
  if(narrow.matches)byId("cp-back").focus();
}
byId("cp-back").onclick=()=>{
  byId("inspector").classList.remove("open");
  graphic.invalidate();
  renderGraph();
  const button=[...document.querySelectorAll("button[data-device]")].find(b=>b.dataset.device===selectedID&&b.offsetWidth);
  (button||byId("filter")).focus();
};
narrow.onchange=()=>byId("inspector").classList.remove("open");
const sizeObserver=new ResizeObserver(()=>{graphic.invalidate();renderGraph()});
sizeObserver.observe(byId("stage"));
let tableKey;
function renderGraph(){
  const filter=byId("filter").value.trim().toLowerCase();
  const rows=[...devices.values()].filter(n=>[n.id,nodeName(n.id),n.private_host,n.location].some(v=>v?.toLowerCase().includes(filter)));
  const metric=byId("metric");
  byId("metric-label").hidden=view==="list"||(!demo&&sourceID!=="A");
  const caption=n=>{
    if(metric.value==="path"||byId("metric-label").hidden)return;
    const c=freshResources(n);
    if(!inventoryFresh)return "未知";
    if(!resourceGrant(n))return "未授权";
    if(!c)return sampling.has(n.id)?"采集中":"无有效采样";
    return metric.value==="cpu"?c.cpu_threads+" 线程":bytes(c[metric.value+"_available_bytes"]);
  };
  const items=[{id:sourceID,label:nodeName(sourceID),kind:"server",link:"source"},
    ...rows.map(n=>({id:n.id,label:nodeName(n.id),kind:n.kind,link:currentLink(n),metric:caption(n)}))];
  graphic.draw(view,snapshot?items:[],selectedID);
  byId("total").textContent=String(rows.length);
  const historical=!demo&&sourceID!=="A";
  byId("directory").classList.toggle("historical",historical);
  byId("history-columns").hidden=!historical;
  byId("live-columns").hidden=historical;
  const key=JSON.stringify([rows,agent,items,selectedID,inventoryFresh,rows.map(n=>[!!freshResources(n),sampling.has(n.id),sampleErrors.has(n.id)])]);
  if(key===tableKey)return;
  tableKey=key;
  const oldFocus=byId("rows").contains(document.activeElement)?document.activeElement.dataset.device:null;
  const buttons=rows.map(n=>{
    const b=element("button","row");
    b.dataset.device=n.id;
    b.setAttribute("aria-pressed",selectedID===n.id);
    b.onclick=()=>select(n.id);
    const name=element("span","name");
    name.append(icon(isDesktop(n.kind)?"desktop":"server"),document.createTextNode(nodeName(n.id)));
    if(n.receipts){
      const count=n.receipts.filter(matched).length;
      b.append(name,element("span","",localTime(n.receipts[0].recorded_at,true)),element("span","good",String(count)),
        element("span",count===n.receipts.length?"dim":"warn",String(n.receipts.length-count)));
      return b;
    }
    const link=currentLink(n);
    const latest=n.latest;
    const ok=latest?.result==="ok";
    const c=freshResources(n);
    const tag=!resourceGrant(n)?"未授权":!inventoryFresh?"未知":sampling.has(n.id)?"采集中":
      sampleErrors.has(n.id)?"失败":n.capacity?.result==="ok"?"已过期":n.capacity?"未取得":"待采样";
    b.append(name,element("span","status "+(link==="direct"?"good":"dim"),pathNames[link]),
      element("span",c?"":"dim",c?bytes(c.memory_available_bytes):tag),
      element("span",c?"":"dim",c?bytes(c.disk_available_bytes):"—"),
      element("span","last-query "+(!canQuery(n)?"warn":ok?"good":latest?"bad":"dim"),!canQuery(n)?"未授权":ok?"成功":latest?"失败":"未查询"));
    return b;
  });
  byId("rows").replaceChildren(...(buttons.length?buttons:[element("p","muted",filter?"没有匹配的设备":snapshot?"此来源暂无已登记的目标设备":"尚未取得设备目录")]));
  if(oldFocus)buttons.find(b=>b.dataset.device===oldFocus)?.focus({preventScroll:true});
}
byId("filter").oninput=renderGraph;
byId("metric").onchange=renderGraph;
function fact(title,value,tone=""){
  const row=element("div","fact");
  row.append(element("span","",title),element("strong",tone,value));
  return row;
}
function drawCapacity(n){
  const button=byId("sample"),body=byId("capacity"),state=byId("capacity-state");
  const row=n.capacity,c=freshResources(n);
  button.disabled=!inventoryFresh||demo||!resourceGrant(n)||sampling.has(n.id);
  const problem=sampleErrors.get(n.id)||reasons[row?.result];
  state.textContent=!inventoryFresh?"目录未更新，请恢复连接。":!resourceGrant(n)?"未配置资源读取权限。":
    sampling.has(n.id)?"正在采样…":problem||(!c?(row?"暂无有效样本，请重新采样。":"等待首次采样。"):
    (demo?"模拟采样 ":"采样于 ")+localTime(row.sampled_at,true)+" · GPU 未采集");
  const key=JSON.stringify([n.id,c,row?.request_id]);
  if(key===body.dataset.key)return;
  body.dataset.key=key;
  body.replaceChildren();
  if(!c)return;
  body.append(element("span","cpu",processor(c)));
  for(const [label,kind] of [["可用内存","memory"],["可用根盘","disk"]]){
    const available=c[kind+"_available_bytes"],total=c[kind+"_total_bytes"];
    const line=element("div","meter");
    const bar=element("div","track");
    bar.setAttribute("aria-hidden","true");
    const fill=element("div","");
    fill.style.width=Math.min(100,100*available/total)+"%";
    bar.append(fill);
    line.append(fact(label,bytes(available)+" / "+bytes(total)),bar);
    body.append(line);
  }
  const receipt=element("details","sample-record");
  receipt.append(element("summary","","资源请求记录"),element("code","",row.request_id));
  body.append(receipt);
}
function sampleNode(id){
  if(sampling.has(id))return sampling.get(id);
  if(demo||!inventoryFresh||sourceID!=="A"||agent!=="management"||!resourceGrant(devices.get(id)))return;
  sampleErrors.delete(id);
  lastAttempt.set(id,Date.now());
  const task=api("resources",{node:id}).then(r=>{
    const node=devices.get(id);
    if(!node||sourceID!=="A"||agent!=="management"||!resourceGrant(node))return;
    if(r.node!==id||!r.request_id)throw new Error(errors[r.error]||"缺少采样记录。");
    node.capacity={...r,agent,source:sourceID,action:"resources",result:r.error||"ok",at:new Date().toISOString()};
    if(r.error)sampleErrors.set(id,reasons[r.error]||"采样失败，请重试。");
  }).catch(err=>sampleErrors.set(id,err.message)).finally(()=>{
    sampling.delete(id);detail();renderGraph();
  });
  sampling.set(id,task);
  detail();renderGraph();
  return task;
}
function refreshCapacity(){
  // Keep a newly opened directory inexpensive even with hundreds of joined devices.
  const rows=[...devices.values()].filter(resourceGrant);
  const visible=rows.length<=12?rows:rows.filter(n=>n.id===selectedID);
  for(const n of visible){
    if(sampling.size>=3)break;
    const at=Date.parse(n.capacity?.at)||0;
    const since=Date.now()-Math.max(at,lastAttempt.get(n.id)||0);
    if(since>=90000||since< -10000)sampleNode(n.id);
  }
}
byId("sample").onclick=()=>sampleNode(selectedID);
let comparison=0;
function resetComparison(){
  comparison++;
  byId("matches").replaceChildren();
  byId("compare-status").textContent="";
  byId("compare-run").disabled=false;
}
byId("requirements").oninput=resetComparison;
byId("compare-open").onclick=()=>{
  resetComparison();
  openPanel("compare","按需求选机");
  byId("requirements").requestSubmit();
};
byId("requirements").onsubmit=async event=>{
  event.preventDefault();
  resetComparison();
  const ticket=comparison,params=Object.fromEntries([...new FormData(event.target)].filter(([,v])=>v));
  byId("compare-run").disabled=true;
  const status=byId("compare-status");
  status.textContent="正在核对容量…";
  try{
    const entries=[...devices.values()].filter(resourceGrant);
    if(!demo&&entries.length<=12){
      const missing=entries.filter(n=>!freshResources(n)||sampleErrors.has(n.id));
      for(let i=0;i<missing.length;i+=3){
        if(ticket!==comparison||!drawer.open)return;
        await Promise.all(missing.slice(i,i+3).map(n=>sampleNode(n.id)));
      }
    }
    const response=demo?{source:sourceID,agent,nodes:previewMatches(entries,params)}:await api("candidates",params);
    if(ticket!==comparison)return;
    if(!inventoryFresh||response.source!==sourceID||response.agent!==agent||!Array.isArray(response.nodes))throw new Error("未取得可用的设备样本，请刷新重试。");
    const rows=response.nodes.filter(r=>resourceGrant(devices.get(r.node)));
    const fits=rows.filter(r=>r.reason==="fits").length;
    status.textContent=(demo?"模拟比较 · ":"")+fits+" / "+rows.length+" 台符合条件，样本有效期 2 分钟。";
    for(const r of rows){
      const button=element("button","match");
      const c=r.resources;
      button.append(element("strong","",nodeName(r.node)),element("span",r.reason==="fits"?"good":"warn",reasons[r.reason]||"无法核实"));
      if(c)button.append(element("small","",processor(c)),element("small","","可用内存 "+bytes(c.memory_available_bytes)+" · 磁盘 "+bytes(c.disk_available_bytes)+" · "+localTime(r.sampled_at,true)));
      button.onclick=()=>{drawer.close();byId("filter").value="";select(r.node)};
      byId("matches").append(button);
    }
    if(!demo)setTimeout(()=>{if(comparison===ticket){resetComparison();status.textContent="比较结果已过期，请重新比较。"}},Math.max(0,Math.min(120000,...rows.filter(r=>r.sampled_at).map(r=>Date.parse(r.sampled_at)+120000-Date.now()))));
  }catch(err){if(ticket===comparison)status.textContent=err.message}
  finally{if(ticket===comparison)byId("compare-run").disabled=false}
};
function detail(){
  const historical=!demo&&sourceID!=="A";
  byId("compare-open").disabled=!inventoryFresh||![...devices.values()].some(resourceGrant);
  byId("live-panel").hidden=historical;
  byId("rename-open").hidden=historical;
  byId("peer-panel").hidden=!historical;
  if(historical){
    byId("query").disabled=true;
    byId("sample").disabled=true;
  }else if(byId("peer-records").dataset.key){
    byId("peer-records").replaceChildren();
    delete byId("peer-records").dataset.key;
  }
  const n=devices.get(selectedID);
  byId("detail").hidden=!n;
  byId("empty-detail").hidden=!!n;
  if(!n)return;
  projects.detail(n.id);
  if(__DOMAIN__){
    const settings=byId("service-settings");
    settings.hidden=historical||!inventoryFresh||snapshot.service_check!==n.id&&!snapshot.service_checks?.includes(n.id);
    settings.onclick=()=>location.assign("/?device="+encodeURIComponent(n.id)+"&settings=services");
  }
  drawWindows(byId("read-windows"),n,{element,localTime,nodeName,demo,
    now:demo?snapshot.at:Math.floor(Date.now()/1000),fresh:inventoryFresh});
  const link=currentLink(n);
  byId("type-icon").replaceChildren(icon(isDesktop(n.kind)?"desktop":"server"));
  byId("detail-name").textContent=nodeName(n.id);
  byId("detail-id").textContent=[isDesktop(n.kind)?"电脑":n.kind==="server"?"服务器":"成员设备",n.location,"ID "+n.id].filter(Boolean).join("  ·  ");
  if(historical){
    byId("facts").replaceChildren(fact("发起身份",sourceID+" / "+agent),
      fact("汇总时间",localTime(snapshot.peer_history.generated_at)),fact("当前路径","未知"));
    drawReceipts(byId("peer-records"),n,localTime,element);
    return;
  }
  byId("facts").replaceChildren(
    fact("私网名称",n.private_host||"未登记"),
    fact("观察来源",nodeName(sourceID)),
    fact("网络路径",pathNames[link],link),
    fact("路径采集",!inventoryFresh?"上次 "+localTime(snapshot.observed_at,true):
      snapshot.observed_at?localTime(snapshot.observed_at,true):"无有效观察")
  );
  const allowed=canQuery(n);
  drawCapacity(n);
  const grant=byId("grant");
  grant.className="badge "+(allowed&&inventoryFresh?"good":"warn");
  grant.textContent=!inventoryFresh?"上次配置":allowed?"已配置授权":"未授权";
  byId("grant-info").textContent=!inventoryFresh?"目录暂时不可用。恢复连接后再确认授权。":
    allowed?(demo?"模拟授权，仅供查看。实际调用时由目标服务核验身份。":`${agentLabel()} 可发起查询，目标服务仍会核验身份。`):
    `请设备所有者为 ${sourceID} 上的 ${agentLabel()} 单独授予读取 ${n.id} 主机名的权限。`;
  byId("query").disabled=!inventoryFresh||!!queryNode||!allowed||demo||sourceID!=="A"||agent!=="management";
  byId("rename-open").disabled=!inventoryFresh||demo;
  const last=n.latest;
  const accessible=last?.agent===agent&&last?.source===sourceID;
  byId("ask").hidden=!accessible||!last.request_id||sourceID!=="A"||agent!=="management";
  byId("result-at").textContent=last?localTime(last.at||last.sampled_at,true):"";
  const result=byId("result");
  if(!last){
    delete result.dataset.key;
    delete result.dataset.request;
    result.replaceChildren(element("span","dim",allowed?"还未验证这项服务。":"尚无调用记录。"));
    return;
  }
  const ok=last.result==="ok";
  const content=[element("span",ok?"good":"bad",ok?"查询成功":describeFailure(last))];
  if(ok)content.push(element("code","",last.hostname));
  const stamp=ok?last.sampled_at:n.last_success;
  content.push(element("span","",stamp?(ok?"采样于 ":"上次成功 ")+localTime(stamp):"没有成功记录"));
  const details=element("details","");
  details.open=result.dataset.request===last.request_id&&Boolean(result.querySelector("details")?.open);
  details.append(element("summary","","查看请求记录"),element("div","",`${last.source||sourceID} · ${last.agent||"未知身份"} → ${n.id}`));
  if(last.request_id){
    const field=element("input","");
    field.setAttribute("aria-label","请求编号");
    field.readOnly=true;
    field.value=last.request_id;
    field.onclick=()=>field.select();
    details.append(field);
  }
  result.dataset.request=last.request_id;
  if(result.dataset.key!==JSON.stringify([last,n.last_success,n.id])){
    result.replaceChildren(...content,details);
    result.dataset.key=JSON.stringify([last,n.last_success,n.id]);
  }
}
function applySnapshot(r){
  if(!r||!Array.isArray(r.nodes))throw new Error("设备目录格式无效。");
  if(previewVersion && previewVersion!==impactKey(r))invalidatePreview();
  snapshot=r;
  names=r.names||{};
  sourceID=r.source||"A";
  agent=r.agent||"management";
  devices=new Map(r.nodes.map(n=>{
    const reply=pendingResults.get(n.id);
    if(reply && reply.source===sourceID && reply.agent===agent && canQuery(n)){
      if(n.latest?.request_id===reply.request_id||Date.parse(n.latest?.at)>Date.parse(reply.at)){
        pendingResults.delete(n.id);
      }else{
        n.latest=reply;
        if(reply.sampled_at)n.last_success=reply.sampled_at;
      }
    }
    return [n.id,n];
  }));
  if(referenceTarget){
    const {node,project}=referenceTarget;
    const entry=devices.get(node);
    const visible=entry&&sourceID==="A"&&agent==="management"&&
      (project?entry.projects?.some(p=>p.project===project&&p.node===node):canQuery(entry));
    if(!visible)clearReference();
  }
  if(!devices.has(selectedID)){
    selectedID=r.nodes.find(n=>n.latest?.result&&n.latest.result!=="ok")?.id??r.nodes[0]?.id;
    byId("rename-form").hidden=true;
    byId("query-status").textContent="";
  }
  const choices=demo||r.peer_history?["A","B"]:["A"];
  const choiceKey=JSON.stringify([choices,names,agent]);
  if(byId("source").dataset.key!==choiceKey){
    byId("source").replaceChildren(...choices.map(id=>new Option(nodeName(id)+" · "+(id==="A"?"管理员":demo?"build":"observer · 历史"),id)));
    byId("source").dataset.key=choiceKey;
  }
  byId("source").value=sourceID;
  byId("source").disabled=choices.length===1||!!queryNode;
  inventoryFresh=true;
  if(initialDevice){
    const target=initialDevice;
    initialDevice=null;
    if(devices.has(target))select(target);
  }
  projects.update(snapshot);
  byId("map-status").textContent=`${r.nodes.length} 台目标设备　·　${r.nodes.filter(canQuery).length} 台配置读取授权　·　${demo?"模拟快照":"目录同步 "+localTime(r.at,true)}`;
  byId("snapshot").textContent=r.observed_at?"路径采集 "+localTime(r.observed_at,true):"没有有效的路径快照";
  renderGraph();
  detail();
  if(!demo&&sourceID!=="A"){
    byId("map-status").textContent="历史核对 · "+r.peer_history.rows.length+" 条记录 · 只读";
    byId("snapshot").textContent="最近汇总 "+localTime(r.peer_history.generated_at);
  }else if(!demo&&!document.hidden)refreshCapacity();
}
async function syncMap(){
  if(syncing){pendingSync=true;return}
  syncing=true;
  clearTimeout(graphTimer);
  try{
    const r=demo?previewSnapshot(sourceID):await api("inventory");
    if(!demo){
      if(r.source!=="A"||r.agent!=="management")throw new Error("管理机返回的来源或主体不匹配。");
      directory=r;
      if(__DOMAIN__&&document.body.hasAttribute("data-cognition")){
        if(!r.admin)receipt.clear();
        else if(byId("chat-services").hidden&&drawer.open&&!byId("chat").hidden)receipt.read();
        byId("chat-services").hidden=!r.admin;
        byId("chat-pairing").hidden=!r.pairing;
      }
      if(sourceID!=="A"&&!r.peer_history){
        clearReference();
        notice("已无可用的历史记录，已返回 A 的目录。");
      }
    }
    applySnapshot(!demo&&sourceID!=="A"&&r.peer_history?peerView(r):r);
    if(byId("notice").dataset.reason==="network"){notice();byId("notice").dataset.reason=""}
  }catch(err){
    inventoryFresh=false;
    projects.update(null);
    byId("source").disabled=true;
    resetComparison();
    invalidatePreview();
    byId("notice").dataset.reason="network";
    notice(err.message+(snapshot?" 以下为上次目录，当前连接未知。":""));
    byId("map-status").textContent=snapshot?"上次同步 "+localTime(snapshot.at):"设备目录不可用";
    byId("snapshot").textContent="当前路径未知";
    renderGraph();
    detail();
  }finally{
    syncing=false;
    if(pendingSync){pendingSync=false;syncMap()}
    else if(!document.hidden&&!demo)graphTimer=setTimeout(syncMap,5000);
  }
}
byId("source").onchange=()=>{
  if(!inventoryFresh||queryNode||(!demo&&!directory?.peer_history))return;
  sourceID=byId("source").value;
  selectedID=undefined;
  byId("filter").value="";
  clearReference();
  resetComparison();
  notice();
  if(demo)syncMap();
  else applySnapshot(sourceID==="A"?directory:peerView(directory));
};
byId("refresh").onclick=syncMap;
document.addEventListener("visibilitychange",()=>{
  if(document.hidden)clearTimeout(graphTimer);
  else if(!demo){
    syncMap();
    if(drawer.open&&!byId("chat").hidden&&!byId("chat-services").hidden)receipt.read();
  }
});
byId("query").onclick=async()=>{
  const node=selectedID;
  if(queryNode||!inventoryFresh||!canQuery(devices.get(node))||demo||sourceID!=="A")return;
  queryNode=node;
  byId("source").disabled=true;
  detail();
  byId("query-status").textContent="正在查询…";
  try{
    const r=await api("hostname",{node});
    const n=devices.get(node);
    if(n&&r.request_id){
      n.latest={...r,agent,source:sourceID,result:r.error||"ok",action:"hostname",at:r.sampled_at||new Date().toISOString()};
      pendingResults.set(node,n.latest);
      if(r.sampled_at)n.last_success=r.sampled_at;
      if(selectedID===node)byId("query-status").textContent="";
      renderGraph();
    }else if(selectedID===node)byId("query-status").textContent=errors[r.error]||"没有取得请求记录。";
  }catch(err){if(selectedID===node)byId("query-status").textContent=err.message}
  finally{queryNode=null;byId("source").disabled=!inventoryFresh||!directory?.peer_history;detail();syncMap()}
};
byId("rename-open").onclick=()=>{
  byId("rename-form").hidden=false;
  byId("device-name").value=nodeName(selectedID);
  byId("device-name").focus();
};
byId("cancel-rename").onclick=()=>{byId("rename-form").hidden=true;byId("rename-open").focus()};
byId("rename-form").onsubmit=async event=>{
  event.preventDefault();
  const node=selectedID;
  byId("rename-save").disabled=true;
  try{
    names=await api("names",{node,name:byId("device-name").value});
    if(selectedID===node)byId("cancel-rename").click();
    detail();renderGraph();syncMap();
  }catch(err){if(selectedID===node)byId("rename-status").textContent=err.message}
  finally{byId("rename-save").disabled=false}
};
const panelStack=[];
const panelBack=byId("drawer-back");
function openPanel(id,title,returning=false){
  if(!drawer.open)panelStack.length=0;
  const previous=drawer.querySelector(":scope > section:not([hidden])");
  if(!returning&&drawer.open&&previous&&previous.id!==id){
    panelStack.push({id:previous.id,title:byId("dialog-title").textContent,scroll:drawer.scrollTop,focus:document.activeElement});
  }
  for(const panel of drawer.querySelectorAll(":scope > section"))panel.hidden=panel.id!==id;
  byId("dialog-title").textContent=title;
  panelBack.hidden=!panelStack.length;
  if(panelStack.length)panelBack.title="返回"+panelStack.at(-1).title;
  if(!drawer.open)drawer.showModal();
  drawer.scrollTop=0;
  if(id!=="chat"){
    clearTimeout(chatTimer);
    ++chatVersion;
  }
  if(id!=="chat"&&!returning)byId("close").focus({preventScroll:true});
}
let modelVisit=0;
function leaveModel(){
  ++modelVisit;
  byId("key").value="";
  ticket=null;
  byId("save").disabled=true;
}
function previousPanel(){
  const previous=panelStack.pop();
  if(!previous)return;
  if(!byId("model-panel").hidden)leaveModel();
  openPanel(previous.id,previous.title,true);
  if(previous.id==="chat"&&!demo)refreshChat();
  const focus=previous.focus;
  (focus?.isConnected && !focus.disabled ? focus : byId("close")).focus({preventScroll:true});
  drawer.scrollTop=previous.scroll;
}
panelBack.onclick=previousPanel;
drawer.oncancel=event=>{
  if(panelStack.length) {event.preventDefault();previousPanel();}
};
byId("close").onclick=()=>drawer.close();
drawer.onclose=()=>{
  if(drawer.open)return;
  clearTimeout(chatTimer);++chatVersion;previewVersion=null;panelStack.length=0;leaveModel();
};
function impactKey(r){
  return JSON.stringify([r.source,r.nodes.map(n=>[n.id,n.link,n.agents,n.latest?.request_id,n.projects]).sort(),Boolean(r.observed_at)]);
}
function invalidatePreview(){
  if(!previewVersion)return;
  byId("impact").replaceChildren(element("strong","warn","原预演已过期"),element("p","","请关闭窗口并使用新目录重新预演。"));
  previewVersion=null;
}
byId("preview").onclick=()=>{
  const n=devices.get(selectedID);
  if(!n||n.receipts)return;
  previewVersion=impactKey(snapshot);
  const section=byId("impact");
  const item=(title,content)=>{
    const article=element("article","");
    article.append(element("h4","",title),element("p","",content));
    return article;
  };
  section.replaceChildren(
    element("strong","warn","暂缓移除 · 依赖尚未核实"),
    element("p","muted",`只读预演，依据 ${localTime(snapshot.at)} 的${demo?"模拟":inventoryFresh?"":"历史"}目录。不会修改任何设备。`),
    item("这台设备提供的服务",`移除后无法再查询 ${n.id} 本机的主机名${resourceGrant(n)?"和资源":""}。`),
    ...projects.impact(n.id).map(([title,text])=>item(title,text)),
    ...(demo&&demoImpact(sourceID,n.id)||[
      ["其他设备的连接","仅凭当前来源的邻居表，无法排除其他成员依赖这台机器进行发现、中继或身份确认。"],
      ["任务与数据","尚无完整的任务、存储与副本清单。请先核对未完成的任务、唯一资料和替代服务容量。"],
      ["下一步","先验证备用路径和已登记成员重启后的连接，再决定是否安排退网。"]
    ]).map(([title,text])=>item(title,text))
  );
  openPanel("impact","预演移除 "+nodeName(n.id));
};
let ticket;
let savedModel;
function updateKeyField() {
  const keep = savedModel?.hasSavedKey && byId("endpoint").value.trim() === savedModel.endpoint;
  byId("key").required = !keep;
  byId("key").placeholder = keep ? "已保存 · 留空沿用，输入可更换" : "输入此 API 地址的密钥";
}
function current(result) {
  savedModel = result;
  byId("active").textContent = result.hasSavedKey ? "正在使用 " + result.model + " · 密钥已保存在中控 A" :
    result.model ? "当前默认模型 · " + result.model : "尚未配置默认模型";
  byId("model").value = result.model || "";
  byId("endpoint").value = result.endpoint || "";
  updateKeyField();
  byId("feedback").textContent = result.hasSavedKey ? "可直接测试当前连接，也可以返回和管理员对话。" : "先测试连接，成功后可保存并启用。";
  byId("model-fields").disabled = false;
}
function openModel(){
  if(demo){notice("预览模式不连接模型，也不会写入配置。");return}
  openPanel("model-panel","管理员 · 模型配置");
  if(!savedModel)api("status").then(current).catch(err=>{
    byId("active").textContent=err.message;
    byId("feedback").textContent="读取配置失败，请从专用入口重新打开。";
  });
}
byId("config-open").onclick=openModel;
const form = byId("config");
form.oninput = () => { updateKeyField(); ticket = null; byId("save").disabled = true; };
async function submit(save) {
  if (!form.reportValidity()) return;
  const visit=modelVisit;
  const data = {endpoint: byId("endpoint").value.trim(), model: byId("model").value.trim(), key: byId("key").value.trim()};
  for (const field of form.elements) field.disabled = true;
  byId("feedback").textContent = save ? "正在写入 A 上的模型配置…" : "A 正在请求所选模型…";
  try {
    if (save) {
      current(await api("save", {...data, ticket}));
      byId("key").value = "";
      ticket = null;
      byId("feedback").textContent = "已保存。下一次与管理员对话将使用此模型。";
    } else {
      const tested = await api("test", data);
      if(visit!==modelVisit)return;
      const unchanged = savedModel?.hasSavedKey && !data.key && data.endpoint === savedModel.endpoint && data.model === savedModel.model;
      ticket = unchanged ? null : tested;
      byId("feedback").textContent = unchanged ? "连接成功。A 使用已保存的密钥收到了模型回复。" : "连接成功，已收到模型回复。可以保存并启用。";
    }
  } catch (err) {
    ticket = null;
    byId("feedback").textContent = err.message;
  } finally {
    for (const field of form.elements) field.disabled = false;
    byId("save").disabled = !ticket;
  }
}
form.onsubmit = e => { e.preventDefault(); submit(false); };
byId("save").onclick = () => submit(true);

const chatInput = byId("chat-input");
const chatSend = byId("chat-send");
const chatStatus = byId("chat-status");
const receipt = adminReceipt(api,byId("chat-receipt"));
let chatTimer, chatVersion = 0, lastHistory, sending = false, retry, separateSelection;
function renderChat(turns) {
  const key = JSON.stringify(turns);
  if (key === lastHistory) return;
  if (lastHistory && turns.length && turns.at(-1).state!=="working" && !byId("chat-services").hidden)
    receipt.read();
  const log = byId("chat-log");
  const atBottom = log.scrollHeight - log.scrollTop - log.clientHeight < 48;
  const fragment = document.createDocumentFragment();
  function bubble(label, content, style) {
    const item = document.createElement("div");
    item.className = "bubble " + style;
    const who = document.createElement("small");
    who.textContent = label;
    const words = document.createElement("p");
    words.textContent = content;
    item.append(who, words);
    fragment.append(item);
  }
  for (const turn of turns) {
    bubble(turn.selection ? "你 · 引用 "+turn.selection : "你", turn.prompt, "mine");
    bubble("管理员", turn.state === "working" ? "正在中控执行…" : turn.reply, turn.state === "error" ? "bad" : "");
  }
  log.replaceChildren(fragment);
  if (atBottom) log.scrollTop = log.scrollHeight;
  lastHistory = key;
}
async function refreshChat() {
  clearTimeout(chatTimer);
  const version = ++chatVersion;
  let delay = 5000;
  try {
    const {turns, supports_selection} = await api("chat");
    if (version !== chatVersion) return;
    separateSelection = supports_selection;
    renderChat(turns);
    const busy = turns.some(turn => turn.state === "working");
    chatSend.disabled = sending || busy;
    chatStatus.textContent = busy ? "管理员已接单，可以离开页面，稍后回来查看。" :
      turns.length ? "可以继续追问。" : "任务由 A 上的管理员按现有权限执行。";
    if (busy) delay = 1200;
  } catch (err) {
    if (version !== chatVersion) return;
    chatStatus.textContent = err.message;
    chatSend.disabled = true;
  } finally {
    if (version === chatVersion && drawer.open && !byId("chat").hidden && !sending)
      chatTimer = setTimeout(refreshChat, delay);
  }
}
byId("chat-form").onsubmit = async event => {
  event.preventDefault();
  const prompt = chatInput.value.trim(), selection = reference || null;
  if (!prompt || chatSend.disabled) return;
  const request = chatRequest(prompt, selection, separateSelection, retry);
  if (!request) {chatStatus.textContent="含请求引用最多 3000 字。";return}
  retry = request;
  clearTimeout(chatTimer);
  ++chatVersion;
  sending = chatSend.disabled = true;
  chatInput.readOnly = true;
  chatStatus.textContent = "正在发送…";
  try {
    await api("chat/send", retry);
    retry = null;
    chatInput.value = "";
    clearReference();
  } catch (err) {
    chatStatus.textContent = err.message;
    chatSend.disabled = false;
    return;
  } finally {
    sending = chatInput.readOnly = false;
  }
  if(drawer.open&&!byId("chat").hidden) {
    await refreshChat();
    if(drawer.open&&!byId("chat").hidden)chatInput.focus();
  }
};

let reference="", referenceTarget;
function clearReference(){
  referenceTarget=null;
  reference="";
  byId("reference").hidden=true;
  byId("ref-text").textContent="";
}
function openChat(){
  openPanel("chat","和管理员对话");
  if(!byId("chat-services").hidden)receipt.read();
  byId("chat-origin").textContent=demo?"模拟预览 · 此处不会向模型发送消息。":sourceID==="A"?"由 A 上的管理员按已授权范围处理。":"对话仍由 A 上的管理员处理，无法代替 B 发起调用。";
  if(!demo)refreshChat();
  chatInput.focus();
}
byId("remove-ref").onclick=clearReference;
byId("ask").onclick=()=>{
  const n=devices.get(selectedID);
  const e=n?.latest;
  if(!e||e.agent!==agent||sourceID!=="A"||e.source!==sourceID||!/^([a-f0-9]{32})$/i.test(e.request_id))return;
  const state=e.result==="ok"?"成功":describeFailure(e);
  referenceTarget={node:n.id};
  reference=`[主机名查询 · A → ${n.id} · ${state} · 请求 ${e.request_id}]`;
  byId("ref-text").textContent=reference;
  byId("reference").hidden=false;
  openChat();
};
byId("chat-model").onclick=openModel;
byId("chat-open").onclick=openChat;
const projects=projectPanel({demo,byId,api,nodeName,element,icon,localTime,openPanel,
  locate:id=>{drawer.close();byId("filter").value="";select(id)},
  ask:(project,node,id,commit)=>{
    const outcome=commit?"提交 "+commit:"本次未取得版本";
    referenceTarget={node,project};
    reference="[项目版本 · "+project+" · A → "+node+" · "+outcome+" · 请求 "+id+"]";
    byId("ref-text").textContent=reference;
    byId("reference").hidden=false;
    openChat();
  }
});
byId("demo").hidden=!demo;
if(demo){
  byId("chat-send").disabled=true;
  byId("chat-model").disabled=true;
  byId("config-open").disabled=true;
  byId("chat-status").textContent="当前为离线演示，发送已关闭。";
}
setView(view);
syncMap();
const startup=new URLSearchParams(location.search).get("view");
if(startup==="chat")openChat();
if(startup==="model")openModel();
