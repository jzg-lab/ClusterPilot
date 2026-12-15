# 自研后端与设备端全面迁移到 Rust

本页指导开发 Agent 直接替换当前产品实现，核对运行依赖和回退边界。**2026-12-16 用户决定将现有自研后端、设备端和命令行工具全部迁到 Rust，包含互联层。** 后续自研核心功能统一用 Rust 编写，覆盖集群管理、资源采集、信息组织、任务执行和对外接口。

**范围已经确定。** 各组件可按依赖顺序开发和测试，无需逐层批准或等待某个试点决定是否继续。交付目标是让默认构建、安装包和服务入口都使用 Rust 实现。旧版用于行为对照和必要的回退，避免长期维护两套生产实现。替换源码不改变正式网的管理名单、授权或部署。真机切换仍由所有者决定。

## 已有起点

[B、C 与 Mac 的只读服务已切至 Rust](../delivery/archive-releases.md#2026-12-13-只读服务与跨地域互调)。已有[本机跨语言互调](../delivery/archive-trials.md#本地跨语言互调与慢请求回归)、[ARM64 Linux 隔离网](../delivery/archive-trials.md#linux-隔离网络直连与中继)和[单节点程序回退](../delivery/archive-trials.md#单个目标从-rust-回退到-go-再恢复)记录。原网冷启动、撤权和跨物理机验证的缺口继续按[网络路线](../product/roadmap.md#第二和第三阶段还要做什么)跟踪。

[节点清单](../../node-rs/Cargo.toml) 声明 Rust 2024 和最低工具链 1.89。[节点源码](../../node-rs/src/main.rs) 以 Axum、Tokio 和 rustls 提供只读 HTTPS，包含旧 A 身份兼容、按来源和 Agent 分别验证主机名和资源读取授权、到期检查及本地审计逻辑。[Go 调用端](../../main.go) 已有来源标识、私网地址映射和按 Agent 选择服务身份的配置。能否跨语言互调由 [节点验收](../delivery/acceptance.md#节点互调验收) 判断。

统一语言有助于复用协议实现、简化构建和控制常驻开销。安全 Rust 能在编译时排除许多内存错误，身份校验、授权、持久化与故障恢复仍需独立验证。[本机回环对比](../delivery/results.md#go-与-rust-只读开销)中，单连接复用组 Rust 初始常驻内存低约 44%，复用连接时两者吞吐接近，每次新建 TLS 连接时 Go 更快。跨区表现需另测。

## 组件选择

| 范围 | 当前入口与替换目标 | 必须保留的行为 |
| --- | --- | --- |
| [独立节点包](../operations/node-install.md) | 将 [cpilot](../../cmd/cpilot/main.go) 及[打包程序](../../deploy/node/pack.go)迁到 Rust，复用现有 [Rust 网络程序](../../node-rs/src/bin/clusterpilot-network.rs) | 命令、输出、安装与验签升级、进程退出、系统服务、自动续期和 Linux 网卡过滤。更新程序保留设备身份与签名历史 |
| 互联与资格管理 | 将 [Go 连接工具](../../deploy/web/cmd/clusterpilot-links/main.go)、发布与登记工具、[网络管理逻辑](../../deploy/web/network.go)和 [Python 运行服务](../../deploy/peer/admission_source.py)迁到 Rust | 成员本机生钥，复用[资格核对](../../node-rs/src/membership.rs)。正式单签与新版多管理机的授权来源、签名和状态隔离。[投票、同步与观察](../network/network-layer.md#本地复现与实现入口)继续独立验证 |
| 管理机与普通节点 | 将 [Go 主服务和调用端](../../service.go)、[容量筛选](../../resources.go)、[项目查询](../../projects.go)、授权与审计迁到 Rust，复用已有 Rust 目标服务 | 管理 Agent 与普通调用方按各自身份发起，目标节点独立验权。A 离线时已获授权的互调在有效期内继续。来源和目标按请求 ID 对账 |
| 引导与安装 | 将[独立执行服务](../../executor.go)及[成员登记](../../bootstrap.go)迁到 Rust | 所有者批准后，只有独立执行服务可持有引导凭据并执行安装。管理 Agent、网页和普通节点均不获得该权限。重验 [A5、B1–B3](../delivery/archive-original.md) |
| 用户展示与交互页的后端 | 将 [Go 网关](../../deploy/web/main.go)、登录与会话、[Python 页面服务](../../ui/server.py)、[Pi 配置](../../ui/pi_config.py)、[对话桥接](../../ui/pi_chat.py)和[历史查询](../../ui/peer_history.py)迁到 Rust | 原页面与 Pi 可继续使用已有接口。保留浏览器信任、通行密钥、撤销、主体隔离与超时处理 |

**按运行用途划界。** 逐项追踪构建清单、系统服务、定时器、子进程和安装脚本。包括 [资格守护](../../deploy/peer/admission_guard.py)、[监控](../../deploy/peer/admission_monitor.py)、[设备续期](../../deploy/peer/device_publish.py)与[状态查询](../../deploy/peer/device_status.py)在内，凡是产品运行、安装或维护必需的自研 Go、Python 程序都要替换。仅供开发者使用的测试、基准和临时运维脚本可保留。浏览器与 3D 继续使用 Web 技术，新增前端代码优先 TypeScript。[Pi 扩展](../../pi/clusterpilot.ts)遵循宿主接口，外部 Agent Harness 由用户选择，[EasyTier](https://github.com/EasyTier/EasyTier/blob/v2.6.4/README_CN.md) 继续独立运行。

**接手先做。** 按[本轮改造任务书](../delivery/rust-refactor.md)替换表中全部入口，同步构建与服务定义，按[整体验收](../delivery/acceptance.md#rust-整体替换验收)核对实际产物。

## 模块如何划分

优先复用 `node-rs`。同一能力出现第二个使用者时再抽出公共模块，按实际依赖决定是否拆分 Cargo 工作空间。共享类型和校验逻辑时保留独立进程、身份、凭据目录和升级边界。

- **网络实现封装连接细节。** [连接、成员和路径](../network/network-layer.md#互联层向集群层提供什么)由互联层负责。业务代码使用稳定身份和已登记服务，现有地址配置留在网络适配处。
- **集群服务执行授权和影响判断。** 由[统一的动作判断](system.md#授权与离线行为)和只读预演服务现有查询。高频业务事实不写进网络决定。固定预览继续使用隔离特性。
- **接口复用判断结果。** CLI、网页后端与 Agent 接口分别认证、转换输入和呈现结果。共用[按问题选信息的规则](resource-model.md#每次只为一个判断增加信息)，保留各入口的权限差异。用[数据定义和回放](../frontend/data-model.md#后端交给页面的三项产物)检查一致性。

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

每轮先取进程初始常驻内存，再热身 10 次，分别测单连接复用、4 连接并发复用、单并发每次新建连接。检查每个 ID、返回状态、采样和审计，失败时整轮作废。保留逐轮 JSON 和各指标的轮次中位数。记录工具链、硬件、连接方式和[结果](../delivery/results.md#go-与-rust-只读开销)。跨区直连和中继要分别统计，不能把回环结果当成链路预算。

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
