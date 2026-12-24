// A local reading aid for the last inventory. These hints never become
// project links, deployment identities, permissions or health assertions.
const names=new Map();
function describe(keys,title,explanation,kind="tool") {
  for(const key of keys.split(" "))names.set(key,{title,explanation,kind});
}
describe("nginx caddy traefik haproxy apache2 httpd","网站入口","通常接收网页请求，提供静态内容或转发到后端。具体网站需看项目登记。");
describe("postgres postgresql mysql mariadb mongodb mongod db database","数据库","保存应用数据，可能由多个应用共用。");
describe("redis redis-server memcached valkey","缓存","通常保存常用数据、会话或任务队列。");
describe("rabbitmq kafka nats","消息队列","在不同服务之间传递消息或任务。");
describe("minio","对象存储","为应用保存文件等对象。");
describe("prometheus node-exporter","指标采集","收集程序或设备的运行指标。");
describe("grafana","监控看板","把指标和日志展示为图表。");
describe("x-ui 3x-ui","网络管理面板","通常用来设置和管理网络连接。");
describe("remnanode remnawave-node","网络连接","通常由 Remnawave 管理，负责接收和转发网络连接。清单里看不到谁在使用它。","network");
describe("remnawave","管理后台","通常用来集中管理 Remnawave 的用户和网络连接。","network");
describe("web frontend front ui client","网页界面","在浏览器里显示页面，方便用户操作。","app");
describe("backend api server","后台处理","接收用户请求，处理数据并返回结果。","app");
describe("app application","应用主程序","处理这套应用的主要功能。","app");
describe("worker jobs queue","后台任务","异步处理排队的耗时工作。","app");
describe("migrate migration migrations","数据迁移","通常在部署时更新数据结构，执行后可以退出。","app");
describe("chat","聊天服务","处理对话或消息。","app");
describe("backup","备份任务","通常用来备份应用或数据。","app");
describe("maintenance","维护任务","通常执行应用的定期维护。","app");
describe("cert certbot acme","证书维护","通常用来申请或更新证书。","app");
describe("guard","守护任务","可能用于检查或维护应用状态，具体策略未知。","app");
describe("edge gateway proxy","访问入口","通常接收访问请求，转交给相应的应用。","app");
describe("admin dashboard","管理后台","通常供管理员查看和调整应用设置。","app");

function system(keys,title,detail){describe(keys,title,detail,"system")}
system("ssh sshd","远程登录","为管理员提供远程终端连接。");
system("sshd-keygen sshd@sshd-keygen","登录服务初始化","准备远程登录服务所需的主机信息。");
system("docker containerd podman","容器运行环境","在这台机器上管理容器的启动和运行，可供多套应用共用。");
system("systemd-journald logrotate systemd-journal-flush systemd-journal-catalog-update","系统日志","记录、整理或轮换系统和程序日志。");
system("systemd-logind user user-runtime-dir systemd-user-sessions getty serial-getty getty-static wtmpdb-update-boot","登录与会话","管理终端、用户登录和会话环境。");
system("systemd-timesyncd chronyd ntp","时间同步","校准服务器时钟。");
system("systemd-resolved","域名解析","帮助程序把域名解析为网络地址。");
system("systemd-networkd networking ifupdown-pre netplan-ovs-cleanup","网络配置","配置网络接口和连接。");
system("ufw nftables firewalld apparmor","系统防护","管理系统或网络访问规则。");
system("dbus dbus-broker","系统消息总线","让同一台机器上的系统程序互相通信。");
system("cron crond anacron","定时任务","按计划启动例行工作，清单没有读取任务内容。");
system("qemu-guest-agent","虚拟机管理","让虚拟机与宿主机交换运行状态。");
system("apt-daily apt-daily-upgrade unattended-upgrades dpkg-db-backup man-db ldconfig","软件维护","维护系统软件、索引或软件包数据库。");
system("fstrim e2scrub_all e2scrub_reap","磁盘维护","检查文件系统或整理空闲存储空间。");
system("console-setup keyboard-setup grub-common kmod-static-nodes modprobe rc-local rescue emergency","系统启动与恢复","支持机器启动、硬件初始化或故障恢复。");
system("cloud-config cloud-final cloud-init cloud-init-local cloud-init-hotplugd","云主机初始化","在云主机启动或设备变化时应用系统配置。");
system("uuidd","系统标识生成","为程序生成唯一标识。");
system("systemd-udevd","设备管理","处理设备的识别和变化。");

const components=new Map([
  ["web","网页网关"],["ui","用户展示与交互页"],["controller","设备管理中枢"],
  ["executor","任务执行服务"],["inventory","查找已安装的服务"],["read-status","状态读取"],
  ["node","设备接入"],["member-node","设备接入"],["peer","检查设备连接"],["peers","检查设备连接"],
  ["links","上报连接情况"],["link-local","检查本机连接"],["easytier","设备互联"],["member-mesh","设备互联"],
  ["publication","发布服务"],["admission-publisher","准入信息发布"],["admission-monitor","准入状态监测"],
  ["admission-source","准入信息来源"],["relay","备用中继"],["standby","备用连接"],
  ["device-renew","设备续期"],["overlay-filter","限制设备间的访问"]
]);

const hint=(title,explanation,kind="system")=>({title,explanation,kind});
const unknown=hint("用途待识别","仅凭这条服务名称还无法确定用途。","unknown");
export function purpose(obs) {
  const unit=obs.source==="systemd";
  const raw=obs.role.toLowerCase().replace(/\.service$/,"");
  const key=unit?raw.split("@")[0]:raw;
  if(key.startsWith("clusterpilot-")){
    const title=components.get(key.slice("clusterpilot-".length))??(/^clusterpilot-release-transfer\d*$/.test(key)?"发布传输":null);
    if(title)return hint(title,"按 ClusterPilot 的组件名称识别，具体归属以项目登记为准。","component");
  }
  if(obs.source==="compose"&&obs.scope==="remnawave-node"&&key==="node")return names.get("remnanode");
  const known=names.get(raw)??names.get(key);
  // A container called "ssh" or "docker" is not a host system unit.
  if(known&&(unit||known.kind!=="system"))return known;
  if(unit){
    if(/^systemd-(fsck|growfs|quota|repart|remount)/.test(key))return hint("文件系统维护","检查、挂载或调整文件系统。");
    if(key.startsWith("systemd-network"))return hint("网络配置","准备网络配置或等待网络可用。");
    if(key.startsWith("systemd-udev"))return hint("设备初始化","识别和初始化硬件设备。");
    if(key.startsWith("systemd-tmpfiles"))return hint("临时文件维护","建立或清理系统运行所需的临时文件。");
    if(/^systemd-(suspend|hibernate|hybrid-sleep)/.test(key))return hint("休眠与唤醒","支持系统休眠、挂起或恢复。");
    if(/^systemd-/.test(key))return hint("系统管理单元","名称符合 Linux 系统管理组件的命名习惯，部分组件只在启动或特定事件时执行。");
    if(/^initrd-/.test(key))return hint("启动环境","在系统启动时准备磁盘和运行环境。");
  }
  const role=names.get(raw.split(/[-_.]/).at(-1));
  return role&&!["system","network"].includes(role.kind)?role:unknown;
}

const scopeHints=new Map([["minishop","小商店"],["shop","商店"],["chat","聊天应用"],["blog","博客"],
  ["gallery","相册"],["photos","相册"],["edge","访问入口"],["studio","工作室"]]);
function deploymentHint(scope) {
  for(const word of scope.toLowerCase().split(/[-_.]/).reverse()){
    if(scopeHints.has(word))return scopeHints.get(word);
  }
}

export function matchesService(obs,filter) {
  if(filter==="history")return !obs.current;
  if(!obs.current)return false;
  switch(filter){
    case "containers":return ["compose","docker"].includes(obs.source);
    case "failed":return obs.state==="failed";
    case "unknown":return !obs.projects.length;
    case "running":return !!obs.running;
    case "stopped":return !obs.running;
    case "system":return purpose(obs).kind==="system";
    default:return true;
  }
}

// Explicit associations win. Compose scope is only a grouping key inside
// one device's view. Even identical names do not merge service IDs.
function classify(obs,info,filter,scopes) {
  if(!obs)return ["registered","仅有登记",8];
  if(filter==="history")return ["history","历史清单",0];
  if(obs.source==="compose")return ["compose",obs.scope,0];
  if(obs.projects.length)return ["project","已关联项目",1,[...obs.projects].sort()];
  if(info.kind==="component")return ["component","ClusterPilot",0];
  if(info.kind==="network")return ["network","Remnawave",0];
  if(info.kind==="system")return ["system","系统服务",9];
  if(scopes){
    const name=unitName(obs);
    if(scopes.has(name)||component(name,scopes))return ["companion",name,0];
  }
  return ["other","其他程序",5];
}
function summarize(g,projects) {
  const ids=new Set(),titles=new Set();
  g.assigned=0;
  g.items.sort((a,b)=>Number(b.observation?.state==="failed")-Number(a.observation?.state==="failed")||
    Number(!!b.observation?.running)-Number(!!a.observation?.running)||a.name.localeCompare(b.name,"en",{numeric:true}));
  for(const node of g.items){
    const obs=node.observation;
    if(!obs)continue;
    if(obs.projects.length)g.assigned++;
    for(const id of obs.projects)ids.add(id);
    const info=purpose(obs);
    if(info.kind!=="unknown")titles.add(info.title);
  }
  g.ids=[...ids];
  g.related=g.ids.map(id=>projects.get(id)).filter(Boolean);
  if(g.kind==="project"&&g.related.length)g.group=g.related.join("、");
  g.summary=brief([...titles]);
  if(g.kind==="system")g.summary="维持服务器日常运行";
  if(g.kind==="other"&&!g.summary)g.summary="用途待识别";
  g.background=["system","registered"].includes(g.kind);
  return g;
}
const brief=roles=>roles.slice(0,3).join("、")+(roles.length>3?"等":"");

// Only fold a known part into an existing app on this device. A common
// first word (or a generic environment name) alone isn't evidence.
const parts=new Map([...scopeHints,["node","配套节点"],["web","网页"],["frontend","网页"],
  ["api","后台处理"],["backend","后台处理"],["worker","后台任务"],["admin","管理后台"],
  ["gateway","访问入口"],["proxy","访问入口"],["db","数据库"],["redis","缓存"],["backup","备份任务"]]);
const unitName=obs=>obs.role.toLowerCase().replace(/\.service$/,"").split("@")[0];
const generic=new Set(["test","demo","prod","stage","default","docker","system","common","shared","server","service","project"]);
const partName=scope=>scope.match(/^(.+)[-_.]([^-_.]+)$/);
function component(scope,scopes){
  const match=partName(scope);
  if(!match||!parts.has(match[2]))return;
  const [,base,suffix]=match;
  if(base==="remnawave")return ["Remnawave",suffix==="node"?"网络连接":parts.get(suffix)];
  if(scopes.has(base))return [scopes.get(base),parts.get(suffix)];
}
function appNames(device,projects){
  const scopes=new Map(),standalone=new Set();
  function record(name){
    const key=name.toLowerCase();
    if(key.length>=4&&!generic.has(key)&&!names.has(key))scopes.set(key,name);
  }
  for(const name of projects.values())record(name);
  for(const {observation:obs} of device.programs){
    if(!obs?.current)continue;
    if(obs.source==="compose")record(obs.scope);
    else if(!obs.projects.length&&purpose(obs).kind==="unknown")standalone.add(unitName(obs));
  }
  for(const {observation:obs} of device.programs){
    if(!obs?.current||obs.source==="compose"||obs.projects.length)continue;
    const match=partName(unitName(obs));
    if(match&&parts.has(match[2])&&standalone.has(match[1])&&!scopes.has(match[1]))record(match[1]);
  }
  return scopes;
}
function application(g,scopes) {
  if(g.kind!=="compose"&&g.kind!=="companion")return [g.group,g.kind==="project"?"已关联服务":g.summary];
  const scope=g.group.toLowerCase();
  if(scope==="remnanode")return ["Remnawave","网络连接"];
  if(scope==="clusterpilot")return ["ClusterPilot","主应用"];
  if(scope==="remnawave")return ["Remnawave","管理后台"];
  return component(scope,scopes)??[scopes.get(scope)??g.group,deploymentHint(scope)??"主应用"];
}

function folders(groups,projects,scopes) {
  const roots=new Map(),result=[],apps=[],owners=new Map();
  function record(name,id){
    const key=name.toLowerCase();
    owners.set(key,owners.has(key)&&owners.get(key)!==id?null:id);
  }
  for(const [id,name] of projects)record(name,id);
  for(const g of groups)if(g.kind==="compose")for(const id of g.ids)record(g.group,id);
  for(const g of groups){
    if(!["project","compose","component","network","companion"].includes(g.kind)){result.push(g);continue}
    const [base,part]=application(g,scopes);
    // A part can contradict the base app's owner, never establish it.
    const key=base.toLowerCase();
    if(g.ids.some(id=>id!==owners.get(key)))owners.delete(key);
    if(g.ids.length>1){result.push(g);continue}
    g.label=part;
    apps.push([base,g]);
  }
  // Keep a renamed app together only while its project is unambiguous.
  for(const [base,g] of apps){
    const id=g.ids[0]??owners.get(base.toLowerCase());
    const key=JSON.stringify(["folder",id??base]);
    if(!roots.has(key))roots.set(key,{key,kind:"folder",order:0,group:projects.get(id)??base,children:[]});
    roots.get(key).children.push(g);
  }
  for(const root of roots.values()){
    // Keep deployments distinct. A standalone copy can share a purpose
    // with exactly one deployment without joining its assignment batch.
    const byPurpose=new Map();
    for(const g of root.children)if(g.kind==="compose")byPurpose.set(g.label,byPurpose.has(g.label)?null:g);
    const list=root.children.filter(g=>{
      if(!["network","companion"].includes(g.kind)||g.label==="主应用")return true;
      const target=byPurpose.get(g.label);
      if(!target)return true;
      target.items.push(...g.items);
      target.mixed=true;
      summarize(target,projects);
      return false;
    });
    root.children=list;
    const title=root.group.toLowerCase();
    const main=list.find(g=>g.group.toLowerCase()===title)??list.find(g=>g.label==="主应用");
    list.sort((a,b)=>Number(b===main)-Number(a===main)||b.items.length-a.items.length||a.group.localeCompare(b.group,"en"));
    root.items=list.flatMap(g=>g.items);
    root.assigned=list.reduce((count,g)=>count+g.assigned,0);
    root.related=[...new Set(list.flatMap(g=>g.related))];
    if(list.length===1||!list.some(g=>g.source==="compose")){
      root.source=list[0].source;
      if(list[0].mixed)root.mixed=true;
      delete root.children;
    }else {
      const labels=list.map(g=>g.label);
      for(const g of list){
        if((g.label==="主应用"&&g!==main)||labels.indexOf(g.label)!==labels.lastIndexOf(g.label))g.label=g.group;
      }
    }
    if(title==="clusterpilot")root.summary="管理设备和服务";
    else if(title==="remnawave"){
      const part=list.length===1&&list[0].label;
      root.summary=part==="网络连接"?"接收和转发网络连接":part||"管理用户和网络连接";
    }else if(!root.assigned&&/^ai[-_.]chat[-_.]web$/.test(title)){
      root.group="聊天应用";
      root.summary="发送和接收消息";
    }else if(root.children)root.summary=brief(list.map(g=>g.label));
    else root.summary=deploymentHint(title)??brief([...new Set(list.map(g=>g.summary).filter(Boolean))]);
    result.push(root);
  }
  return result;
}

export const containsGroup=(g,key)=>g.key===key||!!g.children?.some(child=>child.key===key);
export function serviceTitle(node,info,group) {
  const name=info&&info.kind!=="unknown"?info.title:node.name;
  if(!group?.mixed)return name;
  const source=node.observation.source;
  return name+" · "+(source==="compose"?"应用内":source==="docker"?"独立":"系统管理");
}
export function serviceSections(groups,key){
  return groups.flatMap(g=>{
    if(!key||g.key===key)return g.children??[g];
    return g.children?.filter(child=>child.key===key)??[];
  });
}

// A single, unambiguous lead may be shown before the owner opens the
// editor. A different project, a shared service, or history cancels it.
export function projectLead(obs,scan,projects){
  if(obs.source!=="compose"||!obs.current||obs.projects.length||obs.skipped)return null;
  const ids=new Set(scan.items.filter(r=>r.current&&r.source==="compose"&&r.scope===obs.scope).flatMap(r=>r.projects));
  const names=projects.filter(p=>p.name.toLowerCase()===obs.scope.toLowerCase());
  if(ids.size>1||names.length>1)return null;
  const linked=projects.find(p=>ids.has(p.id));
  if(ids.size&&(!linked||names.length&&names[0]!==linked))return null;
  const project=linked??names[0];
  return project?{project,reason:linked?"同一部署中已有服务关联":"部署名与项目名相同"}:null;
}
export function organizedGroups(device,filter="overview") {
  const groups=new Map();
  const projects=new Map(device.projects.map(({project})=>[project.id,project.name]));
  const scopes=filter==="overview"?appNames(device,projects):null;
  for(const node of device.programs){
    const obs=node.observation;
    if(obs?!matchesService(obs,filter):filter!=="overview")continue;
    const [kind,group,order,ids]=classify(obs,obs&&purpose(obs),filter,scopes);
    const key=JSON.stringify([kind,group,ids]);
    if(!groups.has(key))groups.set(key,{key,group,kind,order,source:kind==="compose"?kind:null,items:[]});
    groups.get(key).items.push(node);
  }
  const lists=[...groups.values()].map(g=>summarize(g,projects));
  return (scopes?folders(lists,projects,scopes):lists).sort((a,b)=>a.order-b.order||
    b.items.length-a.items.length||a.group.localeCompare(b.group,"en",{numeric:true}));
}

// Folder cards are a temporary projection. Keep the actual members so
// only their registered edges can support a project line.
export function applicationTier(groups,expanded) {
  const parent=groups.find(g=>g.key===expanded);
  if(expanded&&!parent?.children)return serviceSections(groups,expanded);
  const entries=parent?.children??groups.filter(g=>!["system","other","history"].includes(g.kind));
  const cards=entries.map(g=>({
    id:"group:"+g.key, groupKey:g.key, members:g.items,
    name:parent?g.label:g.group,
    summary:g.summary, parts:g.children?.length
  }));
  return [{items:cards}];
}
