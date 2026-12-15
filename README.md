![ClusterPilot — 服务器和 Mac 可以直连，必要时通过中继转发](docs/network/figures/clusterpilot.svg)

**ClusterPilot 把自己的服务器和 Mac 连成一张私网。** 你决定哪些设备可以加入、哪几台负责审批。成员通过 EasyTier 优先直连，必要时经中继转发。两端都能查到对方的身份和这次连接实际走的路径。

[**中文安装指南**](docs/operations/node-install.md) · [**English quick start**](docs/operations/quickstart-en.md) · [GitHub Release](https://github.com/jzg-lab/ClusterPilot/releases/tag/node-v0.1.0-preview.12) · [网络架构](docs/network/network-layer.md) · [开发路线](docs/product/roadmap.md)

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
> 试用版只用于新建隔离网络。首台默认兼任管理机、联系点和资格发布者。只有一台时，它离线会影响新成员加入和冷启动。网络发布有效期最长 7 天，建议第 5 天由管理机执行 `renew`。[升级、回退和退出](docs/operations/node-install.md#升级与退出时保护什么)需单独核对设备身份和服务权限。

## 你可以怎样管理这张网

- **自己选管理机。** 服务器或终端都可以担任。任一管理机受理一次批准，管理组自动核对。三台需要两台确认，两台需要两台确认。离线成员恢复联系后补齐签名记录。
- **看清当前连接。** `discovery` 检查联系点和路由，`verify` 核对双方身份与路径。目标可以临时允许一台指定设备读取固定样本，两端用同一个请求编号核对结果。
- **逐台维护。** 支持签名升级、回退、修复、换址和同名换机。移除设备前先交接它的职责。卸载程序保留私有状态，撤权还要在其余设备上复查。

[网络层说明](docs/network/network-layer.md)区分管理机、资格发布者、联系点与中继。[连接排查表](docs/operations/node-install.md#连不上时按哪一层查)解释为什么本机已启动，另一端仍可能连不上。

<details>
<summary><strong>查看用户展示与交互页的模拟地球</strong></summary>

独立部署的[用户展示与交互页](docs/frontend/current-page.md)用地球展示设备和路径。下图使用模拟数据。节点试用包只提供命令行入口。

![模拟地球上的两处设备和示例连接](docs/frontend/figures/web-desktop-globe-2026-12-14.png)

</details>

## 当前进度

| 范围 | 已验证 | 仍需验证 |
| --- | --- | --- |
| 基础互调 | [两地节点独立只读调用](docs/delivery/archive-releases.md#2026-12-13-只读服务与跨地域互调) | 更多业务动作需单独授权 |
| 分布式网络 | [双平台安装与维护](docs/delivery/results.md#独立节点包验收)、[多管理机同步](docs/delivery/results.md#多管理机与全网同步) | 两台实体设备的试验借用了维护通道。还要验证独立出口和[正式网冷启动](docs/delivery/results.md#额外一次冷启动窗口) |
| 退出与隔离 | [固定样本交接](docs/delivery/results.md#第三阶段逐台退出和任务交接)、隔离网换址和撤权 | [旧连接仍可能继续传输](docs/delivery/results.md#发布点实际加载与已建立连接)，要复验独立主机换角色与旧机返回 |
| 项目、资源和 Agent | 现有只读查询与演示 | 真实项目迁移、客户隔离和多人协作仍在规划 |

## 下一步

第 2、3 阶段仍在验证。先复现偶发冷启动超时，在独立主机上逐台换角色，验证旧连接撤权时其他请求仍能完成。最后由所有者指定正式管理机，按[切换与回退条件](docs/delivery/acceptance.md#多管理机正式切换)迁移。[四项工作的优先级](docs/product/roadmap.md#第二和第三阶段还要做什么)和[逐项证据](docs/delivery/results.md#第二三阶段逐项核对)可供接手时核对。

## 项目文档

开发 Agent 从[开发约定](AGENTS.md)、[本次网络修改](docs/delivery/results.md#本次网络修改的交接范围)和[Git 交接范围](docs/delivery/results.md#git-交接范围)开始。正式网仍沿用原管理入口。公开节点试用包与现有部署的区别见[哪些已经在用](docs/network/network-layer.md#哪些已经在用)。

| 要做的事 | 从这里开始 |
| --- | --- |
| 确认产品范围和优先级 | [项目愿景](docs/product/vision.md) · [开发路线](docs/product/roadmap.md) · [一人公司与团队](docs/product/company-operations.md) |
| 确认权限和组件职责 | [系统架构](docs/architecture/system.md) · [Go 与 Rust 分工](docs/architecture/go-rust.md) · [上游设计参考](docs/architecture/references.md) |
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

```sh
python3 -B scripts/check_docs.py
go test -race ./deploy/node ./cmd/cpilot
bash scripts/check_local.sh --network
```

[含页面的完整回归](docs/network/peer-trial.md#一次跑完本地回归) · [独立节点包黑盒测试](docs/operations/node-install.md#怎样复验) · [构建下一版](docs/operations/node-install.md#维护者怎样构建下一版)

包内使用未修改的 [EasyTier 2.6.4](https://github.com/EasyTier/EasyTier/releases/tag/v2.6.4)。[对应源码](https://github.com/EasyTier/EasyTier/archive/refs/tags/v2.6.4.tar.gz)及 [EasyTier 许可](deploy/node/EasyTier.LICENSE)也在包内 `NOTICE.txt` 中注明。
