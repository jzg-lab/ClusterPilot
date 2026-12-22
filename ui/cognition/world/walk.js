import {$} from "../view.js";
import {reduced} from "./globe.js";

// Walking illustrates the order in which the user visits records. The
// underlying calls all originate on A, never at the previous stop.
export function itinerary(map) {
  const walker=$("runner"), route=$("journey"), paths=[...route.children];
  const find=name=>walker.querySelector(".cp-"+name);
  const legs=walker.querySelectorAll(".cp-shin"), thighs=walker.querySelectorAll(".cp-stride");
  const torso=find("torso"),arm=find("swing"),computer=find("laptop"),head=find("walkhead");
  let frame,finish,from,skipped=true,pose,active,rest,timer;
  function person(x,y,direction,phase,working,size) {
    const wave=Math.sin(phase),lift=working?0:Math.cos(phase)**2*4;
    walker.style.height=size+"px";
    walker.style.width=size*.75+"px";
    walker.style.transform="translate3d("+x+"px,"+y+"px,0) scaleX("+direction+")";
    torso.setAttribute("transform","translate(0 "+(-lift)+") rotate("+(working?2:8)+" 69 110)");
    arm.setAttribute("transform","rotate("+(working?3:wave*32)+" 52 70)");
    computer.setAttribute("transform","translate(0 "+(working?-6:-lift*.35)+") rotate("+(working?-2:wave*1.7)+" 92 90)");
    head.setAttribute("transform","rotate("+(working?10+Math.sin(phase*.55)*5:1)+" 64 48)");
    for (let i=0;i<2;i++) {
      const sign=i===0?1:-1,k=i===0?78:56;
      thighs[i].setAttribute("transform","rotate("+(working?-4*sign:wave*sign*31-9)+" "+k+" 110)");
      legs[i].setAttribute("transform","rotate("+(working?0:Math.max(0,-Math.cos(phase)*sign)*57+7)+" "+k+" 150)");
    }
  }
  function stop() {
    cancelAnimationFrame(frame);
    finish?.();
    finish=null;
    route.setAttribute("hidden","");
    active?.classList.remove("checking");
    active=null;
  }
  function skip() {
    if (skipped) return;
    skipped=true;
    clearTimeout(timer);
    rest?.();
    rest=null;
    map.stop();
    stop();
    walker.hidden=true;
    for (const joint of [torso,arm,computer,head,...thighs,...legs]) joint.removeAttribute("transform");
    $("technician").removeAttribute("data-away");
    $("skip").hidden=true;
    map.redraw();
  }
  function animate(to,ms,work) {
    if (skipped) return Promise.resolve();
    stop();
    const start=performance.now();
    const origin=from;
    from=to;
    return new Promise(resolve=>{
      finish=resolve;
      function tick(now) {
        const a=map.point(origin),b=map.point(to);
        if (!a || !b || document.hidden || reduced.matches) {skip();return}
        const t=Math.max(0,Math.min(1,(now-start)/ms)),s=t*t*(3-2*t);
        const dx=b.x-a.x,dy=b.y-a.y,length=Math.hypot(dx,dy);
        const bend=Math.min(60,length*.21)/Math.max(1,length);
        const cx=(a.x+b.x)*.5+dy*bend,cy=(a.y+b.y)*.5-dx*bend;
        const x=a.x*(1-s)**2+cx*2*(1-s)*s+b.x*s*s;
        const y=a.y*(1-s)**2+cy*2*(1-s)*s+b.y*s*s;
        if (!work) {
          route.removeAttribute("hidden");
          for (const path of paths) {
            path.setAttribute("d","M"+a.x+" "+a.y+" Q"+cx+" "+cy+" "+b.x+" "+b.y);
            path.setAttribute("stroke-dashoffset",1-s);
          }
        }
        person(x,y,work || dx<0?-1:1,work?(now-start)*.011:s*Math.PI*5,work,a.size*(1-s)+b.size*s);
        if (!work && t===1) {stop();return}
        frame=requestAnimationFrame(tick);
      }
      tick(start);
    });
  }
  async function begin(stops) {
    from=map.home();
    if (from==null || reduced.matches || document.hidden) return;
    skipped=false;
    pose=map.pose();
    $("skip").hidden=false;
    const near=stops.every(d=>d.location && Math.abs(d.location.lon-123)<21 && Math.abs(d.location.lat-32)<13);
    await map.orient(near?{lon:123,lat:32,zoom:2.45}:{lon:96,lat:29,zoom:1});
    if (skipped || !map.point(from)) {skip();return}
    $("technician").dataset.away="true";
    walker.hidden=false;
  }
  async function visit(id) {
    if (skipped) return;
    await animate(id,990,false);
    if (skipped) return;
    animate(id,800,true);
    active=map.label(id);
    active?.classList.add("checking");
  }
  function pause(start) {
    if (skipped) return;
    return new Promise(resolve=>{
      rest=resolve;
      timer=setTimeout(()=>{rest=null;resolve()},Math.max(0,690-(performance.now()-start)));
    });
  }
  async function back() {
    if (skipped) return;
    await animate(map.home(),990,false);
    if (!skipped) {
      skip();
      await map.orient(pose);
    }
  }
  reduced.addEventListener("change",()=>{if(reduced.matches)skip()});
  document.addEventListener("visibilitychange",()=>{if(document.hidden)skip()});
  $("skip").onclick=()=>{skip();map.restore(pose)};
  return {begin,visit,pause,back,skip};
}
