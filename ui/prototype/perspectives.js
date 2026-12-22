import * as THREE from "../node_modules/three/build/three.module.js";
import {createModel,disposeScene} from "./models.js";
import {assistant, monitor, studio, plant, shade} from "./miniatures.js";
import {projects, resourceRows} from "./world-data.js";
import {composition, leads, locator, pitch} from "./atelier.js";

const motion = matchMedia("(prefers-reduced-motion: reduce)");
const ease = t => t*t*(3-2*t);
const lerp = THREE.MathUtils.lerp;

export function perspectives(host, renderer, light, onPick, ambientPaused) {
  const kit=createModel("collection",light);
  const {scene,shadowCamera}=kit;
  renderer.shadowMap.enabled=true;
  renderer.shadowMap.type=THREE.PCFShadowMap;
  const stage=new THREE.Group();
  scene.add(stage);
  const camera=new THREE.OrthographicCamera(-1,1,1,-1,.1,14000);
  camera.position.set(0,5000*Math.sin(pitch),5000*Math.cos(pitch));
  camera.lookAt(0,0,0);
  camera.userData.target=new THREE.Vector3();
  const anchors=document.getElementById("anchors");
  const layer=document.createElementNS("http://www.w3.org/2000/svg","svg");
  layer.setAttribute("aria-hidden","true");
  layer.classList.add("relation-lines");
  const cache=new Map();
  const ray=new THREE.Raycaster(),pointer=new THREE.Vector2();
  let width,height,left,top,bottom,layout,state,animation,cables,zoom=1,spin=0,closed=false;
  let blinkTimer,blinkFrame;
  const paused=()=>ambientPaused()||motion.matches||document.hidden||document.body.dataset.flight||animation||document.querySelector("#world-dialog[open]");
  function blink() {
    if(closed)return;
    const face=layout?.items.map(item=>cache.get(item.key).face).find(Boolean);
    if(face&&!paused()&&!response) {
      const start=performance.now();
      function step(now) {
        const t=paused()||response?1:THREE.MathUtils.clamp((now-start)/165,0,1);
        face.blink(Math.sin(t*Math.PI));
        if(!paused())renderer.render(scene,camera);
        if(t<1)blinkFrame=requestAnimationFrame(step);
      }
      blinkFrame=requestAnimationFrame(step);
    }
    if(face&&!motion.matches)blinkTimer=setTimeout(blink,5300);
  }
  const point=new THREE.Vector3();
  const panel=document.getElementById("insight");
  let highlighted, pointedStep, response;
  function highlightLinks(key) {
    for(const wire of cables.children) {
      const id=wire.userData.link;
      if(!id)continue;
      const item=cache.get(id);
      const selected=item.root.userData.current;
      const pointed=key===id;
      const all=key==="project:"+state.project||key==="studio:studio";
      wire.material.emissiveIntensity=pointed ? .89 : all||selected ? .46 : .03;
      item.marker.visible=selected||pointed;
      item.marker.material.opacity=pointed?1:.88;
    }
  }
  // Keep the hit area stable. A choice in text should point to the same
  // physical part as hovering the model, even without motion.
  function hint(key,step) {
    if(closed||(highlighted===key&&pointedStep===step)||document.body.dataset.flight||animation)return;
    highlighted=key;
    pointedStep=step;
    const project=projects[state.project];
    for(const pin of anchors.querySelectorAll("button"))pin.classList.toggle("pointed",pin.dataset.object===key);
    for(const btn of panel.querySelectorAll("[data-go]")) {
      const go=btn.dataset.go;
      const matchesItem=keyFor(go)===key;
      // Two records can share one machine. Pointing to a single step
      // should never make its neighbour look like an additional selection.
      const match=go.startsWith("record:")?
        (step?go===step:go==="record:"+state.request&&(matchesItem||key==="agent:"+project.agent)):
        matchesItem||state.lens==="org"&&go.startsWith("projects:")&&key==="agent:"+projects[go.split(":")[1]].agent;
      btn.classList.toggle("pointed",Boolean(match));
    }
    const target=layout.items.find(item=>item.key===key);
    highlightLinks(key);
    layout.metrics?.forEach(({pin},i)=>layer.children[i].classList.toggle("pointed",pin.dataset.object===key));
    cancelAnimationFrame(response);
    const animations=[];
    const change=(obj,axis,end)=>{
      const start=obj[axis];
      if(start!==end)animations.push(t=>obj[axis]=lerp(start,end,t));
    };
    for (const item of layout.items) {
      const {root,face,stack}=cache.get(item.key);
      const over=!motion.matches&&item===target;
      if(face) {
        const aim=target&&!motion.matches?(target.x-item.x)/layout.unit:0;
        change(face.head.rotation,"y",aim ? THREE.MathUtils.clamp(aim*.26,-.68,.68) : over ? .16 : 0);
        change(face.head.rotation,"x",-.13+(aim ? .13 : over ? -.11 : 0));
        const from=face.active??0, end=+over;
        if(from!==end)animations.push(t=>face.gesture(face.active=lerp(from,end,t)));
      }
      if(stack&&layout.metrics)stack.modules.forEach((m,i)=>{
        change(m.position,"z",!motion.matches&&key==="metric:"+(2-i) ? .105:0);
      });
      change(root.scale,"x",item.scale*(over?1.034:1));
      change(root.scale,"y",item.scale*(over?1.034:1));
      change(root.scale,"z",item.scale*(over?1.034:1));
    }
    response=null;
    if(!animations.length) {renderer.render(scene,camera);return;}
    const start=performance.now();
    function tick(now) {
      const t=motion.matches?1:Math.min(1,Math.max(0,(now-start)/185));
      for(const apply of animations)apply(ease(t));
      renderer.render(scene,camera);
      response=t<1?requestAnimationFrame(tick):null;
    }
    response=requestAnimationFrame(tick);
  }
  function keyFor(command) {
    if(command==="clients")return "studio:studio";
    if(command?.startsWith("record:")) {
      const r=projects[state.project].steps.find(step=>step.id===command.split(":")[1]);
      if(r)return "device:"+r.device;
    }
    if(["preview","versions","review"].includes(command))return "project:"+state.project;
    if(command==="ask")return "agent:"+projects[state.project].agent;
    return command?.replace(/^projects:/,"project:").replace(/^(resources|node):/,"device:").replace(/^agents:/,"agent:");
  }
  function panelHint(event) {
    const go=event.target.closest("[data-go]")?.dataset.go;
    hint(keyFor(go),go?.startsWith("record:")?go:undefined);
  }
  const unpoint=()=>hint();
  panel.addEventListener("pointerover",panelHint);
  panel.addEventListener("pointerleave",unpoint);
  panel.addEventListener("focusin",panelHint);
  panel.addEventListener("focusout",unpoint);
  function projected(obj,offset=0) {
    obj.getWorldPosition(point);
    point.y+=offset;
    point.project(camera);
    return [(1+point.x)*width/2,(1-point.y)*height/2];
  }
  function line(d) {
    const path=document.createElementNS(layer.namespaceURI,"path");
    path.setAttribute("d",d);
    layer.append(path);
  }
  function makePin(key,label,detail,arrangement) {
    const btn=document.createElement("button");
    btn.className="world-pin "+arrangement;
    btn.dataset.object=key;
    btn.append(label);
    if (detail) {
      const small=document.createElement("small");
      small.textContent=detail;
      btn.append(small);
    }
    btn.onclick=()=>onPick(key);
    btn.onpointerenter=btn.onfocus=()=>hint(key);
    btn.onpointerleave=btn.onblur=unpoint;
    anchors.append(btn);
    return btn;
  }
  function ensure(key) {
    if (cache.has(key)) return cache.get(key);
    const [type,id]=key.split(":");
    const root=new THREE.Group();
    root.userData.asset=key;
    stage.add(root);
    const item={root};
    if(type==="project") monitor(root,id,kit,()=>{if(!closed&&!animation) render();});
    if(type==="device") {
      item.device=kit.device(root,id);
      if(id!=="laptop")shade(root,.34,-.22,3.25,2.64,id==="workspace" ? .26 : .46);
      if(item.device.controller?.modules) {
        item.stack=item.device.controller;
        item.stack.modules.forEach((part,i)=>part.userData.metric="metric:"+(2-i));
      }
    }
    if(type==="agent") item.face=assistant(root,id,kit);
    if(type==="plant") plant(root,id,kit);
    if(type==="studio") studio(root,kit);
    if(type==="device"||type==="project")item.marker=locator(root,key);
    cache.set(key,item);
    return item;
  }
  // During a change of scene the selected device leaves its layout group
  // temporarily. Follow the moving model, not the empty destination slot.
  function anchorFor(item) {
    const object=cache.get(item.key);
    return object.device?.root ?? object.root;
  }
  // Rectangles already occupied by a measurement, control or nearer label
  // supply the next closest candidate edges. Work in viewport coordinates,
  // even when a user has scrolled down in a short landscape window.
  function placeCaption(pin,goalX,goalY,occupied) {
    const w=pin.offsetWidth,h=pin.offsetHeight;
    const xs=[goalX-w/2],ys=[goalY];
    for(const r of occupied) {
      xs.push(r.x-w-6,r.x+r.w+6);
      ys.push(r.y-h-5,r.y+r.h+5);
    }
    let best;
    for(const y of ys)for(const x of xs) {
      const rect={
        x:THREE.MathUtils.clamp(x,left+4,width-w-4),
        y:THREE.MathUtils.clamp(y,top+4,height-bottom-h),w,h
      };
      const cost=(rect.x-xs[0])**2+2*(rect.y-goalY)**2;
      if(best&&best.cost<=cost)continue;
      if(!occupied.some(r=>rect.x+w+3>r.x&&rect.x<r.x+r.w+3&&rect.y+h+3>r.y&&rect.y<r.y+r.h+3)) {
        best={...rect,cost};
      }
    }
    if(!best)best={x:THREE.MathUtils.clamp(xs[0],left+4,width-w-4),y:top+4,w,h};
    pin.style.left=best.x+w/2+"px";
    pin.style.top=best.y+"px";
    occupied.push(best);
  }
  function labelLayout() {
    if(closed||!layout)return;
    const small=layout.compact;
    anchors.classList.toggle("compact",small);
    const controls=host.querySelector(".scene-controls");
    const occupied=[{x:controls.offsetLeft,y:controls.offsetTop,w:controls.offsetWidth,h:controls.offsetHeight}];
    const paths=layer.children;
    if(layout.metrics) {
      const first=layout.items[0];
      const anchor=anchorFor(first);
      const base=anchor.getWorldScale(point).x*camera.zoom;
      const [originX]=projected(anchor);
      // Anchor the middle label, then keep all three buttons apart even
      // when the user zooms out or the phone is held horizontally.
      const mid=layout.metrics[1];
      const gap=Math.min((height-top-bottom-mid.pin.offsetHeight-12)/2,Math.max(base*.59,mid.pin.offsetHeight+6));
      const pad=mid.pin.offsetHeight/2+6;
      const anchorY=projected(mid.anchor,.13*base)[1];
      const middle=THREE.MathUtils.clamp(anchorY,top+pad+gap,height-bottom-pad-gap);
      layout.metrics.forEach(({anchor,pin},index)=>{
        const [x,y]=projected(anchor,.13*base);
        const labelX=Math.min(width-pin.offsetWidth-6,originX+base*(small?1.03:1.09));
        const labelY=middle+(index-1)*gap;
        pin.style.left=labelX+"px";
        pin.style.top=labelY+"px";
        occupied.push({x:labelX,y:labelY-pin.offsetHeight/2,w:pin.offsetWidth,h:pin.offsetHeight});
        const edge=x+base*.61;
        paths[index].setAttribute("d","M"+edge+","+y+" L"+(labelX-10)+","+labelY+" H"+labelX);
      });
    }
    for (const item of layout.items) {
      if (!item.pin) continue;
      const [x,y]=projected(anchorFor(item));
      const size=item.scale*zoom;
      const studio=item.key==="studio:studio";
      const above=studio||item.key==="device:tokyo"&&state.lens!=="resources";
      const offset=state.lens==="agents"&&item.key.startsWith("agent:")?-.55*size:0;
      const extra=above?-(studio?2.48:1.84)*size-item.pin.offsetHeight-14:
        size*(item.key.startsWith("device") ? .53 : .31)+7;
      item.pin.classList.toggle("above",above);
      placeCaption(item.pin,x+offset,y+extra,occupied);
    }
  }
  function render() {
    if(closed||!layout) return;
    renderer.render(scene,camera);
    labelLayout();
  }
  function apply(object, pose) {
    object.pose=pose;
    object.root.visible=pose.scale>.1;
    object.root.position.set(pose.x,pose.lift??0,pose.z);
    object.root.rotation.y=pose.yaw;
    object.root.scale.setScalar(Math.max(.001,pose.scale));
    object.stack?.setExpanded(pose.expand);
  }
  function pointToStep() {
    const r=projects[state.project].steps.find(s=>s.id===state.request);
    for(const {key,pin} of layout.items) {
      const item=cache.get(key);
      const selected=(["agents","projects"].includes(state.lens)&&key==="device:"+r?.device)||
        (state.lens==="org"&&key==="project:"+state.project);
      item.root.userData.current=selected;
      if(item.marker)item.marker.visible=false;
      if(!pin)continue;
      if(selected)pin.setAttribute("aria-current","true");
      else pin.removeAttribute("aria-current");
    }
    highlightLinks(highlighted);
  }
  function arrange(animate) {
    const settled=!animation;
    cancelAnimationFrame(animation);
    cancelAnimationFrame(response);
    cancelAnimationFrame(blinkFrame);
    clearTimeout(blinkTimer);
    response=animation=null;
    highlighted=pointedStep=undefined;
    for(const {stack,face} of cache.values()){
      if(face) {
        face.head.rotation.set(-.13,0,0);
        face.gesture(face.active=0);
        face.blink(0);
      }
      stack?.modules.forEach(part=>part.position.z=0);
    }
    for(const button of panel.querySelectorAll(".pointed"))button.classList.remove("pointed");
    const available=height-top-bottom;
    const next=composition(state,width-left,available);
    // Changing between a project and its agent only changes the focus.
    // Do not switch off the wiring or blink the labels of stationary nodes.
    const refocus=animate&&settled&&layout?.unit===next.unit&&next.links.length>0&&
      next.items.length===layout.items.length&&next.items.every((item,i)=>item.key===layout.items[i].key);
    if(refocus) {
      for(const pin of anchors.querySelectorAll("button:not([data-object^='device:'])"))pin.remove();
      for(const pin of anchors.querySelectorAll(".pointed"))pin.classList.remove("pointed");
    } else {
      anchors.replaceChildren(layer);
      layer.replaceChildren();
    }
    const previous=layout;
    layout=next;
    const origin=stage.position.clone();
    const fromSpin=stage.rotation.y,fromZoom=stage.scale.x;
    const center=stageCenter();
    if(!refocus){
      if(cables) {
        stage.remove(cables);
        disposeScene(cables);
      }
      cables=leads(layout);
      stage.add(cables);
    }
    const moves=[];
    for (const item of layout.items) {
      const object=ensure(item.key);
      const from=object.root.visible&&object.pose?{...object.pose,scale:object.root.scale.x}:
        {...item,scale:0,z:item.z+40,yaw:item.yaw-.25,expand:0};
      moves.push({object,from,to:item});
      if(refocus&&object.device)item.pin=previous.items.find(m=>m.key===item.key).pin;
      else if(item.title)item.pin=makePin(item.key,item.title,item.hint,"caption");
      if (object.stack&&state.lens==="resources") {
        layout.metrics=resourceRows(state.device).map(([label,value],i)=>{
          const anchor=object.stack.modules[2-i];
          const pin=makePin("metric:"+i,label,value,"metric");
          line("");
          return {pin,anchor};
        });
      }
    }
    for(const object of cache.values()){
      if(object.root.visible && !moves.some(m=>m.object===object)) {
        const from=object.pose;
        moves.push({object,from,to:{...from,scale:0,z:from.z-30}});
      }
    }
    pointToStep();
    if(!motion.matches&&layout.items.some(item=>item.key.startsWith("agent:")))blinkTimer=setTimeout(blink,2480);
    const start=performance.now();
    const duration=animate&&!motion.matches&&!document.hidden?580:0;
    function tick(now) {
      const t=duration&&!motion.matches?Math.min(1,Math.max(0,(now-start)/duration)):1;
      const ratio=ease(t);
      stage.position.lerpVectors(origin,center,ratio);
      stage.rotation.y=lerp(fromSpin,spin,ratio);
      stage.scale.setScalar(lerp(fromZoom,zoom,ratio));
      if(!refocus) {
        const draw=ease(THREE.MathUtils.clamp((t-.48)/.52,0,1));
        for(const {geometry} of cables.children)geometry.setDrawRange(0,Math.round(draw*geometry.index.count/3)*3);
      }
      for (const {object,from,to} of moves) {
        if(t===1) {apply(object,to);continue;}
        const pose={};
        for(const k of ["x","z","scale","yaw","expand"]) pose[k]=lerp(from[k],to[k],ratio);
        pose.lift=Math.sin(Math.PI*t)*Math.min(46,Math.abs(to.x-from.x)*.14);
        apply(object,pose);
      }
      anchors.style.opacity=t===1||refocus?"":String(ease(Math.max(0,(t-.45)/.55)));
      render();
      if(t<1) animation=requestAnimationFrame(tick);
      else {animation=null; delete host.dataset.arranging;}
    }
    if(duration) host.dataset.arranging=state.lens;
    tick(start);
  }
  function stageCenter(){
    return new THREE.Vector3(left/2+layout.shift*zoom,0,((top-bottom)/2+layout.offset*zoom)/Math.sin(pitch));
  }
  function sizeCamera() {
    const changed=width!==host.clientWidth||height!==host.clientHeight;
    width=host.clientWidth; height=host.clientHeight;
    const stacked=matchMedia("(max-width:780px), (max-height:560px)").matches;
    const brief=panel.querySelector(".scene-brief");
    left=stacked?0:brief.offsetLeft+brief.offsetWidth;
    top=stacked?48:0;
    bottom=stacked?4:36;
    if(changed)renderer.setSize(width,height,false);
    camera.left=-width/2; camera.right=width/2;
    camera.top=height/2; camera.bottom=-height/2;
    camera.updateProjectionMatrix();
    const span=Math.max(width,height)*.89;
    shadowCamera.left=shadowCamera.bottom=-span;
    shadowCamera.right=shadowCamera.top=span;
    shadowCamera.far=5600;
    shadowCamera.updateProjectionMatrix();
    return changed;
  }
  function resize(nextZoom=zoom, force=false) {
    if(!host.clientWidth||!host.clientHeight||!state)return;
    const changed=sizeCamera();
    zoom=nextZoom;
    if(animation&&!changed&&!force)return;
    stage.scale.setScalar(zoom);
    if(changed||force||!layout) {
      const focus=document.activeElement.dataset.object;
      arrange(false);
      if(focus)layout.items.find(item=>item.key===focus)?.pin?.focus({preventScroll:true});
    } else {
      stage.position.copy(stageCenter());
      render();
    }
  }
  function objectAt(e) {
    const rect=renderer.domElement.getBoundingClientRect();
    pointer.x=(e.clientX-rect.left)/rect.width*2-1;
    pointer.y=1-(e.clientY-rect.top)/rect.height*2;
    ray.setFromCamera(pointer,camera);
    // Cached off-stage models retain their geometry for the next transition.
    // They cannot be picked and should not slow pointer tracking.
    const visible=stage.children.filter(object=>object.visible);
    for (const hit of ray.intersectObjects(visible,true)) {
      if(hit.object.userData.shadow||!hit.object.visible)continue;
      if(hit.object.userData.link)return hit.object.userData.link;
      let o=hit.object, metric;
      while(o&&!o.userData.asset) {
        if(!o.visible){o=null;break;}
        if(o.userData.metric)metric=o.userData.metric;
        o=o.parent;
      }
      if(o?.visible&&!o.userData.asset.startsWith("plant:")&&layout.items.some(item=>item.key===o.userData.asset))
        return metric&&layout.metrics?metric:o.userData.asset;
    }
  }
  return {
    scene,camera,objectAt,hint,labelLayout,turn:()=>spin,
    selectRequest(next){
      state=next;
      pointToStep();
      render();
    },
    device(id) {
      const key="device:"+id;
      if(layout?.items.some(item=>item.key===key)) return cache.get(key)?.device;
    },
    show(next, nextZoom=1, animated=true, turn=0) {
      state=next;
      spin=turn;
      if(!layout)return resize(nextZoom);
      sizeCamera();
      zoom=nextZoom;
      arrange(animated);
    },
    rotate(delta) {
      const limit=state.lens==="resources" ? .78 : .29;
      spin=THREE.MathUtils.clamp(spin+delta,-limit,limit);
      stage.rotation.y=spin;
      render();
    },
    resize,
    dispose() {
      closed=true;
      renderer.shadowMap.enabled=false;
      clearTimeout(blinkTimer);
      cancelAnimationFrame(blinkFrame);
      panel.removeEventListener("pointerover",panelHint);
      panel.removeEventListener("pointerleave",unpoint);
      panel.removeEventListener("focusin",panelHint);
      panel.removeEventListener("focusout",unpoint);
      cancelAnimationFrame(response);
      cancelAnimationFrame(animation);
      delete host.dataset.arranging;
      anchors.replaceChildren();
      anchors.style.removeProperty("opacity");
    }
  };
}
