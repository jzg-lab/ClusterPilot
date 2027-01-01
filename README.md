# ClusterPilot

**让你和 AI 看懂每台设备在做什么，按授权用好它们。**

你的代码在笔记本上，网站跑在云服务器上，数据库又在另一台机器上。换个 AI 助手，还要从头解释一遍吗？

ClusterPilot 是面向个人、一人公司、小团队和小企业的数字资源管理工具。它把设备、应用和项目之间的关系保存在你自己的工作区里。你可以直接点开查看，也可以让获准的 AI 顺着这些关系找到目标。**换助手时，项目关系可以沿用，新助手的权限单独授予。**

[本机试用](#用两份隔离副本试资源任务) · [当前进度](#当前进度) · [下载节点试用版](#下载节点试用版) · [项目愿景](docs/product/vision.md) · [开发文档](#项目文档)

| 现实空间 · 选一台设备 | 数字空间 · 看它支撑哪些项目 |
| :---: | :---: |
| [![从地球选择香港 B，右侧按应用查看服务](docs/experiments/self-project/discovery/folders-desktop.jpg)](docs/experiments/self-project/discovery/folders-desktop.jpg) | [![同一台设备的应用分组和已确认项目关系](docs/experiments/self-project/discovery/catalog-overview.png)](docs/experiments/self-project/discovery/catalog-overview.png) |

*两张图来自不同版本的隔离演示，均使用合成数据。点开可看大图。*

## 先看真实项目

我们把 ClusterPilot 自己作为第一个项目，登记了它用到的服务器、电脑和应用。选中香港的服务器，点「查看服务关系」，就能从机器看到应用，再看到已关联的项目。想查某个程序时，点开应用，按用途往下找。

这台机器在[一次正式验收](docs/experiments/self-project/README.md#服务清单与认知网络分离)中有 **105 条程序记录**，服务关系图默认只画 **3 个应用分组**。系统服务和历史记录仍可查。放在同一组是为了方便浏览，只有已登记或确认的项目关系才会画到图上。

[用户展示与交互页使用说明](docs/frontend/current-page.md#快速上手) · [展开应用看用途](docs/experiments/self-project/discovery/catalog-features.png) · [手机布局](docs/experiments/self-project/discovery/catalog-phone.png)

## 查看续费日期和项目成本

在[用户展示与交互页](https://cluster.aglearn.ai/)选一台设备或项目，打开「资源档案 → 登记资料」。可手动填，也可用一句话请管理员起草，核对后保存。在「我的资源 → 到期与费用」看最近到期项和月均费用。只根据登记记录计算，未连接云厂商。见[使用说明](docs/frontend/current-page.md#快速上手)。

## 从网页添加设备或接入 AI

**正式站 web29。** 可直接[问管理员](docs/frontend/current-page.md#快速上手)，按需在「服务权限」选设备和有效期。平时部署仍建议用自己的外部 Harness。要给它授权，在用户展示与交互页打开「我的资源」。手机上先点「资源目录」。

- **[添加设备](docs/operations/node-install.md#从网页接入-linux-服务器)** 给服务器起名，复制安装命令，在新服务器上运行并粘贴一次性配对码。核对指纹后，网页显示连接结果。需要已配置的独立管理网络，目前支持 Linux x86_64。正式站未启用网页配对。
- **[接入 AI](docs/delivery/cognition-handoff.md#给外部助手配置现场操作和项目权限)** 给自己的 Codex、Claude Code 或其他 MCP 客户端限时授权。默认只看指定设备的概况。可以单独允许一次现场读取，另配项目权限后可查项目关系、整理知识、核实指定副本。正式站未开通独立项目权限。随时可撤销。
- **[备份与恢复](docs/operations/recovery.md)** 正式站未启用。选一台已准备好的备用机，设置备份频率，提前收藏备用网址。主站连续失联、全部观察端都确认失败且复查仍失败，备用机会自动打开只读副本。页面显示当前机器和备份时间。

新加入的服务器默认只建立连接。设备自检、外部助手的权限和项目工作区分别配置。[配对实测](docs/delivery/results.md#网页配对和外接助手) · [备用站和客户端实测](docs/delivery/results.md#备用中枢与外部助手)

## 本机工作区成品

**要让自己的 AI 读真实项目？** 先[打开本机工作树](docs/delivery/cognition-handoff.md#查看真实工作树)，再给助手[配置本机 MCP 和限时授权](docs/delivery/cognition-handoff.md#给真实项目接入-mcp)。可以先问「请核对当前分支、提交号和请求编号」。这个入口只读本机 Git 版本，线上部署版本需要另外核实。

拿到 `ClusterPilot-Workspace-darwin-arm64.tar.gz` 后，在 Apple Silicon Mac 上解压并双击 `ClusterPilot.command` 查看隔离样本。要核对自己的 Git 项目，双击 `打开本机项目.command`，选择有独立 `.git` 目录的文件夹，点「读取本机版本」。[使用和构建](docs/delivery/cognition-handoff.md#本机工作区成品) · [独立运行验收](docs/delivery/results.md#接入独立引擎)。当前为本地构建，未公证，和下方公开下载的组网节点包分开发放。

## 用两份隔离副本试资源任务

> 查一下 ClusterPilot 是否依赖 SQLite。只读副本 B 的版本，先别发布。

这个例子在 Mac 上运行，不用连接真实服务器，也不需要模型账号。准备好 Git、Python 3.9+、Node.js、npm 和 Rust 1.89.0 工具链，在克隆的仓库根目录运行以下命令。

```sh
npm ci --prefix ui
bash scripts/resource_pilot.sh
```

1. 在打开的页面选择「只读 副本 B」，点击「核对依赖并读版本」。
2. 查看「结果与依据」，核对依赖路径、实际读取的副本、Git 提交号和请求编号。
3. 回到终端按 Control+C 停止。下次只需再运行第二条命令，工作区和副本会保留。

**为什么要看请求编号？** 第一次启动时，脚本从同一次提交创建 A、B 两份本机副本。即使选错了，返回的版本号也一样。通过请求编号核对两端记录，才能确认读的是 B。这里真实读取了 Git，示例中的发布角色来自隔离登记，不能据此判断线上运行的版本。

**让 AI 试一次。** 按[本机模型说明](docs/delivery/cognition-handoff.md#在-mac-上试用)启动带助手的版本。点「问本机助手」，选择「还可只读 副本 B 的版本」，再发出上面的请求。对照「执行轨迹」看它选了谁、实际读了什么，以及有没有把结果交给你。

[接入自己的助手（MCP）](docs/delivery/cognition-handoff.md#接自选前台助手) · [查看本机真实工作树](docs/delivery/cognition-handoff.md#查看真实工作树) · [复核示例结果](docs/delivery/results.md#本机资源任务与新助手接手)

## 当前进度

| 你想做什么 | 现在可以验证什么 | 使用范围 |
| --- | --- | --- |
| 看清服务器上的应用 | 查看最近一次自检、项目归属和历史，按需读取获准设备的容量 | [项目自用站点](https://cluster.aglearn.ai/)需所有者登录。[四台服务器实测](docs/delivery/results.md#四台服务器的服务清单) |
| 换一个 AI 接手 | 新会话查关系、读取获准副本、核对回执。有独立写权限时可修正关系，后台按日志复核 | [本机隔离试点](docs/delivery/results.md#本机资源任务与新助手接手)。助手仍会误判部分执行条件，正式站未开放外接助手通用写入 |
| 连接自己的两台机器 | 建网、确认设备身份、检查连接，试用受限的跨机读取 | [独立节点包](#下载节点试用版)，仅用于新建测试网络。网页和 AI 助手需另行部署 |

### 接下来做什么

下一步用一个日常问题检验整套系统。**「我刚改的页面，上线了吗？」** 新助手需要分清本机的改动、构建时用了什么和服务器实际在运行什么。缺少任一环节的依据，就要告诉你还差什么。[当前实测与缺口](docs/delivery/results.md#首个真实项目-clusterpilot) · [开发路线](docs/product/roadmap.md#从-clusterpilot-本身开始)

## ClusterPilot 和 OntoBraid

[OntoBraid](https://github.com/jzg-lab/OntoBraid) 是独立的认知引擎，负责组织知识、查找关系和核对依据。ClusterPilot 把它用在具体设备和项目上，负责连接设备、发现服务、核验权限、调用资源和交付结果。ClusterPilot 通过 [Cargo 清单](node-rs/Cargo.toml)锁定 OntoBraid 源码，构建时自动获取。成品在本地运行，无需另起引擎服务。[仓库分工与复验](docs/experiments/README.md)。

<details>
<summary><strong>查看 AI、资源管理与设备互联的分工</strong></summary>

![用户自选 AI Harness，ClusterPilot 提供资源管理和设备互联](docs/product/figures/clusterpilot.svg)

- **你选择的 AI** 理解请求、规划步骤，解释结果。也可以跳过 AI，直接使用用户展示与交互页。
- **资源管理层** 从项目、应用或设备出发，按问题展开相关信息。普通程序留在设备清单里。在本机试点中，助手可在授权内修改关系，后台根据操作日志、执行轨迹和当前事实复核。
- **设备互联层** 让设备按身份互认，优先直连，必要时中继。入网与使用服务分别授权，目标设备在执行时再核对权限。

[三层架构](docs/architecture/system.md#三层协作与两个入口) · [新助手如何探索](docs/architecture/resource-model.md#外部-ai-探索资源的三个尺度) · [双网工作区](docs/frontend/resource-graph.md#从全景进入局部) · [引擎版本及研究记录](docs/experiments/README.md)

</details>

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

## 项目文档

开发 Agent 先读[工作约定](AGENTS.md)、[当前进展](docs/product/roadmap.md#双空间阶段小结)和[内核交接](docs/delivery/cognition-handoff.md)。了解框架看架构，决定本轮范围看 MVP，判断是否已实现看验收证据。原部署和发行记录保留当时的角色与版本。

<details>
<summary><strong>按任务查找产品、架构和验收文档</strong></summary>

| 要做的事 | 推荐阅读顺序 |
| --- | --- |
| 接手认知内核 | [内核交接](docs/delivery/cognition-handoff.md) → [本机资源任务](docs/delivery/cognition-handoff.md#本机资源任务) → [验收方法](docs/delivery/acceptance.md#资源管理试点验收) → [新窗口提示词](docs/delivery/cognition-handoff.md#新窗口提示词) |
| 核对产品与独立引擎 | [版本和验收入口](docs/experiments/README.md) · [实际项目](docs/experiments/self-project/README.md) · [条件读取验收](docs/experiments/growth/comparison.md) · [引擎、实验和模型对照](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/README.md) |
| 理解产品与目标 | [项目愿景与工程原则](docs/product/vision.md) → [一人公司与团队](docs/product/company-operations.md) → [开发路线](docs/product/roadmap.md) |
| 接入自己的 AI | [身份与授权](docs/architecture/system.md#外部-agent-从哪里接入) → [首次接入和按层展开](docs/architecture/resource-model.md#外部-ai-探索资源的三个尺度) → [影响判断对照](docs/delivery/acceptance.md#从上下文到影响判断) |
| 配置备用站或外部助手 | [程序、配置和故障处理](docs/operations/recovery.md) → [签发与撤销](docs/delivery/cognition-handoff.md#给外部助手配置现场操作和项目权限) → [复验](docs/delivery/acceptance.md#备用中枢与外部助手) |
| 接手资源层 | [总架构](docs/architecture/system.md) → [资源建模与治理](docs/architecture/resource-model.md) → [调用与授权实现](docs/architecture/access.md) |
| 设计第二层内核或评估论文选题 | [OntoBraid 研究资料](https://github.com/jzg-lab/OntoBraid/blob/main/research/README.md) · [认知内核设计与创新研究](https://github.com/jzg-lab/OntoBraid/blob/main/research/cognition-kernel.md) → [七个工程问题](https://github.com/jzg-lab/OntoBraid/blob/main/research/cognition-kernel.md#七个工程问题) · [第一组实验](https://github.com/jzg-lab/OntoBraid/blob/main/research/cognition-kernel.md#第一组对照实验) |
| 推导关系、实现检索或比较存储 | [认知内核的数学模型与计算机表示](https://github.com/jzg-lab/OntoBraid/blob/main/research/cognition-formalism.md) → [信息与资源组织的对照试验](docs/delivery/acceptance.md#信息与资源组织的对照试验) |
| 接手前台改图与后台复核 | [写入权限](docs/architecture/system.md#前台助手如何直接修改认知) → [两份日志与局部复核](docs/architecture/resource-model.md#任务结束后如何对照两份日志) → [隔离验收](docs/delivery/acceptance.md#前台改图与后台复核) |
| 设计资源投影与治理 | [按问题组织资源](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#同一张网按问题投影) → [治理 Pi 提示词草案](docs/architecture/resource-model.md#内置治理-pi-基础提示词草案) → [按问题生成画面](docs/frontend/resource-graph.md#按问题生成画面) |
| 开发和验收 | [MVP 方案](docs/delivery/mvp.md) → [验收标准](docs/delivery/acceptance.md) → [当前验证结果](docs/delivery/results.md) |
| 改动前端 | [资源关系与三维交互任务书](docs/frontend/resource-graph.md) → [资源动态分镜](docs/frontend/resource-activity.md) → [实施与回归](docs/frontend/implementation.md) |
| 维护互联层 | [互联层总览](docs/network/network-layer.md) → [设备身份与部署](docs/network/deployment.md) → [维护与切换](docs/network/maintenance.md) |
| 核对技术选择 | [Rust 运行入口](docs/architecture/go-rust.md) · [迁移回归清单](docs/delivery/rust-refactor.md) · [上游设计参考](docs/architecture/references.md) |

</details>

<details>
<summary><strong>开发、运维与本地复验</strong></summary>

维护原部署时从[本次网络修改](docs/delivery/results.md#本次网络修改的交接范围)和[Git 交接范围](docs/delivery/results.md#git-交接范围)开始。正式网仍沿用原管理入口。Rust 全面迁移任务与各平台验证记录见[Rust 改造任务书](docs/delivery/rust-refactor.md)和[当前结果](docs/delivery/results.md#rust-迁移当前进展)。公开节点试用包与现有部署的区别见[哪些已经在用](docs/network/network-layer.md#哪些已经在用)。

| 要做的事 | 从这里开始 |
| --- | --- |
| 安排开发顺序 | [开发路线](docs/product/roadmap.md) · [网络层待办](docs/network/maintenance.md#第二和第三阶段还要做什么) |
| 接入、换路、退网 | [网络层](docs/network/network-layer.md) · [节点互调试点](docs/network/peer-trial.md) · [主备设置与退网预演](docs/network/contact-order.md) · [移除与隔离](docs/network/member-lifecycle.md) |
| 安装、升级、排障 | [节点维护与构建](docs/operations/node-install.md) · [English quick start](docs/operations/quickstart-en.md) · [原部署运行说明](docs/operations/runbook.md) |
| 确认交付和验收 | [MVP 方案](docs/delivery/mvp.md) · [验收标准](docs/delivery/acceptance.md) · [当前验证结果](docs/delivery/results.md) |
| 复查历史试验 | [发布与异地验证](docs/delivery/archive-releases.md) · [本地与隔离验证](docs/delivery/archive-trials.md) · [原两轮 MVP](docs/delivery/archive-original.md) |

### 按前端任务选文档

- 设计前先读[像游戏一样探索，高效地管理](docs/frontend/user-experience.md#像游戏一样探索高效地管理)，对照[五种视角](docs/frontend/user-experience.md#同一个世界的五种视角)决定[新功能放在哪里](docs/frontend/user-experience.md#新功能放在哪个视角)。评审时同时看[画面体验和信息效率](docs/frontend/implementation.md#同时检查画面体验和信息效率)。
- 改动视角、设备或详情时，先查[哪些资源一起变](docs/frontend/spatial-interaction.md#资源如何联动)，再按[切换与资源联动复查](docs/frontend/implementation.md#切换与资源联动复查)验证改选和返回。截图与实测见[微缩工作室与步骤联动](docs/delivery/results.md#微缩工作室与步骤联动复查)。
- 画场景时看[微缩工作室的构图](docs/frontend/visual-design.md#微缩工作室的构图)和[场景与灯光](docs/frontend/visual-design.md#场景与灯光)，做可展开的模型时看[设备库与交付规范](docs/frontend/device-library.md)。
- 做节点导航和项目排序时看[空间交互](docs/frontend/spatial-interaction.md#导航层级)。接入目录和请求时看[数据模型](docs/frontend/data-model.md)与[组件分工](docs/frontend/frontend-architecture.md)。
- 体验离线空间示例、改名、设备摆放和可见范围模拟时看[空间交互样例](docs/frontend/implementation.md#空间交互样例)。安排后续工作、复现异常和记录性能时看[实施计划](docs/frontend/implementation.md)。

**自用站点入口（需授权登录）。** [现实空间](https://cluster.aglearn.ai/) · [数字空间](https://cluster.aglearn.ai/?view=cognition) · [设备管理](https://cluster.aglearn.ai/?view=devices)。 从[用户展示与交互页的使用说明](docs/frontend/current-page.md#快速上手)核对现实空间和数字空间，按[现行接口](docs/frontend/frontend-architecture.md#域名首页和设备管理)区分项目登记、管理目录和目标回执。发布与回退按[运行说明](docs/operations/runbook.md#真实项目认知网络发布)执行。原先地理、资源、组织、项目和 Agent 的[五种视角](docs/frontend/implementation.md#五种视角的本地原型)仍可在[模拟预览](https://cluster.aglearn.ai/?view=preview)查看。下一步的关系修正交互见[前端任务书](docs/frontend/resource-graph.md)。

### 本地复验

在仓库根目录按[网络回归准备](docs/network/peer-trial.md#单独验证后端和网络)配置工具链、依赖及 `EASYTIER_BIN`。检查文档导航和本地链接时执行第一行即可。修改[数学与计算机表示](https://github.com/jzg-lab/OntoBraid/blob/main/research/cognition-formalism.md#折叠和影响判断的最小反例)后，在 OntoBraid 根目录运行 `rustdoc --edition 2021 --test research/cognition-formalism.md` 复核示例。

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
