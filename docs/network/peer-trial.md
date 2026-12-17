# 节点互调试点

本页给接手实现的开发 Agent。用户先批准 B 上的一个 Agent 读取 C 的主机名。B 发起，C 验权和执行，两端对账。A 管理授权，恢复后提供查询记录。下文是实施建议。[正式部署](../operations/runbook.md#常驻中继和调用端恢复) 已支持主机名及资源读取。正式网已有受限转发和单条链路切换的证据。成员信任变更、整机退出与任务交接继续用隔离环境验证。范围见 [MVP 方案](../delivery/mvp.md)，权限决定见 [系统组织结构](../architecture/system.md)。

维护网络层先读[网络管理、入网和广播](network-layer.md)。下文 A 负责批准的步骤适用于旧部署、原试点和单签对照。新增多管理机回归使用独立的临时设备，旧版文件不得混用。

## 一次跑完本地回归

准备下节工具链，执行 `npm ci --prefix pi --ignore-scripts` 与 `npm ci --prefix ui --ignore-scripts`。本机需要 OpenSSL 与 Chrome。Playwright 由 UI 的开发依赖锁定，检查程序从项目目录加载。运行 [本地检查程序](../../scripts/check_local.sh) 时从仓库根目录执行 `bash scripts/check_local.sh`。默认检查 Go 竞态、Rust、页面、对账和双提供者交接。它也会构建独立域名入口，使用临时 HTTPS 服务和虚拟认证器做 [网页登录回归](../operations/runbook.md#域名入口的构建与复查)。它会编译本地预览和试验版本。设置 `EASYTIER_BIN` 后用 `bash scripts/check_local.sh --mesh` 补测官方组网进程的回环互联、签名清单、来源退出与逐台退网。试验二进制默认存入 `node-rs/target/trials`，可以用 `CP_TEST_BUILD_DIR` 选择独立构建目录。该入口不执行 SSH、不更改正式机器、不调用模型。异地试验须单独启动。

## 单独验证后端和网络

管理 Mac 或普通开发机使用[下节工具链](#运行本地验证)、OpenSSL 和官方 EasyTier 2.6.4。Go 的[慢请求测试](../../timeout_test.go)会用 Node.js 加载 Pi 查询工具。[任务交接](../../tests/preview_handoff.py)通过页面打包程序生成临时预览输入。干净目录需按两个锁文件安装依赖，包括开发依赖。无需浏览器或模型。

```sh
npm ci --prefix pi --ignore-scripts
npm ci --prefix ui --ignore-scripts
EASYTIER_BIN=/绝对路径/组网程序目录 bash scripts/check_local.sh --network
```

包括[管理机轮换](../../tests/network_managers.py)与[成员互调基本模式](../../tests/easytier_network.py)、Rust 格式与测试、Go 竞态及网关测试、脚本单测、签发续期、来源退出、换路、业务撤权、冷启动和热连接演练。[预览任务](../../tests/preview_job.py)在临时目录另建 JS 产物与节点返回的文件逐字节比较，不依赖工作区先前的 `ui/preview.html`。本命令的组网进程限定在本机回环上，使用临时身份。不会上传代码或变更正式机器。`--mesh` 仍保留完整页面回归和冷启动验收。

- [多管理机独立回归](network-layer.md#本地复现与实现入口)另测发布者运行状态和经 EasyTier 补齐版本、按已存候选换路。Linux 的[真实 TUN 试验](#运行隔离-easytier-试验)另行启动。两者均有 `--network` 未覆盖的检查。
- [续期回归](../../tests/admission_renewal.py)使用临时签名库签发已满一天、仍有效的决定，检查续期、成员期限、时钟、拒绝回退和重启。系统时钟与真实服务保持不变。
- [分步退网](../../tests/easytier_retirement.py)默认让 Mac 与对照设备 Peer 经 B 读取 C，试验 A 签署业务撤权，先核对 C 的拒绝，再让 B 和独立 E 都切换到撤回 Mac 的版本。分别经 B 和纯转发 D 冷启动，保留原设备凭据与审计。`--warm` 保持 D、C 和 Peer 的组网进程在线，先观察旧连接，再单独重启已撤设备。该模式要求业务撤权有效、对照组继续成功。网络可见性单独记录，不能根据脚本退出码宣布已永久退网。判据和限制看[结果页](../delivery/results.md#分步撤权与旧身份返回)。
- 跨地域试验单独批准后才执行。[试验程序](../../tests/region_shared.py)的 `--publisher-on-a` 把受限试验进程放在 A。`--pair` 另开只属于 Mac 与 C 的一次性网络，D 仅转发，不运行试验 B 或 E。二者互斥。既有生产凭据不进入试验。`--pair` 需要一台不经香港出口的设备才能验证物理独立性。各次恢复窗口 75 秒，要求新请求和两端审计。详见[异地结果](../delivery/results.md#无资格发布者的双节点试验)。

## 核对新设备的批准和回执

用户要加一台新服务器时，A 上的专用签名方为单台普通成员准备候选，所有者在 A 核对内容并批准，设备拉取并回报已保存的版本。**本节只对照名册**。当前不签发 EasyTier 资格、不更新联系点或服务位置、不授予业务动作。正式部署未启用。开发 Agent 从 `deploy/web` 运行 `go test -race -count=1 -v -run Roster ./...`，复现[本轮记录](../delivery/results.md#审批和设备保存名册)。测试使用临时目录和回环 HTTPS 服务，不依赖旧试点。

| 环节 | 接手时核对的输入和结果 |
| --- | --- |
| 初始信任 | 只在隔离的签名目录使用[签名命令](../../deploy/web/cmd/clusterpilot-links/roster.go) `roster-bootstrap`。标准输入为规范编码的 [Roster](../../deploy/web/mesh/roster.go)，包含网络 ID、第 1 版部署和各成员的独立回报公钥。输出签名的基线，另生成 `roster-pin.json` 和初始 `roster-state.json`。签名私钥只留在签名账户。初始文件不覆盖已有部署 |
| 一次提案 | 专用签名方以已批准的签名版作为标准输入，`roster-propose` 依次接收新 ID、故障域、设备回报公钥。只允许追加一个第 1 代普通成员。新机必须持有对应的私钥。旧名册、同版冲突、重复身份、移动联系点或更换已有设备的公钥均不得借此生效 |
| A 上的文件 | [网关](../../deploy/web/main.go)从 `/etc/clusterpilot/roster-pin.json` 核对网络、管理节点和签名公钥。可写的 `/var/lib/clusterpilot-web/roster-state.json` 只供服务账户读写，包含已批名单、审批记录和设备回执。候选只从 `/etc/clusterpilot/roster-next.signed` 读取。无配置时对照功能停用。文件缺失或损坏时先核实最后版本，禁止重新初始化覆盖 |
| 所有者核对 | 从用户展示与交互页的同源登录会话向 `/api/network/roster` 提交空 JSON 对象。核对 `comparisonOnly`、当前 `mark`、候选设备 ID、故障域、公钥指纹及候选摘要。只有最近通过再次验证的所有者能向 `/api/network/roster/approve` 提交当前 `revision` 和候选 `digest`。重复提交相同决定不新增成员。遇到 409 刷新后重新核对。前端会话负责页面接入 |
| 设备接收 | [设备命令](../../deploy/web/cmd/clusterpilot-links/roster.go)在独立私有目录使用本地 `report.seed` 和预置的 `roster-pin.json`。`roster-prepare` 接收设备 ID 和代次，仅首次创建空状态。`roster-sync` 通过固定 HTTPS 入口取得挑战并提交签名回报，核对网络、签名、自己的 ID、代次和公钥。保存后才用新挑战确认。`roster-local` 仅本地读取。测试用注入的本机服务，勿把真实线上入口当测试服务 |
| 核对结果 | `savedGeneration` 和 `savedAtMs` 只描述该成员对某一版的保存证明。未回报或版本落后要单列。A 离线期间新批准暂停，现有成员独立运行。完整恢复旧磁盘、重装、改变已有角色或丢失本地记录时需要独立核对身份和版本。将[私网确认](#换一批设备验证恢复)及服务回执作为不同证据 |

[网关测试](../../deploy/web/roster_test.go)覆盖旧端缺席、登录权限、部署变化、并发重复提交、未收到回执、重新启动和设备磁盘写入失败。[设备测试](../../deploy/web/cmd/clusterpilot-links/roster_test.go)复验首次登记、重复同步和离线读回。这组单签试验保留作对照。新版的换址、重装和角色切换按[多管理机验证](network-layer.md#本地复现与实现入口)复现，跨机的受控引导仍待验证。

## 换一批设备验证恢复

用户要求任何一台普通机器均可加入、替换或退出。先做[名册与签名回报测试](../../deploy/web/mesh/topology_test.go)，再做[随机设备试验](../../tests/easytier_rotation.py)。均不需要正式身份。前者验证控制端判断，后者运行独立的组网进程、Rust `clusterpilot controller` 与 Rust 目标。两套证据不能合并成「正式动态接入已上线」。

1. 在仓库根目录运行 `(cd deploy/web && go test -race -count=1 ./...)`。检查相同版本重复、同版冲突、旧代次、替换与退出、转发角色和目录校验。v1 回报保持原格式。正式发布前还需在受控环境核对新版名单签发、落盘、重启和回滚。
2. [单独网络回归](#单独验证后端和网络)已包含预先批准和运行中追加名单两种试验。单跑时按[隔离试验](#运行隔离-easytier-试验)准备 `EASYTIER_BIN`、`CP_CONTROLLER`、`CP_RUST_NODE` 和 `CP_MEMBERSHIP`，使用当前工作区构建。执行 `python3 -B tests/easytier_rotation.py`，再运行 `python3 -B tests/easytier_rotation.py --reuse-idle` 核对默认连接行为。
3. 每轮重新生成八个设备 ID，角色与地址顺序独立。签发方预先批准两对成员后退出。第一对经原联系点读取，第二对晚到并只接独立中继，另有独立资格发布者。第二对持续读取时，先撤原联系点，再分别重启第一对目标和来源的组网进程。检查两端路径、纯转发角色、两份日志和新样本。应用进程保留，不能把结果写成整机重启。
4. 试验每步从停止进程到取得新回执最多 45 秒。对照请求沿用 M1 的最大间隔 1.25 秒和 p95 600 毫秒。启用选项的一轮要求五次检查全部首读成功。对照模式记录额外尝试、失败阶段和新请求编号，不预测必须失败。此处连续发出的是独立只读采样，不能照搬给受理状态未知的任务。

**运行中批准。** 再执行 `python3 -B tests/easytier_rotation.py --live-enrollment`。此模式先只批准第一对成员，取到新结果后，在持续读取期间加入另两台设备。第二个发布者加载第 2 版、重复加载同版并拒绝旧版。核对原发布者仍报落后，再停签发方和原发布者，执行换路与重启，最后给原发布者应用已签发的第 2 版，核对二者一致。第二对使用独立的临时服务授权。所有进程都在本机，原网管理机没有参与。见[运行中新增成员](../delivery/results.md#运行中新增成员)。

**同一批身份试验。** 单独运行 `python3 -B tests/easytier_rotation.py --owner-enrollment`。在原有流量持续期间，测试助手只把临时网络名和八个随机 ID 交给[网关隔离测试](../../deploy/web/roster_test.go)。等待两次审批和四份设备保存回执，核对网络名和新增的两个 ID，才继续签发临时网络名单。第二对经中继互见后，先核对双方记录的 `forbidden` 和无采样，再单独改变目标的临时服务权限，确认本机 TLS 就绪后只发一次业务读取。最后继续失去联系点和两端重启的检查。见[五轮结果](../delivery/results.md#同一批设备的加入和服务授权)。此脚本只用于本机测试。跨系统的同名 ID 不能替代真机公钥和引导回执。

**更换承担网络职责的机器。** `--network` 已包含此项，也可用同一工具链单跑 `python3 -B tests/easytier_replacement.py`。它使用七个随机 ID，先在原转发路径上更换已单独批准的资格发布者，再加入一个从未配置过的转发进程。核对连接建立后撤下原转发进程，仅使用新地址重启发布者和两个成员。旧入口再上线时，检查当前连接和业务回执。只剩旧入口时必须报告本次不可达。恢复新中继后核对无迟到执行。每步预算 45 秒。该独立测试显式提供本机新地址，尚未接到正式自动下发。见[分开替换两种网络角色](../delivery/results.md#分开替换两种网络角色)。

**本地连接选项。** [Rust 调用端](../../node-rs/src/network/endpoint.rs)默认可复用同一端点、同一身份且空闲不到 30 秒的就绪连接。仅在单个目标设置 `discard_idle_before_read=true` 才强制主机名、容量和项目读取重新建连，发出 `Connection: close`，已有请求继续。为限制本机转发等待释放的套接字，这一模式下对明确回环地址的读取由同一个控制器进程共享每秒 48 次握手的滑动窗口，含额外握手。等待计入原时限。其他进程各自独立，不能据此推算设备总并发。默认复用、DNS、原生私网和写入不受此限。强制新连会增加往返和尾部延迟，不能修复缺失路由或身份。现网未启用。

## 用已签名名册核对运行时路径

这项只读试验验证每台临时成员报告的路径是否与另一端一致。它使用本地隔离名册、各成员自己的报告密钥和 EasyTier 回环网络，不签发正式 EasyTier 资格、不开放端口，也不发业务请求。

```sh
EASYTIER_BIN=/绝对路径/easytier-2.6.4 bash scripts/check_network_paths.sh
```

脚本随机生成成员 ID 和端口。它依次验证两端直连、同地址进程重启、地址变化期间旧地址表被拒、两端更新后重新匹配、切换到备用普通成员联系点，以及来源和目标分别冷启动。停止所有联系路径后，邻居表和路由表都无目标路径，双方只报告 absent。若只有单端有路由、存在冲突或采样期间实例重启，则保留 unknown。

每台设备需要预先配置私有 roster-observer.json，包括本地名册摘要、本机 EasyTier 实例标识、RPC 端口、地址映射和连接入口。roster-inspect 从本机邻居和路由表签署一份限时结果。另一台设备用 roster-compare 本地重新采样后验证对端签名、代次、运行 Peer ID、路径类型及时间。输出不含地址、公钥或连接入口。易变的网络地址仅作本机查找，不能替代成员身份。

当前需要人工准备两端观察文件并交换签名结果。试验中的备用联系点是普通成员，不覆盖专用纯转发角色。该试验也没有把 EasyTier 凭据签发与名册批准接到同一身份流程。它不替代随机成员的正式资格接入、纯转发器替换或 P7 正式冷启动。

## 运行本地验证

在仓库根目录执行。全套回归需要 Go 1.26 及以上（根模块单独运行可用 Go 1.22）、Rust 1.89 及以上、Node.js 22.18 及以上（直接加载 TypeScript）、Python 3.9 及以上。单跑 [跨语言互调](../../peer_test.go) 只依赖 Go 与 Cargo，无需线上凭据。测试启动独立 Go/Rust 进程，仅监听回环地址。测试目标使用保留的 `.invalid` 域名与显式本机映射，TLS 仍校验域名。普通 `go test ./...` 不会隐式下载 Rust 依赖。

```sh
go test -tags peer -count=1 -v -run '^TestPeerContract$' .
npm ci --prefix pi --ignore-scripts
go test -race -tags peer -count=1 -v ./...
go vet -tags peer ./...
```

第二条命令为 [慢请求测试](../../timeout_test.go) 准备 Pi 扩展使用的 TypeBox。全量测试通过网页处理器和 Pi 工具同时执行成功、超时、恢复三组请求。工具注册使用本地测试入口，不访问管理 Pi 的模型或真实会话。

## Rust 调用端与 Rust 目标端的主验收

本轮 P1 以 Rust → Rust 为主路径，旧 Go 调用端只作兼容性对照。用 Rust `clusterpilot` 作为来源侧 controller、`clusterpilot-node` 作为目标服务，运行真实 EasyTier 隔离进程和临时身份，不启动 A。先执行一次授权的主机名读取，再换成未授权主体确认目标拒绝；重启来源和目标后用新请求编号再读。要求双方日志中的请求编号相同、目标采样时间一致，且拒绝用例不产生目标读取。

```sh
cargo build --locked --manifest-path node-rs/Cargo.toml --bin clusterpilot --bin clusterpilot-node
EASYTIER_BIN=/absolute/path/to/easytier \
  CP_CONTROLLER="$PWD/node-rs/target/debug/clusterpilot" \
  CP_RUST_NODE="$PWD/node-rs/target/debug/clusterpilot-node" \
  python3 -B tests/easytier_lab.py explicit
```

此命令覆盖 Rust 来源服务、Rust 目标和实际 EasyTier 进程。更大范围的登录、资源权限、网络管理、设备退出与任务交接由 `bash scripts/check_local.sh --network` 覆盖。Rust 迁移记录见[当前结果](../delivery/results.md#rust-迁移当前进展)。

## Go 调用端兼容性对照

保留 [旧互调测试](../../peer_test.go) 与 [Go 集成测试](../../service_test.go) 作行为基线。用两个临时目录和不同身份模拟 B、C，只启动 B 的旧 Go 本地调用服务和 C 的 [Rust HTTPS 节点服务](../../node-rs/src/main.rs)，全程不启动 A。B 以稳定节点 ID 查找 C 的测试地址。让 C 返回本机主机名、采样时间和请求 ID，断言 B、C 的记录能以同一 ID 对齐。再换成 B 上另一名已识别但未获授权的 Agent，确认 C 拒绝且未读取主机名。这组对照不能替代上一节的 Rust → Rust 验收。

接着分别重启 B、C，用新请求 ID 再查。测试必须从持久化的服务位置、身份和授权启动，不能依赖前一次连接、进程内缓存或 A 的在线答复。回环测试只证明程序边界，网络路径由后续真机试验判定。

### 旧 Go 调用端的历史实现说明

下表保留旧 Go 路径的实现位置，供兼容核对。当前 Rust 实现入口与切换状态见[Rust 架构迁移](../architecture/go-rust.md)。

| 改动位置 | 复用内容 | 首次需要补齐的行为 |
| --- | --- | --- |
| [主服务配置](../../main.go) | 已有按名称选择 HTTPS 目标和校验服务端身份的逻辑 | 在 B 上配置仅供本机使用的调用入口，保存获准服务的位置和信任信息。试点先在 B 本地维护 C 的私网名与地址映射，继续按私网名校验目标身份 |
| [Go 调用端](../../service.go) 与 [Rust 目标端](../../node-rs/src/main.rs) | B 本地沿用 `GET /v1/nodes` 和 `GET /v1/nodes/{node}/hostname`，C 沿用 `GET /v1/hostname` | C 可以识别来自 B 的不同主体，在本机校验读取主机名的权限。保留 A 的旧调用路径和拒绝用例 |
| [操作记录](../../journal.go) | 采样时间、请求 ID 和本地持久化 | 区分来源、已认证主体、目标、动作、授权版本、调用结果与记录方。按主体、目标和动作读取最近结果，防止串用历史 |
| [Pi 扩展](../../pi/clusterpilot.ts) | 现有两个查询工具已访问本机服务 | 从 B 上的实际 Agent 发起，使用 B 自己的身份和独立可用的模型入口。B 无需部署引导工具 |
| [页面服务](../../ui/server.py) | 已有设备目录和 A 的邻居快照 | 汇总两端回传的记录，单独保存路径观察的来源和时间，按 [页面设计](../frontend/user-experience.md) 呈现 |

**先分清拒绝发生在哪。** Go 调用端已有来源标记、本地私网地址映射和按 Agent 选择目标身份的代码。Rust 节点已有多主体读取规则。构造一组由 B 本地拒绝的用例，再构造 B 本地允许、C 本地拒绝的用例。两组分别核对 C 是否收到了请求和是否读取了主机名。旧 A 身份兼容性另测。

**身份方案建议。** 先为试点中的每个「来源节点、Agent、目标服务」组合配置独立调用身份。由来源本地服务依据已认证的 Agent 选择对应身份，目标服务在本地映射成获批主体和动作。仅受控服务接触调用凭据，避免复用 A 的服务凭据或信任请求里自报的 Agent 名。单独保留旧 A 入口的兼容配置。规模扩大时再比较独立客户端证书和其他可验证身份方案。

**先用固定配置。** 管理员把同一授权版本交付给 B、C，目标端生效才算获得授权。服务位置只用于寻址，不能覆盖目标本地权限。跨节点自动分发、成员变更和轮换在协议稳定后补齐。首次试点只做单一只读动作，无需为每对机器建立专用隧道。

Rust 目标将当前服务授权的版本和摘要保存在审计旁的 `.policy` 文件，重启时拒绝更低版本、同版不同内容和无版本降级。更改规则或服务凭据时递增版本。升级、备份和恢复保持这份本地状态，不能用旧备份替换。验证范围和回退步骤见 [Rust 迁移路线](../architecture/go-rust.md#在隔离环境走完一次替换)。

**失败必须能解释。** 分开报告名称无法解析、服务身份校验失败、调用未授权、超时未收到回复和目标执行错误。超时只说明本次未收到有效结果。给主服务写入审计和返回响应留出余量，外层调用再留余量，见 [慢响应验证](../delivery/archive-trials.md#慢响应与页面复查)。

## 验证香港本地动作选择

用户希望「在 B 问一下 C 还有多少可用内存」。试验身份固定为 B/observer，目标固定为 C。[选择程序](../../scripts/observer.py) 只输出动作和耗时，执行阶段检查操作者预先允许的动作与本机服务返回的实际授权。工具仅能选择读取主机名、读取容量或拒绝。小模型可能误分类，不参与授予权限，不接受路径或任意命令。正式机器没有部署常驻推理。

复现时先核对 [实测模型、工具和资源边界](../delivery/archive-releases.md#香港本地模型与独立调用)。在 B 的专用临时目录 `/opt/受控目录` 放置已核验的 llama-cli、必要运行库、qwen.gguf、observer.py 与 [observer.sh](../../deploy/peer/observer.sh)。全部由 root 持有，普通用户只读，程序可执行。进入该目录，以 `printf '%s\n' '东京节点还有多少可用内存？' | bash observer.sh plan` 先核对建议。再按批准范围把 plan 换成 resources 或 hostname。both 仅适用于两项都已获准的试验。未同意的动作停止。模型与执行阶段使用不同的临时身份，模型无网络和服务凭据。执行进程仅访问 B 的本机 7416，默认只显示脱敏回执。完成后核对两端记录并清理这次的专用临时目录。

## 离线核对两端已发生的调用

用户提出「A 离线时 B 做了什么」时，管理员通过受信任的管理通道收取两端脱敏条目，用[对账程序](../../scripts/peer_report.py)核对同一请求的主体、动作、结果、采样时间和主机名或容量摘要。工具不会重新派发。下面第一条也支持已经获准在同一受限目录处理的两份原始日志。

```sh
python3 -B scripts/peer_report.py B C /absolute/path/to/b.jsonl /absolute/path/to/c.jsonl
python3 -B -m unittest discover -s scripts
```

分机操作时，B 执行 `python3 -B peer_report.py B C /var/lib/clusterpilot-peer/audit.jsonl --role source`，C 执行 `python3 -B peer_report.py B C /var/lib/clusterpilot-member-node/audit.jsonl --role target`。将每个输出流分别从管理连接交给 A，执行 `python3 -B peer_report.py B C - --role source --ledger /var/lib/clusterpilot-receipts/BC.sqlite3` 或对应的 `target`。只查看时去掉 `- --role source`。脚本在三机的 `20261213-r4` 目录。A 和 B 更新调用端至 [r6](../delivery/results.md#r6-调用端恢复与正式确认) 后仍保留该目录。两侧导入完成后在 A 的 `/opt/clusterpilot-releases/20261213-evidence1` 运行 `python3 -IB current_receipts.py publish`，按[版本说明](../operations/runbook.md#核对并发布两端回执)检查现行网关，核对用户展示与交互页仅显示获准的摘要。

`expired_at_target` 是来源未收到结果、目标确认过期且无采样。`sample_not_received` 是来源未收到结果、目标存在成功采样，不能单凭这个状态推断执行先后。缺少目标记录仍是 `target_missing`。三者均不作为两端成功。来源未收到结果、目标有对应拒绝且双方无采样时，保留 `different_outcomes`，另附 `detail=refusal_not_received` 和目标时间，见[复现记录](../delivery/results.md#拒绝回执未到达)。

SQLite 保留两端不同条目，按请求 ID 核对。缺端、同侧冲突、采样不一致或结果不一致应保留待查。已验证的目标策略版本来自目标记录。导出摘要可用于关联，仍属受限数据，不能公开。导入必须核验来源，工具自身不认证交付者。当前由管理连接按需收集，尚无持续自动汇总。

## 运行隔离 EasyTier 试验

[试验脚本](../../tests/easytier_lab.py) 以多个普通用户进程模拟 B、C、Mac、D。它只使用回环监听和临时身份。使用 EasyTier 2.6.4 的 `easytier-core` 与 `easytier-cli`。Rust 验收时，`CP_CONTROLLER` 指向 `node-rs` 的 Rust `clusterpilot`，`CP_RUST_NODE` 指向 Rust `clusterpilot-node`。需要 Rust 网络管理 CLI 的回归还要设置 `CP_NETWORK` 为 Rust `clusterpilot-network`。这些变量不应指向旧 Go 可执行文件。

```sh
cargo build --locked --manifest-path node-rs/Cargo.toml --bins
EASYTIER_BIN=/absolute/path/to/easytier \
  CP_CONTROLLER="$PWD/node-rs/target/debug/clusterpilot" \
  CP_RUST_NODE="$PWD/node-rs/target/debug/clusterpilot-node" \
  python3 -B tests/easytier_lab.py explicit
```

最后一个参数可换成 `relay`、`issuer`、`issuer-snapshot` 或 `direct`，分别测试中继移除、原凭证冷启动、备用点在公钥快照下冷启动与撤权、单机自动直连。`direct` 的已知边界见 [本机证据](../delivery/archive-trials.md#本机-easytier-隔离试验)，不纳入默认测试通过要求。每次保留输出中的试验阶段、耗时和请求 ID。正式网络的配置和真实凭据交付保持独立。

验证真实 TUN、不同底层地址和热切换时，在独立的 Linux 测试虚拟机中准备 `ip`、`nft`、`openssl`、Python 3.12 或更新版本和 `ss`。确保可创建网络命名空间且有 `/dev/net/tun`。将相应架构的 EasyTier 二进制、Rust 控制器/节点程序和试验脚本交付到虚拟机。`easytier_linux_lab.py` 在显式提供 `CP_RUST_NODE` 时使用 Rust 目标；省略它才会进入旧 Go 目标兼容测试。只在临时命名空间内设置规则，不使用默认路由或外部发现。

```sh
sudo env EASYTIER_BIN=/absolute/path/to/easytier \
  CP_CONTROLLER=/absolute/path/to/clusterpilot \
  CP_RUST_NODE=/absolute/path/to/clusterpilot-node \
  python3 -B tests/easytier_linux_lab.py
```

为核对 Rust 行为，显式设置 `CP_RUST_NODE`，不要使用旧 Go 兼容目标。结果记入 [Linux 证据](../delivery/archive-trials.md#linux-隔离网络直连与中继)。此试验不包含跨公网 NAT 打洞。

验证[多管理机与退网](network-layer.md)时，使用同一类**独立且可销毁的 Linux 虚拟机**。不要在正式机上运行。把 [network_linux.py](../../tests/network_linux.py)、[network_managers.py](../../tests/network_managers.py)、[easytier_lab.py](../../tests/easytier_lab.py)、[easytier_linux_lab.py](../../tests/easytier_linux_lab.py)、[easytier_shared.py](../../tests/easytier_shared.py) 和 [easytier_membership.py](../../tests/easytier_membership.py) 放在同一个 `tests` 目录。构建与虚拟机架构匹配的 Rust 控制器、节点、网络管理和连接 CLI。`network_linux.py` 需要 `CP_CONTROLLER`、`CP_RUST_NODE`、`CP_NETWORK` 和 `CP_LINKS` 四个 Rust 二进制路径。

```sh
cargo build --locked --manifest-path node-rs/Cargo.toml --bins
cargo build --locked --manifest-path web-rs/Cargo.toml --bin clusterpilot-links
sudo env CP_LAB_TCG=1 EASYTIER_BIN=/absolute/path/to/easytier \
  CP_CONTROLLER=/absolute/path/to/clusterpilot \
  CP_RUST_NODE=/absolute/path/to/clusterpilot-node \
  CP_NETWORK=/absolute/path/to/clusterpilot-network \
  CP_LINKS=/absolute/path/to/clusterpilot-links \
  python3 -B tests/network_linux.py --follow
```

该试验临时建立十个命名空间，先确认管理机分区和换届，再让新设备离线错过撤销。只在测试目标的 `cplab0` 设置限时来源地址过滤，结束销毁命名空间。保存每次冷启动结果、旧地址出现次数、丢弃包计数、对照读数和过期后复测。**脚本跑完不表示旧路由即时消失。** 需检查输出中的 `immediate transport withdrawal` 和[实测结果](../delivery/results.md#rust-迁移当前进展)，另查旧会话是否终止。

`CP_LAB_TCG=1` 只用于在 QEMU TCG 下运行的 x86_64 guest。该模式延长试验发布计划和常驻管理身份的有效期，并放宽模拟环境的路径恢复等待；待撤销访客仍使用 600 秒凭据，以便实际走过到期检查。控制读取的 P95、最大间隔及路径恢复耗时在此模式下只作诊断，不作为性能通过条件。原生 Linux 验收必须省略 `CP_LAB_TCG`，使用原有时限和延迟预算。

该试验可用默认模式、`--warm` 或 `--follow`。`--warm` 在撤销前建立两条合成 TCP 连接，核对名单保存后和目标应用过滤后的区别。`--follow` 由目标端只读取本机已验签的名单，自主跟进一次变更并回读内核地址集合。暖态模式验证旧合成连接不能继续送入数据、无关连接仍可通信。它不证明任意应用套接字关闭，也不应将测试脚本部署为正式防火墙服务。

双 NAT 试验需将 [NAT 脚本](../../tests/easytier_nat_lab.py) 一同放在上述两个脚本旁边。测试在独立命名空间内启用两个网关和本地 STUN，不依赖外部服务器。默认用按地址过滤的网关，另有 `port-filter` 和 `port-filter-drop` 两种按端口过滤的条件。若在观察窗口内无法直连，脚本会再次核对经 B 查询并以非零状态退出，注意将中继结果与直连超时分开记录。参考 [双 NAT 的记录](../delivery/archive-trials.md#两个独立-nat-下的-udp-打洞)。

```sh
sudo env EASYTIER_BIN=/absolute/path/to/easytier CP_CONTROLLER=/absolute/path/to/clusterpilot \
  CP_RUST_NODE=/absolute/path/to/clusterpilot-node python3 -B tests/easytier_nat_lab.py --mode port-filter-drop
```

长任务演练需要单独启用 Rust 的 `lab-tasks` 特性。它只允许回环监听、固定六步计算和按测试身份读取结果。正式构建保持默认配置，无此工具。运行 `job` 时额外用 `CP_RUST_NODE` 指向该测试构建。

```sh
cargo build --locked --manifest-path node-rs/Cargo.toml --features lab-tasks --target-dir /absolute/path/to/test-output
EASYTIER_BIN=/absolute/path/to/easytier CP_CONTROLLER=/absolute/path/to/clusterpilot \
  CP_RUST_NODE=/absolute/path/to/test-output/debug/clusterpilot-node python3 -B tests/easytier_lab.py job
```

使用同一套测试构建运行 [逐台演练](../../tests/easytier_removal.py)。把最后的 `tests/easytier_lab.py job` 换成 `tests/easytier_removal.py`。可用 `--member C` 单测一名成员的计划退出与突然失联。脚本在一个临时私网中运行 Mac → C、D → B 和空闲 Peer。轮流将每个成员排空后退出和突然停掉，每次保留独立对照。预算与结果见[五角色逐台退出](../delivery/results.md#m1-逐台退出)。单目标版本回退由上文 `TestPeerContract` 的 `legacy_A` 子用例验证。

## 签名成员清单与受控冷启动

当用户批准保留或撤销成员时，A 的管理发布过程使用 [Rust 工具](../../node-rs/src/bin/clusterpilot-membership.rs) 签署一份全量清单。专用联系点预先固定 A 的签名公钥和网络名，自持 EasyTier 网络管理身份。**保留官方 EasyTier。** 联系点有网络管理权限，不应随便由普通成员承担。现网原设备凭证库不可直接同步。本节是隔离验证路径，[验收证据](../delivery/archive-releases.md#2026-12-13-双联系点签名发布) 另列。

1. 在私有目录分别准备签名端和联系点。签名端用 `clusterpilot-membership keygen DIR NETWORK` 创建专用密钥，`signer.pk8` 不离开签名端。用可信交付方式预置 `public.key`。签名私钥与 EasyTier 网络密钥、主机引导凭据和业务身份分开。
2. 清单含 `network`、递增的 `version`、秒级 `issued_unix`、`expires_unix` 和 `members`。每项只含 `id`、`pubkey`、`created_at_unix`、`expiry_unix`。单次清单有效期最多 604800 秒，更新不得倒退签发时刻。当前版本不授予中继、代理网段或组权限，默认不可复用。签名端用 `sign DIR POLICY.json` 保存带版本号的 `.signed` 文件。传输这一文件并核对版本和摘要。清单可为空，代表不再允许任何旧成员。
3. 首次受控初始化用 `init DIR NETWORK CONTACT PUBLIC_KEY SIGNED`，目录须尚未存在。以后只用 `apply DIR SIGNED`。低版本、同版不同授权、错误网络、签名或有效期不符时拒绝。专用目录同时保留最高版本和签名记录。版本与时钟记录一起保留。新建目录的 `observed-unix.json` 保存最近核对秒，签收、渲染、运行观察及全体核对均拒绝早于该值的时钟。缺失或损坏时停止，不能用旧快照自行重置。旧试验目录没有此记录时，先从独立可信记录核对最高签名版本与时钟，再用最新清单初始化新目录。未验证整机旧快照和未观察到的时间变化。
4. 在 EasyTier 停止时先执行 `render DIR` 重建 `members.json`，再 `check DIR`。两步都成功才允许用该文件启动对应版本的官方进程。投影将成员有效期限制在原资格和清单中的较早者。禁止把生成文件用作签发凭证库。不要绕开启动检查，不要在受管联系点直接生成其他凭据。运行版本另行确认，记录保留成员入网和撤销对象被拒的业务证据。
5. A 分开跟踪签发、文件就绪、运行验证。未收到新版本的联系点仍可按旧授权工作至过期，应显示待生效。未覆盖的情况包括整机快照把版本记录一起还原、已建立的会话何时退出、跨点传播旧信任和未记录的时钟回拨。对整机恢复，重新对照独立可信版本记录，否则不启用入网服务。紧急撤权还需在可达目标单独撤销业务权限。

在仓库根目录构建默认 Rust 二进制后，按上节设置 `EASYTIER_BIN` 和 `CP_CONTROLLER`，执行 `python3 -B tests/easytier_membership.py`。测试使用临时发行者和两个独立目录，整个过程中未使用生产凭据。[同时运行与过期试验](../delivery/archive-releases.md#混合版本互联与短期清单) 表明旧联系点仍可能影响已更新的联系点。运行确认要覆盖全体可发布信任的节点。离线或旧版本节点未确认前，网络撤权保持待生效。紧急处置先限制业务服务，再确认全网收敛。

### 在共享中继上复现设备资格依赖

完成上面的本机构建，在同一环境运行 `python3 -B tests/easytier_shared.py`。用非默认构建目录时，另用 `CP_MEMBERSHIP` 指向本地 `clusterpilot-membership`，`CP_RUST_NODE` 指向本地 `clusterpilot-node`。也可直接运行 [整套回归](#一次跑完本地回归)。

[共享中继试验](../../tests/easytier_shared.py)以 Watch 模拟管理机 A，C 和 Mac 为试验成员，D 仅运行 EasyTier 的共享中继。先加第二条连接并重启 C 的组网进程，用独立请求检查 Rust 调用端能否丢弃失效的空闲连接。再撤下 B，比较 A 无成员记录、A 持有有效签名清单、A 也离线三种情形。最后恢复 B 并撤下 D。前后用不同请求号，失败的请求不得隐式重发。只测回环、无 TUN 和限定时间内的冷启动。无路是其中两组预期观察，见[实际记录](../delivery/results.md#共享中继的授权与旧连接)。

### 把资格发布者和转发分开演练

用户希望「关掉 A 和 B 后，原 Mac 重启还能联系 C，撤掉 Mac 后又必须停」。使用相同的本机测试环境运行 `python3 -B tests/easytier_contact.py`。其中 E 是仅用于隔离环境的受控成员资格发布者，它持有**试验网**管理身份，使用 `--no-listener` 主动连接 D，无 TUN。D 持有独立中继身份。E 既不发起业务也不持有业务签名权限。A 的两个签名决定在离线前准备好。正式土耳其 D 没有此 E 的职责。

[隔离脚本](../../tests/easytier_contact.py)先用 B，再撤下原签发者与 B，保留 D，冷启动 E 和两个设备。核对 E 只连 D，两端通过 D 取同一采样。模拟 C 的管理员在目标收回读取权，**先取得目标拒绝证据**，再使 E 切至移除 Mac 的清单。重启设备、等待旧清单过期、再次启动来源。分开核对两端路径、目标是否收到、是否采样及上次成功。网络无路只代表此次没有收到结果。脚本检查业务拒绝，不能凭这一项证明网络撤权。

[观察记录](../delivery/results.md#独立资格发布与撤权次序)显示，普通成员本地装载清单仍不能独立冷启动，且更新发布者清单后，先前的网络信任仍可能延续。先让目标服务拒绝已撤权限，再依次更新所有资格发布者。失联的目标需在最后已确认期限届满或重新确认后再判断。未能核对每一处时，继续显示待生效。正式 E 和 A 同机。已独立部署的 F 仅在 Mac 可用且名单有效时提供发布。

### 检查冷启动后的路径保持

在仅含临时身份的本机网络执行 `python3 -Bu tests/easytier_publisher_loss.py`。保留 D、服务和双方原凭据，分别只重启一个成员和重启双方。各观察 100 秒，再恢复同一份公开名单的发布，重新验证成员重启和持续读取。记录每次缺路或失败，不能以首次成功为最后结论。

新一轮跨地域配对可在下文的 `region_shared.py --pair --device-interface` 命令加 `--sustain`。两端和临时中继冷启动后，至少持续 120 秒，核对每次双向 D 路由和双方新请求 ID、采样时间、值摘要。任一观察断路、失败、重复结果或间隔超过 25 秒均停止计为通过。再验证撤权、旧通道关闭与重启拒绝。若还加 `--handover`，要求退出前两端仍选 B，已提前切走须单独记录。不要为试验改用户的 Mac 代理。

### 比对实际运行的成员清单

管理员在联系点用本机 CLI 获取当前实例的 `-o json credential list`，通过管道传给 `clusterpilot-membership observe DIR`。明确选定试验实例，检查两个命令的退出码。该步骤核对签名、有效期、已渲染文件、运行成员 ID 集合、到期时间、组、转发、代理网段与复用权限。保存时间、联系点、版本、摘要和阶段。官方 CLI 不返回公钥，`runtime_metadata_match` 不能证实换钥成功。另验保留设备重新加入、旧身份不能重新加入、业务权限与双端审计。见 [实测](../delivery/archive-releases.md#联系点运行状态核对)。

### 核对所有联系点

当管理员询问「刚撤销的设备还有哪台联系点没有更新」时，先从管理记录确定有权发布成员信任的完整名单。通过已认证的独立通道逐台收集本轮 `observe` 输出。来源标识 `from` 取自管理连接的已验证目标，不能从来报的内容推断。收集失败的机器仍要保留在应到名单内。此工具仅用于核对，不执行分发或重启。

在签名机准备受控的 `contacts.json`。例如 `{"network":"trial","contacts":["B","D"],"max_age_seconds":60}`。名单和时效由管理员指定，示例的 60 秒仅用于试验。本轮的标准输入为 JSON 数组，每项的 `from` 是目标 ID，`observation` 是未修改的运行核对对象。没有回报时输入空数组。执行以下命令。

```sh
clusterpilot-membership review SIGNER_DIR contacts.json < observations.json
```

[核对程序](../../node-rs/src/bin/clusterpilot-membership/review.rs) 读取签名目录中的最新已验签记录，比较每个预期联系点的版本、摘要、有效期、活跃成员数和观察时间。重复、未知来源、跨网络、来源与自报身份不符、冒用文件阶段或签名记录无效时拒绝本轮输入。只在所有运行字段一致且时间新鲜时退出 0。正常生成报告但有缺报、版本落后、超时或冲突时退出 3。其他非零退出码代表检查失败。

`all_metadata_match` 只概括本轮可见的运行字段。`revocation_proven` 始终为假。回报本身没有单独的签名，工具不代替管理通道的身份校验。执行者还要核对旧身份再次入网、现存连接、保留成员的新请求与业务端独立拒绝。持续收集与正式告警尚未部署。
## 异地普通设备实测

开发 Agent 在两台有授权的 Linux 试验主机运行 [编排器](../../tests/easytier_regions.py) 与 [受限进程](../../tests/region_member.py)。实际角色为 B/observer → C。A 不加入试验网，原临时签发点关闭，联系点 D、E 分别从离线签名清单启动。Mac 仅为实验提供联系点及管理连接。正式网络身份和配置不参与。

前提是两台机器已部署 r1，来源有 Rust `clusterpilot controller` 和 EasyTier CLI，目标有 Rust 节点程序及同版 CLI。检查 [脚本内二进制路径](../../tests/easytier_regions.py) 及版本。目标需有本机可绑定的公网 IPv4，来源出口须与授权地址相同。SSH 别名固定主机公钥，受控反向转发必须仅在回环生效。确认系统支持 systemd 的动态用户、地址与资源限制。测试只在 C 开一处临时、限来源的 TCP 入口。上游防火墙不允许时跳过并记录，禁止修改正式策略以取得结果。

```sh
EASYTIER_BIN=/absolute/path/to/easytier \
  python3 -B tests/easytier_regions.py --source AUTHORIZED_B --target AUTHORIZED_C \
  --release /opt/clusterpilot-releases/20261213-r1
```

默认确认自动直连、移除 D、E 中继、B/C 组网进程重启、全部断开和 E 冷启动恢复。加 `--long-recovery` 额外等待同一 TCP 地址四次失败及重试，观察窗 390 秒，跳过 B/C 重启以免超过临时清单有效期。每个远端单元最长 660 秒，退出后核对临时单元消失及原服务正常。两点同在一台 Mac 时只算进程隔离。实际中继路径含 SSH，每次读数不能作为正式网络性能目标。见 [异地记录](../delivery/archive-releases.md#异地普通成员与双联系点)。

### 两个原生联系点

在上述异地命令单独增加 `--native-contacts /absolute/path/to/linux/clusterpilot-membership`。从同一版源码构建本地和 Linux 验签程序，`CP_MEMBERSHIP` 指向本地版本。此模式用 [原生试验](../../tests/region_native.py) 代替下方含 SSH 转发的方案。香港和东京各自需要一处临时限来源 TCP 入口。使用原受控连接编排，禁用所有 SSH 端口转发。A 无角色，临时签发点先关，香港 D 与东京 E 各自验签。普通成员各连接一个本机入口和一个远端入口。刻意关闭直连，验证中继切换。服务、组网重启和全部失联分别核对。

更换清单时先关闭对应入口。收到新清单后校验版本、拒绝旧版、重新启动，再分别确认保留对象和撤销对象。两地全部收敛前不能认定撤销完成。按请求 ID 查找两端记录，断联时缺端，恢复后再次检查迟到请求。实测和局限见 [两地原生中继和迟到请求](../delivery/archive-releases.md#两地原生中继和迟到请求)。

### 独立主机与 Mac 接续

用户提供土耳其主机用于试验。开发 Agent 在获准的香港、东京和土耳其主机新建本次专用目录与有时限的临时服务。香港 D 与土耳其 E 为联系点，均仅接收试验清单。不复制正式凭据。预备三处官方 Linux x64 EasyTier 2.6.4 并核验官方压缩包与二进制摘要。香港沿用已核验的原程序，东京沿用原 core。土耳其临时目录放 core 与 CLI。下例中的版本目录为每次试验在香港、东京分别新建的同名目录。香港放新版 Go，东京放新版 Rust 与 CLI。正式发布目录不得用于试验文件。管理 Mac 另准备本地 EasyTier、Go、Rust 验签程序、Linux 验签二进制。先运行本地回归构建页面。

```sh
export EASYTIER_BIN=/absolute/path/to/macos/easytier
export CP_MEMBERSHIP=/absolute/path/to/macos/clusterpilot-membership
export CP_CONTROLLER=/absolute/path/to/macos/clusterpilot
python3 -B tests/easytier_regions.py --source AUTHORIZED_B --target AUTHORIZED_C \
  --standby AUTHORIZED_STANDBY --standby-dir /opt/clusterpilot-trial-unique \
  --release /opt/clusterpilot-releases/trial-unique \
  --native-contacts /absolute/path/to/linux/clusterpilot-membership --deadline
```

临时目录名用小写字母、数字和连字符。上例的 `unique` 要换成本次独立后缀。按下列两种方式分别复现。先在管理 Mac 完成离线预览构建。各处接入来源按受信管理连接看到的 Mac 出口限制。出口不符时重新核对，禁止放宽到任意地址。

- **关闭直连，冷启动接续。** 在上述命令末尾增加 `--mac-preview /absolute/path/to/linux/test/clusterpilot-node`。使用单独构建的 `lab-tasks,preview-jobs` 试验程序，只在目标私有临时目录运行。Mac/build 和 Mac/review 使用不同测试身份。停止 Mac 试验客户端及香港试验进程，Mac 只配置土耳其联系点后重新加入并查原任务。见[接续记录](../delivery/archive-releases.md#香港试验进程全部退出后的-mac-接续)。
- **保留双入口配置，自动换路。** 保留上一项参数，再加 `--mac-direct`。东京还需一处只接收 Mac 的临时 TCP 入口。[编排器](../../tests/region_mac.py) 等待两端直连，暂关直连后通过香港提交任务，停香港临时进程并打开土耳其入口，保留 Mac 组网与调用端进程。核对原任务、唯一回执和下载摘要，重新开放直连，观察最多 390 秒。用新采样核实已经换路。见[自动换路记录](../delivery/archive-releases.md#mac-自动换路与直连恢复)。

两项最后均重启普通成员与剩余联系点的试验程序，再次核对业务回执。结束后确认没有遗留试验单元，核对目录、文件清单与摘要，只移除本次新建的文件。若管理连接中断，记录尚未核对的位置，恢复后再清理。

### 异地验签与双向切换

当需要验证两台机器分别核对运行版本时，在上述异地命令增加 `--verify-contact /absolute/path/to/linux/clusterpilot-membership`。使用相同源码构建的 Mac 与目标 Linux 架构版本。试验通过已认证管理连接一次性交付 Linux 核对工具、签名公钥及第 1 版签名清单，不交付签名私钥。正式部署还需在首次安装时独立确认签名公钥。该选项与下面的任务参数分开运行。

D 在 Mac，E 与东京服务共用宿主。先验 D 转发，停 D 再用 E。第 2 版去掉模拟的 Mac 成员资格，先在 D 更新并用 [全名单核对](#核对所有联系点) 识别 E 的旧版本。关闭 E 的试验入口，验证 B 和 C 能经独立于两端的 D 互调。E 在本机停进程、更新、拒绝旧版并重新启动，两地再次核对。最后验证旧 Mac 在 D 的重新加入结果和保留成员经 D、E 的新请求。退出后再次确认没有遗留试验单元。详见 [两地记录](../delivery/archive-releases.md#两地独立验签与双向中继切换)。
## 用项目页面验证产物交接

用户希望“打包一份可直接打开的用户展示与交互页预览，发起端退出后从另一台取回”。本试验只处理仓库的模拟数据页面。开发 Agent 先在受控构建机预编译静态资源，将输入和摘要交给隔离的 Rust 目标。提交者仅有 `preview_submit`，读取者仅有 `preview_read`。正式构建不启用这两个接口。

```sh
npm run preview --prefix ui
cargo build --locked --manifest-path node-rs/Cargo.toml --all-features --target-dir /absolute/path/to/lab
EASYTIER_BIN=/absolute/path/to/easytier CP_CONTROLLER=/absolute/path/to/clusterpilot \
  CP_RUST_NODE=/absolute/path/to/lab/debug/clusterpilot-node python3 -B tests/preview_job.py
```

[试验程序](../../tests/preview_job.py) 调用 `node ui/build.mjs --prepare /absolute/path/to/new.json` 生成只含 HTML 模板、样式、预编译脚本的文件。仅受控配置可指定输入路径、SHA-256 和独立私有产物目录。启动时核验输入，网络请求不能提供文件、命令或网址。每个任务使用 32 位小写十六进制 ID 和独立请求编号，目标必须先持久化接单记录再响应。

- 提交 `POST /v1/preview/{id}`，请求头 `X-Preview-Revision` 必须等于固定输入摘要。任务 ID 相同且主体和输入相同，返回原记录。改变主体或版本返回冲突。
- 读取 `GET /v1/preview/{id}`，完成后通过 `GET /v1/preview/{id}/artifact` 取回离线 HTML。下载时重新校验字节数与摘要。与 `npm run preview` 的结果逐字节核对。可设置 `CP_PREVIEW_OUT` 保存到一个尚不存在的文件。
- [Rust 实现](../../node-rs/src/previews.rs) 需显式启用 `preview-jobs`，只绑定回环。单个私有目录同时运行 1 项，最多 16 份回执，输入上限 4 MiB，目录所在卷剩余不足 64 MiB 拒绝接单。放置 `.drain` 后只接收已有任务查询和同键重试。重启把未完成项标记为中断，禁止静默重做。仅同时启用 `lab-tasks` 的测试构建支持 `.test-hold`，用于控制来源退出和中断的时机。

### 分机中继与跨地域产物交接

在 [异地普通设备实测](#异地普通设备实测) 的命令末尾添加 `--split-relays`，将第二个联系点 E 从 Mac 移到东京 C 的另一个受限临时用户。D、E 为两个进程和两台主机，E 和 C 仍共用资源。试验成员强制禁用 P2P，先关闭 B、C 到 E 的两个试验入口，核实 D 转发成功，停 D 再同时放行 B、C 接入 E。此时 E 只有 B 可访问的临时入口，C 的普通成员通过本机回环联系它。E 仅接收该次隔离试验的管理身份及签名清单投影。发布前在 Mac 核对签名，运行后通过管理通道比对 E 的可见字段。此试验未将签名持久化或独立验签程序部署到正式机器。

要增加任务交接，用 `--preview-binary /absolute/path/to/linux-test-node` 代替 `--split-relays`。由开发 Agent 预先构建适配目标 Linux 架构的 Rust 全特性试验程序，先运行 `npm run preview --prefix ui`。只允许使用本仓库的测试构建和模拟页面。该选项通过已有 SSH 标准输入交付一次性程序和指定输入，在 C 的隔离临时目录验摘要后执行。线上常驻版本保持默认特性，服务接口不接受可执行文件。

[交接程序](../../tests/region_preview.py) 让 Mac/build 只提交，B/review 只读取。先停止发起端的临时组网和原中继，确认 B 通过 E 能读取运行中的同一任务，才解除 C 的测试暂停点。超过 150 秒未解除时试验任务失败。最后在 B 校验下载，在管理端按请求 ID 核对 C 的接单次数和文件摘要。B 同步写入临时副本。退出 C、E 并确认 B 只见本机后，再用新进程核对接单请求、文件长度和摘要。临时目录会清理。用 `CP_PREVIEW_OUT` 保存到管理机上尚不存在的新文件。核对 [跨地域证据](../delivery/archive-releases.md#发起端和原中继相继退出) 与 [独立恢复](../delivery/archive-releases.md#东京进程退出后在香港恢复副本)。

### 检查排空和唯一产物

用户需要将预览组装从 C 转交给另一台设备。用全特性试验版本设置 `CP_RUST_NODE` 后运行 [双提供者测试](../../tests/preview_handoff.py)。两个服务各自持有单独证书和服务身份。C 放置 `.drain` 后不接受新任务，旧任务仍可取回，备用 D 的单个名额在接单时重新检查。只有已获准的读取主体才能把完整结果和回执交给备份方。取消排空时去掉试验目录的标记，再查原回执。旧成员身份与版本回退另验。

[本地核对工具](../../node-rs/src/previews/handoff.rs) 仅由管理员在 `preview-jobs` 构建使用。将回执和下载产物分别命名为 `<任务ID>.json`、`<任务ID>.html`，保存到另一个私有目录。下面两条命令均不写文件或改授权。

1. `clusterpilot-node preview-report SPOOL ARCHIVE` 列出未完成、缺副本或已校验的任务，返回当前版本。遇到未知文件、中间文件、缺失回执或源文件损坏时先停止。只有排空、所有任务已完成且副本齐全后才使用本次版本。
2. 将试验服务有序停止，再运行 `clusterpilot-node preview-verify SPOOL ARCHIVE VERSION`。命令须独占原目录锁，再次检查排空、任务版本、回执内容、大小及摘要。源与副本不能嵌套、硬链接或使用软链接。检查退出码和 `verified`，任一失败则保留旧数据，重新核对。

`verified` 的范围仅为这批预览文件。版本摘要用于发现前后变化，不能证明存储方身份或阻止整份备份和历史同时回退。`same_filesystem` 为真时仍有共盘风险。即使为假也不能证明两个地点互相独立。继续核对 [退网提交条件](member-lifecycle.md#计划退网的提交条件)，该命令不批准或执行退网。

### 核对跨地域的同一个任务

只用[预备好的隔离环境](#独立出口与离线设备通道)。用户授权的正式 B/observer 不能构建任务，试验使用一次性网络和独立业务凭据。目标 C 以限时、限内存的临时服务运行固定清单。香港和土耳其没有该清单或业务权限。保持现有正式进程和用户代理不变。先对照下文准备 C 的临时目录与 `EASYTIER_BIN`、`CP_CONTROLLER`。Linux 试验包和正式发行包使用不同的构建目录。

```sh
cargo build --locked --release --manifest-path node-rs/Cargo.toml --target-dir "$TRIAL_BUILD" \
  --target x86_64-unknown-linux-musl --features lab-tasks,preview-jobs --bin clusterpilot-node
for mode in relay source; do
  python3 -Bu tests/region_shared.py --pair --device-interface "$MAC_IF" --handover \
    --primary "$B_ALIAS" --target "$C_ALIAS" --standby "$D_ALIAS" --release "$C_TRIAL" \
    --task-exit "$mode" --task-binary "$TRIAL_BUILD/x86_64-unknown-linux-musl/release/clusterpilot-node" || break
done
```

[试验脚本](../../tests/region_task_exit.py)要求退出前双方都经 B，任务有唯一受理号。同一 ID 的第二次提交须返回原受理号。relay 模式让来源组网保持，停止临时 B 后开启临时 D，先取到同一任务仍在执行的进度才解除试验暂停。source 模式再停止来源组网，确认目标在来源和中继路径均不可用时已完成后，原设备才重新入网。两种模式都以独立只读身份在 75 秒内经 D 核对原任务。逐字节比对最终产物，核对唯一受理与最终回执，再检查临时进程及目录清理。

这是临时双节点网络上的独立业务 TLS 试验。只读设备路径仍只允许原服务，不给它添加提交任务的能力。另用 `--sustain` 检查设备撤权，不与 `--task-exit` 混跑。

### 从执行器核实任务和副本

适用场景为用户希望带走提供固定预览服务的机器。仅在隔离试验启用 `preview-jobs`，用临时目录和身份运行 `python3 -B tests/preview_inventory.py`、`python3 -B tests/preview_handoff.py`、`python3 -B tests/preview_deadlines.py`。三项均已纳入[本地脚本](../../scripts/check_local.sh)。手工运行前将 `CP_RUST_NODE` 指向启用全部试验特性的调试构建，并准备原有页面构建依赖。

1. 操作员核对服务源、Agent 和输入版本，以及每个产物最终回执。专用 `preview-build` 服务版本取紧凑 JSON 数组 `["preview-build-v1",输入摘要,来源,Agent]` 的 SHA-256。副本资源名为 `preview-任务ID`，版本取 Rust 规范序列化的最终回执 SHA-256。回执中的长度和摘要必须匹配本地文件。相同产物若不是同一受理记录，不能代替。
2. 用 `clusterpilot-links catalog < catalog.json` 取得已批准目录摘要。在隔离配置的 `preview.inventory` 中指定 `catalog`、`source`、`agent`、`directory` 和可选 `archive`。观察目录、任务目录和接收副本目录须是互不包含的各自私有目录。启动时使用单独锁。[Rust 执行器](../../node-rs/src/previews/inventory.rs)只在观察目录创建本机套接字，不接收命令、路径或密钥。
3. 在该机独立报告身份的工作目录运行 `clusterpilot-links witness-preview /观察目录 < catalog.json`。当前进程按需采集任务、排空状态、可用名额和逐份校验过的本机资源。仅在授权仍有效且覆盖报告时限、没有未决任务、未排空并且磁盘和队列均有空间时报告一个空位。签名者复核本机角色、目录摘要及本次时间。采集失败、目录过期或版本不同不能用旧报告顶替。
4. A 验签时只使用本机已经登记的报告公钥。页面预演只认可 75 秒内的当前报告，复核有效期再取 30 秒且不越过任一证据期限。真正受理由备用执行器独占检查，名额被占时须重新计划。源执行器中断时先核对原任务 ID。取消排空后再排空，必须重新运行文件报告。文件令牌包含原观察时间和绑定此次排空标记的摘要，30 秒后或时钟倒退时拒绝。
5. [组合测试](../../tests/preview_inventory.py)使用两个临时进程和一次性签名身份，调用[网关评估](../../deploy/web/preview_inventory_test.go)并覆盖占满、撤授权、未完成、损坏、过期。未给正式节点签发任务权限。仅当接收方部署在独立故障域且恢复演练成功，才能把实际副本交接标为完成。

### 用固定任务核对执行器交接

按[固定预览任务的交接](member-lifecycle.md#固定预览任务的交接)设置单独的全特性测试构建，再运行 `python3 -Bu tests/preview_transfer.py` 和 `python3 -Bu tests/preview_inventory.py`。先核对旧端排空、未完成单、唯一副本、到期负回执和备用容量。再核对旧端停用重启、新端独占接收、审批更新、过期证明和重复提交。生产只读程序不具备这套试验能力。跨机样本的私有执行器按[实测范围](../delivery/results.md#m4-成对排空与跨机交接)单独部署，不能在正式任务目录中运行。

`python3 -Bu tests/retained_read.py` 在本机分别以 C 和 Mac 充当临时项目的提供者。经 B、切换到 D、重启 C 后各生成不同内容，目标审计必须匹配本次请求的版本和采样时间。撤回临时授权、再重启后均须拒绝且无采样。该命令只使用回环地址，不改正式成员或规则。真实路径证据需另外记录。

## 怎样证明没有暗中依赖 A

1. **先验证业务。** 保留 EasyTier 网络，只让测试环境中的 A 主服务不可用。B 向 C 发起全新请求。核对调用方实际使用 B 的本地入口、C 的私网名和 C 的服务身份。
2. **再验证整机离线。** 隔离测试环境中的整台 A，包括其网页、Pi、名称服务和 EasyTier 实例。检查 B 的模型入口、信任信息、路由、时钟及本地记录均可独立工作。已有会话和重新建立的连接分别核对。无法提供真实 Agent 时只记客户端结果。
3. **再验证路径。** C 当前以 B 为初始联系点，单测 B → C 容易高估自动发现能力。另选两个均非联系点的成员，例如 Mac 和 C，通过获准的独立联系点 B 相遇。试验直连、经 B 中继、恢复直连。分别收集来源和目标的带时间路径观察，A 上的一张邻居表无法代表其他节点对。
4. **检查另一个单点。** 在试验网为现有成员准备两个可独立使用的联系点。一个不可用时分别验证已建立的直连和成员进程重启后的重新发现。记录哪些节点能承担中继。目标是 A 整机离线时仍有可用路径，两个名字指向同一台机器不能满足这个条件。
5. **恢复后核对。** B、C 保留未汇总的记录。A 接收同一请求的两份记录，重复提交同一份不增加执行次数或覆盖对端证据。缺少一端的记录显示「待核对」。先按请求 ID 验证汇总，再验证授权变更已被目标确认。

## 分开验证发现与转发

联系点只解决「先连到谁」。两个成员发现对方后，若它们建立了直接链路，业务流量可以不经过联系点。直连失败时，可由具备中继能力的节点转发。试点建议优先用自己的节点，为组合故障试验准备至少两个独立于 A 的中继候选。中继本身离线且无法直连时，不能承诺调用成功。

**先确认备用联系点能独立接纳已有成员。** [原部署](../operations/runbook.md#现行互联限制) 中 B 还承担设备凭证管理。先在相同 EasyTier 版本的隔离网验证 A、B 都不在线时，已入网的 Mac 或 C 重启后能否凭有效身份经 D 重新加入、发现对方并完成服务调用。若需要原签发方在线，记录为未解决的依赖，先确定可独立验证的成员身份方案，再规划 B 退网。新增成员仍由 A 管理。

[隔离复查](../delivery/archive-trials.md#备用联系点冷启动与撤权回归) 的旧文件会使撤销资格重新生效。[签名流程](#签名成员清单与受控冷启动) 在冷启动前重建有效投影。不得在正式网络手工同步原始 EasyTier 凭据库。

对同一对节点依次记录冷启动发现、稳定直连、直连中断后改走中继、直连恢复后切回四个阶段。每个阶段发起新请求，对照前后的两端观察。冷启动时曾经过中继与始终无法直连是不同结果。无法证明路径时保留未知。最后单独验证完全没有可用路径的失败反馈。

## 从单次查询到移除试验

先在本地以固定输入、分段计算和持久化结果模拟一项长任务。C 确认受理后才让 B 离开，用另一获准入口按任务 ID 读取同一个结果。再让 B 仅承担中继，Mac 发起、C 执行、备用 D 接管转发。此处 D 指试验中继，正式网转发者与试验成员分开登记。若两台设备已经直连，撤下空闲中继不能作为切换成功的证据。

按 [节点移除方案](member-lifecycle.md) 轮换各角色。另设与退出节点无关的持续任务和周期性新查询，核对退出前后成功数、唯一结果、连续性和耗时。P1 的主机名成功不替代此项。A 管理备份不在本次试验内。

## 独立出口与离线设备通道

复现[无发布者冷启动](../delivery/results.md#设备互验与无发布者冷启动)前，先按[架构](../architecture/system.md#离线设备互验)分清底层网络、已登记设备和业务身份。使用正式服务前先读[独立出口说明](../operations/runbook.md#mac-独立出口)。下面两个试验都只使用临时身份。

**本机。** 运行 `bash scripts/check_local.sh --network` 已包含 [device_links.py](../../tests/device_links.py)。它还会跑[同范围组合试验](../../tests/device_window.py)，在本机分别撤销设备通道和业务授权。单跑第一项时执行以下命令。`EASYTIER_BIN` 沿用上文测试环境。该项只复用本地试验框架的端口和独立工作目录，不建立到外部的网络连接。

```bash
cargo test --locked --manifest-path node-rs/Cargo.toml --lib --bin clusterpilot-device
cargo build --locked --manifest-path node-rs/Cargo.toml --bin clusterpilot-device
export CP_DEVICE="$PWD/node-rs/target/debug/clusterpilot-device"
python3 -Bu tests/device_links.py
```

**异地。** 开发 Agent 在已登记的管理 Mac 上准备临时网络和一次性签名者，东京 C 生成自己的私钥，土耳其 D 只允许这一张试验网名、两处已核实来源。默认 `--primary` 仅用于解析已批准的香港主机地址以核对故障域，不在 B 上启动服务。`--device-interface` 为本次有物理默认路由的实际 Mac 接口。固定主机公钥的管理连接与 Mac 到 D 的原生试验流量均绑定该接口。复查 C、D 所见来源一致，且与任何固定服务器均不同。数据不经过 SSH 转发。

1. 按上文准备 `CP_CONTROLLER`、`CP_DEVICE` 和 `EASYTIER_BIN`。C 上使用独立 `/opt/clusterpilot-releases/trial-device-唯一后缀`，只放已核对摘要的 Linux `clusterpilot-device`、`clusterpilot-node` 和同版 `easytier-cli`。核对固定主机、公网入口、动态用户、内存和 660 秒进程上限。正式服务路径与用户保持原样。
2. 运行 `python3 -Bu tests/region_shared.py --pair --device-interface "$MAC_IF" --primary "$B_ALIAS" --target "$C_ALIAS" --standby "$D_ALIAS" --release "$C_TRIAL"`。原 `--pair` 不带接口的试验仅覆盖预配对。此次签名方预先签发两版后移除临时签名私钥。v1 允许两端的 `node-read-v1` 方向，v2 移除 Mac。只给 C 交付 v2，保留 Mac 的旧版本。业务侧只允许试验 Mac/observer 读 C 主机名。
3. 两次新读取分别核对双方路径、目标记录和耗时。两端及中继进程重启后重复。随后确认一条已建立的内层 TLS 流，记录下发 v2 至对端看到关闭的耗时。保持底层网络连通，检查两个方向的路由、C 拒绝事件增加和业务记录不增加。重启后拒绝旧资格、拒绝回放 v1。任何一端缺失时记录未证实。退出时确认两端临时进程已清理，再校验并移除本轮自己的三个文件与清单、空目录。
4. 另行验证两处临时转发时，在上述命令附加 `--handover`。B 和 D 都是独立试验进程，只转发。须先确认 Mac 已有指向两地主机的物理路由。先开 B，读通后开 D。等待双方到 D 的连接就绪且两端仍见 B，再退出试验 B。核对新读经 D，接着临时关闭 D 的两个试验入口。确认全断无新样本，再开放 D，检查迟到请求、正常新读、重启及撤权。不能只用失联时的客户端状态代替撤权证据。见[物理出口切换](../delivery/results.md#物理出口上从香港切到土耳其)。
5. [同范围组合验证](../delivery/results.md#设备互验叠加七天业务权限)和[本机入口分离](../delivery/results.md#管理与设备入口分离)已经完成。原配对脚本使用独立设备进程。[一体化目标的异地实测与正式上线](../delivery/results.md#两端设备验证与-r7-发布)已覆盖 B → C。原网联系点、正式撤权与物理主机退出仍要单独核对。

### 复现管理与设备入口分离

用户只批准 B/observer 读 C 的主机名与资源。开发 Agent 在本机让试验 A 确认同一范围，在 B 发起读取，在 C 对照设备名单、业务授权、采样及目标审计。新建私有目录作为 `TRIAL`，设置 `EASYTIER_BIN` 后运行。全量网络回归会自动运行两种入口布局。

```bash
TRIAL=$(mktemp -d)
go build -o "$TRIAL/controller" .
cargo build --locked --manifest-path node-rs/Cargo.toml --bin clusterpilot-node --bin clusterpilot-device
export CP_CONTROLLER="$TRIAL/controller"
export CP_RUST_NODE="$PWD/node-rs/target/debug/clusterpilot-node"
export CP_DEVICE="$PWD/node-rs/target/debug/clusterpilot-device"
python3 -Bu tests/device_window.py
```

第一组 C 的 `device_reads` 固定 B、独立回环端口、C 本机设备目录、试验网络名及签名根公钥。B 的原业务凭据仍有效时，C 的老入口必须拒绝这两种读取。A 保留自己的管理入口。临时移走设备资料、撤销设备、重启、仅撤业务授权和切换为仅管理策略分别核对。第二组保留原独立设备进程作为对照。两组都使用一次性身份，不能复用正式密钥。

另有旧程序时，将同平台、已核实来源、尚无 `device_reads` 字段的上一版 Rust 目标作为 `--previous-node "$OLD_NODE"` 传给试验脚本。先保留旧配置只替换程序，核对原确认可用。再验证同版本不能打开设备入口，升级策略后必须另获 A 确认。旧程序在受保护配置和恢复为仅 A 后都须因不识别持久标记而停止，策略文件保持原样。不要在真实系统用旧程序做这项检查。见[恢复边界](../operations/runbook.md#试验设备入口的恢复边界)。

## 正式备用联系点的准备顺序

先查[线上配置与两端回报](contact-order.md)。设置独立的全特性试验构建后执行 `python3 -B tests/easytier_warm_failover.py`，复现[模拟 B 消失后的新采样和同一任务](../delivery/results.md#同一任务跨越中继故障)。只用回环，初始签发者退出，独立 E 只主动连 D，直连恢复阶段显式加入对端。

用户问「关掉香港 B 后，Mac 还能联系东京 C 吗」。[早期窗口](../delivery/results.md#a-和香港同时离线)丢过路由。[增加 F 后](../delivery/results.md#常开-mac-正式发布和双故障复验)，A、B 服务同停且 C 重启，原网在 212.65 秒内的 25 次双端采样均经 D。[后续原网临时读取](../delivery/results.md#p7-原网临时读取)曾成功，最新冷启动窗口未通过。先按[主备连接连续观察](../operations/runbook.md#主备连接连续观察)分别观察原连接是否稳定。正式 Mac 没有读取 C 的业务授权。多管理机切换和原网恢复[分别验证](../product/roadmap.md#第二和第三阶段还要做什么)。

1. 对照[运行说明](../operations/runbook.md#常驻中继和调用端恢复)核对四台设备、A 上的 E、[Mac 上的 F](../operations/runbook.md#常开-mac-和发布设备名册)与业务基线。Mac 换出口后复查两个入口及[独立物理会话](../operations/runbook.md#mac-独立出口)。共用公网出口时，分别记录设备和实际故障域。用户已同意 D 常驻，暂缓更换登录密码。主机登录凭据仍建议在供应商端轮换，D 不托管正式网络管理密钥或业务凭据。
2. 在隔离环境复现[设备资格依赖](#在共享中继上复现设备资格依赖)，按[异地纯转发试验](../delivery/results.md#跨地域纯转发接替)重复检查已受信任的 A 如何装载仅含已批准成员公钥、用途和期限的签名清单。核对原 B 的签发与撤权、A 上的确认、清单过期、未更新的发布者及恢复顺序。手工复制旧记录可能恢复已撤销的权限。[独立资格发布者 E](#把资格发布者和转发分开演练)已在本机通过 A、B 同时离线时的冷启动验证。正式 E 和 A 共用主机。F 已独立于 A、B，在用户登录且 Mac 唤醒、D 可达、名单未过期时生效。D 不持原网管理身份。两端隔离试验的独立配对秘密只覆盖这一对设备，不能作为原网多成员签发方案。已另用[设备互验](#独立出口与离线设备通道)验证预配置服务可在双方没有资格发布者时冷启动。
3. 用户已选低风险读取最长 7 天，见[业务期限](../architecture/system.md#低风险只读的七天上限)。签名清单的 7 天是独立上限。旧身份、现存会话、过期及服务端撤权分别实测。未取得全体信任发布者的可信确认时，明确标出待生效与受影响的范围。
4. 保持正式授权不变。在[隔离测试](../../tests/retained_contact.py)复现已签名名单、缺失备用连接和恢复后的真实读取，禁止把试验凭据加进正式授权或让原网管理凭据进入 D。分开验证保留 B、失去 B、失去 A 与 B 时的已有会话和冷启动。核对每一端看到的路径、新查询、已接单的任务和唯一产物。确认另有足够的服务容量和独立副本后，再讨论移除 B。整机断网须安排窗口和独立恢复入口。

### 原网冷启动的排查顺序

P7 要验证主入口离线后，成员靠已有身份和备用路径重新建立连接并完成一次新读取。先查[失败的原网窗口](../delivery/results.md#额外一次冷启动窗口)和[后续只读观察](../delivery/results.md#连续观察与交付范围)。此前中断和临时端口许可均已用完。准备阶段可以对照既有记录与隔离复现，不能据此重开正式端口或暂停服务。

| 顺序 | 要对照的事实 | 判断依据 |
| --- | --- | --- |
| 1. 依赖 | 哪台机器负责联系、转发、资格发布、发起请求和提供服务 | 记录实际主机与出口。A 上的 E 随 A 退出，常开 Mac 上的 F 和来源共用主机。D 只转发，不能代替发布者 |
| 2. 连接 | 双方是否都保存了备用候选、能主动连到 D 并保持直接邻居 | 区分配置缺失、连接器未连上、邻居消失和采集缺口。按[连续观察步骤](../operations/runbook.md#主备连接连续观察)对齐两端时间线 |
| 3. 资格 | F 是否仍在线、持有同一份有效签名清单，实际加载的字段是否相符 | 核对设备代次、有效期、本机公钥与发布进程，不能用转发端可达推断成员已获准 |
| 4. 路径 | 来源和目标能否对同一条直连或中继路径连续确认 | 记录客户端重启、首次看到邻居、双端确认与路径变化。单端可见时保留原始现象 |
| 5. 调用 | 两端是否取得同一请求 ID 和本次目标采样 | [读取判据](../../tests/retained_path.py)区分发送前连接失败、送达未知、权限拒绝和新读成功。送达未知不自动重派。调用后再核对双端路径 |
| 6. 恢复 | 正式服务、日常代理、授权和只读基线是否恢复 | 核对临时规则、身份、进程和定时保护已清理，保留失败记录与恢复时间 |

在获准的新窗口内依次记录正常基线、A 和 B 相关服务停用后的已有路径、目标和来源分别冷启动后的新读。真实整机掉电要单列。保留正式 B/observer → C 的授权。Mac 只能按当次获准范围读取独立临时样本。到达恢复时限或原业务异常即恢复，不为取得成功样本延长窗口。隔离网成绩不能替代原网 P7。

## 进入真机前

现有 [新成员模板](../../deploy/bootstrap/clusterpilot-member-mesh.service) 和 Rust [安装包生成器](../../node-rs/src/maintenance/bootstrap.rs) 面向原有 A 发起的管理方式。先在隔离测试网比较现行模板和允许自动直连的候选配置，保留原有服务访问边界。针对获准的调用方和动作另行验证服务权限。只改连接参数不能完成业务授权。

[上线记录](../delivery/archive-releases.md#2026-12-13-只读服务与跨地域互调) 采用 B/observer → C 单向查询。以后进行整机离线、联系点或中继变更时，先核对窗口、原管理入口及业务基线，准备恢复上一版配置、授权与服务的办法。原业务异常、身份不符或访问范围扩大时立即停止并恢复，核对原 A → C 路径及原业务。不要重新引导现有 C 来替代升级。

## 交接

按 [节点互调验收](../delivery/acceptance.md#节点互调验收) 逐项填写。A 主服务停用期间的真机只读调用已有证据。[异地普通设备实测](#异地普通设备实测) 已覆盖同一台 Mac 上的双联系点。[分机中继](#分机中继与跨地域产物交接) 已验证替代点与目标共用宿主。[异地验签与双向切换](#异地验签与双向切换) 另测了独立 Mac 通过试验 SSH 承接中继。[土耳其独立中继](../delivery/archive-releases.md#土耳其独立中继与迟到拒绝) 已验证不经 SSH 的临时数据路径。[正式网常驻转发](../delivery/results.md#土耳其常驻中继与正式换路)已验证 B、C 双端经 D 后恢复直连。[正式 E 已运行](../delivery/results.md#a-备用资格发布和-web6)。下一步按[四项工作](../product/roadmap.md#第二和第三阶段还要做什么)安排跨物理机临时验证。核对原网时先读[冷启动排查顺序](#原网冷启动的排查顺序)。
