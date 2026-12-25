import {$,el,button,show,close,problem} from "../view.js";
import {owner} from "./catalog.js";

const labels=new Map([[1440,"每天一次"],[720,"每 12 小时"],[360,"每 6 小时"],[60,"每小时"],
  [10080,"每周一次"],[-1,"自定义间隔"],[0,"仅手动"]]);
const weekdays=["周一","周二","周三","周四","周五","周六","周日"];
const outcomes={changed:"有变化",unchanged:"无变化",partial:"部分来源不可用",failed:"未取得摘要",interrupted:"自检中断"};
const sources={manual:"手动",assistant:"外部助手",schedule:"定时",change:"变更后"};
const activePlan=s=>s.override??s.defaults;
const frequency=p=>labels.get(p.minutes)??("每 "+p.minutes+" 分钟");
export const checkDate=seconds=>new Date(seconds*1000).toLocaleString("zh-CN",{
  timeZone:"Asia/Shanghai",month:"numeric",day:"numeric",hour:"2-digit",minute:"2-digit",hour12:false
});

export function checkDetails(sample,action,open){
  const s=sample.schedule,p=activePlan(s),last=s.last;
  const automatic=s.automatic&&p.minutes>0;
  const row=(label,value)=>el("div","check-line",el("span","",label),el("span","",value));
  const title=el("div","check-heading",el("b","","服务自检"),button("自检设置","SlidersHorizontal",open,"check-settings"));
  const inProgress=last?.outcome==="started";
  action.disabled=inProgress;
  const history=inProgress?"正在核对…":
    last?checkDate(last.at)+" · "+outcomes[last.outcome]:sample.observed?checkDate(sample.observed):"尚未自检";
  if(sample.node){
    const time=el("span","",automatic?frequency(p):"仅手动");
    const status=el("span","",sample.observed?checkDate(sample.observed)+" 采集":"尚未自检");
    const compact=el("section","live-check check-strip",
      el("div","check-heading",el("div","",status,time),title.lastChild,action));
    const next=automatic?(s.next?"下次 "+checkDate(s.next):"授权期内无下次安排"):"";
    const statusNote=last?.outcome==="failed"?"这次自检没收到新清单"+(sample.observed?"，仍显示上次记录":""):
      inProgress?"正在核对…":last&&last.outcome!=="unchanged"?outcomes[last.outcome]:"";
    if(statusNote||next)compact.append(el("p","fine",[statusNote,next,"北京时间"].filter(Boolean).join(" · ")));
    return compact;
  }
  const previous=row(inProgress?"本次":"上次",history);
  if(last)previous.title=sources[last.source]+"自检 · 北京时间";
  const holder=el("section","live-check",title,previous);
  if(automatic)holder.append(row("下次",s.next?checkDate(s.next):"授权期内无下次安排"));
  if(sample.observed&&["failed","interrupted"].includes(last?.outcome))
    holder.append(el("p","fine","仍显示 "+checkDate(sample.observed)+" 的清单。"));
  holder.append(el("div","check-actions",el("small","",automatic?frequency(p)+" · 北京时间":"仅手动"),action));
  return holder;
}

const field=(name,type)=>{const input=el("input");input.type=type;input.name=name;return input};
const select=(name,options)=>{
  const s=el("select");s.name=name;
  for(const [value,label] of options)s.append(new Option(label,value));
  return s;
};
function toggle(input,title,hint) {
  return el("label","check-toggle",el("span","",title,el("small","",hint)),input);
}

// Device and default edits stay separate. The server owns the next due
// time, timezone, permission ceiling and conflict check across browsers.
export function scheduleDialog(s,device,saved) {
  let scope="device",pending=false;
  const tabs=el("div","plan-tabs"),fields=el("div","plan-fields");
  const form=el("form","service-plan",tabs,fields);
  const drafts={device:{...activePlan(s)},default:{...s.defaults}};
  if(!s.automatic)drafts.device.minutes=0;
  const tab=(key,label)=>button(label,null,()=>{scope=key;render()});
  const local=tab("device","此设备"),global=tab("default","全局默认");
  tabs.append(local,global);tabs.hidden=!s.automatic;
  function render(){
    $("problem").hidden=true;
    const own=scope==="device",p=drafts[scope];
    local.setAttribute("aria-pressed",own);
    global.setAttribute("aria-pressed",!own);
    const help=!s.automatic?"此设备仅获准手动自检。":own?
      (s.override?"已为此设备单独设置。":"正在使用全局默认，修改后只影响此设备。"):
      (s.override?"此设备有单独设置，恢复默认后才会跟随。":"适用于所有跟随默认且获准自动自检的设备。");
    const minimum=s.minimum??1;
    const interval=select("frequency",[...labels].filter(([v])=>v<=0||v>=minimum));
    interval.value=labels.has(p.minutes)?p.minutes:-1;
    const at=field("at","time");at.value=p.at;at.required=true;
    const minutes=field("minutes","number");
    minutes.min=minimum;minutes.max=10080;minutes.step=1;minutes.required=true;
    minutes.value=interval.value==="-1"?p.minutes:Math.max(90,minimum);
    const day=select("weekday",weekdays.map((name,i)=>[i+1,name]));day.value=p.weekday;
    const dateLabel=el("label","","每周",day);
    const custom=el("label","","间隔分钟数（"+minimum+"–10080）",minutes);
    const start=el("label","","执行时间",at);
    const when=el("div","plan-when",el("label","","自检频率",interval),start);
    const before=el("div","plan-when",custom,dateLabel);
    const events=field("afterChange","checkbox");events.checked=p.afterChange&&s.events;
    const ask=field("ask","checkbox");ask.checked=p.ask;
    const onChange=toggle(events,"变更后自检",s.events?"收到安装、部署或卸载成功的通知时核对。":"当前未接入部署通知。");
    const prompts=toggle(ask,"提醒我确认用途","只问采集时运行、未关联项目的容器。");
    const restore=button("恢复全局默认","Undo2",()=>save("inherit"),"reset-plan");
    restore.hidden=!own||!s.override;
    const submit=button("保存设置","Check",null,"primary");submit.type="submit";
    function sync() {
      const manual=interval.value==="0",other=interval.value==="-1";
      const value=other?Number(minutes.value):Number(interval.value);
      const weekly=value===10080;
      start.hidden=at.disabled=manual;
      custom.hidden=minutes.disabled=!other;
      dateLabel.hidden=day.disabled=!weekly;
      before.hidden=!other&&!weekly;
      start.firstChild.textContent=value===1440||weekly?"执行时间":"起算时间";
      events.disabled=manual||!s.events;
      onChange.hidden=manual||!s.events;
      when.hidden=!s.automatic;
      p.minutes=value;
      if(!manual)p.at=at.value;
      if(weekly)p.weekday=Number(day.value);
      if(s.events&&!manual)p.afterChange=events.checked;
      p.ask=ask.checked;
    }
    fields.oninput=fields.onchange=sync;
    fields.replaceChildren(el("p","plan-help",el("b","",own?device+"　":""),help),
      when,before,el("p","fine","北京时间 · 授权至 "+checkDate(s.until)),onChange,prompts,
      el("div","plan-actions",restore,submit));
    sync();
  }
  async function save(mode) {
    if(pending)return;
    const payload={version:s.version,scope:mode};
    if(s.minimum)payload.node=s.node;
    if(mode!=="inherit")payload.plan=drafts[mode];
    pending=true;form.inert=true;
    try{
      await owner("services/schedule",payload);
      if(form.isConnected&&$("modal").open)close();
      await saved(mode==="inherit"?"已恢复全局默认。":mode==="device"?"已保存此设备的自检设置。":"已保存全局默认。");
    }catch(err) {
      if(form.isConnected&&$("modal").open)problem(err);
    }finally{pending=false;form.inert=false}
  }
  form.onsubmit=e=>{e.preventDefault();save(scope)};
  render();
  show("自检设置",form);
}
