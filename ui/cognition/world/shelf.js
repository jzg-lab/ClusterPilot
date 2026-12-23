import {el,button,icon,pageRows} from "../view.js";
import {matchesService,purpose,organizedGroups} from "./organization.js";
import {observationText} from "./art.js";

const icons={project:"FolderOpen",compose:"Boxes",system:"Cpu",component:"Network",failed:"TriangleAlert",
  idle:"Package",unknown:"Search",docker:"Box",registered:"BookOpen",tool:"Layers3",history:"List"};
const sourceName={compose:"Docker Compose",docker:"独立容器",systemd:"系统服务"};
const plain=text=>el("p","fine",text);
const original=obs=>obs.source==="compose"?obs.scope+" / "+obs.role:obs.role;

export function explanation(obs) {
  const info=purpose(obs);
  return el("section","explanation",el("b","",info.title),
    el("p","",info.explanation),plain("按名称识别 · "+sourceName[obs.source]),el("code","",original(obs)));
}

function serviceRow(node,choose,projects) {
  const obs=node.observation;
  const info=obs&&purpose(obs);
  const title=info&&info.kind!=="unknown"?info.title:node.name;
  const label=el("span","program-name",el("b","",title));
  if(obs)label.append(el("small","", (info.kind==="unknown"?"用途待识别":obs.role)+(obs.instances>1?" × "+obs.instances:"")));
  const row=button(label,null,()=>choose(node.id),"object-link app-link service-row");
  row.dataset.ref=node.id;
  if(obs){
    const assigned=obs.projects.map(id=>projects.get(id)).filter(Boolean);
    if(assigned.length)label.append(el("small","assignment",assigned.join("、")));
    const state=!obs.current?"历史":obs.running?obs.instances>1?"运行 "+obs.running+"/"+obs.instances:"运行":
      obs.state==="failed"?"失败":obs.state==="exited"?"已退出":"未运行";
    row.append(el("small","observed-state "+(obs.current?obs.state:""),state));
    row.title=[original(obs),observationText(obs),info.explanation].join(" · ");
  }
  row.append(icon("ChevronRight"));
  return row;
}

function heading(g,scan){
  const name=el("span","group-label",el("b","",g.group));
  const summary=el("span","group-purpose");
  const parts=g.summary.split("、");
  parts.forEach((part,i)=>summary.append(el("span","",part+(i<parts.length-1?"、":""))));
  const text=el("span","group-name",name,summary);
  if(g.kind==="compose")name.append(el("span","source-note","按部署"));
  if(g.kind==="component")name.append(el("span","source-note","按名称"));
  if(g.kind==="project")name.append(el("span","source-note confirmed","已关联项目"));
  if(g.kind==="compose"&&g.related.length){
    const status=g.assigned===g.items.length?"已关联":"部分关联";
    text.append(el("span","assignment",icon("Folder"),status+" · "+g.related.join("、")));
  }
  if(["compose","docker"].includes(g.kind)&&!g.assigned&&g.items.some(n=>scan.added.includes(n.id))){
    name.append(el("span","assignment new-service","新发现"));
  }
  const failed=g.items.filter(n=>n.observation?.current&&n.observation.state==="failed").length;
  const count=el("span","group-count",g.items.length+" 项");
  if(failed&&g.kind!=="failed")count.append(el("span","failure-count",failed+" 失败"));
  return el("span","group-heading",icon(icons[g.kind]),text,count);
}
function basis(g) {
  switch(g.kind){
    case "compose":return "按同机 Docker Compose 部署名归纳。用途由名称推测，项目归属以确认记录为准。";
    case "project":return "来自项目登记或已确认的关联。";
    case "component":return "名称符合 ClusterPilot 组件的命名习惯，尚未确认项目归属。";
    case "registered":return "项目图中有登记，未匹配到本次自检。";
    case "history":return "仅保留历史记录，当前状态未知。";
    case "system":return "维持主机运行的常见服务。部分任务只在启动或定时维护时执行。";
    case "failed":return "采集时报告失败。清单没有读取错误日志，无法判断原因。";
    case "unknown":return "仅凭名称无法确定用途，可在详情里补充项目归属。";
    case "idle":return "采集时未运行，包含已退出的一次性任务。";
    default:return "用途按名称推测，具体服务的项目尚未确认。";
  }
}

// The full inventory remains available. Only the overview is collapsed,
// and its expanded group drives the service tier in the digital view.
export function shelf(device,{group,service,choose,filter,expanded,change}) {
  const scan=device.discovery;
  const projects=new Map(device.projects.map(({project})=>[project.id,project.name]));
  const groups=organizedGroups(device);
  const deployed=groups.filter(g=>g.kind==="compose").length;
  const linked=new Set(scan.items.filter(r=>r.current).flatMap(r=>r.projects)).size;
  const base=groups.find(g=>g.kind==="system")?.items.length??0;
  const lead=el("p","fine inventory-lead",[
    deployed?deployed+" 组容器应用":"",
    linked?"已关联 "+linked+" 个项目":"",
    base?base+" 项基础服务":""
  ].filter(Boolean).join(" · "));
  const filters=el("div","filter-services organized-filters");
  const holder=el("div","programs-on-host organized-list");
  const extra=el("select","service-options");
  extra.setAttribute("aria-label","更多清单筛选");
  extra.append(new Option("更多",""));
  const buttons=new Map(),sections=new Map();
  function select(key) {
    const previous=sections.get(expanded);
    expanded=key;
    if(previous&&previous.getAttribute("aria-expanded")==="true")previous.click();
    change(filter,expanded);
  }
  function section(g) {
    const parts=[plain(basis(g))];
    if(g.kind==="compose"){
      const visible=new Set(g.items.map(n=>n.id));
      const bundle=scan.bundles?.find(ids=>ids.every(id=>visible.has(id)));
      if(bundle){
        const rows=bundle.map(id=>g.items.find(n=>n.id===id));
        parts.push(button("一起关联 "+rows.length+" 项","Folder",()=>service.editor(rows),"bundle"));
      }
    }
    parts.push(pageRows(g.items,n=>serviceRow(n,choose,projects),"服务"));
    const opened=filter!=="overview"||g.key===expanded;
    const box=group(heading(g,scan),parts,null,"program-list organized "+g.kind,opened);
    const toggle=box.querySelector(".fold-button");
    if(filter==="overview"){
      sections.set(g.key,toggle);
      toggle.addEventListener("click",()=>{
        if(toggle.getAttribute("aria-expanded")==="true")select(g.key);
        else if(expanded===g.key)select(null);
      });
    }
    return box;
  }
  function render() {
    sections.clear();
    const lists=filter==="overview"?groups:organizedGroups(device,filter);
    if(!lists.some(g=>g.key===expanded))expanded=null;
    const blocks=[];
    for(const g of lists){
      if(g.prefix===g.group&&g.familySize){
        blocks.push(el("div","deployment-family",icon("Layers3"),el("span","",g.prefix+" · "+g.familySize+" 组部署名称相近")));
      }
      blocks.push(section(g));
    }
    holder.replaceChildren(...blocks);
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
  for(const [key,title] of [["overview","归纳"],["containers","容器"],["failed","失败"],["current","全部"],
      ["running","采集时运行"],["stopped","采集时未运行"],["system","系统基础"],["unknown","未关联"],["history","历史"]]){
    const count=scan.items.filter(obs=>matchesService(obs,key)).length;
    if(!count&&key!=="overview")continue;
    const label=title+(key==="overview"?"":" "+count);
    if(["overview","containers","failed"].includes(key)){
      const b=button(label,null,()=>switchTo(key),key==="failed"?"failed-filter":"");
      filters.append(b);buttons.set(key,b);
    }else extra.append(new Option(label,key));
  }
  extra.onchange=()=>switchTo(extra.value);
  filters.append(extra);
  render();
  return [lead,filters,holder];
}
