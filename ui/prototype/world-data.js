// One owner-scoped, offline fixture. Membership in a view never changes grants.
// The server numbers are model slots at the two example facilities.
export const nodes = {
  hongkong: {
    name:"香港 B", role:"中继节点", city:"香港", location:"中国香港", kind:"数据中心", model:"datacenter",
    copies:{website:"中继 q2 · 转发完成", folio:"中继 · 未使用", store:"角色待登记"},
    resources:{cpu:12, threads:8, ram:[3,16], disk:[76,256], available:{ram:12,disk:166}}, observed:"14:30"
  },
  tokyo: {
    name:"东京 C", role:"构建节点", city:"东京", location:"东京 · 日本", kind:"数据中心", model:"datacenter",
    copies:{website:"构建 q2 · 预览就绪", folio:"渲染 q5 · 执行中", store:"检查 q6 · 缺少素材"},
    resources:{cpu:46, threads:16, ram:[19,32], disk:[326,1024], available:{ram:11,disk:668}}, observed:"14:30"
  },
  workspace: {
    name:"小银盒", role:"本地代码机", location:"我的空间", kind:"个人主机", model:"workspace",
    copies:{website:"保存代码 · 本地副本", folio:"设计源文件", store:"素材待补齐"},
    resources:{cpu:24, threads:10, ram:[9,16], disk:[285,512], available:{ram:6,disk:212}}, observed:"14:29"
  },
  laptop: {
    name:"随行 MacBook", role:"移动工作站", location:"我的空间", kind:"个人主机", model:"laptop",
    copies:{website:"本地预览 · 只读副本", folio:"设计草稿 · 本地副本"},
    resources:null, observed:null
  }
};

export const customers = {a:"甲客户", b:"乙客户"};
export const agents = {
  build:{name:"构建助手", role:"构建与测试", color:0xf29151},
  render:{name:"设计助手", role:"排版与渲染", color:0x5fa296},
  check:{name:"巡检助手", role:"素材核对", color:0x8e8ab5}
};
export const projects = {
  website:{
    name:"官网", customer:"a", server:"01", agent:"build", task:"t1", status:"预览就绪",
    work:"等待确认", summary:"预览 a1 已生成。发布前需要你核对版本。", action:"查看预览",
    steps:[
      {id:"q1", name:"检查版本", device:"workspace", at:"14:18", state:"已核对", detail:"小银盒上的代码版本为 8c24df1。"},
      {id:"q2", name:"构建预览", device:"tokyo", at:"14:21", state:"已完成", detail:"小银盒发起，经香港 B 中继，东京 C 使用 6b037ad 构建出预览 a1。"},
      {id:"q3", name:"测试预览", device:"tokyo", at:"14:24", state:"已通过", detail:"测试的是预览 a1。测试通过不会授予发布权限。"}
    ],
    request:"q2", artifact:"a1", version:"6b037ad", devices:{workspace:"保存代码",hongkong:"中继",tokyo:"构建"}
  },
  folio:{
    name:"画册", customer:"a", server:"02", agent:"render", task:"t2", status:"渲染中",
    work:"执行中", summary:"正在生成内页。封面是设计稿，成品尚未返回。", action:"查看设计稿",
    steps:[
      {id:"q4", name:"检查源文件", device:"workspace", at:"14:25", state:"已完成", detail:"已检查小银盒上的 24 页画册源文件。"},
      {id:"q5", name:"渲染内页", device:"tokyo", at:"14:28", state:"执行中", detail:"东京 C 正在处理 24 页内页。尚未收到成品，进度未知。"}
    ],
    request:"q5", devices:{workspace:"设计源文件",laptop:"设计草稿",tokyo:"渲染内页"}
  },
  store:{
    name:"商店", customer:"b", server:"03", agent:"check", task:"t3", status:"缺少素材",
    work:"需处理", summary:"缺少两张商品图。补齐前无法生成商店预览。", action:"查看缺失项",
    steps:[
      {id:"q6", name:"检查素材", device:"tokyo", at:"14:16", state:"未通过", detail:"东京 C 核对素材清单时缺少两张商品图。需要补齐后重新检查。"}
    ],
    request:"q6", devices:{workspace:"素材目录",tokyo:"核对清单"}
  }
};
for (const p of Object.values(projects)) p.title = customers[p.customer] + " · " + p.name;
export const titles = {geo:"地理", resources:"资源", org:"组织", projects:"项目", agents:"Agent"};
export const projectIDs = Object.keys(projects);
export const deviceIDs = Object.keys(nodes);
export const projectOf = agent => projectIDs.find(id => projects[id].agent === agent);
export const byCustomer = customer => projectIDs.filter(id => projects[id].customer === customer);

export function choose(context, lens, id) {
  let {device, project} = context;
  switch (lens) {
    case "agents": if (id) project = projectOf(id); break;
    case "org": if (id && id !== projects[project].customer) project = byCustomer(id)[0]; break;
    case "projects": if (id) project = id; break;
    case "resources":
      device = id || device;
      if (!Object.hasOwn(nodes[device].copies, project)) project = Object.keys(nodes[device].copies)[0];
      break;
  }
  const p = projects[project];
  // A local copy can be relevant even when this machine did not execute
  // the selected task. Preserve its identity on return to the node.
  if (!Object.hasOwn(nodes[device].copies, project)) device = p.steps.at(-1).device;
  const request = context.project === project && p.steps.some(s => s.id === context.request) ? context.request : p.request;
  return {lens, project, device, request};
}

export function resourceRows(id) {
  const {resources:r} = nodes[id];
  if (!r) return [];
  const amount = ([used,total]) => used + " / " + total + " GiB";
  return [
    ["CPU", r.cpu + "%", r.cpu, r.threads + " 线程"],
    ["内存", amount(r.ram), r.ram[0] / r.ram[1] * 100, "已用", r.available.ram],
    ["根盘", amount(r.disk), r.disk[0] / r.disk[1] * 100, "已用", r.available.disk]
  ];
}
