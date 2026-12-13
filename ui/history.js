// A receipt establishes an event in the past. It confers no current service permission.
const states={
  matching_sample:"采样一致",matching_refusal:"拒绝一致",
  source_missing:"缺来源记录",target_missing:"缺目标记录",different_outcomes:"两端结果不同",
  identity_mismatch:"主体或动作不同",sample_mismatch:"采样不一致",conflicting_records:"同端记录冲突",
  expired_at_target:"迟到已拒绝",sample_not_received:"目标已采样，来源未收到",needs_review:"待核对"
};
export const matched=row=>["matching_sample","matching_refusal"].includes(row.state);
export function peerView(directory){
  const history=directory.peer_history;
  if(!history||!Array.isArray(history.rows)||!history.rows.length)throw new Error("没有可供核对的记录。");
  const target=directory.nodes.find(n=>n.id===history.target);
  if(!target||history.source!=="B"||history.target!=="C"||history.agent!=="observer")throw new Error("无法确认历史记录的来源。");
  // Never present the owner's samples, allowed actions or path as this peer's.
  return {
    at:directory.at,names:directory.names,source:history.source,agent:history.agent,peer_history:history,
    nodes:[{id:target.id,kind:target.kind,location:target.location,source:history.source,
      agents:[],resource_agents:[],link:"unknown",receipts:history.rows}]
  };
}
export function drawReceipts(host,node,format,element) {
  const key=JSON.stringify(node.receipts);
  if(host.dataset.key===key)return;
  host.dataset.key=key;
  host.replaceChildren();
  node.receipts.forEach((row,i)=>{
    const el=element("details","receipt");
    el.open=i===0;
    const label=row.action==="resources"?"资源采样":"主机名";
    const summary=element("summary","");
    summary.append(element("strong","",label),element("span",matched(row)?"good":"warn",states[row.state]||"待核对"),
      element("small","",format(row.recorded_at)));
    const id=element("input","");
    id.setAttribute("aria-label","历史请求编号");
    id.value=row.request_id;
    id.readOnly=true;
    id.onclick=()=>id.select();
    el.append(summary,element("span","","B / observer → C · "+(row.target_version==null?"目标版本未知":"目标授权 v"+row.target_version)));
    if(row.state==="expired_at_target")el.append(element("span","","来源未收到回复，目标确认请求已过期，未采样。"));
    if(row.state==="sample_not_received")el.append(element("span","","目标已执行，来源没有收到这次结果。请按请求编号核对。"));
    if(row.sampled_at)el.append(element("span","","目标采样 "+format(row.sampled_at)));
    el.append(id);
    host.append(el);
  });
}
