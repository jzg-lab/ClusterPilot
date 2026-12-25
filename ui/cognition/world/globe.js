import {$,button} from "../view.js";
import {makeAtlas,reliefSize} from "../../prototype/atlas.js";
import {decodePacked,decodeTerrain,loadTerrain} from "../../prototype/relief.js";

export const reduced = matchMedia("(prefers-reduced-motion: reduce)");
const clamp=(v,lo,hi)=>Math.max(lo,Math.min(hi,v));
const wrap=degrees=>((degrees%360)+540)%360-180;
const center={lon:96,lat:29,zoom:1};

export function globe({choose, moved, interrupt}) {
  const stage=$("sight"),canvas=stage.querySelector("canvas");
  const view={...center,light:"porcelain",time:1.9,stage:"idle",progress:0,approach:0,
    layers:{clouds:true,waves:true,grid:false,link:false},emphasis:{}};
  const labels=new Map();
  const route=$("site-route");
  let related=new Set(),cross;
  let draw,sites=[],hits=[],home,selected,drag,frame,turn,terrain,active=false,bound=false;
  let worker,pending,high,loading,failed;
  async function loadMap(){
    if(__SERVICE_LAB__)return loadTerrain();
    if(!terrain)return decodePacked(__MAP_PREVIEW__,3);
    const res=await fetch("/static/terrain.bin",{redirect:"error",signal:AbortSignal.timeout(30000)});
    if(!res.ok)throw Error("地形暂不可用");
    return decodeTerrain(res.body);
  }
  function sharpen(){
    if(typeof Worker==="undefined"||typeof OffscreenCanvas==="undefined")return;
    const url=URL.createObjectURL(new Blob([__TERRAIN_WORKER__],{type:"text/javascript"}));
    function fallback(){
      worker?.terminate();
      worker=null;pending=false;
      high?.bitmap.close();high=null;
      render(!!turn||!!drag);
    }
    try{
      worker=new Worker(url);
      worker.onerror=e=>{e.preventDefault();fallback()};
      worker.onmessage=({data})=>{
        const request=pending;
        pending=false;
        if(data.preview){
          if(turn&&request===turn){
            const {lon,lat,zoom}=data;
            Object.assign(view,{lon,lat,zoom});
            render(true,data.bitmap);
          }
          data.bitmap.close();
        }else{
          high?.bitmap.close();
          high=data;
        }
        if(!turn&&!drag)render();
      };
      worker.postMessage(terrain);
    }catch{fallback()}
    finally{URL.revokeObjectURL(url)}
  }
  const point=id=>{
    const hit=hits.find(m=>m.id===id);
    return hit && {x:hit.x-hit.r*.56,y:hit.y+hit.r*.18,size:hit.r*.77};
  };
  function park(width) {
    const a=point(home), desk=$("technician"), balloon=$("speech");
    desk.hidden=!a;
    $("relocate").hidden=!!a || home==null || !draw;
    if (!a) return;
    const x=clamp(a.x,9,width-9);
    desk.style.setProperty("--size",a.size+"px");
    desk.style.left=x+"px";
    desk.style.top=a.y+"px";
    balloon.hidden=a.y<a.size*1.5+45;
    balloon.style.left=(clamp(x,50,width-50)-x)+"px";
    moved();
  }
  function placeLabels(width,height) {
    const boxes=hits.map(h=>[h.x-h.r*.8,h.y-h.r,h.r*1.47,h.r*1.4]);
    const a=point(home);
    if (a) boxes.push([a.x-50,a.y-1.5*a.size-49,100,44]);
    for (const [id,label] of labels) {
      label.hidden=!hits.some(h=>h.id===id);
      label.setAttribute("aria-pressed",id===view.focus);
    }
    const priority=id=>id===view.focus?2:Number(related.has(id));
    const ordered=hits.slice().sort((a,b)=>priority(b.id)-priority(a.id));
    const sizes=ordered.map(({id})=>[labels.get(id).offsetWidth,labels.get(id).offsetHeight]);
    for (const [i,{id,x,y,r}] of ordered.entries()) {
      const label=labels.get(id),[w,h]=sizes[i];
      const top=[x-w/2,y-r-h-8],bottom=[x-w/2,y+r*.43+4];
      const left=[x-r-w-6,y-h/2],right=[x+r*.76+5,y-h/2];
      const order=id===home?[left,right,top,bottom]:y>height*.48?[bottom,left,right,top]:
        x<width*.45?[top,right,left,bottom]:[right,top,bottom,left];
      const spot=order.map(([u,v])=>[clamp(u,3,width-w-3),clamp(v,3,height-h-3)])
        .find(([i,j])=>!boxes.some(([u,v,b,c])=>i<u+b+2 && i+w+2>u && j<v+c+2 && j+h+2>v));
      if (!spot) {label.hidden=true;continue}
      boxes.push([...spot,w,h]);
      label.style.left=spot[0]+"px";
      label.style.top=spot[1]+"px";
    }
  }
  function drawRoute(){
    const a=cross&&hits.find(m=>m.id===cross[0]),b=cross&&hits.find(m=>m.id===cross[1]);
    route.toggleAttribute("hidden",!a||!b);
    if(!a||!b)return;
    const dx=b.x-a.x,dy=b.y-a.y;
    const cx=(a.x+b.x)/2+dy*.32,cy=(a.y+b.y)/2-dx*.32;
    route.firstElementChild.setAttribute("d","M"+a.x+" "+a.y+" Q"+cx+" "+cy+" "+b.x+" "+b.y);
  }
  function render(fast=false,relief) {
    if (!active || !draw) return;
    const width=canvas.clientWidth,height=canvas.clientHeight;
    if (width<10 || height<10) return;
    const ratio=clamp(devicePixelRatio,1.5,2),base=Math.min(width*.96,height*.915)*view.zoom;
    if (canvas.width!==Math.round(width*ratio)) canvas.width=Math.round(width*ratio);
    if (canvas.height!==Math.round(height*ratio)) canvas.height=Math.round(height*ratio);
    view.focus=selected;
    for (const m of sites) view.emphasis[m.id]=view.focus===m.id ? .6 : related.has(m.id)?.35:0;
    // Only the last settled pose needs high resolution. A late reply must
    // never replace a newer projection or move a label back to an old site.
    if(worker&&!relief){
      const {lon,lat}=view,size=reliefSize(base,ratio),key=[lon,lat,size].join();
      if(high?.key===key)relief=high.bitmap;
      // Keep the preview visible at this exact pose until the matching full image arrives.
      if(!fast&&!pending&&(!relief||high.samples!==terrain.samples)){
        pending=true;worker.postMessage({lon,lat,size,key,samples:terrain.samples});
      }
    }
    hits=draw(view,{ratio,dx:width/2,dy:height*.475,base,scale:base/1000,fast:fast||!!worker,relief})
      .filter(m=>m.x>4 && m.x<width-4 && m.y>8 && m.y<height-6);
    drawRoute();
    park(width);
    placeLabels(width,height);
    const near=view.zoom>1.01;
    if($("viewport").dataset.near!==String(near)){
      $("viewport").dataset.near=near;
      $("enlarge").setAttribute("aria-pressed",near);
      $("enlarge").textContent=near?"完整地球":"放大查看";
    }
  }
  function stop() {
    cancelAnimationFrame(frame);
    drag=null;
    if (turn) {
      cancelAnimationFrame(turn.frame);
      turn.resolve();
      turn=null;
    }
  }
  function orient(to) {
    stop();
    if (!active || !to) return Promise.resolve();
    const start=performance.now(),{lon,lat,zoom}=view;
    const dx=wrap(to.lon-lon),dy=to.lat-lat,dz=(to.zoom??zoom)-zoom;
    if (!draw || reduced.matches || document.hidden || (!dx && !dy && !dz)) {
      Object.assign(view,{lon:to.lon,lat:to.lat,zoom:to.zoom??zoom});
      render();
      return Promise.resolve();
    }
    return new Promise(resolve=>{
      turn={resolve};
      function tick(time) {
        const t=reduced.matches || document.hidden ? 1 : clamp((time-start)/490,0,1);
        const s=t*t*(3-2*t);
        const pose={lon:wrap(lon+dx*s),lat:lat+dy*s,zoom:zoom+dz*s};
        // Keep at most one frame in flight. Project the racks only when
        // the matching terrain arrives, skipping frames on slower devices.
        if(worker&&t>0&&t<1){
          if(!pending){pending=turn;worker.postMessage({...pose,size:336,preview:true})}
        }else{
          Object.assign(view,pose);
          render(t<1);
        }
        if(t<1) turn.frame=requestAnimationFrame(tick);
        else {turn=null;resolve()}
      }
      tick(start);
    });
  }
  function reset() {interrupt();orient(center)}
  $("enlarge").onclick=()=>{
    interrupt();
    const site=sites.find(m=>m.id===selected);
    orient(view.zoom>1.01?center:{lon:site?.lon??view.lon,lat:site?.lat??view.lat,zoom:2.45});
  };
  $("relocate").querySelector("button").onclick=$("home-camera").onclick=reset;
  function hit(event) {
    const {left,top}=canvas.getBoundingClientRect();
    return hits.find(h=>Math.hypot(event.clientX-left-h.x,event.clientY-top-h.y+h.r*.32)<Math.max(18,h.r));
  }
  canvas.onpointerdown=e=>{
    if (!e.isPrimary || e.button!==0) return;
    interrupt();
    stop();
    drag={id:e.pointerId,x:e.clientX,y:e.clientY,lon:view.lon,lat:view.lat};
    canvas.setPointerCapture(e.pointerId);
  };
  canvas.onpointermove=e=>{
    if (!drag) {canvas.style.cursor=hit(e)?"pointer":"grab";return}
    if (drag.id!==e.pointerId) return;
    const dx=e.clientX-drag.x,dy=e.clientY-drag.y;
    if (!drag.moved && Math.hypot(dx,dy)<4) return;
    drag.moved=true;
    view.lon=wrap(drag.lon-dx*.32/view.zoom);
    view.lat=clamp(drag.lat+dy*.28/view.zoom,-74,74);
    cancelAnimationFrame(frame);
    frame=requestAnimationFrame(()=>render(true));
  };
  canvas.onpointerup=canvas.onpointercancel=canvas.onlostpointercapture=e=>{
    if (!drag || drag.id!==e.pointerId) return;
    const target=!drag.moved && e.type==="pointerup" && hit(e);
    stop();
    if (target) choose(target.id);
    else render();
  };
  function mount() {
    if (!terrain || !bound) return;
    draw=makeAtlas(canvas,terrain,sites);
    $("map-status").hidden=true;
    canvas.dataset.ready=terrain.samples===12?"true":"preview";
  }
  function bind(directory) {
    stop();
    labels.clear();
    related.clear();
    selected=cross=null;
    route.setAttribute("hidden","");
    route.firstElementChild.removeAttribute("d");
    hits=[];
    sites=[];
    $("sites").replaceChildren();
    $("technician").hidden=$("relocate").hidden=true;
    bound=!!directory;
    home=directory?.home?.location && directory.home.id;
    if (!directory) {draw=null;canvas.width=1;delete canvas.dataset.ready;return}
    failed=false;
    if(!terrain)$("map-status").textContent="正在加载地球…";
    for (const device of directory.devices) {
      if (!device.location) continue;
      const {id,key,location,home}=device;
      const name=[location.place,key].filter(Boolean).join(" ");
      const label=button(name,null,()=>choose(id),"site-label");
      label.dataset.id=id;
      label.hidden=true;
      label.title=name+" · "+location.area+"级示意位置";
      labels.set(id,label);
      $("sites").append(label);
      sites.push({id,key,...location,home});
    }
    $("geography").textContent=sites.length+" 台有位置 · "+(directory.devices.length-sites.length)+" 台未标位置";
    $("relocate").firstElementChild.textContent=(directory.home?.location?.place??"")+"管理机在视野外";
    mount();
    load();
  }
  function show(visible) {
    active=visible;
    if (!active) {stop();return}
    load();
  }
  function load(){
    // Keep the large terrain response off the connection until the directory is ready.
    if(!active||loading||failed||terrain?.samples===12||(terrain&&!bound))return;
    loading=loadMap().then(data=>{
      loading=null;
      if(worker){
        worker.onmessage=worker.onerror=null;
        worker.terminate();
        worker=null;pending=false;
      }
      terrain=data;sharpen();mount();render(!!turn||!!drag);
      $("home-camera").disabled=$("enlarge").disabled=false;
      if(terrain.samples!==12)load();
    }).catch(()=>{
      loading=null;
      if(!bound)return;
      failed=true;
      if(terrain){
        $("geography").textContent+=" · 地形预览";
        return;
      }
      $("map-status").textContent="地形加载失败，仍可使用资源目录。";
      $("home-camera").disabled=$("enlarge").disabled=true;
    });
  }
  function select(id,focus,links,pair) {
    const changed=selected!==id;
    selected=id;
    related=links;cross=pair;
    for(const [key,label] of labels){
      label.classList.toggle("related",related.has(key)&&key!==id);
      if(related.has(key))label.setAttribute("aria-description","与所选资源关联");
      else label.removeAttribute("aria-description");
    }
    const site=sites.find(m=>m.id===id);
    if (focus && site) orient(site);
    else if(changed || !turn) {stop();render()}
    else drawRoute();
  }
  new ResizeObserver(()=>render(!!turn||!!drag)).observe(stage);
  return {bind,show,point,orient,select,stop,redraw:()=>render(),home:()=>home,
    pose:()=>({lon:view.lon,lat:view.lat,zoom:view.zoom}),label:id=>labels.get(id),
    restore:pose=>{stop();Object.assign(view,pose);render()}};
}
