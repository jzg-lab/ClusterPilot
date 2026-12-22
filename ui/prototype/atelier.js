import * as THREE from "../node_modules/three/build/three.module.js";
import {projects, agents, nodes, byCustomer} from "./world-data.js";

// Compose on the floor, in the same units as the models. Everything rotates
// about the centre of the work, including the bends and shadows of the leads.
export const pitch=.505;
const angle=.685;
const c=Math.cos(angle), s=Math.sin(angle);
const floor=(a,b)=>[a*c+b*s,b*c-a*s];

export function composition({lens, project, device}, width, height) {
  const p=projects[project];
  const items=[], links=[];
  const compact=width<540 || height<390;
  const unit=Math.min(width/(lens==="resources"?7.35:compact?8.66:9.23),height/(lens==="resources"?7.05:7.38));
  const add=(key,a,b,scale,yaw,title="",hint="",expand=0)=>{
    const [x,z]=floor(a,b);
    const item={key,a,b,x:x*unit,z:z*unit,scale:scale*unit,yaw,title,hint,expand};
    items.push(item);
    return item;
  };
  const link=(a,b,via)=>links.push({a,b,via});
  let offset=.71,shift=.23;
  if(lens==="resources") {
    const server=nodes[device].model==="datacenter";
    const mag=server?(compact?1.57:1.71):device==="workspace"?2.44:1.57;
    const item=add("device:"+device,0,0,mag,-.56,nodes[device].name,"进入空间",+server);
    item.x=server?unit*(compact?-.88:-.58):0;
    shift=0;
    offset=server?1.65:device==="laptop"?1.23:.04;
  } else if(lens==="org") {
    offset=.91;
    shift=0;
    const building=add("studio:studio",.87,-.96,1.04,-.54,"松林工作室");
    const ids=byCustomer(p.customer);
    ids.forEach((id,index)=>{
      const [a,b]=ids.length===1?[-2.49,1.28]:index?[-.48,3.02]:[-2.90,.65];
      const screen=add("project:"+id,a,b,ids.length===1 ? .78 : .609,index?-.48:.36,projects[id].name,projects[id].status);
      link(building,screen,index?[[1.69,-.96],[1.69,b]]:[[-.86,-.96],[-.86,b]]);
      const agent=projects[id].agent;
      const both=ids.length===2;
      add("agent:"+agent,index?1.04:both?-3.94:-3.7,index?4.23:-.85,both ? .429 : .612,index?-.34:.42);
    });
  } else {
    const close=lens==="agents";
    const screen=add("project:"+project,-.63,-1.84,close ? .82 : 1.03,.55);
    add("agent:"+p.agent,close?-1.63:-2.46,close?-.08:-.24,close?1.24:.665,close?-.24:.32,
      agents[p.agent].name,close&&!compact?p.work:"");
    add("plant:tall",2.04,-1.41,.83,.34);
    add("plant:short",-3.09,-1.10,.56,-.3);
    // Each lead connects the work to a participating device. These are
    // associations. Only the globe replay depicts an ordered request path.
    for(const id of Object.keys(p.devices)) {
      const [a,b,scale,yaw,via]={
        workspace:[-1.8,2.18,.98,angle,[[-.63,-2.45],[-3.54,-2.45],[-3.54,2.18]]],
        hongkong:[.28,3.01,.73,angle-Math.PI/2,[[.28,-1.84]]],
        laptop:[.28,3.01,.452,-.47,[[.28,-1.84]]],
        tokyo:[2.77,.15,1.035,angle-Math.PI/2,[[.79,-1.84],[.79,.15]]]
      }[id];
      const related=add("device:"+id,a,b,scale,yaw,id==="laptop"?"MacBook":nodes[id].name,p.devices[id]);
      link(screen,related,via);
    }
  }
  return {items,links,unit,compact,offset:offset*unit,shift:shift*unit};
}

// A bevel at each corner, a warm reflective jacket and a soft seam of contact
// with the floor. Curves are generated once per layout, never per frame.
export function leads(layout) {
  const group=new THREE.Group();
  group.scale.setScalar(layout.unit);
  for (const {a,b,via} of layout.links) {
    const points=[[a.a,a.b],...via,[b.a,b.b]].map(([a,b])=>{
      const [x,z]=floor(a,b);
      return new THREE.Vector3(x,.026,z);
    });
    const path=new THREE.CurvePath();
    let last=points[0];
    for(let i=1;i<points.length-1;i++) {
      const corner=points[i];
      const edge=(neighbor)=>corner.clone().lerp(neighbor,Math.min(.46,.36/corner.distanceTo(neighbor)));
      const from=edge(points[i-1]), to=edge(points[i+1]);
      path.add(new THREE.LineCurve3(last,from));
      path.add(new THREE.QuadraticBezierCurve3(from,corner,to));
      last=to;
    }
    path.add(new THREE.LineCurve3(last,points.at(-1)));
    const tube=new THREE.TubeGeometry(path,92,.026,9);
    const jacket=new THREE.MeshStandardMaterial({color:0xd97b33,metalness:.32,roughness:.33,emissive:0xff7311,emissiveIntensity:.04});
    const cable=new THREE.Mesh(tube,jacket);
    cable.userData.link=b.key;
    group.add(cable);
    const seam=new THREE.Mesh(tube,new THREE.MeshBasicMaterial({color:0x7d421f,transparent:true,opacity:.24,depthWrite:false}));
    seam.position.set(.012,-.026,-.018);
    seam.scale.y=.12;
    seam.userData.shadow=true;
    group.add(seam);
  }
  return group;
}

// Registration marks hug the feet of the object, so that the current step
// remains identifiable before the user opens the record or points at it.
export function locator(parent,key) {
  const notebook=key==="device:laptop";
  const screen=key.startsWith("project:");
  const width=notebook?3.65:screen?1.59:key==="device:workspace"?1.86:1.65;
  const depth=notebook ? 2.42 : screen ? .88 : key==="device:workspace" ? 1.61 : 1.4;
  const canvas=document.createElement("canvas");
  canvas.width=512; canvas.height=400;
  const ctx=canvas.getContext("2d");
  for(let turn=0;turn<4;turn++) {
    ctx.save();
    ctx.translate(256,200);
    ctx.scale(turn%2?1:-1,turn<2?1:-1);
    ctx.beginPath();
    ctx.moveTo(201,82);
    ctx.lineTo(201,128);
    ctx.quadraticCurveTo(201,157,171,157);
    ctx.lineTo(112,157);
    ctx.lineCap="round";
    ctx.shadowBlur=22;ctx.shadowColor="#ff731c";
    ctx.strokeStyle="#ffe8ba";
    ctx.lineWidth=14;
    ctx.stroke();
    ctx.shadowBlur=0;
    ctx.strokeStyle="#fa730b";
    ctx.lineWidth=7;
    ctx.stroke();
    ctx.restore();
  }
  const map=new THREE.CanvasTexture(canvas);
  map.colorSpace=THREE.SRGBColorSpace;
  map.anisotropy=4;
  const marker=new THREE.Mesh(new THREE.PlaneGeometry(width*1.3,depth*1.3),
    new THREE.MeshBasicMaterial({map,transparent:true,toneMapped:false,depthWrite:false}));
  marker.position.y=.009;
  marker.rotation.x=-Math.PI/2;
  marker.userData.shadow=true;
  marker.renderOrder=2;
  marker.visible=false;
  parent.add(marker);
  return marker;
}
