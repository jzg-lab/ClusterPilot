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
describe("x-ui 3x-ui","网络管理面板","通常用来管理网络节点和连接配置。");
describe("remnanode remnawave-node","网络节点","通常由 Remnawave 管理，负责处理网络连接。");
describe("remnawave","网络管理服务","通常用来集中管理网络节点和用户。");
describe("web frontend front ui client","网页前端","用户通过浏览器访问的页面或网页服务。","app");
describe("backend api server","后端接口","接收应用请求并处理业务逻辑。","app");
describe("app application","应用主程序","处理这套应用的主要功能。","app");
describe("worker jobs queue","后台任务","异步处理排队的耗时工作。","app");
describe("migrate migration migrations","数据迁移","通常在部署时更新数据结构，执行后可以退出。","app");
describe("chat","聊天服务","处理对话或消息。","app");
describe("backup","备份任务","通常用来备份应用或数据。","app");
describe("maintenance","维护任务","通常执行应用的定期维护。","app");
describe("cert certbot acme","证书维护","通常用来申请或更新证书。","app");
describe("guard","守护任务","可能用于检查或维护应用状态，具体策略未知。","app");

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
  ["executor","任务执行服务"],["inventory","服务清单采集"],["read-status","状态读取"],
  ["node","设备节点"],["member-node","成员节点"],["peer","连接观察端"],["peers","连接观察"],
  ["links","链路状态"],["link-local","本机链路"],["easytier","设备互联"],["member-mesh","设备组网"],
  ["publication","发布服务"],["admission-publisher","准入信息发布"],["admission-monitor","准入状态监测"],
  ["admission-source","准入信息来源"],["relay","备用中继"],["standby","备用连接"],
  ["device-renew","设备续期"],["overlay-filter","组网访问控制"]
]);

const hint=(title,explanation,kind="system")=>({title,explanation,kind});
const unknown=hint("用途待识别","仅凭这条服务名称还无法确定用途。","unknown");
export function purpose(obs) {
  const unit=obs.source==="systemd";
  const raw=obs.role.toLowerCase().replace(/\.service$/,"");
  const key=unit?raw.split("@")[0]:raw;
  if(unit&&key.startsWith("clusterpilot-")){
    const title=components.get(key.slice("clusterpilot-".length))??(/^clusterpilot-release-transfer\d*$/.test(key)?"发布传输":null);
    if(title)return hint(title,"按 ClusterPilot 的组件名称识别，具体归属以项目登记为准。","component");
  }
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
  return role&&role.kind!=="system"?role:unknown;
}

const scopeHints=new Map([["minishop","小型商店"],["shop","商店"],["chat","聊天应用"],["blog","博客"],
  ["gallery","相册"],["photos","相册"],["edge","访问入口"]]);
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
function classify(obs,info,filter) {
  if(!obs)return ["registered","仅有登记",8];
  if(filter==="history")return ["history","历史清单",0];
  if(obs.source==="compose")return ["compose",obs.scope,0];
  if(obs.projects.length)return ["project","已关联项目",1,[...obs.projects].sort()];
  if(obs.state==="failed")return ["failed","采集时失败",2];
  if(obs.source==="docker")return ["docker","独立容器",3];
  if(info.kind==="component")return ["component","ClusterPilot 相关",4];
  if(info.kind==="system")return ["system","系统基础服务",9];
  if(!obs.running)return ["idle","其他未运行服务",7];
  if(info.kind==="unknown")return ["unknown","用途待识别",6];
  return ["tool","独立服务",5];
}
function summarize(g,projects) {
  const ids=new Set(),titles=new Set();
  let assigned=0;
  g.items.sort((a,b)=>Number(b.observation?.state==="failed")-Number(a.observation?.state==="failed")||
    Number(!!b.observation?.running)-Number(!!a.observation?.running)||a.name.localeCompare(b.name,"en",{numeric:true}));
  for(const node of g.items){
    const obs=node.observation;
    if(!obs)continue;
    if(obs.projects.length)assigned++;
    for(const id of obs.projects)ids.add(id);
    const info=purpose(obs);
    if(info.kind!=="unknown")titles.add(info.title);
  }
  const related=[...ids].map(id=>projects.get(id)).filter(Boolean);
  if(g.kind==="project"&&related.length)g.group=related.join("、");
  g.assigned=assigned;
  g.related=related;
  const description=g.kind==="compose"?deploymentHint(g.group):null;
  const priority=["网络管理服务","网页前端","后端接口","应用主程序","数据库","缓存","后台任务"];
  const order=s=>priority.includes(s)?priority.indexOf(s):priority.length;
  const roles=[...titles].sort((a,b)=>order(a)-order(b));
  g.summary=roles.slice(0,4).join("、")+(roles.length>4?"等":"");
  if(description)g.summary=description+(g.summary&&!g.summary.includes(description.slice(0,2))&&
      !(description==="访问入口"&&g.summary==="网站入口")?" · "+g.summary:"");
  if(g.kind==="system"&&roles.length>4)g.summary="主机日常运行与维护";
  if(g.kind==="failed"&&g.items.some(n=>purpose(n.observation).kind==="unknown")){
    g.summary=g.summary&&titles.size?g.summary+"、用途待识别":g.items[0].name;
  }
  if(!g.summary)g.summary=g.items.slice(0,3).map(n=>n.name).join("、")+(g.items.length>3?"等":"");
  g.background=["system","idle","registered"].includes(g.kind);
  return g;
}
// Shared prefixes only affect the reading order. An actual deployment of
// the base name must exist. Never turn a prefix into a project or a bundle.
function adjacentDeployments(groups) {
  const bases=new Set(groups.filter(g=>g.kind==="compose").map(g=>g.group));
  const counts=new Map();
  for(const g of groups){
    if(g.kind!=="compose")continue;
    const prefix=g.group.split(/[-_.]/,1)[0];
    if(prefix.length<4||!bases.has(prefix)||["test","demo","prod","stage","default","docker"].includes(prefix.toLowerCase()))continue;
    g.prefix=prefix;
    counts.set(prefix,(counts.get(prefix)??0)+1);
  }
  for(const g of groups){
    if(counts.get(g.prefix)>1)g.familySize=counts.get(g.prefix);
    else delete g.prefix;
  }
  return groups.sort((a,b)=>a.order-b.order||(b.familySize??0)-(a.familySize??0)||
    (a.prefix&&b.prefix?a.prefix.localeCompare(b.prefix,"en"):0)||
    Number(b.group===b.prefix)-Number(a.group===a.prefix)||
    b.items.length-a.items.length||a.group.localeCompare(b.group,"en",{numeric:true}));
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
  for(const node of device.programs){
    const obs=node.observation;
    if(obs?!matchesService(obs,filter):filter!=="overview")continue;
    const [kind,group,order,ids]=classify(obs,obs&&purpose(obs),filter);
    const key=JSON.stringify([kind,group,ids]);
    if(!groups.has(key))groups.set(key,{key,group,kind,order,source:kind==="compose"?kind:null,items:[]});
    groups.get(key).items.push(node);
  }
  return adjacentDeployments([...groups.values()].map(g=>summarize(g,projects)));
}
