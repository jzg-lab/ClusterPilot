// The project scene is a preview, not an inventory. Complete the four
// directory planes and the one-hop edges shown on a machine. Keep the
// version and the earliest expiry across all pages, including empty pages.
export async function directoryScene(scene,read,{batch,depth=0,selected,detail}={}) {
  const {view}=scene;
  const nodes=new Map(view.nodes.map(item=>[item.id,item]));
  const edges=new Map(),details=new Map();
  let until=view.until,partial=false;
  function add(page) {
    until=Math.min(until,page.until);
    for(const item of page.nodes)nodes.set(item.id,item);
    for(const doc of page.facts)if(doc.fact.type==="link")edges.set(doc.fact.id,doc);
  }
  add(view);
  // Inside the last ring a complete, unfolded projection already includes
  // every incident link. The boundary itself still needs a one-hop read.
  let covered=new Set();
  if(depth>0&&view.truncated===false&&!scene.folded?.length){
    covered.add(scene.focus);
    for(let hop=1;hop<depth;hop++){
      const next=new Set(covered);
      for(const {fact:{source,target}} of edges.values()){
        if(covered.has(source))next.add(target);
        if(covered.has(target))next.add(source);
      }
      covered=next;
    }
  }
  // Only independent reads are batched. A cursor is always consumed once,
  // in order, by the same reader that issued it.
  async function collect(reads){
    const size=batch?8:3;
    for(let i=0;i<reads.length;i+=size){
      const group=reads.slice(i,i+size);
      const pages=batch?await batch(group):await Promise.all(group.map(read));
      await Promise.all(group.map(async(req,j)=>{
        let page=pages[j];
        if(req.op==="details"){
          details.set(req.object.id,page);
          return;
        }
        const plane=req.op==="plane",limit=plane?16:32;
        for(let n=1;n<=limit;n++){
          add(page);
          if(!page.truncated)return;
          if(n===limit)break;
          if(plane){
            if(!page.after||page.after.id===req.after?.id)break;
            req={...req,after:page.after};
          }else{
            if(!page.cursor)break;
            req={op:"resume",cursor:page.cursor,budget:req.budget};
          }
          page=await read(req);
        }
        partial=true;
      }));
    }
  }
  await collect(["hosts","computers","hardware","projects"].map(layer=>({op:"plane",plane:{layer},after:null,limit:256})));
  const budget={scans:2048,output:128},links=[],fields=[];
  for(const {id,class:kind} of nodes.values()){
    if(covered.has(id)||!["device","project"].includes(kind.entity))continue;
    const object={id,at:view.at},device=kind.entity==="device";
    const hop=device?{direction:"incoming",kind:"hosted_on"}:{direction:"outgoing",kind:null};
    links.push({op:"explore",walk:{root:object,steps:[hop],repeat:false},budget});
  }
  await collect(links);
  for(const {id,class:kind} of nodes.values()){
    if(kind.entity!=="device")continue;
    if(detail&&selected.id===id)details.set(id,detail);
    else fields.push({op:"details",object:{id,at:view.at},wiki:false});
  }
  await collect(fields);
  return {view:{...view,nodes:[...nodes.values()],facts:[...edges.values()],until,
    truncated:view.truncated||partial,partial},details};
}
