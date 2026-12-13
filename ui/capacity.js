// Use binary units throughout. Only the server can decide if a sample fits a real request.
export const bytes=value=>{
  if(!Number.isFinite(value)||value<0)return "未知";
  const large=value>=1073741824;
  const n=value/(large?1073741824:1048576);
  return (Math.floor(n*(large?10:1))/(large?10:1)).toLocaleString("zh-CN")+(large?" GiB":" MiB");
};
export const processor=c=>[c.os==="macos"?"macOS":c.os==="linux"?"Linux":c.os,c.arch==="aarch64"?"ARM64":c.arch,c.cpu_threads+" 线程"].join(" · ");
export const reasons={fits:"容量符合",cpu:"线程不足",memory:"内存不足",disk:"磁盘不足",arch:"架构不符",os:"系统不符",
  request_expired:"到达时已过期",read_window_missing:"等待 A 确认",read_window_expired:"授权已到期",
  read_window_withdrawn:"授权已撤销",read_window_unavailable:"读取期限待核对",clock_uncertain:"时钟异常",
  stale:"采样已过期",not_sampled:"尚未采样",forbidden:"未获授权",unreachable:"暂时不可达",node_error:"采样失败",
  node_identity_error:"目标身份不符",service_identity_error:"服务身份被拒"};
export function currentCapacity(node,source,agent,now=Date.now()){
  const row=node?.capacity;
  if(!node?.resource_agents?.includes(agent)||row?.agent!==agent||row.source!==source||row.result!=="ok"||row.node!==node.id||row.action!=="resources")return;
  const age=now-Date.parse(row.sampled_at);
  const recorded=now-Date.parse(row.at);
  if(age>=-10000&&age<120000&&recorded>=-10000&&recorded<120000)return row.resources;
}
export function previewMatches(nodes,params) {
  return nodes.filter(n=>n.capacity).map(n=>{
    const c=n.capacity.resources;
    const reason=params.arch&&params.arch!==c.arch?"arch":c.disk_available_bytes<params.disk_mib*1048576?"disk":
      c.memory_available_bytes<params.memory_mib*1048576?"memory":c.cpu_threads<params.cpu_threads?"cpu":"fits";
    return {node:n.id,resources:c,reason,sampled_at:n.capacity.sampled_at};
  }).sort((a,b)=>a.reason===b.reason?b.resources.memory_available_bytes-a.resources.memory_available_bytes:
    a.reason==="fits"?-1:b.reason==="fits"?1:0);
}
