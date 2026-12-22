// A project ID can have multiple registered copies. Keep samples per copy and
// discard them as soon as the owner's live authorization context disappears.
import {readMessages} from "./record_states.js";
const identifier=/^[A-Za-z0-9_-]{1,64}$/;
const messages={
  ...readMessages,
  forbidden:"当前授权不允许读取这个项目。",
  project_access_denied:"目标服务无权读取项目目录。",
  project_unavailable:"目录、分支或首个提交尚未就绪。",
  project_unsupported:"无法识别这个工作副本或引用格式。",
  project_changing:"读取期间版本发生变化，请重新查询。",
  unreachable:"未收到目标服务的回复，请检查连接。",
  node_identity_error:"无法核对目标身份。",
  service_identity_error:"目标拒绝了调用身份。",
  audit_unavailable:"本次结果无法记入审计，请稍后再试。"
};
export function projectPanel({demo,byId,api,nodeName,element,icon,localTime,openPanel,locate,ask}){
  const button=byId("projects-open"),panel=byId("projects"),cards=byId("project-copies");
  let rows=[],scope=null;
  const samples=new Map(),pending=new Map();
  function update(snapshot){
    const live=snapshot?.source==="A"&&snapshot.agent==="management";
    rows=live?snapshot.nodes.flatMap(n=>(n.projects||[]).filter(p=>
      p.node===n.id&&identifier.test(p.project)&&identifier.test(n.id)
    ).map(p=>({...p,key:p.node+"/"+p.project}))):[];
    const next=live?JSON.stringify(rows.map(r=>[r.key,nodeName(r.node)])):null;
    const count=new Set(rows.map(r=>r.project)).size;
    button.disabled=!live;
    byId("project-count").textContent=live?String(count):"";
    if(next===scope){
      if(!panel.hidden)for(const card of cards.children){
        const r=rows.find(row=>row.key===card.dataset.key);
        if(r&&!samples.has(r.key)&&!pending.has(r.key))refresh(card,r);
      }
      return;
    }
    scope=next;
    samples.clear();
    pending.clear();
    // A nested Pi conversation can return to this panel without reopening it.
    // Replace revoked or changed rows even while the conversation is visible.
    if(!panel.hidden||cards.children.length)render();
  }
  function impact(node){
    return rows.filter(r=>r.node===node).map(r=>{
      const others=rows.filter(m=>m.project===r.project&&m.node!==node).map(m=>nodeName(m.node));
      return [r.project+" · 项目副本",others.length?
        "另有登记位置 "+others.join("、")+"。请先核对提交版本、未提交改动和备份。":
        "这是当前权限范围内唯一登记的位置。移除前先备份工作目录，并在另一台设备验证可恢复。"];
    });
  }
  async function query(row,card){
    if(!scope||pending.has(row.key)||demo)return;
    const nonce=Symbol();
    pending.set(row.key,nonce);
    refresh(card,row);
    let response;
    try{
      response=await api("revision",{node:row.node,project:row.project});
      if(!response.error&&(response.project!==row.project||response.node!==row.node||
          !/^[a-f0-9]{32}$/.test(response.request_id)||!/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(response.revision?.commit)||
          !(response.revision.branch===null||typeof response.revision.branch==="string")||!Number.isFinite(Date.parse(response.sampled_at)))){
        throw new Error("项目响应与所选副本不一致。");
      }
    }catch(error){response={error:"request_failed",message:error.message}}
    if(pending.get(row.key)!==nonce)return;
    samples.set(row.key,response);
    pending.delete(row.key);
    const current=[...cards.children].find(c=>c.dataset.key===row.key);
    if(current){
      refresh(current,row);
      const history=current.querySelector(".project-trail");
      if(response.error==="forbidden"||response.error==="service_identity_error"){
        history.open=false;
        history.currentRequest=null;
        history.querySelector(".history-rows").replaceChildren();
      }else if(history.open)loadHistory(history,row);
      else history.querySelector(".history-rows").replaceChildren();
    }
  }
  function refresh(card,row){
    const btn=card.querySelector(".read-revision"),result=card.querySelector(".revision");
    const busy=pending.has(row.key),sample=samples.get(row.key);
    btn.disabled=!!busy||demo;
    btn.textContent=busy?"正在读取…":demo?"模拟结果":sample?"重新查询":"查询版本";
    result.replaceChildren();
    if(busy){result.append(element("p","muted","正在向 "+nodeName(row.node)+" 请求新的版本信息…"));return}
    const stamp=sample?.error==="forbidden"?null:sample?.last_success_at||row.last_success_at;
    if(sample?.error)result.append(element("strong","bad",messages[sample.error]||sample.message||"查询失败，请稍后重试。"));
    if(sample?.revision){
      const branch=element("strong","branch-name",sample.revision.branch??"分离 HEAD");
      const summary=element("div","revision-line");
      summary.append(icon("branch"),branch,element("code","",sample.revision.commit.slice(0,12)));
      result.append(summary,element("small","muted",(demo?"模拟采样 ":"本次采样 ")+localTime(sample.sampled_at,true)));
    }else if(!sample?.error||stamp){
      result.append(element("small","muted",stamp?"上次成功 "+localTime(stamp,true):"尚未查询，点击上方按钮读取版本。"));
    }
    if(/^[a-f0-9]{32}$/.test(sample?.request_id)){
      const evidence=element("details","sample-record");
      evidence.append(element("summary","","本次请求"));
      if(sample.revision)evidence.append(element("small","muted","提交"),element("code","",sample.revision.commit));
      evidence.append(element("small","muted","请求编号"),element("code","",sample.request_id));
      result.append(evidence);
      if(!demo){
        const follow=element("button","link","问 Pi 这次查询");
        follow.prepend(icon("message"));
        follow.onclick=()=>ask(row.project,row.node,sample.request_id,sample.revision?.commit);
        result.append(follow);
      }
    }
  }
  const changes={first:"首次记录",unchanged:"提交和分支未变",branch_changed:"分支变化",
    commit_changed:"提交变化",both_changed:"分支和提交变化",out_of_order:"较早的采样迟到"};
  async function loadHistory(trail,row){
    const list=trail.querySelector(".history-rows");
    const nonce=Symbol();
    trail.currentRequest=nonce;
    list.replaceChildren(element("p","muted","正在读取 A 的记录…"));
    let data;
    try{
      data=demo?demoHistory(row):await api("projects",{node:row.node,project:row.project});
      if(!trail.isConnected||trail.currentRequest!==nonce)return;
      if(data.source!=="A"||data.agent!=="management"||data.node!==row.node||
        data.project!==row.project||!Array.isArray(data.rows)||data.rows.length>12){
        throw new Error(messages[data.error]||"无法确认这份历史的来源。");
      }
      const fragment=document.createDocumentFragment();
      if(!data.rows.length)fragment.append(element("p","muted","当前权限下还没有查询记录。"));
      else fragment.append(element("p","muted",(demo?"模拟记录":"A 的历史记录")+" · 最近 "+data.rows.length+" 次 · 不会再次访问目标"));
      const rows=[...data.rows];
      if(data.last_success&&!rows.some(r=>r.request_id===data.last_success.request_id)){
        rows.push({...data.last_success,last:true});
      }
      for(const item of rows){
        if(!/^[a-f0-9]{32}$/.test(item.request_id)||!Number.isFinite(Date.parse(item.at)))throw new Error("历史记录格式有误。");
        const success=item.result==="ok";
        if(success&&(!/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(item.revision?.commit)||
          !(typeof item.revision.branch==="string"||item.revision.branch===null)||!Number.isFinite(Date.parse(item.sampled_at)))){
          throw new Error("缺少有效的版本信息。");
        }
        const event=element("article","past-query");
        const title=element("div","section-title");
        const state=item.last?"上次成功":success?changes[item.change]||"查询成功":"未取得版本";
        title.append(element("strong",success?"good":"warn",state),element("small","muted",localTime(success?item.sampled_at:item.at)));
        event.append(title);
        if(success){
          const revision=element("div","revision-line");
          revision.append(icon("branch"),element("span","branch-name",item.revision.branch??"分离 HEAD"),
            element("code","",item.revision.commit.slice(0,12)));
          event.append(revision);
        }else event.append(element("span","muted",messages[item.result]||"本次未取得有效结果。"));
        const record=element("details","past-proof");
        record.append(element("summary","","请求编号与详情"),element("code","",item.request_id));
        if(success)record.append(element("small","muted","完整提交"),element("code","",item.revision.commit));
        if(item.previous_request_id)record.append(element("small","muted","对比的请求"),element("code","",item.previous_request_id));
        if(!demo){
          const follow=element("button","link","问 Pi 这条记录");
          follow.prepend(icon("message"));
          follow.onclick=()=>ask(row.project,row.node,item.request_id,success?item.revision.commit:null);
          record.append(follow);
        }
        event.append(record);
        fragment.append(event);
      }
      list.replaceChildren(fragment);
    }catch(error){
      if(trail.isConnected&&trail.currentRequest===nonce)list.replaceChildren(element("p","warn",error.message||"无法读取历史。"));
    }
  }
  function demoHistory(row){
    const stamp=n=>new Date(Date.parse(row.last_success_at)-n*60000).toISOString();
    return {source:"A",agent:"management",project:row.project,node:row.node,rows:[
      {...samples.get(row.key),result:"ok",at:stamp(0),change:"commit_changed",previous_request_id:"20".repeat(16)},
      {at:stamp(15),result:"request_expired",request_id:"22".repeat(16)},
      {at:stamp(42),sampled_at:stamp(42),result:"ok",request_id:"20".repeat(16),change:"first",
        revision:{branch:"main",commit:"bf604ab4061d10ecfa5046c0395dbc8d39dfba59"}}
    ]};
  }
  function render(){
    const total=new Set(rows.map(p=>p.project)).size;
    byId("project-summary").textContent=!scope?"当前目录不可用，恢复后再查询。":
      !total?"当前没有授权给管理 Pi 的项目副本。":
      (demo?"模拟数据":"从中控 A 发起")+" · "+total+" 个项目 · "+rows.length+" 个登记位置";
    cards.replaceChildren();
    for(const row of rows){
      const card=element("article","project-card");
      card.dataset.key=row.key;
      const title=element("div","section-title");
      const action=element("button","read-revision accent");
      action.onclick=()=>query(row,card);
      const name=element("div","project-name");
      const location=element("button","link",nodeName(row.node));
      location.title="在设备视图中定位";
      location.prepend(icon("focus"));
      location.onclick=()=>locate(row.node);
      name.append(element("h3","",row.project),location);
      title.append(name,action);
      const result=element("div","revision");
      result.setAttribute("role","status");
      const history=element("details","project-trail");
      const list=element("div","history-rows");
      list.setAttribute("aria-live","polite");
      history.append(element("summary","","版本历史"),list);
      history.ontoggle=()=>{
        if(history.open)loadHistory(history,row);
        else {history.currentRequest=null;list.replaceChildren()}
      };
      card.append(title,result,history);
      if(demo)samples.set(row.key,{sampled_at:row.last_success_at,revision:{branch:"main",
        commit:"bafc5201818a8a6c078abb0ca9e7ce07d333fab1"},request_id:"21".repeat(16)});
      refresh(card,row);
      cards.append(card);
    }
  }
  button.onclick=()=>{render();openPanel("projects","项目与版本")};
  function detail(node){
    const link=byId("node-projects");
    const copies=rows.filter(r=>r.node===node);
    link.hidden=!copies.length;
    if(!copies.length)return;
    link.textContent=copies.length===1?copies[0].project+" · 查看版本":copies.length+" 个登记项目";
    link.prepend(icon("branch"));
    link.onclick=()=>{
      button.click();
      const card=[...cards.children].find(e=>e.dataset.key===copies[0].key);
      card?.scrollIntoView({block:"nearest"});
      card?.querySelector(".read-revision")?.focus();
    };
  }
  return {update,impact,detail};
}
