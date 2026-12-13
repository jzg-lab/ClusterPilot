// Shared wording for hostname, resource and project reads. A timeout alone
// does not establish whether a target eventually executed the request.
export const readMessages={
  request_expired:"请求到达时已过期，目标没有执行。",
  invalid_deadline:"无法核对请求时限，请检查两端时间。",
  read_window_missing:"目标尚未收到 A 的授权确认。",
  read_window_expired:"离线读取期限已到，等待 A 重新确认。",
  read_window_withdrawn:"该读取授权已撤销。",
  read_window_unavailable:"目标暂时无法核对离线读取期限。",
  clock_uncertain:"目标时钟异常，校时后再试。"
};

export function drawWindows(host,node,{element,localTime,nodeName,demo,now,fresh}){
  const rows=(node.read_windows||[]).filter(r=>r.scope?.node===node.id);
  host.hidden=!rows.length;
  if(!rows.length){host.replaceChildren();delete host.dataset.key;return}
  const key=JSON.stringify([rows,rows.map(r=>r.read_until_unix>now),fresh,rows.map(r=>nodeName(r.scope.source))]);
  if(host.dataset.key===key)return;
  host.dataset.key=key;
  host.replaceChildren(element("h4","","离线读取权限"));
  for(const row of rows){
    const {scope:s,read_until_unix:end,confirmed_unix:confirmed}=row;
    const blocked=row.withdraw&&row.result==="ok"&&confirmed&&!end;
    const current=confirmed&&end>now&&row.result==="ok"&&!row.withdraw&&fresh;
    const text=!fresh?"目录待刷新":blocked?"已撤销":row.withdraw?"撤销待确认":
      !confirmed?"等待确认":!end?"已撤销":end<=now?"已到期":row.result!=="ok"?"续期未确认":"已确认";
    const title=element("div","section-title");
    title.append(element("strong","",nodeName(s.source)+" / "+s.agent),element("span","badge "+(current?"good":"warn"),text));
    const actions=[s.read_hostname?"主机名":null,s.read_resources?"资源":null].filter(Boolean);
    const info=element("details","window-proof");
    info.append(element("summary","","授权记录 · v"+s.version));
    if(confirmed)info.append(element("small","muted","签发于 "+localTime(confirmed)),element("code","",row.confirmed_id));
    if(row.result!=="ok"&&row.attempt_id){
      info.append(element("small","muted","最近尝试 "+localTime(row.attempt_unix)),
        element("span","warn",readMessages[row.result]||"暂无有效回执，请检查管理连接。"),
        element("code","",row.attempt_id));
    }
    info.append(element("p","","A 每 15 分钟确认一次，有效期最长 7 天。目标还会核对本地权限。"));
    host.append(title,element("p","",actions.join("、")+" · "+(demo?"模拟记录":"由 "+nodeName(node.id)+" 验权")));
    if(end)host.append(element("div","window-until","上次确认有效至 "+localTime(end)));
    host.append(info);
  }
}
