import {$,el,button,icon,verb,pageRows,show,close,describe,evidence} from "../view.js";
import {artwork} from "./art.js";
import {purpose,serviceTitle} from "./organization.js";

// Keep the same explanation when following one of its endpoints. A new
// selection or a refreshed catalog must have its own matching evidence.
export function relations({choose,returnToRecord}) {
  const bar=$("resource-path");
  let path;
  function clear(){
    path=null;
    bar.hidden=true;
    bar.replaceChildren();
    $("earth-atlas").hidden=true;
  }
  function restore(data,ref){
    const ids=ref?.links;
    path=data.paths.get(ref?.object)?.find(p=>
      p.links.length===ids?.length&&p.links.every((link,i)=>link.id===ids[i]));
  }
  function render(data,node,device,advanced,previous){
    const paths=data.paths.get(node.id)??[];
    const shared=p=>!device||p.nodes.includes(device)||!p.nodes.some(n=>n.programs);
    path=paths.find(p=>p===path&&shared(p))
      ??paths.find(p=>shared(p)&&p.nodes.includes(previous))
      ??paths.find(shared)??paths[0];
    const related=new Set();
    for(const p of paths)for(const n of p.nodes){
      if(n!==node&&(n.class.entity==="project"||n.programs&&(!node.programs||p===path)))related.add(n.id);
    }
    if(device&&node!==device)related.add(device.id);
    const focus=bar.contains(document.activeElement);
    const parts=[];
    function nameOf(n){
      const usage=n.observation&&data.inventories&&purpose(n.observation);
      return serviceTitle(n,usage);
    }
    function item(n){
      const current=n===node,back=current&&node.recordOnly&&advanced;
      const title=nameOf(n);
      const name=el("span","",back?"返回 "+title:title);
      const b=button(name,back?"ArrowLeft":null,back?returnToRecord:()=>choose(n.id,path?.nodes.find(m=>m.programs)),"path-node");
      if(!back)b.prepend(artwork(n));
      b.dataset.id=n.id;
      b.title=n.observation?[n.observation.scope,n.observation.role].filter(Boolean).join(" / "):name.textContent;
      if(current)b.setAttribute("aria-current","true");
      if(current&&!back){
        b.setAttribute("aria-disabled","true");
        b.onclick=null;
      }
      return b;
    }
    function predicate(p,i){
      const link=p.links[i];
      return verb(link.kind,link.source!==p.nodes[i].id);
    }
    function connection(p,i){
      const link=p.links[i];
      const b=button(el("span","",predicate(p,i)),null,()=>{
        evidence({nodes:data.objects,at:data.at,sample:{}},data.documents.get(link),n=>choose(n.id));
      },"path-verb");
      b.append(icon("ChevronRight"));
      b.title="查看依据 · "+describe(data.objects,link);
      b.setAttribute("aria-label",b.title);
      return b;
    }
    if(node.recordOnly){
      const history=!node.observation.current;
      const status=history?"仅见于历史清单":advanced?"仅见于清单，图中定位到":"来自设备清单";
      if(node.observation.source==="compose")parts.push(el("span","path-scope",node.observation.scope));
      parts.push(item(node),el("span","path-verb",status),item(device));
      if(!advanced&&!history)parts.push(el("span","path-note",device.discovery.asking.includes(node.id)?"项目待确认":"暂未关联项目"));
    }else if(path){
      for(const [i,n] of path.nodes.entries()){
        if(i)parts.push(connection(path,i-1));
        parts.push(item(n));
      }
      if(paths.length>1){
        const more=button(paths.length+" 条路径","GitBranch",()=>{
          const row=p=>{
            const text=p.nodes.map((n,i)=>{
              const obs=n.observation;
              const title=obs?.source==="compose"?obs.scope+" / "+obs.role:nameOf(n);
              return i?predicate(p,i-1)+" "+title:title;
            }).join(" ");
            const b=button(text,null,()=>{
              close();
              path=p;
              const next=p.nodes.find(n=>!n.programs&&n!==node&&n.class.entity!=="project")??p.nodes.find(n=>n!==node);
              choose((next??node).id,p.nodes.find(n=>n.programs));
            },"path-choice");
            b.prepend(artwork(p.nodes.at(-1)));
            if(p===path)b.setAttribute("aria-current","true");
            return b;
          };
          show(nameOf(node)+" 的关联路径",pageRows(paths,row,"关联路径",paths.indexOf(path)));
        },"path-more");
        more.setAttribute("aria-label","查看 "+paths.length+" 条关联路径");
        parts.push(more);
      }
    }else{
      parts.push(item(node));
      if(node.inventoryOnly)parts.push(el("span","path-note","仅设备目录"));
      else if(node.class.entity==="project")parts.push(el("span","path-note","当前范围未见关联设备"));
    }
    bar.replaceChildren(...parts);
    bar.hidden=parts.length===1;
    $("earth-atlas").hidden=!!node.inventoryOnly;
    if(focus)bar.querySelector('[aria-current="true"]')?.focus({preventScroll:true});
    return {path,related,cross:path?.nodes.length===4?[path.nodes[0].id,path.nodes[3].id]:null};
  }
  return {render,clear,restore,path:()=>path};
}
