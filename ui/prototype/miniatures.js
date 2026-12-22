import * as THREE from "../node_modules/three/build/three.module.js";
import {contactShadow} from "./equipment.js";
import {artwork} from "./artwork.js";
import {agents} from "./world-data.js";

const porcelain = 0xfffdf9;
const alloy = {metalness:.36, roughness:.37};
const ink = 0x292b31;
// A diffuse cast shadow in addition to the small shadow at the feet. The
// surrounding floor stays transparent, even when lighting is changed.
let penumbra;
export function shade(parent,x,z,width,depth,opacity=.38) {
  if(!penumbra) {
    penumbra=document.createElement("canvas");
    penumbra.width=penumbra.height=192;
    const context=penumbra.getContext("2d");
    const wash=context.createRadialGradient(96,96,0,96,96,95);
    wash.addColorStop(0,"#582f15c7");
    wash.addColorStop(.44,"#65300b6a");
    wash.addColorStop(1,"#8e592100");
    context.fillStyle=wash;
    context.fillRect(0,0,192,192);
  }
  const map=new THREE.CanvasTexture(penumbra);
  map.colorSpace=THREE.SRGBColorSpace;
  const shadow=new THREE.Mesh(new THREE.PlaneGeometry(width,depth),
    new THREE.MeshBasicMaterial({map,opacity,transparent:true,depthWrite:false,toneMapped:false}));
  shadow.rotation.x=-Math.PI/2;
  shadow.position.set(x,0,z);
  shadow.userData.shadow=true;
  parent.add(shadow);
  return shadow;
}
function cylinder(parent,x,y,z,top,bottom,height,color) {
  const mesh = new THREE.Mesh(new THREE.CylinderGeometry(top,bottom,height,36),new THREE.MeshStandardMaterial({color,roughness:.55}));
  mesh.position.set(x,y,z);
  mesh.castShadow=mesh.receiveShadow=true;
  parent.add(mesh);
  return mesh;
}

export function monitor(parent, id, {rounded,sphere}, redraw) {
  shade(parent,.52,-.64,5.68,2.1,.29);
  shade(parent,.16,-.17,3.2,1.33,.28);
  contactShadow(parent,0,.04,1.31,.78);
  rounded(parent,[0,.05,.02],[1.38,.086,.77],0xd7d7d4,.045,alloy);
  rounded(parent,[0,.39,-.16],[.49,.73,.097],0xbfbebc,.042,alloy).rotation.x=-.24;
  const frame = new THREE.Group();
  frame.position.set(0,1.66,0); frame.rotation.x=-.19;
  parent.add(frame);
  rounded(frame,[0,0,0],[3.91,2.45,.16],0xd3d1cd,.079,alloy);
  rounded(frame,[0,0,.079],[3.895,2.435,.065],porcelain,.044);
  rounded(frame,[0,0,.112],[3.75,2.26,.009],0xbeb8b3,.01);
  sphere(frame,[0,1.17,.115],.018,ink);
  const canvas = artwork(id);
  const map = new THREE.CanvasTexture(canvas);
  map.colorSpace=THREE.SRGBColorSpace;
  map.anisotropy=4;
  const painted=()=>{map.needsUpdate=true;redraw();};
  canvas.addEventListener("paint",painted);
  map.addEventListener("dispose",()=>canvas.removeEventListener("paint",painted));
  const face = new THREE.Mesh(new THREE.PlaneGeometry(3.73,2.238),new THREE.MeshBasicMaterial({map,toneMapped:false}));
  face.position.z=.119;
  frame.add(face);
}

// Two scales of the same succulent mark the edges of the work surface.
export function plant(parent, id, {sphere}) {
  const small=id==="short";
  const ceramic=small?0xc8774d:0xfff6e3;
  shade(parent,.09,-.1,1.32,1.12,.53);
  cylinder(parent,0,.055,0,.23,.21,.072,0xc29571);
  cylinder(parent,0,.265,0,.298,.228,.411,ceramic);
  cylinder(parent,0,.461,0,.309,.31,.055,ceramic);
  cylinder(parent,0,.487,0,.272,.272,.008,0x54352a);
  const greens=[0x4a764b,0x82a052,0x5b9349,0x427055,0x628957];
  for(let i=0;i<17;i++){
    const spray=new THREE.Group();
    spray.rotation.y=i*2.4;
    spray.position.y=.464;
    parent.add(spray);
    const t=i/17,h=.39+Math.sin(i*17)*.089+t*.39;
    const tilt=1.34-t*1.27;
    const leaf=sphere(spray,[0,h*.5*Math.cos(tilt)+.034,h*.5*Math.sin(tilt)],.105,greens[i%5]);
    leaf.scale.set(1,h/.19,.36);
    leaf.rotation.x=tilt;
  }
}

// A ceramic assistant. Colour identifies the agent. Status is always in text.
export function assistant(parent, id, {rounded,sphere}) {
  const tint=agents[id].color;
  shade(parent,.42,-.33,3.14,1.92,.4);
  shade(parent,0,.02,1.98,1.27,.55);
  const body=new THREE.Group();
  parent.add(body);
  for (const side of [-1,1]) {
    const x=side*.28;
    rounded(body,[x,.105,.028],[.39,.17,.58],ink,.084);
    rounded(body,[x,.18,.066],[.43,.225,.64],porcelain,.09);
    cylinder(body,x,.33,0,.16,.15,.15,0x706967);
    contactShadow(parent,x,0,.43,.63).material.opacity=.8;
  }
  cylinder(body,0,.655,0,.46,.37,.575,porcelain).scale.z=.89;
  cylinder(body,0,.402,0,.38,.337,.125,0xe1dfda).scale.z=.89;
  cylinder(body,0,.46,0,.4,.395,.04,tint).scale.z=.89;
  cylinder(body,0,.96,0,.34,.32,.15,0x67605d);
  sphere(body,[0,.69,.374],.092,tint,{emissive:tint,emissiveIntensity:.23});
  const arms=[];
  for(const side of [-1,1]) {
    const arm=new THREE.Group();
    arm.position.set(side*.51,.83,0);
    arm.rotation.z=side*(id==="render" ? .63 : .23);
    arm.rotation.x=side>0?-.46:-.21;
    body.add(arm);
    arms.push(arm);
    sphere(arm,[0,0,0],.124,0x766d64);
    rounded(arm,[0,-.21,0],[.245,.46,.32],porcelain,.123);
    rounded(arm,[0,-.405,0],[.23,.062,.3],tint,.031);
    sphere(arm,[0,-.464,0],.115,ink);
  }
  const head = new THREE.Group();
  head.position.y=1.51; head.rotation.x=-.13;
  body.add(head);
  rounded(head,[0,0,0],[1.66,1.06,1.1],porcelain,.32,{roughness:.26});
  rounded(head,[0,0,.368],[1.5,.879,.43],0xd7d1cb,.213,alloy);
  rounded(head,[0,0,.405],[1.45,.824,.41],ink,.203,{roughness:.17,metalness:.25});
  const eyes=[];
  for (const sign of [-1,1]) {
    eyes.push(rounded(head,[sign*.268,.01,.606],[.107,.266,.059],tint,.052,{emissive:tint,emissiveIntensity:1.33}));
    cylinder(head,sign*.836,0,0,.263,.263,.124,tint).rotation.z=Math.PI/2;
    cylinder(head,sign*.911,0,0,.182,.182,.045,porcelain).rotation.z=Math.PI/2;
    cylinder(head,sign*.941,0,0,.08,.08,.02,0xaaa5a0).rotation.z=Math.PI/2;
  }
  cylinder(head,.46,.627,-.11,.023,.026,.25,0x7e7a77);
  sphere(head,[.46,.78,-.11],.079,tint);
  const rest=arms[1].rotation.z;
  return {head,gesture(t){
    arms[1].rotation.z=rest+.78*t;
    arms[1].rotation.x=-.46-.49*t;
    head.rotation.z=-.09*t;
  },blink(t){
    for(const eye of eyes)eye.scale.y=1-.91*t;
  }};
}

// Symbol of a studio in the organisation view, never a geocoded facility.
export function studio(parent,{box,rounded,sphere}) {
  const wood=0xc98b59, glass=0x688887;
  shade(parent,.59,-.3,5.7,3.7,.47);
  contactShadow(parent,0,0,3.54,2.15);
  rounded(parent,[0,.077,0],[3.61,.155,2.13],0xc9bfb1,.045);
  for (let floor=0;floor<2;floor++) {
    const x=floor?-.36:.08, y=.16+floor*.93, w=floor?2.35:2.92;
    box(parent,[x,y+.43,-.11],[w,.856,1.38],glass,{metalness:.14,roughness:.27});
    for(const side of [-1,1]) {
      box(parent,[x+side*w/2,y+.43,-.09],[.093,.88,1.61],porcelain);
    }
    for(let i=0;i<7;i++){
      box(parent,[x+w*(i/6-.5),y+.429,.62],[.048,.867,.062],porcelain);
      if(i<6){
        const px=x+w*((i+.5)/6-.5);
        const lit=floor?i===0||i===1||i===4:i===4||i===5;
        if(lit) {
          box(parent,[px,y+.42,.586],[w/6-.04,.789,.026],0xffdfac,{emissive:0xffb54d,emissiveIntensity:.18});
          box(parent,[px,y+.2,.606],[w/6-.04,.33,.02],0xcca476);
          box(parent,[px,y+.365,.626],[w/6-.04,.029,.042],wood);
        }
        box(parent,[px,y+.746,.614],[w/6-.04,.15,.027],lit?0xffc275:0x9eb2ac);
      }
    }
    box(parent,[x,y+.65,.623],[w,.03,.04],0xf7ede0);
    box(parent,[x+w/2+.051,y+.458,-.082],[.023,.57,1.16],glass);
    for(let i=0;i<11;i++)box(parent,[x+w/2+.089,y+.467,-.704+i*.123],[.112,.681,.052],wood);
    rounded(parent,[x,y+.89,-.025],[w+.36,.121,1.862],porcelain,.027);
    box(parent,[x,y+.811,.711],[w+.25,.033,.298],wood);
  }
  for(let i=0;i<9;i++) box(parent,[-1.436+i*.091,.584,.76],[.038,.876,.19],wood);
  box(parent,[-1.083,.58,.869],[.448,.424,.09],0xfdf3df);
  for (let i=0;i<3;i++) box(parent,[-1.083,.491+i*.086,.92],[.23,.046,.024],0xea741c);
  // Edge flashing, louvres, skylights and the small roof terrace.
  for(const z of [-.924,.862])box(parent,[-.36,2.085,z],[2.66,.082,.044],0xdfd8cd);
  for(const x of [-1.673,.958])box(parent,[x,2.085,-.032],[.044,.082,1.75],0xdfd8cd);
  for(let i=0;i<3;i++) {
    const x=-1.247+i*.444;
    rounded(parent,[x,2.095,-.267],[.4,.092,.754],0xc8bba8,.018);
    box(parent,[x,2.145,-.267],[.33,.028,.681],0x6c8585,{metalness:.27});
    box(parent,[x,2.165,-.267],[.34,.015,.036],0xe8e0cf);
  }
  rounded(parent,[.445,2.127,-.399],[.58,.17,.468],0xd5d3cb,.027);
  for(let i=0;i<8;i++)box(parent,[.228+i*.061,2.216,-.388],[.022,.014,.342],0x807e79);
  for(let i=0;i<7;i++)box(parent,[.234+i*.09,2.069,.495],[.081,.035,.54],wood);
  rounded(parent,[-.695,2.13,.559],[1.49,.145,.317],0xe3c9a4,.042);
  for(let i=0;i<9;i++)sphere(parent,[-1.313+i*.155,2.254,.559],.143,i%2?0x7a984e:0x688665).scale.y=.67+(i%3)*.25;
  for(const x of [-.512,.269])box(parent,[x,.55,.681],[.026,.178,.05],0xd5b280);
  for(let i=0;i<3;i++) box(parent,[-.079,.036+i*.045,1.276-i*.138],[1.252,.065+i*.05,.16],0xe2d8c7);
  for(const [x,y,z,r] of [[1.335,1.11,.244,.368],[1.407,.146,.823,.231],[-1.608,.142,.762,.28]]) {
    cylinder(parent,x,y+.093,z,.17,.137,.214,0xe4c5a4);
    cylinder(parent,x,y+.342,z,.021,.03,.467,wood);
    sphere(parent,[x,y+.54,z],r,0x658866).scale.y=1.26;
    sphere(parent,[x+.08,y+.411,z+.125],r*.67,0x8dab67);
    sphere(parent,[x-.09,y+.618,z+.098],r*.65,0x789851);
  }
}
