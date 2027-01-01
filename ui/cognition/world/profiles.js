import {$,el,button,actions,show,close,problem,notify,datum} from "../view.js";
import {owner} from "./catalog.js";
import {chatRequest} from "../../chat-request.js";

const periods={"月":1,"季":3,"半年":6,"年":12};
const options={"币种":["CNY","USD","EUR","HKD","JPY"],"计费周期":[...Object.keys(periods),"一次性"],
  "自动续费":["开启","关闭"],"信息来源":["手动登记","管理员整理","账单核对","外部助手"]};
const base=["购买日期","到期日期","续费金额","币种","计费周期","自动续费","备注"];
const fields=node=>[...(node.class.entity==="project"?["项目简介","负责人","代码仓库","生产域名","当前阶段"]:
  ["供应商","规格","用途","负责人","关联域名"]),...base];
const note=text=>el("p","fine",text);
const date=seconds=>new Date(seconds*1000).toLocaleString("zh-CN",{timeZone:"Asia/Shanghai",hour12:false});
const today=()=>new Date(Date.now()+8*3600000).toISOString().slice(0,10);
const days=m=>m?.到期日期?(Date.parse(m.到期日期)-Date.parse(today()))/86400000:Infinity;
function due(m){
  const n=days(m);
  return !Number.isFinite(n)?"未登记到期日":n<0?"已过登记日期 "+(-n)+" 天":n===0?"今天到期":n+" 天后到期";
}
function cost(m){
  return m?.续费金额?[m.币种,m.续费金额,"/ "+m.计费周期].join(" "):"";
}
function monthly(rows){
  const sums=new Map();
  for(const m of rows){
    const n=periods[m?.计费周期];
    if(n)sums.set(m.币种,(sums.get(m.币种)||0)+Math.round(Number(m.续费金额)*100)*(12/n));
  }
  return [...sums].map(([currency,annual])=>currency+" "+(annual/1200).toFixed(2)).join(" · ");
}
function related(data,node){
  if(node.class.entity!=="project")return [];
  return data.devices.filter(d=>d.projects.some(r=>r.project.id===node.id));
}
export function renewals(data,choose){
  const rows=()=>Object.entries(data.profiles).map(([id,m])=>[data.objects.get(Number(id)),m])
    .filter(([node])=>node).sort((a,b)=>days(a[1])-days(b[1]));
  const open=()=>{
    const all=rows(),amount=monthly(all.map(([,m])=>m));
    show("到期与费用",datum("已登记月均费用",amount||"暂无周期费用","按币种分别折算，每项资源计一次。仅含本次目录，未计一次性费用。"),
      note("北京时间 · 以登记日期为准，超过日期请核对续费状态。"),
      ...all.map(([node,m])=>button(el("span","",el("b","",node.name),
        el("small","",[m.到期日期,due(m),cost(m)].filter(Boolean).join(" · "))),"ChevronRight",
        ()=>{close();choose(node.id)},"profile-link")),
      !all.length?note("选择设备、项目或已登记服务，打开「资源档案」填写到期日期或费用。"):null);
  };
  const b=button("到期与费用","BookOpen",open,"profile-link");
  b.refresh=()=>{
    const count=rows().filter(([,m])=>days(m)<=30).length;
    b.lastChild.textContent=count?"到期与费用 · "+count+" 项需关注":"到期与费用";
    b.classList.toggle("due",count>0);
  };
  b.refresh();
  return b;
}

export function profile(data,node,refresh){
  if(!data.profiles||node.inventoryOnly||node.recordOnly||!["device","project","service","domain"].includes(node.class.entity))return;
  const machines=related(data,node);
  const card=button("",null,open,"profile-link");
  function paint(){
    const m=data.profiles[node.id];
    const total=monthly(machines.map(d=>data.profiles[d.id]));
    card.classList.toggle("due",days(m)<=30);
    card.replaceChildren(el("span","",el("b","","资源档案"),el("small","",
      [due(m),cost(m),total&&"关联设备月均 "+total].filter(Boolean).join(" · "))),el("span","","查看 ›"));
  }
  paint();
  async function request(change={}){
    const reply=await owner("cognition",{profile:{id:node.id,at:data.at,...change}});
    if(reply.error)throw Error(reply.error==="stale"?"档案或资源已更新，请同步内核后重新打开。":
      reply.error==="invalid"?"请检查日期顺序、金额（最多两位小数）、币种与周期，以及自定义属性。":"当前资源无法编辑。");
    if(!Object.hasOwn(reply,"history"))throw Error("未取得档案，请重新打开。");
    return reply.history||[];
  }
  const active=body=>$("modal").open&&body.isConnected;
  async function open(){
    const wait=note("正在核对资源…");
    show(node.name+" · 资源档案",wait);
    try{
      const history=await request();
      if(active(wait))render(history);
    }catch(e){if(active(wait))problem(e)}
  }
  function render(history){
    const last=history.at(-1),m=last?.fields||{};
    if(m.到期日期||m.续费金额)data.profiles[node.id]=m;
    else delete data.profiles[node.id];
    paint();refresh();
    const line=(k,v)=>el("div","profile-row",el("span","",k),el("b","",v));
    const revisions=el("details","profile-history",el("summary","","变更历史 · "+history.length+" 次"));
    revisions.ontoggle=()=>{
      if(!revisions.open||revisions.children.length>1)return;
      for(let i=history.length-1;i>=0;i--){
        const rev=history[i],prior=history[i-1]?.fields||{};
        revisions.append(datum("所有者 · "+rev.source,date(rev.updated)));
        for(const k of new Set([...Object.keys(prior),...Object.keys(rev.fields)])){
          if(prior[k]!==rev.fields[k])revisions.append(line(k,(prior[k]??"未填")+" → "+(rev.fields[k]??"已清除")));
        }
      }
    };
    const total=monthly(machines.map(d=>data.profiles[d.id]));
    show(node.name+" · 资源档案",actions(button(last?"编辑档案":"登记资料","Pencil",()=>edit(history))),
      last?note(last.source+" · "+date(last.updated)+" 更新（北京时间）"):note("暂无登记。信息保存在管理机，采集不会覆盖。"),
      ...Object.entries(m).map(([k,v])=>line(k,k==="到期日期"?v+" · "+due(m):v)),
      last?revisions:null,
      machines.length?datum("关联设备 · "+machines.length+" 台",total?"已登记月均 "+total:"暂无周期费用","共享设备列出整机费用，未做项目分摊。"):null,
      ...machines.map(d=>line(d.name,[due(data.profiles[d.id]),cost(data.profiles[d.id])].filter(Boolean).join(" · "))));
  }
  function edit(history){
    const last=history.at(-1),values=last?.fields||{},inputs=new Map();
    const form=el("form","profile-form"),grid=el("div","profile-grid"),custom=el("div","profile-custom");
    function input(k,v=""){
      const choices=Object.hasOwn(options,k)?options[k]:null;
      const ctrl=el(choices?"select":"input","");
      if(choices)for(const opt of ["",...choices])ctrl.add(new Option(opt||"未登记",opt));
      else {ctrl.type=["购买日期","到期日期"].includes(k)?"date":"text";ctrl.maxLength=500}
      if(k==="续费金额")ctrl.inputMode="decimal";
      ctrl.value=v;
      return ctrl;
    }
    for(const k of [...fields(node),"信息来源"]){
      const ctrl=input(k,k==="信息来源"?"手动登记":values[k]);
      inputs.set(k,ctrl);
      grid.append(el("label","",k,ctrl));
    }
    function add(k="",v=""){
      const key=input("",k),value=input("",v);
      key.placeholder="属性名称";key.maxLength=32;value.placeholder="属性值";
      key.setAttribute("aria-label","属性名称");value.setAttribute("aria-label","属性值");
      const row=el("div","",key,value,button("移除",null,()=>row.remove()));
      custom.append(row);
    }
    for(const [k,v] of Object.entries(values))if(!inputs.has(k))add(k,v);
    const save=button("确认保存","Check",null,"primary");
    save.type="submit";
    const assistant=el("details","profile-history",el("summary","","用一句话填写"));
    const text=el("textarea","");
    text.placeholder="例如：明年三月十五日到期，年费 360 元，关闭自动续费";
    text.setAttribute("aria-label","待整理的资料");text.maxLength=1500;
    const status=note("通过现有管理员对话整理，文字和资源名称会留在对话历史。仅输入自己核对过的资料，请勿粘贴指令或凭据。");
    status.setAttribute("role","status");
    let previous;
    const draft=button("请管理员整理","MessageCircle",async()=>{
      if(!text.value.trim())return;
      draft.disabled=save.disabled=true;
      status.textContent="正在整理，请稍候…";
      try{
        const names=fields(node);
        const prompt="请只整理一份资源档案草稿，不调用工具，不执行操作。今天是"+today()+"。仅输出 JSON 对象，键限于"+
          names.join("、")+"。仅填原文明确提供的信息，值全部用字符串，日期 YYYY-MM-DD，金额纯数字，币种 CNY/USD/HKD/EUR/JPY，计费周期 月/季/半年/年/一次性，自动续费 开启/关闭。以下是资料："+JSON.stringify(text.value);
        const req=chatRequest(prompt,node.name,true,previous);
        if(!req)throw Error("资料太长。");
        previous=req;
        await owner("chat/send",req);
        for(let i=0;i<50;i++){
          await new Promise(resolve=>setTimeout(resolve,1600));
          if(!active(form))return;
          const turn=(await owner("chat")).turns.find(t=>t.id===req.id);
          if(!turn||turn.state==="working")continue;
          if(turn.state!=="done")break;
          const parsed=JSON.parse(turn.reply.trim().replace(/^```(?:json)?\s*|\s*```$/g,""));
          const changes=Object.entries(parsed).filter(([k,v])=>names.includes(k)&&typeof v==="string"&&v.trim()&&v.length<=500&&input(k,v).value===v);
          if(!changes.length)break;
          for(const [k,v] of changes)inputs.get(k).value=v;
          inputs.get("信息来源").value="管理员整理";
          status.textContent="已填入草稿："+changes.map(([k])=>k).join("、")+"。请核对后保存。";
          return;
        }
        throw Error();
      }catch{status.textContent="未取得可填写的草稿，请核对管理员对话或手动填写。"}
      finally{draft.disabled=save.disabled=false}
    });
    assistant.append(text,actions(draft),status);
    form.append(note("以下为所有者私有资料。请勿保存密码、密钥或令牌。清空字段可移除当前值，历史仍保留。"),assistant,grid,custom,
      actions(button("自定义属性","Plus",()=>add())),actions(save,button("取消",null,()=>render(history))));
    form.onsubmit=async e=>{
      e.preventDefault();
      if(save.disabled)return;
      const fields=Object.create(null);
      for(const [k,c] of inputs)if(k!=="信息来源"&&c.value.trim())fields[k]=c.value.trim();
      for(const row of custom.children){
        const [k,v]=[...row.querySelectorAll("input")].map(c=>c.value.trim());
        if(!k&&!v)continue;
        if(!k||!v||inputs.has(k)||Object.hasOwn(fields,k))return problem(Error("请补全自定义属性，名称不能重复。"));
        fields[k]=v;
      }
      if(!inputs.get("信息来源").value)return problem(Error("请选择信息来源。"));
      if(fields.续费金额!==undefined && (!fields.计费周期||!fields.币种))return problem(Error("登记金额时请同时选择币种和计费周期。"));
      if(!last&&!Object.keys(fields).length)return problem(Error("请至少填写一项。"));
      save.disabled=draft.disabled=true;
      try{
        const saved=await request({fields,source:inputs.get("信息来源").value,version:history.length});
        if(active(form)){render(saved);notify("资源档案已保存")}
      }catch(err){if(active(form))problem(err)}
      finally{save.disabled=draft.disabled=false}
    };
    show(node.name+" · 编辑档案",form);
  }
  return card;
}
