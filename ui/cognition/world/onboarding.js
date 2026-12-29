import {$,actions,button,close,el,icon,note,problem,show} from "../view.js";
import {allowed,owner} from "./catalog.js";
import {actionStatus,adminReceipt,liveNames} from "../../chat-request.js";

const date=t=>new Date(t*1000).toLocaleString("zh-CN",{month:"numeric",day:"numeric",hour:"2-digit",minute:"2-digit",hour12:false});
const label=(text,input)=>el("label","connect-field",text,input);
const paragraph=text=>el("p","",text);
const scope=services=>services?"概况、服务与项目":"仅设备概况";
const pair=body=>owner("pairing",body,AbortSignal.timeout(45000));
const grants=async (body,project=false)=>{
  const result=await owner(project?"assistant/project":"assistant",body);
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

export function configuration(client,endpoint,project=false){
  const id=project?"clusterpilot_project":"clusterpilot";
  const env=project?"CLUSTERPILOT_PROJECT_TOKEN":"CLUSTERPILOT_TOKEN";
  if(client==="Codex")return '[mcp_servers.'+id+']\nurl = "'+endpoint+'"\nbearer_token_env_var = "'+env+'"';
  if(client==="Claude Code")return JSON.stringify({mcpServers:{[id]:{type:"http",url:endpoint,
    headers:{Authorization:"Bearer ${"+env+"}"}}}},null,2);
  return "Streamable HTTP\n"+endpoint+"\nAuthorization: Bearer <访问令牌>";
}

export function onboarding(current,talk,refresh){
  let data,features,poll,invitation,dialog,revision=0,monitor;
  let entry=new URLSearchParams(location.search).get("admin"),lastReceipt;
  const add=button("添加设备","Plus",()=>open("添加设备",pairing));
  const ai=button("接入 AI","Waypoints",()=>open("接入 AI",assistant));
  const admin=wait=>assistant(wait,true);
  const permissions=button("服务权限","SlidersHorizontal",()=>open("管理员的服务权限",admin));
  const pairDevice=button("添加设备","Plus",add.onclick);
  const status=el("small","fine");
  status.setAttribute("role","status");
  const receipt=adminReceipt(owner,status);
  permissions.hidden=pairDevice.hidden=true;
  $("talk-status").after(status,el("div","talk-actions",permissions,pairDevice));
  const recovery=button("备份与恢复","Database",()=>open("备份与恢复",backup),"connect-backup");
  const entries=el("div","connect-actions",add,ai,recovery);
  const banner=el("div","recovery-banner");
  banner.setAttribute("role","status");
  banner.hidden=true;
  document.querySelector("header").before(banner);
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
  window.addEventListener("pagehide",()=>{clearInterval(monitor);if(dialog){close();clear()}});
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
  function savedGrant(client,grant,subject,description,project,example){
    const env=project?"CLUSTERPILOT_PROJECT_TOKEN":"CLUSTERPILOT_TOKEN";
    const generic=client==="MCP"||client==="Orca";
    const title=client==="Codex"?"~/.codex/config.toml":client==="Claude Code"?".mcp.json":"连接参数";
    render(el("div","connect-success",icon("Check"),"已授权 "+client+" · "+subject),
      paragraph(description+" · "+date(grant.expires)+" 到期"),
      copy("访问令牌",grant.token,true),
      paragraph(client==="Orca"?"在 Orca 连接的常开主机上，给实际执行任务的助手配置下方 MCP 服务。手机只用来发任务。":
        generic?"填入客户端的令牌栏，或替换下方占位符。":"在启动助手的环境中将 "+env+" 设为上面的令牌。把配置合并到下方文件，再重新连接助手。"),
      copy(title,configuration(client,location.origin+(project?"/mcp/project":"/mcp"),project)),
      paragraph("接好后可以问它「"+example+"」"),
      note("令牌仅在这里显示一次。请妥善保存，勿放进聊天、项目文件或版本库。"),
      actions(submit("管理授权",project?projectGrant:assistant),button("完成",null,close)));
  }
  function modes(project){
    if(!features.harness||!data.inventories?.length)return null;
    const tabs=el("div","connect-tabs");
    tabs.setAttribute("role","group");
    tabs.setAttribute("aria-label","授权范围");
    for(const [text,fn] of [["设备与服务",assistant],["项目与知识",projectGrant]]){
      const b=button(text,null,()=>run(fn));
      b.setAttribute("aria-pressed",String((fn===projectGrant)===project));
      tabs.append(b);
    }
    return tabs;
  }
  function existing(rows,subject,detail,reload=assistant){
    if(!rows.length)return null;
    const refresh=button("刷新记录","RefreshCw",()=>run(reload));
    return el("div","connect-grants",el("h3","","有效授权 · "+rows.length,refresh),...rows.map(r=>{
      const revoke=button("撤销",null,()=>run(async next=>{
        await next(grants({op:"revoke",id:r.id},reload===projectGrant));
        if(reload===admin)receipt.clear();
        await reload(next);
      }));
      revoke.setAttribute("aria-label","撤销 "+r.client+" 对 "+subject(r)+" 的授权");
      return el("div","connect-grant",el("div","",el("strong","",r.client+" · "+subject(r)),
        paragraph(detail(r)+" · "+date(r.expires)+" 到期"),
        paragraph(r.last_read?"最近使用 "+date(r.last_read):"尚未读取"),
        r.live?paragraph(actionStatus(r)):null,
        r.receipt?el("details","",el("summary","","查看回执编号"),el("code","",r.receipt)):null),revoke);
    }));
  }
  const clients=()=>select(["Codex","Claude Code","Orca","MCP"].map(v=>[v,v==="MCP"?"其他 MCP 客户端":v]));
  const durations=()=>select([[600,"10 分钟"],[3600,"1 小时"],[86400,"24 小时"]]);
  async function assistant(wait,internal=false){
    if(!data.inventories?.length)return projectGrant(wait);
    const {grants:active}=await wait(grants({op:"grants"}));
    const mine=active.filter(r=>(r.client==="管理员")===internal);
    const tools=internal?null:clients(),duration=durations();
    const targets=select(data.inventories.map(r=>[r.device,name(r.device)]));
    if(internal){
      targets.add(new Option("选择一台设备",""),0);
      targets.value="";
    }else if(data.inventories.some(r=>r.device===current()?.id))targets.value=current().id;
    const level=select([["summary",scope(false)],["services",scope(true)]]);
    if(internal)level.value="services";
    const live=select([]),hint=paragraph(""),warning=note("");
    const create=submit("",async next=>{
      const services=level.value==="services",action=live.value;
      const grant=await next(grants({op:"grant",client:internal?"管理员":tools.value,device:Number(targets.value),
        seconds:Number(duration.value),services,live:action||undefined}));
      if(internal){
        receipt.read();
        render(el("div","connect-success",icon("Check"),"已授权管理员 · "+name(Number(targets.value))),
          paragraph(scope(services)+(action?" · 一次"+liveNames[action]:" · 只读")+" · "+date(grant.expires)+" 到期"),
          paragraph("从下一条消息起生效。请在对话里说明要办的事。"),
          actions(button("返回对话",null,()=>{
            close();
            const id=Number(targets.value);
            talk.ask(id===current()?.id?undefined:name(id));
          },"primary"),submit("管理授权",admin)));
        return;
      }
      savedGrant(tools.value,grant,name(Number(targets.value)),scope(services)+(action?" · 一次"+liveNames[action]:""),false,
        action==="inspect_device"?"请自检这台设备一次，告诉我有没有变化，附上回执编号。":
        action==="assign_project"?"列出未关联的服务，等我确认名称和范围后再关联。":
        action?"请读取一次当前的内存和磁盘余量，告诉我采样时间和回执编号。":"这台设备上次自检是什么时候？记录了多少项服务？");
    });
    function options(){
      const id=Number(targets.value),record=data.inventories.find(r=>r.device===id);
      live.replaceChildren(new Option("仅使用已有记录",""));
      if(record&&allowed(data.objects.get(id)))live.add(new Option("读取一次当前容量","read_capacity"));
      if(level.value==="services"&&record?.schedule?.until*1000>Date.now())live.add(new Option("发起一次自检","inspect_device"));
      if(features.admin&&record&&level.value==="services")live.add(new Option("关联一次项目","assign_project"));
      live.disabled=live.length===1;
      create.disabled=!record;
      hint.textContent=internal?"管理员使用的模型可看到设备概况、服务名称、运行记录和已确认的项目名称。":
        level.value==="summary"?"仅能读取上次自检时间、覆盖范围与服务数量。":"还可查看服务名称、运行记录和已确认的项目名称。";
      live.onchange();
    }
    live.onchange=()=>{
      warning.hidden=!live.value;
      const assign=live.value==="assign_project";
      warning.textContent=(assign?"可新建或选择一个项目，关联同一组最多 6 个未归属的服务。不部署程序。":
        live.value==="inspect_device"?"自检会更新这台设备的服务清单。":"读取内存、磁盘余量和线程数。")+"发起后即用掉一次机会，未收到结果也不能重试。";
      create.textContent=assign?"授权一次关联项目":live.value?"授权一次现场操作":internal?"允许只读":"生成只读授权";
    };
    level.onchange=targets.onchange=options;options();
    render(internal?null:modes(false),paragraph(internal?"对话一次只授权一台设备。新授权会替换当前授权，不影响外部 AI。":
      "选择助手能查看的设备。默认只读已有记录，不能执行命令。"),
      el("div","connect-grid",internal?null:label("使用的助手",tools),label("允许读取",targets),
        internal?null:label("可见内容",level),label("有效期",duration)),hint,
      label(internal?"允许的操作":"现场操作",live),warning,actions(create),
      existing(mine,r=>name(r.device),r=>scope(r.services),internal?admin:assistant));
  }
  async function projectGrant(wait){
    const {project,profiles,grants:active}=await wait(grants({op:"grants"},true));
    const titles={view:"查看项目关系",recall:"查阅关系与知识",learn:"整理项目知识",release:"读取发布副本版本",
      "recall+release":"查知识与发布版本",maintain:"变更维护人",builder:"登记构建职责"};
    const title=r=>titles[r.scope]||(r.scope.startsWith("recall+")?"查知识与版本 · ":"读取版本 · ")+(r.target||r.scope);
    const tools=clients(),duration=durations(),level=select(profiles.map(r=>[r.scope,title(r)]));
    const initial=profiles.find(p=>p.scope==="view")||profiles.find(p=>!["learn","builder","maintain"].includes(p.scope));
    if(initial)level.value=initial.scope;
    const hint=paragraph(""),list=el("details","connect-tools");
    const selected=()=>profiles.find(p=>p.scope===level.value);
    const create=submit("",async next=>{
      const p=selected();
      const grant=await next(grants({op:"grant",client:tools.value,scope:p.scope,seconds:Number(duration.value)},true));
      savedGrant(tools.value,grant,project,title(p),true,p.tools.includes("read_copy")||p.tools.includes("read_release")?
        "核实获准副本当前的提交号，附上读取回执。说清楚它能证明什么。":"这个项目直接和间接依赖哪些资源？请给依据，未知的单独列出。");
    });
    level.onchange=()=>{
      const p=selected(),write=["learn","builder","maintain"].includes(p.scope);
      hint.textContent=({learn:"助手可以直接创建和修改项目知识，变更会记录。不能修改设备登记和权限。",
        maintain:"允许把指定设备的日常维护人改为你。修改立即生效。",builder:"允许写入这项长期构建职责。修改立即生效。"}[p.scope]||
        (p.tools.includes("read_copy")||p.tools.includes("read_release")?"可核实指定副本的分支和提交号。读取结果不代表线上已发布。":"可查依赖、关系和登记依据。不能修改项目或操作设备。"));
      create.textContent=write?"允许修改并生成授权":"生成只读授权";
      list.replaceChildren(el("summary","","查看可用工具 · "+p.tools.length),el("code","",p.tools.join("  ")));
    };
    level.onchange();
    render(modes(true),el("div","connect-platform",icon("FolderOpen"),el("div","",el("strong","",project),paragraph("项目工作区 · 与设备清单单独授权"))),
      el("div","connect-grid",label("使用的助手",tools),label("有效期",duration)),label("允许做什么",level),hint,list,
      actions(create),existing(active,()=>project,r=>title(profiles.find(v=>v.scope===r.scope)||r),projectGrant));
  }
  async function backup(wait,refreshing){
    if(!features.backup){
      render(el("div","connect-platform",icon("Database"),el("strong","","尚未配置备用机")),
        paragraph("管理员需要准备一台备用机，指定哪些设备能一起检查主站，并配置独立的登录方式。"),
        note("配置完成后，可在这里选择备份位置、设置频率和演练恢复。"));
      return;
    }
    const state=await wait(owner("backup",{op:"status"}));
    if(refreshing&&!refreshing.disabled)return;
    const {targets,primary,plan:p,busy}=state;
    const target=select(targets.map(v=>[v.name,"备用机 "+v.name]));
    const freq=select([[1,"每小时"],[6,"每 6 小时"],[24,"每天"],[0,"仅手动"]]);
    if(p.target){target.value=p.target;freq.value=p.hours}
    const request=op=>async next=>{
      await next(owner("backup",{op,target:target.value,hours:Number(freq.value)}));
      await backup(next);
    };
    const save=submit("保存计划",request("save"));
    const now=button("立即备份",null,()=>run(request("now")));
    const drill=button("演练恢复",null,()=>run(request("drill")));
    const caption=el("strong"),address=el("a","connect-link","打开备用站",icon("ArrowUpRight"));
    address.target="_blank";address.rel="noopener noreferrer";
    function update(){
      const changed=p.target!==target.value||Number(freq.value)!==p.hours;
      save.disabled=busy||!changed;now.disabled=busy||changed;drill.disabled=busy||changed||!p.last;
      target.disabled=freq.disabled=busy;
      caption.textContent=primary+"  →  "+target.value;
      address.href=targets.find(v=>v.name===target.value).url+"/";
    }
    target.onchange=freq.onchange=update;update();
    const status=busy?"正在核对，请稍候…":p.failure||p.drill_error?"有记录需要核对":!p.target?"尚未开启":p.last?"已备份":p.hours?"等待首次备份":"仅手动备份";
    const item=(k,v)=>el("div","check-line",el("span","",k),el("span","",v));
    const stamp=t=>t?date(t):"暂无";
    const panel=el("div","backup-summary",el("strong","","主站 "+primary+" → 备用机 "+p.target),
      item("最近备份",stamp(p.last/1000)),item("最近校验",stamp(p.verified)),
      item("上次演练通过",stamp(p.drilled)),
      item("传输的数据",p.last?p.sent?Math.ceil(p.sent/1024)+" KB":"无新增数据":"暂无"),
      item("下次备份",p.hours?p.next*1000<=Date.now()?"一分钟内":stamp(p.next):"仅手动"));
    const notice=paragraph(status);
    notice.setAttribute("role","status");
    render(el("div","connect-platform",icon("Database"),el("div","",caption,notice),address),
      paragraph("请提前收藏备用站。主站失联后，备用机和所有观察设备都确认无法访问，才会自动打开只读副本。"),
      el("div","connect-grid",label("备份到",target),label("备份频率",freq)),
      p.failure?note(p.failure):null,p.drill_error?note(p.drill_error):null,p.target?panel:null,
      actions(save,now,drill),note("保存设备清单和项目归属"+(state.project?"、独立项目知识与回执":"")+(state.pi?"、管理员导出的 Pi 数据":"")+"。不复制登录凭据、代码或运行中的任务。演练不会切换站点。"));
    if(busy||p.hours&&p.next*1000<=Date.now())poll=setTimeout(()=>{
      if(save.disabled)run(next=>backup(next,save),true);
    },busy?1200:5000);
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
    const ask=stage=>button("带进度问管理员","MessageCircle",()=>{
      close();
      talk.ask("新设备配对 · "+stage);
    });
    const justConnected=p?.phase==="connected"&&invitation?.pending.id===p.id;
    if(justConnected){
      invitation=null;
      render(el("div","connect-success",icon("Check"),p.name+" 已验证连接"),
        paragraph("设备已加入「"+state.network+"」。在资源目录的「接入的设备」里可以随时重新验证。"),
        note("没有开启自检、项目读取或远程操作。"),
        actions(button("完成",null,close,"primary"),ask("已验证连接，未开启自检")));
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
        step===2?button("稍后查看",null,close):null,
        step===1?ask("等待核对指纹"):step===2?ask("等待验证连接"):null));
    // Leave copy buttons, keyboard focus and check text alone while nothing changes.
    async function watch(next){
      const result=await next(pair({op:"status"}));
      if(result.pending?.id!==p.id||result.pending.phase!==p.phase)await pairing(next);
      else poll=setTimeout(()=>run(watch,true),3000);
    }
    poll=setTimeout(()=>run(watch,true),3000);
  }
  async function checkGrant(afterReply){
    if(permissions.hidden)return;
    const row=await receipt.read();
    if(!afterReply||!row?.receipt||row.receipt===lastReceipt||row.live==="read_capacity"||permissions.hidden)return;
    lastReceipt=row.receipt;
    refresh();
  }
  function connect(view,sample={}){
    data=view;features=sample;
    const copy=sample.recovery;
    if(copy){
      const link=el("a","","查看状态",icon("ArrowUpRight"));
      link.href="/?status";
      const text=el("span");
      const display=state=>text.textContent=copy.primary+(state==="outage"?" 无法访问":" 连接待核对")+" · 备份于 "+date(copy.data/1000);
      display(copy.state);
      banner.replaceChildren(el("b","",copy.name+" 只读备用站"),text,link);
      clearInterval(monitor);
      monitor=setInterval(async()=>{
        try{
          const response=await fetch("/api/recovery",{redirect:"error",signal:AbortSignal.timeout(8000)});
          if(!response.ok)throw Error();
          const status=await response.json();
          if(status.snapshot!==copy.data)location.replace("/?status");
          else display(status.state);
        }catch{display("unknown")}
      },30000);
      document.body.dataset.recovery="";
      document.title="只读备用站 "+copy.name+" · ClusterPilot";
      banner.hidden=false;
    }
    devices.replaceChildren();
    entries.hidden=!view||!!view.discovery||!!copy;
    ai.hidden=!view?.inventories?.length&&!sample.harness;
    permissions.hidden=entries.hidden||!sample.admin||!view?.inventories?.length;
    if(permissions.hidden)receipt.clear();
    pairDevice.hidden=entries.hidden||!sample.pairing;
    if(view&&entry){
      const url=new URL(location.href);
      url.searchParams.delete("admin");
      history.replaceState(history.state,"",url);
      if(entry==="services"&&!permissions.hidden)permissions.click();
      if(entry==="pairing"&&!pairDevice.hidden)pairDevice.click();
      entry=null;
    }
    if(!view&&dialog){close();clear()}
    if(view&&!view.discovery&&sample.pairing&&!copy)pair({op:"status"}).then(result=>{if(data===view)directory(result.devices)}).catch(()=>{
      if(data===view)devices.append(paragraph("接入设备暂未同步。"));
    });
  }
  return {connect,checkGrant};
}
