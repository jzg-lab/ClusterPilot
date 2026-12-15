# 主备联系点与退网预演接口

本页供接入用户展示与交互页、维护 A 域名网关和节点观察程序的开发 Agent 使用。所有者在 A 上选择已登记的联系点，节点用本机地址表维护两条连接，EasyTier 负责实际选路。目标服务独立判断请求权限。管理 Pi 和引导执行服务均没有写入这些设置的接口。实测范围看[当前验证结果](../delivery/results.md#正式主备设置和两端观察)，部署与回退看[运维说明](../operations/runbook.md#主备设置与节点回报)。

**本页记录现有网关的接口边界。** B、D 的顺序仅控制已登记联系点。调整顺序、登记发布者或登录网页均不会授予网络管理权。新[网络管理机与分发流程](network-layer.md)使用独立的隔离目录，尚未接入本页接口。

## 用户要把土耳其设成备用

用户打开网络设置，先读 `POST /api/network/status`，请求体为 `{}`。以下网络接口共用原 HTTPS 域名、所有者会话和同源检查，使用 `Content-Type: application/json`。不附加查询参数，不传本地页面的令牌。网关直接处理这些接口。返回值禁止缓存。界面只能提交以下稳定 ID 和本次读取的修订号，不能提交地址、密钥、任意角色、授权、命令或路由参数。

状态响应的节选如下。完整响应有四个回报方和六对路径。下面数值用于说明各字段。

```json
{
  "policy": {"revision": 3, "primary": "B", "standby": "D"},
  "contacts": ["B", "D"],
  "sharedEgress": [{"first":"B","second":"Mac"}],
  "directFirst": true,
  "admissionPublishers": ["B", "A"],
  "standbyAdmission": {"state":"running","generation":1,"observedAtMs":1797158512668,"expiresAtMs":1797763175000},
  "asOfMs": 1797158525570,
  "changedAtMs": 1797155593000,
  "nodes": [
    {"node": "C", "state": "applied", "observedAtMs": 1797158523000, "appliedRevision": 3,
     "links": {"B": "up", "D": "up"}, "availableContact": "B"}
  ],
  "paths": [{"from": "C", "to": "Mac", "via": "B"}]
}
```

- `policy` 是所有者设定的补连顺序。B 是香港，D 是土耳其。两者在本版均已登记于独立地点。新增候选必须先在各机核实身份、地址、允许来源和故障域，并升级受限目录。A、C 和 Mac 不可在页面改为中继。
- `links` 是本机连接观察。`up` 同时需要已连接和可见的邻居，`down` 表示连接未成立，`missing` 表示没有这项连接，`unknown` 表示未能确认，`self` 表示本机就是此入口。`availableContact` 只表示按当前顺序第一个可用的外部联系点。
- `sharedEgress` 是最近向 A 发送 HTTPS 回报时来源相同的设备对。它不测 EasyTier 的传输连接。Mac 另外保留原连接和[物理出口连接](../operations/runbook.md#mac-独立出口)，`links` 合并同一角色的可用状态，当前接口无法据此判断某一次请求选用了哪个出口。标为「可能共用出口」。地址本身不返回。没有匹配记录也不能推断电源、网络和机房相互独立。网关重启后需重新采集。
- `paths` 是两端约 20 秒一次的路由表观察。`direct` 为两端均直连，`B`、`D` 为共同观察到的中继，`absent` 为两边均未见路径。单边、冲突、相差超过 30 秒或距今达到 75 秒时返回 `unknown`。展示观察时间，不把它套在某次历史请求上。某条路径不可用不等于所有业务停止。
- `nodes[].state` 可为 `unregistered`（未登记回报公钥）、`unknown`（尚无回报）、`stale`（已过期）、`pending`（节点还在使用旧版）、`conflict`（节点见过更高版或同版不同内容）、`degraded`（已取到本版，连接不齐或状态未知）、`applied`（已持久化本版且必要连接均可见）。过期不显示历史通路为在线。`admissionPublishers` 保留原签发方 B。仅在 A 的受限进程与 D 的连接都有近期证据时增加 A。每台独立发布设备只有在 `running` 时才加入自己的 `F-…`，按 `publisherDevices.devices[].id` 查询名称。不要用数组长度推断主机数量或可退网。`standbyAdmission` 可省略，状态为 `running`、`pending`、`unreachable`、`blocked`、`expired` 或 `unknown`。这不证明已有设备重启后能加入、旧权限已撤或 A 整机离线仍有资格发布者。
- A 离线时用户展示与交互页不可用。节点仍在本机维护最后已保存的顺序，不因无法回报而断开原网。A 重启丢弃内存中的路由观察，直到各端重新签名回报。只有网络身份和应用权限仍在有效期内的请求才能继续。

### 保存与核对

例如读取到版本 3，要把 D 调为首选联系点，提交 `POST /api/network/failover` 和以下完整内容。

```json
{"revision":3,"primary":"D","standby":"B"}
```

需最近 5 分钟内完成本人验证。仅支持 B/D、D/B 两种组合。换序前须有至少两个不同节点的近期签名回报确认可达拟选首选入口。香港故障时无须等待香港本人或睡眠的 Mac。修改与注销串行核验。相同配置不增版，立刻重试同一笔变更返回相同版本。已被其他决定替代的旧请求不写入。成功返回完整状态。保存后可每 5 秒复查，显示各端尚待确认的数量。回退时用新版本再选原顺序。超时先读取当前状态。

`401` 要重新登录，`403` 核对同源请求和近期本人验证，`400` 核对字段及设备，`409` 刷新当前版本、检查新鲜的观察与版本冲突，`503` 保持原有连接，检查发布与存储。任何错误均不允许界面自行扩大权限或把未知显示为成功。

**优先级的实际作用。** 补齐缺失连接时按设定顺序调用原机 EasyTier，不等首选恢复就尝试备用。既有两个启动入口保持不变，两个联系点平时都保持连接。直连可用时保留直连，故障由 EasyTier 在已有路径间收敛。官方 2.6.4 的 connector 顺序无法为每个报文指定下一跳。仅调换顺序不会拆掉可用连接，也不保证立即改变当前路径。界面建议使用「首选联系点」「备用联系点」「两端观察到的路径」三个独立字段。

## 登记另一台发布设备

用户想让 MacBook 也能在 A、香港 B 离线时协助已有设备互相发现。用户展示与交互页提供发布设备名册，A 上的所有者接口只接收登记码和状态变更。每台设备保留自己的登记状态、报告与停发确认。网页联调由前端会话负责。正式启用的是当前常开 Mac。MacBook 的真实登记与凭据配发留待所有者指定设备。

| 所有者请求 | 请求体 | 返回 |
| --- | --- | --- |
| `POST /api/network/publishers` | `{}` | `revision` 与 `devices`。同一视图也见网络状态的 `publisherDevices` |
| `POST /api/network/publishers/enroll` | `{"revision":5,"name":"工作 MacBook","host":"personal","code":"设备本机产生的登记码"}` | 新条目为 `registered`，不自动启用 |
| `POST /api/network/publishers/decision` | `{"revision":6,"id":"从名册取得的设备 ID","action":"enable"}` | `action` 也支持 `pause` 和 `retire`。成功均返回更新后的完整名册 |

请求示例不含真实身份。两个写接口须由最近完成核验的所有者从同源会话调用。使用名册本身的 `revision` 作并发检查，独立于联系点顺序和成员名单。缺字段、重名以外的格式问题为 400，未登录 401，来源或近期核验失败 403。重复登记、同名、状态冲突和修订过时为 409，应重新获取名册后核实本次操作。名册异常为 503，其他网络信息仍可读。网络状态缺少 `publisherDevices` 表示名册不可用，不能推断为空。

- `host=Mac` 表示与现有普通成员 Mac 共用机器，只允许一条未退役记录。独立个人设备选 `personal`。名称最多 32 字，允许字母、汉字、数字、空格、点、下划线和短横线，首尾不留空格。登记码仅在设备本机产生，格式为 `cpub1-` 加两把公钥的无填充 Base64URL。不可输入密码、登录码或私钥。浏览器响应不回显登记码、内部地址、成员密钥、报告签名或签发材料。
- 设备条目有 `id/name/host/mode/revision/changedAtMs/state`，可附 `observedAtMs/generation/expiresAtMs`。条目修订是该设备最近一次决定，其他设备变更不会使它失效。`mode` 表示所有者决定。`registered` 经 `enable` 进入 `enabled`，`pause` 后为 `paused`，允许重新启用。`retire` 将未退役记录转为永久 `retired`，原登记码不可复用。当前实现有 16 个独立地址槽，含退役保留位。轮换到新设备需全新身份。
- `state` 表示实际确认。`pending` 等待配发或确认，`running` 表示最近 45 秒内当前设备已确认同一份有效签名名单、D 直连、连接器和运行时成员元数据。`stale` 代表失联，`unconfirmed` 代表无法核对版本或摘要，`disconnected` 为中继未就绪，`fault` 为本机异常，`blocked` 为名单被阻止，`stopped` 表示客户端已回报停止。停发后仍待确认时显示「已要求暂停，设备尚未确认」。退役后仍需判断停发确认和凭据回收。保留历史时间，禁止仅凭 `mode` 标在线或已撤权。
- 设备通过独立的 `POST /links/v1/publisher` 提交签名报告，绑定网关本次启动标识、修订、时间与名单摘要。设备接口拒绝浏览器会话和来源头。获批的设备只收到本机决定与公开签名名单。凭据按[运维入口](../operations/runbook.md#常开-mac-和发布设备名册)另行交付。状态仅证明协作客户端最近回报，不能证明远端业务已经通过或失窃设备已销毁秘密。
- 加入或退役前，分别解释[网络管理身份与业务权限](../architecture/system.md)和睡眠、注销影响。若设备还在离线使用旧名单，最晚在现有签名有效期结束后停止。紧急丢失需另行轮换原网凭据。

## 读取权限是否已经送达

用户查看 B 或 C 的权限时，所有者通过 `POST /api/network/status` 的 `readDelivery` 取得 A 最近一次核对的 B/observer → C 两项读取证据。B、C 的 `POST /api/network/removal-preview` 也返回该项。Mac 和 D 的预演不附加此范围。此接口只读，凭据、请求 ID、目标值、地址和签名材料不返回浏览器。

| 字段或状态 | 解释 |
| --- | --- |
| `observedAtMs`、`version`、`recipients` | A 核对本地投递记录的时间、设备名单版本，以及 B、C 对同一版本和完整摘要的确认。该时间不能表示节点在线 |
| `routeListed`、`deviceUntilMs` | 设备方向是否保留，以及名单和设备中最早到期时间 |
| `withdraw`、`windowConfirmed`、`windowUntilMs` | 业务撤销意图，C 是否确认了范围、请求和决定一致的最新尝试，以及该次确认的读取截止时间 |
| `confirmed` | 双端已接收，方向存在，业务确认有效。仅此状态返回 `validUntilMs`，取两类截止时间中较早者。目标每次调用仍独立验权 |
| `pending`、`expired` | 缺确认、部分撤销或期限已过。保留旧决定影响，不能宣称目标已执行撤销 |
| `withdrawn` | 双端确认不再包含该方向的名单，C 也确认撤销业务。仍应单独核对下一次拒绝、旧连接和退网 |
| `unknown` 或缺项 | 摘要不可用、格式异常、超过 40 秒或旧网关。忽略零值，不显示成功、已撤销或空权限 |

预演的摘要和有效期同时绑定本次送达证据。[执行和回退](../operations/runbook.md#只读授权送达摘要)由运维端负责。

## 用户想带走一台设备

按当前修订，提交 `POST /api/network/removal-preview` 与 `{"revision":3,"node":"B"}`。可查询 B、C、Mac、D。A 的管理接管不在本轮。只读响应给出 `node`、`revision`、`asOfMs`、`affected`、`blockers`、`unknown` 和 `canRemove`。涉及联系点时另给 `alternative`。`affected` 包括指名该设备、依赖它转发和暂时无法判定的链路。两组原因均为 `{"node":"B","reason":"..."}` 结构。

| 原因 | 提示 |
| --- | --- |
| `replace_contact` | 退出后失去一处冗余，先登记替代联系点 |
| `no_independent_publisher` | 缺少独立于 A、B 且当前已核实的资格发布者。检查设备是否唤醒、是否完成配发、名单是否一致 |
| `publisher_on_member` | 该成员还承担发布职责。先安排替代或暂停并取得设备确认，`node` 给出对应发布设备 ID |
| `publisher_relay_dependency` | 该发布设备依赖 D。退出前须验证其替代连接 |
| `active_peer_grant` | B 与 C 之间仍有已生效的读取授权 |
| `read_delivery_unknown`、`read_withdrawal_unconfirmed` | 缺送达摘要或尚无完整撤权回执，禁止把过期解释为已撤 |
| `sole_admission_publisher` | 该机是唯一登记的资格发布者，先核对备用资格和冷启动 |
| `no_alternate_link`、`alternate_link`、`cold_start_after_exit` | 备用连接未通、未证实或缺少退网后冷启动实测 |
| `member_confirmation` | 该机回报缺失、过期、冲突或尚未应用 |
| `accepted_work`、`verified_copies`、`replacement_capacity` | 在途任务、独立副本或替代容量待核对 |
| `admission_without_management_host` | A 与备用资格发布者共用主机，尚缺 A 和 B 同时退出后的资格证明 |
| `withdrawal_receipts` | 目标授权及网络退网回执待核对 |
| `shared_egress` | 当前可能与该节点共用出口，先核对独立恢复路径 |
| `resource_catalog`、`inventory_confirmation` | 资源目录不可用，或对应节点缺乏适用的签名报告 |
| `in_flight`、`unsettled_result` | 有已受理任务或结果未知，不能自动改派 |
| `owner_unconfirmed`、`provider_unconfirmed` | 缺少原提供者或替代者对资源版本的确认 |
| `no_independent_copy`、`no_approved_provider`、`capacity_exhausted` | 无独立副本、无符合条件的提供者、并发排空后备用容量不足 |
| `project_copy_unverified` | 当前项目只登记了工作位置。先核对独立副本、未提交内容与恢复能力 |

**预演时效和资源列表。** `evidenceId` 是本次目标、策略、网络观察和采信的资源报告的 SHA-256。`validUntilMs` 最长 30 秒，有证据先过期时取更早的时间。过期、版本或证据摘要变化须重读，旧预演不能提交或锁住容量。`catalogGeneration` 是资源目录版本，纯转发 D 不需要业务目录。`tasks` 中每项为 `{"node":"C","task":"job1","state":"accepted"}`，`unsettled` 表示结果待核。未提供有效报告时，空列表不能解释成任务为零。

`resources` 的每项有 `id`、`owner`、`reason`，有合格替代者时给 `alternate`。`named_endpoint_lost` 表示指名读取会随目标消失。`copy_verified` 表示另一故障域报告已核验目录指定的同一摘要。`replacement_candidate` 仅表示本次模拟可分配。替代者须在目录允许范围内。每项服务占用一个名额，正在排空的机器一起计算，已分出的名额不得再次使用。目录中同组或近期共用出口的设备视为一个故障域，签名仍按原目录校验。其余阻塞与未知原因见上表。未登记的工作、完整备份和实际预约仍需独立核对。

[现行网关](../delivery/results.md#退网预演与独立出口)还会检查已登记的资源和签名报告。`canRemove` 始终为 `false`，没有提交按钮或可执行凭证。预览不发任务，不停止服务，不触发排空、授权或退网。准备下一步时按[成员移除方案](member-lifecycle.md#计划退网的提交条件)重新核实所有阻塞和未知项。

### 复核刚才的预演

所有者看完结果后，从用户展示与交互页再次核对同一台机器。web11 的预演返回 `reviewId` 和 `rechecked=false`。用同一所有者会话提交 `POST /api/network/removal-review`，请求体只含原 `revision`、`node` 和 24 字符的原 `reviewId`。完整流程见[检查程序](../../deploy/web/check_links.py)与[实测](../delivery/results.md#web11-正式复核和只读回归)。

- A 重新读取当前证据。通过时返回 `rechecked=true`、同一 `evidenceId`，`validUntilMs` 不超过原期限。`canRemove` 仍为 `false`。
- 无效参数返回 400。策略、样本、授权或任务证据变化，原观察过期、时间倒退、找不到同一所有者的预演时返回 409。标记旧结果已失效，重新读取网络状态和预演。网关内存只留最近 64 次预演，重启即清空，不存储授权凭证。
- `nextAction` 给一项优先核对建议。`verify_project_copy` 先查项目副本，`wait_for_receipts` 等在途任务，`reconcile_results` 按原 ID 核对未知结果，`refresh_evidence` 更新观察。仍展示全部 `blockers` 和 `unknown`。
- `executors` 只列签名有效的执行器报告，包括 `node`、`observedAtMs`、`draining`、`freeSlots`、`accepted` 和 `unsettled` 计数，可含 `stage` 和 `change`。缺报告时不得推断没有任务。仅在[固定样本交接](member-lifecycle.md#固定预览任务的交接)中，原端停用和合格接收端激活的两份报告同代、同变更、同范围、同清单且故障域独立，`resources` 才可能返回 `handoff_confirmed`。这项结果仅覆盖该预览服务。

## 节点与 A 的边界

[节点程序](../../deploy/web/cmd/clusterpilot-links/main.go)使用单独生成的 Ed25519 身份向固定 HTTPS 域名取启动标识并发送签名回报。A 的联系点模块保存四个回报公钥、最多 32 份策略记录和内存中的最新观察。B 的短期签名摘要另存于本机运行目录供资格发布监控独立复核。资源目录和报告走[独立管理通道](../operations/runbook.md#退网预演目录与签名报告)。回报绑定节点、网关本次启动标识、采样时间、版本、两条连接与邻居路径。拒绝旧启动标识、签名不符、时间倒退、超过 20 秒或领先超过 5 秒的回报。节点只接受同版同值或更高版，先写盘同步，再按新版核对本机并回执。恢复旧磁盘须从独立记录核实最高版本。

[网关](../../deploy/web/network.go)不会把浏览器请求、管理凭据或地址透传给节点。Linux 由[本地助手](../../deploy/web/cmd/clusterpilot-links/local.go)读取内核提供的进程身份，只受理本机专用动态用户的固定请求。该助手只可访问回环地址。Mac 使用现有用户权限。连接程序只能按预置目录补充缺失项，遇到未知连接、本机地址不符或清单歧义时停止修改。不会主动移除旧连接，也不变更 EasyTier 身份、允许来源、业务凭据或设备签发库。
