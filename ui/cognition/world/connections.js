import {$,el,button,icon,type,show as dialog,close} from "../view.js";
import {purpose,applicationTier,serviceTitle} from "./organization.js";
import {serviceGroups} from "./catalog.js";
import {artwork,ns,observationText,person} from "./art.js";
import {reduced} from "./globe.js";

// Keep the user on the same device. The top row is a projection of actual
// project → resource edges, never an inference from names or co-location.
export function connections({choose,ask,inspect,expand}) {
  const panel=$("connections"),canvas=$("stack"),pages=$("stack-pages"),trail=$("stack-trail");
  let host,selected,focusId,filter,expanded,offset=0,size=0,visible,source,paths,edges,route;
  const perPage=()=>Math.max(2,Math.min(6,Math.floor((canvas.clientWidth-37)/127)));
  function label(text) {return el("span","tier-name",text)}
  function node(item,cls,...parts) {
    const b=button(null,null,()=>item.members?expand(item.groupKey):choose(item.id),cls);
    b.append(...parts);
    b.dataset.ref=item.id;
    b.setAttribute("aria-pressed",item.id===selected.id);
    b.title=item.name;
    return b;
  }
  function focus(id) {
    if(!host||panel.hidden)return;
    const refs=new Set([id]);
    for(const edge of edges) {
      const match=[edge.from,edge.to].some(b=>b.dataset.ref===id);
      edge.path.classList.toggle("lit",match);
      if(match){refs.add(edge.from.dataset.ref);refs.add(edge.to.dataset.ref)}
    }
    for(const b of canvas.querySelectorAll("[data-ref]"))b.classList.toggle("lit",!!id&&refs.has(b.dataset.ref));
    for(const row of $("overview").querySelectorAll("[data-ref]"))row.classList.toggle("lit",!!id&&row.dataset.ref===id);
  }
  function connect(from,to,pending=false) {
    const path=document.createElementNS(ns,"path");
    if(from!==source)path.classList.add("to-project");
    if(pending)path.classList.add("pending");
    else path.setAttribute("pathLength","1");
    if([from,to].some(b=>b.dataset.ref===String(selected.id)))path.classList.add("active");
    paths.append(path);
    edges.push({from,to,path});
  }
  function trace(){
    const ids=new Set(route?.nodes.map(n=>String(n.id)));
    for(const item of visible)if(item.members?.some(n=>ids.has(String(n.id))))ids.add(String(item.id));
    for(const b of canvas.querySelectorAll("[data-ref]"))b.classList.toggle("traced",ids.has(b.dataset.ref));
    for(const {from,to,path} of edges){
      const active=ids.has(from.dataset.ref)&&ids.has(to.dataset.ref);
      path.classList.toggle("traced",active);
      if(active)paths.append(path);
    }
    $("stack-key").querySelector(".route-key").hidden=!canvas.querySelector("path.traced");
  }
  function align() {
    if(!host||panel.hidden||!canvas.clientWidth)return;
    if(size!==perPage()){draw(true);return}
    // Measure layout, not the current translation of a tier sliding in.
    // All cards have a positioned ancestor chain ending at #stack.
    const point=b=>{
      let x=b.offsetWidth/2,y=0;
      for(let node=b;node&&node!==canvas;node=node.offsetParent){x+=node.offsetLeft;y+=node.offsetTop}
      return [Math.round(x),y];
    };
    for(const {from,to,path} of edges) {
      const [x,y]=point(from),[u,bottom]=point(to),v=bottom+to.offsetHeight;
      const mid=Math.round((y+v)/2)+(from===source?9:0),sign=Math.sign(u-x);
      const r=Math.max(0,Math.min(12,Math.abs(u-x)/2,y-mid,mid-v));
      path.setAttribute("d","M"+x+" "+y+" V"+(mid+r)+" Q"+x+" "+mid+" "+(x+r*sign)+" "+mid+
        " H"+(u-r*sign)+" Q"+u+" "+mid+" "+u+" "+(mid-r)+" V"+v);
    }
  }
  function draw(follow=false) {
    let groups=serviceGroups(host,filter);
    const parent=groups.find(g=>g.key===expanded);
    const apps=filter==="overview"&&(!expanded||!!parent?.children);
    const waiting=host.inventorySummary&&!host.discovery;
    if(filter==="overview")groups=applicationTier(groups,expanded);
    const all=waiting?[]:groups.flatMap(g=>g.items);
    const linked=(members,item)=>item.members?item.members.some(n=>members.includes(n)):members.includes(item);
    size=perPage();
    if(follow){
      const related=host.projects.find(({project})=>project.id===selected.id)?.via;
      // Stay on this page when it already supports the selected project.
      // Otherwise follow it to its first visible service on this machine.
      const picked=related?all.findIndex(n=>linked(related,n)):all.indexOf(selected);
      const start=Math.floor(offset/size)*size;
      if(picked>=0&&(!related||!all.slice(start,start+size).some(n=>linked(related,n))))offset=picked;
    }
    offset=Math.floor(Math.min(offset,Math.max(0,all.length-1))/size)*size;
    visible=all.slice(offset,offset+size);
    pages.replaceChildren();
    if(all.length>size) {
      const turn=delta=>{
        offset+=size*delta;draw();
        const choices=pages.querySelectorAll("button");
        (choices[delta>0?1:0].disabled?choices[delta>0?0:1]:choices[delta>0?1:0]).focus({preventScroll:true});
      };
      const prev=button(null,"ChevronLeft",()=>turn(-1)),next=button(null,"ChevronRight",()=>turn(1));
      prev.disabled=!offset;next.disabled=offset+size>=all.length;
      prev.setAttribute("aria-label","上一组服务");next.setAttribute("aria-label","下一组服务");
      pages.append(prev,el("span","",(offset+1)+"–"+(offset+visible.length)+" / "+all.length),next);
    }
    const root=button(host.name,host.computer?"Monitor":"Server",()=>choose(host.id));
    const full=button("完整关系","ArrowUpRight",()=>inspect(selected));
    full.title="在实体网中查看 "+(selected.recordOnly?host:selected).name;
    trail.replaceChildren(root,icon("ChevronRight"),full);
    if(expanded)trail.prepend(button("应用概览","ArrowLeft",()=>expand(null)));
    const total=all.length;
    const count=all.reduce((sum,n)=>sum+(n.observation?.instances??0),0);
    const descriptor=waiting?"正在读取应用…":apps?
      (total+(expanded?" 个用途":" 个分组")+" · "+host.discovery.items.filter(i=>i.current).length+" 项清单记录"):filter==="overview"?("图中 "+total+" 项 · 清单 "+host.discovery.items.filter(i=>i.current).length+" 项"):
      filter==="history"?total+" 项历史记录":host.discovery&&all.every(n=>n.observation?.current)
      ?total+" 项服务，"+count+" 个实例":total+" 项登记";
    source=node(host,"tag machine base-card",artwork(host),el("span","",el("b","",host.name),el("small","",descriptor)));
    if(host.home)source.prepend(person());
    const base=el("div","tier tier-device",label("设备"),source);
    const columns=el("div","tier tier-services",label(apps?(expanded?"用途":"应用"):"程序"));
    const top=el("div","tier tier-projects",label("项目"));
    paths=document.createElementNS(ns,"svg");
    paths.setAttribute("aria-hidden","true");paths.classList.add("wires");
    edges=[];
    const program=new Map(),destinations=[];
    for(const group of groups) {
      const items=group.items.filter(n=>visible.includes(n));
      if(!items.length)continue;
      const frame=el("div","cluster");
      frame.style.flexGrow=items.length;
      if(group.source==="compose") {
        frame.classList.add("compose");
        frame.append(el("small","deployment",icon("Boxes"),el("span","",group.label??group.group)));
      }
      const pending=items.filter(n=>host.discovery?.asking.includes(n.id));
      if(pending.length)destinations.push({pending:true,via:pending});
      for(const item of items) {
        if(item.members){
          const n=item.members.length,known=item.members.filter(m=>host.projects.some(p=>p.via.includes(m))).length;
          const partial=known>0&&known<n;
          const caption=partial?n+" 项中 "+known+" 项已关联":item.parts?item.parts+" 个用途 · "+n+" 项":n+" 项程序";
          const card=node(item,"service-card application-card",artwork(item),el("b","",item.name),el("small","",caption));
          card.title=[item.name,item.summary,"点开查看"+(item.parts?"用途":"程序")].filter(Boolean).join(" · ");
          card.setAttribute("aria-label","展开 "+item.name+" · "+caption);
          frame.append(card);program.set(item,card);connect(source,card);
          continue;
        }
        const obs=item.observation;
        const sub=el("small",obs?.current&&obs.running&&!obs.status_at?"online":"",obs?observationText(obs):type(item)[1]);
        const info=obs&&host.discovery?.node&&purpose(obs);
        const title=serviceTitle(item,info,group);
        const card=node(item,"service-card",artwork(item),el("b","",title),sub);
        if(obs?.scope)card.title=obs.scope+" / "+obs.role;
        if(info)card.setAttribute("aria-label",title+" · "+card.title+" · "+sub.textContent);
        if(host.discovery?.asking.includes(item.id))card.classList.add("asking");
        frame.append(card);program.set(item,card);connect(source,card);
      }
      columns.append(frame);
    }
    if(!visible.length)columns.append(el("p","quiet-tier",waiting?"正在读取清单…":apps?"暂无已识别的应用，可从清单查看全部程序":filter==="current"?"暂无本次服务登记":"当前筛选没有结果"));
    for(const {project,via} of host.projects) {
      const links=visible.filter(item=>linked(via,item));
      if(links.length)destinations.push({project,via:links});
    }
    const center=entry=>entry.via.reduce((v,n)=>v+visible.indexOf(n),0)/entry.via.length;
    destinations.sort((a,b)=>center(a)-center(b));
    const limit=Math.max(2,Math.floor((canvas.clientWidth-56)/134));
    const overflow=destinations.length>limit;
    const priority=d=>(d.project?.id===selected.id?4:0)+(d.pending?2:0)+Number(d.via.includes(selected));
    const shown=overflow?[...destinations].sort((a,b)=>priority(b)-priority(a)).slice(0,limit-1)
      .sort((a,b)=>center(a)-center(b)):destinations;
    top.classList.toggle("many",destinations.length>=4);
    for(const {project,via,pending} of shown) {
      const block=pending?button("待确认项目","MessageCircle",()=>ask(via[0]),"pending-project"):
        node(project,"project-card",artwork(project),el("b","",project.name));
      if(project?.id===focusId)block.classList.add("device-home");
      top.append(block);
      for(const item of via)connect(program.get(item),block,pending);
    }
    if(overflow)top.append(button("另 "+(destinations.length-shown.length)+" 项","Plus",()=>{
      const links=destinations.map(({project,via,pending})=>{
        const title=el("span","",el("b","",pending?"待确认项目":project.name),el("small","",via.map(n=>n.name).join("、")));
        return button(title,pending?"MessageCircle":"FolderOpen",()=>{close();pending?ask(via[0]):choose(project.id)},"object-link");
      });
      dialog("本组服务关联的项目",...links);
    },"more-projects"));
    if(!destinations.length&&!waiting)top.append(el("p","quiet-tier","暂无已确认的项目关联"));
    const key=$("stack-key");
    key.replaceChildren(el("span","",filter==="history"?"历史登记，不代表仍在运行":apps?"点开文件夹查看程序，连到项目的程序已有登记":host.discovery?"上次清单与已登记的关联":"已登记的关系"));
    key.append(el("span","route-key","当前路径"));
    if(shown.some(x=>x.pending))key.append(el("span","pending","待确认的归属"));
    if(visible.length<total)key.append(el("span","scope-note","仅显示本组关系"));
    canvas.replaceChildren(paths,top,columns,base);
    trace();
    align();
    focus(null);
  }
  function show(device,item,rootId,nextFilter,nextGroup,nextRoute) {
    const changed=host!==device||filter!==nextFilter||expanded!==nextGroup||visible?.length===0;
    expanded=nextGroup;
    filter=nextFilter;
    if(changed)offset=0;
    host=device;selected=item;route=nextRoute;
    focusId=rootId;
    const offPage=item.class.entity==="project"
      ?!Array.from(canvas.querySelectorAll(".project-card")).some(b=>b.dataset.ref===String(item.id))
      :!visible?.includes(item)&&item!==host;
    if(changed||offPage||canvas.querySelector(".more-projects"))draw(true);
    else {
      for(const b of canvas.querySelectorAll("[data-ref]"))b.setAttribute("aria-pressed",b.dataset.ref===String(item.id));
      for(const {from,to,path} of edges)path.classList.toggle("active",[from,to].some(b=>b.dataset.ref===String(item.id)));
      trail.lastChild.onclick=()=>inspect(item);
      trail.lastChild.title="在实体网中查看 "+(item.recordOnly?host:item).name;
      trace();
      focus(null);
      align();
    }
  }
  for(const area of [canvas,$("overview")]) {
    const sync=e=>focus(e.target.closest("[data-ref]")?.dataset.ref??null);
    area.addEventListener("pointerover",sync);
    area.addEventListener("focusin",sync);
    area.addEventListener("pointerleave",()=>focus(null));
    area.addEventListener("focusout",()=>focus(null));
  }
  new ResizeObserver(align).observe(canvas);
  function clear(){
    host=visible=selected=source=paths=edges=route=null;
    for(const element of [canvas,pages,trail,$("stack-key")])element.replaceChildren();
  }
  return {show,clear};
}

// Animate only identities visible in both views, using their actual screen
// positions. The globe and the network keep independent cameras.
export function passage(point) {
  let globe,frame;
  const pins=new Map();
  function position(id){
    const space=document.body.dataset.space;
    if(space==="graph"){
      const dot=point(id);
      if(dot)return dot;
    }
    const target=space==="earth"?$("sites").querySelector('[data-id="'+id+'"]'):
      space==="host"?$("stack").querySelector('[data-ref="'+id+'"]'):
      $("tags").querySelector('.tag[data-object="'+id+'"]:not([hidden])');
    return center(target);
  }
  function center(target){
    const box=target?.getBoundingClientRect();
    if(box?.width&&box.height&&box.bottom>0&&box.top<innerHeight)
      return {x:box.left+box.width/2,y:box.top+box.height/2,target};
  }
  function cancel(){
    cancelAnimationFrame(frame);
    for(const {pin,reveal} of pins.values()){pin.remove();reveal?.cancel()}
    pins.clear();
    if(globe){
      globe.cancel();
      globe=null;
      $("earth").inert=false;
      $("earth").classList.remove("leaving-earth");
    }
  }
  function begin(nodes) {
    const before=new Map();
    if(!reduced.matches&&!document.hidden)for(const node of nodes){
      if(!Number.isInteger(node?.id))continue;
      const start=center(pins.get(node.id)?.pin)??position(node.id);
      if(start)before.set(node.id,{...start,name:node.name});
    }
    cancel();
    return before.size?before:null;
  }
  function departEarth() {
    const earth=$("earth"),view=$("viewport");
    if(reduced.matches||document.hidden||!view.querySelector("canvas").dataset.ready)return;
    const {left,top,width,height}=view.getBoundingClientRect();
    if(!width||!height||top+height<=0||top>=innerHeight)return;
    // Let the browser fade the existing canvas in place without copying
    // its pixels, running the map or leaving any live controls over the graph.
    for(const [key,value] of Object.entries({left,top,width,height}))earth.style.setProperty("--exit-"+key,value+"px");
    earth.classList.add("leaving-earth");
    earth.inert=true;
    const fade=globe=earth.animate([{opacity:1},{opacity:0}],{duration:205,easing:"ease-out"});
    fade.onfinish=()=>{
      if(globe!==fade)return;
      earth.classList.remove("leaving-earth");earth.inert=false;
      globe=null;
    };
  }
  function arrive(before) {
    if(!before||reduced.matches||document.hidden)return;
    // The point renderer projects its labels on the next animation frame.
    frame=requestAnimationFrame(()=>{
      for(const [id,start] of before){
        const now=position(id);
        if(now&&now.y>0&&now.y<innerHeight)move(id,start,now);
      }
    });
  }
  function move(id,before,now){
    const pin=el("span","moving-place",before.name);
    pin.setAttribute("aria-hidden","true");
    document.body.append(pin);
    const at=({x,y},opacity,scale)=>({
      transform:"translate("+x+"px,"+y+"px) translate(-50%,-50%) scale("+scale+")",opacity
    });
    const anim=pin.animate([{...at(before,1,1),easing:"cubic-bezier(.26,.65,.26,1)"},
      {...at(now,.9,1),offset:.76},at(now,0,.92)],430);
    const reveal=now.target?.animate([{opacity:0},{opacity:1}],{delay:310,duration:120,fill:"backwards"});
    pins.set(id,{pin,reveal});
    anim.onfinish=()=>{pin.remove();if(pins.get(id)?.pin===pin)pins.delete(id)};
  }
  reduced.addEventListener("change",cancel);
  window.addEventListener("resize",cancel);
  document.addEventListener("visibilitychange",cancel);
  document.addEventListener("pointerdown",cancel,true);
  return {begin,arrive,cancel,departEarth};
}
