# 现行运行说明

新建隔离网络或维护 `cpilot` 试用实例时，直接看[独立节点包](node-install.md)。本页中的正式机、签名和服务目录都与试验包分开。

本页供开发 Agent 复现原两轮 MVP 的主机名查询、A 与受管节点部署、独立执行服务接入和用户展示与交互页。初始部署说明保留 2026-12-11 的配置，当前网页入口见[真实项目认知网络发布](#真实项目认知网络发布)，节点版本见[常驻中继和调用端恢复](#常驻中继和调用端恢复)，操作前核对现场。成员之间独立调用的目标见 [节点互调试点](../network/peer-trial.md)。管理员分别授予入网权和查询权，Pi 在 A 发起请求，目标设备读取本机信息。按 [MVP 验收标准](../delivery/acceptance.md)判断是否通过，在[验证结果](../delivery/results.md)核对执行记录。

**网络操作范围。** 本页维护原网 A 管理入口和现有服务。独立的 [Rust 多管理机程序](../network/network-layer.md#哪些已经在用)仍在隔离验证，不能直接使用正式目录或向原网双写。处理原网冷启动先查[失败窗口](../delivery/results.md#额外一次冷启动窗口)与[排查顺序](../network/peer-trial.md#原网冷启动的排查顺序)。管理机切换按[迁移验收](../delivery/acceptance.md#多管理机正式切换)另行安排。

**开发版备份和外部助手。** 按[备用中枢与项目助手的配置](recovery.md)准备独立的 HTTPS 入口、清单读程序、备用存储和获准工作区。这里的原网联系点切换、发布回退和独立中枢容灾是三项不同操作。下文的旧命令不会自动启用新功能。

## 隔离验证 Rust 候选服务包

所有者批准在空白隔离系统安装时，开发 Agent 用下列流程复验。正式 A 和已部署的 r11 不使用这组命令。新建节点网络只需[独立节点包](node-install.md)。候选清单、部署角色和旧版入口的对应关系见[架构说明](../architecture/go-rust.md#运行入口和状态归属)。

**开发机构建。** 准备仓库锁定依赖、macOS arm64 与 Linux x86_64 musl 工具链、Node.js 与 UI 依赖、`rsync`、`file` 和 `shasum`。在 Mac 上另用 `otool -L` 校验 Mac 产物的直接依赖。将 `EASYTIER_BIN` 指向已核验的 macOS arm64 EasyTier 2.6.4 目录，`EASYTIER_LINUX_AMD64` 指向相同版本的 Linux x86_64 目录。采用 Zig 链接时按[节点构建说明](node-install.md#维护者怎样构建下一版)设置 `CLUSTERPILOT_ZIG`。输出路径必须全新。

```sh
work=$(mktemp -d)
bash scripts/check_rust_packages.sh "$work/candidates"
python3 -B tests/rust_packages.py "$work/candidates"
```

**测试机运行。** 仅使用专用、可销毁的 Docker Linux 虚拟机。设置 `CP_OFFLINE_TEST_IMAGE` 指向受信本地 amd64 测试镜像。镜像需有 systemd、Python 3、OpenSSH 客户端及服务端、OpenSSL、用户管理、iproute2、nftables、util-linux、tar 和基础命令，内核支持 TUN、命名空间和 cgroup。测试需要特权容器，每项使用新容器和 `--network none`。仅当极简镜像复用同一台一次性虚拟机的系统工具时设置 `CP_OFFLINE_GUEST_USR=1`，只读挂载虚拟机的 `/usr`。不挂载个人目录、设备配置或宿主服务状态。每次先检查容器只有回环，项目测试只在容器自身的临时 `/run` 上准备 systemd 凭据挂载。

```sh
bash scripts/check_service_packages.sh "$work/candidates" --wait-for-expiry
```

[复验脚本](../../scripts/check_service_packages.sh)依次核对无成员权的纯转发器、旧备用服务迁移、独立引导和管理服务。去掉 `--wait-for-expiry` 会主动触发同一个回退服务，验收真实等待时间时保留该选项。独立节点在无开发工具环境运行的复验见[两版归档](node-install.md#用两版归档复验升级)。

**另验无开发工具的系统。** 将 `CP_OFFLINE_TEST_IMAGE` 改为带独立 systemd、Bash、curl、OpenSSH、OpenSSL 和上述基础系统工具的本地 amd64 空白镜像，镜像内不能安装 Python、Go 或 Rust 工具链。不要挂载虚拟机的工具目录。开发机仍用 Python 审核候选清单。第一个容器由[独立引导用例](../../tests/clean_bootstrap.sh)在无默认路由的两套网络中准备临时身份，经受限 SSH 安装并核对私网登记。移走引导身份，重启执行服务，以控制器的独立身份读取主机名并核对两端审计。第二个容器由[服务用例](../../tests/clean_services.sh)检查纯转发、备用连接和三项管理服务的初装、重启、更新或移除。旧 Python 备用连接到 Rust 的迁移仍需前一组用例。

```sh
unset CP_OFFLINE_GUEST_USR
bash scripts/check_service_packages.sh "$work/candidates" --clean
```

### 管理服务的首次安装与回退

`project-v1` 适用合并部署控制器、用户展示与交互页和 HTTPS 网关的空白 Linux 测试机，或由同一安装器管理的上一版。由获准管理员运行，Web 登录、管理 Pi 和普通设备均不能执行。遇到既有陌生目录、链接、服务或额外 systemd 覆盖项时停止，保留原安装。

1. 在主机上准备 `cp-agent`、`cp-controller` 两个受限账号和私有 `/var/lib/clusterpilot-agent`。管理员维护 `/etc/clusterpilot/controller/settings.json`、各自令牌和 `web-bind.conf`，令牌只通过专用入口交付。网关通过 systemd `LoadCredential` 取得 UI 身份。配置、Pi 运行时、历史、所有者和引导材料均不在包内。可选的[来源策略版本](../architecture/access.md#授权与离线行为)与审计一起保留，回退不能删除或覆盖它。测试夹具用回环地址和本次临时身份，参见[隔离安装用例](../../tests/project_package.py)。
2. 通过受信独立来源核对安装器本身和根清单的 SHA-256。进入候选 `project` 目录，运行 `./clusterpilot-project-maintenance stage MANIFEST_SHA256`。安装器检查根、A、web 三份清单及白名单，写入 `/opt/clusterpilot-project/releases/MANIFEST_SHA256`。此时服务仍运行旧版。
3. 进入刚暂存的发行目录。确认没有工作中的 Pi 对话，再运行 `./clusterpilot-project-maintenance activate`。安装器先挂 12 分钟保护计时器，保存待确认状态，再切换受控链接并启动服务。失败时检查恢复结果。重启后若仍有 `pending.json` 且本次运行标记已消失，服务保持停止，在待确认发行目录执行 `rollback`。
4. 在该发行目录运行 `./clusterpilot-project-maintenance verify`。逐一核对服务实际执行路径、所有者本机套接字、未授权读取被拒、用户展示与交互页和登录。检查成功后在时限内运行同一程序的 `confirm`。超时或执行 `rollback` 恢复此前程序及服务，首次未确认安装会解除新建链接。已确认版只允许退回有记录的前版。授权、所有者、对话和审计数据不跟随程序倒退。
5. 已确认版本的 `publish` 从本机只读回执账本生成限权投影。此命令不签发入网资格或业务授权。日志、接口结果和失败后的恢复证据见[结果](../delivery/results.md#2026-12-17-断网服务安装与旧版兼容)。

**独立引导服务。** 用 [bootstrap 构建入口](../../deploy/bootstrap/build.sh)单独生成。执行端以 `cp-executor` 身份运行 [执行单元](../../deploy/bootstrap/clusterpilot-executor.service)，只写自己的状态和登记目录。默认只允许本机通信。管理员在独立的 systemd drop-in 中逐台放行获准机器的 SSH 地址和私网验证地址，不能改为全网允许。所有者核对主机指纹、授权范围和目标身份后，独立执行服务才可用限定 SSH 命令交付安装包。控制器通过本地接口查询结果，凭据不进入管理 Pi。重复申请先查登记和审计，按[引导试验](../../tests/bootstrap_package.py)核对双端请求 ID。

### 接入网页管理员

用户在没有外部 Harness 时直接请管理员接入新机或整理项目。web28 按以下步骤接入。先在隔离环境用合成设备核对[服务授权边界](../architecture/access.md#管理员对话的服务权限)。

1. 运维在 A 上一起更新网关、多设备清单服务、网页服务、`--cognition` 静态资源和 [Pi 扩展](../../pi/clusterpilot.ts)。等当前对话结束，保留私有会话目录与对话库。首次启动会为旧对话表增加可空的引用列。保留上一版组件，回退时整体切换，不删除历史。
2. `/opt/clusterpilot/bin/clusterpilot-agent` 保留原文件。r28 通过 [systemd 配置](../../deploy/peer/web-admin.conf)仅在 `clusterpilot-ui.service` 内只读挂载新版 server.py、pi_chat.py、扩展和[网页启动脚本](../../deploy/peer/web-agent.sh)。原 CLI 保持不变。核对所有者网页会话在原清单上增加以下工具。允许网页服务传入系统提示词及私有环境。不要启用终端、文件工具或额外的引导权限。

   ```text
   clusterpilot_device_overview,clusterpilot_list_services,clusterpilot_action_status,clusterpilot_inspect_device,clusterpilot_read_capacity,clusterpilot_assign_project
   ```

3. 核对管理 Pi 进程可通过 HTTPS 访问本站 `/mcp`。禁止转发浏览器提供的内部头，禁止记录 `X-ClusterPilot-Services` 和 `CLUSTERPILOT_WEB_SERVICES`。仅网页会话设置 `CLUSTERPILOT_WEB_CHAT=1`。由网关提供本站功能和当前授权，不能把令牌放进静态配置。备用站继续只读。
4. 按[管理员验收](../delivery/acceptance.md#无外部助手时直接找管理员)检查无授权、只读、一次操作和撤权。若网页显示有权限而 Pi 没有对应工具，先核对启动清单和扩展版本。配对另按[网页接入](node-install.md#从网页接入-linux-服务器)配置，入网后另行登记采集器。

## 原网限期服务自检

**采集端沿用 web21，A 的 web28 沿用 web26 工作区。** 用户要求「看看服务器上有哪些程序」。开发 Agent 经所有者授权在 A 部署用户展示与交互页和独立工作区，在 A、B、C 加装限时采集程序。A 网关按所有者操作或计划派单，各机只读取[已核准的摘要](../architecture/access.md#原网限期采集)。D 只使用原先取得的那份摘要，不登录 D、不安装、不补采。旧控制器、UI 服务、目标进程、容量权限及业务服务保持原状。

### 只核对现有结果

1. 先按[正式站版本表](#真实项目认知网络发布)核对 A 的站点、网关和原网回执。核对 A 的 `clusterpilot-protect-web28-admin.timer` 为 inactive，`/opt/clusterpilot-web/inventory.ready` 为普通文件。首次七天授权截止于北京时间 2026-12-30 20:15:14，即 Unix 秒 `1798632914`。默认每天 04:00，允许另行手动读取。未启用变更通知。
2. 授权内在 A、B、C 各自的 `/opt/clusterpilot-releases/20261223-inventory21` 执行 `sha256sum --strict --quiet -c SHA256SUMS` 和 `python3 -IB install.py A verify`，把 A 换成本机编号。输出的 accepted 是本次 socket 启动以来的采集次数。B、C 的容器助手另计。核对各机 `clusterpilot-protect-inventory21.timer` 为 inactive。不要连接采集 socket 来检查健康，连接本身就会触发一次读取。
3. 登录后核对[设备清单与时间](../frontend/current-page.md#已授权设备自检)。A 上 `/var/lib/clusterpilot-web/inventory-26/` 下的 `schedule.json` 存共享默认计划、单机覆盖和最近一次结果，`services.sqlite` 存清单、项目和日志。用网页工作区 `inventories` 核对每台的 `schedule.last`、来源和下次时间。对齐 `last_request`，缺省时用 `request`。在对应设备检查 `journalctl -u clusterpilot-inventory.service -o cat` 中同一编号的 `delivered=true`。已送达仍须看工作区结果。D 的 `until` 为 0、无计划，编号与[首次导入](../experiments/self-project/README.md#四台服务器的限期自检)一致。
4. 看到「未取得摘要」先检查有效期、最近结果和设备回执。临时断线可能错过本次请求。核对旧清单的时间，不回填成功。页面「同步内核」只刷新登记。计划运行失败不会密集补采。确需另查时在授权内手动发起并分开记录。
5. 到期后 A、B、C 不再接受新任务，设备等候进程结束，旧清单和关联仍在。此时安装工具的 `verify` 会因到期拒绝。用服务状态、停止增长的计数和页面无采集入口核对。时限不会被重启或设置变更延长，已安装的单元和私有文件不会自行删除。未来续用需要所有者重新指定范围，保持旧工作区和历史，不重跑初始化。

### 发布与回退记录

以下仅供复核从 web20 到 web21 的交付。正式机已确认。版本、路径和清单见[本批验收](../delivery/results.md#四台服务器的服务清单)。新批次需另行核对目录、基线与数据迁移。

1. 在管理 Mac 从本批代码按下方工具链分别运行 `bash deploy/peer/build_cognition.sh /绝对路径/新网页目录` 和 `bash deploy/peer/build_inventory.sh /绝对路径/新采集目录`。对照[网关清单](../experiments/self-project/discovery/SHA256SUMS.web21)和[采集清单](../experiments/self-project/discovery/SHA256SUMS.inventory21)。用独立管理通道交付给 A 的 r21 私有目录和 A、B、C 的采集目录。程序目录 root 持有，采集目录允许服务读取，private 为 0700。
2. 各目标在采集目录执行 `python3 -IB install.py A stage --until 截止秒数`，按本机替换编号。只将各机校验资料通过受信通道传给 A。凭据不离开目标机。A 核对 web20、四端策略、原回执和无在途对话。在 r21 通过标准输入向 `python3 -IB link_gateway.py prepare` 提供三份校验资料和四份获准摘要。[一次性初始化](../../deploy/peer/inventory_release.py)在同盘临时私有目录降权建库，检查权限后整体移入全新的工作区。失败时保留现场，不覆盖已有库。
3. A 的 r21 执行 `python3 -IB link_gateway.py activate`。重启网页网关可能需要重新登录。先验域名、所有者会话、设备、图和退出后拒绝。通过后在三个目标分别执行 `python3 -IB install.py A activate`，替换本机编号。每台采集程序和网关各有独立的 12 分钟回退保护。此版本不适用 `await-reports`。
4. 授权内按本批范围逐台核对手动读取、双方回执、页面、四端基线和 D 的一次性状态。通过后各端用 `install.py` 的 `confirm`，最后 A 用 `link_gateway.py confirm`。再查所有保护计时器、服务与回执。
5. **撤销采集或回退。** 仅当机器仍为本批次且确认需要撤销时，在相应采集目录执行 `python3 -IB install.py A rollback`，按本机替换编号。撤去采集进程、socket、单元及本次创建的专用身份。单端停止不会更新网关计划。整批回退时先在 r21 执行 `python3 -IB link_gateway.py rollback` 恢复 web20，再撤下 A、B、C 的采集程序。检查本次保护计时器均已失效，按 r20 工具、站点链接和四端报告复核。保留原凭据目录、数据库、审计与现场供受控处置。不要在已升级的机器重放旧版命令。

## 服务清单离线副本

本节供开发 Agent 在隔离环境重现 web24 到 web26 的转换。所有者另行指定停写的可信旧多设备工作区和同批成员配置。开发 Agent 在隔离机上读取完整的 SQLite 备份，输出到空目录。无需登录设备、发起自检或延长任何授权。没有获准备份时用[四机合成回放](../experiments/self-project/README.md#服务清单与认知网络分离)。单设备试验和临时实验室使用新工作区。

1. 先用原版本核对可读性，保留原程序、配置、库和完整备份。确保没有在途任务或其他写入。不要单独复制正在写入的主库文件。记录每台当前、历史、已确认、跳过、上次回执和来源覆盖。
2. 在仓库根目录构建新版清单程序。下列命令假设 `old_db` 和 `members` 分别为停写备份和同批配置的绝对路径。目标已存在、活动任务、冲突或不匹配时停止，保留原文件。

   ```sh
   set -eu
   cargo build --locked --manifest-path node-rs/Cargo.toml --bin clusterpilot-services
   work="$(mktemp -d)"
   python3 -B scripts/migrate_service_inventory.py "$old_db" "$work/services.sqlite"
   (cd deploy/web/workspace && printf '%s\n' '{"owner":"workspace"}' |
     ../../../node-rs/target/debug/clusterpilot-services --fleet "$members" "$work")
   ```

3. [转换程序](../../scripts/migrate_service_inventory.py)保留原操作与轨迹，生成新工作区标识和版本。只移出由采集自动创建、没有独立信息的服务叶子。对照第 1 步逐台读明细，核对登记对象和承载边、项目关联、历史、首次和最近回执、授权、任务与两份日志。详见[验收判据](../delivery/results.md#服务清单与认知网络分离)。复核新样本用 `python3 -B scripts/review_service_inventory.py "$work/services.sqlite" "$task"`，任务编号取自新版自检的完成回执。
4. 隔离回退用旧程序重开原文件，旧库不接收新版写入。不要把新文件交给旧程序，不要在原文件上重复转换。正式站已在新目录开放写入，恢复前须核对[确认后的数据](#真实项目认知网络发布)。

## 单设备服务清单试用

本节供开发 Agent 在一次性 Linux 环境联调 Rust 目标直连。正式站使用[原网限期服务自检](#原网限期服务自检)。由所有者指定一台已入网的 Linux、可见来源、期限、是否允许定时读取。以下 C 只是示例。先见[验收范围](../experiments/self-project/README.md#单设备定时发现)。

1. 在开发 Mac 用现有 Zig musl 构建环境，执行 `bash deploy/peer/build_service_trial.sh /绝对路径/全新目录`，按生成的 SHA256SUMS 核对。此包仅供隔离联调，不含身份、授权、自动发布或生产回退脚本。原 web20 发布工具不支持此包。
2. 目标机使用 target 下的新 Rust 节点。按现行授权文件升级策略版本，在已有 A/controller 条目保留身份，开启 require_deadline，单独加 service_inventory。对象字段为 profile（新设备代号，如 trialC1）、until（UTC Unix 秒，最多七天）、sources（非空数组，可选 systemd、compose、docker）。docker 指独立容器。将相同三项作为本机 `/etc/clusterpilot/service-inventory.json`，限独立采集账户读取。更换设备、变更来源或替换初始快照时用新代号及空库。先用单一 systemd 来源测试。
3. 安装 target 下的 service_summary.py 到 `/opt/clusterpilot/`，把 [clusterpilot-services.socket](../../deploy/peer/clusterpilot-services.socket) 与 [clusterpilot-services@.service](../../deploy/peer/clusterpilot-services@.service) 放到 `/etc/systemd/system/`。使用独立低权限账户 clusterpilot-services 和组 clusterpilot-summary，Rust 目标仅加入该补充组。配置文件只给采集账户读。升级旧试验时先停止并禁用旧的 `clusterpilot-services.timer`，确认没有遗留的定时采集。重载单元，授权后仅启动 socket。检查 `systemctl show clusterpilot-services.socket -p NAccepted -p NConnections`，空闲时 NAccepted 不应增长，授权读取一次增一。需要 Python 3 和已获准的本机来源。Docker 套接字有控制权限，试验只在可销毁虚拟机中提供给发布者。正式批次采用独立的受限列表助手，不得给网页或节点加 Docker 组。未获授权的来源省略，有权但读取失败的来源显式标为不可用。
4. A 使用包内 controller 和 clusterpilot-ui，新策略版本下给 management 的 service_nodes 仅增设备编号到截止 Unix 秒的映射。web 下两个 Rust 程序与 Go 网关和 public 同目录，project.json 沿用原只读快照目录。网关环境 CP_SERVICE_NODE、CP_SERVICE_PROFILE、CP_SERVICE_UNTIL 与目标和 A 保持一致。仅明确同意持续读取才设 CP_SERVICE_AUTO=1，默认每天北京时间 04:00 一次。首次启动不立即读取。未授权自动读取时只可手动。计划、执行进度与最近结果位于 `/var/lib/clusterpilot-web/service-schedule.json`，通过用户展示与交互页[自检设置](../frontend/current-page.md#已授权设备自检)修改。配置无法读取时查网关日志，保留原文件，恢复最后一次确认的配置再重启，避免丢失「仅手动」的选择。独立 SQLite 工作区位于 `/var/lib/clusterpilot-web/services-代号/`。每次只启用一个设备。沿用现有项目 1 和设备登记，预留 1001–1099 给用户新增项目，10000 起给服务。该试用路径不含多设备写入或快照合并。
5. 从设备详情点「立即自检」，核对设备端与 A 端审计编号、页面来源范围、再次采样后的项目归属。系统单元有独立部署依据时可在本机登记 registered_units 的单元名到稳定标识映射。在获准的初始化快照上，已有服务的「自检登记」属性为单元名与稳定标识组成的数组，且有指向该设备的直接部署边，才复用该对象。未登记的运行单元按本次调用、容器按这批实例识别。重建后重新确认。历史项不自动删除。单次最多 512 项，累计最多 2048 项，超过范围应停下核对。
6. 到期或撤销时停止并禁用设备 socket，确认没有仍在执行的采集实例，停用网关这组配置并重启，分别按新版本移除 A 和目标的单独授权。停一端只能阻止新读取，旧登记和历史库独立保留。复测拒绝新请求、回到只读快照和原容量授权不变。单虚拟机的分进程传输与双端撤权已验证。上线前还需检查目标机采集账户权限、跨机传输和回退方案，确认授权范围后再试一台。

**可选的变更通知。** 只在获准自动读取的 A 上创建系统组 `clusterpilot-changes`。将 A 目录的 [clusterpilot-service-events.conf](../../deploy/peer/clusterpilot-service-events.conf) 作为 `clusterpilot-web.service` 的独立 drop-in。它增加运行目录、补充组和 `CP_SERVICE_EVENTS=1`。重载并重启后确认 `/run/clusterpilot-service-events` 为 0710，`notify.sock` 为 0620，组为 clusterpilot-changes。原 `/run/clusterpilot-web` 保持 0700。仅给可信本机变更工具此补充组，不能共用登录管理套接字。

- 入网执行服务采用同批次 A 的 clusterpilot 二进制运行 executor 模式，单独增加上述补充组，并仅在已授权 targets 条目指定 `inventory_profile`。现有部署路径若使用独立文件名 clusterpilot-executor，按同样版本安装。已加入、安装失败、审计失败均不发通知。通知失败不重试安装。
- 外部部署、卸载在操作成功落账后，以可信本机身份运行 `/opt/clusterpilot-web/clusterpilot-web service-changed C trialC deployed 操作号`。按实际情况替换设备、代号、类型和操作号。类型限 installed、deployed、removed，操作号是原变更的 32 位小写十六进制编号。命令成功只表示交给本机通知通道。须在自检结果和双方审计中核对是否实际采集。仅靠同机出现新进程不会产生通知。
- 撤销通知时移除此 drop-in、发送方的补充组及相关配置并重启对应服务。单独在页面关闭「变更后自检」也能停止该类触发，同时保留定时计划。

## 真实项目认知网络发布

所有者登录用户展示与交互页，进入[现实空间](https://cluster.aglearn.ai/)或[数字空间](https://cluster.aglearn.ai/?view=cognition)，由 A 上的 Go 网关核验会话和同源请求。`POST /api/cognition` 经标准输入输出调用固定的 Rust 子进程。web21 起使用[原网限期服务自检](#原网限期服务自检)的持久工作区，开放限定的服务发现和项目关联操作。web20 等旧版从[发布快照](../experiments/self-project/spaces/project.json)导入内存 SQLite 后撤销导入写权，重启时重新导入。两种路径都未开放通用设备执行、任意改图、治理 Pi 或管理员题库权限。

**设备和对话。** 同一页面经 `/api/inventory` 读取 A 的目录，按设备编号关联。所有者点击「读取容量」或「让管理员巡查」后，页面重新核对目录，再用 `/api/resources` 逐台请求。A 以 management 身份发起，目标设备核验权限并返回结果。气泡打开时读取 `/api/chat`，发送时由 `/api/chat/send` 交给 A 的管理 Pi。正式站的日常复核只取网页、目录、状态、项目登记和已有清单，无需点击自检、巡查或发消息。其他管理功能从[设备管理](https://cluster.aglearn.ai/?view=devices)进入。

**核对版本。** 先在 A 执行 `readlink /opt/clusterpilot-web`，按下表选择对应的工具目录，再运行下列命令。目录都位于 `/opt/clusterpilot-releases/`。[正式站已确认 web28](../delivery/results.md#一个管理员的对话入口)，对应 r28。上一确认版本为 [web27](../delivery/results.md#双空间资源联动)。[web25](../experiments/self-project/README.md#弱网首屏和高清补图隔离试验)只做过隔离实验。日常复查只做核验，无需重复准备、激活或确认。

| 站点目录 | 工具目录 | 源提交 | 数据目录名 |
| --- | --- | --- | --- |
| `20270101-web29-profiles` | `20270101-r29-profiles` | [资源档案](../delivery/results.md#资源档案) | 沿用 web28，档案单独写入清单目录 |
| `20261229-web28-admin` | `20261229-r28-admin` | 功能 `396758ad`，发布工具 `df3c73aa` | 沿用 web26 的两个目录 |
| `20261226-web27-paths` | `20261226-r27-paths` | web26 叠加 `8fa12d75` 的联动页面，发布工具 `b1879ddd` | 沿用 web26 的两个目录 |
| `20261224-web26-catalog` | `20261224-r26-catalog` | `1a28c42b` | `cognition-20261223-v4` 和 `inventory-26` |
| `20261224-web24-navigation` | `20261224-r24-navigation` | 应用 `e60fcf1b`，网关读取核验 `197cb08f` | 沿用 web21 两个目录 |
| `20261224-web23-groups2` | `20261224-r23-groups2` | 应用 `c82a0239`，发布工具 `945aacc2` | 沿用 web21 两个目录 |
| `20261224-web22-groups` | `20261224-r22-groups` | `c82a0239` | 沿用 web21 两个目录 |
| `20261223-web21-inventory` | `20261223-r21-inventory` | `b9ee882e` | `cognition-20261223-v4` 和 `inventory-21` |
| `20261223-web20-services` | `20261223-r20-services` | `9c5227d7` | `cognition-20261223-v4` |
| `20261223-web19-spaces3` | `20261223-r19-spaces3` | 网页与程序 `1da4fec`，发布工具 `fb0fd33` | `cognition-20261223-v4` |
| `20261223-web18-spaces2` | `20261223-r18-spaces2` | `1da4fec` | `cognition-20261223-v4` |
| `20261223-web17-spaces` | `20261223-r17-spaces` | `6ed62e5` | `cognition-20261223-v4` |
| `20261222-web16-mist` | `20261222-r16-mist` | `b7a1336` | `cognition-20261222-v3` |

```sh
sha256sum --strict --quiet -c SHA256SUMS
python3 -IB link_gateway.py verify
python3 -IB current_receipts.py verify
```

**本机复核。** 复查 web27 时先按下方「复建 web27」取得匹配的源码。其他版本在同版源码执行 `npm run build:web --prefix ui -- --cognition`。在仓库根目录运行 `python3 -B deploy/web/check_owner.py --handoff --frontend --cognition`。检查脚本会替换未使用的临时交接并退出本次会话，不要和其他交接同时运行。仅需隔离测试时，按[四台合成设备回归](../experiments/self-project/README.md#四台服务器的限期自检)构建网页和两个 Rust 程序，启用相应测试选项。

**web29 的复核与回退。** 开发 Agent 用 `bash deploy/peer/build_cognition.sh /绝对路径/20270101-r29-profiles` 构建。核对[24 项摘要](../experiments/self-project/discovery/SHA256SUMS.web29)。A 保留 r28 的管理员挂载，r29 只切换网关和页面。沿用 web28 的准备、12 分钟保护、四端确认条件和核验命令，计时器为 `clusterpilot-protect-web29-profiles.timer`。额外检查所有者可打开档案、退出后拒绝。档案在 `inventory-26` 下，[另行保留](../architecture/system.md#资源档案)。获准退回时在 r29 执行 `python3 -IB link_gateway.py rollback` 并在 r28 核验，旧版不展示档案，不删除文件或卸载管理员挂载。

**web28 的复核与回退。** 在 A 的 r28 核对[24 项摘要](../experiments/self-project/discovery/SHA256SUMS.web28)。沿用 v4 项目快照、登记和清单，勿重复准备或迁移。切换前检查原站四端报告、读取送达、Pi 空闲和回执。以 `umask 022` 执行 `python3 -IB link_gateway.py activate`。12 分钟保护内按[网页管理员](#接入网页管理员)复核绑定、登录和退出、图、清单与权限。两项 verify 通过、本轮 A/B/C 已应用、Mac 报告新鲜且不差于原有降级、策略 3 仍为 B 主 D 备且读取送达已确认时执行 `python3 -IB link_gateway.py confirm`。复核 `clusterpilot-protect-web28-admin.timer` 已停止及两项 verify。超时自动退回。获准手动回退时先核对无在途请求，在 r28 执行 `python3 -IB link_gateway.py rollback`，核对站点回到 web27、UI 专属覆盖已移除并在 r27 复核。保留对话库和清单。

**web27 的复核与回退。** A 的 r27 对照[19 项发布文件](../experiments/self-project/discovery/SHA256SUMS.web27)执行前述核验，两个服务都应为 active，`inventory.ready` 应为普通文件。已确认时 `clusterpilot-protect-web27-paths.timer` 为 inactive。在[香港 B](https://cluster.aglearn.ai/?device=B)选择含「获准查询」的路径，打开关系依据，进入关系全景，选东京节点服务，切实体网再回地球。核对同一选择和路径。只读已有清单，避免采样、对话和提交关联。

web27 只替换认知页 HTML、CSS 和 JS。网关、两个 Rust 程序、项目快照、登记和 `inventory-26` 均沿用 web26。A 核对原有写入标记后在新站点生成同名标记。两版使用同一个工作区，不运行迁移或 `rehearse`。获准回退时先查有无在途请求，核对两版摘要和当前链接，在 r27 执行 `python3 -IB link_gateway.py rollback`，只退到 web26。在 r26 重做三项核验，按下文复查页面、四端本轮报告、原策略和读取送达。

**复建 web27。** 开发 Agent 在管理 Mac 用全新 `1a28c42b` 工作树复验。下列命令只去掉补丁中配对入口的上下文行。保留旧网关的入口和全部联动改动。勿用含开发版配对接口的整包替换正式站。

```sh
git diff -U3 8fa12d75^ 8fa12d75 -- ui/cognition tests/check_web.cjs tests/check_world.mjs |
  sed '/^   const connect=onboarding(/d' | git apply --recount -C1
npm ci --prefix ui --ignore-scripts
npm run build:web --prefix ui -- --cognition
shasum -a 256 ui/web-dist/cognition.html ui/web-dist/static/cognition.css ui/web-dist/static/cognition.js
```

按 web27 清单核对这三个摘要。在 A 的全新 0700 工具目录按 web26 清单逐项复用其余 14 个已验证文件，更新三件页面资源和 r27 的 `link_gateway.py`、`current_receipts.py`。将 web27 清单作为 `SHA256SUMS` 逐项验证。只将两个公开资源目录设为 0755。首次准备执行 `prepare`，检查服务身份可读。确认原计时器已停止、Pi 空闲、计划和四端基线正常后才执行 `activate`。保护为 12 分钟，不执行 `await-reports`。按下方步骤 4–6 核对并确认，未收齐时保留回退保护。

**web26。** 在 r26 用上方三项命令核对[19 项发布文件](../experiments/self-project/discovery/SHA256SUMS.web26)、进程和 40 份回执。网关核验会用服务身份检查网页和地形的读取权限。核对 `clusterpilot-web.service`、`clusterpilot-ui.service` 均为 active，`clusterpilot-protect-web26-catalog.timer` 为 inactive，`/opt/clusterpilot-web/inventory.ready` 为普通文件。在[香港 B](https://cluster.aglearn.ai/?device=B)点「查看服务关系」，展开一个应用，再回到现实空间核对同一设备。只核对现有记录，勿点击自检、巡查或提交关联。

**web26 到 web24 的恢复边界。** web26 已确认。新清单、计划和项目归属只写入 `inventory-26`。旧目录 `inventory-21` 保留在切换前的状态。直接切回会漏掉确认后的写入，[发布工具](../../deploy/peer/link_gateway.py)因此拒绝回退。不得移除 `inventory.ready` 强行退回。需要恢复时先停写，备份当前工作区和计划，核对新增回执、项目选择、日志和授权后，另行验证兼容的恢复方案。

**web26 切换记录。** A 在 r24 做基线核验。全新 r26 依次用 `prepare` 准备站点、`rehearse` 对照新旧读程序、`activate` 开启 12 分钟回退保护并停止网关。[迁移程序](../../scripts/migrate_service_inventory.py)从旧库重新备份，转换并核对四机清单与计划后才安装新目录。网关在保护期内禁止自检、改归属和保存计划。仅此时可退回 web24。核对所有者页面、退出拒绝、四端本轮报告、策略、送达和两项核验后，`confirm` 停止保护并创建写入标记。核对原网限期授权未变。无需重装采集端。

**复建 web26 网页包。** 在管理 Mac 用上表的代码执行 `bash deploy/peer/build_cognition.sh /绝对路径/全新目录`。向 A 交付时保留文件和目录的权限。工具目录 root 持有且为 0700，打包时显式包含 `public` 和 `public/static` 两个 0755 目录。仅传文件会使解包端按私有 umask 创建 0700 父目录，root 的摘要校验无法发现网关无权进入。不要递归修改私有目录权限。

**以下为历史操作，不能用于已确认的 web26。** 从 web22 到 web24 时，先在 r22 核对上一版及回执。全新 r24 首次运行 `python3 -IB link_gateway.py prepare`，复用 web22 的登记、现有清单、计划和项目投影，已准备的目录不重复初始化。原工作区、项目归属、授权时限和计划不变，Pi 无执行中任务，旧计时器停止且四端报告正常后才可按授权切换。r24 的 `activate` 在启动前重新用网关身份核对读取权限。只有一个 12 分钟保护，不执行 `await-reports`。按下文步骤 4–6 验收。网页或访问限制失败立即 `rollback`，报告未齐保留保护。全部通过后在 r24 执行 `python3 -IB link_gateway.py confirm`，再核对实际进程、四端上报、读取送达和两项服务。

**web24 当时的回退路径。** 经授权在 r24 运行 `python3 -IB link_gateway.py rollback`，或在超时后核对自动回退。只切回 web22，保留工作区和采集端。用 r22 的两项 `verify` 与对应版本网页复验。手动回退后原保护计时器可能仍在运行，等它正常结束再重试。重启后四端需重新上报，历史登录和旧报告不算本轮通过。

**web22 历史记录。** 12 月 24 日北京时间 09:44:59 确认。两项网页服务均为 active，`clusterpilot-protect-web22-groups.timer` 为 inactive。核对[香港 B](https://cluster.aglearn.ai/?device=B)的归纳、已确认项目和自检范围。经授权需要回退时，先确认链接、原 r21 与当前 r22 包、无在途任务，再在 r22 执行 `python3 -IB link_gateway.py rollback`。用 r21 按上方命令复核 web21，核对现有清单、归属、历史、回执和自检计划。回退仅更换程序，保留共用工作区、采集端和授权期限。网关会重启，需重新收齐四端报告。

**从 web21 发布服务归纳的历史步骤。** 核对 [16 项清单](../experiments/self-project/discovery/SHA256SUMS.web22)，按下方流程交付至全新 r22 目录。先在 r21 运行两项核验，再在 r22 执行 `python3 -IB link_gateway.py prepare`。准备时只在 A 内复制原登记文件，沿用同一 `inventory-21` 数据库、计划和 v4 快照。不要重跑首次导入、安装采集端或重新计算七天有效期。核对生产工作区内四份清单的对象、状态、项目、回执、授权、计划及下一次时间。确认 Pi 无执行中任务。

r22 仅有 12 分钟保护，禁止执行 `await-reports`。激活和核验按下方第 4–6 步。核对香港 B 的「归纳 → 一组部署 → 查看服务关系 → 现实空间」，只读，不触发自检或提交关联。同一正式域名核对 7 份静态文件、目录、图查询、退出前后的访问限制，逐台复查清单与计划，再核对 4 端状态。未收齐时保留回退保护。本次复用了已核验的 r22 目录，未重新初始化。

**服务归纳重试 web23。** 仅此重试获得延长等候上报的授权。r23 使用[核验清单](../experiments/self-project/discovery/SHA256SUMS.web23)，准备和回退仍从 web21 出发。执行 `prepare` 后核对 web22 和 web23 站点的 `SHA256SUMS` 完全相同。执行 `activate` 后，`clusterpilot-protect-web23-groups2-page.timer` 保留网页和权限 12 分钟保护，`clusterpilot-protect-web23-groups2.timer` 自切换起计时 35 分钟。先完成上段的网页、权限、原清单和回执验收，失败立即 `rollback`。通过后在 r23 执行 `python3 -IB link_gateway.py await-reports`，只停止网页计时器。核对总保护仍在原定时刻到期。四端收齐、原策略和读取送达吻合时执行 `python3 -IB link_gateway.py confirm`，核对两计时器均为 inactive，重新运行两项 verify。超时回到 web21，不操作采集程序。这次重试已在 06:17:10 [自动退回](../delivery/results.md#四台服务器的服务清单)，延时授权已用完。不要重复使用 r23 的 35 分钟窗口。

**再次核对时。** 从 A 查看 `/api/network/status` 的 `observedAtMs` 是否持续推进，核对本轮的四份报告与读取送达。从管理 Mac 新建连接核对正式域名登录页。在已获得对应设备的只读排查授权时，还可对照该端上报程序的状态变化和匿名登录页访问结果。重连不稳定时先保留正常工作的现有连接，见[实测对照](../experiments/self-project/README.md#网关重启和设备重连)。网关重启后旧会话与旧报告不能用于新一轮确认。已确认的 r22 不再执行 `prepare` 或 `activate`。

**从 web19 发布 web20（历史）。** 按[清单](../experiments/self-project/spaces/SHA256SUMS.web20)核对 r20。旧版检查和回退目标均为 web19。复用 v4 快照。下列步骤跳过第 3 步，激活后只有 12 分钟保护，禁止执行 `await-reports`。核对「香港 B → 查看服务关系 → 观察端 → 回到现实空间」和四端基线后再确认。

**从 web16 发布双空间。** web17 与 web18 均曾因设备上报未收齐自动回退到 web16。web19 的站点文件与 web18 完全一致。快照中的发布批次字段保留首次整理资料时的 web17。实际运行版本以 A 的站点链接、进程和清单为准。后续新批次使用新目录，并同步更新[网关切换](../../deploy/peer/link_gateway.py)、[回执核验](../../deploy/peer/current_receipts.py)和[回执发布选择](../../scripts/sync_peer_receipts.py)。

1. 在管理 Mac 先运行 `node --test tests/check_world.mjs` 和上述隔离测试。用 Go、Node、Rust 1.100.1 和 [Zig musl 配置](node-install.md#维护者怎样构建下一版)执行 `bash deploy/peer/build_cognition.sh /绝对路径/全新目录`。核对[首轮清单](../experiments/self-project/spaces/SHA256SUMS)或[第二轮清单](../experiments/self-project/spaces/SHA256SUMS.web18)，经受信管理通道交付到 A 全新的对应工具目录，root 持有，权限 0700。
2. 在 r16 核对旧网关、回执和四端上报。确认没有正在执行的 Pi 对话。进入待发布的工具目录，比对两端清单，执行 `sha256sum --strict --quiet -c SHA256SUMS`，再执行 `python3 -IB link_gateway.py prepare`。此时仍运行 web16。r17 首次准备时新建 `/var/lib/clusterpilot-web/cognition-20261223-v4/project.json`，保留 v3。r18 准备时核对 web17 的程序、已装快照和其余网页一致，仅认知脚本可变。若同一批已完成准备且因超时回退，先查旧版恢复和计时器状态，重新核对后可从激活继续。
3. 仅 web19 使用已核实的 web18 交付包副本和 `fb0fd33` 的两份工具 `link_gateway.py`、`current_receipts.py`。按[新清单](../experiments/self-project/spaces/SHA256SUMS.web19)逐项比对。r19 准备时核对 web18 的全部站点和 v4 快照，再比对两个站点目录的 `SHA256SUMS`。本次准备完成后不用再准备。
4. 执行 `python3 -IB link_gateway.py activate`。web17 与 web18 各自只有一个 12 分钟计时器。web19 同时启动两项保护，`clusterpilot-protect-web19-spaces3-page.timer` 限制网页验收 12 分钟，`clusterpilot-protect-web19-spaces3.timer` 限制本次发布总时长 35 分钟。核对计时器、运行版本和两项页面服务。重启会清空内存里的四端观察，临时登录可能失效。
5. 立刻核对所有者登录、网页、目录、图查询、退出后拒绝和回执，打开地球，从香港 B 切到数字空间再返回。若网页或权限核验失败，立即运行本批次的 `python3 -IB link_gateway.py rollback` 并核查旧版。仅 web19 在网页验收通过后执行 `python3 -IB link_gateway.py await-reports`，核对网页保护停止、总保护仍在原定时间到期。
6. 在设备管理核对原策略、四端报告和读取送达。报告缺失时等设备重新上报，比较切换前的基线，保留原授权和连接顺序。收齐并核对通过就执行 `python3 -IB link_gateway.py confirm`，复核所有本批计时器已停止、当前链接、网关与回执。超时由保护程序自动回退。

**区分网页访问和设备上报。** 先在管理 Mac 新开连接访问正式域名，再检查 A 收到的四端报告。Mac 的[上报进程](../../deploy/web/cmd/clusterpilot-links/physical.go)单独连接 A，可能复用已有连接。[网关](../../deploy/web/network.go)每次启动都重新收集报告。没有收到时显示 `unknown`，超过[75 秒](../../deploy/web/mesh/wire.go)显示 `stale`。收到当前策略且某个联系点不通时显示 `degraded`。需要分别记录 Mac 能否打开页面、A 是否收到本轮报告、Mac 能否联系 B 和 D。不要为消除旧版已有的降级提示改动组网。

**双空间回退。** 从与当前站点匹配的 r19、r18 或 r17 运行 `python3 -IB link_gateway.py rollback`，或在保护期到期后核实自动回退。三者均应恢复 web16。按表在 r16 目录执行核验，再按 `b7a1336` 核对浏览器和项目。保留两版数据目录。总计时器仍在运行时不要重新激活同一批次。若 Mac 到域名的 TLS 连接重置，分别核对 A 上同域名 HTTPS、Mac 的 `python3 -B deploy/peer/physical_mac.py verify` 和四端状态。A 上的成功只能说明该侧可用。

**历史批次 web15 到 web16。** 从 web15-apricot 复建时，按上述流程使用 `b7a1336`、r16 的[清单](../experiments/self-project/orbit/SHA256SUMS)和 `clusterpilot-protect-web16-mist.timer`。该批只替换认知网页脚本及发布核验工具，其余网页、可执行程序及原快照一致，沿用 v3 数据目录。

**web16 回退。** 在 r16 目录运行 `python3 -IB link_gateway.py rollback`，核对链接恢复到 `20261222-web15-apricot`，进入 `/opt/clusterpilot-releases/20261222-r15-apricot` 运行上述两项 verify。用 `78eefa6` 的网页和检查脚本核对旧版。保留两版共用的 `/var/lib/clusterpilot-web/cognition-20261222-v3/project.json`。

## 地球首页的静态更新

**历史批次 web11-globe1。** 当前首页按[真实项目认知网络发布](#真实项目认知网络发布)核对。以下仅复现登录后进入地球预览、点「设备管理」进入真实目录的旧版。开发 Agent 在管理 Mac 构建域名前端，在 A 切换静态资源。沿用已核验的 web11 网关程序和服务定义。除网页入口重新启动外，不变更 Pi、调用端、项目目录、入网授权、签名投影或其他节点。网关重启后临时会话可能需要重新登录，四端观察需要重新收齐。历史章节中原 r11 和 web11 的命令只适用于回退后的基线。

**历史版本核对。** [发布验收](../delivery/results.md#地球首页正式发布)记录了源提交和摘要。在 A 上用 `readlink /opt/clusterpilot-web` 核对站点目录 `/opt/clusterpilot-releases/20261214-web11-globe1`。匹配后在 `/opt/clusterpilot-releases/20261214-r11-globe1` 执行 `sha256sum --strict --quiet -c SHA256SUMS`、`python3 -B link_gateway.py verify` 和 `python3 -IB current_receipts.py verify`。

**首次切换。** 以下三步仅用于从原 web11 复现此次发布。开始前，确认 A 的 `/opt/clusterpilot-web` 指向 `/opt/clusterpilot-releases/20261214-web11`。在 `20261214-r11` 下核验摘要、网关与回执。已有目标目录时不要覆盖。后续发版需要新版本目录与相应的校验规则。

1. 管理 Mac 从目标提交执行 `npm ci --prefix ui --ignore-scripts` 和 `bash deploy/peer/build_globe.sh /绝对路径/全新目录`。包内包含四份前端文件、检查脚本、用于对照的目录样本和摘要，网关程序由上一版提供。用现有受信管理通道交付到 A 的 `/opt/clusterpilot-releases/20261214-r11-globe1`。逐字比较两端的 `SHA256SUMS`，执行 `sha256sum --strict --quiet -c SHA256SUMS`。
2. 在 A 的新包目录依次执行 `python3 -B link_gateway.py prepare`、`python3 -B link_gateway.py activate`，确认 12 分钟自动回退计时器已启动。准备和切换会核对现行服务及网关，保留第二版目录和原投影。
3. 管理 Mac 从同一份构建执行 `python3 -B deploy/web/check_owner.py --handoff --frontend`。复查登录、首页、管理入口、受保护的资源及退出，不向受管节点发起资源采样。这项检查会替换同类未使用的临时交接。核对网关状态和四端回报后，在 A 新包目录执行 `python3 -IB current_receipts.py verify`、`python3 -B link_gateway.py confirm`。确认 `clusterpilot-protect-web11-globe1.timer` 已停止。

**人工回退。** 仅在需要撤回本次前端更新时，在 A 的 `20261214-r11-globe1` 包目录执行 `python3 -B link_gateway.py rollback`，确认链接与进程恢复原 web11，再用原 r11 检查。回执同步工具按发布链接选择这两套已知工具。

**Rust 版重建与后续切换。** 以下是未上线的历史候选，只能从 web11-globe1 开始。Rust 包目标为 `20261216-r12-globe2`，新站点目录为 `20261216-web12-globe2`。本机完成打包不表示 A 已升级。正式切换仍须单独授权，不能在验证本地包时操作 A。

在管理 Mac 从已核验的源码构建到全新暂存目录，再通过获准的管理通道交付到 A 的 `/opt/clusterpilot-releases/20261216-r12-globe2`。A 端逐字核对摘要、所有者和文件权限。确认 `/opt/clusterpilot-web` 仍指向 `/opt/clusterpilot-releases/20261214-web11-globe1` 后，在新目录运行 Rust 工具。

```sh
./clusterpilot-web-maintenance prepare
./clusterpilot-web-maintenance activate
```

在 12 分钟保护期内由管理 Mac 执行 `python3 -B deploy/web/check_owner.py --handoff --frontend`，核对网页登录、资源权限、页面和退出。确认新网关后执行 `./clusterpilot-receipts verify`，再执行 `./clusterpilot-web-maintenance confirm`。回执同步后需要更新展示摘要时，在同一 r12 目录执行 `./clusterpilot-receipts publish`，随后再次 `verify`。发布器只读取 B 到 C 的限定台账，锁住 A 的 r7 控制器目录，并原子更新 r4 的 owner 摘要。

如激活或复核失败，运行 `./clusterpilot-web-maintenance rollback`，核对站点链接和进程已恢复 `20261214-web11-globe1`。激活后的本机回退计时器也会在 12 分钟后运行同一 Rust 回退入口。站点已是 web13 或后续版本时，不运行本段命令。

## 域名入口

用户希望在常用设备打开 [cluster.aglearn.ai](https://cluster.aglearn.ai/) 时直接进入用户展示与交互页。网页授权按浏览器保存，与节点入网分开。所有浏览器使用同一名所有者的权限，能发起 Pi 对话、访问资源和配置模型。只在本人控制的设备上选择信任。

| 使用情形 | 所有者的操作和结果 |
| --- | --- |
| 首次启用 | 在已有管理连接的 Mac 上双击 [启用免登录.command](../../ui/启用免登录.command)。默认浏览器将获得 30 天直接访问权。按提示点「设置通行密钥」并用系统解锁确认，也可稍后再设。此后直接访问网址，不必再次运行脚本 |
| 新电脑、手机或到期 | 点「使用通行密钥登录」，选用系统已同步的通行密钥或系统支持的跨设备方式。指纹、面容和设备密码由操作系统验证。勾选「信任此浏览器」可直接访问 30 天。默认只建立临时登录，最长 12 小时，浏览器关闭时的清理由浏览器会话恢复策略决定。用完点「退出」 |
| 没有可用的通行密钥 | 管理 Mac 可再次使用启动器。若要在其他浏览器登录，展开「使用一次性登录码」，从管理 Mac 双击 [网页登录码.command](../../ui/网页登录码.command) 获取。5 分钟内只可用一次，再次申请使原未使用的短码失效。两种引导方式的有效期和替换范围各自独立。不要转发地址片段、登录码或 Cookie |
| 找回或丢失设备 | 在另一台受控设备打开 [登录与设备](https://cluster.aglearn.ai/access)，先核对当前标记、别名和到期时间。移除指定浏览器或退出其他浏览器。失去控制的设备若仍能使用通行密钥，一并移除对应的密钥。这会结束通过该密钥登录的会话，并使该密钥的同步副本无法再次登录本站。丢失管理 Mac 还须单独处理它的管理连接和原 SSH 入口 |

在「登录与设备」可改名、添加或移除通行密钥、将临时登录改为信任。修改设置需要最近 5 分钟内的本人验证。验证窗口失效后，在页面上用通行密钥验证，或从管理 Mac 重新登录。点「退出」随时取消当前浏览器的登录和信任。验收边界见 [受信任浏览器和通行密钥](../delivery/archive-releases.md#受信任浏览器和通行密钥)。

- **所在主机。** 由 Cloudflare 管理 `aglearn.ai` 的 DNS。子域名 `cluster` 的 A 记录使用管理机 A 的公网 IPv4，保持仅 DNS。A 的 EasyTier 地址为 `10.247.63.1`。域名入口不经过香港 B 或东京 C。公网 IP 与云主机内的实际网卡地址可能不同。后者由 `/etc/clusterpilot/web-bind.conf` 的 `CP_WEB_BIND` 指定。变更时先核对现场地址。
- **首次授权。** [clusterpilot-web.service](../../deploy/web/clusterpilot-web.service) 在 A 上使用独立的动态用户。Mac 启动器通过已有的主机校验和 SSH 管理身份访问 [私有控制套接字](../../deploy/web/main.go)。一次性交接凭据最长 60 秒，后一次替换前一次。启动器通过标准输入交给系统默认浏览器，网页脚本立即清除地址片段，再经 HTTPS 同源 POST 给 `/auth/connect`。仅备选短码走 `/login`。公网无法直接签发引导凭据或抢先登记第一枚通行密钥。
- **网站身份。** [通行密钥](../../deploy/web/passkey.go) 限定本站域名，注册及登录均要求用户验证，验证请求 2 分钟内一次有效。管理操作由 [域名服务](../../deploy/web/auth.go) 处理。页面请求须满足会话、同源及路径要求，再由域名服务经 `127.0.0.1:7412` 调用原服务。原页面身份通过 systemd 凭据传入，轮换时要同步重启两个页面相关服务。不要把 7412、调用端或控制套接字发布到公网。
- **存储与期限。** 浏览器使用只允许 HTTPS、脚本不可读、严格同站的 Cookie。A 在 `/var/lib/clusterpilot-web/owner.json` 原子保存随机所有者标识、通行密钥公钥记录、受信任登录的摘要及显示信息。文件权限 0600，不进入发布包或日志。临时会话、近期验证、未用引导凭据和待验证请求只在内存中。每类浏览器最多 32 条，超限依次退出同类最早登录的浏览器。最多 12 枚通行密钥。日常访问不自动延长授权。文件无效时服务停止启动，检查权限和版本，保留原文件排查，避免恢复已撤销的登录。
- **证书与重启。** [Go 域名服务](../../deploy/web/main.go) 用 Let's Encrypt 自动申请和续期指定域名证书，受限缓存位于 `/var/lib/clusterpilot-web/acme`。80 可用时服务处理证书验证与 HTTP 跳转。若 A 自带的 Nginx 先启动占用 80，[专用配置](../../deploy/web/clusterpilot-http.conf) 只为该域名跳转 HTTPS，Go 服务使用 443 上的 TLS-ALPN 验证。直接改为代理模式可能影响证书验证。保留证书缓存，勿打包。重启入口会结束临时登录，已信任浏览器与通行密钥保留。
- **恢复。** 在 A 用 `systemctl is-active clusterpilot-web clusterpilot-ui`、`systemctl is-enabled clusterpilot-web` 和 `nginx -t` 核对。管理员在 A 执行 `/opt/clusterpilot-web/clusterpilot-web revoke-all` 可结束全部网页会话、未完成验证和未使用的引导凭据。通行密钥仍可重新登录。这不会中断已提交到 Pi 的工作，也不撤回 [原 SSH 入口](../../ui/open-mac.command)。如需停用，执行 `systemctl disable --now clusterpilot-web`，核对 [原 Mac 入口](../../ui/open-mac.command)，再由管理员撤下该子域记录和对应的 Nginx 跳转配置。其他服务、凭据和 DNS 记录保持原样。

### 域名入口的构建与复查

域名服务是独立的 Go 1.26 以上模块。根目录的 Go 调用端仍用自己的依赖。以下命令复查通用网关和普通网页。正式站双空间另按[本机复核](#真实项目认知网络发布)构建带认知入口的网页，避免误用普通版。开发 Agent 在已安装 UI 依赖的仓库根目录执行。

```sh
npm run build:web --prefix ui
(cd deploy/web && go mod verify && go vet ./... && CP_WEB_BROWSER=1 go test -race -count=1 ./...)
(cd deploy/web && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -trimpath -buildvcs=false -mod=readonly -ldflags '-s -w' -o /absolute/output/clusterpilot-web .)
```

[浏览器回归](../../tests/check_web.cjs) 由 [Go 测试](../../deploy/web/browser_test.go) 启动，仅使用本机临时 HTTPS 服务、独立 Chrome 配置和虚拟认证器。单跑 Go 测试不设置 `CP_WEB_BROWSER` 时跳过该项。

A 的 `/opt/clusterpilot-web` 是域名服务的发布链接。更新前对照[现行发布](#真实项目认知网络发布)核验实际指向，发现不一致时先核对发布记录。发布目录包含程序、服务定义、`SHA256SUMS` 和 `public/` 下的 `ui/web-dist/` 内容。登录页编入程序。下次更新用新目录和新摘要，核验后原子切换链接、重启该服务、验证入口。失败时恢复原链接和匹配的服务定义。Web 构建使用会话 Cookie，不能拿普通 `ui/static` 或离线演示替代。回环页面和后端版本按下文分别管理。

**历史兼容说明。** web3 沿用 web2 登录和设备授权，增加项目查询入口。回退至 web1 后只有旧的短码登录，web1 无法管理 web2 的授权。恢复 web2 前核对上次保留的授权，防止重新启用不再受信任的浏览器。

真机复查时，在管理 Mac 从仓库根目录执行 `python3 -B deploy/web/check_owner.py --handoff`。这会使用一次性交接验证信任流程。去掉 `--handoff` 可另外核对备用登录码和临时登录。每次会替换同类未使用的引导凭据，检查未登录限制、通行密钥登录选项、静态文件、所有者目录和 C 的新资源采样，最后退出检查会话。不会代替用户登记通行密钥。见 [域名验收](../delivery/archive-releases.md#域名入口与所有者登录)。

## 常驻中继和调用端恢复

**当前版本。** 用户希望直连断开后仍能向东京发起查询。A、香港 B、东京 C 和 Mac 在原有 EasyTier 实例上添加到土耳其 D 的常驻备用连接。D 只转发受支持网络的流量。A 的管理 Pi 仍通过原 Go 调用端访问目标，B/observer 在本机发起查询。执行服务不参与转发。四台设备均未向 D 交付服务身份或正式网签发权限。见[实测和未覆盖范围](../delivery/results.md#土耳其常驻中继与正式换路)。

| 对象 | 在对应机器上复查 |
| --- | --- |
| A 的用户展示与交互页 | 按[站点链接和工具目录](#真实项目认知网络发布)选择匹配的发布包，核对网关、资源和回执 |
| A、B、C 的限期服务自检 | [按设备核对自检](#原网限期服务自检)的授权、上次采集和下次时间，D 只在 A 核对其原清单 |
| D 的转发程序 | 在 `/opt/clusterpilot-relay` 运行 `sha256sum --strict -c SHA256SUMS`、`python3 -B standby_relay.py verify`。用 `systemctl is-enabled clusterpilot-relay` 核实开机启动。只核对运行状态、连接计数与摘要，避免输出完整配置 |
| A、B、C 的连接 | 在 `/opt/clusterpilot-standby` 运行 `python3 -B standby_peer.py A verify`，将角色替换为本机。核对 `transport_up`、`relay_seen` 和 `original_up`。B 自身是原入口，原主动连接数为零。检查 `systemctl is-active clusterpilot-standby`。该单元在组网服务启动后补上备用连接 |
| Mac 的连接 | 在 `~/Library/Application Support/ClusterPilotNode/standby` 运行 `python3 -B standby_peer.py Mac verify`。用户级 `org.clusterpilot.standby` 登录时和每 120 秒核对一次。两条物理路径由 `org.clusterpilot.links` 维护。按[独立出口](#mac-独立出口)区分新旧连接。未登录、睡眠和换网时可能暂时不可用 |
| A 与 B 的调用端 | 当前为 [r7 设备互验](#设备互验与续签)。A 的管理入口、B 的 observer 身份和审计目录沿用原机配置。保留每目标独立连接池。传输失败后换池，原请求不重发 |

**Rust 候选状态。** 当前正式 A、B、C、Mac 和 D 尚未切换，以上 Python 命令仍对应现行运行版本。开发 Agent 可用 [`build_links.sh`](../../deploy/peer/build_links.sh) 生成新的互联包，其中 `standby/linux` 与 `standby/mac` 放置 Rust `clusterpilot-standby`。[`build_relay.sh`](../../deploy/peer/build_relay.sh) 构建 D 的 Rust 维护入口。两项都属于本地候选，只有经过平台构建、所有者授权和对应设备的逐台回归后才能替换正式服务。`clusterpilot-links` 已有自己的状态和回退流程，不能因 standby 迁移而重置它。

**已有 standby 服务的 Rust 切换。** Linux 先把候选二进制安装到原私有目录 `/opt/clusterpilot-standby/clusterpilot-standby`，Mac 安装到 `~/Library/Application Support/ClusterPilotNode/standby/clusterpilot-standby`。不要覆盖 `endpoints.json`、回报种子或原 standby 脚本。Linux 在本机以 root 执行 `clusterpilot-standby 角色 migrate`，Mac 以已登录用户执行 `clusterpilot-standby Mac migrate`。工具只接受与已知旧版本逐字节一致的已装服务，保存私有服务文件副本，替换服务后开始 12 分钟回退窗口。观察 Rust 服务、原连接和备用路径后运行 `confirm`。失败或异常时运行 `rollback`，或让本机计时器自动恢复。陌生的 unit、plist、目录权限或连接会拒绝迁移。Mac 的回退代理受用户会话和唤醒状态影响。候选迁移尚未在真机验证。

**现有 D 的核验。** Rust 转发维护工具不运行于服务数据面，EasyTier 仍是唯一常驻转发进程。以后把 `clusterpilot-relay-maintenance` 放到 `/opt/clusterpilot-relay` 后，可先运行 `verify` 比较原服务、规则、地址和上游 EasyTier 摘要。需要全新安装时才运行 `prepare`、`activate`、`verify`、`confirm`。迁移服务或规则不符时先保留现场，不用 Rust `prepare` 覆盖现有状态。Linux 包只有在 x86_64 musl 构建和 nft/systemd 隔离验收通过后才能用于 D。

**转发与授权。** D 运行官方 Linux amd64 EasyTier 2.6.4，使用本机独立网络名和本地身份，没有 TUN、原网地址或应用权限。仅接收已核对的来源和一个精确的网络名。传输入口为 TCP 21776。RPC 21777 只在本地供管理员核对。限制内存 160 MiB、CPU 50%，转发与接收限制分别设置为每秒 1048576 和 2097152 字节。共享中继可观察连接与流量特征，源和目标仍须独立验证 TLS 与服务身份。已公开过的主机登录密码应从供应商控制台轮换。用户选择暂缓，未改变登录设置，D 不承担原网信任发布。不要把个人设备当前的公网出口当作身份。

**首次配置的复现顺序。** 下列安装动作只用于新的同等环境。现有机器用上表复核。先核对原业务和入口，准备独立管理通道。限制与回退均在相应机器执行。所有目录和程序先核对归属、权限与 SHA-256。

1. D 在新目录 `/opt/clusterpilot-relay` 放[转发部署程序](../../deploy/peer/standby_relay.py)、[发布工具](../../deploy/peer/release.py)和已核验的官方 `easytier-core` 与 `easytier-cli`。运行 `python3 -B standby_relay.py prepare`。标准输入只接受 JSON 的 `network`、`local`、`origins` 三个字段，分别为原网精确名称、D 的本地公网 IPv4 和以 A、B、C、Mac 为键的来源地址表。按受信管理路径及原入口的生效值核对。若共用出口，只保留一个规则。核实 D 的管理连接所见来源与 Mac 当前出口相同。
2. A、B、C 使用各自的 0700 目录 `/opt/clusterpilot-standby`，Mac 使用上表的 0700 目录。放[附加连接程序](../../deploy/peer/standby_peer.py)和发布工具。C 补同版 CLI。运行 `python3 -B standby_peer.py 角色 prepare`，标准输入仅有 `role`、`primary`、`relay`，用原入口和备用入口的公网 IPv4，程序检查原连接集合。保存文件仅限本机使用。
3. 在 D 运行 `python3 -B standby_relay.py activate`，有 12 分钟本机回退。用各机的 `standby_peer.py 角色 attach` 逐台添加，先验证一台，再扩展。用 `verify` 核对原连接和新增路径，复验真实业务后各机 `confirm`，最后 D 的 `standby_relay.py confirm`。CLI 临时添加不会写回原启动文件。若失败，各机先 `rollback` 撤回附加启动项与连接配置，D 再 `rollback` 停用独立转发器。只删除连接配置可能保留已建立的连接，必须复查对端与路径。
4. **历史 r5 → r6 升级，仅用于复建。** 正式 r7 已接管这些进程。A、B 上的 r6 改动只涉及各自的 Go 调用端。r4 的 90 覆盖项保留签名和配置，r5 的 95 覆盖项保留作回退。从已验证 r5 迁移时，从仓库执行 `bash deploy/peer/build_recovery_legacy.sh /absolute/new/stage`。把同一份发布目录分别放到 B 和 A 的 r6 目录，核对摘要。按先 B 后 A 执行 `python3 -B recovery.py 角色 prepare`、`activate`，验证 B → C 两次调用及两端记录，A 核对全部目标、项目与授权确认，再分别 `confirm`。各有 12 分钟本机回退保护。A 的 Pi 仍在工作时不切换。程序只接受对应的目录、实际进程、配置及原始发布内容。
5. **仅适用尚未部署 r7 的历史环境。** r6 需要撤回时先在对应机器 r6 目录运行 `python3 -B recovery.py 角色 rollback`，仅删除这一版的 96 覆盖项并重启该调用端。回到 r5 后，在 **r5 原目录** 执行同角色的 `verify`。确需继续退至 r4 时才用该原目录内的 `rollback` 移除 95 覆盖项。不要在已装后续版本的机器重跑早期迁移。当前源码构建的 Go 已是 r6，旧版本须保留经核对的旧包。

**单链路演练。** 仅在获准的窗口、C 已连接两个入口且原业务已核实时使用。在 C 的上述私有目录核对[切换程序](../../deploy/peer/standby_check.py)。`python3 -B standby_check.py verify` 复核原模板和在运行的服务。`test` 先设置 125 秒本机恢复，再仅让 C 的 `clusterpilot-member-mesh` 暂时不能连接香港入口。东京确认新路径后保持 43 秒，等待 B 也看到 D，分别从 A 和 B 查询 C，核对两端路由、时间和回执。自动还原后，复核 `IPAddressDeny`、`DropInPaths` 为空，PID 未变，B 与 C 又能直连。需要提前停止时在本机运行 `restore`。如果出现意外覆盖项，先确认归属，保留无关配置。

**中断排查。** 多个目标同时失联时，分别检查 A 的邻居观察、新请求、原联系点和备用连接。Mac 换出口后同时核对两处的来源限制。业务出现 `invalid_deadline` 时比对两台机器的 UTC、最近一次成功校时和偏移量。单凭显示已同步不足以排除时钟停顿。恢复后按请求 ID 对账，查询超时不能证明未执行。用独立新查询复验，不延长旧请求的期限。历史参见[香港失联与时钟恢复](../delivery/results.md#香港失联与时钟恢复)。

### 主备连接连续观察

准备移走香港时，开发 Agent 在 A、B、C 和常开 Mac 分别用已有受信管理入口执行[本地观察工具](../../deploy/peer/contact_window.py)。示例在管理 Mac 从项目根运行，Linux 机器的标准输入经原管理通道直接传入对应脚本，按实际角色替换 C。工具只读取本机已登记的联系点、连接与当前直接邻居，不新增连接、不改设置、无需登录用户展示与交互页。

```sh
python3 -IB deploy/peer/contact_window.py Mac
ssh -T "$C_ALIAS" python3 -IB - C < deploy/peer/contact_window.py
```

默认每 5 秒采样 37 次。`transitions` 只记录状态变化，`missing` 表示没有登记的 D 连接，`disconnected` 表示已配置但未连接，`unconfirmed` 表示连接状态与直接邻居未相互印证，`unknown` 表示采集缺口。B 本机的原联系点为自身。任一缺失、观察不连续或最大间隔大于两倍计划间隔时返回 2。恢复后仍保留本次缺口。另查当前 E、F、读取送达和各端真实业务。`continuous=true` 不证明故障切换或服务读取成功。见[原网窗口](../delivery/results.md#p7-原网临时读取)。

### 比较失联前后的时间

用户询问「刚才为什么断开」。有权读取系统记录的管理员在受影响主机和一台对照主机上分别运行[时间检查](../../scripts/clock_report.py)。下例用 Bash 复核同一个 UTC 窗口。可将脚本单独交给本机 Python，不读取服务内容，不向其他机器传输原始日志。换日期时保留故障前后余量，跨启动时分别选择对应的启动记录。

```sh
set -o pipefail
journalctl -q -b --no-pager --since '2026-12-13 05:20:00 UTC' \
  --until '2026-12-13 06:05:00 UTC' --output=json --output-fields=PRIORITY |
  python3 -B scripts/clock_report.py
```

程序在同一次启动内用相邻两条记录的墙钟差减去单调计时差，单位微秒。结果以 UTC 标示差值绝对值最大的一组。`jumps` 统计绝对差至少两秒的组数，两秒仅为排查筛选值。`max_monotonic_gap_us` 仅表示两次记录相隔多久。日志稀疏不能证明机器停机。启动切换和单调时间逆序的相邻对会跳过并分别计数。输入不完整或没有可比较的记录时按失败处理。两台设备都未出现跳变也无法排除虚拟机暂停或持续时钟偏差。

## 设备互验与续签

用户已批准 B 上的 observer 读取东京 C 的主机名和资源。A 负责下发设备名单和业务确认。B 发起，C 本机验权并留存审计。管理 Pi、用户展示与交互页和持有引导凭据的执行服务均不负责签名。发行目录均在 `/opt/clusterpilot-releases` 下。A 的控制器、B 的调用端和三端的配置、签名与审计核对工具使用 `20261213-r7`。B、C 的 Rust 目标进程使用 `20261213-r8`。D 的角色仍为纯中继。

1. 用 `sha256sum --strict -c --quiet SHA256SUMS` 校验本机包。A 在 r7 运行 `python3 -B device_release.py A verify`。B、C 在 r8 运行 `python3 -B listener_release.py B verify` 或 `python3 -B listener_release.py C verify`。核对版本、期限、名单摘要相同。发布包只覆盖后端服务，保留 r4、r6、r1。网关经 [web9](#只读授权送达摘要)、[web10](#常开-mac-和发布设备名册) 升为 [web11](#退网预演目录与签名报告)。r7 的服务覆盖项为 `98-clusterpilot-devices.conf`，r8 增加 `99-clusterpilot-listener.conf`。
2. A 的 `clusterpilot-device-renew.timer` 每分钟唤醒单次签发服务，约 15 分钟签发一版，期限从签发算最多七天。签发账户只更新已批准的名单，保留设备绝对到期日，过期即移除。控制器只读签名结果，30 秒检查一次变更，各目标独立重试。控制器独立发送策略 3 的业务确认。检查定时器、服务最近一次结果和三端确认，不能只看服务为 active。
3. 通过受信运维通道将仓库的 [device_check.py](../../deploy/peer/device_check.py) 作为标准输入交给各机 `python3 -IB - A`，或将参数换为 B、C。两端确认 ID 应与 A 对应，C 可附加本轮 B 读取得到的 ID，校验每个请求恰有一次有效采样与设备版本。续签交错时等下一次送达后重新核对。再按[两端回执](#核对并发布两端回执)比较采样摘要。

**当前目标启动与回退。** [Rust 目标](../../node-rs/src/main.rs)仅在指定地址暂未分配时退避等待，最长 15 秒。拒绝改用通配地址。已占用端口和权限错误仍立即失败。在独立目录运行 `bash deploy/peer/build_listener.sh /绝对路径/新目录`，核对程序与[发布助手](../../deploy/peer/listener_release.py)。从已确认的 r7 升级时，逐机在 r8 运行 `python3 -B listener_release.py B prepare`，C 替换角色。按序执行 `activate`、读取与收据核对、`verify`、`confirm`。使用本机 12 分钟定时保护。仅回退该补丁时用 r8 的 `rollback`，恢复 r7 的同一权限和审计。升级后原 r7 目标脚本会拒绝不同的二进制，禁止绕过。确需回退设备互验时先恢复到 r7，再按下文操作。

**Rust 源码迁移状态。** `build_listener.sh` 现在打包 Rust 的 `clusterpilot-listener-maintenance`，不再把 `listener_release.py` 放进候选包。现有 r8 服务仍由已部署的 Python 发布助手维护。本轮没有构建或部署 Linux 包；由于 r8 是已用路径，正式升级前须另定不可变版本目录，并把切换、服务覆盖和回退检查改为该版本。

Rust 监听更新器候选版本固定为 `/opt/clusterpilot-releases/20261216-r14-listener-rust`。它要求底层 r13 设备包已安装，服务仅替换 `99-clusterpilot-listener.conf`，并仍使用设备策略与名单状态。候选命令为 `./clusterpilot-listener-maintenance B|C prepare|activate|verify|confirm|rollback`。当前正式机继续使用已安装 r8 包内的 `listener_release.py`。

**r7 交付与恢复。** 在配置好 Linux amd64 交叉工具的独立副本执行 `bash deploy/peer/build_device.sh /绝对路径/新目录`。按角色将清单和文件交给该机专用的新发行目录，目录仅 root 可写。首次迁移限已核实的 r4 目标、r6 调用端和原有授权。已在运行的设备不得重新初始化或从首次名单覆盖状态。

**Rust 源码迁移状态。** 2026-12-16，本地 `build_device.sh` 已改为构建 `clusterpilot-device-maintenance`，替代候选 r7 包中的 `release.py` 与 `device_release.py`。12 月 17 日 Linux 候选已通过[构建和清单审查](../delivery/results.md#2026-12-17-退役回执与无工具链安装)，正式主机仍按各自已安装包中的工具维护。r7 是固定路径且已用于正式服务，不能把这份同名候选包覆盖到现有 r7。后续发布前须为新发行目录指定独立版本，并按实机当前服务覆盖项重新核对迁移和回退路径。正式切换不属于本地源码迁移。

设备维护 Rust 候选版本固定为 `/opt/clusterpilot-releases/20261216-r13-device-rust`。独立打包后，A、B、C 分别使用构建产物的对应角色目录作为此版本内容，并保留 `SHA256SUMS`。在完成 Linux 构建与隔离安装验收前，以下命令仅描述代码入口，不要将其视为当前主机的操作说明。候选包入口为 `./clusterpilot-device-maintenance A|B|C prepare|init|issue|enable|export|apply|stage|activate|rollback|verify|confirm`。

- 现行已部署包从 [device_release.py](../../deploy/peer/device_release.py) 进入。各机先执行 `prepare`，确认 A 没有进行中的 Pi 请求。A 的 `init` 只输出签名公钥，B、C 通过受信管道接收并分别执行 `init`，私钥均由各机服务用户本机生成。A 的 `issue` 仅接收两份核准的公钥与原网最早成员到期时间。原始设备身份库和业务凭据不得外传。
- A 执行 `enable`，再由 `export` 通过受信任管道将公开签名文件交给 B、C 的 `apply`。三端 `stage` 通过后先 B、C 再 A 执行 `activate`。每机有独立的 12 分钟本地恢复定时器。核对实际调用、策略、名单与所有者入口后再逐台 `confirm`，确认恢复定时器已解除。
- 只有需要回退该机时才用 r7 同角色的 `rollback`。A 调用端恢复 r6。B 调用端回 r6 且本机目标转策略 3。C 使用新程序升至策略 4，仅保留 A。即使 B 仍有旧身份也不得接受。回退后恢复成员互调需重新核准更高版本，不能删策略文件或重装旧目标。
- 正式退役需先有具体设备批准、排空及交接记录。设备撤销使用 [device_publish.py](../../deploy/peer/device_publish.py) 的专用签发账户与受核对的当前名单版本。旧公钥永久进入退役记录。设备停用、业务撤权、原网资格和所有热连接的状态须分别核对。未送达的决定仍待确认。

## 七天只读授权与版本历史

本节记录 r4 的基础配置，当前调用端和目标见 [r7](#设备互验与续签)，Go 调用端和附加中继见[上一节](#常驻中继和调用端恢复)。2026-12-13，Linux 在各机的 `/opt/clusterpilot-releases/20261213-r4`，当时域名入口 `20261213-web4`（现行入口见[站点版本表](#真实项目认知网络发布)），Mac 运行 rust-v3。首次安装、旧发布包仅用于复查演进过程。执行身份、网络和引导流程没有跟着页面升级。证据见 [r4 验收](../delivery/results.md#七天只读授权与项目历史上线)。

| 位置 | 当前职责及自检 |
| --- | --- |
| A | 业务控制器与两台 Linux 节点使用 [r7](#设备互验与续签)。Python 入口、Pi 的七项工具和历史导出程序沿用 r4。管理 Agent 没有签发私钥 |
| B | Rust 目标策略 2。observer 只可读 C 的两项数据。使用 r1 的授权身份和本机入口 7416，在 r1 执行 `python3 -B source.py query`，按[现行版本](#设备互验与续签)核对名单与目标收据 |
| C | Rust 目标策略 3。管理身份可用原有入口。B/observer 须同时通过设备互验和[七天只读确认](../architecture/access.md#低风险只读的七天上限)。旧 r4 的固定策略 2 检查已不适用 |
| 管理 Mac | rust-v3 的程序沿用 rust-v2 的设置、项目路径、审计和策略 2。在仓库运行 `python3 -B deploy/web/check_owner.py --handoff --continuity` 核对域名静态资源、授权、项目历史及本机 HEAD。会替换未使用的同类交接凭据，检查结束注销本次会话 |

用户在用户展示与交互页选东京 C，查看「离线读取权限」。展开「项目 → 版本历史」按请求编号核对。管理 Pi 用 `clusterpilot_projects` 空参数列副本，指定 `project` 和 `node` 后读取相应历史。刷新版本用 `clusterpilot_revision`。B 历史仍按[人工导入](../network/peer-trial.md#离线核对两端已发生的调用)逐端核对，再从 A 的[现行入口发布汇总](#核对并发布两端回执)。所有者目录、历史记录和实时采样彼此独立。

**历史 r4 复建。** [历史构建脚本](../../deploy/peer/build_continuity_legacy.sh)需要 UI 依赖及 x86_64-unknown-linux-musl Rust 工具链。由仓库根目录执行 `bash deploy/peer/build_continuity_legacy.sh /absolute/new/stage`。将 A、B、C 各自目录下的版本分别传到对应机器的发布根目录，核验每处 SHA256SUMS、归属和旧服务状态。以下步骤只用于还原本次历史升级，已升级机器不能重复执行。

1. 从新目录运行[增量切换工具](../../deploy/peer/continuity.py)。在 A、B 分别执行 `python3 -B continuity.py A stage`、`python3 -B continuity.py B stage`。A 生成独立签名种子 `/etc/clusterpilot/read-window.seed`，只经 systemd 凭据交给管理进程。受信管理通道将 A 的 `python3 -B continuity.py A public` 标准输出送至 C 的 `python3 -B continuity.py C stage` 标准输入。不要传输种子、网络密钥或整个部署目录。
2. B 先 `activate`，核对原路径和 observer 再 `confirm`。C 随后 `activate`，紧接着 A `activate`。动作均使用 `python3 -B continuity.py 角色 动作`。C 在收到首次确认前暂停接受 B 查询。A 无正在执行的 Pi 对话时才切换，重启网页会结束临时会话。核对完整读取、签发、接收和历史后，在 C、A 分别 `confirm`。各 Linux 节点各有 12 分钟本地回退保护。
3. Mac 用默认特性发布构建后执行 `python3 -B deploy/peer/continuity_mac.py activate --binary node-rs/target/release/clusterpilot-node`。仅替换程序，启动或策略检查失败时尝试恢复。再按表格核验。
4. **故障与回退。** r4 内的 `python3 -B continuity.py 角色 rollback` 只适用于仍处在这次发布的机器。C 恢复时升至策略 3，只准 A，停用 B 的读取，先由新版 Rust 转存策略再换旧程序。B 退回前先停用其对 C 的旧调用或收回 C 的 B 权限。A 退回会停止续期，C 已收到的授权仍可用到原期限。Mac 用 `python3 -B deploy/peer/continuity_mac.py rollback`。不要删除高水位、恢复旧浏览器状态或覆盖后续授权。线上回退未实演。
5. **仅撤权。** 保留 A 当前作用域，将对应 `read_windows` 项设为 `withdraw: true`，重启 `clusterpilot-controller` 并核对目标已保存撤回且下一次调用被拒。同版不可重新放行。紧急时先在 C 以更高策略禁用该主体。新版本需重新制定发布与恢复步骤，历史升级工具只匹配原清单。管理端无法确认时禁止声称全网撤权完成。

### 试验设备入口的恢复边界

适用于[两入口试验](../network/deployment.md#只读服务的两个入口)，正式 C 尚未启用。用户批准读取范围，A 的授权服务负责确认，B 仅从自己的调用端发起，C 持有设备私钥并执行。开发 Agent 用隔离身份核对下列处理，管理 Pi 和引导执行服务不持有设备签名根。

1. 先核对 C 的服务版本、目标身份、公钥来源、名单版本、目录权限、时钟、业务确认与两端记录。签发者、调用者和目标各用自己的目录，清单只传签过的公开信息。名单有效期和业务有效期分别检查，两者都不会因为一次调用或重启而延长。
2. 已确认 A 可读而 B 不通时，分别核对传输、设备入口、授权和业务记录。入口只在回环监听，管理服务启动成功不代表设备入口已就绪。设备目录锁超过约半秒会使本次核对失败。若授权仍有效，恢复同一份可信设备状态后观察到一次新采样才算恢复。资料丢失、身份不明或旧快照均不得据此自动重建。
3. **启用后不能直接退回旧程序。** C 在原审计旁的策略文件保留 `device_required`。若需暂停 B，使用支持该标记的程序和更高的服务策略，仅保留 A/controller。核对 A 新读、B 两入口均无新采样，并保持该标记。旧程序拒绝新状态。之前的 r4 回退命令不适用于这个试验。
4. 恢复受保护的 B 需要可用的设备凭据、有效名单和匹配的授权。若已切为仅 A 的策略，重新批准时提高版本并取得新的业务确认。若设备已退役，用新密钥重新入网。不能删除策略文件、用旧审计路径的副本重置版本或把设备通道改成普通转发。

**升级顺序。** [旧版升级对照](../delivery/results.md#管理与设备入口分离)验证了只换程序可以保留原确认。启用新入口须在 C 升高服务策略版本，A 需要对该版本重新确认。应先准备双方设备资料、B 的新路径和 A 的匹配配置，等 A 可用时再切换。C 启用新策略到新确认落盘期间，B 无法取样。正式灰度前还要覆盖现行私网寻址、持续续签及保留管理能力的自动回退。按[复现方法](../network/peer-trial.md#复现管理与设备入口分离)先跑本机，另用独立目录和试验身份跑异地。不要把试验配置直接装入正式 C。

## 历史版本 r3 与项目查询

以下为 r3 历史记录，当前版本与操作见[本节上方](#七天只读授权与版本历史)。

2026-12-13，A 的管理主服务、Pi 工具和回环页面已切到 r3，域名入口用 web3，Mac 节点用 rust-v2，B、C 保持 r1。所有 Linux 版本目录都在 `/opt/clusterpilot-releases/20261213-版本`。项目配置和凭据在各自机器增量处理。证据见[项目查询与换网恢复](../delivery/archive-releases.md#项目查询与换网恢复)。

1. 在管理 Mac 打开 [用户展示与交互页](https://cluster.aglearn.ai/)，选择项目 ClusterPilot，点击「查询版本」。或请管理 Pi 先用 `clusterpilot_projects` 列授权副本，再用 `clusterpilot_revision` 读取。开发 Agent 可运行 `python3 -B deploy/web/check_owner.py --handoff --project`，与本仓库 Git HEAD 比对。该操作会替换未用的同类一次性交接，完成后注销本次检查会话。
2. A 当前使用 r3 的 `settings.json`，其中 `agents.management.project_nodes` 为 `{"ClusterPilot":["Mac"]}`。Mac 的 `~/Library/Application Support/ClusterPilotNode/rust-v2/settings.json` 在 `projects` 把 ID 映射到本地绝对路径，在 A/controller 的 `read_projects` 指定获准 ID。更换目录或权限须提高目标策略版本，保留审计和高水位。主服务单独改目录不会给目标授权。
3. r3 的两个 `80-clusterpilot-project.conf` 覆盖旧启动参数。[切换程序](../../deploy/peer/project_release.py) 同步 Pi 扩展和 7 项工具白名单。验收在 A 的 r3 目录执行 `python3 -B check_owner.py`，用请求编号核对 Mac 目标账本。登记路径、工作区代码和网页登录文件不进入发布包。B → C 收据导入后仅在 r3 运行 `python3 -B project_release.py publish`。
4. [历史构建程序](../../deploy/peer/build_project_legacy.sh) 从仓库根目录用 `bash deploy/peer/build_project_legacy.sh /absolute/new/stage` 生成 r3 和 web3。仅用于还原从 r1 管理端、r2 页面、web2 登录向本版升级的历史步骤。新版本应另建目录和新覆盖项，先比对 SHA256SUMS 和当前服务定义。不要在已经升级的节点重复运行迁移。当前目录和旧版本都不得整包回传。
5. 首次升级 Mac 在仓库根部用 `cargo build --release --locked --manifest-path node-rs/Cargo.toml --bin clusterpilot-node`，再运行 `python3 -B deploy/peer/project_mac.py stage --binary node-rs/target/release/clusterpilot-node --checkout "$PWD"`。A 的 r3 目录运行 `python3 -B project_release.py stage`。两端按 Mac、A 顺序使用各自脚本的 `activate`，完成回验后各自 `confirm`。两端各有 12 分钟本地回退保护。切换前检查没有在途对话，重启网页登录服务会结束临时登录。
6. 若需撤回本次配套发布，先核对 A 与 Mac 仍是本版，旧服务授权未被撤销。A 在 r3 运行 `python3 -B project_release.py rollback` 恢复 r1 管理端和工具、r2 页面与 web2 入口。Mac 在 rust-v2 运行 `python3 -B project_mac.py rollback`，以原程序和原权限、策略 3 启动。回退后必须以更高版本继续。不得删除或降级 `.policy`，不得恢复旧的浏览器授权文件。正式回退未演练。

## Mac 独立出口

用户可以继续在 Mac 上选择任意日常代理。开发 Agent 维护用户级网络助手，Mac 按已登记的地址直接联系两处入口并向 A 发送签名报告。A 上的管理 Agent 和引导执行服务均没有变更主机来源规则的权限。线上结果见[Mac 独立出口上线](../delivery/results.md#mac-独立出口上线)。

### 日常复查

1. 在已登录的管理 Mac 仓库根运行 `python3 -B deploy/peer/physical_mac.py verify`。`physical_B`、`physical_D` 分别是香港、土耳其专用连接状态。`original_up` 和 `transport_up` 仍只表示旧的原入口、旧的备用连接。`contact_B`、`contact_D` 表示该处至少有一条连接。核对 `relay_seen` 和第一行邻居与路径。`physical sockets observed` 只按本助手 PID、两处登记地址和物理接口检查当前连接，另列 A 的 HTTPS 回报。A 的连接可能在两次回报间释放，需结合回报新鲜度判断。单看端口监听不算通过。
2. 从 Mac 物理接口直达两台受信主机。B 到 `/opt/clusterpilot-releases/20261213-physical1`，D 到 `/opt/clusterpilot-20261213-physical1`，先执行 `sha256sum --strict --quiet -c SHA256SUMS`，再执行 `python3 -B physical_origin.py B verify` 或 `python3 -B physical_origin.py D verify`。核对计划内主机、原固定来源、实际新会话和被保护服务 PID。此操作用于复查该次发布。服务正常重启、主机换址或改变拓扑后，先重新建立基线。不要照旧确认。
3. 在管理 Mac 依次运行 `python3 -Bu deploy/web/check_links.py --wait 55` 和 `python3 -Bu deploy/web/check_owner.py --handoff --continuity`。第一条仅检查现有顺序、路径和预演，第二条复验 A → Mac 的当前版本读取、七天确认及 C 资源。登录会话用毕注销。`sharedEgress` 来自 HTTPS 回报，需另查两处组网服务的实际连接。
4. 新助手绑定回环 `27461`、`27462`，只转到本机清单中的香港和土耳其入口。Mac 的 `links/physical.json` 仅保存 A 已登记的 IPv4，0600。单个 IPv4 连接使用带默认路由的实际 `en` 接口，原 TLS 域名不变。若只能使用隧道或当前网络阻断直达，物理连接会显示不可用。原连接仍可用时可以继续组网。独立回报受阻时 A 会显示过期，不能由此推出设备离线。

### 首次安装与物理地址变更

- 首次安装前先核对现有 `links`、`standby` 清单和主备策略。用 `bash deploy/peer/build_links_legacy.sh "$STAGE"` 生成全新的私有目录。管理 Mac 以当前登录用户运行 `python3 -B deploy/peer/physical_mac.py activate --stage "$STAGE/mac"`。只替换助手，保留原始签名种子及策略。`before-physical-v1` 保存旧程序、摘要和本次文件指纹。现有部署不重复安装。
- 在 B、D 各自使用全新的 root 所有 0700 目录，放入 [physical_origin.py](../../deploy/peer/physical_origin.py)、[standby_origin.py](../../deploy/peer/standby_origin.py)、[standby_relay.py](../../deploy/peer/standby_relay.py) 和 [release.py](../../deploy/peer/release.py)，校验四份摘要。D 另核对原中继发布清单。管理连接必须从 Mac 绑定同一已核实的物理接口直接发起，使用原有 SSH 主机密钥校验和管理身份。若两地所见物理来源不一致，先分别核实。变更不需要向 D 交付原网管理密钥。
- 由管理员把受信登记中的 A、B、C、D 四个角色及其固定 IPv4 通过标准输入提供为 JSON。以后变更只追加 `previous`，取同一入口已确认的上一份物理来源。新来源取自当前直达管理连接，禁止根据在线数量推断。两台主机均先执行 `python3 -B physical_origin.py 角色 plan`，核对原三处来源、A 同机发布者 E 和业务基线。B 保留原三项，其中包括 B 旧出口，D 保留 A、B、C。只准新增或替换一个独立的 Mac 地址。不要在聊天、命令参数或仓库留下映射。
- 逐台使用相同输入执行 `activate`。本机有 12 分钟保护。B 只改项目表中的组网入口来源，D 同步专用表和该服务的地址限制。首次发布时 D 的服务运行时地址另行重新应用，当前源码已纳入这步，与最初主机上的一次性发布脚本分开保留。中途退出时，用本次私有目录里的 `refresh-pending.json` 核对 PID、已生效规则及临时属性。若系统生成的临时属性内容与本次期望不同，停止确认并复查，勿覆盖其他维护者配置。D 始终不持原网资格。
- 依次检查本机与两台主机的 `verify`、两处真实物理会话、原有成员和 A → Mac 新查询后，各执行 `confirm` 并确认定时保护已解除。变更异常时在本次发行目录内执行对应角色 `rollback`。程序只在已知先前文件或本次文件且服务 PID 未变时恢复。遇到外部更改要保留现场。核对目标调用、旧路径和服务实际会话，不以文件写入成功代替验收。
- 需要撤回 Mac 用户级新增功能时，先确认旧连接可用或另有已验证的管理路径。运行 `python3 -B deploy/peer/physical_mac.py rollback`，只移除专用回环连接并恢复助手。若原连接仍然都不通，撤回会使 Mac 脱离原网。不要执行原 `standby_peer.py rollback` 或删除原 EasyTier 身份。

### Mac 换出口后的复查

以下仅供复查独立出口安装前的旧拓扑。当前四来源配置以及 A 上的 E 使用[独立出口流程](#mac-独立出口)，不运行下列旧换源程序。

先核对 Mac 的网络进程、私网地址与服务状态，再看 A 的邻居观察和 B 的实际对端。A 无法联系 Mac 时不要重新签发凭证。仅当原 Mac 出口过期，且管理连接与 Mac 组网确实使用相同新出口，才在 B 更新项目入口规则。经过跳板或代理且出口不一致时停止这一步。

[单地址更新程序](../../deploy/peer/mac_origin.py) 适用本次三条来源的拓扑。管理员从 Mac 原有受信连接在 B 新建 0700 独立目录，放入程序与 [发布工具](../../deploy/peer/release.py)。先确认只剩 A、C 直连并核对生效规则。执行 `python3 -B mac_origin.py activate`，只替换指定 EasyTier 入口原 Mac 的一个 IPv4，保持另两条不变。核对三台均重连并从 A 查 Mac 后再 `confirm`，否则让本地定时保护回退或执行 `rollback`。旧版本和本次脱敏证据见 [记录](../delivery/archive-releases.md#项目查询与换网恢复)。不自动信任任意新出口。

**土耳其 D 同步核对。** Mac 回到原网后从本机复查 `standby_peer.py Mac verify`。共享出口的 Mac 与 B 在 D 上可能是两条连接、一条来源规则。D 独立配置，不会随 B 的规则自动更新。D 的[换出口程序](../../deploy/peer/standby_origin.py)只适用于上面的四个角色、同一台 D 和已验的原版发布。D 上的只读核对已测。实际换源只完成模拟验证。

1. 管理员用原受信入口在 D 检查 `/opt/clusterpilot-relay` 的 `SHA256SUMS`，把单个换出口程序放在新建的 0700 私有目录。执行 `python3 -B standby_origin.py inspect`。程序从原 D 目录导入经核验的服务与规则模板，只输出数量与检查状态。若已有四条预期连接，核实各端和实际调用后结束，不要重复应用。
2. 必须更换时，先确认同一个 Mac 已经在 B 恢复，D 独立管理通道可用。由管理员从可信登记取变更前的 `A`、`B`、`C`、`Mac` 对应的原公网 IPv4，作为四字段 JSON 通过标准输入交付。新值来自这台 Mac 直达 D 的管理连接。经过跳板、未确认出口一致或缺少旧映射时停止。运行 `python3 -B standby_origin.py plan`。检查 D 仅余三台固定服务器会话，文件与生效规则相符。共享来源不移除。
3. 确认原路径可用并安排变更窗口后，用同一输入执行 `activate`。保留 12 分钟本机恢复保护，受控更新 D 的独立服务规则与来源表，不发出重启请求。PID、原配置或实际来源不符时先复核。确认 D 四条会话与各角色对应、Mac 两条连接、A → Mac 新查询成功后才执行 `confirm`，否则在该目录 `rollback` 并复查。记录含地址的文件只保留在受控目录内。

## 历史版本 r1 只读服务与回退

以下为 r1 历史基线。现行入口请看[常驻中继和调用端恢复](#常驻中继和调用端恢复)。2026-12-13 版本 `20261213-r1` 在 Linux 主机的 `/opt/clusterpilot-releases/20261213-r1`。下面涉及脚本的操作都在对应机器的该目录完成。开发 Agent 维护代码，管理员控制发布与服务授权。Pi 仅能调用工具，独立执行服务仍单独处理引导。版本目录在各机器上可能含仅受限账号可读的本机文件，不得整目录复制、打包回传或提交。

| 位置 | 生效入口 | 现场核对 |
| --- | --- | --- |
| A | `clusterpilot-controller` 与 `clusterpilot-ui` 的 systemd 覆盖项指向新版 Go 与 Python。Pi 扩展和工具白名单沿用原路径。以后改目标目录或授权，应核对当前进程使用的 `settings.json`，原配置为回退用 | [检查程序](../../deploy/peer/check_owner.py) 用现有所有者身份查 B、C、Mac 并验证选机。仅在三台均在线、授权与这批发布一致时运行。不会输出主机名、对话或密钥 |
| B | `clusterpilot-node` 运行 Rust。另有 [clusterpilot-peer](../../deploy/peer/source.py) 运行 Go，仅监听回环 7416，使用 systemd 动态用户和独立凭据 | 管理员执行 `python3 -B source.py query`，B 的 observer 查 C，核对 B 的 `/var/lib/clusterpilot-peer/audit.jsonl` 与 C 的同一请求 |
| C | `clusterpilot-member-node` 运行 Rust，授权 A/controller 与 B/observer。私网规则由 [filter.py](../../deploy/peer/filter.py) 单独变更 | 审计为 `/var/lib/clusterpilot-member-node/audit.jsonl`。只追加来自 B 的私网 7411。原 A 对 C 的私网 SSH 与 7411 保留 |
| Mac | 现有用户登录项 `org.clusterpilot.node` 指向 `~/Library/Application Support/ClusterPilotNode/rust-v1` 中的节点和配置 | 用 `launchctl print gui/$(id -u)/org.clusterpilot.node` 看启动状态。用 A 查询核对。原网络客户端与原服务文件均保留 |

[发布脚本](../../deploy/peer/release.py) 为本批从原 Go 版本升级的单次程序，不是重新入网命令。Linux 分别在新目录核验文件摘要，执行 `python3 -B release.py B stage`、`activate`、`confirm`，其中 B 按实际角色替换。每次切换前在本机设 12 分钟自动回退，确认后保留覆盖项和旧文件。C 的规则需另行核对当前状态、生成差异、验证并确认。Mac 的[升级程序](../../deploy/peer/macos.py) 使用用户登录项与本地回退进程。A 切换前检查网页是否有未结束对话。后续版本需使用增量配置，保留现行调用身份与授权版本。

**撤回顺序取决于故障。** 只需撤销 B → C 时先停用 B 的本地调用服务并移除其开机启用，C 运行 `python3 -B filter.py rollback` 还原受管规则，再从 C 的生效授权中移除该主体并递增版本，重启验证。C 切回原程序时，先让 B 停用该调用。撤回单一服务用相应机器上的 `python3 -B release.py C rollback`，A、B 分别替换参数。Mac 运行 `python3 -B deploy/peer/macos.py rollback`。旧目标只认识原 A，不支持容量。原程序只适用于原 A 的凭据和权限至今仍有效的情况，如已撤权，先保持停用并前滚修复。保留审计旁的 `.policy` 和全部双端记录。每次都核对原管理入口、从 A 的实际新请求以及已有业务。

## 历史版本 r2 页面更新与回退

以下保留 r2 发布和恢复说明。当前组合见[正式版本](#七天只读授权与版本历史)。回退至 r2 后，A 的用户展示与交互页使用 `/opt/clusterpilot-releases/20261213-r2`。A 的 Go 主服务和其他机器的版本保持 r1。r2 的 `70-clusterpilot-owner.conf` 覆盖 r1 的 `60-clusterpilot-peer.conf`，仅作用于 `clusterpilot-ui`。先回退 r2 再考虑回退 r1。校验记录见 [第二次发布](../delivery/archive-releases.md#用户展示与交互页第二次发布)。

- 查看 B → C 的历史时，页面只读管理员生成的 [限定字段文件](../../ui/peer_history.py)。更新时先按 [人工导入](../network/peer-trial.md#离线核对两端已发生的调用) 核对 A 上的账本，再从 r2 运行 `python3 -B owner_view.py publish`。根目录下的 `owner-receipts.json` 以 0640 原子替换，限于 B/observer → C 的最近 40 条。仅当 B、C 仍在所有者目录时展示，文件缺失或格式无效时关闭该视角。实际汇总时刻与原请求时刻分开。页面账号不授予账本权限。无持续同步。
- 复现一次新安装时，先确认只有 r1 覆盖项。把 [页面切换脚本](../../deploy/peer/owner_view.py)、[发布工具](../../deploy/peer/release.py)、[对账工具](../../scripts/peer_report.py)、[验收脚本](../../deploy/peer/check_owner.py) 放在受控发布目录根部，放入 [ui 的构建结果与处理器](../frontend/current-page.md#本地构建与演示)。核对包摘要、旧版本及对话状态。执行 `python3 -B owner_view.py activate` 时先安排 12 分钟自动回退。如果已有其他 70 覆盖项，保留该版本并重新规划增量升级。
- 切换后用所有者入口和验收脚本核对资源、登录边界、真实对账数量与已知的双端请求 ID。全部通过才执行 `python3 -B owner_view.py confirm`。需撤回时在对应目录执行 `python3 -B owner_view.py rollback`，确认原页面和新查询可用。保留受限账本与原审计。

## 现行互联限制

| 所在层 | 工作区现状与影响 |
| --- | --- |
| 联系点 | Rust `clusterpilot-prepare` 生成一个显式 TCP 对端。C 的既有部署以 B 为联系点。原模板仍为单入口，四台现有设备已通过[附加连接](#常驻中继和调用端恢复)接入独立转发 D。重新入网还依赖可验证身份 |
| 成员身份 | 既有 C 的设备凭证由 B 签发，Mac 的设备凭证也在 B 管理。D 不发布原网成员信任。[冷启动试验](../delivery/archive-trials.md#备用联系点冷启动与撤权回归) 验证了公钥授权快照可接纳原设备，也发现回退旧快照会恢复已撤销的入网权 |
| 自动直连 | [新成员服务](../../deploy/bootstrap/clusterpilot-member-mesh.service) 显式配置 `--disable-p2p`、`--disable-udp-hole-punching`、`--disable-tcp-hole-punching` 和 `--no-listener`。显式连接 B 仍可能是直连。不能据此推断 C 会主动与其余成员建立直连 |
| 服务范围 | 现行新机模板仅允许 A 主动访问管理入口，另接受本机发起且已建立的同私网 TCP 连接的回包。C 原有规则保持原状，候选更新[试验后已回退](../delivery/results.md#p7-原网临时读取)。B、C、Mac 使用 Rust 只读服务，C 单独允许 B 的 observer 读取主机名与资源。C 没有反向权限 |
| 网络观察 | [定时采集](../../ui/clusterpilot-peers.service) 只读取 A 的邻居信息。页面上的中继关系是该时刻 A 的观察，不能判定 B → C 的路径 |

这些限制来自原有 A 管理成员的部署范围。不要把现行模板作为自动互联的推荐配置。目标方案要同时覆盖网络发现、目标服务访问范围和调用者身份。现有安装脚本按安装包摘要判定是否已执行，升级现有成员需单独制定可回退的办法。

## 本地运行

在仓库根目录运行检查并构建。主体为 Go 标准库程序，在 Linux 或 macOS 构建。页面测试和语法检查分别使用 Python 3.9 或更高版本和 Node.js，仅构建 Go 程序时可跳过这两项。使用自然语言入口时，由用户在 Pi 中配置自己选择的模型 API。下文的 Agent 令牌用于向 ClusterPilot 主服务表明调用身份，模型认证由 Pi 的配置处理。

```sh
go test -race ./...
go vet ./...
python3 -B -m unittest discover -s ui
node --check ui/app.js
go build -o /path/to/clusterpilot .
```

在仓库之外建立测试目录并进入该目录，以下相对路径均以该目录为基准。生成两个 Agent 凭据以及单独的 A 到 B 服务凭据。

```sh
umask 077
openssl rand -hex 32 > agent.token
openssl rand -hex 32 > guest.token
openssl rand -hex 32 > node.token
openssl req -x509 -newkey rsa:2048 -nodes -sha256 -days 30 \
  -subj '/CN=clusterpilot-local-b' -addext 'subjectAltName=IP:127.0.0.1' \
  -keyout b.key -out b.pem
```

A 的 `a.json` 包含管理 Agent、一个无授权测试身份和已登记的 B。

```json
{
  "listen": "127.0.0.1:7410",
  "audit_file": "a.jsonl",
  "agents": {
    "management": {"token_file": "agent.token", "nodes": ["B"]},
    "guest": {"token_file": "guest.token", "nodes": []}
  },
  "nodes": {
    "B": {
      "endpoint": "https://127.0.0.1:7411",
      "ca_file": "b.pem",
      "token_file": "node.token"
    }
  }
}
```

B 的 `b.json` 指定只读接口、监听地址和 A 到 B 的凭据。

```json
{
  "listen": "127.0.0.1:7411",
  "audit_file": "b.jsonl",
  "token_file": "node.token",
  "cert_file": "b.pem",
  "key_file": "b.key"
}
```

在测试目录的两个终端中分别启动对应进程。

```sh
/path/to/clusterpilot node b.json
/path/to/clusterpilot controller a.json
```

用已配置模型的 Pi 加载 [ClusterPilot 扩展](../../pi/clusterpilot.ts)。扩展注册列出节点、读取主机名、读取容量、比较容量和申请接入五个工具。本例只启用前两个，调用凭据由扩展从文件读取。启动后可对 Pi 说“列出可管理的节点，查 B 的主机名”。用返回的请求 ID 在 `a.jsonl` 和 `b.jsonl` 查找同一条查询记录。

```sh
CLUSTERPILOT_AGENT_TOKEN_FILE="$PWD/agent.token" \
  pi --no-extensions --no-mcp --no-tools \
  --tools clusterpilot_nodes,clusterpilot_hostname -e /path/to/ClusterPilot/pi/clusterpilot.ts
```

若修改 A 的端口，启动 Pi 时通过 `CLUSTERPILOT_CONTROLLER_PORT` 指定同一端口。模拟无授权身份时，以 `guest.token` 启动另一 Pi 实例。停掉 B 的进程可以复现不可达，重启后查询应返回新采样。

## 转到两台服务器

1. 沿用两台机器现有的登录入口，按 A1 配置和核对 EasyTier 的双向节点名解析及连通性。
2. A 的主服务继续只监听回环地址。B 将接口绑定在其 EasyTier 私网地址，通过访问控制只向 A 开放该端口。A 以 B 的私网节点名访问；部署时签发带该 DNS 名称的 TLS 证书，并在 A 上配置对应信任证书。
3. 以不同的低权限系统账号运行 A 的主服务和 Pi。管理员维护主服务配置。就查询身份而言，Pi 账号读取自己的 Agent 凭据，A 的主服务读取各 Agent 凭据及 A 到 B 的服务凭据。部署页面后，页面服务也以 cp-agent 账号运行，另需所有者目录和网页凭据。B 端仅节点服务账号可读取服务凭据及 TLS 私钥。分别限制审计日志、凭据和配置所在目录的读取及写入权限，服务配置使用绝对路径。
4. 用实际 Agent 验证 A2–A4，在两台机器上收集脱敏日志。按下节部署独立执行服务并复验 A5。

### 原两轮部署的组网配置

A、B 使用 EasyTier 2.6.4。系统服务 `clusterpilot-easytier.service` 的附加配置 `60-device-credentials.conf` 从仅 root 可读的 `/etc/clusterpilot/easytier-secure.env` 载入认证模式和本机身份。专用凭证库位置为 `/var/lib/clusterpilot-easytier/credentials.json`。管理员可在签发端使用 `/opt/clusterpilot/bin/easytier-cli credential list` 查看到期时间，使用 `credential revoke <设备凭证 ID>` 撤销设备。签发结果含密钥，仅可经专用凭据通道交付。两端的本机管理端口 15888 限 root 访问。

两端通过 `65-resource-filter.conf` 在组网启动前载入 `/etc/clusterpilot/mesh-resource-filter`。当前 IPv4 私网允许指定的节点互相做连通探测，B 额外允许 A 访问 7411。B 的传输入口 TCP 11010 由 `/etc/clusterpilot/overlay-filter.nft` 限制来源。Mac 首次接入时已加入其当前 VPN 出口的单个 IPv4 地址。换网时若出口变化，需重新核实来源并更新 B 的这一条规则。当前 Mac 设备凭证 `cp-mac-2026-12-10` 有效期为 10 年，可单独撤销。Mac EasyTier 客户端未绑定服务器静态公钥，因为客户端在绑定时报告公钥不在可信列表；Mac 的只读主机名服务仍使用 A 配置的 CA 校验 TLS 和独立 Bearer 凭据。Pi 的只读授权由主服务另行配置，持续到管理员更改为止。

A 到 Mac 的新建 TLS 连接实测为 2.15–4.05 秒，原 4 秒上游超时会在慢连接时留下不足的余量。旧版主服务的上游超时和 HTTP 写入时限均为 8 秒。2026-12-12 工作区的 [Go 代码](../../main.go) 已将写入时限改为 10 秒，上游仍为 8 秒，工作区的页面后端和 Pi 查询工具等待上限均为 12 秒。[P10 本机接口回归](../delivery/archive-trials.md#本地跨语言互调与慢请求回归) 已通过，线上版本另行确认。旧版慢请求可能丢失失败原因，见 [本地对照](../delivery/archive-trials.md#慢响应与页面复查)。真机验证通过 A 的 Pi 请求 Mac 主机名，并按同一请求 ID 核对 A 与 Mac 的审计记录。最新结果和待复验项见 [Mac 接入与只读查询](../delivery/archive-original.md#日常-mac-接入与只读查询--通过)。

复验时，先通过 A、B 原 SSH 入口查看组网服务状态和 `easytier-cli peer`，按私网名从各设备发起探测，再通过 A 上的 Pi 查询获准节点，用请求 ID 核对 A 与目标设备的审计。变更认证模式时先在两端原管理入口设置独立回退定时器并确认生效，回退需一并恢复原有组网配置及依赖服务。完成上述对账后再取消定时器。[切换验收](../delivery/archive-original.md#日常-mac-接入与只读查询--通过)

## 独立执行服务

A 上的 `clusterpilot-executor.service` 使用独立系统账号 `cp-executor`。管理员维护 `/etc/clusterpilot/executor/settings.json`。服务启动命令为 `/opt/clusterpilot/bin/clusterpilot-executor executor /etc/clusterpilot/executor/settings.json`。以下为第一轮仅验证拒绝时的配置，已授权目标的配置见下一节。

```json
{
  "listen": "127.0.0.1:7415",
  "audit_file": "/var/lib/clusterpilot-executor/audit.jsonl",
  "agent": "management",
  "token_file": "/etc/clusterpilot/executor/management.token",
  "bootstrap_nodes": []
}
```

执行服务用令牌识别 management，单独从 `bootstrap_nodes` 读取引导授权。管理员为执行服务配置该身份令牌的专用副本，执行日志目录仅授予执行账号所需的写权限。Pi 在 `cp-agent` 身份下运行。执行服务的机器凭据和 SSH agent 套接字须限制在执行账号内。

复核时，以 Agent 身份携带自己的调用令牌，向 A 本机 `POST /v1/nodes/B/bootstrap` 发送空请求体。未认证返回 401，已认证且未获目标引导授权返回 403。管理员用响应中的请求 ID 在上述审计文件核对调用者、目标、动作和结果。目标有入网授权但缺少目标配置时返回 501。服务状态可用 `systemctl status clusterpilot-executor` 核对。[第一轮拒绝测试](../delivery/archive-original.md#a5-执行与凭据边界--通过)

### 让 Pi 接入一台获准的新服务器

用户指定目标和允许的安装范围。管理员准备目标专属的设备凭证、SSH 信任记录和固定安装包。Pi 只提交节点 ID，执行服务使用自己的系统账号完成安装、私网回验和登记。当前安装包适用运行 systemd、nftables 且具备 TUN 的 x86_64 Linux 服务器；打包工具当前使用 SSH 22，私网服务使用 7411。

1. 记录原 SSH 公钥、业务进程和容器实例，检查候选私网地址、端口和接口没有冲突。通过可信管理入口取得 ED25519 公钥。为设备单独签发不可并发复用的 EasyTier 凭证。B 配置为传输入口时，只增加该设备的公网来源。在 A 上确认目标私网名只解析到为该目标预留的私网地址。
2. 在 A 以管理员身份构建 Rust 工具并运行 [`clusterpilot-prepare`](../../node-rs/src/bin/clusterpilot-prepare.rs)。构建时包含 `clusterpilot-prepare` 和 `clusterpilot-bootstrap-install`，后者放在前者旁边；`--bin-dir` 提供管理员已核验的 `clusterpilot-node` 与 EasyTier 二进制。在标准输入经专用凭据通道交付设备密钥。`--directory` 指向新目录，如 `/etc/clusterpilot/executor/targets/C`，目录名就是节点 ID。参数可通过 `clusterpilot-prepare --help` 查看。将生成目录中的 `authorized_key` 整行追加到目标的专用授权入口。SSH forced command 只负责接收和摘要校验固定安装包，再启动 Rust 安装器。Rust 安装器检查包内 SHA256 清单、设备地址、现有安装状态和服务监听后写入完成标记。主机名采样的 TLS 证书有效期为一年，到期前更新设备证书及 A 信任的副本。旧 [`prepare_legacy.py`](../../deploy/bootstrap/prepare_legacy.py) 与 [`install_legacy.sh`](../../deploy/bootstrap/install_legacy.sh) 只供行为对照，不进入新包。

```sh
cargo build --locked --release --manifest-path node-rs/Cargo.toml \
  --bin clusterpilot-prepare --bin clusterpilot-bootstrap-install
sudo node-rs/target/release/clusterpilot-prepare \
  --directory /etc/clusterpilot/executor/targets/C \
  --bin-dir /opt/clusterpilot/approved-linux-binaries \
  --public-ip 203.0.113.20 --name c.internal \
  --private-ip 10.20.1.9/24 --controller-ip 10.20.1.1 \
  --controller-public-ip 198.51.100.10 --peer-ip 198.51.100.20 \
  --network pilot-example --ssh-host-key /secure/input/target_host_ed25519.pub
```

组网凭据从标准输入读取，请通过已批准的本机凭据通道交付。示例地址仅供文档使用，实际操作前必须替换成已核实的地址。
3. 将生成的 `target.json` 作为执行服务 `targets.C` 的值，按用户批准的范围把 C 加入 `bootstrap_nodes`。执行服务的网络放行范围包括 C 公网和私网两个单独地址。成员记录目录 `/var/lib/clusterpilot-members` 使用所有者 `cp-executor`、组 `cp-controller`、权限 2750，执行服务在其 systemd 配置中取得此目录写权限。A 的主服务将 C 配为候选节点，复制其专用 `tls.pem`、`node.token` 到主服务的凭据目录，把该节点的 `membership_file` 指向同一 `/var/lib/clusterpilot-members/C`。暂时保留原有查询授权。重启各自的服务载入配置。
4. 在 A 的 Pi 工具允许清单加入 `clusterpilot_bootstrap`。对 Pi 说“把 C 加入集群”。执行服务用同一把已核准的 SSH 主机公钥验证公网与私网连接，核对两次读取的系统主机名。私网回验成功才创建成员记录，并返回 `joined` 和请求 ID。重复调用返回 `already_joined`。安装后若私网回验失败，可按审计阶段修复路由、来源规则或节点名解析再试，目标按同一软件包摘要识别已执行的安装。
5. 先让 Pi 查询 C 并核对拒绝，再单独把 C 加入 A 主服务 `agents.management.nodes`，重启主服务。让 Pi 列出节点、查询 B 和 C，按请求 ID 和采样时间核对 A、B、C 审计。C 的查询审计在 `/var/lib/clusterpilot-member-node/audit.jsonl`，安装完成标记在 `/var/lib/clusterpilot-bootstrap/installed`。最后复查原业务实例与 SSH 入口；验收后可从目标撤下该条临时引导公钥。

日本 ExtraVM 的现状为 `cp-c.internal` / `10.247.63.3`。C 使用 B 签发的独立设备凭证 `cp-c-extravm-20261211`，有效期一年。B 的 11010 传输入口放行 C 的固定公网来源。C 侧的独立防火墙表允许 A 从私网访问 SSH 和 7411，另准 B 从 cp-et0 访问 C 私网 7411，并阻止通过新接口转发流量。管理账号只获准查询主机名。验收后已从 C 撤下临时引导公钥，并删除 A 上的引导私钥和安装包。重复添加会读取已有成员记录。若需重装，管理员须重新准备软件包和专用凭据。撤销查询权可在 A 移除 management 的 C 授权并重启主服务；设备退网则在 B 撤销上述设备凭证。[C 的实测结果](../delivery/archive-original.md#日本-extravm-正式接入与管理)

## 相关页面操作

在[用户展示与交互页](../frontend/current-page.md#现行页面)核对已发布功能。原回环入口和模型设置见[配置 Pi 模型](../frontend/current-page.md#在用户展示与交互页配置-pi-模型)，再按[核对设备关系](../frontend/current-page.md#在用户展示与交互页核对设备关系)和[给 Pi 派任务](../frontend/current-page.md#在用户展示与交互页给-pi-派任务)复查。

## 主备设置与节点回报

2026-12-13 17:46 首轮域名入口使用 `20261213-web5`。沿用 web4 已校验的静态资源、服务单元、所有者数据库和证书，回环页面未升级。后端新增[主备设置和退网预演](../network/contact-order.md)。转发层仍是[原有的四台设备和土耳其中继](#常驻中继和调用端恢复)。[正式回验](../delivery/results.md#正式主备设置和两端观察)记录修订及回报，不能把切换顺序写成强制改道。

**日常验证。** `check_links.py` 当前检查 web7 及以后的资源预演响应。复查 web5 或 web6 时用对应版本的检查工具，不要将新字段缺失误判为组网中断。管理 Mac 从根目录运行 `python3 -B deploy/web/check_links.py`。它用已有 SSH 引导临时所有者登录，仅核对脱敏状态和四台普通节点的预演，最后退出本次登录。`--wait 55` 要求四端都确认本版。仅当用户允许在健康网络短暂更改顺序时使用 `--round-trip`，会在 D/B 和 B/D 间切换一次并验证重复提交。失败时先读现行版本，不覆盖另一项新决定。

- 在 A 上按[现行站点](#真实项目认知网络发布)核对链接，在对应工具目录运行 `python3 -IB link_gateway.py verify`。服务器按 `/etc/clusterpilot/links-registry.json` 的四把设备回报公钥核对签名，策略记录位于 `/var/lib/clusterpilot-web/links-policy.json`。状态缺失、权限不对或格式异常时停用网络接口，登录和查询仍独立运行。
- A、B、C 上进入 `/opt/clusterpilot-links`，分别执行 `python3 -B link_release.py A verify`，替换为本机角色。核对 `systemctl is-active clusterpilot-links clusterpilot-link-local` 和 `systemctl is-enabled clusterpilot-links`。前者以动态用户向固定域名发送签名回报，后者只在本机回环访问 EasyTier。两个进程均未实现变更原网身份的操作。启动时从原 standby 读取已核对的地址清单副本。地址变化后只重启 `clusterpilot-links` 并重新核对回报。
- Mac 在 `~/Library/Application Support/ClusterPilotNode/links` 运行 `python3 -B link_mac.py verify`。用户登录时由 `org.clusterpilot.links` 运行，睡眠或登出会导致观察过期。原 `org.clusterpilot.standby` 继续工作。
- 三台 Linux 的 `/var/lib/clusterpilot-links` 和 Mac 上述私有目录均含 `report.seed` 与 `order.json`。任何设备退役时先在 A 移除回报公钥，重新加载网关后另查应用权限和网络资格。重装时单独生成新身份，不复制种子、原网设置或其他设备的签名材料。

**复建。** 仅用于上述 web4、原四端及本轮新增服务不存在的初始环境。管理 Mac 运行 `bash deploy/peer/build_links_legacy.sh /绝对路径/全新目录`。用原受信管理路径分别交付 linux、mac、web 三个子目录的内容。Linux 为 `/opt/clusterpilot-links`，属主 root、0755，Mac 为上述用户私有目录、0700，web 为 A 的 `/opt/clusterpilot-releases/20261213-links1`、属主 root。核实每个 SHA256SUMS 和原有 standby。以下是历史部署顺序。当前正式入口见[站点版本表](#真实项目认知网络发布)。分别执行[Linux 安装工具](../../deploy/peer/link_release.py) `角色 prepare` 和 [Mac 安装工具](../../deploy/peer/link_mac.py) `prepare`。在受信管理连接中使用 `public` 返回各自回报公钥，按稳定 ID 组织成四键 JSON 经标准输入交给 A 的[网关切换程序](../../deploy/peer/link_gateway.py) `prepare`。不打印设备现场设置。逐台执行 `activate` 并检查启动状态。A 最后切换 web5，执行 `activate` 后有 12 分钟本机回退保护。依次核对 `check_owner.py --handoff`、`check_links.py --wait 55`、两端观察和系统日志，再在网关运行 `confirm`。

**回退。** 网关运行 `rollback` 恢复原发布链接和对应进程，保留较新的本地策略、信任状态和已撤销记录。登录入口重启会结束临时会话和近期验证。每台回报程序的 `rollback` 只停该设备新增的观察和补连程序。原备用连接、原网进程、D 的转发和目标服务权限保持原状。不要用 `standby_peer.py rollback` 替代。已有安装更新时保留本机签名种子及最高修订，逐机验证并用新目录准备回退，不重复执行 `prepare`。

## 备用资格发布

2026-12-13 18:34 域名网关曾升级至 `20261213-web6`，使用 web5 原页面文件和服务配置。A 上的独立 E 使用 A 现有原网管理权限，新增专用的本地身份。B 不变更原签发库。D 无资格发布权。先核对[本轮记录](../delivery/results.md#a-备用资格发布和-web6)，再使用[主备和预演接口](../network/contact-order.md)查状态。

- A 和 B 在 `/opt/clusterpilot-admission` 执行 `sha256sum --strict -c SHA256SUMS`，再分别执行 `python3 -IB admission_release.py A verify` 和 `python3 -IB admission_release.py B verify`。A 另在[当前网页工具目录](#真实项目认知网络发布)运行 `python3 -IB link_gateway.py verify`。原四端回报继续核对。B 的外发服务有 `80-clusterpilot-observation.conf`，本机助手仍用原目录。
- [B 核对进程](../../deploy/peer/admission_source.py)每 15 秒核对原数据与运行中的受限成员元数据，仅向本机回报程序提供公开投影摘要。网页拿不到原始库。B 的 Ed25519 签名覆盖该摘要，A 的[本地监控](../../deploy/peer/admission_monitor.py)按固定公钥再验一次。只有完全匹配已批准集合且近期有签名回报时，距上次发布达到 24 小时才准续期，单次上限 7 天，截止由 B 的签名时间计算。原始成员期限更早时按更早时间。续期不得新增成员、换公钥或扩大权限。
- A 的 `clusterpilot-admission-monitor` 只用本地套接字和内核连接状态，维护私有签名与版本。`clusterpilot-admission-publisher` 以动态用户运行。E 只主动连已登记的 D，禁用 TUN 和传输监听，服务 cgroup 仅允许 D 的单地址，使用专用虚拟地址，具体值从 A 的受控本地清单核对。保留该地址，不能与成员、试验实例或新机共用。签名工具、原网管理凭据、业务服务凭据分开管理。
- [守护程序](../../deploy/peer/admission_guard.py)重复运行 [Rust 核验](../../node-rs/src/bin/clusterpilot-membership/renew.rs)，签名投影变化、到期或本机时钟回退会停止旧发布进程。出现新的不匹配证明时监控写入 `blocked` 并停用 E。只缺 B 证据则不续期，保留最后有效版本。未能签发新版本不会延长旧版。过期或阻止后不能简单删除保护文件。检查 B 的最新批准清单、A 的签名历史及执行端授权，变更必须重新批准。已送达的业务撤权优先核实，不能通过重启旧网替代。
- A 的 `/var/lib/clusterpilot-admission-monitor`、`/var/lib/clusterpilot-admission-publisher` 和 B 的原凭据库都不入包。`/run/clusterpilot-admission-monitor/status.json` 仅含状态和时间。监控中断时网关 40 秒后按未知处理。日志只检查服务生命周期与版本，勿导出配置和进程环境。

**首次复建。** 从上一节 web5 基线运行 `bash deploy/peer/build_admission_legacy.sh /绝对路径/新目录`，准备 Linux musl 交叉工具链。分别将 A 和 B 子目录交付到各自 `/opt/clusterpilot-admission`，`links/web` 交付到 A 的 `/opt/clusterpilot-releases/20261213-links2`，核实摘要与原站点版本。原连接程序更新时沿用原有本地状态、签名身份和服务定义。先用 `link_gateway.py prepare`、`activate` 升级 web6。B 按 `python3 -IB admission_release.py B prepare`、`activate` 接入核对服务。检查原登录、四端版本和 B 的新签名回报，再分别 `confirm`。A 首次准备时通过已认证管理连接把 B 的 `python3 -IB admission_source.py snapshot` 公开投影从标准输出直接交给 A 的 `python3 -IB admission_release.py A prepare` 的标准输入，不经终端显示，不复制原库。仅在原登记两台已核准、身份和期限均已复核后使用。A 再执行 `activate`、`verify`，核对 E 和原网后 `confirm`。每次激活有 12 分钟保护。上面各项初始操作不可直接在已安装的机器上重复。

**回退。** 先核对 B 仍能承担原资格确认，按 A 的 `admission_release.py A rollback`、B 的 `admission_release.py B rollback`、A 的 `link_gateway.py rollback` 顺序，仅撤销本轮新增服务或版本。A 原组网实例、D 转发、目标授权及已撤销记录保持不变。不要以重放旧签名清单恢复设备。

## 常开 Mac 和发布设备名册

用户想让另一台个人设备承担备用发布时，先确认设备和权限。当前只有常开 Mac 获批，MacBook 留待以后。开发 Agent 维护程序和验证，所有者在 A 登记与决定，持受信管理通道的运维人员核对设备并交付。管理 Pi、普通网页、D 与引导执行服务都不取得原网凭据。接口见[登记另一台发布设备](../network/contact-order.md#登记另一台发布设备)，实测见[双故障复验](../delivery/results.md#常开-mac-正式发布和双故障复验)。

### 当前复核

名册功能的历史基线为 `20261214-r11` 和 `20261214-web11`。先按[现行站点和工具目录](#真实项目认知网络发布)选取配套版本。在 A 依次执行 `sha256sum --strict -c SHA256SUMS`、`python3 -B link_gateway.py verify`、`python3 -IB current_receipts.py verify`。检查 `clusterpilot-publication.service` 和 `clusterpilot-read-status.service` 均已启用并运行。前者只读现有公开名单与单独传入的验证公钥，网络隔离，无法进入签名目录。仅将签名、字段和有效期合格的名单投影至 `/run/clusterpilot-publication/approved.signed`，网关组只读。网关无法配发原网管理凭据。以网关私有目录中的 `publishers.json` 核对修订、退役保留位和最近 64 次决定。损坏时保留原件，从已核实的最新记录恢复。禁止用空文件覆盖。重启后等待设备重新回报。

在这台 Mac 的项目目录依次执行以下只读检查。`--publisher` 除验证名册，还要求已部署的 Mac 当前确认运行。不要并发使用登录交接。

```sh
"$HOME/Library/Application Support/ClusterPilotNode/publisher/clusterpilot-publisher" verify
python3 -B deploy/web/check_links.py --delivery --publisher --review --wait 65
python3 -B deploy/web/check_owner.py --handoff --continuity
```

`org.clusterpilot.publisher` 是用户登录后的后台服务，机器睡眠、注销或钥匙串不可访问时不能依赖它。现有 Mac 通过 `org.clusterpilot.links` 的 D 专用本机转发连接，不改变默认路由、系统代理和普通成员身份。Rust 核验器检查发布者、版本、时间与文件，子进程受独立期限约束。A 不可达时仅使用本机已接受且未过期的签名名单。正常约每 10 秒报告，45 秒无新证据时网关停止计入。成员名单过期、明确阻止、已收到暂停或退役决定时停止发布。离线期间无法即时收到新决定。业务授权期限由目标另验。

### 配发新设备

1. 先核对已获准的物理设备、独立登录用户、EasyTier 与 macOS 版本、D 的允许来源及现有地址簿。当前实现为 Apple Silicon。名册第一个至第十六个位置依次占原网 /24 末段 224–239，含已退役位。配发工具拒绝当前已观察的冲突，离线静态地址仍需人工核对。独立 `personal` 设备须使用获准的出口直达 D。不要复用常开 Mac 的本机转发地址。
2. 从干净源码和核验过的 EasyTier 2.6.4 ARM64 发行目录构建。在 Mac 设置 `EASYTIER_BIN`、独立的 `CARGO_TARGET_DIR`，执行 `bash deploy/peer/build_mac_publisher.sh /绝对路径/新目录`。逐项验清单，将文件安装到该设备新建的 `~/Library/Application Support/ClusterPilotNode/publisher`，目录权限 0700，不能覆盖既有身份。由登录用户在安装目录执行 `./clusterpilot-publisher prepare`。只创建本机身份与启动文件，成功后用 `./clusterpilot-publisher public` 输出专用登记码供所有者核验。
3. 所有者在 A 按[名册接口](../network/contact-order.md#登记另一台发布设备)提交本机登记码，核对名称、设备 ID、物理归属，单独执行 `enable`。等待配发期间为 `pending`。检查 A 上 r10 的归属和清单。运维人员通过已认证的专用管理通道把设备本机 `public` 的输出传入 A 上 r10 的 `./clusterpilot-provision` 标准输入。仅将返回的密封包直接传回原设备 `./clusterpilot-publisher import` 的标准输入。发送方身份由这条受信通道保证，必须使用已核对的 A。密封包限 120 秒，不写文件、聊天、日志或命令参数。配发器核对启用状态、设备公钥和当前名单。接收端只接受自己的包，独立生成本机网络密钥。管理身份和报告密钥进入该用户的专用钥匙串项。
4. 执行 `./clusterpilot-publisher activate`，复查 `./clusterpilot-publisher verify` 和 A 的设备状态、最新名单、D 连接与退网预演。若已经安装，`prepare` 或 `import` 失败时先核对本机登记身份与签名，禁止直接清库或复制其他设备目录。更新已签名程序前先验证钥匙串的访问连续性和可回退包。当前程序为本地临时签名，未做发行公证。

### 停用与回退

- 正常暂停时先看替代发布者，在 A 上对指定 ID 执行 `pause`，等待设备返回 `stopped`。离线时标记为待确认。`enable` 可恢复该身份。`retire` 为终态，设备收到后停止服务并删除专用网络凭据，保留退役决定和报告身份。不要把停发当作网络密钥轮换。设备失窃时，先保护业务目标并确认撤权，另行安排轮换原网管理凭据、重新配发可信设备和验证旧会话失效。无法远程保证离线副本已删除。
- 需暂时卸载本机服务时执行 `./clusterpilot-publisher rollback`，仅卸载自己的后台进程并保留状态，重新加载使用 `./clusterpilot-publisher activate`。先核对 A 已收到所需的停发确认。不要修改 `org.clusterpilot.links` 和普通节点。
- 历史 r10 网关包由 `bash deploy/peer/build_publishers_legacy.sh /绝对路径/新目录` 复建。仅在还原 web9 基线、r10 与名册均不存在的历史环境时执行 `python3 -B link_gateway.py prepare`、`activate`。核对登录、原静态目录、原读取回执、投影与名册后在 12 分钟保护期内执行 `confirm`，再配发。回退前处理发布设备，使用 r10 的 `rollback` 恢复 web9 并卸载新增投影，名册和原读取摘要保留。旧网关不能给 F 发暂停决定，离线缓存仍可能有效。回退后历史导出须用原 r9 工具。

## 退网预演目录与签名报告

用户在用户展示与交互页选择一台机器预览退出影响时，A 的域名网关核验本地登记和可信通道交付的签名报告。仅所有者可读[接口](../network/contact-order.md#用户想带走一台设备)。没有给浏览器、管理 Pi、执行服务或 D 提供上传报告、直接排空或永久退网的权限。报告不得包含密码、地址、主机名原值或文件内容。

**web11 引入的退网预演。** 先按[当前复核](#当前复核)验证部署。双空间版本的回退见[认知网络发布](#真实项目认知网络发布)。`--review` 对 B、C、Mac、D 逐台拿到并立即复核同一份预演，要求原期限保持、无退网权限，并检查 Mac 的项目依赖。网关重启会清空观察，须等待四端重新确认。r9 保留读取摘要，r10 保留名单投影与配发器。r11 只切换网关和目录，不重新安装其他服务。

**历史切换。** 以下三项仅用于 web10 与原 web11 之间的切换。

- 仅在 web10 和原始第 1 版目录的等价环境重建历史包。用 `bash deploy/peer/build_review_legacy.sh /绝对路径/全新目录`，核对四个文件摘要，交付至 A 的历史目录 `/opt/clusterpilot-releases/20261214-r11`。核实同机 r9、r10 的投影、名册和上一版静态目录。若已有新目录、资源报告或目录变化，先核对现状，禁止覆盖。
- 在该目录执行 `python3 -B link_gateway.py prepare`、`activate`。按上节检查四份复核、所有者与正式读取，执行 `python3 -IB current_receipts.py verify`，在 12 分钟内执行 `python3 -B link_gateway.py confirm`。确认 `clusterpilot-protect-web11.timer` 已停止。
- 需回退时由运维人员在 r11 执行 `python3 -B link_gateway.py rollback`，仅适用于未再变更的第 2 版目录。核对恢复的 web10、原第 1 版目录和两个投影，改用 r10 回执工具。旧网关缺少项目阻塞与复核接口，禁止把它解释为项目已经有备份。业务、名册和现有授权保持原状，详见[本轮证据](../delivery/results.md#web11-正式复核和只读回归)。

**历史发布。** 2026-12-13 18:54 `20261213-links3` 将 web6 升至 web7。19:09 `20261213-links4` 将 web7 升至 `20261213-web8`，合并共同出口和登记故障域。两次沿用前版静态文件和服务定义。A 在 `/opt/clusterpilot-releases/20261213-links4` 执行 `sha256sum --strict -c SHA256SUMS` 和 `python3 -B link_gateway.py verify`。核对 `/opt/clusterpilot-web` 的实际指向，并在管理 Mac **依次**运行 `python3 -B deploy/web/check_owner.py --handoff`、`python3 -B deploy/web/check_links.py --wait 55`，避免两次一次性登录票据相互替代。另核对 [E 的状态](#备用资格发布)。检查工具不替代正式故障演练。

- A 的 `/etc/clusterpilot/exit/catalog.json` 由管理员安装，父目录及文件由 root 持有，分别 0755 和 0644。现行第 2 版包括[六项指名读取和 Mac 上的 ClusterPilot 登记位置](../../deploy/peer/exit-catalog.json)。变更时递增 `generation`，逐项核对资源归属、核准替代者和故障域，按[数据结构](../../deploy/web/mesh/exit.go)使用紧凑 JSON，限制 8192 字节。不得为解决告警虚构清单。
- 用 `bash deploy/peer/build_links.sh /绝对路径/新目录` 从源码复建。Linux 和 Mac 包中的 `clusterpilot-links` 可单独存入仅管理员可执行的私有目录，不替换运行中的回报进程。Linux 的独立目录是 `/opt/clusterpilot-releases/20261213-evidence1`，Mac 为 `~/Library/Application Support/ClusterPilotNode/evidence1`。先在各自目录用 `sha256sum -c SHA256SUMS` 或 Mac 的 `shasum -a 256 -c SHA256SUMS` 校验。`./clusterpilot-links catalog < 已批准的目录文件` 返回规范编码的摘要，不含行尾换行，不直接使用原始文件校验值。
- **报告输入。** 从执行器核对已受理、结果待定的任务，确认当前排空状态和可用名额。逐份在持有方核验数据及版本后才能填 `verified`。下例是结构示意，时间、摘要和内容均须实测。签名不替代内容核验。任务或报告来源未接入时不生成该机报告。

```json
{"node":"C","catalog":"目录规范摘要","observedAtMs":0,"draining":false,"freeSlots":1,"accepted":["job1"],"unsettled":[],"verified":{"asset":"副本的完整摘要"}}
```

在来源机的本地状态目录使用 `CREDENTIALS_DIRECTORY=预置地址目录 /独立目录/clusterpilot-links witness < 本次真实报告`。Linux 状态目录为 `/var/lib/clusterpilot-links`，地址目录为 `/opt/clusterpilot-standby`。Mac 为 `ClusterPilotNode` 下的 `links` 和 `standby`。本地校验角色并使用已有回报身份，私钥留在来源机。输入字段按示例顺序，映射按键排序，摘要为 64 位小写十六进制，时间为实测 UTC Unix 毫秒。用受信管理连接向 A 交付签名结果，先核对来源、目录摘要和上次时间，再原子替换 `/etc/clusterpilot/exit/节点ID.json`。由 root 持有，网关只读。缺项、签名不符、未来时间、采样达到 75 秒或节点未应用当前策略时，该机报告不参与计算。重读旧记录不能更新时间。没有部署自动上报任务或预约容量。

**故障与回退。** 复建升级前检查当前链接正好指向上版、目标目录尚未创建，再将 web 子目录放入对应的全新发行目录，按 `prepare`、`activate`、复核、`confirm` 顺序使用该版本的 `link_gateway.py`。激活有 12 分钟保护。历史 links4 的 `rollback` 仅恢复 web7，恢复后不能把新观察到的共同出口当作独立替代者。回退不覆盖策略、设备身份、撤权记载或用户文件。若只需停止使用离线工具，停用其入口即可，无需重启组网或回退业务服务。

四机 `standby_peer.py` 的观察修订只统计唯一的 D 直接邻居。同名间接广告不计入，多个直连仍不通过。现场 `backup-report-v1` 只备份此次更新前的程序和校验清单。确需退回检查逻辑时核对两份文件并成对恢复，重新校验和 `verify`，不要执行 `rollback` 移除原有连接。

### 只读授权送达摘要

**web9 引入的送达投影继续运行。** 当前网关见[站点和工具目录](#真实项目认知网络发布)。r9 的采集器读取 r7 控制器的实际回执。所有者从[网络状态或退网预演](../network/contact-order.md#读取权限是否已经送达)取得结果。检查静态资源、所有者入口和新请求时，按顺序执行，避免并发消费同一个临时登录交接。

```sh
python3 -Bu deploy/web/check_links.py --delivery --wait 65
python3 -Bu deploy/web/check_owner.py --handoff --continuity
```

- 仅复查 web9 历史部署时在 A 的 `/opt/clusterpilot-releases/20261213-r9` 执行 `sha256sum --strict -c SHA256SUMS` 和 `python3 -B link_gateway.py verify`。该工具校验 web9、web8 静态目录逐文件相同、原服务文件相同、进程版本和摘要时效。所有者接口另查两端签名回执。执行 `systemctl is-active clusterpilot-read-status.service` 和 `systemctl is-enabled clusterpilot-read-status.service` 核对采集器。
- [采集器](../../deploy/peer/device_status.py)以 cp-controller 身份运行，独立网络空间，不装入凭据。每 10 秒只读公开名单、设置和审计末尾最多 2 MiB，在 `/run/clusterpilot-read-status/status.json` 原子替换无地址、无请求 ID、无凭据和采样的摘要。缺任一证据时先查 A 当前设置、最近投递结果及两端版本。不要通过改时钟或复制旧摘要消除告警。
- **仅重建历史 r9 包。** 用新目录执行 `bash deploy/peer/build_status_legacy.sh /绝对路径/全新目录` 并验摘要。A 已有 r7 和 web8，待重建的 r9、web9 和采集器都应不存在。以下 `link_gateway.py` 步骤只对应当时的旧包，不用于新候选。重建不同版本的 Rust 产物要分开设置空的 `CARGO_TARGET_DIR`，逐文件比较发行清单。
- 需要回退时在 r9 运行 `python3 -B link_gateway.py rollback` 恢复 web8 并移除本版采集服务。r7 设备策略、r8 监听程序、登录状态与台账不变。回退期间同步先用 `--ledger-only`，随后从原 r7 目录发布 web8 所需的历史，勿混用 r9 发布器。

### 核对并发布两端回执

用户要查 B 的 observer 是否实际读过 C 时，先用[逐端导入](../network/peer-trial.md#离线核对两端已发生的调用)将两端脱敏回执交给 A 的受限台账。即便只导入一端，也保留另一端缺失的记录。不要通过重发业务补历史。

运维端备有三台机器的受信 SSH 别名时，可以从仓库执行 `python3 -B scripts/sync_peer_receipts.py --manager "$A_ALIAS" --source "$B_ALIAS" --target "$C_ALIAS"`。默认同步两边并在 A 发布所有者摘要，`--ledger-only` 只合并，`--side B` 或 `--side C` 只导入一边。它使用[脱敏同步工具](../../scripts/sync_peer_receipts.py)核对导出程序、角色及主体。任一侧暂时不可达时另一侧仍可同步，返回 2 并列出未送达的设备。恢复后重复执行不会重派原请求。

**适用组合。** A 沿用 r7 控制器和 r4 所有者历史导出程序。按[现行发布](#真实项目认知网络发布)选择与站点匹配的工具目录，本次为 web19 和 r19。进入该目录，使用[现行核验工具](../../deploy/peer/current_receipts.py)。r9 内旧工具仅配 web9，r7 内旧工具仅配 web8。

```sh
sha256sum --strict -c SHA256SUMS
python3 -IB current_receipts.py verify
python3 -IB current_receipts.py publish
```

`verify` 检查当前组合和已发布记录。`publish` 用同样的版本、文件权限及服务检查，调用原 r4 导出程序，随后核对所有者接口显示的记录条数及匹配数。只更新受限摘要，不改登录状态、端点、授权、台账或任务。未重启任何服务。导出失败时保留原台账，查证当前发布、现场权限和摘要，不应回退网关或恢复旧成员。r4 的 `continuity.py A verify` 和 `A publish` 固定检查 web4，不能用于本组合。迁移到其他版本时需在验证新组合后同步更新检查程序。
