# ClusterPilot

开发 Agent 从这里接手。ClusterPilot 把家里、办公室和云上的设备接入同一张 EasyTier 私网。用户从「用户展示与交互页」了解自己有哪些资源、谁能使用、关掉一台机器会影响什么。获准的 Agent 按名字找到服务，调用工具并核对结果。先满足个人的跨设备工作，再承载一人公司（OPC）的多个客户项目和团队协作。维护本仓库请遵循 [开发约定](AGENTS.md)。

## 项目文档

**项目文档统一放在 `docs/` 下，按主题分目录。** 新文档和配图放进对应目录，在下表注明何时阅读。根目录保留本页和[开发约定](AGENTS.md)。

接手项目先看[当前进度](#当前进度)和[下一步](#下一步)。下文命令默认从仓库根目录运行。

| 分类 | 何时阅读 |
| --- | --- |
| 产品与规划 · `docs/product/` | 用[项目愿景](docs/product/vision.md)确认目标，按[开发路线](docs/product/roadmap.md)排优先级。规划客户隔离、人员委派和业务恢复时看[一人公司与团队](docs/product/company-operations.md) |
| 前端 · `docs/frontend/` | 设计[用户展示与交互页](docs/frontend/user-experience.md)和[三个关键画面](docs/frontend/implementation.md#三个关键画面)。维护已上线的页面、配置 Pi 或运行离线演示时看[使用与维护](docs/frontend/current-page.md#现行页面) |
| 系统架构 · `docs/architecture/` | 查[组件分工与权限边界](docs/architecture/system.md)、[上游设计参考](docs/architecture/references.md)，或验证 [Go 与 Rust 迁移及回退](docs/architecture/go-rust.md) |
| 网络与节点 · `docs/network/` | 按[节点互调试点](docs/network/peer-trial.md)验证直连、中继和独立调用。在用户展示与交互页接入[主备设置与退网预演](docs/network/contact-order.md)。关机或退网前看[节点移除与故障隔离](docs/network/member-lifecycle.md) |
| 部署与运维 · `docs/operations/` | 按[现行运行说明](docs/operations/runbook.md)核对域名入口、版本、服务部署、新机接入和回退 |
| 交付与验收 · `docs/delivery/` | 从 [MVP 方案](docs/delivery/mvp.md)确认交付范围，按[验收标准](docs/delivery/acceptance.md)设计测试，到[当前验证结果](docs/delivery/results.md)核对进度与缺口 |

### 按前端任务选文档

- 画场景时看[视觉与灯光](docs/frontend/visual-design.md)，做可展开的模型时看[设备库与交付规范](docs/frontend/device-library.md)。
- 实现设备选择、项目排序和返回时看[空间交互](docs/frontend/spatial-interaction.md)。接入目录和请求时看[数据模型](docs/frontend/data-model.md)与[组件分工](docs/frontend/frontend-architecture.md)。
- 体验离线空间示例、改名、设备摆放和跨客户模拟时看[空间交互样例](docs/frontend/implementation.md#空间交互样例)。安排后续工作、复现异常和记录性能时看[实施计划](docs/frontend/implementation.md)。

### 复查历史证据

按问题选择[发布与异地验证](docs/delivery/archive-releases.md)、[本地与隔离验证](docs/delivery/archive-trials.md)或[原两轮 MVP](docs/delivery/archive-original.md)。发布前统一核对[正式版本](docs/operations/runbook.md#常驻中继和调用端恢复)。

## 常用入口

- [用户展示与交互页 · 地球预览](https://cluster.aglearn.ai/) · [设备管理](https://cluster.aglearn.ai/?view=devices) · [首次登录与常用操作](docs/frontend/current-page.md#快速上手)
- [运行本地回归](docs/network/peer-trial.md#一次跑完本地回归) · [核对第三阶段源码与回归](docs/delivery/results.md#第三阶段源码和回归) · [构建前端离线演示](docs/frontend/current-page.md#本地构建与演示)
- 修改文档后，在仓库根目录运行 [`python3 -B scripts/check_docs.py`](scripts/check_docs.py) 检查分类索引、相对链接和标题锚点。

## 已定方向

**集中管理，分布式执行。** 管理机 A 负责成员、授权和记录汇总。来源节点按已知服务位置发起请求，目标节点在本机验权和执行。EasyTier 优先直连，无法直连时经可用中继转发。只要原授权仍有效、服务和路径可用，A 离线后成员仍能发起新调用。低风险只读授权从 A 最近一次签发且已被目标接受的确认起最多继续 7 天。新增设备和授权等 A 恢复。管理节点备份与接管留待以后。

**任一普通服务器或 Mac 都能退出。** 无关工作继续，不取消、不重复执行。移除前验证备用路径、服务容量和数据交接。突然失去唯一副本时，单独报告和处理受影响的工作。详见 [节点移除方案](docs/network/member-lifecycle.md) 和 [移除预演示意图](docs/frontend/user-experience.md#3d-资源视图)。

## 当前进度

| 进度 | 接手时可以依赖什么 |
| --- | --- |
| 已上线 | [B、C、Mac 的 Rust 目标和 A 的新版页面](docs/delivery/archive-releases.md#2026-12-13-只读服务与跨地域互调)，以及 [浏览器免登录与通行密钥](docs/delivery/archive-releases.md#受信任浏览器和通行密钥)。A 暂停主服务期间，已验证 B 重启本机调用端后读取 C。另用 [B 临时本地模型](docs/delivery/archive-releases.md#香港本地模型与独立调用) 选择动作并发起新请求。可按线程、架构、内存及磁盘余额筛选设备。执行服务仍独立处理新机引导 |
| 网络与权限 | [常开 Mac 备用发布已上线](docs/delivery/results.md#常开-mac-正式发布和双故障复验)。A 与香港 B 同停，东京重启后与 Mac 经土耳其 D 的原网路径有连续观察记录。[后续临时读取](docs/delivery/results.md#p7-原网临时读取)经 D 成功过，最新东京冷启动未通过。正式授权不变。D 只转发，退网仍只可预演 |
| 隔离验证 | [第三阶段 M1–M5](docs/delivery/results.md#第三阶段逐台退出和任务交接)覆盖五种角色计划和突然退出、来源离线后换入口、无 A 换中继、东京到香港固定任务交接、旧端重启和单节点回退。另见[异地直连](docs/delivery/archive-releases.md#异地普通成员与双联系点)、[两层 NAT](docs/delivery/archive-trials.md#两个独立-nat-下的-udp-打洞)和[分步撤权](docs/delivery/results.md#分步撤权与旧身份返回) |

## 下一步

**当前优先级是第 2、3 阶段。** 按[四组剩余工作](docs/product/roadmap.md#第二和第三阶段还要做什么)先让新设备在服务运行时获批加入，再依次轮换角色、验证冷启动、复验自由退出与隔离。[本机随机身份验证](docs/delivery/results.md#通用节点与换路回归)已覆盖先获批后上线和运行中追加成员。正式管理流程尚未接入新名册。线上仍使用原 v1 名单，保留正式权限和 D 纯转发。[P7 正式网冷启动](docs/delivery/results.md#额外一次冷启动窗口)未通过。[M1–M5](docs/delivery/results.md#第三阶段逐台退出和任务交接)已通过固定样本，正式退网仍限[只读复核](docs/network/contact-order.md#复核刚才的预演)。前端会话负责 P9。第 4 阶段新增真实项目能力暂缓。

**前端入口。** 登录后默认打开地球，设备和项目为模拟样本。左上角「设备管理」进入真实目录。按[世界 → 节点 → 空间或项目](docs/frontend/implementation.md#三个关键画面)评审层级、地球 360 度旋转、落地服务器和视觉方向。维护现行版本从[页面操作](docs/frontend/current-page.md#现行页面)开始，部署和回退见[运行说明](docs/operations/runbook.md)。

**网络回归。** 准备 Rust、Go、Python、Node.js 22.18 及以上、OpenSSL 和官方 EasyTier。按[单独验证后端和网络](docs/network/peer-trial.md#单独验证后端和网络)安装 `pi`、`ui` 的测试依赖，设置 `EASYTIER_BIN` 并运行 `bash scripts/check_local.sh --network`。任务交接测试会生成临时预览输入，无需浏览器，不修改线上页面或访问正式网。

**本地复现。** 先核对[Git 交接范围](docs/delivery/results.md#git-交接范围)与[地球首页发布说明](docs/operations/runbook.md#地球首页的静态更新)，再按[常用入口](#常用入口)安装依赖和回归。正式网关沿用 web11，仓库里较新的后端源码单独验证。
