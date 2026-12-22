import * as THREE from "three";
import { RoundedBoxGeometry } from "three/examples/jsm/geometries/RoundedBoxGeometry.js";

// Orthographic, demand-rendered model. Camera movement never changes the
// inventory or opens a service connection.
export function createScene(host,select,lost){
  const renderer=new THREE.WebGLRenderer({alpha:true,antialias:true});
  const canvas=renderer.domElement;
  renderer.setPixelRatio(Math.min(devicePixelRatio,2));
  host.append(canvas);
  const scene=new THREE.Scene();
  const camera=new THREE.OrthographicCamera(-1,1,1,-1,.1,5000);
  const sun=new THREE.DirectionalLight(0xfff4e7,2);
  sun.position.set(4,9,1);
  scene.add(new THREE.HemisphereLight(0xfff7ed,0xb9a593,1.7),sun);
  const items=new THREE.Group();
  scene.add(items);
  const geometry=new Map(),materials=new Map();
  function box(parent,x,y,z,w,h,d,paint,radius=0){
    const key=[w,h,d,radius].join("/");
    if(!geometry.has(key))geometry.set(key,radius?new RoundedBoxGeometry(w,h,d,2,radius):new THREE.BoxGeometry(w,h,d));
    if(!materials.has(paint))materials.set(paint,new THREE.MeshStandardMaterial({color:paint,roughness:.7}));
    const mesh=new THREE.Mesh(geometry.get(key),materials.get(paint));
    mesh.position.set(x,y,z);
    parent.add(mesh);
  }
  function model(data,active,source){
    const g=new THREE.Group();
    g.userData.device=data.id;
    box(g,0,.025,0,1.60,.05,1.60,active?0xef772d:0xcec0b3,.024);
    box(g,0,.078,0,1.56,.07,1.56,active?0xf5bb83:0xe7dfd7,.03);
    box(g,0,.12,0,1.42,.02,1.42,0xfffaf4);
    if(["desktop","laptop"].includes(data.kind)){
      box(g,0,.17,0,.62,.08,.47,0xb7b3ae,.03);
      box(g,0,.4,-.05,.21,.45,.15,0xccc7be,.02);
      box(g,0,.96,0,1.55,.98,.14,0xc7c6c2,.05);
      box(g,0,.99,.08,1.47,.83,.035,0x25252a,.01);
      box(g,0,1.27,.11,1.35,.12,.01,0xa36d47);
      for(let i=0;i<5;i++)box(g,-.38+(i%3)*.095,1.10-.094*i,.11,.43+(i%3)*.19,.028,.01,[0xefad60,0x7fbaa9,0xfaebcb][i%3]);
      box(g,0,.18,.5,1.04,.06,.28,0xddd9d3,.02);
      for(let i=0;i<3;i++)box(g,0,.216,.42+i*.08,.94,.01,.045,0x706a63);
    }else{
      const count=source?4:3;
      for(let i=0;i<count;i++){
        const y=.33+i*.333;
        box(g,0,y,0,1.23,.305,1.1,0xf4f2ee,.044);
        box(g,0,y+.13,0,1.2,.05,1.08,0xfffdfa,.02);
        box(g,0,y,.552,1.16,.225,.034,0x373638,.015);
        for(let j=0;j<3;j++)box(g,-.47+j*.11,y,.577,.054,.05,.025,j?0xffa34c:0x5bcdb1);
        for(let j=0;j<9;j++)box(g,.05+j*.056,y,.577,.022,.11,.025,0xaea79f);
        for(let j=0;j<5;j++)box(g,.623,y,-.31+j*.085,.019,.125,.048,0x8d8175);
      }
      for(let j=0;j<8;j++)box(g,0,.49+(count-1)*.333,-.24+j*.068,.58,.009,.024,0xb8aa9e);
    }
    return g;
  }
  let yaw=.68,zoom=1,coords=[],project=()=>{},drag;
  const pitch=.53;
  const reduced=matchMedia("(prefers-reduced-motion: reduce)");
  let frame=0,goal;
  function stopMotion(){
    cancelAnimationFrame(frame);
    frame=0;
    goal=null;
  }
  function draw(){
    if(document.hidden||!host.clientWidth||!host.clientHeight)return;
    const w=host.clientWidth,h=host.clientHeight;
    if(canvas.clientWidth!==w||canvas.clientHeight!==h||!canvas.style.width)renderer.setSize(w,h);
    Object.assign(camera,{left:-w/2,right:w/2,top:h/2,bottom:-h/2,zoom});
    camera.position.set(Math.sin(yaw)*Math.cos(pitch),Math.sin(pitch),Math.cos(yaw)*Math.cos(pitch)).multiplyScalar(1500);
    camera.lookAt(0,0,0);
    camera.updateProjectionMatrix();
    camera.updateMatrixWorld();
    const size=Math.min(74,w/(items.children.length>4?16:10),h/(items.children.length>4?8:6.1));
    const points=items.children.map((item,i)=>{
      const u=(coords[i][0]-.5)*w*.93;
      const v=(coords[i][1]-.5)*h*.91+size*.46;
      item.position.set(u*Math.cos(.68)+v*Math.sin(.68)/Math.sin(pitch),0,-u*Math.sin(.68)+v*Math.cos(.68)/Math.sin(pitch));
      item.scale.setScalar(size);
      const p=item.position.clone().project(camera);
      return [(p.x+1)*50,(1-p.y)*50];
    });
    project(points);
    renderer.render(scene,camera);
  }
  function finishMotion() {
    if(!goal)return;
    ({yaw,zoom}=goal);
    stopMotion();
    draw();
  }
  function visibility(){if(document.hidden)finishMotion();else draw()}
  reduced.addEventListener("change",finishMotion);
  const observer=new ResizeObserver(draw);
  observer.observe(host);
  document.addEventListener("visibilitychange",visibility);
  canvas.addEventListener("webglcontextlost",lost);
  canvas.onpointerdown=e=>{
    if(e.button!==0||!e.isPrimary)return;
    stopMotion();
    drag={x:e.clientX,start:yaw};
    canvas.setPointerCapture(e.pointerId);
  };
  canvas.onpointermove=e=>{
    if(!drag)return;
    yaw=drag.start+(e.clientX-drag.x)*.006;
    draw();
  };
  canvas.onpointerup=e=>{
    if(drag && Math.abs(e.clientX-drag.x)<4){
      const rect=canvas.getBoundingClientRect();
      const hit=new THREE.Raycaster();
      hit.setFromCamera({x:2*(e.clientX-rect.left)/rect.width-1,y:1-2*(e.clientY-rect.top)/rect.height},camera);
      const obj=hit.intersectObjects(items.children,true)[0]?.object.parent;
      if(obj)select(obj.userData.device);
    }
    drag=null;
  };
  canvas.onpointercancel=()=>{drag=null};
  return {
    show(nodes,positions,selected,onProject){
      items.clear();
      nodes.forEach((node,i)=>items.add(model(node,node.id===selected,i===0)));
      coords=positions;
      project=onProject;
      draw();
    },
    move(cmd){
      // Repeated controls build on the intended pose while motion always
      // starts at the current frame. Reset takes the shorter arc home.
      const fromYaw=yaw, fromZoom=zoom;
      goal??={yaw,zoom};
      if(cmd==="rotate")goal.yaw+=Math.PI/6;
      if(cmd==="reset"){
        goal.zoom=1;
        goal.yaw=.68+Math.round((yaw-.68)/(2*Math.PI))*2*Math.PI;
      }
      if(cmd==="larger")goal.zoom=Math.min(1.55,goal.zoom+.1);
      if(cmd==="smaller")goal.zoom=Math.max(.55,goal.zoom-.1);
      if(reduced.matches||document.hidden)return finishMotion();
      cancelAnimationFrame(frame);
      const start=performance.now();
      function tick(now) {
        const t=Math.min(1,Math.max(0,(now-start)/310));
        if(t===1)return finishMotion();
        const eased=t*t*(3-2*t);
        yaw=fromYaw+(goal.yaw-fromYaw)*eased;
        zoom=fromZoom+(goal.zoom-fromZoom)*eased;
        draw();
        frame=requestAnimationFrame(tick);
      }
      frame=requestAnimationFrame(tick);
    },
    dispose(){
      stopMotion();
      reduced.removeEventListener("change",finishMotion);
      observer.disconnect();
      document.removeEventListener("visibilitychange",visibility);
      canvas.removeEventListener("webglcontextlost",lost);
      for(const obj of [...geometry.values(),...materials.values()])obj.dispose();
      renderer.dispose();
      renderer.forceContextLoss();
      canvas.remove();
    }
  };
}
