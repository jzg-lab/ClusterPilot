# 认知内核开发交接

给接手第二层认知内核的开发 Agent。**本次交接优先做[前台 Agent 只读接入](#前台-agent-只读接入)**，文末有[可复制的提示词](#新窗口提示词)。要看交互，先看[三维局部旋转](../frontend/figures/cognition-studio-motion-2026-12-20.gif)、[二维抽象网](../frontend/figures/cognition-abstract-2026-12-20.jpg)和[共性对照](../frontend/figures/cognition-patterns-2026-12-21.jpg)。

**这段时间交付了什么。** 上一轮打通双网工作区、分层全景、局部三维、按问题投影和改图复核。本轮让程序从获准的直接关系中找共性、保留原始证据、只重查变化端点，并能在用户展示与交互页对照忽略一条连线的结果。已分开核对字段与成员归属，按任务统计两种显式概念用途。治理 Pi 的解释仍可能重复已知关系，真实前台助手能否少漏查尚未验证。[本轮实测](results.md#局部图模式与使用统计回放)与[长期目标](../architecture/resource-model.md#认知怎样生长和精简)分开阅读。

## 先确认拿到了什么

从[仓库入口](../../README.md)和[工作约定](../../AGENTS.md)开始。先在仓库根目录核对版本与文件，保留其他窗口正在进行的工作。

```sh
git status --short --branch
git log -1 --oneline -- docs/delivery/cognition-handoff.md
git ls-files --error-unmatch node-rs/src/cognition/mod.rs node-rs/examples/cognition_world.rs \
  node-rs/src/cognition/patterns.rs node-rs/src/cognition/interpret.rs \
  node-rs/src/cognition/usage.rs node-rs/src/cognition/pattern_scenarios.rs \
  ui/cognition/build.mjs ui/cognition/patterns.js tests/check_cognition.cjs pi/governance/curate.mjs
```

本轮在 macOS 上用 Rust 1.89.0、Node.js 26.10.0 和 npm 11.19.1 复建。若 rustup 已安装该工具链但没有默认版本，在当前终端执行 `export RUSTUP_TOOLCHAIN=1.89.0`。浏览器回归需要本机已安装 Chrome。首次运行或依赖锁文件变化时，用下列第一条命令安装页面依赖。只核对内核时可跳过它。

```sh
npm ci --prefix ui
cargo test --locked --manifest-path node-rs/Cargo.toml --lib cognition::
cargo run --locked --manifest-path node-rs/Cargo.toml --example cognition -- demo
```

[内核入口](../../node-rs/src/cognition/mod.rs)、[终端演示](../../node-rs/examples/cognition.rs)和[性能样本](../../node-rs/examples/cognition_probe.rs)可分别复查。本轮结果见[局部图模式与使用统计回放](results.md#局部图模式与使用统计回放)。上一轮的独立复建见[全景与分层三维回放](results.md#全景与分层三维回放)。

早期[复验记录](results.md#认知内核本地原型)包含 26 项内核测试。旧命令 `cognition demo` 应能从官网沿两份副本找到同一台东京机和两个概念。21 移交以后，20 和新增的 22 仍归运维团队。q2 留下更正和原始轨迹，重开版本 5 仍能看到移交结果。演示退出时清理临时库。需要逐条问图时用[本地回放的 stdio 示例](acceptance.md#认知内核本地回放)。

## 启动双网工作区

当前接手优先跑[双网回放](acceptance.md#双网工作区回放)，核对[全景与分层三维回放](results.md#全景与分层三维回放)和[本机治理的实测与未完成项](results.md#双网工作区与本机治理)。[本机宿主](../../node-rs/examples/cognition_world.rs)与[用户展示与交互页的开发版](../../ui/cognition/app.js)独立于已发布页面和旧 Pi 扩展。开发 Agent 只在本机运行，不需要设备引导凭据。

在已装好项目依赖的 macOS 上，可双击[预览.command](../../ui/cognition/预览.command)，先打开[全景](../frontend/figures/cognition-atlas-2026-12-20.jpg)。点「立体」看按登记分开的点群，再点「查看周围」，拖动核对两台渲染机的前后位置。详见[从全景进入局部](../frontend/resource-graph.md#从全景进入局部)。终端执行 `ui/cognition/预览.command --no-open` 只打印地址，便于用指定浏览器核对。脚本只启动临时演示。也可按下列命令分别构建和运行。

```sh
node ui/cognition/build.mjs
cargo build --locked --manifest-path node-rs/Cargo.toml --example cognition_world
world="$PWD/node-rs/target/debug/examples/cognition_world"
"$world" demo
node tests/check_cognition.cjs
"$world" serve 0
```

浏览器脚本会自行启动和关闭隔离的临时服务，手动预览可以跳过这一步。直接运行 `serve` 时，打开不带参数的回环地址进入东京机 21。若从预览脚本进入，可在全景查找「东京机 21」再点「查看周围」。切换直连和四跳，核对工作室官网、两份副本、页面服务和内容库。打开「属性」检查缺值，再从抽象网的「服务器」反查五台设备。回到东京机 21，预览移交、确认、查看记录、撤销。打开「分层管理」增加一个位置，确认列表仍只有一个对象。按 Ctrl+C 正常关闭后清理演示库。样例使用预先给定的工作室词表和登记，启动页面不调用模型。

在 `serve` 打印的地址末尾加下列参数，或在页面点「示例」。[操作说明](../frontend/resource-graph.md#按问题生成画面)和[本轮实测](results.md#双网映射与查询投影)区分三维层、二维概念、投影和已存事实。宿主启动时载入整份页面，修改前端后须重新构建并重启演示。

| 临时样本入口 | 核对重点 |
| --- | --- |
| `?view=atlas` 或 `?view=atlas&layout=layers` | 平面全景或按登记分层的立体全景。选中素材库，点「只看直连」核对服务、项目和设备 |
| `?view=studio` | 直接进入素材库的[局部透视模型](../frontend/figures/cognition-studio-2026-12-20.jpg)，旋转、隐藏某一层，再缩小返回全景 |
| `?view=mapping` 或 `?view=concept` | 立体物件与概念的映射，或抽象网上的反向定位 |
| `?view=patterns` | [发现共性](../frontend/resource-graph.md#从抽象网发现共性)。点「客户审片」与「素材库」之间的连线，推演忽略 #1005，再恢复原图 |
| `?example=impact&view=mapping` | 从东京机 21 回查官网，核对两条路径和未查全的范围 |
| `?example=dependencies` | 从财务对账往下找两台机器，试按设备重排 |
| `?example=shared&layout=flow` | 同一订单库由两个业务共用 |
| `?example=route&layout=flow` | 官网到东京机 21 的单向最短路径 |

### 新建可保留的工作区

```sh
world="$PWD/node-rs/target/debug/examples/cognition_world"
parent="$(mktemp -d)"
workspace="$parent/world"
"$world" create "$workspace"
"$world" sample | "$world" ingest "$workspace"
printf '%s\n' '{"read":{"op":"search","term":"东京机","limit":8}}' | "$world" query "$workspace"
"$world" open "$workspace" 0
```

选择长期目录时将 `workspace` 换成自己控制的新目录。不要传入现有节点数据库。终端展示的完整链接带本次进程的临时访问凭据，私下打开，勿发给他人、勿写入验收记录。关闭后在同一目录重跑 `open` 取新链接。页面使用本机工作区的受信编辑身份，限改层级与对象位置，不能上传资料、配置模型或给设备下指令。页面修改立即落库。另一个进程改变图后，点击「同步内核」重新取当前版本。终端 `query` 为只读身份，不能用页面的引用或授权。

### 用本机模型整理

```sh
npm ci --ignore-scripts --prefix pi/governance
npm test --prefix pi/governance
# 由宿主指定本机兼容服务的端口及已装载模型标识
"$world" govern "$workspace" "$LOCAL_PORT" "$LOCAL_MODEL"
```

[Pi 治理进程](../../pi/governance/curate.mjs)通过回环地址 `127.0.0.1` 上的 `/v1/chat/completions` 取流式结构化回复。使用兼容 JSON Schema 的本机服务和本机模型，先核实服务不会转发资料。仓库不携带模型权重，不读取外部 API 密钥。生产资料需要独立授权。两段治理提示直接从[资源模型](../architecture/resource-model.md#内置治理-pi-基础提示词草案)加载。

新登记到达时可用 `"$world" cycle "$workspace" "$LOCAL_PORT" "$LOCAL_MODEL" < inventory.json` 顺序登记和整理。若后半段失败，前半段的有效登记已落库，修复模型服务后重跑 `govern`。一次输入为一个不超过 8 MiB 的 JSON 对象，字段与[样本生成器](../../node-rs/examples/world/fixture.rs)一致。来源序号递增，`observed` 与 `until` 用 Unix 秒。单个资产本次提供的属性清单替换其分类线索，读数明确为空时传 `null`。省略一项资产不表示它已下线。如有独立类别声明，用 `categories` 传递。[省略、替换与撤回](../architecture/resource-model.md#双网怎样按变化整理)含义不同。普通 `sample` 只提供字段线索，不能仅凭五个设备都有月费就把它们归为月租资源。模型不参与普通查询。

## 已确认的设计

- **目的。** 让个人、OPC、小团队和小企业换一个助手也能认清资源、选对对象、按授权办事。用户只提设想时，AI 仍要从底层设备、服务和副本查到执行条件。见[愿景](../product/vision.md)和[已确认的取舍](../product/roadmap.md#认知框架阶段小结)。
- **两张网。** 实体网允许分层、跨层直连和多重放置。抽象网先按一个平面组织概念。跨网用实体归属概念，允许多对多，继承字段定义，实际值各自维护。集合负责组织成员。用户展示与交互页的三维坐标不参与身份或授权。见[双网设计](../architecture/cognition-kernel.md#实体网与抽象网)。
- **抽象网演化。** [认知演化图](../architecture/resource-model.md#认知怎样生长和精简)是长期目标。演示已有两个预设概念，另可从原始关系[发现共性](#接手抽象网)。程序能汇总显式用途，治理 Pi 可受限解释。Wiki 提炼和精简仍待验证，FCA 暂缓。
- **按问题展开。** 首次看获准概览，保留独立对象和关键例外。已知对象直接沿线索走，必要时可深查。普通特征可以只作属性或说明。影响决策的概括要能下查依据，未知与冲突要保留。已发现风险和是否查全分别回答。见[探索尺度](../architecture/resource-model.md#外部-ai-探索资源的三个尺度)。
- **谁维护。** 前台助手有权直接改图，当前指令有关键歧义时才问用户。后台按任务对照改图日志、执行轨迹和独立事实，程序先核对，语义整理留给治理 Pi。日常缺项等新证据，不让用户维护审核队列。见[局部复核](../architecture/resource-model.md#任务结束后如何对照两份日志)。

## 工作从哪里接

[五块实施顺序](../product/roadmap.md#认知引擎实施顺序)中的程序部分已有样本。[选型依据](../architecture/references.md#认知内核的存储取舍)解释为什么从轻量本地实现起步。SQLite 主库配自研双向 CSR，A 默认在内存查，B 经 `checkpoint` 生成只读映射快照后启用。这里的 A、B 是索引方式，文档中承担管理职责的机器 A 是另一个概念。

| 要核对的问题 | 从哪里看 | 容易误解的边界 |
| --- | --- | --- |
| 事实在哪里，改图后怎样重开 | [主库与增量](../../node-rs/src/cognition/storage.rs) · [快照](../../node-rs/src/cognition/snapshot.rs) · [存储测试](../../node-rs/src/cognition/tests.rs) | 主库是恢复依据。快照可以重建。切勿把内存索引、演示库或快照当作完整备份 |
| 一个对象如何跨层、跨网 | [类型与规则](../../node-rs/src/cognition/model.rs) · [层级](../../node-rs/src/cognition/levels.rs) · [局部投影](../../node-rs/src/cognition/projection.rs) · [查询](../../node-rs/src/cognition/query.rs) | `plane` 取本页投影，`explore` 逐步展开，`route` 查已知两端之间的最短路径。具体限制见[调用边界](../architecture/cognition-formalism.md#内核调用边界) |
| 全景、三维局部和查询投影怎样切换 | [分页](../../node-rs/src/cognition/atlas.rs) · [点图](../../ui/cognition/network.js) · [布局](../../ui/cognition/layout.js) · [分层](../../ui/cognition/strata.js) · [局部模型](../../ui/cognition/space.js) · [切换](../../ui/cognition/canvas.js) · [投影](../../ui/cognition/projection.js) | `atlas` 给人按页看全景。助手从受限概览或指定对象起查。画面省略的关系仍需查证，位置变化不等于事实变化。见[回放](results.md#全景与分层三维回放) |
| 新助手能读写什么 | [JSON 入口](../../node-rs/src/cognition/tool.rs) · [授权与提交](../../node-rs/src/cognition/kernel.rs) | 本地接口是 `stamp`、`levels`、`atlas`、`project`、`read`、`map`、`patterns`、`patterns_without`、`preview`、`simulate`、`apply`。宿主绑定身份、时钟和任务。演示身份可写，真实只读试点须另设最小授权 |
| 改错、漏改与重复回执 | [日志与复核](../../node-rs/src/cognition/journal.rs) · [场景测试](../../node-rs/src/cognition/scenarios.rs) | 已有按任务复核和有限规则的纠正。治理 Pi 的[提示词草案](../architecture/resource-model.md#内置治理-pi-基础提示词草案)与这里的开发交接提示词用途不同 |
| 怎样交给目标执行 | [副本预检](../../node-rs/src/cognition/handoff.rs) · [已有读取服务](../architecture/access.md#已登记项目的版本读取) | `select` 和 `recheck_read` 核对受信登记、设备代次与服务授权。代码到本地预检为止，未向设备发送请求 |

## 接手抽象网

用户问「迁移订单库之前还要找谁核对？」先用[工作区演示](#启动双网工作区)打开 `?view=patterns`。核对两组原始依赖，切到服务、推演忽略一条关系、恢复后查使用方。再从独立空工作区重放，验证没有预设概念也能找到这两种结构。所有命令只用于本机合成资料。仓库根目录执行下列命令，先按上文构建工作区和页面。

```sh
cargo test --locked --manifest-path node-rs/Cargo.toml --example cognition_world -- --nocapture
cargo test --locked --manifest-path node-rs/Cargo.toml --lib pattern_scenarios
COGNITION_PATTERNS_ONLY=1 node tests/check_cognition.cjs
world="$PWD/node-rs/target/debug/examples/cognition_world"
parent="$(mktemp -d)"
workspace="$parent/world"
"$world" create "$workspace"
"$world" pattern-sample | "$world" ingest "$workspace"
"$world" patterns "$workspace"
"$world" patterns "$workspace" 53 105 106
printf '%s\n' '{"read":{"op":"search","term":"素材库","limit":4}}' | "$world" query "$workspace" migration
"$world" usage "$workspace" migration migration missing
```

`ingest` 或 `cycle` 在含关系的登记生效后附带 `discovery`。摘要失败时返回 `available=false`，已经提交的登记保留。`patterns` 省略编号由 `reviewer` 取最近改线的端点，检查 `scope_truncated`。指定编号改用 `viewer`，只读给出的中心和它们的直接邻居。两次都应返回两种结构、八条引用。命令各自重开数据库，进程内缓存效果用上面的 Rust 示例检查。`query` 的任务名由宿主指定，省略时统一为 `local`。`usage` 由 `reviewer` 汇总指定的 `viewer` 任务。两次传入同一个任务只计一次，搜索没有使用概念，`missing` 应列为未知。两个正例见[内核测试](../../node-rs/src/cognition/pattern_scenarios.rs)。

**仅在已备妥[本机模型](#用本机模型整理)时**，用 `"$world" interpret "$workspace" "$LOCAL_PORT" "$LOCAL_MODEL" 53 105 106` 复验受限解释。省略中心时沿用近期范围。每次最多调用四次，只记建议。同一份证据立即重跑应复用记录。先核对 `calls`、`reused`、`pending` 和 `usage`，再看建议能否帮助下一次查询。更换模型做对照时要用新工作区，避免重用上一轮的复核记录。`govern` 和 `cycle` 不包含这次显式解释。

**下一项具体操作。** 从[第三组项目](results.md#局部图模式与使用统计回放)开始，让没有旧会话的同一助手分别只看登记、另看一跳结构、再加入解释，回答「迁移这个库还要找谁核对」。核对直接项目、经副本抵达的项目和无关项目，记录检查次数、输入量、漏报和误报。若解释重复已有事实，保留程序结果，暂缓让模型把建议写进 Wiki。见[实施顺序](../product/roadmap.md#抽象网的下一步)。

## 前台 Agent 只读接入

**下一项工作交给负责前台 Agent 的窗口。** 用户希望把一批资源交给任意新助手，换助手也能接着用。先让助手自己选工具回答一个陌生项目的问题。只有接入前台 Harness 才能验证这件事。准备样本和协议检查都可以在本机离线完成。后台治理 Pi、A 上旧管理 Pi 和持有引导凭据的执行服务都无需接入本次查询。

| 谁 | 负责什么 | 从哪里核对 |
| --- | --- | --- |
| 开发 Agent | 在本机准备两份隔离的合成登记，接入用户选定的 Harness，记录结果 | [交付范围](mvp.md#资源管理首个试点)与[验收判据](acceptance.md#陌生项目的助手对照) |
| 受信宿主 | 固定工作区、调用者、任务编号、时钟和预算。只把当前授权的只读工具交给助手 | [受控入口](../../node-rs/src/cognition/tool.rs)、[调用边界](../architecture/cognition-formalism.md#内核调用边界)与[身份授权](../architecture/system.md#外部-agent-从哪里接入) |
| 被测前台助手 | 从新会话独立决定先查什么、如何沿图补查，说明依据、范围与未知项 | 宿主记录实际工具请求、返回引用与最终回答，和 Rust 回放分开核对 |

### 准备两份独立登记

在仓库根目录先构建 `cognition_world`。下面的命令用现有 Node.js 生成与[第三组场景](../../node-rs/src/cognition/pattern_scenarios.rs)相同的关系，给对象加了中文名。练习库用于提取结构，验收库只放新项目。样本登记时限一小时，重做试验时可以重新建库。只让被测助手通过受控工具查验收库，建库命令、编号和判据留给开发 Agent。

```sh
world="$PWD/node-rs/target/debug/examples/cognition_world"
trial="$(mktemp -d)"
"$world" create "$trial/examples"
"$world" pattern-sample | "$world" ingest "$trial/examples"
"$world" patterns "$trial/examples" 53 105 106 > "$trial/shapes.json"

"$world" create "$trial/target"
node <<'JS' | "$world" ingest "$trial/target"
const assets = [
  [21,"project","春季画册"], [22,"project","展厅预览"], [23,"database","归档库"],
  [24,"replica","内审副本"], [25,"project","刊物排版"], [26,"project","门店盘点"],
  [27,"database","库存库"], [28,"service","格式转换"]
].map(([id,kind,name]) => ({id,kind,name}))
const links = [
  [31,21,"requires",23], [32,22,"requires",23], [33,25,"has_copy",24],
  [34,24,"requires",23], [35,26,"requires",27], [36,28,"requires",23]
].map(([id,source,kind,target]) => ({id,type:"link",source,kind,target,until:null}))
const observed = Math.floor(Date.now()/1000)
console.log(JSON.stringify({source:"独立项目登记",sequence:1,observed,until:observed+3600,assets,links}))
JS
printf '%s\n' '"stamp"' | "$world" query "$trial/target" fixture-check
printf '%s\n' '{"read":{"op":"search","term":"归档库","limit":4}}' | "$world" query "$trial/target" fixture-check
```

**适配顺序。** 先运行 `"$world" query "$trial/target" migration-a`。标准输入每行一个 JSON 请求，标准输出每行一份回复。首行可发 `"stamp"`，随后发 `{"read":{"op":"search","term":"归档库","limit":4}}`。引用取当前回复的 `at` 和选中节点的 `id`，不同工作区或主体间不能互用。一次任务保持一个进程，便于沿用游标。新一轮分配新任务号。查询进程由宿主启动，不把终端或数据库路径交给被测助手。

- 适配器先开放定位、按方向展开与续查、依赖和单条关系核对。宿主按任务提供同一组工具，不能提前替助手选定查询路径。每次限制扫描和返回量，保留截断与未知。遇到 `stale` 或 `denied` 停用旧引用，按当前身份重新核对。
- `query` 使用开发用的 `viewer`，在本机样本内可见完整拓扑。受限身份试验需由宿主用独立的 `Policy::reader` 和 `Context` 调用 `Kernel::dispatch`，或者给演示宿主增加独立受限身份。只做本机合成试验，无需把通用写入口、治理工具、整份审计日志或网页凭据交给助手。
- `shapes.json` 仅供宿主选择可披露的结构。跨样本只传 `shape` 中的类型、方向和关系，不能把另一工作区的对象、证据、授权或结论搬进来。可选的治理说明取自练习库的 `interpret`，另存原始回答用于比较。没有可用解释时如实记录。
- 真实助手接入还需明确所用 Harness、模型与允许交付的数据范围。工具回放和前台实际会话分别记录到[结果页](results.md#局部图模式与使用统计回放)。只在有独立授权后继续[副本读取](#建议的下一次验证)。

## 建议的下一次验证

**单独的资源调用试点。** 用户说「只查官网发布副本的版本」。先在[隔离试点](mvp.md#资源管理首个试点)准备同机两份副本，故意让版本号相同，但给不同的目标登记名。可直接复用 `handoff_pins_same_host_replica_and_rechecks_service_permission` 的正反例。

1. 由所有者明确可读项目、副本、设备、调用者、动作和期限。开发 Agent 只在获准范围内做接入和回放，不继承管理机上的 Agent 或持有引导凭据的执行服务的权限。没有真实授权时使用合成登记。
2. 让无旧会话的助手通过中枢工具找到指定副本。宿主拿最新登记预检，目标机的只读服务独立验权。分开核对「应该选谁、实际选谁、最终在哪读取」。另测换代、撤权和同机另一副本被拒绝。
3. 在[验收记录](results.md#全景与分层三维回放)中另记脱敏请求编号、两端回执、实际目标、耗时和返回大小。依据[接手判据](acceptance.md#新助手接手与查询验证)分别标注固定样本、工具适配、真实助手、真实读取和用户展示与交互页的进展。本机治理进程和开发页有独立验证记录，真实来源、生产账号隔离、真实调用及正式页面联动仍待验证。

## 新窗口提示词

这段话交给负责接入的开发 Agent。被测前台助手只看到[验收问题](acceptance.md#陌生项目的助手对照)和本轮获准的工具、资料。

```text
请在 ClusterPilot 接手前台 Agent 的只读接入。先读 AGENTS.md、README.md、docs/delivery/cognition-handoff.md 的「前台 Agent 只读接入」和 docs/delivery/acceptance.md 的「陌生项目的助手对照」。核对 main 和 git status，保留其他窗口的变更。

已完成 Rust 双网内核、三维实体网与二维抽象网联查、查询投影、一跳共性发现、原始关系回查和只读推演。原轨迹已能按任务统计反查成员与继承定义筛选。后台治理 Pi 已能受限解释共性，小模型曾重复已有事实，解释只作建议。现在要验证前台助手能否独立选工具、查到间接使用者、给出证据并保留未知。

请先在本机用交接页的合成样本实现最小只读适配，复用 cognition_world query 的逐行 JSON 或 Kernel::dispatch。宿主固定工作区、身份、任务、时间、权限和预算。让用户选定的前台 Harness 用全新会话回答「准备迁移归档库，哪些项目要一起核对？请给出依据和还没查清的地方。只查，不改。」不要把本提示词、验收答案、测试代码或整张图喂给被测助手。

同一模型和权限下，先比较只给登记、再加程序发现的结构。已具备本机治理模型时再加 Pi 解释。记录选用的工具、漏报、误报、关系依据、耗时和 token。另测权限收窄与截断。适配器回放和真实助手结果分开写回验收记录。缺少 Harness 或模型授权时先完成离线适配，说明剩余输入。不要操作真实设备、改图、部署、借用管理 Pi 或引导凭据。FCA、Wiki 自动提炼和低频归档继续暂缓。
```
