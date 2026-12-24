import {el,button,icon,pageRows} from "../view.js";
import {containsGroup,matchesService,purpose,serviceTitle} from "./organization.js";
import {serviceGroups} from "./catalog.js";
import {observationText} from "./art.js";

const icons={folder:"Folder",project:"FolderOpen",compose:"Boxes",system:"Cpu",component:"Network",
  network:"Globe",other:"Layers3",registered:"BookOpen",history:"List"};
const sourceName={compose:"Docker Compose",docker:"独立容器",systemd:"系统服务"};
const plain=text=>el("p","fine",text);
const original=obs=>obs.source==="compose"?obs.scope+" / "+obs.role:obs.role;

export function explanation(obs,info) {
  return el("section","explanation",el("p","",info.explanation),
    plain("按名称识别 · "+sourceName[obs.source]+(obs.instances>1?" · "+obs.instances+" 个实例":"")),
    el("code","",original(obs)));
}

function serviceRow(node,choose,projects,titles,group) {
  const obs=node.observation;
  const info=obs&&purpose(obs);
  const title=serviceTitle(node,info,group);
  const label=el("span","program-name",el("b","",title));
  const row=button(label,null,()=>choose(node.id),"object-link app-link service-row");
  row.dataset.ref=node.id;
  if(obs){
    if(info.kind==="unknown")label.append(el("small","","用途待识别"));
    else if(!titles||titles.indexOf(title)!==titles.lastIndexOf(title))label.append(el("small","",obs.role));
    const assigned=obs.projects.map(id=>projects.get(id)).filter(Boolean);
    if(assigned.length)label.append(el("small","assignment","已关联 "+assigned.join("、")));
    const state=!obs.current?"历史":obs.running?obs.instances>1?"运行 "+obs.running+"/"+obs.instances:"运行":
      obs.state==="failed"?"曾报错":obs.state==="exited"?"已退出":"未运行";
    row.append(el("small","observed-state "+(obs.current?obs.state:""),state));
    row.title=[original(obs),observationText(obs),info.explanation].join(" · ");
  }
  row.append(icon("ChevronRight"));
  return row;
}

function heading(g,scan,nested){
  const name=el("span","group-label",el("b","",nested?g.label:g.group));
  const text=el("span","group-name",name);
  if(!nested&&g.summary)text.append(el("span","group-purpose",g.summary));
  if(g.kind==="compose"&&g.related.length){
    const status=g.assigned===g.items.length?"已关联":"部分关联";
    text.append(el("span","assignment",status+" · "+g.related.join("、")));
  }
  if(!nested&&!g.assigned&&g.items.some(n=>n.observation?.current&&n.observation.source!=="systemd"&&scan.added.includes(n.id))){
    name.append(el("span","assignment new-service","新发现"));
  }
  const failed=g.items.filter(n=>n.observation?.current&&n.observation.state==="failed").length;
  const count=el("span","group-count",g.items.length+" 项");
  if(failed)count.append(el("span","failure-count",failed+" 项曾报错"));
  return el("span","group-heading",nested?null:icon(icons[g.kind]),text,count);
}

function basis(g) {
  switch(g.kind){
    case "folder":
      if(!g.assigned)return "按名称归类，尚未确认项目归属。";
      if(g.assigned===g.items.length)return "已确认项目归属。";
      return g.assigned+" 项已确认，其余 "+(g.items.length-g.assigned)+" 项按名称归类。";
    case "compose":return "来自同一组容器，归属以确认记录为准。";
    case "registered":return "项目图中有登记，未匹配到本次自检。";
    case "history":return "仅保留历史记录，当前状态未知。";
    case "system":return "部分任务只在开机或定时维护时运行。";
  }
}

// The full inventory remains available. Only the overview is collapsed,
// and its expanded group drives the service tier in the digital view.
export function shelf(device,{group,service,choose,filter,expanded,change}) {
  const scan=device.discovery;
  const projects=new Map(device.projects.map(({project})=>[project.id,project.name]));
  const filters=el("div","filter-services organized-filters");
  const holder=el("div","programs-on-host organized-list");
  const extra=el("select","service-options");
  extra.setAttribute("aria-label","更多清单筛选");
  extra.append(new Option("更多",""));
  const buttons=new Map(),sections=new Map();
  function select(key) {
    expanded=key;
    for(const [g,toggle] of sections){
      if(!containsGroup(g,key)&&toggle.getAttribute("aria-expanded")==="true")toggle.click();
    }
    change(filter,expanded);
  }
  function contents(g,parent) {
    const parts=[];
    const note=parent?null:basis(g);
    if(note)parts.push(plain(note));
    if(g.children){
      parts.push(el("div","subfolders",...g.children.map(child=>section(child,g))));
    }else{
      if(g.source==="compose"){
        const visible=new Set(g.items.map(n=>n.id));
        const bundle=scan.bundles?.find(ids=>ids.every(id=>visible.has(id)));
        if(bundle){
          const rows=bundle.map(id=>g.items.find(n=>n.id===id));
          parts.push(button("一起关联 "+rows.length+" 项","Folder",()=>service.editor(rows),"bundle"));
        }
      }
      // Keep the original name when two different programs have the same plain-language title.
      const titles=filter==="overview"&&g.items.map(n=>serviceTitle(n,n.observation&&purpose(n.observation),g));
      parts.push(pageRows(g.items,n=>serviceRow(n,choose,projects,titles,g),"服务"));
    }
    return parts;
  }
  function section(g,parent) {
    const opened=filter!=="overview"||containsGroup(g,expanded);
    const box=group(heading(g,scan,parent),()=>contents(g,parent),null,"program-list organized "+g.kind,opened);
    const toggle=box.firstElementChild;
    if(filter==="overview"){
      toggle.dataset.group=g.key;
      sections.set(g,toggle);
      toggle.addEventListener("click",()=>{
        if(toggle.getAttribute("aria-expanded")==="true")select(g.key);
        else if(containsGroup(g,expanded))select(parent?.key??null);
      });
    }
    return box;
  }
  function render() {
    sections.clear();
    const lists=serviceGroups(device,filter);
    holder.replaceChildren(...lists.map(g=>section(g)));
    if(filter==="failed")holder.prepend(plain("这是上次自检时程序报告的状态，业务是否受影响还需核实。"));
    if(!lists.length)holder.append(plain("没有匹配的服务。"));
    for(const [key,b] of buttons)b.setAttribute("aria-pressed",key===filter);
    extra.value=buttons.has(filter)?"":filter;
    extra.classList.toggle("active",!!extra.value);
  }
  function switchTo(key) {
    if(!key)key="overview";
    filter=key;expanded=null;
    render();
    change(filter,expanded);
  }
  for(const [key,title] of [["overview","按用途"],["failed","曾报错"],["current","全部"],["containers","容器"],
      ["running","采集时运行"],["stopped","采集时未运行"],["system","系统服务"],["unknown","未关联"],["history","历史"]]){
    const count=scan.items.filter(obs=>matchesService(obs,key)).length;
    if(!count&&key!=="overview")continue;
    const label=title+(key==="overview"?"":" "+count);
    if(["overview","failed"].includes(key)){
      const b=button(label,null,()=>switchTo(key),key==="failed"?"failed-filter":"");
      filters.append(b);buttons.set(key,b);
    }else extra.append(new Option(label,key));
  }
  extra.onchange=()=>switchTo(extra.value);
  filters.append(extra);
  render();
  return [filters,holder];
}
