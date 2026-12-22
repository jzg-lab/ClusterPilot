// Only the index belongs in session history. The browser never receives a
// project name, search term, scroll snapshot or draft in a URL/history entry.
export function navigation(read,restore) {
  const epoch=performance.timeOrigin;
  const frames=[];
  let index=0;
  history.scrollRestoration="manual";
  history.replaceState({epoch,index},"");
  function remember(){
    const el=document.activeElement;
    const panel=document.querySelector(".story-panel:not([hidden])");
    frames[index]={
      ...read(), page:scrollY, scroll:panel?.scrollTop??0,
      focus:{id:el?.id, ...el?.dataset},
      search:document.getElementById("world-search")?.value,
      dialogScroll:document.getElementById("dialog-body").scrollTop
    };
  }
  function push(){
    remember();
    frames.length=++index;
    history.pushState({epoch,index},"");
  }
  window.addEventListener("popstate",event=>{
    const entry=event.state;
    if(entry?.epoch!==epoch||!frames[entry.index])return;
    remember();
    index=entry.index;
    const item=frames[index];
    restore(item);
    const dialog=document.getElementById("world-dialog");
    const panel=document.querySelector(".story-panel:not([hidden])");
    if(panel)panel.scrollTop=item.scroll;
    const input=document.getElementById("world-search");
    if(dialog.open && input && item.search!=null) {
      input.value=item.search;
      input.dispatchEvent(new Event("input"));
    }
    const scope=dialog.open?dialog:document;
    const {focus}=item;
    let target=focus.id&&document.getElementById(focus.id);
    if(target&&!scope.contains(target))target=null;
    if(!target) {
      const key=["go","lens","object","projectId","nodeId"].find(k=>focus[k]);
      if(key)target=Array.from(scope.querySelectorAll("button")).find(b=>b.dataset[key]===focus[key]&&b.getClientRects().length);
    }
    if(target?.getClientRects().length) target.focus({preventScroll:true});
    if(dialog.open)document.getElementById("dialog-body").scrollTop=item.dialogScroll;
    window.scrollTo(0,item.page);
  });
  return {push, back(){if(index)history.back();}, canBack:()=>index>0};
}
