import * as THREE from "../node_modules/three/build/three.module.js";
import {createModel} from "../prototype/models.js";
import {createWorld,placeLabels} from "../prototype/world.js";
import {places} from "../prototype/atlas.js";
import {finishes} from "./data.js";

const clamp = (n,min=0,max=1)=>Math.min(max,Math.max(min,n));
const ease = n => 1 - Math.pow(1-clamp(n),3);
const motion = matchMedia("(prefers-reduced-motion: reduce)");
const up = new THREE.Vector3(0,1,0);
const view = {
  room: {center:[-2.43,1.48,-.05], width:9.4,height:7.25, offset:[8.6,5.25,9.1]},
  project: {center:[-2.72,2.22,.04],width:7.72,height:6.86,offset:[6.4,5.8,9.1]}
};

export function makeStage(host, onSelect, onUnavailable) {
  let renderer, scene, camera, kind, displayKey, point, layers, cover, rails, pointer, frame;
  let yaw = 0, zoom = 1, progress = 1, markers = [], gone = false;
  const anchorRoot = host.querySelector("#anchors");
  const ray = new THREE.Raycaster();
  try {
    renderer = new THREE.WebGLRenderer({alpha:true,antialias:true,powerPreference:"low-power"});
  } catch { return null; }
  renderer.setPixelRatio(Math.min(devicePixelRatio || 1,1.6));
  renderer.outputColorSpace=THREE.SRGBColorSpace;
  renderer.toneMapping=THREE.ACESFilmicToneMapping;
  renderer.toneMappingExposure=1.14;
  renderer.shadowMap.enabled=true;
  renderer.shadowMap.type=THREE.PCFSoftShadowMap;
  const canvas=renderer.domElement;
  canvas.setAttribute("aria-hidden","true");
  host.prepend(canvas);
  const world = createWorld(host, {
    study:true,
    onSelect:hit=>onSelect(hit.key),
    onView(hits,size){
      placeLabels(markers.filter(m=>m.id),hits,size);
    },
    onError(error){
      console.warn("Unable to draw the globe", error);
      clear();
      onUnavailable(false);
    }
  });
  canvas.addEventListener("webglcontextlost", event=>{
    event.preventDefault();
    gone=true;
    clear();
    onUnavailable(false);
  });
  canvas.addEventListener("webglcontextrestored",()=>{
    gone=false;
    onUnavailable(true);
  });

  function clear(){
    cancelAnimationFrame(frame);
    world.hide();
    pointer=null;
    markers=[];
    anchorRoot.replaceChildren();
    displayKey=null;
    scene?.traverse(obj=>{
      obj.geometry?.dispose();
      if(obj.material) {
        for(const material of [obj.material].flat()){
          material.map?.dispose();
          material.dispose();
        }
      }
      obj.shadow?.dispose();
    });
    scene?.clear();
    scene=camera=cover=rails=layers=null;
    renderer.renderLists.dispose();
    if(!gone)renderer.clear();
  }
  function marker(object,id,text,direction){
    const button=document.createElement("button");
    const label=document.createElement('span');
    label.textContent=text;
    button.append(label);
    button.className="tag "+direction;
    button.hidden=direction==="city";
    button.dataset.anchor=id;
    button.title=text;
    button.onclick=()=>onSelect(id);
    anchorRoot.append(button);
    markers.push({button,object,id:places.find(place=>place.key===id)?.id});
  }

  function draw(){
    if(kind==="earth")return world.resize();
    const w=host.clientWidth,h=host.clientHeight;
    if (!w||!h||gone||!scene) return;
    const size = new THREE.Vector2();
    renderer.getSize(size);
    if(size.x!==w || size.y!==h) renderer.setSize(w,h,false);
    const cameraView=view[kind];
    const height=Math.max(cameraView.height,cameraView.width*h/w);
    const width=height*w/h;
    camera.top=height/2;camera.bottom=-height/2;
    camera.left=-width/2;camera.right=width/2;
    camera.zoom=zoom;
    camera.position.fromArray(cameraView.offset).applyAxisAngle(up,yaw).add(point);
    camera.lookAt(point);
    camera.updateProjectionMatrix();
    renderer.render(scene,camera);
    for(const {button,object} of markers){
      const p=object.getWorldPosition(new THREE.Vector3());
      p.project(camera);
      const x=w*(1+p.x)/2, y=h*(1-p.y)/2;
      button.hidden=x<0 || x>w || y<0 || y>h || (kind==="project" && progress<.88);
      if(button.hidden)continue;
      const left=button.classList.contains("west")?x-button.offsetWidth-16:x+16;
      button.style.left=clamp(left,8,w-button.offsetWidth-8)+"px";
      button.style.top=clamp(y-16,6,h-button.offsetHeight-6)+"px";
    }
  }

  function trace(id, fraction=0){
    if(kind!=="earth")return;
    world.trace(({home:"source",B:"relay",C:"target"})[id]??"idle",fraction);
    for(const {button} of markers)button.classList.toggle("chosen",button.dataset.anchor===id);
  }

  function pose(value){
    progress=value;
    const rise=ease(progress*1.25);
    cover.position.y=1.22+2.66*rise;
    cover.rotation.x=-.04*rise;
    for (const rail of rails) {
      rail.scale.y=.25+.75*rise;
      rail.position.y=.28+3.55*rail.scale.y/2;
    }
    layers.forEach(({tray,y,selected},i)=>{
      const t=ease((progress-.10-.06*i)/(.90-.06*i));
      const closed=.4+(layers.length-1-i)*.29;
      tray.position.y=closed+(y-closed)*t;
      tray.position.z=(selected ? .38 : .08)*t;
    });
    draw();
  }
  function animate(to,done){
    cancelAnimationFrame(frame);
    const from=progress, start=performance.now();
    const duration=motion.matches?0:(to?400:280)*Math.abs(to-from);
    function step(now){
      const t=duration?clamp((now-start)/duration):1;
      pose(from+(to-from)*t);
      if(t<1)frame=requestAnimationFrame(step);
      else done?.();
    }
    step(start);
  }
  function show({name, items, device, active, light, position, animateOpen}){
    if(gone)return;
    const opts={slot:device.slot,finish:device.finish==="silver"?undefined:finishes[device.finish]};
    opts.layers=(name==="project"?items:[]).map((row,i)=>({...row, y:.75+1.03*(items.length-i-1), title:row.customer+" · "+row.title,sub:row.id+" · "+row.role,selected:active===row.id}));
    const key=JSON.stringify([name,opts,light,name==="earth"?device.space:null]);
    yaw=position?.yaw??0;zoom=position?.zoom??1;
    if (key===displayKey) {
      if(kind==="earth"){ world.show(light,position); return; }
      if(kind==="room"){
        const {button}=markers[0];
        button.title=device.name;
        button.firstElementChild.textContent=device.name;
      }
      if (kind==="project" && progress<1) animate(1);
      else draw();
      return;
    }
    clear();
    kind=name;
    displayKey=key;
    if(kind==="earth"){
      canvas.remove();
      marker(null,"home",device.space+" · 未定位","bookmark");
      for (const place of places) marker(null,place.key,place.key==="B"?"香港 B":"东京 C","city");
      world.show(light,position);
      return;
    }
    if(!canvas.isConnected)host.prepend(canvas);
    point=new THREE.Vector3(...view[kind].center);
    ({scene,camera}=createModel(kind==="room"?"workspace":kind,light,opts));
    const byName=n=>scene.getObjectByName(n);
    if(kind==="room"){
      marker(byName("device"),"d1",device.name,device.slot==="left"?"west":"east");
    } else {
      cover=byName("cover"); rails=scene.getObjectsByProperty("name","rail");
      layers=opts.layers.map(layer=>({...layer,tray:byName(layer.id)}));
      for(const layer of layers)marker(layer.tray,layer.id,layer.title,layer.selected?"east chosen":"east");
      progress=animateOpen?0:1;
      animate(1);
      return;
    }
    draw();
  }
  function control(action){
    if(kind==="earth"){
      if(action==="reset")world.reset();
      if(action==="in"||action==="out")world.zoomBy(action==="in"?1.15:1/1.15);
      if(action==="left"||action==="right")world.rotate(action==="left"?-8:8,0);
      return;
    }
    if(action==="reset"){yaw=0;zoom=1;}
    if(action==="in")zoom=clamp(zoom*1.15,.74,1.65);
    if(action==="out")zoom=clamp(zoom/1.15,.74,1.65);
    if(action==="left"||action==="right")yaw+=(action==="left"?-1:1)*.17;
    draw();
  }
  host.addEventListener("keydown",event=>{
    if(event.target!==host)return;
    const op=({ArrowLeft:"left",ArrowRight:"right","+":"in","=":"in","-":"out","0":"reset"})[event.key];
    if(op){event.preventDefault();control(op);}
  });
  canvas.addEventListener("pointerdown",e=>{
    if(!e.isPrimary||e.button!==0)return;
    pointer={id:e.pointerId,x:e.clientX,y:e.clientY,yaw};
    canvas.setPointerCapture(e.pointerId);
  });
  canvas.addEventListener("pointermove",e=>{
    if(pointer?.id!==e.pointerId)return;
    const dx=e.clientX-pointer.x;
    if (Math.abs(dx)>4) {
      pointer.drag=true;
      yaw=pointer.yaw-dx*.007;
      draw();
    }
  });
  canvas.addEventListener("pointercancel",()=>{pointer=null;});
  canvas.addEventListener("pointerup",e=>{
    if(pointer?.id!==e.pointerId)return;
    const p=pointer;pointer=null;
    if(p.drag || !scene || Math.abs(e.clientY-p.y)>5)return;
    const rect=canvas.getBoundingClientRect();
    ray.setFromCamera({x:2*(e.clientX-rect.left)/rect.width-1,y:1-2*(e.clientY-rect.top)/rect.height},camera);
    let obj=ray.intersectObjects(scene.children,true)[0]?.object;
    while(obj){
      const anchor=markers.find(row=>row.object===obj);
      if(anchor){onSelect(anchor.button.dataset.anchor);break;}
      obj=obj.parent;
    }
  });
  const observer=new ResizeObserver(draw);
  observer.observe(host);
  window.addEventListener("pagehide",()=>{observer.disconnect();clear();});
  window.addEventListener("pageshow",e=>{if(e.persisted){observer.observe(host);onUnavailable(!gone);}});
  return {show,clear,control,trace,position:()=>kind==="earth"?world.position():({yaw,zoom}),reopen:()=>{
    if(kind==="project" && scene)animate(1);
  },close:done=>{
    if(kind==="project" && scene)animate(0,done);
    else done();
  }};
}
