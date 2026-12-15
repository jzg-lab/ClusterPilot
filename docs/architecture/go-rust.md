# Rust 迁移路线与 Go 兼容

本页指导开发 Agent 选择迁移边界、对比实现和准备回退。用户同意适合的组件采用 Rust。**优先让 Rust 承担普通节点常驻服务**，保留 Go 兼容路径，用同一套协议和验收决定扩大范围的时机。[本机跨语言互调](../delivery/archive-trials.md#本地跨语言互调与慢请求回归)、[ARM64 Linux 隔离网](../delivery/archive-trials.md#linux-隔离网络直连与中继) 和 [单节点程序回退](../delivery/archive-trials.md#单个目标从-rust-回退到-go-再恢复) 已有证据，[B、C 与 Mac 已切至 Rust](../delivery/archive-releases.md#2026-12-13-只读服务与跨地域互调)。已完成[本机回环性能对比](../delivery/results.md#go-与-rust-只读开销)。按常驻内存、连接复用方式和权限边界选择实现，跨区开销另测。

## 已有起点

[节点清单](../../node-rs/Cargo.toml) 声明 Rust 2024 和最低工具链 1.89。[节点源码](../../node-rs/src/main.rs) 以 Axum、Tokio 和 rustls 提供只读 HTTPS，包含旧 A 身份兼容、按来源和 Agent 分别验证主机名和资源读取授权、到期检查及本地审计逻辑。[Go 调用端](../../main.go) 已有来源标识、私网地址映射和按 Agent 选择服务身份的配置。能否跨语言互调由 [节点验收](../delivery/acceptance.md#节点互调验收) 判断。

Rust 的所有权规则可以在编译时发现许多内存使用和并发错误，常驻服务可显式控制资源释放。Go 也有内存管理和并发检查。两者都需要正确的身份校验、授权逻辑、持久化和故障处理。网络路径、磁盘同步与模型调用都可能主导端到端耗时。

## 组件选择

| 组件 | 方向 | 进入条件或保留原因 |
| --- | --- | --- |
| [独立节点包](../operations/node-install.md) | [Go 命令行程序](../../cmd/cpilot/main.go)负责离线安装、验签升级、系统服务、进程和 Linux 专用网卡过滤。Rust 常驻服务负责身份、管理机确认、同步和互验 | 沿用独立进程，按固定命令交换有界 JSON。[配对签名](../../node-rs/src/network/pair.rs)、[双端路径](../../node-rs/src/network/observe.rs)和[合成样本](../../node-rs/src/network/sample.rs)由 Rust 核验。更新程序只切换发布目录，保留签名历史 |
| 多管理机网络变更 | 独立的 [Rust 网络程序](../../node-rs/src/bin/clusterpilot-network.rs)，目前只在隔离网验证 | [网络决定、投票、同步与观察](../network/network-layer.md#本地复现与实现入口)使用独立身份和目录。正式切换另验，不能将单机二进制回退当成管理机回退 |
| EasyTier 资格处理 | [Go 连接工具](../../deploy/web/cmd/clusterpilot-links/member_key.go)为成员本地生成密钥。[Rust 公共模块](../../node-rs/src/membership.rs)复用成员字段和运行资格核对 | 正式单签发布与新版多管理机流程可复用字段。两者的授权来源、签名和状态文件不能互换。组网私钥留在成员本机 |
| 普通节点的只读服务 | 首批采用 Rust | 先让 Go 调用 Rust，验证旧 A、授权方向、过期、拒绝和审计。保留旧 Go 节点用于回归 |
| 节点上的服务发现、采样和任务执行 | 新增常驻能力优先 Rust | 先明确能力声明、任务受理、取消、移除与恢复语义。分别限制权限，不把主机引导权带到普通节点 |
| 节点本地调用入口 | 先复用 Go，下一批评估 Rust | 在同一台普通节点上维护两种常驻进程的成本高时，考虑合并可共享的协议与存储层，保留身份边界 |
| 管理机 A 的主服务 | 现阶段保留 Go | 迁移价值以维护成本和实测瓶颈判断。管理逻辑与节点协议可独立升级 |
| 独立执行服务 | 独立保留，最后评估 | 引导与设备凭据隔离优先。任何替换均须重验原 A5、B1–B3，迁移节点无须同步迁移它 |
| 页面服务、Pi、3D 展示 | 保留现有对接，浏览器侧采用 Web 技术 | 后续可把重复的服务端状态计算移入共享接口。没有证据支持为 3D 显示额外引入 Rust 或 WebAssembly |
| EasyTier | 继续独立运行 | [上游已使用 Rust](https://github.com/EasyTier/EasyTier/blob/v2.6.4/README_CN.md)。节点应用更新不应中断私网 |

## 在隔离环境走完一次替换

1. **固定基线。** 核对 [仓库状态与历史验收](../delivery/results.md)，记录两个实现的版本、构建选项、依赖锁定信息和配置版本。Linux x86_64 与 macOS arm64 分开验。首次构建核对最低 Rust 版本和依赖兼容性。
2. **建立契约测试。** 对照 [Go 服务](../../service.go) 的现有只读路径，用同一组请求验证成功、失败、请求 ID、时间格式和重启恢复。Rust 扩展的多主体授权单独测试。确认新旧日志格式的可读性，不能用单主体 Go 实现替代多主体授权。
3. **交叉运行。** 保留 B 的 Go 调用入口，仅在试验 C 切换目标实现。按 [节点互调试点](../network/peer-trial.md) 验证控制服务离线和不同身份的结果。真机更改网络拓扑应另开试验，避免混淆原因。
4. **比较开销。** 两版用发布构建，在相同硬件、网络路径、TLS、并发、日志持久性和负载下比较。分开记录空闲、回环、直连与中继，区分冷启动和连接复用。记录样本数、吞吐量、错误率、响应时间中位数与第 95 百分位、常驻内存、峰值内存、CPU、启动和退出耗时。单列 EasyTier 的开销。
5. **小范围试用与回退。** 预先约定资源预算、允许的错误率与回退条件。先替换一台获准节点，依次验证排空、重启、回退和新旧版本共存。保留原二进制、配置及可恢复的数据副本。权限范围扩大、记录缺失或超预算均暂停扩展。旧实现不能表达新授权时停用相应动作，不得降级到更宽的权限。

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

使用工作区中的 [Rust 依赖锁文件](../../node-rs/Cargo.lock) 验证。不发布构建产物。完整的 Go ↔ Rust 互调命令见 [试点验证](../network/peer-trial.md#运行本地验证)。

```sh
go test -count=1 -race ./...
go vet ./...
cargo fmt --manifest-path node-rs/Cargo.toml --check
cargo test --manifest-path node-rs/Cargo.toml --locked
cargo clippy --manifest-path node-rs/Cargo.toml --locked --all-targets -- -D warnings
cargo build --manifest-path node-rs/Cargo.toml --locked --release
```

按[验收标准](../delivery/acceptance.md#普通节点移除验收)在[结果页](../delivery/results.md)记录环境、两版行为差异、资源对比及回退证据。若只验证了源码或单元测试，不能宣称已迁移生产节点。
