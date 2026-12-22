import * as THREE from "../node_modules/three/build/three.module.js";

// Small generic assemblies, shared by the geographic and resource views.
// These illustrate functions. They do not encode the sampled capacities.
const silkscreens=new Map();
function boardArt(type) {
  if(silkscreens.has(type))return silkscreens.get(type);
  const canvas=document.createElement("canvas");
  canvas.width=1024; canvas.height=768;
  const ctx=canvas.getContext("2d");
  const pcb={CPU:"#446960",RAM:"#405654",SSD:"#414b52"}[type];
  ctx.fillStyle=pcb;
  ctx.fillRect(0,0,1024,768);
  ctx.lineWidth=3;
  ctx.strokeStyle="#c2d88c55";
  for(let n=0;n<8;n++) {
    const y=n*92+46;
    for(const dir of [-1,1]) {
      for(let i=0;i<6;i++) {
        const start=512+dir*(320+i*12);
        ctx.beginPath();
        ctx.moveTo(start+dir*50,384+(y-384)*.6);
        ctx.lineTo(start,y+i*8);
        ctx.lineTo(512+dir*(42*n+17),y+i*8);
        ctx.stroke();
      }
    }
  }
  for(let i=0;i<40;i++){
    for(const y of [21,732]) {
      ctx.fillStyle=i%10>1?"#dfb276":"#a9b9ac";
      ctx.fillRect(88+i*21,y,12,15);
    }
  }
  for(const x of [30,994])for(const y of [31,737]){
    ctx.beginPath();ctx.arc(x,y,17,0,2*Math.PI);ctx.fillStyle="#ddc5a3";ctx.fill();
    ctx.fillStyle="#484438";ctx.fillRect(x-11,y-3,22,6);ctx.fillRect(x-3,y-11,6,22);
  }
  silkscreens.set(type,canvas);
  return canvas;
}

export function assembly(parent,type,{rounded,box}) {
  const circuit=new THREE.Group();
  parent.add(circuit);
  const map=new THREE.CanvasTexture(boardArt(type));
  map.colorSpace=THREE.SRGBColorSpace;
  map.anisotropy=4;
  const surface=new THREE.Mesh(new THREE.PlaneGeometry(1.156,.827),new THREE.MeshBasicMaterial({map,toneMapped:false}));
  surface.rotation.x=-Math.PI/2;
  surface.position.y=.289;
  circuit.add(surface);
  rounded(circuit,[0,.276,0],[1.2,.024,.87],0x37413c,.014);
  const brass=0xd4a45e, graphite=0x282e32, nickel=0xe5e0d9;
  const brushed={roughness:.48,metalness:.37};
  if(type==="CPU") {
    rounded(circuit,[0,.306,.012],[.61,.032,.609],brass,.013,brushed);
    rounded(circuit,[0,.333,.012],[.55,.042,.549],graphite,.017);
    rounded(circuit,[0,.361,.012],[.45,.025,.449],nickel,.014,brushed);
    for(const side of [-1,1]) {
      for(let i=0;i<6;i++) {
        box(circuit,[side*.436,.313,(i-2.5)*.108],[.131,.052,.074],graphite);
        box(circuit,[side*.435,.34,(i-2.5)*.108],[.108,.009,.051],i%2?brass:nickel,brushed);
      }
    }
  } else if(type==="RAM") {
    for(const z of [-.24,0,.24]) {
      rounded(circuit,[0,.304,z],[1.025,.03,.206],0x6a9284,.012);
      box(circuit,[0,.326,z+.082],[.926,.018,.024],brass,brushed);
      for(let i=0;i<6;i++)box(circuit,[(i-2.5)*.151,.339,z-.009],[.125,.035,.11],graphite);
      for(const x of [-.493,.493])box(circuit,[x,.342,z],[.046,.068,.16],nickel);
    }
  } else {
    for(const z of [-.178,.178]) {
      rounded(circuit,[0,.304,z],[.982,.03,.288],0x988467,.014,brushed);
      for(let i=0;i<3;i++)rounded(circuit,[-.321+i*.245,.336,z],[.226,.048,.23],graphite,.016);
      rounded(circuit,[.346,.332,z],[.172,.057,.221],nickel,.014,brushed);
    }
  }
  return circuit;
}
