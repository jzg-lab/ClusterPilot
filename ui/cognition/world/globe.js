import {$,button} from "../view.js";
import {makeAtlas} from "../../prototype/atlas.js";
import {loadTerrain} from "../../prototype/relief.js";

export const reduced = matchMedia("(prefers-reduced-motion: reduce)");
const clamp=(v,lo,hi)=>Math.max(lo,Math.min(hi,v));
const wrap=degrees=>((degrees%360)+540)%360-180;
const center={lon:96,lat:29,zoom:1};

export function globe({choose, moved, interrupt}) {
  const stage=$("sight"),canvas=stage.querySelector("canvas");
  const view={...center,light:"porcelain",time:1.9,stage:"idle",progress:0,approach:0,
    layers:{clouds:true,waves:true,grid:false,link:false},emphasis:{}};
  const labels=new Map();
  let draw,sites=[],hits=[],home,selected,drag,frame,turn,terrain,active=false,bound=false;
  const point=id=>{
    const hit=hits.find(m=>m.id===id);
    return hit && {x:hit.x-hit.r*.56,y:hit.y+hit.r*.18,size:hit.r*.77};
  };
  function park() {
    const a=point(home), desk=$("technician"), balloon=$("speech");
    desk.hidden=!a;
    $("relocate").hidden=!!a || home==null || !draw;
    if (!a) return;
    const x=clamp(a.x,9,stage.clientWidth-9);
    desk.style.setProperty("--size",a.size+"px");
    desk.style.left=x+"px";
    desk.style.top=a.y+"px";
    balloon.hidden=a.y<a.size*1.5+45;
    balloon.style.left=(clamp(x,50,stage.clientWidth-50)-x)+"px";
    moved();
  }
  function placeLabels(width,height) {
    const boxes=hits.map(h=>[h.x-h.r*.8,h.y-h.r,h.r*1.47,h.r*1.4]);
    const a=point(home);
    if (a) boxes.push([a.x-50,a.y-1.5*a.size-49,100,44]);
    for (const [id,label] of labels) {
      const hit=hits.find(m=>m.id===id);
      label.hidden=!hit;
      if (!hit) continue;
      label.setAttribute("aria-pressed",id===view.focus);
      const {x,y,r}=hit,w=label.offsetWidth,h=label.offsetHeight;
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
  function render(fast=false) {
    if (!active || !draw) return;
    const width=canvas.clientWidth,height=canvas.clientHeight;
    if (width<10 || height<10) return;
    const ratio=clamp(devicePixelRatio,1.5,2),base=Math.min(width*.96,height*.915)*view.zoom;
    if (canvas.width!==Math.round(width*ratio)) canvas.width=Math.round(width*ratio);
    if (canvas.height!==Math.round(height*ratio)) canvas.height=Math.round(height*ratio);
    view.focus=selected;
    for (const m of sites) view.emphasis[m.id]=view.focus===m.id ? .6 : 0;
    hits=draw(view,{ratio,dx:width/2,dy:height*.475,base,scale:base/1000,fast})
      .filter(m=>m.x>4 && m.x<width-4 && m.y>8 && m.y<height-6);
    park();
    placeLabels(width,height);
    const near=view.zoom>1.01;
    $("viewport").dataset.near=near;
    $("enlarge").setAttribute("aria-pressed",near);
    $("enlarge").textContent=near?"完整地球":"放大查看";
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
    if (!active || !to || !draw) return Promise.resolve();
    const start=performance.now(),{lon,lat,zoom}=view;
    const dx=wrap(to.lon-lon),dy=to.lat-lat,dz=(to.zoom??zoom)-zoom;
    return new Promise(resolve=>{
      turn={resolve};
      function tick(time) {
        const t=reduced.matches || document.hidden ? 1 : clamp((time-start)/490,0,1);
        const s=t*t*(3-2*t);
        Object.assign(view,{lon:wrap(lon+dx*s),lat:lat+dy*s,zoom:zoom+dz*s});
        render(t<1);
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
    canvas.dataset.ready="true";
    render();
  }
  function bind(directory) {
    stop();
    labels.clear();
    hits=[];
    sites=[];
    $("sites").replaceChildren();
    $("technician").hidden=$("relocate").hidden=true;
    bound=!!directory;
    home=directory?.home?.location && directory.home.id;
    if (!directory) {draw=null;canvas.width=1;delete canvas.dataset.ready;return}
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
  }
  function show(visible) {
    active=visible;
    if (!active) {stop();return}
    if (terrain) {render();return}
    loadTerrain().then(data=>{terrain=data;mount()}).catch(()=>{
      $("map-status").textContent="地形加载失败，仍可使用资源目录。";
      $("home-camera").disabled=$("enlarge").disabled=true;
    });
  }
  function select(id,focus=false) {
    selected=id;
    const site=sites.find(m=>m.id===id);
    if (focus && site && (!point(id) || view.zoom>1.01)) orient(site);
    else render();
  }
  new ResizeObserver(()=>render()).observe(stage);
  return {bind,show,point,orient,select,stop,redraw:()=>render(),home:()=>home,
    pose:()=>({lon:view.lon,lat:view.lat,zoom:view.zoom}),label:id=>labels.get(id),
    restore:pose=>{stop();Object.assign(view,pose);render()}};
}
