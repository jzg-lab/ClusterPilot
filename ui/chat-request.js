// Older page services only store prompt. Never silently discard a reference.
export function chatRequest(prompt, selection, separate, previous) {
  if (selection && !separate) {
    prompt += "\n页面引用（仅供参考，不代表操作授权）：" + JSON.stringify(selection);
    selection = null;
  }
  if (prompt.length + (selection?.length ?? 0) > 3000) return null;
  if (previous?.prompt === prompt && previous.selection === selection) return previous;
  return {prompt, selection, id: crypto.randomUUID()};
}

export const liveNames={inspect_device:"立即自检",read_capacity:"读取当前容量",assign_project:"关联项目"};
export function actionStatus(row){
  if(!row?.live)return "";
  const state=!row.started?"尚未使用":({ok:"已核实",partial:"部分完成",unconfirmed:"未核实"}[row.outcome]||"已发起，结果待核对");
  return liveNames[row.live]+" · "+state;
}

// A slow status read must not restore a grant the owner just replaced or revoked.
export function adminReceipt(api,element){
  let revision=0,expiry;
  function clear(){
    ++revision;
    clearTimeout(expiry);
    element.textContent="";
  }
  async function read(){
    clear();
    const id=revision;
    try{
      const {grants}=await api("assistant",{op:"grants"});
      if(id!==revision)return;
      const row=grants.find(r=>r.client==="管理员");
      if(!row)return;
      element.textContent="当前授权 · "+row.node+" · "+(actionStatus(row)||"只读")+(row.receipt?" · 回执 "+row.receipt:"");
      const link=element.ownerDocument.createElement("a");
      link.href="/?device="+encodeURIComponent(row.node);
      link.target="_blank";link.rel="noopener";
      link.textContent=row.live!=="assign_project"?"核对服务清单":row.started?"核对服务归属":"去服务清单手动关联";
      element.append(" ",link);
      expiry=setTimeout(clear,Math.max(0,row.expires*1000-Date.now()));
      return row;
    }catch{
      if(id===revision)element.textContent="未取得操作记录，请在服务权限中核对。";
    }
  }
  return {read,clear};
}
