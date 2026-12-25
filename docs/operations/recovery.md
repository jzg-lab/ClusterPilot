# 备用中枢与项目助手的配置

这份说明给准备隔离验收或部署的开发 Agent。用户说「每小时把中枢备份到 B，主站出问题时还能查资源」，所有者先指定主站、备用机和全部观察端，运维人员分别准备独立网络入口、证书和私有配置。用户通过用户展示与交互页选择目标、保存计划、查看进度和演练。管理 Pi 不保管这些凭据，也不决定何时接管。

**当前只在隔离环境验收。** 下文的 A、B、C、D 是角色示例。已有网络联系点或中继身份不会赋予这些职责。部署前核对[权限边界](../architecture/access.md#备用站的权限)和[本轮结果](../delivery/results.md#备用中枢与外部助手)。正式站 web26 沿用[原运行说明](runbook.md#真实项目认知网络发布)。

## 先准备程序

本轮扩展多设备工作区使用的 [Go 网关](../../deploy/web/main.go)。Rust 候选网关、独立节点试用包和正式站不会随源码更新。用同一份受信源码在目标平台构建，示例在仓库根目录运行。把产物放到新的受控目录，先比对版本和摘要，再交给服务账号，不能覆盖运行中的站点。

```sh
: "${stage:?请先指定空的绝对路径}"
cargo build --locked --release --manifest-path node-rs/Cargo.toml \
  --bin clusterpilot-services --bin clusterpilot-cognition --example cognition_world
(cd deploy/web && go build -mod=readonly -trimpath -o "$stage/clusterpilot-web" .)
npm run build:web --prefix ui -- --cognition
```

上面 `stage` 是事先指定的空目录绝对路径。默认 Rust 输出目录是 `node-rs/target/release`，项目助手在 `examples/cognition_world`。网关与清单程序需要同版。B 只预装网关、`clusterpilot-services` 和受信的 `ui/web-dist/cognition.html`、`static/cognition.js`、`static/cognition.css`、`static/terrain.bin`，保持相对目录。C、D 只需网关。C、D 无需网页、采集程序或备份库。预留一次完整展开和一次校验的磁盘空间。设备清单比工作区大时还要核实主站的临时快照空间及服务内存限额。

## 主站配置

原网网关从多设备工作区读取 `services.sqlite`，只有发布确认文件有效才接受新操作。管理员将下列两份文件分别放在对应用途的私有目录，允许只启用一项。配置使用绝对路径、普通文件、权限 0600 或更严，不接受额外字段。受信服务只能读取获准数据。网页不能指定程序、路径、密钥或任意备份地址。

- **项目助手** 通过 `CP_HARNESS_CONFIG` 指定。按[真实工作树说明](../delivery/cognition-handoff.md#给真实项目接入-mcp)在实际执行主机登记一个独立工作区。也可由该受限账号在干净目录运行 `cognition_world pilot local 新工作区绝对路径 获准工作树绝对路径`，再运行 `cognition_world pilot list 工作区绝对路径` 核对项目名和副本号。工作区需可写，工作树只给必要的 Git 读取权。跨机路径不适用。网关不能访问个人主目录时，使用单独获准的项目副本。首次建议只配 `view` 和 `copy-101`。下列示例还开放 AI 项目知识的查阅与整理上限，仍需所有者逐次签发。
- **备份** 通过 `CP_RECOVERY_CONFIG` 指定。预先核对备用机的保管范围。默认只收设备与项目登记、服务清单、归属、清单回执和现有自检计划。只有在单独批准独立项目知识、两份日志和版本回执异地保存后才启用 `include_project`。这要求前述项目助手可用。可选 `pi_export` 是管理员提供的已脱敏 JSON 的绝对路径，最多 16 MiB，原样归档。程序只检查格式和大小，无法识别正文里的秘密。不要指向真实会话库或模型配置。

项目助手配置样例

```json
{
  "binary": "/opt/clusterpilot-web/cognition_world",
  "workspace": "/var/lib/clusterpilot-web/project-mcp",
  "scopes": ["view", "copy-101", "recall", "learn", "recall+copy-101"]
}
```

备份配置样例

```json
{
  "primary": "A",
  "health": "<A 的健康检查凭据>",
  "targets": [
    {"name": "B", "url": "https://standby.example.invalid:8443", "secret": "<A 到 B 的上传凭据>"}
  ],
  "include_project": false
}
```

示例占位符都无效。通过专用凭据入口分别生成 32 个随机字节，取 64 位小写十六进制作为每一项机器凭据和存储密钥，互不复用。同一通道的两端配置同一值。所有检查端仅持有 A 的健康检查凭据，不持有 A 的业务授权。B 的登录口令另行生成高熵随机值，保存其原始文本无换行的 SHA-256 小写十六进制摘要为 `owner_digest`。此入口必须使用随机强口令，禁止复用主站口令。B 的存储密钥和登录口令分开异地保管。丢失储存密钥会失去归档。轮换前保留旧密钥和完整旧目录，另开新目录并重新演练。

现有 [systemd 网关](../../deploy/web/clusterpilot-web.service)使用动态用户。可在管理员审核的覆盖配置里按需交付文件。未启用的项目省略对应两行。凭据文件由服务管理器装入只读私有目录，参见 [systemd 凭据说明](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html#Credentials)。

```ini
[Service]
LoadCredential=recovery.json:/etc/clusterpilot/recovery.json
Environment=CP_RECOVERY_CONFIG=%d/recovery.json
LoadCredential=harness.json:/etc/clusterpilot/harness.json
Environment=CP_HARNESS_CONFIG=%d/harness.json
```

## 观察端和备用机

备用站要能在 A 彻底断电时独立访问。检查域名、路由、证书和登录均不能依赖 A。示例使用独立 HTTPS 端口，按环境替换。服务端自己终止 TLS，证书需被调用端信任，外部地址必须与实际 Host 一致，不带路径或尾斜杠。主站域名应与网关构建时的站点一致。B 到观察端和各端到 A 的路由要独立核实。

观察端 C 配置样例。D 同样配置，分别更换名称、地址、证书和 B 到 D 的专用凭据。观察端只接受 B 对已登记主站的本轮核对请求。

```json
{
  "name": "C", "url": "https://observer-c.example.invalid:8443", "listen": ":8443",
  "certificate": "/etc/clusterpilot/tls/fullchain.pem", "tls_key": "/etc/clusterpilot/tls/key.pem",
  "secret": "<B 到 C 的凭据>",
  "primary": {"name": "A", "url": "https://primary.example.invalid", "secret": "<A 的健康检查凭据>"}
}
```

备用机 B 配置样例

```json
{
  "name": "B", "url": "https://standby.example.invalid:8443", "listen": ":8443",
  "certificate": "/etc/clusterpilot/tls/fullchain.pem", "tls_key": "/etc/clusterpilot/tls/key.pem",
  "secret": "<A 到 B 的上传凭据>",
  "primary": {"name": "A", "url": "https://primary.example.invalid", "secret": "<A 的健康检查凭据>"},
  "witnesses": [
    {"name": "C", "url": "https://observer-c.example.invalid:8443", "secret": "<B 到 C 的凭据>"},
    {"name": "D", "url": "https://observer-d.example.invalid:8443", "secret": "<B 到 D 的凭据>"}
  ],
  "storage": "/var/lib/clusterpilot-recovery/vault",
  "binary": "/opt/clusterpilot-web/clusterpilot-services",
  "assets": "/opt/clusterpilot-web/public",
  "key": "<B 独立存储密钥>",
  "owner_digest": "<B 独立登录口令的摘要>"
}
```

在独立受限账号下运行 `clusterpilot-web witness 观察端配置绝对路径` 或 `clusterpilot-web rescue 备用机配置绝对路径`。可参考[服务模板](../../deploy/web/clusterpilot-recovery@.service)，实例名只用 `witness` 或 `rescue`，分别读取 `/etc/clusterpilot/witness.json` 或 `/etc/clusterpilot/rescue.json`。事先创建同名服务账号及组 `clusterpilot-recovery`，允许读取本机专用 TLS 文件和受信程序。B 的存储目录必须私有且可写，不能与网站静态文件或主库共用目录。模板仅供审核，未自动安装。

## 如何接管和回到主站

1. 在用户展示与交互页打开「我的资源 → 备份与恢复」。选目标和每小时、每 6 小时、每天或仅手动。保存自动计划后一分钟内首次执行。失败后五分钟再尝试，保留上次成功时间。选择仅手动可停定时传送，已有备份和独立探测仍会保留。切换备用机前要核实新目标可恢复，并安排旧目标停止独立接管。
2. 按「立即备份」，查看备份时间、数据块传输量和下次计划。点「演练恢复」核实最新副本能由同版清单程序打开。提前收藏备用站独立网址，通过独立的 `owner` 登录，打开 `/?status` 看 A、B 和各观察端的判断。检查记录写到 B 本机日志，不会向外部聊天工具发送通知。
3. B 每分钟检查一次 A 的真实工作区。连续两轮连接失败后，才同时请全部已配置观察端访问同一个 A。每次直查最长 8 秒，收齐观察端本轮答复最长 12 秒。任何一端能访问、未作答、身份不符、解析失败、授权错误或旧轮回复都不触发接管。握手成功且挑战匹配时只将 204 视为可用、503 视为明确失败，发布保护的 409 保留未知。连接拒绝或对主站探测本身超时属于访问失败，观察端没有回话属于未知。全部明确失败后 B 再直查 A，仍失败才展开最新可验证副本。已损坏的版本跳过。查看页面上实际使用的数据时间。
4. A 恢复且 B 直接核实正常时，B 收起临时副本，已打开的备用页在下一次状态同步后转回状态页。数据不反写，不自动重放任务，不切 DNS。若故障期间部分观察端恢复连接，已开启的副本仍保持只读并提示当前判断。**不能从全体访问失败推断旧主已停写。**
5. 需要离线取回时，用独立隔离的保管目录副本，或由所有者安排停止备用进程后，在同一受限账号下运行 `clusterpilot-web restore 备用机配置绝对路径`。该命令取得独占锁，在存储目录下新建私有 `restored-*/data`，打印时间戳和路径，不覆盖原文件。目录中有未加密的数据，核实后按所有者要求妥善保管。核对清单、归属、自检计划、项目日志和已收回执，再人工判定未完成事项。重新启用写服务前须隔离旧主写入、核对撤权和备份时间之后的变化、重新登记工作树、重新签发权限并由所有者确认。独立项目归档用于离线核对，不会自动接入副本或启用 MCP。

**存储边界。** [主站](../../deploy/web/backup.go)对运行中的 SQLite 做[一致快照](../../node-rs/src/bin/services/snapshot.rs)，剥离设备采集权限、外部助手凭据和工作树路径。各库有各自的快照点，跨库与自检计划不提供全局事务。上传仅发欠缺的压缩块，[备用机](../../deploy/web/archive.go)用独立密钥加密块和版本清单。最多 4096 块，最多约 1 GiB 原始数据。通常保留七天，至少留两代。损坏的旧版本清单会暂停清理并记录日志，先保全旧目录再处理，不能直接删块。默认不复制操作系统、项目源码、应用业务数据、个人登录态、网络签发材料、助手会话或运行中任务。小版本无变化时只校验已有块。首次、更改、间隔至少一天后的下一次备份和手动演练会实际展开校验，待命期间只运行探测和接收程序。
