// A simulation can replay known dependencies. The live UI only has a
// directory and one source's route observations, so it must stay conservative.
export function demoImpact(source,id){
  if(source!=="A"||id!=="B")return null;
  return [
    ["东京 C 上的构建继续","模拟任务已由 C 接单，输入与产物均在 C。B 退出无需重启构建。"],
    ["Mac 与 C 需要重连","预演假设 B 正在为 Mac 转发。备用中继尚未验证，取回结果可能暂时失败。"],
    ["数据部分仍未核实","模拟构建没有使用 B 的资料。未登记的资料和其他任务不在本次检查内。"],
    ["下一步","先证实备用中继可以转发，并验证 Mac 重启后仍能联系 C。"]
  ];
}
