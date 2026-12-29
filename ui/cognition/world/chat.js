import {$,el,icon} from "../view.js";
import {owner} from "./catalog.js";
import {chatRequest} from "../../chat-request.js";

const clamp=(v,lo,hi)=>Math.max(lo,Math.min(hi,v));

export function conversation(checkGrant) {
  const box=$("conversation"),input=$("prompt"),feed=$("chat-feed");
  const status=$("talk-status"),send=$("send-talk"),context=$("talk-context");
  const triggers=[$("speech"),$("person"),$("ask-pi")];
  let timer,revision=0,previous,attached=true,selection="",reference="",request,sending=false,logKey,separateSelection;
  function position() {
    if (box.hidden) return;
    const earth=document.body.dataset.space==="earth";
    const anchor=earth && !$("technician").hidden ? $("person") : $("ask-pi");
    const clearance=Math.max(8,$("spaces").getBoundingClientRect().bottom+10);
    box.style.maxHeight=innerHeight-clearance-8+"px";
    const a=anchor.getBoundingClientRect(),w=box.offsetWidth,h=box.offsetHeight;
    const cx=a.left+a.width*.5,left=clamp(cx-w*.5,9,innerWidth-w-9);
    const above=earth&&a.top-h-17>=clearance;
    const top=clamp(above?a.top-h-17:a.bottom+13,clearance,innerHeight-h-8);
    box.classList.toggle("above",above);
    box.classList.toggle("overlap",top<a.bottom && top+h>a.top);
    box.style.setProperty("--tip",clamp(cx-left-6,16,w-28)+"px");
    box.style.left=left+"px";
    box.style.top=top+"px";
  }
  function attach() {
    context.hidden=!reference;
    context.setAttribute("aria-pressed",attached);
    context.replaceChildren(icon(attached?"MapPin":"Plus"),attached?reference:"恢复引用");
    context.title=attached?"移除引用 · "+reference:"附上 "+reference;
    position();
  }
  function select(node) {
    const deployment=node?.observation?.scope;
    const next=node ? node.name+(node.key && !node.name.endsWith(" "+node.key)?" · "+node.key:"")+
      (deployment?" · "+deployment:"") : "";
    if (next!==selection || !node) {selection=reference=next;attached=true;attach()}
  }
  context.onclick=()=>{attached=!attached;attach()};
  function render(turns) {
    const last=turns.slice(-4),key=JSON.stringify(last);
    if (key===logKey) return;
    if (logKey && last.length && last.at(-1).state!=="working") checkGrant(true);
    logKey=key;
    const bottom=feed.scrollHeight-feed.scrollTop-feed.clientHeight<28;
    feed.replaceChildren();
    if (!last.length) feed.append(el("p","welcome","接入新机器、查服务、整理项目都可以找我。日常部署建议用你自己的外部 AI。"));
    for (const turn of last) {
      const question=el("div","question-text",turn.prompt);
      if(turn.selection)question.append(el("small","fine","引用 · "+turn.selection));
      const answer=el("div","answer-text",turn.state==="working"?"正在处理…":turn.reply);
      if (turn.state==="error") answer.classList.add("failed");
      feed.append(question,answer);
    }
    position();
    if (bottom) feed.scrollTop=feed.scrollHeight;
  }
  async function refresh() {
    clearTimeout(timer);
    if (box.hidden || sending || document.hidden) return;
    const id=++revision;
    let delay=6000;
    try {
      const {turns,supports_selection}=await owner("chat");
      if (revision!==id) return;
      separateSelection=supports_selection;
      render(turns);
      const busy=turns.some(t=>t.state==="working");
      send.disabled=busy;
      status.textContent=busy?"管理员正在处理，可以稍后回来。":"管理员按已有权限处理，引用仅供参考。";
      if (busy) delay=1400;
    } catch {
      if (revision===id) {send.disabled=true;status.textContent="对话暂不可用，正在重新连接。"}
    } finally {
      if (id===revision && !box.hidden) timer=setTimeout(refresh,delay);
    }
  }
  function close(restore=false) {
    clearTimeout(timer);
    ++revision;
    box.hidden=true;
    $("technician").removeAttribute("data-talking");
    for (const trigger of triggers) trigger.setAttribute("aria-expanded","false");
    if (restore && previous?.isConnected) previous.focus({preventScroll:true});
  }
  function open(trigger) {
    if(document.body.hasAttribute("data-service-lab"))return;
    if (!box.hidden) {close(true);return}
    previous=trigger;
    box.hidden=false;
    $("technician").dataset.talking="true";
    for (const item of triggers) item.setAttribute("aria-expanded","true");
    send.disabled=true;
    position();
    feed.scrollTop=feed.scrollHeight;
    input.focus({preventScroll:true});
    checkGrant(false);
    refresh();
  }
  for (const trigger of triggers) trigger.onclick=()=>open(trigger);
  $("close-talk").onclick=()=>close(true);
  $("talk").onsubmit=async event=>{
    event.preventDefault();
    const text=input.value.trim();
    if (!text || send.disabled) return;
    const selection=reference && attached?reference:null;
    const next=chatRequest(text,selection,separateSelection,request);
    if(!next){status.textContent="包含资源引用在内最多 3000 字。";return}
    request=next;
    clearTimeout(timer);
    ++revision;
    input.readOnly=sending=send.disabled=context.disabled=true;
    status.textContent="正在发送…";
    try {
      await owner("chat/send",request);
      if(selection && reference===selection){attached=false;attach()}
      request=null;
      input.value="";
    } catch {
      status.textContent="未确认接收，请先核对完整对话。原文重试沿用同一编号。";
      send.disabled=false;
      return;
    } finally {
      input.readOnly=sending=context.disabled=false;
    }
    await refresh();
  };
  document.addEventListener("pointerdown",e=>{
    if (!$("modal").open && !box.hidden && !box.contains(e.target) && !e.target.closest("#spaces,.cross,.to-earth") &&
        !triggers.some(item=>item.contains(e.target))) close();
  });
  document.addEventListener("keydown",e=>{
    if (e.key==="Escape" && !box.hidden && !$("modal").open) {e.stopImmediatePropagation();close(true)}
  },true);
  document.addEventListener("visibilitychange",()=>{
    if(!box.hidden&&!document.hidden)checkGrant(false);
    refresh();
  });
  window.addEventListener("resize",position);
  window.addEventListener("scroll",position,{passive:true});
  new ResizeObserver(position).observe(box);
  return {close,select,position,ask(text=selection){
    if (box.hidden) open($("ask-pi").hidden?$("speech"):$("ask-pi"));
    reference=text;attached=true;attach();
    input.focus({preventScroll:true});
  },clear(){
    close();logKey=null;feed.replaceChildren();input.value="";select(null);
  }};
}
