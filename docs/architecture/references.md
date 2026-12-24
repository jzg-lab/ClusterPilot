# 上游项目设计参考

本页供开发 Agent 核对上游能力与本项目的取舍。EasyTier 已用于真机组网。其余产品仅作设计参考，未在本项目真机集成。项目采用的职责边界见 [总架构](system.md)，证据见 [验收记录](../delivery/results.md)。

通用引擎资料迁入 OntoBraid，见[跨会话记忆](https://github.com/jzg-lab/OntoBraid/blob/main/research/references.md#跨会话记忆)、[本体设计与多方关系](https://github.com/jzg-lab/OntoBraid/blob/main/research/references.md#本体设计与多方关系)和[存储选型](https://github.com/jzg-lab/OntoBraid/blob/main/research/references.md#认知内核的存储取舍)。下文保留产品集成参考。

## EasyTier 的发现、直连和中继

- [v2.6.4 中文说明](https://github.com/EasyTier/EasyTier/blob/v2.6.4/README_CN.md) 描述了通过已有节点加入网络、同时配置多个联系点、尝试建立 P2P 及失败时中继的流程。辅助发现和承载业务流量是两件事，同一台机器可以承担其中一项或两项。
- [去中心组网](https://easytier.cn/guide/network/decentralized-networking.html) 给出第三台设备通过已有节点加入的例子。用户希望现有成员自动找到对方。先复用 EasyTier 的网络发现，不在 ClusterPilot 里重写打洞或地址交换。服务位置、调用者身份和业务授权仍由本项目管理。
- [P2P 行为说明](https://easytier.cn/guide/network/p2p-optimize.html) 区分默认主动尝试、按需建立、禁止普通自动直连及强制只走直连。用户要求直连失败后允许中继，因此不能把强制仅直连当成优化。保留现有节点身份和服务范围，先在试验网验证路径变化。
- [v2.6.4 配置源码](https://github.com/EasyTier/EasyTier/blob/v2.6.4/easytier/src/common/config.rs) 可核对该版本的默认值。在线指南会更新，实际行为还取决于已部署版本、启动参数、网络环境和节点角色。当前模板与目标的差异见 [现行互联限制](../operations/runbook.md#现行互联限制)。

- [本项目的共享中继试验](../../tests/easytier_shared.py)使用 v2.6.4 的 `--relay-network-whitelist`、`--foreign-relay-bps-limit` 和 `--no-tun`。D 只持有本机独立网络身份。原网成员在另一端校验入网资格，目标服务在本机核对调用授权。适用范围见[正式换路与冷启动](../delivery/results.md#土耳其常驻中继与正式换路)。

## Google Agent Mesh：发现服务、选择提供者

- **上游做法。** 节点按服务名发布自己能提供的能力，调用方查目录找到提供者；停止发布的记录会过期。发现结果只是线索，连接时还要验证对端身份并检查服务授权。它还区分查找服务与指定特定节点调用。[GitHub](https://github.com/google/agentmesh) · [目录、连接和节点 API](https://google.github.io/agentmesh/docs/concepts/networking/) · [授权](https://google.github.io/agentmesh/docs/concepts/authorization/)
- **对应我们的愿景。** 用户一次授权构建组，构建 Agent 问中控 A「哪里可以构建」，收到 B、C 的获准服务、可达状态和带时间的负载样本，再自己选机。机器在线不等于构建服务可用；过期样本不能当作当前负载。选中 B 后，即使构建 Agent 缓存过其地址，B 的服务入口仍检查调用权。
- **取舍与验证。** 借用服务与节点分开登记、过期和调用时复核三个设计。A 维护目录，来源保留获准服务的位置，目标本地校验。网络连接交给 EasyTier。试点让 B 停止提供构建但保持在线，观察构建 Agent 能否从当前可用候选中选到 C。

## NetBird Agent Network：区分机器和调用者

- **上游做法。** 它在 NetBird 私网上区分 Agent 和使用者身份。模型请求经识别调用者身份的代理，代理执行策略并在服务侧使用供应商密钥；内部服务另可经受策略约束的节点连接访问。[GitHub 设计说明](https://github.com/netbirdio/netbird/tree/main/agent-network)
- **对应我们的愿景。** 同机的甲项目开发 Agent 和乙项目临时 Agent 可能使用同一条网络路径，权限却不同。给服务或受控入口一个可验证的调用者身份，结合当前组、项目和动作判断；已批准的组内调用无需再打扰用户。管理凭据不随授权交给模型。审计记录谁、对哪个项目、做了什么和结果，不把私有正文写进日志。
- **取舍与验证。** 只借鉴可验证身份和权限分离。用同机两个 Agent 调同一服务，验证仅获准者成功。调用服务不能附带读取项目文件的权限。

## dsh-Go 的看板与状态更新

[作者的蜂巢演示](https://x.com/cccch1mneyyyy/status/2133117828903600579)把参与设备、助手、工作进度和待决定事项放在一起。[演示中的看板](https://x.com/cccch1mneyyyy/status/2133117828903600579/photo/7)已有汇总稿，独立复核仍无人接手。借鉴这种能指出「还缺哪一步」的呈现方式，做成[选中工作后核对执行设备和结果](../frontend/resource-activity.md)。工作要求由项目或外部框架提供，页面不从聊天推断谁在执行。

**可核对的公开实现。** [看板读取](https://github.com/ccch1mneyyy/dsh-Go/blob/98ae869089dac4a2fd48b95e13cdd210083f384e/packages/dsh_client/lib/src/agent_team_api.dart)支持读取完整状态和接收更新。主机换代后可以用新基线替换旧序号。[交接测试](https://github.com/ccch1mneyyy/dsh-Go/blob/98ae869089dac4a2fd48b95e13cdd210083f384e/runtime/tests/agent-host-handoff.test.mjs#L96-L145)区分文字陈述、工具返回与实际验证。我们借鉴证据区分，保留资源服务自己的回执，AI 会话交接留给外部框架。

**采用范围。** 作者发帖时蜂巢协议仍在内测，未复验其跨语言实现、规模或性能。保留 EasyTier 和现有网络治理。

- **监控方向已确认。** 借鉴用普通程序跟踪进度的思路。[资源监控](system.md#无需模型参与的资源监控)独立于模型。Agent 断线后的会话续读、记忆和协作由外部 Harness 负责，ClusterPilot 无需为此建立消息流。
- **灵感，未定案。** 同类读数可以合并展示，但要保留[当天的资源变化](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#当天的资源变化)。怎样压缩样本、是否[按问题只返回变化](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#同一问题再次查询时)留待验证。
- **并发边界。** 来源报告「等待超时」，目标稍后报告「已完成」，可按原请求核对两份记录。两方同时申请最后一个构建名额时，执行端需要在接单时保证只分配一次。事后给记录排序无法防止重复占用。

## T3 Code：让人看清工作并接管

ClusterPilot 参考 T3 Code 中查看远端执行位置、确认待批准操作和跨设备查看结果的方式。下表依据 `v0.1.10` 的公开文档和源码，本项目的真机集成仍待验证。 [版本发布页](https://github.com/pingdotgg/t3code/releases/tag/v0.1.10)

| 本项目需求 | T3 Code 的相关能力 | 本项目的落点 |
| --- | --- | --- |
| 将分散机器组为 AI 可用的内网 | 不提供通用节点组网底座；T3 Connect 解决 T3 应用端点访问，Linked environments 的 beta 支持配对 T3 环境中的编码任务委派 | 由 ClusterPilot 的连接底座负责节点入网、命名、连接维护和获批资源访问，独立于 T3 Code |
| 在内网上连接远端编码环境 | 桌面端利用已有 SSH 连接启动或复用远端 T3 服务并转发端口，远端 Agent 和工作区仍在目标主机 | 借鉴选择远端环境与显示连接状态的交互；中控负责通用设备授权、登记、接入和身份回验 |
| 从不同设备派活、看进度和审批 | 界面展示线程、子任务与待审批。外部 Agent 可使用文档化 MCP 查询和启动线程 | 页面展示本次请求的进度和待确认的操作。编码任务可附相关差异或 PR 供用户核对 |
| 换 Agent 后核对同一任务 | 项目可关联不同环境的 checkout。Portable handoffs 可传递选取的旧会话内容 | ClusterPilot 提供获准的副本、任务状态和结果，外部框架负责会话交接 |

**取舍与验证。** 用户询问构建结果时，页面应给出执行设备、项目副本和产物证据。若仍在等待批准，则说明需要批准的操作。更换 Agent 后用独立身份核对同一任务，验证不依赖旧会话，且查看结果不会触发重复执行。

**移动与网页交互。** T3 Code `v0.1.10` 支持手机访问保持在线的主机：已有私网路径时，用一次性链接或二维码配对远端环境；也可启用 T3 Connect，用同一账号选择环境并按需审批新设备。托管网页本身不能让不可达的后端变得可达。[上游远程访问说明](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/user/remote-access.md)。ClusterPilot 的用户在手机上登录同一网址，按当前权限找回电脑上发起的请求，查看进度或接管。

## 版本证据与采用条件

- 远端编码环境需要已有可用 SSH、受支持的远端平台以及相应的 Agent。T3 环境互调需要可达的应用端点并按文档启用、配对。 [远程访问](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/user/remote-access.md) · [远端架构](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/internals/remote.md) · [T3 Connect](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/internals/t3-connect.md)
- 设计编码任务的结果展示和审批时，可查阅 T3 Code 对应功能的文档。 [线程侧栏](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/user/thread-sidebar.md) · [审批模式](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/user/permission-modes.md) · [Git 工作流](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/user/source-control.md)
- T3 内运行的 Pi 属于编码环境。若后续独立立项集成，应评估公开 MCP 接口的授权范围，外部会话的可写权限可能覆盖环境内多个项目。中控 Pi、项目授权和机器凭据仍按自有权限边界管理。 [外部 Agent 接口](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/user/outside-agents.md) · [Pi 集成](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/user/providers-pi.md)
- 参考从项目定位到执行环境的方式，记忆与历史决策由用户的外部框架管理。 [项目设置](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/user/project-settings.md) · [会话交接](https://github.com/pingdotgg/t3code/blob/v0.1.10/docs/user/portable-handoffs.md)
- MCP 集成、部署、fork 与源码复用是独立决策。复制或分发上游软件的实质性部分时保留版权和 MIT 许可声明。 [许可证](https://github.com/pingdotgg/t3code/blob/v0.1.10/LICENSE)
