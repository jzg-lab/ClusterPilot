// The project scene is a preview, not an inventory. Complete the four
// directory planes and the one-hop edges shown on a machine. Keep the
// version and the earliest expiry across all pages, including empty pages.
export async function directoryScene(scene,read) {
  const {view}=scene;
  const nodes=new Map(view.nodes.map(item=>[item.id,item]));
  const edges=new Map();
  let until=view.until,partial=false;
  function add(page) {
    until=Math.min(until,page.until);
    for(const item of page.nodes)nodes.set(item.id,item);
    for(const doc of page.facts)if(doc.fact.type==="link")edges.set(doc.fact.id,doc);
  }
  add(view);
  async function list(layer) {
    let after=null;
    for(let page=0;page<16;page++) {
      const answer=await read({op:"plane",plane:{layer},after,limit:256});
      add(answer);
      if(!answer.truncated)return;
      if(!answer.after||answer.after.id===after?.id)break;
      after=answer.after;
    }
    partial=true;
  }
  await Promise.all(["hosts","computers","hardware","projects"].map(list));
  const budget={scans:2048,output:128};
  const roots=[...nodes.values()].filter(n=>["device","project"].includes(n.class.entity));
  // Bound the number of outstanding requests independently of graph size.
  async function collect() {
    while(roots.length) {
      const {id,class:kind}=roots.pop();
      const hop=kind.entity==="device"?{direction:"incoming",kind:"hosted_on"}:{direction:"outgoing",kind:null};
      const walk={root:{at:view.at,id},steps:[hop],repeat:false};
      let request={op:"explore",walk,budget};
      for(let page=1;page<=32;page++) {
        const answer=await read(request);
        add(answer);
        if(!answer.truncated)break;
        if(!answer.cursor||page===32){partial=true;break}
        request={op:"resume",cursor:answer.cursor,budget};
      }
    }
  }
  await Promise.all(Array.from({length:Math.min(roots.length,3)},collect));
  return {view:{...view,nodes:[...nodes.values()],facts:[...edges.values()],until,
    truncated:view.truncated||partial,partial}};
}
