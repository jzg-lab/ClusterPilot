import {$,actions,button,close,el,icon,note,problem,show} from "../view.js";
import {owner} from "./catalog.js";

const date=t=>new Date(t*1000).toLocaleString("zh-CN",{month:"numeric",day:"numeric",hour:"2-digit",minute:"2-digit",hour12:false});
const label=(text,input)=>el("label","connect-field",text,input);
const paragraph=text=>el("p","",text);
const scope=services=>services?"概况、服务与项目":"仅设备概况";
const pair=body=>owner("pairing",body,AbortSignal.timeout(45000));
const grants=async body=>{
  const result=await owner("assistant",body);
  if(result.error)throw Error(result.error==="conflict"?"授权已达上限，请先撤销不用的授权。":"授权未完成，请同步设备后再试。");
  return result;
};

function select(items){
  const box=el("select");
  for(const [value,name] of items)box.add(new Option(name,value));
  return box;
}
function copy(text,value,secret=false,fold=false){
  const code=el("code","",secret?"••••••••••••••••":value);
  const caption=fold?"复制安装命令":"复制";
  const copyButton=button(caption,null,async()=>{
    try {
      await navigator.clipboard.writeText(value);
      copyButton.textContent="已复制";
      setTimeout(()=>copyButton.textContent=caption,2000);
    } catch {
      code.textContent=value;code.hidden=false;
      const range=document.createRange();
      range.selectNodeContents(code);getSelection().removeAllRanges();getSelection().addRange(range);
      copyButton.textContent="请手动复制";
    }
  });
  copyButton.setAttribute("aria-label","复制"+text);
  if(fold){
    code.hidden=true;
    const toggle=button("查看命令",null,()=>{
      code.hidden=!code.hidden;
      toggle.textContent=code.hidden?"查看命令":"收起命令";
      toggle.setAttribute("aria-expanded",String(!code.hidden));
    });
    toggle.setAttribute("aria-expanded","false");
    return el("div","connect-copy connect-installer",el("div","",copyButton,toggle),code);
  }
  const reveal=secret?button("显示",null,()=>{
    code.textContent=reveal.textContent==="显示"?value:"••••••••••••••••";
    reveal.textContent=reveal.textContent==="显示"?"隐藏":"显示";
  }):null;
  return el("div","connect-copy",el("div","",el("b","",text),reveal,copyButton),code);
}

export function configuration(client,endpoint){
  if(client==="Codex")return '[mcp_servers.clusterpilot]\nurl = "'+endpoint+'"\nbearer_token_env_var = "CLUSTERPILOT_TOKEN"';
  if(client==="Claude Code")return JSON.stringify({mcpServers:{clusterpilot:{type:"http",url:endpoint,
    headers:{Authorization:"Bearer ${CLUSTERPILOT_TOKEN}"}}}},null,2);
  return "Streamable HTTP\n"+endpoint+"\nAuthorization: Bearer <访问令牌>";
}

export function onboarding(current){
  let data,poll,invitation,dialog,revision=0;
  const add=button("添加设备","Plus",()=>open("添加设备",pairing));
  const ai=button("接入 AI","Waypoints",()=>open("接入 AI",assistant));
  const entries=el("div","connect-actions",add,ai);
  const devices=el("div","connect-devices");
  $("resource-count").after(entries);
  $("directory").after(devices);
  entries.hidden=true;
  function clear(){
    revision++;clearTimeout(poll);invitation=null;
    if(dialog)dialog.replaceChildren();
    dialog=null;
  }
  $("modal").addEventListener("close",clear);
  window.addEventListener("pagehide",()=>{if(dialog){close();clear()}});
  function open(title,task){
    clear();
    dialog=el("section","connect");
    show(title,dialog);
    run(task);
  }
  function render(...parts){
    dialog.replaceChildren(...parts.filter(Boolean));
    $("modal").scrollTop=0;
  }
  async function run(task,quiet=false){
    const screen=dialog;
    if(!screen||screen.inert)return;
    const request=++revision;
    clearTimeout(poll);
    $("problem").hidden=true;
    if(!quiet)screen.inert=true;
    screen.setAttribute("aria-busy","true");
    if(!screen.childElementCount)render(paragraph("正在连接中枢…"));
    try{
      await task(async promise=>{
        const result=await promise;
        if(screen!==dialog||!$("modal").open||request!==revision)throw Error();
        return result;
      });
    }catch(e){
      if(screen!==dialog||!$("modal").open||request!==revision)return;
      if(screen.textContent==="正在连接中枢…")render(actions(button("重试","RefreshCw",()=>run(task))));
      else if(quiet)poll=setTimeout(()=>run(task,true),5000);
      problem(e instanceof TypeError||e.name==="TimeoutError"?Error("没有收到回复，请重新打开并核对结果。"):e);
    }finally{
      if(!quiet)screen.inert=false;
      if(request===revision)screen.removeAttribute("aria-busy");
    }
  }
  function submit(text,fn){return button(text,null,()=>run(fn),"primary")}
  function name(id){return data?.objects.get(id)?.name||"设备 "+id}
  async function assistant(wait){
    const {grants:active}=await wait(grants({op:"grants"}));
    const tools=select([["Codex","Codex"],["Claude Code","Claude Code"],["MCP","其他 MCP 客户端"]]);
    const targets=select(data.inventories.map(r=>[r.device,name(r.device)]));
    if(data.inventories.some(r=>r.device===current()?.id))targets.value=current().id;
    const level=select([["summary",scope(false)],["services",scope(true)]]);
    const duration=select([[600,"10 分钟"],[3600,"1 小时"],[86400,"24 小时"]]);
    const hint=paragraph("仅能读取上次自检的时间、覆盖范围与服务数量。");
    level.onchange=()=>hint.textContent=level.value==="summary"?"仅能读取上次自检的时间、覆盖范围与服务数量。":
      "还可查看服务名称、运行记录和已确认的项目名称。";
    render(paragraph("让自己的助手读取一台设备的已有清单。它不能发起自检、改配置或执行命令。"),
      el("div","connect-grid",label("使用的助手",tools),label("允许读取",targets),
        label("可见内容",level),label("有效期",duration)),hint,
      actions(submit("生成只读授权",async next=>{
        const services=level.value==="services";
        const grant=await next(grants({op:"grant",client:tools.value,device:Number(targets.value),seconds:Number(duration.value),services}));
        const title=tools.value==="Codex"?"~/.codex/config.toml":tools.value==="Claude Code"?".mcp.json":"连接参数";
        render(el("div","connect-success",icon("Check"),"已授权 "+tools.value+" · "+name(Number(targets.value))),
          paragraph(scope(services)+" · "+date(grant.expires)+" 到期"),
          copy("访问令牌",grant.token,true),
          paragraph(tools.value==="MCP"?"填入客户端的令牌栏，或替换下方占位符。":"在启动助手的环境中将 CLUSTERPILOT_TOKEN 设为上面的令牌。把配置合并到下方文件，再重新连接助手。"),
          copy(title,configuration(tools.value,location.origin+"/mcp")),
          paragraph("接好后可以问它「这台设备上次自检是什么时候？记录了多少项服务？」"),
          note("令牌仅在这里显示一次。请妥善保存，勿放进聊天、项目文件或版本库。"),
          actions(submit("管理授权",assistant),button("完成",null,close)));
      })),
      active.length&&el("div","connect-grants",el("h3","","有效授权 · "+active.length),...active.map(r=>{
        const revoke=button("撤销",null,()=>run(async next=>{
          await next(grants({op:"revoke",id:r.id}));await assistant(next);
        }));
        revoke.setAttribute("aria-label","撤销 "+r.client+" 对 "+name(r.device)+" 的授权");
        return el("div","connect-grant",el("div","",el("strong","",r.client+" · "+name(r.device)),
          paragraph(scope(r.services)+" · "+date(r.expires)+" 到期"),
          paragraph(r.last_read?"最近读取 "+date(r.last_read):"尚未读取")),revoke);
      })));
  }
  function directory(rows){
    devices.replaceChildren();
    $("resource-count").textContent=(data.devices.length+rows.length)+" 台设备 · "+data.projects.length+" 个项目";
    if(!rows.length)return;
    devices.append(el("h3","","接入的设备 · "+rows.length));
    for(const row of rows){
      const item=button(el("span","asset-name",row.name),"Server",()=>open(row.name,async()=>{
        render(paragraph(row.verified?"上次验证连通 "+date(row.verified):"已批准，等待验证连接。"),
          el("div","connect-meta","网络地址 "+row.address,el("br"),"设备编号 "+row.id),
          paragraph("已加入独立管理网络。未开放自检、项目读取或远程操作。"),
          actions(submit("重新验证",async wait=>{
            await wait(pair({op:"verify",id:row.id}));
            const state=await wait(pair({op:"status"}));
            directory(state.devices);
            render(el("div","connect-success",icon("Check"),"已验证连接"),actions(button("完成",null,close)));
          })));
      }),"asset");
      item.append(el("small","role",row.verified?"已验证":"待验证"));
      devices.append(item);
    }
  }
  async function pairing(wait){
    const state=await wait(pair({op:"status"}));
    directory(state.devices);
    if(!state.enabled){
      render(paragraph("这台中枢尚未启用设备配对。"),note("请先由管理员连接独立管理网络，并准备签名安装包。已有设备不受影响。"));
      return;
    }
    const p=state.pending;
    const justConnected=p?.phase==="connected"&&invitation?.pending.id===p.id;
    if(justConnected){
      invitation=null;
      render(el("div","connect-success",icon("Check"),p.name+" 已验证连接"),
        paragraph("设备已加入「"+state.network+"」。在资源目录的「接入的设备」里可以随时重新验证。"),
        note("没有开启自检、项目读取或远程操作。"),actions(button("完成",null,close,"primary")));
      return;
    }
    if(!p&&invitation){
      invitation=null;
      render(note("邀请已过期或已取消。请重新生成配对码。"),actions(submit("重新开始",pairing)));
      return;
    }
    if(!p||p.phase==="connected"){
      const input=el("input");
      input.placeholder="例如，工作室的服务器";input.maxLength=40;
      const next=submit("生成安装命令",async next=>{
        invitation=await next(pair({op:"invite",name:input.value.trim()}));
        await pairing(next);
      });
      input.oninput=()=>next.disabled=!input.value.trim();input.oninput();
      input.onkeydown=e=>{if(e.key==="Enter"&&!e.isComposing)next.click()};
      render(paragraph("在新服务器上运行一条命令，然后回来确认是你的设备。"),
        el("div","connect-platform",icon("Server"),el("div","",el("strong","","Linux 服务器"),
          paragraph("x86_64 · Python 3.9 及以上 · 无需管理员权限"))),
        label("给设备起个名字",input),
        paragraph("只加入「"+state.network+"」网络。不会自动采集程序或开放业务权限。"),actions(next));
      invitation=null;
      return;
    }
    const step=["issued","claimed"].includes(p.phase)?0:p.phase==="review"?1:2;
    const commands=!!invitation?.code&&invitation.pending.id===p.id&&p.phase==="issued";
    if(!commands)invitation={pending:p};
    const cancel=button("取消邀请",null,()=>run(async next=>{
      await next(pair({op:"cancel",id:p.id}));invitation=null;await pairing(next);
    }));
    const confirm=submit(p.phase==="approving"?"继续核对批准结果":"确认连接",async next=>{
      await next(pair({op:"approve",id:p.id,fingerprint:p.fingerprint}));await pairing(next);
    });
    const status=el("div","connect-progress",...["安装","核对指纹","验证连接"].map((text,i)=>
      el("span",i===step?"active":i<step?"done":"",i<step?icon("Check"):el("b","",String(i+1)),text)));
    const sections={
      issued:()=>commands?[paragraph("在新服务器的终端运行命令，按提示粘贴配对码。请保持终端打开。"),
        copy("安装命令",invitation.command,false,true),copy("一次性配对码",invitation.code,true)]:
        [note("配对码只显示一次。如果终端还没使用，请取消邀请后重新生成。")],
      claimed:()=>[paragraph("服务器已领取配对码，正在准备安装和生成身份。")],
      review:()=>[paragraph("请逐字核对服务器终端里的指纹。完全相同再确认。"),
        el("code","connect-fingerprint",p.fingerprint),paragraph("网络地址 "+p.address+" · 普通设备")],
      approving:()=>[paragraph("正在核对批准结果。无需重新安装。")],
      approved:()=>[paragraph("已批准，等待服务器启动并完成双向验证。终端中断时，可重新运行原安装命令。")]
    };
    status.setAttribute("aria-label","当前步骤");
    status.children[step].setAttribute("aria-current","step");
    render(status,el("strong","",p.name+" · "+(p.phase==="approved"?"等待连接":date(p.expires)+" 截止")),
      ...sections[p.phase](),
      p.phase!=="issued"&&state.command?el("details","",el("summary","","终端中断了？"),
        paragraph("在原服务器上用同一账号重新运行命令，继续上次配对。"),
        copy("安装命令",state.command,false,true)):null,
      actions(["review","approving"].includes(p.phase)?confirm:null,step<2?cancel:null,
        step===2?button("稍后查看",null,close):null));
    // Leave copy buttons, keyboard focus and check text alone while nothing changes.
    async function watch(next){
      const result=await next(pair({op:"status"}));
      if(result.pending?.id!==p.id||result.pending.phase!==p.phase)await pairing(next);
      else poll=setTimeout(()=>run(watch,true),3000);
    }
    poll=setTimeout(()=>run(watch,true),3000);
  }
  return (view,enabled)=>{
    data=view;
    devices.replaceChildren();
    entries.hidden=!view||!!view.discovery;
    ai.hidden=!view?.inventories?.length;
    if(!view&&dialog){close();clear()}
    if(view&&!view.discovery&&enabled)pair({op:"status"}).then(result=>{if(data===view)directory(result.devices)}).catch(()=>{
      if(data===view)devices.append(paragraph("接入设备暂未同步。"));
    });
  };
}
