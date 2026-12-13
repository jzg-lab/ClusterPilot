// A synthetic fixture. These scope projections are examples, never access controls.
const projects = [
  {id:"p1", owner:"a", title:"官网", role:"保存代码", preview:"web", color:0xe9a358, at:3},
  {id:"p2", owner:"a", title:"画册", role:"角色待登记", preview:"folio", color:0xb66e4a, at:2},
  {id:"p3", owner:"b", title:"商店", role:"角色待登记", preview:"store", color:0x61917d, at:1}
];
export const finishes = {silver:0xd6d8d3, sage:0x84aca0, copper:0xd3976e};
export const placeTypes={home:"家庭",studio:"个人工作室",office:"公司办公室",other:"其他场所"};
export const defaults = {version:0, name:"小银盒", slot:"left", finish:"silver", space:"我的空间", type:"home"};
export const storeKey = "clusterpilot.study.v1.owner.home.d1.1";
export function validate(value) {
  if (!value || typeof value.name !== "string" || !value.name.trim() || value.name.length > 24 ||
      !["left","right"].includes(value.slot) || typeof value.finish !== "string" || !Object.hasOwn(finishes,value.finish) ||
      !Number.isSafeInteger(value.version) || value.version < 0) throw Error("请检查设备名和摆放选项");
  // Older local layouts only saved the device. Preserve both the device and edit counter.
  const {space=defaults.space,type=defaults.type}=value;
  if(typeof space!=="string"||!space.trim()||space.length>24||
    typeof type!=="string"||!Object.hasOwn(placeTypes,type))throw Error("请检查空间名称和场所类型");
  return {name:value.name.trim(), slot:value.slot, finish:value.finish, version:value.version, space:space.trim(),type};
}
export function snapshot(scope, settings, extraBuild=false) {
  const own = scope === "all";
  const items = projects.filter(p=>own || p.owner===scope).map(p=>({
    ...p, customer:p.owner==="a" ? "甲客户" : "乙客户"
  }));
  const device = {id:"d1",name:own ? settings.name : "代码机",role:"保存代码"};
  if (own) Object.assign(device, {slot:settings.slot, finish:settings.finish,space:settings.space,type:settings.type});
  const running=own&&extraBuild;
  if(running)items.find(p=>p.id==="p1").running=true;
  return {own,items,device,running,revision:running?2:1};
}
// Only owner fixtures know the personal device, network route and data locations.
// The example varies one fact: whether Tokyo has already accepted a second job.
export function removalImpact(data,id) {
  if(!data.own)return null;
  const build = data.running
    ? ["可继续","东京已接下构建 q4，输入和执行程序都在东京，无需再次提交。"]
    : ["已完成","东京已生成预览 a1，构建 q2 无需重做。"];
  switch(id) {
    case "B": return [build,
      ["需重连","上次请求经香港转发。先尝试直连东京，再核对备用中继能否取回结果。"],
      ["待验证","香港还负责确认设备身份。仅靠转发，无法保证两端重启后能重新入网。"]];
    case "C": return [
      data.running?["会中断","东京正在执行构建 q4。先等完成并取回回执，未知结果不能直接重派。"]:
        ["已完成","构建 q2 已结束，停机不会再次执行。"],
      ["需迁移","预览 a1 只登记在东京。先从另一台设备读回并核对文件，再安排停机。"],
      ["待验证","本地代码和构建版本不同，仍需确认可复现构建所用版本。"]];
    case "d1": return [build,
      ["需迁移","官网的本地代码为 8c24df1，东京记录的版本不同。先交接未同步的内容。"],
      ["待验证","画册和商店尚未登记副本用途，需要逐项核对。"]];
    default:return null;
  }
}
// Apply any direct selection after sorting visible projects. Keep the open tray
// positions stable until the device is opened again.
export function sortProjects(rows, favorites=[], direct) {
  const tier = p => p.pending ? 0 : favorites.includes(p.id) ? 1 : p.running ? 2 : 3;
  const sorted = [...rows].sort((a,b) => tier(a)-tier(b) ||
    (tier(a)===1 ? favorites.indexOf(a.id)-favorites.indexOf(b.id) : 0) ||
    (b.at ?? -Infinity)-(a.at ?? -Infinity) ||
    (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  const selected=sorted.find(p=>p.id===direct);
  const trays=sorted.slice(0,3);
  if (selected && !trays.includes(selected)) trays[2]=selected;
  return {sorted,trays};
}
