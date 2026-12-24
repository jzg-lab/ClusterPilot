![用户自选 AI Harness，ClusterPilot 提供资源管理和设备互联](docs/product/figures/clusterpilot.svg)

**ClusterPilot 让个人、一人公司（OPC）、小团队和小企业用自己选择的 AI 管理分散的数字资源。** 用户说想做什么，系统从获准的设备和服务获取事实，持续建模、建立联系、修正认知。

**让 AI 对用户的数字世界了如指掌，对获准资源如臂使指。** 用同一次请求检验它能否认清资源、用对资源。

- **认识自己的数字世界。** 让人直观看懂全局，让刚接入的 AI 也能凭少量关键信息理解资源、项目和它们之间的联系。
- **对获准的资源如臂使指。** 从理解走到行动，选对目标，调用合适的能力，知道影响，拿到能核对的结果。

[阶段成果与接手顺序](docs/product/roadmap.md#双空间阶段小结) · [项目愿景](docs/product/vision.md) · [总架构](docs/architecture/system.md) · [当前试点](docs/delivery/mvp.md) · [前端任务书](docs/frontend/resource-graph.md) · [试用节点包](#下载节点试用版) · [文档导航](#项目文档)

> **本机资源任务 MVP 已可试用。** 新助手可以核对项目关系、只读获准副本的 Git 版本，按请求编号交付。独立写入身份改图后，后台核对两份日志和当前登记。此试点的用户展示与交互页、助手和三维图共用本机工作区，与下方正式站分开。设备互联仍有独立的[公开试用包](https://github.com/jzg-lab/ClusterPilot/releases/tag/node-v0.1.0-preview.12)。

### 先看真实项目

**[登录查看现实空间](https://cluster.aglearn.ai/)** · [数字空间](https://cluster.aglearn.ai/?view=cognition) · [淡橘色全景球](https://cluster.aglearn.ai/?view=cognition&mode=atlas&layout=sphere) · [本次发布证据](docs/delivery/results.md#真实项目认知网络上线)。在地球上选香港 B，再点「查看服务关系」。两边都能看到这台机器、程序和关联项目。当前有 4 台服务器和 1 台电脑，Mac 没有登记地理位置，保留在资源目录中。A 上的 Rust 认知内核把项目登记和获准的服务清单放在同一份工作区。设备上的服务可以关联到已有项目或新项目。运行状态取自最近一次成功采集。容量按需读取，历史和权限从[设备管理](https://cluster.aglearn.ai/?view=devices)查看。

在安装依赖的 Mac 上双击[查看本项目.command](ui/cognition/查看本项目.command)，点「在图中查看」或「读取本机版本」。它直接核对 ClusterPilot 主工作树的 Git 引用。未提交改动和线上版本需另查。[接手步骤](docs/delivery/cognition-handoff.md#查看真实工作树) · [首次项目图](docs/experiments/self-project/first/graph.jpg) · [核对线上部署、本机提交及失败记录时读这里](docs/experiments/self-project/README.md)。

**查看服务器上有哪些程序。** [北京 A](https://cluster.aglearn.ai/?device=A) · [香港 B](https://cluster.aglearn.ai/?device=B) · [东京 C](https://cluster.aglearn.ai/?device=C) · [土耳其 D](https://cluster.aglearn.ai/?device=D)。在用户展示与交互页看「项目与应用」，按项目展开，再按用途查看服务。点「更多」查看全部或历史。项目归属以登记和确认记录为准。[归纳规则和实测](docs/experiments/self-project/README.md#项目文件夹和地球切换)可复查。点「自检范围」核对时间和来源。沿用 web21 为前三台开放的「立即自检」和北京时间每日 04:00 自检，授权至 2026 年 12 月 30 日 20:15。D 仅保留 12 月 23 日 19:39 的一次性清单。[自检设置和项目关联](docs/frontend/current-page.md#已授权设备自检) · [正式验收](docs/delivery/results.md#四台服务器的服务清单) · [复查和回退](docs/operations/runbook.md#原网限期服务自检) · [隔离实测](docs/experiments/self-project/README.md#单设备定时发现)

**开发版的服务清单。** 设备自检保留获准的程序记录，默认图展示项目、应用分组和设备。需要查单个程序时再展开。[看新版界面](docs/frontend/current-page.md#本地新版与线上版本的区别) · [查清单与认知网络的边界](docs/architecture/resource-model.md#从描述到独立对象) · [复现实验](docs/experiments/self-project/README.md#服务清单与认知网络分离) · [核对离线副本](docs/operations/runbook.md#服务清单离线副本)。正式站仍为 web24。

### 用两份隔离副本试资源任务

在安装项目依赖的 Mac 上，打开[资源任务.command](ui/cognition/资源任务.command)，或在仓库根目录运行 `bash scripts/resource_pilot.sh`。第一次启动会从当前仓库已提交的版本创建两份独立副本。选「只读 副本 B」再点「核对依赖并读版本」。点「在图中查看」可以从三维图选另一份副本。点选本身不会读取版本。

已准备本机模型时，打开[资源任务与本机助手.command](ui/cognition/资源任务与本机助手.command)。点「问本机助手」，选「还可读取当前发布版本」，再点「交给本机助手」。[看一次真实答复与回执](docs/experiments/pilot/figures/delivery.png) · [接入与授权](docs/delivery/cognition-handoff.md#本机资源任务) · [复查实验和失败记录](docs/experiments/pilot/README.md)。模型文件需在本机另备。这里的发布角色来自隔离登记，实际读取的是本机 Git 引用。

**查看改动前后的表现。** 从上面任一启动器或[双网预览](ui/cognition/预览.command)打开本机开发版，点[右上角「测试实验室」](docs/frontend/figures/cognition-lab-entry.png)。管理员可以[查题、看历次结果、对比同题批次](docs/experiments/benchmark/README.md#管理员怎么查看)。只看档案也可直接打开[测试实验室.command](docs/experiments/benchmark/测试实验室.command)。普通工作区链接和助手授权不含此权限。

**查看双网工作区** · [平面全景](docs/frontend/figures/cognition-atlas-2026-12-20.jpg) → [完整球体](docs/frontend/figures/cognition-atlas-sphere-2026-12-22.jpg) → [半球剖面](docs/frontend/figures/cognition-atlas-cutaway-2026-12-22.jpg) → [分层展开](docs/frontend/figures/cognition-atlas-spatial-2026-12-22.jpg) → [按设备对齐](docs/frontend/figures/cognition-studio-devices-2026-12-22.jpg) → [二维抽象网](docs/frontend/figures/cognition-abstract-2026-12-20.jpg) → [发现共性](docs/frontend/figures/cognition-patterns-2026-12-21.jpg) · [操作说明](docs/frontend/resource-graph.md#从全景进入局部)

## 我们想做成什么样

你经营着一家一人公司。几年下来，家里有 Mac 和 NAS，云上有几十台服务器，手里有上百个项目。今天你换了一个从未接触过这些设备的 AI，出门前只说了一句。

> 帮我做个官网预览。我想带走这台 Mac，先别发布。

你和刚接入的 AI 都应该能从 ClusterPilot 得到[三个问题的答案](docs/product/vision.md#三个核心问题)。

| 问题 | 这一次，系统应该告诉你什么 |
| --- | --- |
| **我有什么？** | 官网在 Mac 和东京各有一份。今天改的首页还只在 Mac 上 |
| **我能做什么？** | 这个 AI 可以请东京生成预览。先交接首页改动，发布仍需你批准 |
| **这样做会发生什么？** | 东京收齐输入并独立接单后，合盖不会中断这次预览。但 Mac 还在为另一台设备中继，先验证备用路径 |

等其他依赖也核对完，你就能放心合盖。稍后换一台获准的设备，仍能按原任务编号取回预览。

在[用户展示与交互页](docs/frontend/user-experience.md)，你可以从地球上找到东京，点开服务器看它关联的项目。你和 AI 各自在授权范围内查看同一批资源事实。

[![从地球选择东京节点](docs/frontend/figures/concept-world-devices-2026-12-14.png)](docs/frontend/figures/concept-world-devices-2026-12-14.png) | [![展开东京服务器，查看关联项目](docs/frontend/figures/concept-node-expanded-2026-12-14.png)](docs/frontend/figures/concept-node-expanded-2026-12-14.png)
:---:|:---:
从地球找到设备 | 从设备找到项目

*以上为 [3D 交互原型](docs/frontend/implementation.md#三个关键画面)，使用模拟数据。*

## 完整使用有三层，ClusterPilot 提供下两层

| 层级 | 谁提供 | 以「查一下东京的官网版本，先别发布」为例 |
| --- | --- | --- |
| ③ AI Harness · 智能体运行框架 | **用户自选** | 理解意图，规划步骤，调用获准工具，向用户解释结果。会话、记忆和多 Agent 协作由用户的框架负责 |
| ② 资源管理层 | **ClusterPilot** | 沿关系找到东京的项目副本，说明能查什么。目标服务独立验权，返回版本、采样时间和请求编号 |
| ① 设备互联层 | **ClusterPilot** | 按设备身份建立连接，优先直连，必要时中继。普通设备退出时，无关工作应继续 |

**人可以直接用[用户展示与交互页](docs/frontend/resource-graph.md)** 探索、修正和使用资源，也可以把任务交给自己的 AI。更换 Harness 后资源关系仍然保留，[新接入的 Agent 默认没有资源权限](docs/architecture/system.md#外部-agent-从哪里接入)。

前台助手可以[在授权内直接修改认知](docs/architecture/system.md#前台助手如何直接修改认知)。任务结束后，后台对照[认知网络操作日志与前台 Agent 执行轨迹](docs/architecture/resource-model.md#任务结束后如何对照两份日志)，核实本次重要变化。程序先处理能确定的部分。本机试点可按需请治理 Pi 建议补查来源，或为新概念留下一条待核问题。

第三层不预设助手。旧版管理 Pi 的[职责迁移](docs/architecture/system.md#pi-的职责迁移)尚未实施。资源中枢和网络管理机[可由同一台机器承担](docs/architecture/system.md#a-是一台机器可以承担两份职责)。已有有效路径和离线授权的节点间调用可以独立进行。

## 新助手怎样认识你的数字世界

**以下是已确认的设计方向。** 新助手首次接入时，程序主动给它看获准范围内的最上层。假如你有二十台海外服务器，第一眼可以看到「海外服务器默认由运维团队负责」。单独移交的东京机和没有归组的工作室 Mac 也要看得见。这就是基本印象。需要看某一台时，再从[同一张网展开](docs/architecture/resource-model.md#外部-ai-探索资源的三个尺度)。

> **联想负责发现线索，关系负责组织认知，确定性核验负责保障关键决策。**

你已经点开东京机，问「我现在关闭这台服务器，会不会影响任何业务？」助手能直接从这台机器反查依赖。只有线索模糊时才需要考虑搜索。要说「不影响」，还得[核对检查范围和当前证据](docs/architecture/resource-model.md#从已知对象核对停机影响)。问影响不会触发关机。

> **认知的形成可以自下而上，认知的应用可以自上而下。**

你说「[东京机 21 以后由我维护](docs/architecture/cognition-kernel.md#东京机-21-单独移交)」。助手找到这台机器，沿周围的联系看现有分工，只改这项职责。如果有两台同名设备，就直接请你选一台。改完后，你看到「海外服务器默认由运维团队维护，东京机 21 由我维护」。具体谁有权操作设备仍按授权核对。

## 从 3W1H 设计资源管理层

> what：是什么；why：为什么存在 原理是啥，where：在脑中网中哪个节点 周围有啥联结：how：如何使用应用。
>
> 贯穿四者的还有一个问题——**我凭什么知道**

这里的 **Where** 指事物在脑中那张网里的位置。比如你问「这份预览和我刚改的首页有什么关系」，知道预览放在东京还不够。顺着预览找到生成它的那次构建，再找到当时用的首页，才能核对你的改动有没有进去。

每个关键判断都应该能说明依据。构建记录能说明当时用了哪个版本，要确认你刚改的那一行有没有进去，还要核对当时的实际输入。

普通特征可以写成属性或一句说明。需要独立管理或沿关系查找时，再决定要不要建对象、连线。你看到的是整理好的资源和联系，可以随时查看依据或主动纠正。后台自行核实日常问题，只有关键决定仍需要你判断时才会[提问](docs/architecture/resource-model.md#对外求助)。

## 组织信息的三条原则

1. **从源头取舍。** 不影响判断和操作的信息可以不采集。随时能查的细节留在来源处。
2. **让理解成本比资源规模增长得慢。** 同类构建机从 10 台增到 100 台，概览仍可只列一组。如果只有一台能构建指定版本，就单独标出它。
3. **由当前问题决定重点。** 选机器时看能力与可用容量。准备关机时看在途任务、依赖和唯一副本。

**同一张资源网，按问题组织。** 问「对账用哪些机器」，从业务往下查。问「东京停机会影响谁」，从设备往上找。[本机开发版](docs/delivery/cognition-handoff.md#启动双网工作区)可在三维图、路径图和清单之间切换，把[查询路径与关联概念](docs/frontend/figures/cognition-projection-2026-12-20.jpg)放在一起核对。正式接入人和 AI 时沿用[按问题投影](docs/architecture/resource-model.md#同一张网按问题投影)的身份与权限边界。

## 七条工程原则

| 原则 | 怎样落实 |
| --- | --- |
| 分布式 | 移走一台普通设备，无关的调用和任务应能继续 |
| 轻量 | 控制安装步骤、常驻开销和日常维护成本 |
| 开放 | 允许用户更换 AI、工具和部署环境 |
| 精简 | 合并重复信息，保留会改变判断的差异 |
| 自主可控 | 由用户决定资源放在哪里、向谁开放、何时撤权 |
| 场景驱动 | 先拿真实问题验证，再决定数据结构和技术选型 |
| 克制 | 专注资源理解与调用，把助手行为交给外部框架 |

## 建设顺序

从一个内部项目开始，沿关系找到指定副本，读取获准版本，核对同一次请求。让用户和 AI 对照同一批证据，检验修正关系后判断是否更准确。互联层独立维护。详见[开发路线](docs/product/roadmap.md#现在的开发顺序)和[当前进度](#当前进度)。

**自研后端、设备端和命令行工具的默认构建使用 Rust。** 浏览器与 3D 继续使用 Web 技术，Pi 宿主扩展使用 TypeScript，EasyTier 独立运行。公开试用包和原部署保留各自版本。复建旧包与对照测试仍用到 Go 和 Python。检查当前源码时先看[各入口及其状态](docs/architecture/go-rust.md#运行入口和状态归属)。

## 下载节点试用版

**Node 0.1.0 Preview 12** 适合在两台测试设备上独立建网。安装包内有命令行工具 `cpilot`、Rust 网络程序、EasyTier 2.6.4、中文手册和签名清单。无需编译、模型账号或已有管理服务器。网页与 Pi 单独部署。

| 你的设备 | 预编译安装包 | 运行方式 |
| --- | --- | --- |
| 原生 Linux · x86_64 | [下载 linux-amd64](https://github.com/jzg-lab/ClusterPilot/releases/download/node-v0.1.0-preview.12/ClusterPilot-Node-linux-amd64-12.tar.gz) | 普通用户可试用，可生成 systemd 服务 |
| macOS · Apple Silicon | [下载 darwin-arm64](https://github.com/jzg-lab/ClusterPilot/releases/download/node-v0.1.0-preview.12/ClusterPilot-Node-darwin-arm64-12.tar.gz) | 可生成 LaunchAgent，尚未做 Apple 公证 |

[整包 SHA-256](deploy/node/releases/12/SHA256SUMS) · [发行公钥指纹](deploy/node/releases/12/RELEASE-PIN.txt) · [随包中文手册](deploy/node/GUIDE.txt) · [公开包单机复验](docs/operations/node-install.md#只用公开的第-12-版) · [发布后测试与已知限制](docs/delivery/results.md#发布后从公开入口复验)

### 第一次让两台设备互认

1. **各装一次。** 在两端按[下载和安装](docs/operations/node-install.md#下载和安装)核对来源、校验归档并运行安装命令。`doctor` 应显示版本 12 和 `bundle_verified: true`。
2. **首台建网。** 选一个不冲突的私有网段，以及第二台能访问的 TCP 联系地址。执行 `create` 和 `start`，保存网络身份和所有者资料。
3. **第二台申请。** 用 `join` 生成申请。首台核对指纹后批准，第二台接收签名记录。完整命令见[两台机器互认](docs/operations/node-install.md#让两台机器互认)。
4. **分别验收。** 两台都执行 `verify`，确认 `connected`、同一版成员记录和一致的路径。入网后，文件、终端和项目读取仍需各自的授权。

> [!IMPORTANT]
> 试用版只用于新建隔离网络。首台默认兼任管理机、联系点和资格发布者。只有一台时，它离线会影响新成员加入和冷启动。Mac 默认无 TUN，当前只承载管理同步，不提供通用私网 IP 或全系统代理。网络发布有效期最长 7 天，公开第 12 版建议第 5 天由管理机执行 `renew`。[升级、回退和退出](docs/operations/node-install.md#升级与退出时保护什么)需单独核对设备身份和服务权限。

<details>
<summary><strong>查看试用版的网络管理方式</strong></summary>

![设备优先直连，无法直连时可通过中继](docs/network/figures/clusterpilot.svg)

- **自己选管理机。** 服务器或终端都可以担任。任一管理机受理一次批准，管理组自动核对。三台需要两台确认，两台需要两台确认。离线成员恢复联系后补齐签名记录。
- **看清当前连接。** `discovery` 检查联系点和路由，`verify` 核对双方身份与路径。目标可以临时允许一台指定设备读取固定样本，两端用同一个请求编号核对结果。
- **逐台维护。** 支持签名升级、回退、修复、换址和同名换机。移除设备前先交接它的职责。卸载程序保留私有状态，撤权还要在其余设备上复查。

[网络层说明](docs/network/network-layer.md)区分管理机、资格发布者、联系点与中继。[连接排查表](docs/operations/node-install.md#连不上时按哪一层查)解释为什么本机已启动，另一端仍可能连不上。

</details>

## 当前进度

| 范围 | 已验证 | 仍需验证 |
| --- | --- | --- |
| 基础互调 | [两地节点独立只读调用](docs/delivery/archive-releases.md#2026-12-13-只读服务与跨地域互调) | 更多业务动作需单独授权 |
| 分布式网络 | [Mac 与 Linux 公网直连、重启、升级与回退](docs/delivery/results.md#2026-12-17-rust-两台实体设备的限时直连)。隔离网已验证[多管理机换届、并发续期和离线追赶](docs/delivery/results.md#自动续期与多管理机隔离回归) | 独立故障域换角色、完整续期周期和[正式网冷启动](docs/delivery/results.md#额外一次冷启动窗口) |
| 退出与隔离 | [换机期间持续读取](docs/delivery/results.md#换机期间的连续读取)、[Linux 崩溃恢复和两平台旧会话](docs/delivery/results.md#崩溃恢复和已建连接)、[退役决定与回执](docs/delivery/results.md#2026-12-17-退役回执与无工具链安装)和[固定样本交接](docs/delivery/results.md#第三阶段逐台退出和任务交接)均有隔离证据 | 公网退役决定自动送达，签名需补验。后续回执修正待跨机复测。正式设备撤权、旧地址消失和任意应用长连接仍需分别验证 |
| 项目、资源和 Agent | 独立部署已支持[按容量选机](docs/delivery/mvp.md#本轮已扩展的只读范围)和[查询已登记项目的版本](docs/architecture/access.md#已登记项目的版本读取) | 资源概览、通用构建和多用户隔离仍在规划 |
| 认知引擎 | [双网内核](docs/delivery/results.md#认知内核本地原型)与[三维投影](docs/delivery/results.md#全景与分层三维回放)已接入[本机资源任务](docs/delivery/results.md#本机资源任务与新助手接手)。已验证角色切换、点名读取、改图、补漏、复核后换助手。另有[共性与使用统计](docs/delivery/results.md#局部图模式与使用统计回放) | 陌生项目、不同外部 Harness、实际构建依据、跨机验权和正式页面联调 |

### 接下来做什么

先让新助手回答「我刚改的页面上线了吗」。按[首个真实项目记录](docs/delivery/results.md#首个真实项目-clusterpilot)排查 A 到 Mac 的版本读取，区分本机工作树、发布输入和当前服务。其余专项可独立推进。

- **让 AI 自己组织认知。** 从[本机阶段节点](docs/product/roadmap.md#本机资源任务阶段小结)继续。外接助手凭独立授权可[写入和读回知识](docs/delivery/cognition-handoff.md#自主组织工具)。按[新实验的复核方法](docs/experiments/README.md#自主组织和条件读取)检查空会话接手与条件误读。[实验结果](docs/delivery/results.md#自主组织和条件读取)区分了工具可用、模型会用和该不该动手。语义搜索和查询预算列入[后续对照](docs/product/roadmap.md#自主组织与检索实验)。
- **判断改动是否更好。** 从[认知测试实验室](docs/experiments/benchmark/README.md)取固定题目和基线。先核对不应执行时的实读与改图，再看该做的任务能否交付。换一份未经调试的登记和另一种前台 Harness，独立保存新对照。
- **抽象网。** 按[本机复验](docs/delivery/cognition-handoff.md#接手抽象网)打开 `?view=patterns`，从[订单库和素材库](docs/frontend/resource-graph.md#从抽象网发现共性)看程序怎样找到共性。对照[认知演化图](docs/architecture/resource-model.md#认知怎样生长和精简)，按[实际帮助](docs/product/roadmap.md#抽象网的下一步)决定哪些说明值得保留。
- **资源调用。** 依照[下一项验证](docs/delivery/cognition-handoff.md#建议的下一次验证)，区分副本今天的 HEAD、历史构建输入和实际运行版本。按[验收标准](docs/delivery/acceptance.md#资源管理试点验收)核对。
- **互联层。** 冷启动、撤权和跨机验证继续按[网络专项](docs/network/maintenance.md)跟踪。正式网未切换，现有试验不能代替[切换与回退验收](docs/delivery/acceptance.md#多管理机正式切换)。

## 项目文档

开发 Agent 先读[工作约定](AGENTS.md)和[阶段小结](docs/product/roadmap.md#认知框架阶段小结)。了解框架看架构，决定本轮范围看 MVP，判断是否已实现看验收证据。原部署和发行记录保留当时的角色与版本。

| 要做的事 | 推荐阅读顺序 |
| --- | --- |
| 从其他窗口接手认知内核 | [内核交接](docs/delivery/cognition-handoff.md) → [本机资源任务](docs/delivery/cognition-handoff.md#本机资源任务) → [实验总览](docs/experiments/README.md) → [验收方法](docs/delivery/acceptance.md#资源管理试点验收) → [新窗口提示词](docs/delivery/cognition-handoff.md#新窗口提示词) |
| 管理员查看习题、逐次结果、实验条件和两版差异 | [测试实验室与 408 道题](docs/experiments/benchmark/README.md) · [本机管理员启动器](docs/experiments/benchmark/测试实验室.command) · [验收判据](docs/delivery/acceptance.md#认知实验的回归判据) · [实测结果](docs/delivery/results.md#认知测试实验室) |
| 对比 DeepSeek 的四个版本，核对后台标注、记忆过滤和 CL-Bench 数据库单项 | [可交互的逐题对照](docs/experiments/benchmark/transfer/comparison.html) · [实验设计和复核](docs/experiments/benchmark/transfer/README.md) · [实测结论](docs/delivery/results.md#跨模型与公开基准) |
| 选择事实日志的记法、追溯核验依据或复算公开数据库试验 | [六组逐题对照](docs/experiments/benchmark/grounding/comparison.html) · [日志实验与复算](docs/experiments/benchmark/grounding/README.md) · [执行结果和取舍](docs/delivery/results.md#事实日志与局部核验) |
| 改动认知网络前，核对同一模型接入 CL-Bench 官方框架的效果 | [逐题对照](docs/experiments/benchmark/official/comparison.html) · [执行与复算](docs/experiments/benchmark/official/README.md) · [阶段决策](docs/delivery/cognition-handoff.md#改动认知网络前的对照) · [五组结果](docs/delivery/results.md#官方框架下的数据库迁移) |
| 核对数据库探索单项与公开榜首的差距，复查换模型、重做和同名误判 | [逐题对比](docs/experiments/benchmark/ascent/comparison.html) · [实验方法与复跑](docs/experiments/benchmark/ascent/README.md) · [分数与压力测试](docs/delivery/results.md#数据库探索单项与公开榜首复核) |
| 检查新助手怎样复用查法，核对换版、换人和失效条件 | [本机接入与复测](docs/experiments/benchmark/verified_use/README.md) · [用法的生成边界](docs/architecture/resource-model.md#新助手怎样复用查法) · [版本对照](docs/delivery/results.md#核验用法接入本机认知网络) |
| 判断环境变化后应由前台主动查证还是由程序提前核验 | [三组逐题对照](docs/experiments/benchmark/refresh/comparison.html) · [隔离实验与缺边复现](docs/experiments/benchmark/refresh/README.md) · [执行效果和建议](docs/delivery/results.md#环境变化后的三组交接) |
| 判断换助手后哪些记忆帮助了执行，哪些导致错读，复查 Anthropic 和 OpenAI 的公开方法 | [跨会话记忆研究与 24 道配对题](docs/experiments/benchmark/continuity.md) · [实际动作和依据](docs/delivery/results.md#跨会话记忆实验) |
| 复查为什么看到了正确的资料仍会读错、漏读或忽视例外 | [24 题条件判断逐轮对照](docs/experiments/growth/comparison.md) · [独立实验的运行方法](docs/experiments/README.md#自主组织和条件读取) |
| 复查早期版本实读、换助手与纠错 | [本机实验记录、批次与复跑](docs/experiments/pilot/README.md) · [离线指标](docs/experiments/pilot/metrics.json) · [页面实测](docs/frontend/resource-graph.md#本机资源任务入口) |
| 理解产品与目标 | [项目愿景与工程原则](docs/product/vision.md) → [一人公司与团队](docs/product/company-operations.md) → [开发路线](docs/product/roadmap.md) |
| 接入自己的 AI | [身份与授权](docs/architecture/system.md#外部-agent-从哪里接入) → [首次接入和按层展开](docs/architecture/resource-model.md#外部-ai-探索资源的三个尺度) → [影响判断对照](docs/delivery/acceptance.md#从上下文到影响判断) |
| 接手资源层 | [总架构](docs/architecture/system.md) → [资源建模与治理](docs/architecture/resource-model.md) → [调用与授权实现](docs/architecture/access.md) |
| 设计第二层内核或评估论文选题 | [认知内核设计与创新研究](docs/architecture/cognition-kernel.md) → [七个工程问题](docs/architecture/cognition-kernel.md#七个工程问题) · [第一组实验](docs/architecture/cognition-kernel.md#第一组对照实验) |
| 推导关系、实现检索或比较存储 | [认知内核的数学模型与计算机表示](docs/architecture/cognition-formalism.md) → [信息与资源组织的对照试验](docs/delivery/acceptance.md#信息与资源组织的对照试验) |
| 接手前台改图与后台复核 | [写入权限](docs/architecture/system.md#前台助手如何直接修改认知) → [两份日志与局部复核](docs/architecture/resource-model.md#任务结束后如何对照两份日志) → [隔离验收](docs/delivery/acceptance.md#前台改图与后台复核) |
| 设计资源投影与治理 | [按问题组织资源](docs/architecture/resource-model.md#同一张网按问题投影) → [治理 Pi 提示词草案](docs/architecture/resource-model.md#内置治理-pi-基础提示词草案) → [按问题生成画面](docs/frontend/resource-graph.md#按问题生成画面) |
| 开发和验收 | [MVP 方案](docs/delivery/mvp.md) → [验收标准](docs/delivery/acceptance.md) → [当前验证结果](docs/delivery/results.md) |
| 新窗口改前端 | [资源关系与三维交互任务书](docs/frontend/resource-graph.md) → [资源动态分镜](docs/frontend/resource-activity.md) → [实施与回归](docs/frontend/implementation.md) |
| 维护互联层 | [互联层总览](docs/network/network-layer.md) → [设备身份与部署](docs/network/deployment.md) → [维护与切换](docs/network/maintenance.md) |
| 核对技术选择 | [Rust 运行入口](docs/architecture/go-rust.md) · [迁移回归清单](docs/delivery/rust-refactor.md) · [上游设计参考](docs/architecture/references.md) |

<details>
<summary><strong>开发、运维与本地复验</strong></summary>

维护原部署时从[本次网络修改](docs/delivery/results.md#本次网络修改的交接范围)和[Git 交接范围](docs/delivery/results.md#git-交接范围)开始。正式网仍沿用原管理入口。Rust 全面迁移任务与各平台验证记录见[Rust 改造任务书](docs/delivery/rust-refactor.md)和[当前结果](docs/delivery/results.md#rust-迁移当前进展)。公开节点试用包与现有部署的区别见[哪些已经在用](docs/network/network-layer.md#哪些已经在用)。

| 要做的事 | 从这里开始 |
| --- | --- |
| 安排开发顺序 | [开发路线](docs/product/roadmap.md) · [网络层待办](docs/network/maintenance.md#第二和第三阶段还要做什么) |
| 接入、换路、退网 | [网络层](docs/network/network-layer.md) · [节点互调试点](docs/network/peer-trial.md) · [主备设置与退网预演](docs/network/contact-order.md) · [移除与隔离](docs/network/member-lifecycle.md) |
| 安装、升级、排障 | [节点维护与构建](docs/operations/node-install.md) · [English quick start](docs/operations/quickstart-en.md) · [原部署运行说明](docs/operations/runbook.md) |
| 确认交付和验收 | [MVP 方案](docs/delivery/mvp.md) · [验收标准](docs/delivery/acceptance.md) · [当前验证结果](docs/delivery/results.md) |
| 复核新助手的隔离实验 | [分轮证据与复验](docs/experiments/README.md#分轮证据与复验) · [副本选择与后台复核](docs/experiments/cognition/README.md)及[记录](docs/experiments/cognition/results.md) · [只读查图](docs/experiments/front-agent/README.md)及[记录](docs/experiments/front-agent/results.md) · [续查、线索和交付](docs/experiments/resource-use/README.md)及[设计](docs/experiments/resource-use/protocol.md)与[记录](docs/experiments/resource-use/results.md) |
| 比较助手如何翻页、跨来源核实和自行选工具 | [多来源查证](docs/experiments/exploration/README.md) · [实验设计](docs/experiments/exploration/protocol.md) · [逐次记录](docs/experiments/exploration/results.md) |
| 判断查名、两点依赖、长链和大量项目的适用查法，复核小模型与远程模型的错误 | [前台工具压力实验](docs/experiments/limits/README.md) · [对照条件](docs/experiments/limits/protocol.md) · [分组记录](docs/experiments/limits/results.md) · [可筛选报告](docs/experiments/limits/report.html) |
| 复查历史试验 | [发布与异地验证](docs/delivery/archive-releases.md) · [本地与隔离验证](docs/delivery/archive-trials.md) · [原两轮 MVP](docs/delivery/archive-original.md) |

### 按前端任务选文档

- 设计前先读[像游戏一样探索，高效地管理](docs/frontend/user-experience.md#像游戏一样探索高效地管理)，对照[五种视角](docs/frontend/user-experience.md#同一个世界的五种视角)决定[新功能放在哪里](docs/frontend/user-experience.md#新功能放在哪个视角)。评审时同时看[画面体验和信息效率](docs/frontend/implementation.md#同时检查画面体验和信息效率)。
- 改动视角、设备或详情时，先查[哪些资源一起变](docs/frontend/spatial-interaction.md#资源如何联动)，再按[切换与资源联动复查](docs/frontend/implementation.md#切换与资源联动复查)验证改选和返回。截图与实测见[微缩工作室与步骤联动](docs/delivery/results.md#微缩工作室与步骤联动复查)。
- 画场景时看[微缩工作室的构图](docs/frontend/visual-design.md#微缩工作室的构图)和[场景与灯光](docs/frontend/visual-design.md#场景与灯光)，做可展开的模型时看[设备库与交付规范](docs/frontend/device-library.md)。
- 做节点导航和项目排序时看[空间交互](docs/frontend/spatial-interaction.md#导航层级)。接入目录和请求时看[数据模型](docs/frontend/data-model.md)与[组件分工](docs/frontend/frontend-architecture.md)。
- 体验离线空间示例、改名、设备摆放和可见范围模拟时看[空间交互样例](docs/frontend/implementation.md#空间交互样例)。安排后续工作、复现异常和记录性能时看[实施计划](docs/frontend/implementation.md)。

**前端入口。** 从[用户展示与交互页的使用说明](docs/frontend/current-page.md#快速上手)核对现实空间和数字空间，按[现行接口](docs/frontend/frontend-architecture.md#域名首页和设备管理)区分项目登记、管理目录和目标回执。发布与回退按[运行说明](docs/operations/runbook.md#真实项目认知网络发布)执行。原先地理、资源、组织、项目和 Agent 的[五种视角](docs/frontend/implementation.md#五种视角的本地原型)仍可在[模拟预览](https://cluster.aglearn.ai/?view=preview)查看。下一步的关系修正交互见[前端任务书](docs/frontend/resource-graph.md)。

### 本地复验

在仓库根目录按[网络回归准备](docs/network/peer-trial.md#单独验证后端和网络)配置工具链、依赖及 `EASYTIER_BIN`。检查文档导航和本地链接时执行第一行即可。修改[数学与计算机表示](docs/architecture/cognition-formalism.md#折叠和影响判断的最小反例)后，再运行 `rustdoc --edition 2021 --test docs/architecture/cognition-formalism.md` 复核示例。

从源码构建所有默认 Rust 产品二进制时运行 `bash scripts/build_rust.sh`。该命令分别构建节点和网页 crate 的发布版可执行程序，不启用隔离试验特性。独立节点包仍从[节点构建入口](deploy/node/build.sh)生成。管理控制器、用户展示与交互页及 HTTPS 网关的 Linux 候选目录由 [`build_project.sh`](deploy/peer/build_project.sh) 生成。它只创建本地暂存包，不部署设备。需要锁定 Rust 工具链、Node.js、已安装的 UI 构建依赖、`rsync` 和 Linux musl 交叉链接器。

需要检查交付物时，先读[候选服务包的复验和回退](docs/operations/runbook.md#隔离验证-rust-候选服务包)。[整包构建核对](scripts/check_rust_packages.sh)只写入全新的暂存目录。[三问回放](docs/frontend/data-model.md#后端交给页面的三项产物)用 `bash scripts/check_answers.sh` 核对真实回环响应与五组固定样本。

```sh
python3 -B scripts/check_docs.py
cargo fmt --manifest-path node-rs/Cargo.toml --check
cargo clippy --locked --manifest-path node-rs/Cargo.toml --all-features --all-targets -- -D warnings
cargo test --locked --manifest-path node-rs/Cargo.toml --all-features
bash scripts/build_rust.sh
bash scripts/check_local.sh --network
```

迁移期间，网络脚本用 Rust 控制端和网络端执行隔离回归。Go 测试仍用于核对旧实现的行为基线，不能据此判断 Go 程序仍是默认运行入口。当前组件切换和未迁移范围见 [Rust 迁移任务书](docs/delivery/rust-refactor.md)及[实测结果](docs/delivery/results.md#rust-迁移当前进展)。

[含页面的完整回归](docs/network/peer-trial.md#一次跑完本地回归) · [独立节点包黑盒测试](docs/operations/node-install.md#怎样复验) · [构建下一版](docs/operations/node-install.md#维护者怎样构建下一版)

包内使用未修改的 [EasyTier 2.6.4](https://github.com/EasyTier/EasyTier/releases/tag/v2.6.4)。[对应源码](https://github.com/EasyTier/EasyTier/archive/refs/tags/v2.6.4.tar.gz)及 [EasyTier 许可](deploy/node/EasyTier.LICENSE)也在包内 `NOTICE.txt` 中注明。

</details>
