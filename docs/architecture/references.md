# 上游项目设计参考

本页供开发 Agent 核对上游能力与本项目的取舍。EasyTier 已用于真机组网。其余产品仅作设计参考，未在本项目真机集成。项目采用的职责边界见 [总架构](system.md)，证据见 [验收记录](../delivery/results.md)。

## 跨会话记忆

[Anthropic 的工作中记录与会后整理](https://www.anthropic.com/research/components-of-agent-memory)和 [OpenAI 的 ChatGPT 后台记忆更新](https://openai.com/index/chatgpt-memory-dreaming/)可用于对照交接、约束和时效。公开说明没有给出可直接复现的内部存储方案。映射到项目的依据、公开题集和复核方法见[跨会话记忆实验](https://github.com/jzg-lab/oh-my-brain/blob/main/docs/experiments/clusterpilot/docs/experiments/benchmark/continuity.md)。

## 本体设计与多方关系

供[第六项研究](../product/roadmap.md#第六项研究的起点)比较语义和表示方法。2026-12-18 核对公开文档、模型文件与部分源码，尚未运行上游引擎。下面先保留设计参考，原型的实现选择见[认知内核的存储取舍](#认知内核的存储取舍)。

### Palantir 的设计取舍

- [Ontology design: Best practices](https://www.palantir.com/docs/foundry/ontology/ontology-best-practices/) 按优先级列出领域驱动、减少重复、保护核心并允许扩展、组合优于深层继承。先明确使用者要做的决定，再把来源字段映射到熟悉的概念。「重复三次再重构」可作提示，不能作为 Pi 创建类别的硬门槛。
- [Structural guidance](https://www.palantir.com/docs/foundry/ontology/ontology-structural-guidance/) 区分结构化值、可复用的能力接口、直接连接和由对象承载细节的连接。例如一名员工在两个项目中担任不同角色，角色随具体任职关系变化。其平台将日期、角色、投入比例放到关联对象上，日常仍可直接从员工查项目。自研引擎可比较直接把信息放在关系或参与位置上的做法。
- [共享属性](https://www.palantir.com/docs/foundry/object-link-types/use-shared-property/)展示了怎样让类型引用公共定义。[Anti-patterns](https://www.palantir.com/docs/foundry/ontology/ontology-anti-patterns/) 中的 Time Machine 提醒不要为同一对象的每次历史变化复制一整套实体与关系。

### 开源模型和可直接阅读的文件

| 参考 | 到哪里看 | 可借鉴的能力和边界 |
| --- | --- | --- |
| TypeDB | [多元关系与部分匹配](https://typedb.com/docs/academy/7-understanding-query-patterns/7.2-relation-patterns/) | 一条配送关系同时写配送者、订单和目的地。可只凭部分角色查出其他参与者。省略某个角色不证明它不存在 |
| OpenCog AtomSpace | [Link.h](https://github.com/opencog/atomspace/blob/master/opencog/atoms/base/Link.h) 的 `HandleSeq _outgoing` | 一条连接保存一组引用，可连接多个节点甚至其他连接。引用序列本身没有解释谁是主机、谁是备机，仍需定义语义 |
| LinkML 与 Biolink | [属性定义](https://linkml.io/linkml/schemas/slots.html)与[实际 YAML](https://github.com/biolink/biolink-model/blob/master/biolink-model.yaml) | 查找 `named thing` 引用的 `synonym`，再看外层的值类型与多值约定。定义可以共享，每个对象的值各自保存。Biolink 的 `association` 另用主语、谓词、宾语和证据表达断言 |
| Wikibase | [Wikidata 声明](https://www.wikidata.org/wiki/Help:Statements)与[JSON 表示](https://doc.wikimedia.org/Wikibase/master/php/docs_topics_json.html) | 把限定条件和来源附在具体声明上。借鉴按需展开的做法，不引入全局证据评级 |
| Schema.org 与 W3C | [Turtle 文件](https://schema.org/version/latest/schemaorg-current-https.ttl)、[OWL 属性限制](https://www.w3.org/TR/owl2-primer/#Property_Restrictions)、[多元关系工作组说明](https://www.w3.org/TR/swbp-n-aryRelations/) | 在文件中查找 `schema:Person` 和 `schema:knows` 可对照类别与关系定义。OWL 可以用条件定义概念。用中间节点在二元表达中保存多方联系是一种编码选择 |

### 给自研引擎的对照题

1. **同类多条与多方一条。** 甲分别与乙、丙是朋友，可以一次查询或批量编辑，不能推断乙和丙互为朋友。对照「甲、乙、丙中任两人共同确认」这一条规则，拆成两两关系后必须仍能表达“任两人”。
2. **共享定义与实际取值。** 区分「显存」的单位定义、设备登记的总显存、当前可用显存。可按条件找出一组设备。当前值缺失时保留未知，不能因为设备支持这个字段就宣称够用。
3. **绑定对象与动态选取。** 「这两台机器」固定指向已选身份，「所有满足条件的机器」随实际状况改变。新增机器可以成为查询候选，能否使用仍由授权与目标验权决定。
4. **多方角色与条件作用范围。** 同一项目的主机、备用机和数据集要能一起查到，明确哪些限制属于整项安排、哪些只适用于某个参与者。验证部分匹配、反查、撤销、条件失效和权限收窄，检查是否丢失组合含义或泄露其他参与者。

### 形式概念分析和图模式的取舍

**已决定暂缓形式概念分析（FCA）。** FCA 可以对一批对象和当时已确认的特征计算共性。特征可由治理 Pi 随使用提炼，无需开发者事先列完。计算时仍要明确各项含义和哪些对象具备它们。若「显存」混用了整机总量和单卡容量，或未上报被当作没有，得到的分组会误导归类。先用[实际问题与 Wiki](resource-model.md#概念怎样逐渐丰富)核对定义。即使多台设备有相同内存字段，也不能据此把它们都归为服务器。当前[单字段复用](../../node-rs/src/cognition/governance.rs)尚缺独立的成员判据。

**本地采用一跳图模式挖掘。** 从已登记的有向联系中找重复结构，在属性稀疏时也有线索。[首轮实现](../../node-rs/src/cognition/patterns.rs)复用 Rust 双向索引，在局部统计[多个项目共用一个库](resource-model.md#怎样从几条关系中发现共性)等结构，[实测](../delivery/results.md#局部图模式与使用统计回放)已核对更新范围与回查依据。只有具体任务需要更长的路径或更复杂的条件时，再比较多跳挖掘算法。演示中的许多对象由同一模板生成，重复次数不能证明这种结构值得长期保存。

### 多层网络与集合

**第六项研究的候选表示，未选型。** 这里的字母只用于说明文献中的位置。项目采用的[两张网与一个引擎](cognition-formalism.md#两张网与一个引擎)另行区分长期层次、成员归属和临时投影。 参考 [Kivelä 等的 Multilayer Networks](https://arxiv.org/abs/1309.7233) 图 1。设对象为 V，当前投影的层为 L，图上实际出现的位置为 P ⊆ V × L。二元连线可写作 E ⊆ P × P，两端的层相同就是层内连接，反之为跨层连接。多方联系可保留一组带角色的参与对象引用，投影时再定位各参与者。避免为画线拆散共同条件。

对象集合 S ⊆ V 在图上圈出 P ∩ (S × L)。只想选中对象在某一层的出现位置时，可直接选 P 的子集。一个对象可属于多个集合，无需添加第四个坐标。试着区分概念的含义和当前符合它的对象。「我的办公设备」与「支持本地推理的设备」今天都可能只有一台 Mac，明天新增一台推理服务器，两组就可能不同。不能按当前成员相同合并概念。一次筛选的结果也无需自动成为长期概念。

### 关联矩阵的适用边界

[HyperNetX 源码](https://hypernetx.readthedocs.io/en/latest/_modules/classes/hypergraph.html#Hypergraph.incidence_matrix) 从参与记录构造稀疏关联矩阵。[XGI 源码](https://github.com/xgi-org/xgi/blob/main/xgi/linalg/hypergraph_matrix.py) 用矩阵与转置的乘积统计共同参与。这些是分析用例，不能证明适合持续写入的主存储。

用行表示设备、列表示项目，已核实的使用记 1。矩阵转置乘原矩阵可以统计项目两两共用的设备数。注意以下反例。

- 主机与备机互换，普通二值参与表完全相同。还原角色要额外编码。缺少记录也不等于已确认未参与。
- 一万个对象同属一个大类，展开全部无序对象对会得到 49,995,000 对。共属不能证明业务联系，查一台机器也不必生成全体配对。
- 连续压缩稀疏数组增删成员时可能需要重排。先比较直接查双向索引与按需批量计算，计入构建、维护和授权过滤成本。见[合成数组对照](https://github.com/jzg-lab/oh-my-brain/blob/main/docs/experiments/clusterpilot/docs/delivery/results.md#集合归属的数组空间对照)。

## 认知内核的存储取舍

2026-12-20 整理，供维护[内核原型](cognition-formalism.md#内存图与持久化)时追溯选择。以下记录讨论中各方案回答的问题。只对自研 A 和 B 做过[同机合成测试](../delivery/results.md#认知内核本地原型)，没有证据给这些数据库做性能排名。

**从一次任务推导。** 一人公司可能很少同时发起查询，但一次排查会沿依赖走很远，也会穿过关联数特别多的设备。这个负载假设还要用实际任务验证。每走一跳都把属性、Wiki 和日志送给模型，会放大往返和上下文成本。内核先在本地查编号和连接，按需载入正文。已知两端可压缩长路径，探索未知范围时留游标。改动需要和操作记录一起提交，失败后能恢复。

| 讨论过的路线 | 对这次设计的启发 | 此版取舍与重评条件 |
| --- | --- | --- |
| [SQLite](https://www.sqlite.org/) | 本地事务、索引和现有 Rust 工程的接入成本 | 用一份主库保存事实、变更记录和可重建的拓扑数据。先让程序走邻接数组。若写锁等待或大批提交成为瓶颈，记录并发和延迟再比较 |
| [RocksDB](https://github.com/facebook/rocksdb) 和 [redb](https://github.com/cberner/redb) | 两种嵌入式键值存储候选。可按起点、类型、终点分别组织正反索引 | 换底层后，仍要实现图语义、两向一致性、权限和日志。出现明确写入压力或依赖约束时，再用同一套数据测写入、重开和恢复。redb 只是候选，工程未引入 |
| [LadybugDB](https://github.com/LadybugDB/ladybug) | 借鉴按邻接区间访问连接的思路。拓扑遍历和属性读取可以分开计量 | 本版自研双向 CSR，直接提供按任务收敛的工具。若复杂模式匹配或大规模分析占主要成本，再对照现成属性图库。本版没有实现通用 Cypher、列式引擎或 OWL、SHACL 推理 |
| [Meta TAO](https://www.usenix.org/conference/atc13/technical-sessions/presentation/bronson) | 从已知对象按关联类型取局部结果。关注调用方需要什么接口 | 借鉴访问方式。分布式缓存和大规模复制暂未引入。是否需要分布式读服务要另测并发、时效和撤权传播 |

**A 与 B 如何共存。** 两者共用同一份事实、同一个查询入口、相同的邻接顺序和局部更新规则。A 将基础连接留在内存。B 把基础连接存成可重建的只读快照，保留内存中的编号、偏移与变化行，由 SQLite 请求文件映射。两者都能表达多层实体、单独的概念平面和跨网归属。三维坐标属于展示，不能决定身份、依赖或权限。

**下一次选型要补的证据。** 用真实规模和分支分布测稳定驻留内存、冷启动、深查尾延迟、高度数节点修改以及合并快照的耗时。将纯 SQL 查询也放进同负载对照，再判断默认方式是否应改变。现有数据只能说明这个样本里 A 深查更快、B 重开更快。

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
- **灵感，未定案。** 同类读数可以合并展示，但要保留[当天的资源变化](resource-model.md#当天的资源变化)。怎样压缩样本、是否[按问题只返回变化](resource-model.md#同一问题再次查询时)留待验证。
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
