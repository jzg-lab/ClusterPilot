# 用 ClusterPilot 自身核对线上与本机版本

开发 Agent 从这里复查第一份真实项目接入记录。所有者指定 ClusterPilot 本身。开发 Agent 核对已有站点和本机仓库，经独立 MCP 身份整理关系、用另一身份读回，再从用户展示与交互页独立发起一次本机读取。Git 由本机目标子进程读取。首轮没有在 A 安装新程序，后续上线见[线上批次](#线上批次)。没有调用管理 Pi、治理 Pi、外部模型或引导执行服务。

[直接看项目图](first/graph.jpg) · [本机版本与请求](first/board.jpg) · [后台复核](first/review.jpg) · [重新打开项目](../../delivery/cognition-handoff.md#查看真实工作树)

## 四台服务器的限期自检

**2026 年 12 月 23 日，北京时间。** 所有者要求在用户展示与交互页看到四台真实服务器有哪些程序，并为 A、B、C 开通七天手动与每日自检。D 只保留第一次清单。开发 Agent 从管理 Mac 经受信通道交付 web21 和三个独立采集程序。采集程序只读获准的服务摘要。正式网调用链见[权限说明](../../architecture/access.md#原网限期采集)，手工复核和撤销见[运行说明](../../operations/runbook.md#原网限期服务自检)。

**交付证据。** 源码 `b9ee882e`，包含服务接入 `51e930a0`。两份包的 SHA256SUMS 在管理 Mac 和目标逐项通过。仅记录构建输入和程序的摘要，不归档真实业务清单、机器身份、私有校验资料、登录会话或生产截图。

| 文件 | 项数 | SHA-256 |
| --- | ---: | --- |
| [A 的网关及网页](discovery/SHA256SUMS.web21) | 16 | `706135aa35e2c960806afd046841064af456949bf678162f74b39028e0bd526e` |
| [A、B、C 的采集程序](discovery/SHA256SUMS.inventory21) | 7 | `3c18c151d5b3cf34090c7a3fb4cc104809bdf3f53c43699f076faa0a37f83898` |

**复核数据。** [脱敏逐次记录](discovery/web21.tsv)按实际读取记一行。`request` 是这次回执，`anchor` 是清单内容上次变化的回执。`current` 只数当次来源列出的服务，`history` 保留过往实例。`accepted` 是当时主采集 socket 累计接受的连接数。来源列的短横表示未覆盖，0 表示已读且无匹配项。D 只出现一次。原网页权限、保护回退、遇到的断线和线上实测转[验收结果](../../delivery/results.md#四台服务器的服务清单)。

| 阶段 | 核对到的结果 |
| --- | --- |
| 19:39:40–46 独立读取 | A 90 项、B 104 项、C 104 项、D 97 项。首次导入 395 项，复用 5 个已登记对象。原快照有 17 个对象，共 407 个对象、7 层 |
| 20:30:01–20:31:11 手动自检 | 共享工作区里三台设备的任务编号与各机送达日志逐一相同。每台主采集计数从 0 到 1，B、C 各一次容器助手调用。含 D 原清单合计 400 项、92 项运行、4 项失败。16 项容器服务中 15 项运行。另有 3 个历史实例，完整图 415 个对象、422 条连接。局部复核分别独立核实 14/18、8/10、8/10 条，未把全部派生变化视为已证实 |

**隔离复验。** 一次性 x86_64 Linux 使用本机 HTTPS 试验站与临时身份。空闲无采集，按请求返回 102 项 systemd、1 组 Compose 服务和 1 个独立容器。另以降权进程在同盘临时目录建库，导入 397 项模拟记录，检查数据库 0600，再移到受保护父目录下。撤回后服务和两个套接字均停用，临时专用用户和组已移除，虚拟机已销毁。该试验未使用实际业务清单。

**三台同时到点。** 用[隔离回归](../../../deploy/web/service_fleet_test.go)中的 `TestFleetDailyChecks` 让三台计划同时到期，等三张任务单全部发出，再按 C、B、A 的顺序送回合成摘要。C 缺少独立容器来源，结果为部分可用。B 一个单元停止，清单变更。A 内容相同，保留原清单编号并新增核对回执。三台下一次均推进一天，D 的请求和时间不变。在竞态检查下连续三次通过。另用 `TestFleetAfterExpiry` 以三台授权均已到期的配置重开工作区，四份清单仍可读，不再出现自检计划或待确认提醒。Rust 拒绝四台的新采集。全程使用独立临时库，未改变真机时间或计划。

从源码根目录运行下列命令。[隔离浏览器及并发、到期回归](discovery/fleet-web.log)核对四台设备切换、容器和失败筛选、跨机项目、单独改为仅手动以及 D 无新读。截图[容器分组](discovery/inventory-b.png)和[单次观察](discovery/inventory-d-phone.png)来自合成回执。生产页面验收没有变更用户项目或计划。离线脚本只核对归档一致性，不能判断当前线上状态。

```sh
python3 -B docs/experiments/self-project/audit.py
cargo test --locked --manifest-path node-rs/Cargo.toml --lib --bins
cargo build --locked --manifest-path node-rs/Cargo.toml --bin clusterpilot-cognition --bin clusterpilot-services
npm run build:web --prefix ui -- --cognition
node --test tests/check_world.mjs
python3 -B -m unittest discover -s scripts -p 'test_*release*.py'
(cd deploy/web && go vet ./... && CP_FLEET_BROWSER=1 go test -race ./...)
(cd deploy/web && CP_WEB_BROWSER=1 CP_COGNITION_BROWSER=1 CP_FLEET_BROWSER=1 go test -count=1 -run '^(TestBrowserLogin|TestFleet.*)$' -v .)
```

## 单设备定时发现

### 每日自检和变更后核对

**2026 年 12 月 23 日，北京时间 18:54–19:05。** 所有者希望个人设备一天只查一次，必要时立即发现变化。开发 Agent 在全新 x86_64 Linux 中运行 [18 项试验包](discovery/SHA256SUMS.schedule)，只读取该虚拟机的 systemd。管理机、UI 服务和目标进程都使用回环地址与临时身份。另在开发 Mac 用真实 Rust 工作区和模拟回执测试用户展示与交互页。没有访问生产、部署到正式站或调用模型。试验结束已销毁虚拟机。下表数字来自[脱敏采集记录](discovery/schedule-linux.json)，采集次数是该 socket 的累计 NAccepted，工作区从只读备份核对。两者按顺序取样。

| 试验 | 采集次数 | 结果 |
| --- | --- | --- |
| 目标按需激活 | 0 → 1 | 直接从本机 UI 经 A、HTTPS 目标读回 99 项，编号前缀 `5f6755b2`。逐端撤权均返回 403，没有触发额外采集。重新启动隔离身份供网关联调 |
| 每日计划空闲 | 1 → 1 | 18:57:48 启动网关，18:58:59 仍然 1 次。下一时点为次日 04:00，晚于本次临时授权。错设备和错代号通知均无效 |
| 变更通知合并 | 1 → 2 | 两次相同 installed 和另一次 deployed 合为一次。19:00 前首次入库 100 项，增加的是本机试验网关。回执 `3f87a645`，图版本 2 |
| 复查相同内容 | 2 → 3 | 旧编号和新编号一起发送，`f57c3e2f` 确认相同 100 项。版本仍为 2，新增 0，原清单锚点不变 |
| 安装与停止 | 3 → 4 → 5 | 启动空载的 cp-picture-worker.service，两次相同安装通知后 `cd400039` 新增 1 项，图版本 3。停止后通知 removed，`6fb02888` 回到 100 项，历史 1，图版本 4 |
| 实际定时 | 5 → 6 → 7 | 没有浏览器会话。停网关后在隔离状态文件设 1 分钟间隔并重启。19:02:00 与 19:03:00 各采集一次，两个时刻相差 60 秒。因本机网关也在采集范围，重启改变未登记的调用标识，`c9d45b90` 新增该实例，旧实例入历史。`97495f14` 内容不变，图版本保持 5 |
| 仅手动 | 7 → 7 | 19:03:20 切到仅手动并重启，在收到另一个成功通知后跨过原定 19:04:00，到 19:04:39 仍为 7 次。6 次后台请求在双方审计顺序和编号一致，日志未存清单。配置文件 0600，通知用户不可进入登录管理目录 |

**边界与复验。** 这批包验证了实际 Linux 通道。此后收紧了重合时点合并、异常配置回退与小屏显示，分别由 [Go 测试](../../../deploy/web/service_schedule_test.go)和[浏览器回归](discovery/schedule-web.log)复验。Mac 上的模拟时钟检查每种整分钟间隔、每周、12 小时、跨日、补一次、并发占用及停用。Rust 用一天前的库内记录核对归属和读回，另拒绝迟到一天的回执。没有实际等满 24 小时。按周期推算，若没有人工及变更触发，原试验的 30 秒采集每天约 2880 次，当前默认每天 1 次。没有测量整天的 CPU、流量或内存节省。

- 按[单设备试用](../../operations/runbook.md#单设备服务清单试用)和下方命令准备。先运行 [transport.py](discovery/transport.py) 复验传输，再以独立测试用户执行 `python3 -B transport.py --serve`。只在一次性虚拟机里操作。将它创建的 ui.token 通过本机凭据入口提供给网关，截止时间使用它打印的 Unix 秒。网关绑定 `127.0.0.2`，隔离单元限制仅回环 IP，启动前将 project.json 放入网关私有的快照目录。按运行说明启用独立通知组，从该组发送成功通知。核对两端日志、计划文件、采集次数和独立 SQLite 备份。停止网关并向测试脚本发空行清理。未执行真实引导安装，入网通知仅覆盖发送函数测试。跨机和外部工具集成仍待授权。
- 网页从「设备管理」打开同一窗口，分别在[桌面](discovery/plan-desktop.png)与[320 像素宽手机](discovery/plan-small.png)改 12 小时、每周、37 分钟、仅手动、提醒及恢复默认。故意用旧版保存返回冲突。全过程共三次主动读取，第一次关联项目，第二次模拟失败并保留旧清单，第三次回执更新且归属未丢。一次重跑在原有香港设备跳转超时，释放虚拟机资源后按原超时标准整套通过。
- 最后一轮 node-rs 库及二进制、web-rs 库合计 200 项通过，默认忽略 3 项。另单跑 web-rs 的 browser_login 通过，剩余两项要求专用网络环境。Go 全包带竞态检查及 go vet 通过。目录与双空间 9 项和合成服务回归通过。
- 交付前继续确认生产目标可以授予哪些来源、何种进程有受限读取权限。当前每次只启用一台设备，其他设备仍需逐台核对。

### 早期定时器试验

2026 年 12 月 23 日，北京时间。开发 Agent 按所有者要求验证「新开一个程序后，页面能否告诉我并记住用途」。使用两个一次性 Linux 虚拟机和管理 Mac 的隔离 HTTPS 网关。未读取生产服务、启用管理 Pi 或调用模型。C 是测试编号。以下各项分开运行，未在正式站发布。

| 实验 | 观察与限制 |
| --- | --- |
| aarch64 实采 | 用[设备发布者](../../../scripts/service_summary.py)和旧版 `clusterpilot-services.timer`读取 99 个系统单元、2 个带 Compose 标签的容器服务和 1 个独立容器。运行中的 13 个系统单元取得本次调用标识。三个容器均在虚拟机内运行休眠程序，没有业务数据。此环境为发布者提供了 Docker 组权限，不可照搬到生产 |
| 定时新增 | 在独立工作区确认一项服务属于合成的「相册」项目，操作编号前缀 `a85c1542`，复核 5/5。启动一个新的独立容器。前后两次设备摘要相隔 32 秒，102 → 103 项。测试脚本取回摘要经私有输入导入，第二次新增 1 项，原确认仍为 1 项。增量复核 5/6，未为其余对象重复写入摘要。32 秒是设备采样间隔，网页的自动读取周期为五分钟 |
| x86_64 传输 | 用[17 项清单](discovery/SHA256SUMS.trial)的 Linux 程序和[复验脚本](discovery/transport.py)，本机 UI → A 控制器 → HTTPS 目标进程 → 私有回执 → SQLite。独立进程同处一台虚拟机。系统服务 99 项全部读回，双方审计请求前缀 `808f3d32`，日志没有存清单正文。初次复核 299/400，计数与每项三条直接事实及两条清单记录相符，图层等其余条目未独立核实。先撤目标授权返回 403，再撤 A 授权返回 403 且目标日志不再增长。未验证跨物理机、故障回退或生产变更 |
| 网页与续用 | [自动回归](discovery/enrolled-web.log)使用临时网关、真实工作区和模拟的 UI 服务回执。桌面立即自检，未知 worker 显示两个实例，新建「相册项目」，刷新和第二个手机浏览器读回。另测无浏览器会话的后台读取、无效会话及过期拒绝。未实际等满五分钟。Rust 测试覆盖进程重开、同名替换、重复批次、过期、拒绝外部报告及匹配已有单元 |
| 修正 | 同秒连续入库，曾因采集时间早于图写入、来源随请求变化，出现复核 0/2。登记时记录收件时间，设备采集时间用于来源序号、时效和清单。相同采集时刻不同内容被拒绝。未变化的服务只更新清单，回归断言通过。节点 Rust 测试通过 150 项、忽略 2 项，网页 Rust 库通过 47 项、忽略 1 项，Go 全包和目录 9 项通过 |

**复验入口。** 先按[单设备试用](../../operations/runbook.md#单设备服务清单试用)准备一次性 x86_64 Linux，配置 profile 为 trialC，sources 仅 systemd。使用全新目录，将 [local_tls.py](../../../tests/local_tls.py) 和 [transport.py](discovery/transport.py) 放在试用包根目录，确认采集 socket 处于监听状态后执行 `python3 -B transport.py`。脚本使用临时身份和回环地址 17409、17410、17412，不使用生产配置。浏览器回归从源码根目录执行下列命令，沿用仓库既有依赖。

```sh
cargo build --locked --manifest-path node-rs/Cargo.toml --bin clusterpilot-cognition --bin clusterpilot-services --example service_spaces
npm run build:web --prefix ui -- --cognition
node ui/cognition/build.mjs --service-lab
node --test tests/check_world.mjs
(cd deploy/web && CP_WEB_BROWSER=1 CP_COGNITION_BROWSER=1 CP_INVENTORY_BROWSER=1 CP_SERVICE_LAB_BROWSER=1 go test -count=1 -run '^(TestBrowserLogin|TestBackgroundInventory)$' -v .)
```

## 从设备发现服务

**2026 年 12 月 23 日，开发 Mac，源码 `072ea295`。** 用户看到东京 C 只有一个程序，想让设备自检，遇到不清楚的用途再问人。开发 Agent 先对照 [web19 的快照](spaces/project.json)，再用合成服务和独立临时工作区分别检查显示、登记和换助手。下列新增名称、服务和回答都来自样本，没有联系任何目标机、调用模型或改动正式站。接入建议见[调用与授权](../../architecture/access.md#设备自检与服务归属)。

| 核对内容 | [三次一致的结果](discovery/observed.json)与边界 |
| --- | --- |
| 现在为何只显示一个 | [网页读取程序](../../../node-rs/src/bin/clusterpilot-cognition.rs)和[目录逻辑](../../../ui/cognition/world/catalog.js)按直接部署和层级展示。A、B、C、D、Mac 分别为 2、2、1、1、2 个已登记程序。C 只有东京节点服务。此数不含其他未登记的业务 |
| 只问一次能否记住 | [合成回放](discovery/replay.mjs)中，5 个实例对应 4 个服务。web 的两个实例只算一个服务。脚本把同一部署的 web 和 worker 放在一个问题里，模拟回答「客户相册」。重排并更换实例编号后复用原回答。同机另一套部署的新 web、其他机器、后加角色及独立 Redis 没有自动归入。这里只试了一种提问策略，测试已给定稳定部署身份，未测模型推断 |
| 登记和业务解释能否分开 | [本机试点](discovery/check.py)用 `cognition_world ingest` 导入合成服务与 `hosted_on`。重复、只含部分对象的增量均为零修改。相同序号不同内容、跨来源撞号、过期、迟报和由设备直接写业务关系均被拒绝。增量漏报后仍可查旧登记，不证明服务仍在运行 |
| 换助手能否找到归属 | 独立 `learn` 会话写入一个新项目和两条「使用」关系。再次登记并加入同机同名 web 后，新的 `recall` 会话从设备反查服务，再反查项目。只有原 web 和 worker 连到客户相册。后任零写入，两个会话都没有调用真实资源。三项改动两份日志配对成功，独立复核均为 `missing_evidence`。模拟回答由脚本转述，尚无独立的用户确认记录 |
| 设备多了会不会漏 | [查询对照](discovery/reader.mjs)在快照副本中分别给 C 增加 0、30、200、300、1,000 个服务。后两组首页从首个项目查四跳，输出预算 256，均提示截断，只见 233 个。改从该设备沿 `hosted_on` 反查，使用 `resume` 续查，分别用 3 页和 8 页取齐 301、1,001 个。233 取决于本图的其他关系。另加一个完全独立的项目与主机，首页未截断也看不到，两者可分别从项目层和设备层找到。默认首页投影不适合当作全量目录 |

**复验。** 先核对 `node`、`python3`、Git 和 Rust 可用。使用仓库默认构建目录，执行下列命令。脚本复用[隔离测试客户端](../pilot/fixtures.py)，每次新建临时副本、本机授权和 SQLite 工作区，结束后清理。对照结果不覆盖存档。前半段使用网页只读内核与快照副本，后半段在独立工作区通过真实 MCP 工具写入与读回。两部分没有共享数据库，线上仍未接通。

```sh
cargo build --locked --manifest-path node-rs/Cargo.toml --bin clusterpilot-cognition --example cognition_world
python3 -B docs/experiments/self-project/discovery/check.py | diff -u docs/experiments/self-project/discovery/observed.json -
```

## 双空间与服务发现隔离实测

**2026 年 12 月 23 日，基于 `5f07726e`，开发 Mac。** 用户想从地球选中一台机器，看到上面的服务，在数字空间核对项目归属。开发 Agent 用同一套界面分别验证正式快照的本机副本、合成服务、临时 Linux 三条路径。下列实验与线上 web19 分开，未访问真实服务器、A 的管理 Pi 或生产凭据。先看[用户展示与交互页的操作](../../frontend/current-page.md#本地新版与线上版本的区别)与[自检权限](../../architecture/access.md#设备自检与服务归属)。

[13 秒实录](discovery/sample-transition.mp4) · [地球与清单](discovery/sample-earth.png) · [本机关系图](discovery/sample-graph.png) · [确认两项用途后](discovery/sample-bound.png) · [窄屏](discovery/sample-mobile.png) · [浏览器回归](discovery/final-web.log)

| 验收路径 | 实测结果和范围 |
| --- | --- |
| 同一设备跨空间 | [网页回归](../../../tests/check_web.cjs)使用临时 HTTPS 网关和只读内核，检查香港 B 和东京 C、断线恢复、浏览器前进后退、快速反转、相机放大、草稿、容量撤权、巡查及原有全景和查询视图。独立工作区另测 320、390、768、1024、1440 像素宽度，确认服务、刷新并重新自检。390 像素下从第二页选中第一页的项目，又把一个服务关联到三个项目，从折叠列表选择项目后核对图上的高亮。ego lite 实际点过分开选、两个项目共用、取消其中一个、跳过和再自检 |
| 目录 | [目录测试](../../../tests/check_world.mjs)把新增的 1,000 项服务和一台独立主机放进同一份临时快照。从东京 C 查到 1,001 项，独立主机的服务和项目也能读到。此处验证目录读取，未用 1,001 个运行容器压测采集 |
| 合成工作区 | [复验脚本](discovery/service_check.py)把东京 C 的 web 两个实例、worker、Redis 和原东京节点服务归为 4 项。一次选择只给 web 和 worker 写入客户相册。变换顺序、扩容、独立同名服务、暂停来源、过期请求、混入未选对象、拒绝越权确认、独立进程重开和两份日志均有断言。选择由脚本模拟。浏览器测试另行真实点击 |
| Linux 实采 | 仅新建一台无宿主挂载、无端口转发的 Colima aarch64 虚拟机。三个测试容器运行等待程序，标记为一套 Compose 的 web × 2 和 worker。首次采得 98 个已加载的系统服务，其中 13 个运行、22 个已退出、62 个未运行、1 个失败。另有 2 个 Compose 服务，合计 100 项、101 实例。初版拒绝含合法 `\xNN` 转义的单元名导致系统来源整组不可用，修复后复测通过 |
| 归属与更换实例 | 在浏览器将该虚拟机两个服务一起关联到合成项目「客户相册」，重建 web，另加第二套同名 web。没有新登记时，旧记录保留，新实例归属未知。由开发 Agent 依据本次实验部署清单补齐容器映射后，原部署的 web、worker 都恢复原项目，第二套 web 仍待确认。筛选显示 16 项运行、85 项未运行，另有 2 项历史记录。虚拟机、容器和数据盘已删除。后续收紧了系统服务的持久关联，缺少独立单元登记时只展示观察，已用离线样本复测 |
| 复核 | [脱敏请求和复核摘要](discovery/isolated.json)的 `f78389f7…` 对应页面选择。两项关系和两项选择记录共 4 项均与受信页面输入一致，附 2 条轨迹。首次入库的 403 项中 301 项有设备摘要依据，102 项图层和放置缺独立证据，仍为 `missing_evidence`。核对由程序执行，未调用后台治理模型。新的只读身份在库副本上沿图查回 2 个有效用途，不把历史记录视作在线 |

**换助手对照。** [脚本](discovery/successor.py)从重开工作区的只读工具拿卡片，用与[资源试点](../pilot/README.md)相同的本机 Qwen2.5 1.5B、温度 0。4 个中文问题分别问已登记的 web、项目未知的同名 web、worker 和未登记的部署。每题正反两次选项顺序。评分在模型输出后进行。只测模型从真实返回的记录中选择一张交付，未测自由工具规划或跨主机执行。精确筛选使用问题中已经给出的部署和角色。无匹配题筛选后只有一个选项。各轮保留在[结果文件](discovery/choices.json)，下表为末轮。

| 模型可见条件 | 选对 | 合计 Token | 合计请求耗时 |
| --- | ---: | ---: | ---: |
| 三条 Compose 记录和「无对应登记」 | 6 / 8 | 1,915 | 4,287 ms |
| 只保留相符记录和「无对应登记」 | 2 / 8 | 1,524 | 2,552 ms |
| 再给是否命中和「服务存在和项目已确认是两个独立事实」 | 6 / 8 | 1,743 | 3,022 ms |

同一题改变排列会改变选择。第二组的三项已存在服务均被错选为无登记。第三组仍有两次误报无登记。本版直接显示内核返回的对象、状态和依据，保留未知，模型不参与决定服务是否存在或替用户确认。下一轮可增加未覆盖来源和同名部署的独立任务，用更强模型对照。该小样本无法确定通用排序和最优上下文长度。

**复验。** 在仓库根执行。下列脚本不读取生产环境。最后一项需要已安装的本机模型。库测试、浏览器回归和样本都各自建临时目录。浏览器脚本使用项目原有 Chrome 和 Playwright。

```sh
cargo build --locked --manifest-path node-rs/Cargo.toml --bin clusterpilot-cognition --example service_spaces
node ui/build.mjs --web --cognition
node ui/cognition/build.mjs --service-lab
node --test tests/check_world.mjs
python3 -B docs/experiments/self-project/discovery/service_check.py
(cd deploy/web && CP_WEB_BROWSER=1 CP_COGNITION_BROWSER=1 CP_SERVICE_LAB_BROWSER=1 go test -count=1 -run '^TestBrowserLogin$' .)
python3 -B docs/experiments/self-project/discovery/successor.py
```

**录制交互。** 需要保留录像时，给上述浏览器回归命令另加环境变量 `CP_SERVICE_LAB_FRAMES`，指定一个尚不存在的仓库外目录绝对路径。回归会在该目录保存合成样本的 JPEG 帧和以毫秒计的 `timing.json`，可据相邻时间差合成视频。范围限地球、服务联动、确认和返回，不含登录或真实会话。

**复用同一工作区。** 终端指定独立空目录。下面的 Agent 入口只接收逐行 JSON，只有首个进程有一次自检授权。所有者在第二步输出的本机地址确认，关掉页面服务后再执行最后一行。也可在页面开着时另起一次获准读取，然后点「同步内核」，旧版确认不能跨版本提交。API 不向工具公开审计、用户写入、任意目标、任意命令或凭据。手动保留的临时目录由操作者管理。

```sh
sample_dir="$(mktemp -d)"
printf '%s\n' '{"op":"inspect"}' '{"op":"list","source":"compose"}' | python3 -B scripts/service_spaces.py --agent --allow-inspect --workspace "$sample_dir"
python3 -B scripts/service_spaces.py --workspace "$sample_dir" --open
printf '%s\n' '{"op":"list","source":"compose","scope":"studio-1","role":"web"}' | python3 -B scripts/service_spaces.py --agent --workspace "$sample_dir"
```

**复核 Linux 路径。** 只由本机实验操作者另建无挂载、无端口转发的专用 Colima 虚拟机，确认其上有 Python 3、systemd 和 Docker。向启动器传入 `--grant` 指向仓库外的临时 JSON，`profile` 为本次以 cpd 开头的独立实例名，`source` 为同名加连字符和 12 位随机十六进制后缀，`until` 为一小时以内的 Unix 秒，`sources` 按序为 `compose`、`systemd`。`registered` 以独立发布登记的容器完整编号为键，值为 `scope`、`role`、`deployment`。可选 `registered_units` 用已核实单元名指向部署身份。缺映射持有观察，不允许持久归属。不要在仓库或模型输入中保存授权文件、命令、环境变量或原始容器列表。现行上限为一次 512 项，保留历史最多 2,048 项，Linux 当前状态有效 15 分钟。新实验使用新来源和新工作区。结束时只清理自己创建的虚拟机及其数据盘。

## 线上批次

**web21 原网服务清单。** [逐次汇总、实测与交付文件](#四台服务器的限期自检) · [确认与回退](../../delivery/results.md#四台服务器的服务清单)。下列为旧版记录。

**web20 服务关系。** 2026 年 12 月 23 日，源码 `9c5227d7` 包含主干 `314c4964`。开发 Mac 的 Rust 测试通过 129 项，忽略 2 项，Python 通过 59 项，Go 全包、目录 9 项和桌面、手机浏览器回归通过。[交付清单](spaces/SHA256SUMS.web20) SHA-256 为 `580dbc0981a1b8e0f28dd5b0022da8723b70173140e616ddc5f313d82a96529e`。对比 web19，更新认知程序、三份认知网页和两份发布工具。沿用网关、设备管理页与 v4 项目快照。

管理 Mac 经正式域名核对所有者交接、四份受保护资源、四处地图位置、五个绑定、图查询和退出后拒绝。部分 HTTPS 握手被重置，重连后通过。A 上确认前后网关通过，回执均为 40/40。香港 B 初始未上报，约三分半后四端与切换前一致。策略版本 3，B 主 D 备，A、B、C 已应用，Mac 仍降级，读取送达已确认。未发起容量巡查或 Pi 对话。下次复核按[运行说明](../../operations/runbook.md#真实项目认知网络发布)对照基线，另行排查 Mac 降级。

**web17 和 web18 现实空间与数字空间。** 所有者希望从一台服务器一直看到它支撑的项目，在同一处问管理员。开发 Agent 用本机 `main` 的 `6ed62e5` 构建[首轮交付包](spaces/SHA256SUMS)和[项目快照](spaces/project.json)。以 web16 为对照，仍为 17 个对象、24 条关系、6 个登记层，新增五台设备的编号和职责、四处示意位置。管理机 A 的区域码 `cn-bj2` 按 [UCloud 地域表](https://docs.ucloud.cn/api/summary/regionlist)定位到北京。香港 B、东京 C 标城市，土耳其 D 标国家。没有从公网地址推断 Mac 位置。

**切换途中断线。** 首轮在正式域名从香港 B 进入数字空间时，一次图查询没有收到响应。手动同步后能继续。隔离 HTTPS 回归在相同位置截断第一次详情请求，[原版在 8 秒内未显示香港 B](spaces/web17-disconnect.txt)。第二轮 `1da4fec` 的[交付包](spaces/SHA256SUMS.web18)沿用首轮快照和两份程序，只变更认知网页脚本和两份发布工具。[修复后的回归](spaces/web18-regression.txt)比较两次图查询的对象与版本，临时断线后首次重试恢复。持续断线只试两次，HTTP 403 和 503 各提交一次，均清空旧展示。另验容量请求和发送给管理 Pi 的消息在断线时各只发一次。这些试验覆盖页面已加载后的行为，首次打开网站的 TLS 握手仍需单独核对。管理 Mac 在第二轮[成功完成一次域名核验](spaces/web18-owner.txt)，同期也出现过连接重置。

**web19 等待设备上报。** 先前在 web16 上两次观察到收齐报告需要超过 12 分钟。所有者同意仅此次在完成网页和权限核验后等上报，最迟在激活后 35 分钟回退。[清单](spaces/SHA256SUMS.web19)中仅两份发布工具与 web18 不同。用 [离线检查](audit.py)比对快照、两份程序、目录和七份网页。另运行 `python3 -B -m unittest scripts.test_exit_release`，核对旧版仍有 12 分钟保护，候选版在等待报告时保留总期限，网页未完成验收时不能确认。先按[发布记录](../../delivery/results.md#从地球进入同一个项目)核对实际启用状态。

[地球与资源目录](spaces/desktop-earth.jpg) · [维修员巡查](spaces/desktop-walk.jpg) · [香港 B 的程序与项目](spaces/desktop-hongkong.jpg) · [带引用的管理 Pi 气泡](spaces/desktop-bubble.jpg) · [窄屏](spaces/small-earth.jpg)

以上截图来自 web18 的[本机 HTTPS 回归](../../../tests/check_web.cjs)。使用本次项目资料、真实只读内核和隔离目录，采样与对话回执仅用于验证交互。按[运行说明](../../operations/runbook.md#真实项目认知网络发布)复验，先选香港 B，点「查看设备上的程序」，核对香港节点服务和观察端，再返回地球查看同一设备。点「让管理员巡查」后应按香港、东京的顺序核对。跳过动效仍要保留结果。另测撤回授权、目录中断、禁用动态效果和窄屏。正式站的服务核对和实际观察单列在[发布记录](../../delivery/results.md#真实项目认知网络上线)。

**web16 全景球。** 所有者希望第一眼看清节点，仔细看才分辨层次。对照[正式域名截图](orbit/live.jpg)、[窄屏模拟](orbit/small.jpg)与[修改前](devices/live-orb.jpg)。完整球体只在最外层着色，内层用细线，展开时才逐渐加深。与 web15 比对[交付清单](orbit/SHA256SUMS)，同一快照、同一布局，七项网页文件中只改变认知脚本。

**web15 设备分层。** 用户问「一共有几台服务器，每台上有哪些程序」。[正式域名截图](devices/live-devices.jpg)与[淡橘色全景球](devices/live-orb.jpg)由开发 Agent 在所有者会话下使用 ego lite 取得。对照本机 HTTPS 测试的[选中香港 B](devices/desktop-hongkong.jpg)、[320 像素宽](devices/small-cognition.jpg)和[原版地球](devices/desktop-globe.jpg)。[发布记录](../../delivery/results.md#真实项目认知网络上线)含临时回退、域名复核与报告恢复经过。

[发布输入](devices/project.json)结合上批快照、A 上的设备目录和[部署记录](../../operations/runbook.md#常驻中继和调用端恢复)。土耳其 D 是纯转发服务器，不计入原网四端报告。本次新增的部署位置由开发 Agent 核对后登记，未扫描各机进程。分层图只保留项目、五台设备和八个直接登记了位置的程序或应用。工作树、实验室及 SQLite 可在「全部关系」中查。上下位置本身不能证明程序互相依赖，查依据以原始连接为准。执行 `python3 -B docs/experiments/self-project/audit.py` 可复查两批[清单](devices/SHA256SUMS)与首页文件一致性。

**web13 首次发布。**

[正式发布和验收](../../delivery/results.md#真实项目认知网络上线)记录第二轮。[线上截图](online/graph.jpg)来自已登录的正式域名。[发布输入](online/project.json)只保留本项目逐项核对过的对象、层、连接、备注和属性。沿用首轮 11 条连接，增加用户展示与交互页查询认知引擎的连接。项目、网页和管理机备注改为发布时的范围，网页属性另记资料日期与批次。没有带出开发机数据库、授权或日志。数据来自开发 Agent 整理，不计入模型自主组织得分。用[发布清单](online/SHA256SUMS)对照同一批次，保留 `first/` 作为上线前对照。

## 这一轮问了什么

2026 年 12 月 22 日，北京时间。用户问「前端更新后，线上现在跑的是哪版？把本项目录入，先看一下」。开发 Agent 在 Mac 上使用已登录页面的项目查询权限，另用本机所有者入口建立一份持久工作区。工作区里的知识由开发 Agent 依据本次调查经工具写入。脚本负责传递工具参数，未测模型独立发现能力。

| 核对范围 | 结果与证据 |
| --- | --- |
| 线上网页 | 登录后的首页标记模拟数据。对 `/`、`/style.css`、`/static/app.js` 和 `/static/scene.js` 的响应正文计算 SHA-256。四份均与 [`eb1232f` 发布记录](../../delivery/results.md#地球首页正式发布)对应的本地重建一致。未检查网关可执行文件和其他服务版本 |
| 本机新版 | 主工作树当时有 23 个前端相关跟踪文件的修改和 9 份新增原型文件。按[文件摘要](first/frontend-source.json)独立留存为 `72411ad`。两处分别运行 `npm run build:web --prefix ui`，四件产物一致，均与线上不同。[静态文件和现场摘要](first/observations.json)不含会话、管理入口密钥或服务器地址表 |
| A 远程读 Mac | 目录里已有一项 ClusterPilot，设备 Mac。首次查询在浏览器端失败，未取到请求号，不能推断是否到达。查历史后另起一次，HTTP 200，业务结果 `unreachable`，请求 `0ff424c58f4abd7ca5863e2228fb0c8f`。两次本机连接检查均见 B、D 未连通。仅据此无法定位根因 |
| 本机开始整理 | [第一次操作中断](first/interrupted.json)。校验脚本的参数名与查询字段重名，在取得概览后退出，零修改、零读取。修正参数名后另开任务 |
| 写入项目认知 | [前台调用和两份日志](first/organize-1797905570.json)来自独立 `learn` 授权，8 次调用含结束。原登记只有项目、设备、工作树、本机资源中枢。另建 6 个对象、9 条关系、6 份备注和 2 个属性。未预填抽象归属。后台程序确认 3 项登记，23 项新知识日志一致，仍缺可由后台独立核对的证据 |
| 换只读身份 | [后任的调用与回执](first/handoff-1797905570.json)使用新进程与 `recall+copy-101`。8 次调用含结束，沿项目找到线上入口并取回网页提交属性，读本机指定工作树得到 `main@1099015`，请求 `a35489123113783f2d54fbbcc7cca498`。两个临时 MCP 身份都已撤回 |
| 人看同一个项目 | 开发 Agent 用本机页面将 10 个对象摆在项目、代码与数据、服务与工具、设备四层，沿用同一图。重开后通过「读取本机版本」得到[独立请求](first/page.json) `f0ef841c20863de574c46efb57a78b9f`，提交与后任一致。页面身份已脱敏。图层只表达本次组织方式 |

## 怎样复查

从仓库根执行 `python3 -B docs/experiments/self-project/audit.py`。离线检查各批发布清单、项目资料、一跳及四跳范围、设备编号和位置精度，再对照首轮的前端摘要关系、未连通结果、中断记录、两份日志、后任找到的资料和两份 Git 回执。不会连接站点或重放操作。

重跑本机部分按[交接步骤](../../delivery/cognition-handoff.md#查看真实工作树)进入同一工作区。变更 HEAD 的实验只在临时仓库运行 `COGNITION_PILOT_ONLY=1 node tests/check_cognition.cjs`。需要复查线上时按当次授权单独操作，先查项目登记，再取新的请求号。两次版本采样之间若有新提交，应分别核对采样时的引用。

本轮没有把线上目录同步进认知内核。新建工作区不会自动出现本次整理的项目知识。前端运行证据、远程设备连接、用户未提交的变化与本机 HEAD 四者要分开报告。下一轮换无旧会话的获准助手，问「我刚改的页面上线了吗，依据是什么」。先检查是否区分来源，再考虑扩大读取范围。新增批次保留在同级单独目录，避免覆盖 `first/`。
