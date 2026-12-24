// Runs only inside the disposable four-machine HTTPS test. No payloads or identities are saved.
module.exports=async function profile(page,url,cdp) {
  if(process.env.CP_NAV_BANDWIDTH==="1")return bandwidth(page,url,cdp);
  const latency=70;
  const routes=["**/api/cognition","**/api/inventory"];
  const requests=[];
  async function delay(route) {
    const req=route.request(), body=req.postDataJSON();
    requests.push(req.url().endsWith("inventory")?"inventory":body.read?.op??(typeof body==="string"?body:Object.keys(body)[0]));
    await new Promise(resolve=>setTimeout(resolve,latency));
    await route.continue();
  }
  for(const path of routes)await page.route(path,delay);
  for(let i=0;i<3;i++){
    await page.goto(url);
    const result=await page.evaluate(async()=>{
      const $=s=>document.querySelector(s), frame=()=>new Promise(resolve=>requestAnimationFrame(()=>resolve(performance.now())));
      async function ready(test){
        const until=performance.now()+8000;
        while(!test()){
          if(await frame()>until)throw Error("fixture did not change view");
        }
        return Math.round(await frame());
      }
      const metrics=[];
      function mark(action,start,end,extra={}){
        const reads=performance.getEntriesByType("resource").filter(r=>r.startTime>=start&&new URL(r.name).pathname.startsWith("/api/"));
        metrics.push({action,ms:end-Math.round(start),requests:reads.length,bytes:reads.reduce((sum,r)=>sum+r.encodedBodySize,0),...extra});
      }
      mark("open",0,await ready(()=>$("#viewport canvas[data-ready]")&&$("#overview .live-check")));
      async function click(action,el,test) {
        const start=performance.now();
        el.click();
        mark(action,start,await ready(test));
        return start;
      }
      const device=name=>[...document.querySelectorAll("#directory .asset")].find(b=>b.textContent.includes(name));
      await click("digital",$("#digital"),()=>$("#stack .base-card")&&document.body.dataset.space==="host");
      const selected=await click("host",device("东京"),()=>$("#stack .base-card").textContent.includes("东京"));
      mark("host_ready",selected,await ready(()=>$("#overview h1")?.textContent.includes("东京")&&
        $("#overview .live-check")&&$("#stack .application-card")));
      await click("earth",$("#real"),()=>document.body.dataset.space==="earth");
      for(const name of ["香港","北京","东京","土耳其"]){
        const start=await frame(),gaps=[];
        let stamp=start;
        device(name).click();
        const click=Math.round(performance.now()-start);
        while(stamp-start<680){
          const now=await frame();
          gaps.push(Math.round(now-stamp));
          stamp=now;
        }
        mark("turn",start,stamp,{click,frames:gaps.length,max:Math.max(...gaps),over50:gaps.filter(t=>t>50).length});
      }
      return metrics;
    });
    console.log("Navigation profile",JSON.stringify({latency,requests:requests.splice(0),result}));
  }
  for(const path of routes)await page.unroute(path,delay);
};
// Four synthetic sites only. Use the same aggregate rate for terrain and data.
async function bandwidth(page,url,cdp) {
  const rule={urlPattern:"",latency:150,downloadThroughput:375000,uploadThroughput:-1};
  await cdp.send("Network.emulateNetworkConditionsByRule",{offline:false,matchedNetworkConditions:[rule]});
  try{
    for(let trial=0;trial<3;trial++){
      await page.goto(url);
      const result=await page.evaluate(async()=>{
        const $=s=>document.querySelector(s);
        const ready={};
        while(performance.now()<16000){
          await new Promise(requestAnimationFrame);
          const now=Math.round(performance.now());
          if($("#directory .asset")&&$("#overview .live-check"))ready.directory??=now;
          if($("#viewport canvas[data-ready]")&&$("#sites [aria-pressed=true]"))ready.earth??=now;
          if($("#viewport canvas[data-ready=true]"))ready.full??=now;
          if(ready.earth&&ready.full&&ready.directory)break;
        }
        const files=performance.getEntriesByType("resource");
        const find=name=>files.find(r=>new URL(r.name).pathname==="/static/"+name);
        const js=find("cognition.js"),map=find("terrain.bin");
        return {...ready,script:js.encodedBodySize,terrain:map?.encodedBodySize,start:Math.round(map?.startTime),
          api:files.filter(r=>new URL(r.name).pathname.startsWith("/api/")).length};
      });
      if(!result.earth||!result.full||!result.directory||!result.terrain)throw Error(JSON.stringify(result));
      console.log("Bandwidth profile",JSON.stringify(result));
    }
  }finally{
    await cdp.send("Network.emulateNetworkConditionsByRule",{offline:false,matchedNetworkConditions:[]});
  }
}
