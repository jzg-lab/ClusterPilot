# 独立节点包 · 建网、接入和维护

本页供接手网络层的开发 Agent 和现场设备管理员使用。用户要在一台新服务器建网，让另一台服务器或 Mac 加入，再自行维护和升级。操作步骤在[随包中文手册](../../deploy/node/GUIDE.txt)，本页说明信任来源、权限、验收和排障。只对新建试验网络使用这些命令。旧 A 的正式网按[现行运行说明](runbook.md)维护。

## 下载和安装

从 [GitHub Release · node-v0.1.0-preview.12](https://github.com/jzg-lab/ClusterPilot/releases/tag/node-v0.1.0-preview.12) 选择与 `uname -sm` 相符的包。GitHub 自动提供的 Source code 只有源码。安装包内已经有四个程序、中文操作手册、EasyTier 许可及签名清单。首次试用请用两台能相互联系的测试设备，准备一个与现有网络不重叠的私有 /24，校准时钟。

| 设备 | 直接下载 | 服务管理与限制 |
| --- | --- | --- |
| 原生 Linux x86_64 | [linux-amd64 · 12](https://github.com/jzg-lab/ClusterPilot/releases/download/node-v0.1.0-preview.12/ClusterPilot-Node-linux-amd64-12.tar.gz) | 默认无 TUN，可选独立虚拟网卡和专用 nftables 表。支持生成 systemd 系统单元。ARM 模拟 x86_64 曾出现安装崩溃 |
| Apple Silicon Mac | [darwin-arm64 · 12](https://github.com/jzg-lab/ClusterPilot/releases/download/node-v0.1.0-preview.12/ClusterPilot-Node-darwin-arm64-12.tar.gz) | 无 TUN，支持生成登录用户的 LaunchAgent。尚未做 Apple 公证，受管设备请按本单位流程审批，不关闭系统防护 |

**先核对来源。** 通过可信渠道核对本平台[整包 SHA-256](../../deploy/node/releases/12/SHA256SUMS)和[试用发行公钥指纹](../../deploy/node/releases/12/RELEASE-PIN.txt)。Release 上的 [SHA256SUMS](https://github.com/jzg-lab/ClusterPilot/releases/download/node-v0.1.0-preview.12/SHA256SUMS) 和 [RELEASE-PIN.txt](https://github.com/jzg-lab/ClusterPilot/releases/download/node-v0.1.0-preview.12/RELEASE-PIN.txt) 可查传输错误，同站下载的文件无法独立证明发布者身份。公开包与先前本地试验包的摘要不同，原因见[公开归档记录](../delivery/results.md#公开归档复核)。

在**每台新设备**上用将来运行服务的账号执行下列命令。需要 `curl`、`tar` 和本机校验工具。脚本只适用于首次安装，要求 `~/Pilot-download-12` 和 `~/Pilot` 尚不存在。已安装的设备按[升级与退出](#升级与退出时保护什么)操作。下载或校验失败时暂停，检查原因并保留现场。

```sh
(
  set -eu
  umask 077
  base='https://github.com/jzg-lab/ClusterPilot/releases/download/node-v0.1.0-preview.12'
  case "$(uname -sm)" in
    "Linux x86_64") platform=linux-amd64; sha=6e43aa480e74f686f02d19fd31dd76739b53b4b79b3c7d418da77ebc990a89e4 ;;
    "Darwin arm64") platform=darwin-arm64; sha=72b7140438f836db70555174322054a556cecef1d551c6eb8f3ea4ab2186845d ;;
    *) echo "Unsupported platform" >&2; exit 1 ;;
  esac
  pin=9b2e60b5417f9b0378f09f9d77d6732639c7a809fc3ebde8040fe21e81751229
  file="ClusterPilot-Node-$platform-12.tar.gz"
  mkdir "$HOME/Pilot-download-12"
  cd "$HOME/Pilot-download-12"
  curl -fL --proto '=https' --proto-redir '=https' -o "$file" "$base/$file"
  if [ "$platform" = linux-amd64 ]; then
    printf '%s  %s\n' "$sha" "$file" | sha256sum -c -
  else
    printf '%s  %s\n' "$sha" "$file" | shasum -a 256 -c -
  fi
  tar -xzf "$file"
  ./clusterpilot-node/cpilot install "$HOME/Pilot" "$pin"
  "$HOME/Pilot/cpilot" doctor
)
```

确认最后一条结果包含 `"release":12`、`"state":"installed"` 和 `"bundle_verified":true`。离线安装可在可信设备下载，核对整包后带到目标机，按[随包手册第 1 节](../../deploy/node/GUIDE.txt)安装。保留原包用于修复，后续命令在每次新开终端时先执行 `P="$HOME/Pilot/cpilot"`。

## 让两台机器互认

以下步骤用 `first` 和 `second` 区分设备。大写占位符换成当前试验的真实值，文件通过已有的受信通道交换，指纹从发送方屏幕或另一可信渠道核对。所有者目录、私钥和安装目录始终留在原设备或受保护的备份中。

**1 · 首台建网。** 将 `192.168.1.20:20110` 换成首台实际拥有、第二台可达的 IPv4 地址和可用 TCP 端口。按实际位置设置站点名。示例中两台设备在同一站点。首台同时担任管理机、联系点和资格发布者。首次创建后妥善离线保管 `studio-owner`。

```sh
P="$HOME/Pilot/cpilot"
"$P" create studio first home 10.213.54.1 192.168.1.20:20110 "$HOME/studio-owner"
"$P" start
"$P" status
```

**2 · 第二台申请。** 用首台的完整 `network_pin` 替换 `NETWORK_PIN`，它包含网络名和所有者公钥。看到 `pending_approval` 后，仅将 `request` 指向的 `application.json` 交给管理机。申请在 10 分钟内有效。

```sh
P="$HOME/Pilot/cpilot"
"$P" join NETWORK_PIN second home 10.213.54.2
```

**3 · 管理机批准。** 在首台将 `APPLICATION` 换成收到的申请文件路径，`FINGERPRINT` 换成第二台显示的完整指纹。先执行 `inspect`，由人核对设备、地址、代次和期限，确认无误再继续。

```sh
"$P" inspect APPLICATION FINGERPRINT
```

```sh
"$P" approve APPLICATION FINGERPRINT "$HOME/studio-admission.json"
"$P" publications
```

**4 · 第二台接收决定。** 传回 `studio-admission.json`，将文件在第二台的路径填到 `HISTORY`，批准结果的完整 `head` 填到 `HEAD`。审批超时先查 `status`，丢失文件可用 `export` 重新导出，避免重复创建身份。

```sh
"$P" accept HISTORY HEAD
"$P" start
"$P" verify first
```

**5 · 首台反向核对。** 在首台执行 `"$P" verify second`。两端都应看到 `connected`、同一版 `head` 和相符的 `via`。刚启动时可等路由建立后复查。只有 `ready_local` 时按[排查表](#连不上时按哪一层查)检查。入网本身不会放开文件、终端或业务读取。

需要真实请求回执时，按[手册第 4 节](../../deploy/node/GUIDE.txt)在目标限时开放固定样本，核对两端本次请求编号，随即撤销并复测拒绝。准备常驻前先手工试通，再用 `service-file` 生成配置，核对账号和路径后由本机管理员登记。手工模式和系统服务只能选一种。正式迁移另按[切换条件](../delivery/acceptance.md#多管理机正式切换)执行。

### 谁能做什么

| 操作 | 发起与执行 | 核实位置 |
| --- | --- | --- |
| 安装或升级 | 本机设备所有者或获准管理员运行 `cpilot`。发行方签程序，目标机本地验签。目标机无需源码、Go、Rust、Pi 或网页 | `doctor`、`status`、本机 `events.jsonl` |
| 登记与换机 | 新设备本地生成控制密钥和组网密钥。任一现任网络管理机受理，其他管理机按当前规则自动确认 | 比较申请指纹、设备代次、`membership.head`、`saved` 和 `pending` |
| 任命及卸任 | 网络所有者持独立所有者目录签署完整新名单。提交端使用新旧管理组多数完成换届 | 受信成员逐端查 `managers`、`required`。掉线旧管理机恢复后应无法再提交 |
| 资格发布 | 所有者另行指定发布者并通过专用保密通道交付网络身份。网络管理程序仅同步成员公钥和期限等公开字段 | 管理机查 `publications` 及双端 `verify`。资格字段相符仍须核对真实握手 |
| 临时合成读取 | 目标操作人只授予指定来源，来源主动发起。一次最多一名来源，1 至 600 秒，0 表示撤销 | 来源看 `sample-status` 和发送记录，目标查收到的请求。正式业务权限独立 |
| 远程代办 | 本次只交付本机入口。原 A 上的管理 Pi 仅能按已授权目标调用原引导服务。持有引导凭据的执行服务按旧流程安装 | [原 Pi 接入](runbook.md#让-pi-接入一台获准的新服务器)。新版 Pi、批量安装和用户展示与交互页的配对功能待接入 |

## 连不上时按哪一层查

| 观察 | 能说明什么 | 下一步 |
| --- | --- | --- |
| `installed`、`pending_approval` | 只有程序，或只生成了申请 | 核对机器和网络身份。申请过期前已批准的结果可以延后取回。未批准时用 `reissue` 重新申请 |
| `approved_stopped`、`unconfirmed` | 已认可本地记录，尚无新鲜运行状态 | 核对服务管理方式、当前版本、端口占用、受信时间和故障原因。需要换址时按手册导入新历史并明确采纳地址 |
| `ready_local` | 本机服务已就绪 | 查 `discovery` 的联系点会话和成员路由。只有本机时检查首台是否在线、联系点监听、出口以及至少一个可达发布者 |
| `publications` 报不符或失联 | 当前发布者可能尚未加载最新决定，或者本次没有拿到可信响应 | 分开核对签名历史、生成文件、运行进程、发起方身份。纯中继不持发布资格 |
| `verify` 返回 `connected` | 同版签名回执和两端当前握手及路径证据匹配 | `via` 为 `direct` 或中继 ID。再用单独授权的读取检查实际服务。跨 SSH 试验必须注明底层转发 |
| `sample-status` | 本机最近一次已发起的合成读取，以及上次已确认成功。两条记录可能对应不同目标 | 只认本次目标和编号。无应答保留 `unconfirmed`，明确拒绝为 `denied`。历史不能充当在线证明 |
| `expired`、`retired` | 本机发现期限失效或当前身份已退出 | 不绕过校验。通过有效管理组核对、续期或按新代次申请。旧机离线时本地可能仍保留上一版 |

**端口与路径。** 管理机复用成员同步端口。默认无 TUN，私网服务经本机回环转发。首台明确选择可达的联系入口，普通成员只主动连接。互相直连需要可达入口，按需在成员本机启用 `listener`。禁止把 RPC 端口、私网同步服务或旧执行服务直接暴露到公网。试用包关闭 UPnP、外部 STUN 和 TCP、UDP 自动打洞。不能推断任意两台 NAT 后的机器都能直连。签名的 `contacts` 列表只指定候选，实际路径由 EasyTier 选择后双端核对。

**冷启动。** [本机恢复逻辑](../../cmd/cpilot/discovery.go)只作用于启动阶段仅主动连接的非发布成员。联系点有会话或其指定 TCP 端口响应，且连续三次观测没有任何成员路由时，再复查同一版本，最多两次重新启动本机连接进程。已观察到其他成员路由、发布者、监听者不会触发这项重试。重试不签发资格，不能替代发布者。核对本机事件 `retry_discovery`、`discovery` 及新的双端请求。原网故障按[原网 P7 顺序](../network/peer-trial.md#原网冷启动的排查顺序)单独处理。

## 升级与退出时保护什么

- 发布版本保存在 `releases/`，`current` 指向运行版本，`install.json` 记录最近已经确认的版本及最高序号。验签、文件校验和启动自检通过后才切换。节点正在运行时还要等本地健康回报。安装程序在确认前中断，守护进程或后续维护命令会按已提交记录恢复。终端超时先查 `doctor`、`status` 和 `verify`。
- [回退与修复](../../cmd/cpilot/release.go)只更新程序文件。升级目录不能替代设备目录。保留设备身份、撤权记录和投票历史，避免两台系统用同一个设备目录投票。离线安装的版本需启动后另验。当前只验证相同状态格式的版本互退。
- 当前发布期限最长七天，按 `status` 的到期时间在第 5 天安排管理机主动 `renew`。程序在不足两天时提示 `renewal_due`，没有自动永久续签。成员凭据自生成起 365 天，实际期限取两者较早值。原 A 的低风险业务授权独立计算。失去多数前要先换届，不能靠复制旧盘补足票数。
- `uninstall keep-state` 仅卸载本机程序。先撤销服务许可、交接职责，再用 `retire` 移出成员并验证各发布点与接收端。被移除设备带旧状态回来时，旧地址仍可能可见。核对 `retirement`、实际拒绝、已有连接及无关请求，不能凭移除命令宣布全网撤权。共享发布凭据已泄露时需另行轮换。详见[退网验收](../network/member-lifecycle.md#撤权怎样才算生效)。

## 怎样复验

### 只用公开的第 12 版

在 [main 分支](../../README.md)的仓库根目录用 [node_package.py](../../tests/node_package.py) 复验。此选项在发布标签之后补充。只需一个核验过的归档、Python 3 和 `tar`。下例沿用[安装步骤](#下载和安装)留下的文件，测试另建临时目录，不读取 `~/Pilot` 中的身份，不需要旧版本或正式网络。

```sh
case "$(uname -sm)" in
  "Darwin arm64") platform=darwin-arm64 ;;
  "Linux x86_64") platform=linux-amd64 ;;
  *) echo "Unsupported platform" >&2; exit 1 ;;
esac
file="ClusterPilot-Node-$platform-12.tar.gz"
pin=$(cat deploy/node/releases/12/RELEASE-PIN.txt)
sha=$(awk -v file="$file" '$2 == file {print $1}' deploy/node/releases/12/SHA256SUMS)
python3 -B tests/node_package.py --smoke "$HOME/Pilot-download-12/$file" "$pin" --sha256 "$sha"
```

默认在同机回环启动两个节点，检查新建、申请、批准、两端互认、首次拒绝、临时读取、撤回后明确拒绝和卸载。成功输出 `verified both peers and withdrew sample`、对应请求编号和 `clean exit`。仅验证两个临时节点，不能据此判定跨机网络可靠。

Linux 同机测试若超时，先看两端的 `contacts` 和 `routes` 计数。在[已获准的隔离测试机](../delivery/results.md#发布后从公开入口复验)上可在 `--smoke` 后加 `--mode userspace`，要求 root 和 iproute2。此模式在两个独立的网络命名空间内复现无 TUN 配对，没有默认路由。它与宿主网络上的回环试验分别记录。日常安装和两台实体机器间的配对不需要测试脚本或这些额外权限。

### 用两版归档复验升级

[黑盒脚本](../../tests/node_package.py)只依赖受信的两个压缩包、独立校验值和测试环境工具。Python、网络命名空间工具及 systemd 测试工具只供验收使用。日常运行无需 Python。使用全新的临时目录、随机设备 ID 和隔离网段。Linux 模式限获准的测试机，要求 root、iproute2、TUN 和 nftables。不要指向正式实例。

```sh
# 从受信发布记录设置 OLD、NEW、PIN、OLD_SHA、NEW_SHA，前两项为归档路径
python3 -B tests/node_package.py "$OLD" "$NEW" "$PIN" --sha256 "$OLD_SHA" "$NEW_SHA" --mode loopback
python3 -B tests/node_package.py "$OLD" "$NEW" "$PIN" --sha256 "$OLD_SHA" "$NEW_SHA" --mode userspace
python3 -B tests/node_package.py "$OLD" "$NEW" "$PIN" --sha256 "$OLD_SHA" "$NEW_SHA" --mode tun --systemd
python3 -B tests/node_package.py "$NEW" "$NEW" "$PIN" --sha256 "$NEW_SHA" "$NEW_SHA" --mode tun --routes
python3 -B tests/node_package.py "$NEW" "$NEW" "$PIN" --sha256 "$NEW_SHA" "$NEW_SHA" --mode tun --discovery
python3 -B tests/node_package.py "$NEW" "$NEW" "$PIN" --sha256 "$NEW_SHA" "$NEW_SHA" --mode tun --failover --repeats 6
```

- 第一个命令适用于 Mac，也可在 Linux 普通用户的隔离回环中执行。后五个只在获准的 Linux 测试环境运行。前两份包必须匹配平台和发行公钥。升级流程起点用第 11 版，后三个网络场景用第 12 版。
- `--systemd` 校验生成的单元并在独立网络命名空间启动临时服务，设置运行时限，最后停止。它不登记开机启动。脚本中的重启指进程重启。Mac 只核对生成的 plist 及手工起停。
- 复验跨主机时，两端各自按手册安装。若用已有维护通道承载试验，首台用回环联系地址并在两端创建和加入命令末尾加 `loopback`，两端用不同 `port=N`。仅转发首台的一个联系端口，保持相同的本机回环地址与端口。仍需分别核实申请、批准、双端路径和新请求。结束立即撤销转发和临时身份。原生出口复验去除回环参数与维护通道转发。
- 用[验收口径](../delivery/acceptance.md#独立安装与维护)分别记录系统、路径、包摘要、申请指纹前缀、名册版本、两端请求、失败时间和清理。参考[本次结果](../delivery/results.md#独立节点包验收)。

## 维护者怎样构建下一版

在可信构建机上使用仓库要求的 Go、Rust 及目标工具链。准备已核验的官方 EasyTier 2.6.4 二进制目录。Linux 目标为 `x86_64-unknown-linux-musl`，Mac 目标为 `aarch64-apple-darwin`。跨平台构建需配置相应的 C 编译器、归档工具和链接器。可在目标平台原生构建。脚本使用 `shasum` 校验上游文件，归档由 Go 标准库生成。

```sh
# 仅为全新的发行渠道创建一次密钥。已有发行渠道沿用受保护的原签名材料
umask 077
go run ./cmd/cpilot signing-key /private/issuer/new.seed
# SEED 是受保护的绝对路径。输出目录必须不存在，序号大于此前已发的最高版本
EASYTIER_BIN="$LINUX_ET" bash deploy/node/build.sh linux-amd64 "$SERIAL" "$SEED" "$LINUX_OUT"
EASYTIER_BIN="$MAC_ET" bash deploy/node/build.sh darwin-arm64 "$SERIAL" "$SEED" "$MAC_OUT"
```

[构建脚本](../../deploy/node/build.sh)校验固定的上游摘要，生成 Ed25519 签名和公钥指纹。[打包器](../../deploy/node/pack.go)离线复核签名、平台、序号和逐项摘要，按固定顺序与权限写入七个文件，省略本机账号和文件时间。目标归档已存在时停止。私有签名种子仅留在发行端的独立私有目录。正式发行另行建立信任和保管安排，不能沿用试验签名。交付前核对压缩包只有四个程序、说明、许可证和签名清单，独立交付可信摘要与指纹。
