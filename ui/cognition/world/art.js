import {icon} from "../view.js";
export const ns="http://www.w3.org/2000/svg";
const asset=name=>{
  const svg=document.createElementNS(ns,"svg"),use=document.createElementNS(ns,"use");
  svg.classList.add("object-artwork");
  svg.setAttribute("aria-hidden","true");
  if(name==="tech")svg.setAttribute("viewBox","0 0 156 208");
  use.setAttribute("href","#cp-"+name);
  svg.append(use);
  return svg;
};
export const person=()=>asset("tech");
export function artwork(node) {
  if(node.computer)return icon("Monitor");
  if(node.programs)return asset("rack");
  if(node.members||node.class.entity==="project"||node.class.entity==="replica")return asset("folder");
  // These symbols are decoration. Neither artwork nor a display name
  // establishes the type, identity, running state or owner of a service.
  const name=node.name.toLowerCase();
  if(name.includes("redis"))return asset("redis");
  if(/web|网页|开发版|网站|工作台/.test(name))return asset("web");
  if(/worker|中枢|观察端|引擎/.test(name))return asset("worker");
  return asset("node");
}
export function observationText(item) {
  if(!item)return "已登记";
  if(!item.current)return "历史记录";
  if(item.status_at){
    if(!item.running)return item.state==="failed"?"采集时程序报错":item.state==="exited"?"采集时已退出":"采集时未运行";
    return item.instances>1?"采集时运行 "+item.running+"/"+item.instances:"采集时运行";
  }
  if(!item.running)return item.state==="exited"?"已退出":item.state==="failed"?"程序报错":"未运行";
  if(item.running!==item.instances)return item.running+" / "+item.instances+" 运行中";
  return item.instances+" 实例";
}
