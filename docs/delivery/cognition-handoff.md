# 认知内核开发交接

给没有旧聊天的开发 Agent。第二层认知内核、双网工作区和用户展示与交互页的开发版已一起纳入仓库。要看效果，先看[平面全景](../frontend/figures/cognition-atlas-2026-12-20.jpg)、[分层全景](../frontend/figures/cognition-atlas-spatial-2026-12-20.jpg)和[三维局部旋转](../frontend/figures/cognition-studio-motion-2026-12-20.gif)。要继续开发，按下文复验后看[建议的下一次验证](#建议的下一次验证)。文末有[可直接发给新窗口的提示词](#新窗口提示词)。

## 先确认拿到了什么

从[仓库入口](../../README.md)和[工作约定](../../AGENTS.md)开始。主分支上包含本页的版本可以独立复建。先在仓库根目录核对版本与文件，保留其他窗口正在进行的工作。

```sh
git status --short --branch
git log -1 --oneline -- docs/delivery/cognition-handoff.md
git ls-files --error-unmatch node-rs/src/cognition/mod.rs node-rs/examples/cognition_world.rs \
  ui/cognition/build.mjs tests/check_cognition.cjs pi/governance/curate.mjs
```

本轮在 macOS 上用 Rust 1.89.0、Node.js 26.10.0 和 npm 11.19.1 复建。若 rustup 已安装该工具链但没有默认版本，在当前终端执行 `export RUSTUP_TOOLCHAIN=1.89.0`。浏览器回归需要本机已安装 Chrome。首次运行或依赖锁文件变化时，用下列第一条命令安装页面依赖。只核对内核时可跳过它。

```sh
npm ci --prefix ui
cargo test --locked --manifest-path node-rs/Cargo.toml --lib cognition::
cargo run --locked --manifest-path node-rs/Cargo.toml --example cognition -- demo
```

[内核入口](../../node-rs/src/cognition/mod.rs)、[终端演示](../../node-rs/examples/cognition.rs)和[性能样本](../../node-rs/examples/cognition_probe.rs)可分别复查。最新测试数和独立复建结果见[全景与分层三维回放](results.md#全景与分层三维回放)。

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

新登记到达时可用 `"$world" cycle "$workspace" "$LOCAL_PORT" "$LOCAL_MODEL" < inventory.json` 顺序登记和整理。若后半段失败，前半段的有效登记已落库，修复模型服务后重跑 `govern`。一次输入为一个不超过 8 MiB 的 JSON 对象，字段与[样本生成器](../../node-rs/examples/world/fixture.rs)一致。来源序号递增，`observed` 与 `until` 用 Unix 秒。单个资产本次提供的属性清单替换其分类线索，读数明确为空时传 `null`。省略一项资产不表示它已下线。模型不参与普通查询。

## 已确认的设计

- **目的。** 让个人、OPC、小团队和小企业换一个助手也能认清资源、选对对象、按授权办事。用户只提设想时，AI 仍要从底层设备、服务和副本查到执行条件。见[愿景](../product/vision.md)和[已确认的取舍](../product/roadmap.md#认知框架阶段小结)。
- **两张网。** 实体网允许分层、跨层直连和多重放置。抽象网先按一个平面组织概念。跨网用实体归属概念，允许多对多，继承字段定义，实际值各自维护。集合负责组织成员。用户展示与交互页的三维坐标不参与身份或授权。见[双网设计](../architecture/cognition-kernel.md#实体网与抽象网)。
- **按问题展开。** 首次看获准概览，保留独立对象和关键例外。已知对象直接沿线索走，必要时可深查。普通特征可以只作属性或说明。影响决策的概括要能下查依据，未知与冲突要保留。已发现风险和是否查全分别回答。见[探索尺度](../architecture/resource-model.md#外部-ai-探索资源的三个尺度)。
- **谁维护。** 前台助手有权直接改图，当前指令有关键歧义时才问用户。后台按任务对照改图日志、执行轨迹和独立事实，程序先核对，语义整理留给治理 Pi。日常缺项等新证据，不让用户维护审核队列。见[局部复核](../architecture/resource-model.md#任务结束后如何对照两份日志)。

## 工作从哪里接

[五块实施顺序](../product/roadmap.md#认知引擎实施顺序)中的程序部分已有样本。[选型依据](../architecture/references.md#认知内核的存储取舍)解释为什么从轻量本地实现起步。SQLite 主库配自研双向 CSR，A 默认在内存查，B 经 `checkpoint` 生成只读映射快照后启用。这里的 A、B 是索引方式，文档中承担管理职责的机器 A 是另一个概念。

| 要核对的问题 | 从哪里看 | 容易误解的边界 |
| --- | --- | --- |
| 事实在哪里，改图后怎样重开 | [主库与增量](../../node-rs/src/cognition/storage.rs) · [快照](../../node-rs/src/cognition/snapshot.rs) · [存储测试](../../node-rs/src/cognition/tests.rs) | 主库是恢复依据。快照可以重建。切勿把内存索引、演示库或快照当作完整备份 |
| 一个对象如何跨层、跨网 | [类型与规则](../../node-rs/src/cognition/model.rs) · [层级](../../node-rs/src/cognition/levels.rs) · [局部投影](../../node-rs/src/cognition/projection.rs) · [查询](../../node-rs/src/cognition/query.rs) | `plane` 取本页投影，`explore` 逐步展开，`route` 查已知两端之间的最短路径。具体限制见[调用边界](../architecture/cognition-formalism.md#内核调用边界) |
| 全景、三维局部和查询投影怎样切换 | [分页](../../node-rs/src/cognition/atlas.rs) · [点图](../../ui/cognition/network.js) · [布局](../../ui/cognition/layout.js) · [分层](../../ui/cognition/strata.js) · [局部模型](../../ui/cognition/space.js) · [切换](../../ui/cognition/canvas.js) · [投影](../../ui/cognition/projection.js) | `atlas` 给人按页看全景。助手从受限概览或指定对象起查。画面省略的关系仍需查证，位置变化不等于事实变化。见[回放](results.md#全景与分层三维回放) |
| 新助手能读写什么 | [JSON 入口](../../node-rs/src/cognition/tool.rs) · [授权与提交](../../node-rs/src/cognition/kernel.rs) | 本地接口是 `stamp`、`levels`、`atlas`、`project`、`read`、`map`、`preview`、`simulate`、`apply`。宿主绑定身份、时钟和任务。演示身份可写，真实只读试点须另设最小授权 |
| 改错、漏改与重复回执 | [日志与复核](../../node-rs/src/cognition/journal.rs) · [场景测试](../../node-rs/src/cognition/scenarios.rs) | 已有按任务复核和有限规则的纠正。治理 Pi 的[提示词草案](../architecture/resource-model.md#内置治理-pi-基础提示词草案)与这里的开发交接提示词用途不同 |
| 怎样交给目标执行 | [副本预检](../../node-rs/src/cognition/handoff.rs) · [已有读取服务](../architecture/access.md#已登记项目的版本读取) | `select` 和 `recheck_read` 核对受信登记、设备代次与服务授权。代码到本地预检为止，未向设备发送请求 |

## 建议的下一次验证

用户说「只查官网发布副本的版本」。先在[隔离试点](mvp.md#资源管理首个试点)准备同机两份副本，故意让版本号相同，但给不同的目标登记名。可直接复用 `handoff_pins_same_host_replica_and_rechecks_service_permission` 的正反例。

1. 由所有者明确可读项目、副本、设备、调用者、动作和期限。开发 Agent 只在获准范围内做接入和回放，不继承管理机上的 Agent 或持有引导凭据的执行服务的权限。没有真实授权时使用合成登记。
2. 让无旧会话的助手通过中枢工具找到指定副本。宿主拿最新登记预检，目标机的只读服务独立验权。分开核对「应该选谁、实际选谁、最终在哪读取」。另测换代、撤权和同机另一副本被拒绝。
3. 在[验收记录](results.md#全景与分层三维回放)中另记脱敏请求编号、两端回执、实际目标、耗时和返回大小。依据[接手判据](acceptance.md#新助手接手与查询验证)分别标注固定样本、工具适配、真实助手、真实读取和用户展示与交互页的进展。本机治理进程和开发页有独立验证记录，真实来源、生产账号隔离、真实调用及正式页面联动仍待验证。

## 新窗口提示词

```text
请接手 ClusterPilot 的第二层认知内核与双网工作区。先读 AGENTS.md、README.md 和 docs/delivery/cognition-handoff.md，按交接页核对版本和 git status，保留其他窗口的改动。

按交接页复验内核测试、cognition_world demo 和双网工作区。对照 docs/delivery/results.md 的「全景与分层三维回放」，从素材库走一遍平面全景、分层全景、直连和三维局部，再查东京机 21 对官网的影响及概念映射。区分登记事实、画面投影、固定词表和本机模型的结果。不要把带临时凭据的链接写入记录。

沿用双网和局部复核设计，按本窗口的新任务继续。若未指定任务，先简要汇报已验证能力和真实接入缺口。

下一步建议验证「只查官网发布副本的版本」。让新助手在同机同版本的两份副本中选对一份，分别核对本地预检、目标端独立验权和实际读取回执。未取得真实环境授权时用隔离样本，不接生产、不部署。
```
