// Task and evidence view for the explicitly opened local project only.
import {$,el,button,icon,show,close,rpc,verb} from "./view.js";

const toolNames={
  details:"查阅对象资料",knowledge_commit:"提交认知变更",write_knowledge:"整理项目认知",
  overview:"查看资源概览",search:"查找对象",resolve_name:"核对全名",owner:"查询维护方",
  maintained_by:"反查维护范围",explore:"展开局部关系",dependency_route:"核对依赖路径",
  dependencies:"追溯依赖",resume:"继续查证",relation:"核对关系",
  dispatch:"请求目标端",read_copy:"读取指定副本",read_release:"读取发布版本",
  owner_instruction:"核对所有者指定的维护分工",assign_self:"移交本人维护",assign_team:"交回运维团队",record_builder:"登记构建职责",
  inspect_registry:"核对副本登记",builder_registry:"核对构建职责登记",stopped:"助手已停止"
};
const stops={
  scope_mismatch:"问题中的目标与本次授权不符。请选择对应的副本或发布角色。",
  unclear_target:"未能确定唯一的操作对象。请用登记全名说明要查哪一份。",
  unmatched_dependency:"未能匹配指定的依赖对象。不能用其他依赖代替。",
  read_declined:"问题中有限制读取的要求。可单独查询登记与关系。",
  unavailable_source:"当前没有历史构建或线上运行的证据。本机 Git 提交无法确认这些信息。",
  unsupported:"本机助手支持核对登记、查看关系和只读版本。这次请求超出了范围。",
  model_stopped:"模型选择停止，未交付结果。已发出的请求不会自动重试。",
  tool_failed:"本次工具调用未完成。请在执行轨迹里核对原因。"
};
const labels={completed:"已完成",interrupted:"已中断",incomplete:"未完成",running:"进行中"};
const reasons={
  denied:"当前授权不允许此操作",stale:"登记、授权或图版本已变化，请重新同步",
  conflict:"资料冲突，未确认结果",target_unavailable:"目标端不可用",
  project_unavailable:"登记的项目或引用不可用",project_changing:"读取期间版本发生变化",
  project_unsupported:"目标不支持读取这份 Git 引用",project_access_denied:"目标无法读取登记目录",
  already_assigned:"当前分工已经生效",read_already_attempted:"本次任务已经发起过读取"
};
const verdicts={consistent:"与登记一致",missing_evidence:"缺少独立证据",expired:"资料已过期",
  disputed:"证据冲突",superseded:"已有较新变更"};
const date=(value,short=false)=>new Date(value*1000).toLocaleString("zh-CN",
  {month:"2-digit",day:"2-digit",hour:"2-digit",minute:"2-digit",second:short?undefined:"2-digit",hour12:false});
const who=actor=>actor.startsWith("agent-page-")?"用户操作":actor.startsWith("agent-local-")?"本机助手":
  actor==="reviewer"?"后台复核":actor==="registry"?"目标端登记":actor.replace(/^agent-/,"助手 · ");
const chip=(s,tone="")=>el("span","pt-chip "+tone,s);
const line=(label,value)=>el("div","pt-line",el("small","",label),el("span","",value));
const stamp=(label,value)=>line(label,el("code","",value));
const call=body=>rpc({pilot:body});
const muted=text=>el("p","pt-muted",text);
const step=(title,caption,glyph="Check")=>el("div","pt-step",icon(glyph),el("div","",el("strong","",title),muted(caption)));
const status=entry=>chip(entry.state==="completed"&&!entry.actor.startsWith("agent-page-")?"工具已完成":labels[entry.state],
  entry.state==="completed"?"good":entry.state==="running"?"":"warning");
const toggle=(label,child)=>{
  const d=el("details","pt-details",el("summary","",label),child);
  return d;
};

function graphProof(data,actual){
  const route=data.log.actions.map(a=>a.event.tool).filter(t=>t?.name==="dependency_route").at(-1)?.result;
  const own=actual?.copy_dependency;
  const result=own?.decision?.connected?own:(actual?.project_dependency||route);
  if(!result)return null;
  const names=new Map(result.objects?.map(n=>[n.ref,n.name]));
  const chain=result.decision?.connected;
  const label=chain?(own&&result!==own?"仅确认项目的登记依赖":"已确认登记依赖"):result.decision==="no_path_in_scope"?"可见登记内未见依赖":"依赖尚未查明";
  const box=el("div","pt-proof",el("strong","",icon("GitBranch"),label));
  if(chain&&!chain.omitted){
    if(result===own){
      box.append(el("div","pt-edge",el("span","",actual.project),el("small","","包含副本",icon("ArrowRight")),el("span","",actual.replica)));
    }
    for(const link of result.links){
      box.append(el("div","pt-edge",el("span","",names.get(link.from)),el("small","",verb(link.kind),icon("ArrowRight")),el("span","",names.get(link.to))));
    }
  }else if(chain)box.append(muted("路径共 "+chain.hops+" 跳，省略 "+chain.omitted+" 跳。"));
  if(own&&result!==own)box.append(muted(actual.replica+" 自身的依赖未证实。上面是项目的可见路径。"));
  box.append(muted("依据本次可见登记。当前运行状态未采样。"));
  return box;
}

function changes(b,data){
  const names=new Map([[b.deviceId,b.host],[b.projectId,b.project],[b.databaseId,b.dependency],
    [22,"本机资源中枢"],[31,"本人"],[32,"运维团队"],[23,b.relay],...b.copies.map(c=>[c.id,c.name])]);
  for(const op of data.log.operations){
    const fact=op.delta.after?.fact||op.delta.before?.fact;
    if(fact?.type==="object")names.set(fact.id,fact.name);
  }
  const name=id=>names.get(id)||"对象 "+id;
  const body=el("div","pt-changes");
  for(const op of data.log.operations){
    const before=op.delta.before?.fact,after=op.delta.after?.fact;
    const item=after||before;
    let label=(after?(before?"更新":"新增"):"移除")+" · ";
    if(item.kind==="owner")label=name(item.target)+"　"+name(before?.source)+" → "+name(after?.source);
    else if(item.kind)label+=name(item.source)+" "+(item.kind==="builds"?"构建职责 ·":verb(item.kind))+" "+name(item.target);
    else if(item.type==="wiki")label+=name(item.object)+" · 备注";
    else if(item.type==="attribute")label+=name(item.object)+" · "+item.field;
    else label+=item.name||item.type;
    body.append(step(label,who(op.actor)+" · 图版本 "+op.revision,op.actor==="reviewer"?"Check":"Pencil"));
  }
  if(!body.childElementCount)body.append(muted("这次没有修改认知网络。"));
  return body;
}

function resultPanel(b,data){
  const {log,entry,verified}=data;
  const tools=log.actions.map(a=>a.event.tool).filter(Boolean);
  const actual=tools.find(t=>t.result.verified)?.result;
  const receipt=verified.find(r=>r.request===actual?.request&&r.commit===actual.commit&&r.branch===actual.branch&&
    r.observed===actual.sampled&&r.role===actual.role&&r.registration.generation===actual.generation);
  const messages=tools.filter(t=>t.result.error);
  const panel=el("div","pt-report");
  const delivery=log.actions.find(a=>a.event.delivery)?.event.delivery;
  if(delivery)panel.append(el("div","pt-delivery",el("strong","",icon("Check"),"本机助手已交付"),
    muted(delivery.turns+" 次模型调用"+(delivery.tokens==null?"":" · "+delivery.tokens+" Token")),
    toggle("查看答复原文",el("p","",delivery.text))));
  else if(entry.ended){
    const reason=tools.findLast(t=>t.name==="stopped")?.result.reason;
    if(stops[reason])panel.append(step("前台说明 · 未交付",stops[reason],"TriangleAlert"));
    else if(entry.actor.startsWith("agent-local-"))panel.append(muted("本机助手未交付答复。下方只展示实际操作记录。"));
  }
  if(receipt){
    const title=receipt.role==="release"?"读取时的发布副本":"用户指定的副本";
    panel.append(el("div","pt-version",
      el("small","",icon("Check"),"已核对两端回执"),
      el("strong","",receipt.commit.slice(0,10)),
      el("span","",icon("GitBranch"),receipt.branch||"分离的 HEAD")),
      line("实际读取",actual.replica+" · "+title),line("执行设备",actual.device),
      line("采样时间",date(receipt.observed)),stamp("请求编号",receipt.request),
      toggle("完整提交号与设备代次",el("div","",stamp("Git HEAD",receipt.commit),line("设备代次",String(receipt.registration.generation)))));
  }else if(verified.length){
    panel.append(muted("目标端有回执，前台没有完成核对。保留原请求，不自动重发。"),stamp("请求编号",verified[0].request));
  }else if(tools.some(t=>t.name==="dispatch")){
    panel.append(muted("前台发过请求，尚未核实两端结果。请按原编号核对。"),stamp("请求编号",tools.find(t=>t.name==="dispatch").result.request));
  }else if(log.operations.some(op=>op.actor!=="reviewer")||entry.actor==="registry")panel.append(changes(b,data));
  if(!receipt&&!actual){
    const owner=tools.findLast(t=>t.name==="owner")?.result;
    if(owner?.objects){
      const person=owner.objects.find(n=>n.ref===owner.decision?.owner);
      panel.append(step((owner.objects[0]?.name||"该对象")+" · 当时的维护方",person?.name||"尚未确认","UserRound"));
    }
    const inspected=tools.findLast(t=>t.name==="inspect_registry")?.result;
    if(inspected?.copies){
      panel.append(step("核对了 "+inspected.copies.length+" 份登记","这里显示核对时的角色。登记核对不会读取版本。","Folder"));
      for(const item of inspected.copies)panel.append(line(item.name,b.local_checkout?"本机 Git":item.release?"当前发布":"其他副本"));
      panel.append(stamp("核对编号",inspected.registry_check));
    }
    const graph=tools.filter(t=>["dependencies","explore","resume"].includes(t.name)&&t.result.objects);
    if(graph.length){
      const nodes=new Map(graph.flatMap(t=>t.result.objects.map(n=>[n.ref,n.name])));
      const edges=[...new Map(graph.flatMap(t=>t.result.links).map(e=>[e.ref,e])).values()];
      const body=el("div","pt-proof",el("strong","",icon("Waypoints"),"查到的登记关系"));
      const more=el("div","");
      for(const [index,e] of edges.entries()){
        const target=index<20?body:more;
        const meaning=e.kind==="hosted_on"?"位于":e.kind==="builds"?(e.registration==="confirmed"?"登记为构建方":"构建职责待核实"):verb(e.kind);
        target.append(el("div","pt-edge",el("span","",nodes.get(e.from)||"起点"),el("small","",meaning,icon("ArrowRight")),
          el("span","",nodes.get(e.to)||"目标")));
      }
      if(!edges.length)body.append(muted("本次未见相关关系。"));
      if(edges.length>20)body.append(toggle("查看其余 "+(edges.length-20)+" 条关系",more));
      if(graph.at(-1).result.truncated)body.append(muted("本次未查完，不能排除其他关系。"));
      panel.append(body);
    }
  }
  for(const msg of messages)panel.append(step(toolNames[msg.name]||"操作",reasons[msg.result.error]||"未完成，保留原记录","TriangleAlert"));
  const proof=graphProof(data,receipt&&actual);
  if(proof)panel.append(proof);
  if(!panel.childElementCount)panel.append(muted(entry.state==="running"?"任务还在进行中，刷新可查看进展。":"这次没有版本读取回执。"));
  return panel;
}

function trailPanel(data){
  const panel=el("div","pt-trail");
  for(const action of data.log.actions){
    const t=action.event.tool;
    if(!t)continue;
    const v=t.result;
    const msg=t.name==="stopped"?stops[v.reason]:v.error?(reasons[v.error]||"操作未完成"):v.nodes!=null?v.nodes+" 个对象 · "+v.edges+" 条关系"+(v.truncated?" · 仍需续查":""):
      v.written?"已写入图版本 "+v.revision:v.changes!=null?v.changes+" 项变更":v.fields!=null?v.fields+" 项属性"+(v.note?" · 有备注":""):v.request?"请求 "+v.request:
      v.decision?.connected?"路径已证实 · "+v.decision.connected.hops+" 跳":
      v.objects?v.objects.length+" 个对象 · "+v.links.length+" 条关系"+(v.truncated?" · 仍需续查":""):
      v.copies?"已查 "+v.copies.length+" 份登记":"保留本次可见结果";
    panel.append(step(toolNames[t.name]||t.name,msg,v.error||t.name==="stopped"?"TriangleAlert":v.verified?"Check":"Route"));
  }
  if(!panel.childElementCount)panel.append(muted("暂无工具返回记录。"));
  return panel;
}
function reviewPanel(b,data,recheck){
  const {entry,log}=data;
  const report=entry.review;
  const ops=log.operations.filter(o=>o.actor==="reviewer");
  const findings=report?.review.findings||[];
  const unmatched=findings.filter(f=>f.verdict!=="consistent");
  const knowledge=report?.knowledge;
  const status=entry.ended==null?"等待任务结束":!report?"复核尚未完成":knowledge?.paired===false?"两份日志未对齐":unmatched.length?"保留待核实项":ops.length?"已修正 "+ops.length+" 项":"复核完成";
  const panel=el("div","pt-review",step(status,report?
      "本次核对 "+findings.length+" 项 · "+unmatched.length+" 项待核实":"不会重新执行资源操作。","Layers3"));
  if(knowledge){
    panel.append(step(knowledge.paired?"操作日志与执行轨迹一致":"操作日志与执行轨迹未对齐",
      knowledge.batches+" 批记录 · "+knowledge.current+" 项仍在图中 · "+knowledge.superseded.length+" 项已更新。事实需独立核实。",
      knowledge.paired?"Check":"TriangleAlert"));
  }
  if(ops.some(o=>o.delta.before?.fact?.kind==="builds"&&!o.delta.after)){
    panel.append(muted("核对时目标端登记明确排除了这项构建职责。后台仅撤回这条关系，保留了中继登记。"));
  }else if(ops.some(o=>o.delta.after?.fact?.kind==="has_copy")){
    panel.append(muted("目标端登记中有图上缺少的副本。已补齐归属和位置，读取权限保持不变。"));
  }
  const operations=changes(b,data);
  if(knowledge&&log.operations.length>4)panel.append(toggle("认知网络操作日志 · "+log.operations.length+" 项",operations));
  else panel.append(el("h3","","认知网络操作日志"),operations);
  const missing=knowledge?unmatched.filter(f=>f.verdict==="missing_evidence"):[];
  if(missing.length)panel.append(step(missing.length+" 项缺少独立证据","保留为线索，等待后续任务补充。","TriangleAlert"));
  for(const f of unmatched){
    if(knowledge&&f.verdict==="missing_evidence")continue;
    const label=f.key.link===51?"维护分工":f.key.link===52?"构建职责":"登记项";
    panel.append(step(label,verdicts[f.verdict]||"需要进一步确认","TriangleAlert"));
  }
  if(data.review_note)panel.append(step("治理 Pi 的核对建议 · 未改图",data.review_note,"BookOpen"));
  if(entry.ended!=null)panel.append(button("重新核对当前登记","RefreshCw",recheck,"pt-secondary"));
  return panel;
}

export function taskBoard(navigate){
  const root=$("pilot"),main=document.querySelector("main");
  let data,selected,tab="result",sequence=0,busy=false,timer,choice="current";
  const active=()=>!root.hidden;
  const graph=(mode="space",id=data?.projectId)=>{
    if(!busy&&data)navigate(mode,id);
  };
  const live=(s)=>s===sequence&&active();
  function hide(){
    sequence++;clearTimeout(timer);root.replaceChildren();root.hidden=true;
    main.hidden=false;data=null;selected=null;busy=false;choice="current";tab="result";
  }
  function error(err){
    clearTimeout(timer);
    data=null;selected=null;close();
    root.replaceChildren(el("div","pt-error",icon("TriangleAlert"),el("h2","","需要重新核对"),
      muted(err.message),button("重新同步","RefreshCw",()=>open(),"primary")));
  }
  async function open(id,view,pin){
    if(busy)return;
    const s=++sequence;
    main.hidden=true;root.hidden=false;
    if(!data)root.replaceChildren(el("div","pt-error",muted("正在获取项目和任务记录…")));
    clearTimeout(timer);
    try{
      const b=await call({action:"board"});
      if(!live(s))return;
      if(b.local_checkout)choice=String(b.copies[0].id);
      if(pin!=null){
        if(!b.copies.some(c=>c.id===pin))throw Error("所选副本没有对应的目标端登记。");
        choice=String(pin);
      }
      const next=id||(pin==null?b.tasks[0]?.task:null);
      const item=next?await call({action:"detail",task:next}):null;
      if(!live(s))return;
      data=b;selected=item;tab=view||"result";
      timer=setTimeout(()=>{if(live(s))error(Error("页面授权已到期，请从启动终端重新打开。"))},Math.max(0,b.until*1000-Date.now()));
      draw();
    }catch(e){if(live(s))error(e)}
  }
  async function run(action,extra={}){
    if(busy||!data)return;
    const s=++sequence;busy=true;
    root.setAttribute("aria-busy","true");
    $("lab-button").disabled=true;
    root.querySelectorAll("button,select").forEach(x=>x.disabled=true);
    $("pt-live").textContent=action==="ask"?"本机助手正在查证…":"正在核对…";
    try{
      const reply=action==="ask"?await rpc({assistant:{at:data.at,...extra}}):
        await call(action==="review"?{action,...extra}:{action,at:data.at,...extra});
      if(!live(s))return;
      busy=false;
      await open(reply.status?.task||reply.entry?.task,["assign","inspect","review"].includes(action)?"review":"result");
      if(live(s+1)&&$("pt-live")){
        const msg=reply.result?.error;
        $("pt-live").classList.toggle("pt-warning",Boolean(msg)||action==="ask"&&!reply.result.delivered);
        $("pt-live").textContent=msg?(reasons[msg]||"任务未完成，请查看记录。"):
          action==="ask"?(reply.result.delivered?"已收到本机助手的结果":"未完成交付，请核对本次范围和任务记录。"):
          reply.status?.reviewed===false?"已留痕，后台仍需复核。":action==="run"?"已取得目标端回执":"核对记录已更新";
        if(window.matchMedia("(max-width: 880px)").matches)$("pt-detail").scrollIntoView({block:"start"});
      }
    }catch(e){if(live(s))error(e)}
    finally{busy=false;root.removeAttribute("aria-busy");$("lab-button").disabled=false}
  }
  function confirmOwner(){
    const target=data.personal?"运维团队":"本人";
    show("变更维护方",muted("把「"+data.host+"」的日常维护交给"+target+"。只修改本机认知网络，设备权限保持不变。"),
      el("div","actions",button("确认变更","Check",()=>{close();run("assign",{personal:!data.personal})},"primary"),button("取消",null,close)));
  }
  function askAssistant(){
    const project=data.project,area=el("textarea","pt-question");
    area.rows=4;area.maxLength=1000;area.setAttribute("aria-label","你的问题");
    const scope=el("select","");
    scope.setAttribute("aria-label","本次允许助手做什么");
    scope.add(new Option("仅查询登记与关系","view"));
    const release=data.copies.find(c=>c.release);
    if(release?.readable)scope.add(new Option("还可读取当前发布版本","release"));
    for(const item of data.copies)if(item.readable)scope.add(new Option("还可只读 "+item.name+" 的版本",String(item.id)));
    function suggestion(){
      if(scope.value==="view")return "从「"+data.host+"」沿登记的承载关系反查，它有哪些代码副本，属于哪个项目？不要读取版本。";
      if(scope.value==="release")return "按登记，"+project+" 是否依赖"+data.dependency+"？说清路径和当前运行情况能否确定。再帮我只读当前发布副本的版本，告诉我副本名、分支、完整提交号和请求编号。";
      const c=data.copies.find(c=>String(c.id)===scope.value);
      return "只读"+project+"的「"+c.name+"」的 Git 版本，别换成其他副本。给我副本名、分支、完整提交号和请求编号。";
    }
    let last=area.value=suggestion();
    scope.onchange=()=>{const sample=suggestion();if(area.value===last||!area.value)area.value=sample;last=sample};
    const send=button("交给本机助手","ArrowRight",()=>{
      if(!area.value.trim()){area.focus();return}
      const selected=data.copies.find(c=>String(c.id)===scope.value);
      close();run("ask",{scope:selected?{copy:selected.id}:scope.value,
        generation:(selected||release||data.copies[0]).generation,question:area.value.trim()});
    },"primary");
    show("问本机助手",el("div","pt-form",
      muted(data.assistant+" · 每次从空会话开始，问题与可见结果交给本机模型。"),
      el("label","","本次允许助手做什么",scope),el("label","","你的问题",area),
      muted("只读任务，最多读取一次 Git 版本。不会构建或发布。"),
      el("div","actions",send,button("取消",null,close))));
  }
  function project(){
    const b=data,release=b.copies.find(c=>c.release),local=b.local_checkout;
    const head=el("div","pt-between",el("div","pt-project-title",el("span","portrait",icon("Monitor")),
      el("div","",el("small","",local?"本机项目 · Git 只读":"已登记项目"),el("h1","",b.project))),
      button("在图中查看","Waypoints",()=>graph(),"pt-secondary"));
    const copyList=el("div","pt-copies");
    for(const copy of b.copies){
      const c=el("div","pt-copy",icon("Folder"),el("strong","",copy.name),chip(local?"Git":copy.release?"当前发布":"其他副本",copy.release?"good":""));
      if(!copy.readable)c.append(chip("仅登记","warning"));
      copyList.append(c);
    }
    const map=el("div","pt-map",
      el("div","pt-host",icon("Server"),el("div","",el("strong","",b.host),muted("登记位置 · "+b.copies.length+" 份"))),
      copyList);
    const pick=el("select","");
    pick.setAttribute("aria-label","选择读取目标");
    if(!local)pick.add(new Option("跟随当前发布角色","current"));
    for(const c of b.copies){
      const opt=new Option("只读 "+c.name,String(c.id));opt.disabled=!c.readable;pick.add(opt);
    }
    pick.value=choice;
    const check=button(local?"读取本机版本":"核对依赖并读版本","ArrowRight",()=>{
      const c=b.copies.find(x=>String(x.id)===choice);
      if(!c&&!release)return;
      run("run",c?{copy:c.id,generation:c.generation}:{generation:release.generation});
    },"primary");
    const caption=muted("");
    function selectedCopy(){
      const c=choice==="current"?release:b.copies.find(item=>String(item.id)===choice);
      check.disabled=!c?.readable;
      caption.textContent=!c?.readable?"当前授权不包含此副本。":local?
        "只读 Git 分支和提交号，不含未提交改动。线上运行版本需单独核对。":choice==="current"?
        "读取时核实发布角色，只取 Git 分支和提交号。":"即使发布角色切换，也只读这份副本。";
    }
    pick.onchange=()=>{choice=pick.value;selectedCopy()};
    selectedCopy();
    const owner=local?el("div","pt-owner",icon("GitBranch"),"未指定发布副本"):el("div","pt-owner",icon("UserRound"),el("span","","维护方 · "+(b.personal?"本人":"运维团队")),
      button("变更维护方","Pencil",confirmOwner));
    const live=el("div","pt-live");live.id="pt-live";live.setAttribute("role","status");
    const summary=local&&b.summary?el("div","pt-summary",el("small","","项目备注 · AI 整理"),el("p","",b.summary)):null;
    return el("article","pt-card pt-project",head,summary,map,
      el("div","pt-between pt-setting",owner,button("核对副本登记","RefreshCw",()=>run("inspect"))),
      el("div","pt-read",el("label","",icon(local?"GitBranch":"Database"),local?"核对已提交版本":"手动读取 · 同时核对与 "+b.dependency+" 的登记依赖"),el("div","pt-controls",pick,check),caption,
        b.assistant?el("div","pt-between pt-assistant",muted("本机模型 · "+b.assistant),button("问本机助手","Compass",askAssistant,"pt-secondary")):null,live));
  }
  function history(){
    const b=data;
    const list=el("div","pt-history-list");
    for(const r of b.tasks){
      const name=toolNames[r.last_tool]||"资源查询";
      const item=button(null,null,async()=>{
        await open(r.task);
        if(active()&&window.matchMedia("(max-width: 880px)").matches)$("pt-detail")?.scrollIntoView({block:"start"});
      },"pt-record");
      item.append(el("span","glyph",icon(r.last_tool?.startsWith("read_")?"GitBranch":"Layers3")),
        el("div","",el("strong","",name),el("small","",who(r.actor)+" · "+date(r.started))),
        status(r),icon("ChevronRight"));
      item.setAttribute("aria-current",String(selected?.entry.task===r.task));
      list.append(item);
    }
    if(!b.tasks.length)list.append(muted("在这里操作，或接入自己的助手。每次任务都会留下记录。"));
    return el("article","pt-card pt-history",el("div","pt-between",el("h2","","最近任务"),button("同步记录","RefreshCw",()=>open())),list);
  }
  function detail(){
    const card=el("article","pt-card pt-detail");card.id="pt-detail";
    if(!selected){
      card.append(el("h2","","任务详情"),
        el("div","pt-empty",el("span","pt-mark",icon("GitBranch")),
          el("h2","",choice==="current"||data.local_checkout?"等候首次核对":"尚未发起读取"),
          muted(data.local_checkout?"点击「读取本机版本」，查看当前分支、提交号和请求编号。":choice==="current"?"选择读取目标后，可以在这里查看实际副本、版本与请求编号。":
            "已沿用图中点选的副本。确认目标后再读取，历史结果仍在最近任务中。")),
        data.local_checkout?step("核对工作树","从项目沿登记关系找到本机工作树。","Waypoints"):step("查清依赖","沿项目、副本和数据资源核对登记。","Waypoints"),
        step("读取版本","目标端独立验权并返回 Git 版本。","Folder"),
        step("复核变化","任务结束后核对操作日志、执行轨迹与当前登记。","Layers3"));
      return card;
    }
    const item=selected.entry;
    card.append(el("div","pt-between",el("h2","",toolNames[item.last_tool]||"资源查询"),status(item)),
      muted(who(item.actor)+" · "+date(item.started)));
    if(item.actor==="registry")card.append(muted("独立登记有变化，后台仅核对相关职责。"));
    else if(!item.actor.startsWith("agent-page-")&&!item.actor.startsWith("agent-local-"))card.append(muted("这里记录助手实际调用的工具。对话答复由助手交付。"));
    const tabs=el("div","pt-tabs");
    for(const [key,text] of [["result","结果与依据"],["trace","执行轨迹"],["review","后台复核"]]){
      const btn=button(text,null,()=>{tab=key;drawDetail();$("pt-detail").querySelector('[aria-pressed="true"]').focus({preventScroll:true})});
      btn.setAttribute("aria-pressed",String(tab===key));tabs.append(btn);
    }
    card.append(tabs,tab==="result"?resultPanel(data,selected):tab==="trace"?trailPanel(selected):
      reviewPanel(data,selected,()=>run("review",{task:item.task})),
      el("div","pt-task-id",stamp("任务编号",item.task)));
    return card;
  }
  function drawDetail(){$("pt-detail").replaceWith(detail())}
  function draw(){
    root.replaceChildren(el("div","pt-main",project(),history()),detail());
  }
  return {active,hide,open,graph};
}
