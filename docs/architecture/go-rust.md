# 自研后端与设备端全面迁移到 Rust

本页供开发 Agent 核对 Rust 运行入口、迁移进度、依赖和回退边界。**2026-12-16 用户决定将现有自研后端、设备端和命令行工具全部迁到 Rust，包含互联层。** 后续自研核心功能统一用 Rust 编写，覆盖资源管理层的采集、信息组织、受控执行和对外接口。

**范围已经确定。** 各组件可按依赖顺序开发和测试，无需逐层批准或等待某个试点决定是否继续。交付目标是让默认构建、安装包和服务入口都使用 Rust 实现。旧版用于行为对照和必要的回退，避免长期维护两套生产实现。替换源码不改变正式网的管理名单、授权或部署。真机切换仍由所有者决定。

## 已有起点

[B、C 与 Mac 的只读服务已切至 Rust](../delivery/archive-releases.md#2026-12-13-只读服务与跨地域互调)。已有[本机跨语言互调](../delivery/archive-trials.md#本地跨语言互调与慢请求回归)、[ARM64 Linux 隔离网](../delivery/archive-trials.md#linux-隔离网络直连与中继)和[单节点程序回退](../delivery/archive-trials.md#单个目标从-rust-回退到-go-再恢复)记录。原网冷启动、撤权和跨物理机验证的缺口继续按[网络路线](../network/maintenance.md#第二和第三阶段还要做什么)跟踪。

[节点清单](../../node-rs/Cargo.toml) 声明 Rust 2024 和最低工具链 1.89。[节点源码](../../node-rs/src/main.rs) 以 Axum、Tokio 和 rustls 提供只读 HTTPS，包含旧 A 身份兼容、按来源和 Agent 分别验证主机名和资源读取授权、到期检查及本地审计逻辑。[Go 调用端](../../main.go) 已有来源标识、私网地址映射和按 Agent 选择服务身份的配置。能否跨语言互调由 [节点验收](../delivery/acceptance.md#节点互调验收) 判断。

统一语言有助于复用协议实现、简化构建和控制常驻开销。安全 Rust 能在编译时排除许多内存错误，身份校验、授权、持久化与故障恢复仍需独立验证。[本机回环对比](../delivery/results.md#go-与-rust-只读开销)中，单连接复用组 Rust 初始常驻内存低约 44%，复用连接时两者吞吐接近，每次新建 TLS 连接时 Go 更快。跨区表现需另测。

## 组件选择

| 范围 | 当前入口与替换目标 | 必须保留的行为 |
| --- | --- | --- |
| [独立节点包](../operations/node-install.md) | `node-rs` 提供 `cpilot`、`clusterpilot-network`、`clusterpilot-pack` 与 `clusterpilot-prepare`。旧 [Go CLI](../../cmd/cpilot/main.go) 和 [Go 打包程序](../../deploy/node/pack.go)留作行为参照 | 命令、输出、安装与验签升级、进程退出、系统服务、自动续期和 Linux 网卡过滤。更新程序保留设备身份与签名历史 |
| 互联与资格管理 | `node-rs` 提供成员资格、续期和设备维护入口。`web-rs` 提供 `clusterpilot-links`、`clusterpilot-peer-snapshot`、发布、登记及名册服务。旧 Go 连接工具和 Python 辅助实现仍留在仓库 | 成员本机生钥，复用[资格核对](../../node-rs/src/bin/clusterpilot-membership.rs)。正式单签与新版多管理机的授权来源、签名和状态隔离。[投票、同步与观察](../network/network-layer.md#本地复现与实现入口)继续独立验证 |
| 备用中继维护 | `clusterpilot-standby` 管理普通成员到独立中继的连接。`clusterpilot-relay-maintenance` 安装和检查无集群身份的 EasyTier 转发器 | 保留原身份与主连接，只处理白名单地址和单独中继。旧 standby Python 守护服务可按精确文件内容迁移，自动回退后需显式确认。不得将管理密钥交给纯转发节点 |
| 管理机与普通节点 | `node-rs` 提供 `clusterpilot` 管理服务、`clusterpilot-node` 目标服务和 `cpilot` 调用端 | 管理 Agent 与普通调用方按各自身份发起，目标节点独立验权。A 离线时已获授权的互调在有效期内继续。来源和目标按请求 ID 对账 |
| 引导与安装 | `node-rs` 提供 `clusterpilot-prepare`、`clusterpilot-bootstrap-install` 与设备管理 CLI。安装包在 SSH forced command 中使用短小 shell 引导段接收并解包，再由 Rust 安装器验证包清单、检查主机状态并安装服务。旧 Go 执行服务和 Python 打包器仅作行为参照 | 所有者批准后，只有独立执行服务可持有引导凭据并执行安装。管理 Agent、网页和普通节点均不获得该权限。重验 [A5、B1–B3](../delivery/archive-original.md) |
| 用户展示与交互页的后端 | `web-rs` 提供 `clusterpilot-web` 和 `clusterpilot-ui`。旧 Go 网关与 Python 页面、Pi 配置、对话桥接和历史查询实现仍作为行为参照 | 原页面与 Pi 可继续使用已有接口。保留浏览器信任、通行密钥、撤销、主体隔离与超时处理 |

管理控制器、用户展示与交互页和 HTTPS 网关的 Linux 暂存包由 [`build_project.sh`](../../deploy/peer/build_project.sh) 从 Rust 二进制和当前前端静态资源生成。包内服务单元与启动路径配套，包不包含主机设置、令牌、私钥、EasyTier 网络凭据、Pi 运行时或用户状态。Pi 扩展仍按宿主接口提供。构建成功不等于目标机安装或服务切换已验收。

**当前迁移状态。** 截至 2026-12-17，本地服务定义、默认 Rust 构建、节点维护、网页后端和近期候选包均有 Rust 入口。`build_globe.sh` 生成 Rust 网页维护与回执工具包；设备、监听、准入、连接观察、备用连接和纯转发器候选也使用 Rust。`build_links.sh`、`build_admission.sh` 和 `build_project.sh` 默认生成 Rust 候选。`build_project.sh` 为管理控制器、用户展示与交互页和 HTTPS 网关生成不含主机凭据的暂存包，尚未替代正式部署或既有切换流程。`build_links_legacy.sh`、`build_admission_legacy.sh`、`build_project_legacy.sh`、`build_continuity_legacy.sh`、`build_recovery_legacy.sh`、`build_status_legacy.sh`、`build_publishers_legacy.sh` 和 `build_review_legacy.sh` 只用于复建 r3–r11 历史包，其中按旧部署保留 Python 维护程序。普通候选构建不调用这些入口。正式机仍在使用原 r11 维护入口，本轮没有部署替换版本。

平台和版本实测统一记录在[本轮结果](../delivery/results.md#rust-迁移当前进展)。原生 Linux 与 QEMU 分开记录。TUN 过滤、业务拒绝和 EasyTier 路由可见性分别判定，拒绝一次请求不证明路由已消失。

**按运行用途划界。** 逐项追踪构建清单、系统服务、定时器、子进程和安装脚本。历史 [资格守护](../../deploy/peer/admission_guard.py)、[监控](../../deploy/peer/admission_monitor.py)、[设备续期](../../deploy/peer/device_publish.py)与[状态查询](../../deploy/peer/device_status.py)仍用于当前旧版服务的运维、行为核对和历史包复建。正式设备在经授权并完成回退验收的 Rust 切换前，继续按[正式运行手册](../operations/runbook.md)管理现有程序。新的候选运行入口必须使用上表列出的 Rust 程序，迁移完成前不能删除正式环境依赖的旧工具。仅供开发者使用的测试、基准和临时运维脚本可保留。浏览器与 3D 继续使用 Web 技术，新增前端代码优先 TypeScript。[Pi 扩展](../../pi/clusterpilot.ts)遵循宿主接口，外部 Agent Harness 由用户选择，[EasyTier](https://github.com/EasyTier/EasyTier/blob/v2.6.4/README_CN.md) 继续独立运行。

## 运行入口和状态归属

开发 Agent 用下表从请求找到服务、写入位置和核对方式。表内名称省略可执行文件的 `clusterpilot-` 前缀，单独的 `clusterpilot` 与 `cpilot` 保留全名。[候选文件清单](../../tests/rust_packages.py)按角色逐个核对可执行文件、服务、定时器与静态资源。旧版本编号只表达兼容对象，不指定新建网络的管理机。

| 谁发起，谁执行 | 原实现 → 默认 Rust 入口 | 读写边界 | 复验 |
| --- | --- | --- | --- |
| 获准的来源 Agent 请求读取，来源控制器发起 | 根目录 Go controller → `clusterpilot controller` | 本地主体与服务身份、成员登记、项目与容量审计。按主体和代次查历史，按请求 ID 对账 | [读取契约](../../tests/read_contract.py)、[握手和回包](../../tests/controller_transport.py)、[Go 对照](../../peer_test.go) |
| 目标节点执行读取 | Go node 和原 Rust 只读节点 → `clusterpilot-node` | 独立验权，读授权的容量和项目 HEAD，写审计、授权版本底线及签名窗口。仅隔离构建含固定预览 | [七天窗口](../../tests/device_window.py)、[项目交接](../../tests/preview_transfer.py) |
| 所有者准备引导材料，独立服务执行获准安装 | Python prepare、旧执行服务 → `prepare`、`clusterpilot-executor executor`、`bootstrap-install` | 只有执行服务接触限定 SSH 身份。受管机写自身配置与服务，来源端保留成员登记和审计。管理 Pi 无凭据 | [隔离引导](../../tests/bootstrap_package.py)、[无工具链安装](../../tests/clean_bootstrap.sh) |
| 发行方打包，设备所有者安装 | Go pack、cmd/cpilot → `pack`、`cpilot` | 发行方单独保管签名种子。设备只需包、指纹和摘要。安装元数据、当前链接、健康与事件记录留在本机 | [空白系统](../../tests/clean_node.py)、[节点包](../../tests/node_package.py) |
| 所有者指定管理机，管理机按多数决定 | `cpilot run` → `network`、EasyTier、Linux 过滤器 | 网络公钥、设备代次、决定、回执、租约与本机进程。业务事实不参与投票 | [管理机回归](../../scripts/check_network_managers.sh)、[十节点](../../tests/network_linux.py) |
| 旧部署的管理员分配资格，发布者执行 | Python guard、monitor、source → `membership`、`admission-guard`、`admission-monitor`、`admission-source`、`admission-maintenance` | 独立管理单签投影、资格文件、发布回报与维护备份。不能与多管理机日志双写 | [续期](../../tests/admission_renewal.py)、[资格兼容](../../tests/compat_membership.py) |
| 管理员预置发布者，获准设备发布 | Go 发布服务与 Python 辅助 → `provision`、`publication`、`publisher` | 服务端验公开投影。Mac 保持本机凭据边界，纯中继无发布权 | [发布回归](../../tests/network_publications.py)、网页 crate 发布模块测试 |
| 设备端签收身份，维护者换版 | 设备脚本 → `device`、`device-publish`、`device-status`、`device-maintenance`、`listener-maintenance` | 本机设备身份、签名名单、到期时间和回执，限定服务配置与回退文件 | [互验](../../tests/device_links.py)、[更新](../../tests/device_release_test.py) |
| 本机服务与定时器观察连接 | Go links、Python 采集 → `links`、`peer-snapshot` | 观察路径、状态和双方回执。上层只消费已归属的状态，不解析路由表 | [路径回归](../../tests/easytier_roster_paths.py) |
| 管理员配置独立备用路径 | Python standby、relay → `standby`、`relay-maintenance` | 前者只改获准连接器及守护服务，后者只改独立转发配置、过滤表和专用单元 | [旧版迁移](../../tests/standby_package.py)、[转发器](../../tests/relay_package.py) |
| 所有者在用户展示与交互页登录、查历史、调用 Pi | Go 网关、Python 页面服务 → `web serve`、`ui` | 网关保存所有者与浏览器信任，UI 进程读受限接口并保存模型配置和对话历史。可选 Pi 仍由宿主加载扩展 | 网页 crate 浏览器回归、[项目候选](../../tests/project_package.py) |
| 管理员管理候选，单独刷新只读回执 | Python 发布与回执脚本 → `project-maintenance`、`web-maintenance`、`receipts` | 切程序、静态文件和受控链接。保留本机所有者、权限、历史和配置。发布回执只从本机账本生成 | [项目包回退](../../tests/project_package.py)、[候选审查](../../scripts/check_rust_packages.sh) |

旧 `observer.sh` 与 `scripts/observer.py` 供原模型试验单独复建。开发用 Python、Go 对照、Node.js、交叉链接器与容器工具不随节点包分发。原网维护与新装分界见[运行手册](../operations/runbook.md#隔离验证-rust-候选服务包)。

## 模块如何划分

优先复用 `node-rs`。同一能力出现第二个使用者时再抽出公共模块，按实际依赖决定是否拆分 Cargo 工作空间。共享类型和校验逻辑时保留独立进程、身份、凭据目录和升级边界。

- **网络实现封装连接细节。** [连接、成员和路径](../network/network-layer.md#互联层向资源管理层提供什么)由互联层负责。业务代码使用稳定身份和已登记服务，现有地址配置留在网络适配处。
- **资源管理层负责授权和影响判断。** 由[统一的动作判断](access.md#授权与离线行为)和只读预演服务现有查询。高频业务事实不写进网络决定。固定预览继续使用隔离特性。
- **接口复用判断结果。** CLI、网页后端与 Agent 接口分别认证、转换输入和呈现结果。共用[按问题选信息的规则](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#每次只为一个判断增加信息)，保留各入口的权限差异。用[数据定义和回放](../frontend/data-model.md#后端交给页面的三项产物)检查一致性。

## 在隔离环境走完一次替换

1. **固定基线。** 核对 [仓库状态与历史验收](../delivery/results.md)，记录两个实现的版本、构建选项、依赖锁定信息和配置版本。Linux x86_64 与 macOS arm64 分开验。首次构建核对最低 Rust 版本和依赖兼容性。
2. **建立契约测试。** 用同一组输入对照现有 Go、Python 与 Rust 实现，核对成功、失败、请求 ID、时间格式和重启恢复。确认新旧日志可读，分别验证不同主体的可见结果与权限。写入、签发和安装用独立临时状态对照，避免重复执行。
3. **交叉运行。** 按[节点互调试点](../network/peer-trial.md)复验旧调用端到 Rust 目标，再由 Rust 调用端访问兼容的旧目标和现有 Rust 目标。比较 A 离线、不同身份和撤权后的结果。验证期间每份可写状态只由一个实现接管。
4. **比较开销。** 两版用发布构建，在相同硬件、网络路径、TLS、并发、日志持久性和负载下比较。分开记录空闲、回环、直连与中继，区分冷启动和连接复用。记录样本数、吞吐量、错误率、响应时间中位数与第 95 百分位、常驻内存、峰值内存、CPU、启动和退出耗时。单列 EasyTier 的开销。
5. **演练升级与回退。** 在隔离环境用完整安装包验证排空、重启、回退和新旧版本共存。保留原二进制、配置及可恢复的数据副本。权限范围扩大、记录缺失或超出资源预算时先修复再发布。旧实现不能表达新授权时停用相应动作，不得降级到更宽的权限。

**服务权限保留最近已接受的版本。** 启用带版本的 Rust 节点后，审计旁的 `.policy` 文件保存节点 ID、版本和授权摘要。重启、恢复配置或轮换令牌时仍使用同一份本地状态。用更高版本提交本次认可的规则。旧二进制可能不会检查该文件，回退前需独立复核权限并关闭旧版无法表达的调用。文件本身丢失或与整机同时回到旧快照时，本机无从得知最新版本，先从可信的管理记录核对。此机制不改变 EasyTier 的入网授权。

**r4 的兼容边界。** Go 调用端为读取设置绝对截止时间，原 Go 目标和新版 Rust 都能拒绝过期请求。C 的 B/observer 还要求提供截止、单独的签名确认和版本 2。旧版 Go 或 Rust 无法承接该权限。退回时需先用能理解当前状态的 Rust 程序切换到更高版本的仅 A 规则，条件见 [r4 回退](../operations/runbook.md#七天只读授权与版本历史)。正式构建不启用测试任务和页面组装特性。

## 比较主机名读取

在空闲的 macOS 或 Linux 测试机运行[本地基准](../../tests/read_benchmark.py)，需要 Python 3.9 及以上、可用的 `ps` 和支持 `-addext` 的 OpenSSL。两种实现共用一份临时 TLS 1.2 测试证书、相同主机名操作与持久化审计，各轮用单独进程与文件。只监听回环，不接入真实目录和网络。以下命令在仓库根目录运行。

```sh
bench_dir=$(mktemp -d)
go build -trimpath -o "$bench_dir/clusterpilot" .
cargo build --locked --release --manifest-path node-rs/Cargo.toml --bin clusterpilot-node
python3 -B tests/read_benchmark.py --go "$bench_dir/clusterpilot" \
  --rust node-rs/target/release/clusterpilot-node --repeats 4
```

每轮取进程初始常驻内存，热身 10 次，再比较单连接复用、四连接并发复用和单并发逐次新连。核对编号、状态、采样和审计。可加入 `--path direct`、`--path relay` 分别测 EasyTier 直连和中继，需要设置 `EASYTIER_BIN`。默认 `--path loopback`。在相同条件下可给两版都加 `--new-interval-ms 100`，限制逐次新连的起点间隔，吞吐含等待。保留逐轮 JSON 和各指标的轮次中位数。失败轮只供诊断，不能作为成功验收。该客户端绕过控制器，不能据此推算产品成功率。

用实际 Rust 控制器单独检查复用、强制新连和单次发送。下面的测试使用独立临时网络和身份，第一组故意阻塞握手或丢掉回复。将两条长测中的目标改为 `"$bench_dir/clusterpilot"` 并加 `--legacy-hostname` 可对照旧单凭据主机名接口。新目标也可按该方式检查旧配置。只读容量采用独立主体，旧兼容模式不新增读取权。

```sh
cargo build --locked --release --manifest-path node-rs/Cargo.toml --bin clusterpilot --bin clusterpilot-node
controller=node-rs/target/release/clusterpilot
node=node-rs/target/release/clusterpilot-node
python3 -B tests/controller_transport.py "$controller"
python3 -B tests/controller_transport.py "$controller" --reuse
for path in direct relay; do
  python3 -B tests/controller_transport.py "$controller" --path "$path" --node "$node" --count 1000
  python3 -B tests/controller_transport.py "$controller" --path "$path" --node "$node" --count 1000 --reuse
done
```

[分路径记录](../delivery/results.md#rust-迁移当前进展)区分控制器、只读目标和 EasyTier。跨区预算需另行测量。

## 验证入口

以下命令用于核对替换前的基线。现有 [Rust 依赖锁文件](../../node-rs/Cargo.lock) 与 [Go ↔ Rust 互调命令](../network/peer-trial.md#运行本地验证)供对照。迁移时更新[本地回归入口](../../scripts/check_local.sh)，让相同的场景覆盖 Rust 产物，不发布构建产物。

```sh
go test -count=1 -race ./...
go vet ./...
cargo fmt --manifest-path node-rs/Cargo.toml --check
cargo test --manifest-path node-rs/Cargo.toml --locked
cargo clippy --manifest-path node-rs/Cargo.toml --locked --all-targets -- -D warnings
cargo build --manifest-path node-rs/Cargo.toml --locked --release
```

按[整体替换验收](../delivery/acceptance.md#rust-整体替换验收)和[普通节点移除验收](../delivery/acceptance.md#普通节点移除验收)在[结果页](../delivery/results.md)记录环境、两版行为差异、资源对比及回退证据。若只验证了源码或单元测试，不能宣称已迁移生产节点。
