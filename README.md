![ClusterPilot · 互联层、集群层、信息与资源组织层](docs/product/figures/clusterpilot.svg)

**ClusterPilot 为个人、一人公司（OPC）和团队组织分散的数字资源。** 让你选择的 AI 凭少量关键信息找到并使用获准的资源，也让你看清手里有什么、谁在用、哪里需要你决定。

[项目愿景](docs/product/vision.md) · [试用节点包](#下载节点试用版) · [中文安装指南](docs/operations/node-install.md) · [English quick start](docs/operations/quickstart-en.md) · [开发路线](docs/product/roadmap.md)

> **项目处于早期阶段。** 目前重点是设备互联。公开的 [Preview 12](https://github.com/jzg-lab/ClusterPilot/releases/tag/node-v0.1.0-preview.12) 可在隔离环境试用。资源查询已有独立部署的只读试点。下文描述的跨项目理解、自动选机执行和通用 AI 接入仍在规划中。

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

## 三层架构，两个入口

| 层级 | 解决的问题 | 职责 |
| --- | --- | --- |
| ③ 信息与资源组织层 | 这次要知道什么？ | 提取关键关系，合并重复信息，按需要查到具体资源 |
| ② Cluster 集群层 | 有什么能用，谁能用？ | 管理设备、项目副本和服务，核对权限，受理操作并返回结果 |
| ① Network 互联层 | 设备怎样找到彼此？ | 验证设备身份，优先直连，必要时中继，支持重连与退出 |

**人**通过可视化查看和管理资源。**AI** 通过开放接口查询和调用资源，优先考虑 MCP 和 HTTP API。用户自行选择智能体运行框架（Agent Harness），由它负责推理、规划、长期记忆和主动提醒。三层描述[职责分工](docs/architecture/system.md#三层架构与两个入口)，部署时无需让每次调用都经过一台中心服务器。

## 组织信息的三条原则

1. **从源头取舍。** 不影响判断和操作的信息可以不采集。随时能查的细节留在来源处。
2. **让理解成本比资源规模增长得慢。** 同类构建机从 10 台增到 100 台，概览仍可只列一组。如果只有一台能构建指定版本，就单独标出它。
3. **由当前问题决定重点。** 选机器时看能力与可用容量。准备关机时看在途任务、依赖和唯一副本。

我们会用[同一组资源、不同问题](docs/architecture/resource-model.md)检验这些取舍。信息组织方式、数据库和索引都留给实际场景验证。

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

先让用户独立建网和维护设备，再做集群资源管理。接着用真实 AI 验证信息组织方式，逐步开放更多调用接口。可视化贯穿各阶段。详见[开发路线](docs/product/roadmap.md#现在的开发顺序)和[当前进度](#当前进度)。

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
| 项目、资源和 Agent | 独立部署已支持[按容量选机](docs/delivery/mvp.md#本轮已扩展的只读范围)和[查询已登记项目的版本](docs/architecture/system.md#已登记项目的版本读取) | 资源概览、通用构建和多用户隔离仍在规划 |

### 网络层下一步

第 2、3 阶段仍在验收。先复核原网冷启动失败，再在不同故障域逐台替换角色，验证撤权时其他设备持续互调。最后由所有者指定正式管理机及确认规则，按[切换与回退条件](docs/delivery/acceptance.md#多管理机正式切换)迁移。源码中的自动续期、在线调整转发和退役回执尚未随公开第 12 版发行。接手时核对[四项工作的优先级](docs/product/roadmap.md#第二和第三阶段还要做什么)、[自动续期验收条件](docs/delivery/acceptance.md#管理机自动续期)和[逐项证据](docs/delivery/results.md#第二三阶段逐项核对)。

## 项目文档

| 了解设计 | 从这里开始 |
| --- | --- |
| 理解项目目标和取舍 | [项目愿景](docs/product/vision.md) · [工程原则](docs/product/vision.md#工程原则) · [一人公司与团队](docs/product/company-operations.md) |
| 分清三层职责与权限 | [系统架构](docs/architecture/system.md) · [Rust 迁移范围](docs/architecture/go-rust.md) · [上游设计参考](docs/architecture/references.md) |
| 在新窗口接手本轮代码改造 | [Rust 全面迁移与架构改造任务书](docs/delivery/rust-refactor.md) · [交付验收](docs/delivery/acceptance.md#rust-整体替换验收) |
| 为新接入的 AI 组织资源 | [信息与资源组织](docs/architecture/resource-model.md) · [对照试验](docs/architecture/resource-model.md#如何比较两种组织方式) |
| 设计用户展示与交互页 | [体验与操作](docs/frontend/user-experience.md) · [数据模型](docs/frontend/data-model.md) · [实施计划](docs/frontend/implementation.md) |

<details>
<summary><strong>开发、运维与本地复验</strong></summary>

开发 Agent 从[开发约定](AGENTS.md)、[本次网络修改](docs/delivery/results.md#本次网络修改的交接范围)和[Git 交接范围](docs/delivery/results.md#git-交接范围)开始。正式网仍沿用原管理入口。Rust 全面迁移任务与各平台验证记录见[Rust 改造任务书](docs/delivery/rust-refactor.md)和[当前结果](docs/delivery/results.md#rust-迁移当前进展)。公开节点试用包与现有部署的区别见[哪些已经在用](docs/network/network-layer.md#哪些已经在用)。

| 要做的事 | 从这里开始 |
| --- | --- |
| 安排开发顺序 | [开发路线](docs/product/roadmap.md) · [网络层待办](docs/product/roadmap.md#第二和第三阶段还要做什么) |
| 接入、换路、退网 | [网络层](docs/network/network-layer.md) · [节点互调试点](docs/network/peer-trial.md) · [主备设置与退网预演](docs/network/contact-order.md) · [移除与隔离](docs/network/member-lifecycle.md) |
| 安装、升级、排障 | [节点维护与构建](docs/operations/node-install.md) · [English quick start](docs/operations/quickstart-en.md) · [原部署运行说明](docs/operations/runbook.md) |
| 确认交付和验收 | [MVP 方案](docs/delivery/mvp.md) · [验收标准](docs/delivery/acceptance.md) · [当前验证结果](docs/delivery/results.md) |
| 复查历史试验 | [发布与异地验证](docs/delivery/archive-releases.md) · [本地与隔离验证](docs/delivery/archive-trials.md) · [原两轮 MVP](docs/delivery/archive-original.md) |

### 按前端任务选文档

- 维护[用户展示与交互页](docs/frontend/user-experience.md)时，先核对[现行页面与操作](docs/frontend/current-page.md)及[实施计划](docs/frontend/implementation.md)。
- 设计场景或设备时看[视觉与灯光](docs/frontend/visual-design.md)、[设备库与交付规范](docs/frontend/device-library.md)和[空间交互](docs/frontend/spatial-interaction.md)。
- 接入真实目录与请求时核对[数据模型](docs/frontend/data-model.md)和[前端组件分工](docs/frontend/frontend-architecture.md)。

### 本地复验

在仓库根目录按[网络回归准备](docs/network/peer-trial.md#单独验证后端和网络)配置工具链、依赖及 `EASYTIER_BIN`。只检查文档时执行第一行即可。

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
