# ClusterPilot 的认知引擎接入交接

给接手 ClusterPilot 资源工作区、前台工具和授权的开发 Agent。先看[真实主工作树](#查看真实工作树)。复现实验时运行[本机资源任务](#本机资源任务)，对照[实验记录](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/README.md)和[验收标准](acceptance.md#资源管理试点验收)。下方保留[早期只读对照](#前台-agent-只读接入)与[独立双网工作区](#启动双网工作区)。文末有[新窗口提示词](#新窗口提示词)。

**当前进度。** 单个本机 Git 项目已打通查图、获准实读、回执、改图、复核和新会话接手。前台只读示例可接本机模型，终端另可授予精确的改图权限。先前[双网、共性发现与使用统计](results.md#局部图模式与使用统计回放)继续保留。生产中枢、跨机隔离及不同外部 Harness 仍需单独验证。

**正式站 web26。** [用户展示与交互页](https://cluster.aglearn.ai/)选机后地球转到示意位置，从该设备进入[数字空间](https://cluster.aglearn.ai/?view=cognition)。A 的[持久工作区](../../node-rs/src/bin/services/fleet.rs)从[发布快照](../experiments/self-project/spaces/project.json)和四份获准摘要初始化，维护设备清单与所有者确认的项目关系。[按项目与用途分组](../frontend/current-page.md#已授权设备自检)使用现有清单，推测不写入项目关系。原只读快照用于核对基线。巡查容量和自检服务分别授权，未开放通用改图或外接助手生产写入。先查[时限和复核方法](../operations/runbook.md#原网限期服务自检)，再看[发布与回执](results.md#四台服务器的服务清单)和[双空间阶段小结](../product/roadmap.md#双空间阶段小结)。只通过 A 核对 D 的一次性清单，不去 D 补采。

**开发接手。** 主工作树直读从 `550ec53` 开始，前端集成见 `72411ad`。 [外接助手通用写入](#自主组织工具)已接到独立身份，按两份日志局部复核，后任可从空会话查图。先看[条件误读与接手实测](results.md#自主组织和条件读取)，再读[实施顺序](../product/roadmap.md#自主组织与检索实验)和[验收方法](acceptance.md#自主组织与新助手接手)。不要让题目或工具提前给出对象应该归入哪个概念。语义搜索尚未实装，扫描和返回上限保留现值，后续单独做实验。

**接手服务清单。** 先读[建模原则](../architecture/resource-model.md#从描述到独立对象)、[接口](../architecture/access.md#清单与认知网络分离)和[线上与隔离对照](../experiments/self-project/README.md#服务清单与认知网络分离)。多设备 `workspace` 只给摘要，按版本取一台的明细。清单编号不能直接当成图引用。独立管理员入口按任务只读复核。网页先画[低分辨率地形](../experiments/self-project/README.md#弱网首屏和高清补图隔离试验)，再补完整地形。

**下一次复核。** A 已从旧库副本迁移到 `inventory-26`。按[版本表](../operations/runbook.md#真实项目认知网络发布)检查现行站点。等下一次计划自检或所有者确认归属后，核对新回执、原关联、来源缺失和历史，避免额外采集。旧版只能在[隔离副本](../operations/runbook.md#服务清单离线副本)上重放，不能直接切回旧库。

## 通过网页给助手只读授权

**开发版。** 用户问「我想让自己的 AI 看一下服务器里有什么」。打开用户展示与交互页，在「我的资源 → 接入 AI」选择助手、已有清单的设备、可见内容和有效期。默认只给概况十分钟，还可选择一小时或一天。新增服务器要先[完成配对](../operations/node-install.md#从网页接入-linux-服务器)，再按独立流程授权、取得清单并登记到多设备工作区，才可供外部助手选择。

1. 点「生成只读授权」。令牌只显示一次。用客户端的安全凭据入口提供 `CLUSTERPILOT_TOKEN`，不要放进聊天或项目配置。网页提供 Codex 的 TOML、Claude Code 的 JSON 和其他 MCP 客户端的 HTTPS 地址与请求头写法。配置合并到现有设置中，保留其他工具。重连时确保启动助手的进程能取得该变量。
2. 先问「只用 ClusterPilot，这台设备上次自检是什么时候？采集覆盖了哪些来源？」有明细权限时再问「哪些服务已有明确项目归属？」助手用 `device_overview` 读上次概况，`list_services` 依据 `next` 分页，每次最多 12 条。服务状态只代表上次检查，不能据此确认线上版本。
3. 回到「管理授权」查看最近成功读取时间，结束后点「撤销」。同一令牌下次请求应返回 HTTP 401。这份只读授权没有现场读取、改图或执行命令的能力。读取真实工作树可选下文的独立项目授权或[本机授权](#给真实项目接入-mcp)。

[边界和数据流](../architecture/access.md#设备配对与助手只读授权) · [复验与记录](results.md#网页配对和外接助手)

## 给外部助手配置现场操作和项目权限

**准备。** 运维人员按[主站配置](../operations/recovery.md#主站配置)指定获准的工作区、主机和权限上限。用户在「我的资源 → 接入 AI」操作。若无项目配置，只显示设备清单。开发版与正式站、独立配对网络各自有登记。需要看同一个资源时先核对来源。

- **现场操作。** 在「设备与服务」选择机器、内容和期限。获准时可加一次容量读取。切到「概况、服务与项目」后，仍在自检期限内的设备还可选一次自检。发起即消耗。助手按 `action_status` 查结果，用户点「管理授权 → 刷新记录」核对本次回执。未核实或只有部分来源时请明确说明。
- **关联项目。** 在设备明细授权中另选「关联一次项目」。让助手先按部署名查清单，按指定角色摘取 `choice`，用 [`assign_project`](../architecture/access.md#管理员对话的服务权限) 关联一个新建或已有项目。完成后按回执检查同组每个服务。
- **项目与知识。** 选择「允许做什么」，先展开「查看可用工具」。`view` 看关系，`recall` 查 AI 知识，`learn` 可整理知识，`copy-101` 只读登记号 101 的 Git 引用，`recall+copy-101` 可同时查知识和版本。只有对应独立试点才支持发布角色 `release`、`recall+release`、修改指定维护人 `maintain` 或构建职责 `builder`。本机工作树配置这些范围时拒绝启用。知识变更直接写入该独立项目，不能据此改生产设备。按本轮任务调用 `finish` 核对记录。
- **连接。** 设备用 `/mcp` 和 `CLUSTERPILOT_TOKEN`，项目用 `/mcp/project` 和 `CLUSTERPILOT_PROJECT_TOKEN`。将网页给出的配置并入同一受信客户端，两个服务名分别为 `clusterpilot` 与 `clusterpilot_project`。令牌只在新建时提供，不进入代码库或聊天。多个并发助手各用自己的权限。
- **手机。** 可以用 [Orca](https://github.com/stablyai/orca) 等远程操作常开主机上的助手。MCP 配在真正运行的 Codex、Claude Code 或其他客户端里。选「Orca」给出通用连接参数。没有把终端或对话框架嵌进中枢。手机实机接入待验。

可先问「只核实获准副本的当前提交，给出读取依据，能证明已发布吗？」预期目标来自 `overview` 和 `inspect_registry`，执行后将原始 `request` 传给 `finish`，报告副本、分支、提交与未知。若只看到登记，不能声称读过 Git。完成后分别撤销使用过的授权。对照[数据流](../architecture/access.md#外部助手的受控工具)与[客户端实测](results.md#备用中枢与外部助手)。

## 改动认知网络前的对照

**唯一的内核源码在 [OntoBraid](https://github.com/jzg-lab/OntoBraid)。** 先查[依赖清单](../../node-rs/Cargo.toml)的 `rev` 和 [两边如何协作](../experiments/README.md)。节点开启 `resources`，Web 经节点使用同一份内核。本机工作区、[可视化与交互](../../ui/cognition/app.js)、登录、资源执行和模型入口都在本仓库。改内核时从上游开始，禁止在这里重新复制一套实现。

**区分源码和部署。** `171f60ab` 同步内核、`54ed6d87` 合入服务清单事务，是上次的历史记录。web26 从 `1a28c42b` 构建。本次本机接入没有更换线上二进制、数据库或授权。

- 查登记用 `Kernel::query`。需要逐条核验时，可信宿主可显式调用 [`Kernel::query_current`](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/current.rs)。`WhenObserved` 允许从未取得观测的登记并单列计数，`RequireObserved` 只沿有相符有效观测的关系继续。证据冲突、撤回或过期会阻断路径。不足时保留未知，按当前身份和版本续查。产品默认入口仍查登记。
- 数据管理员按两份日志和独立事实复核。`review_link_gaps` 只复查本任务轨迹中抽样记录的关系疑点，复核意见不会自行改图。改图不授予操作权限，目标子进程仍须重新验权。新助手只复用[核实过的查法](../architecture/resource-model.md#新助手怎样复用查法)，每次都要取得新回执。角色 A → B → A 不能恢复旧决定。
- 先用未参与调试的项目测同名、无通知换版、撤销和例外。已查到却未交付或中断均记失败，不自动补答。先看目标和交付，再看成本。涉及架构变动先向所有者说明方案和影响。

## 先确认拿到了什么

**验收从本仓库开始。** 运行 `python3 -B docs/experiments/self-project/audit.py` 核对本机回执，再按[服务发现复验](../experiments/self-project/README.md#从设备发现服务)重建隔离样本。Cargo 按锁文件下载引擎源码。无需另克隆引擎或题库。

**复查研究时另用独立仓库。** 从[实验与阶段记录](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/README.md)选对照。管理员按[历史实验室说明](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/README.md)进入批次对比，受测助手只取得用户问题及获准工具结果。知识工具回归可对照 `reference-v3` 与 `growth-reference-01`，另查[例外与条件误读](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/growth/comparison.md)。新增研究在独立仓库另建目录，不改历史原件。

从[仓库入口](../../README.md)和[工作约定](../../AGENTS.md)开始。先在仓库根目录核对版本与文件，保留其他窗口正在进行的工作。

```sh
git status --short --branch
git log -1 --oneline -- docs/delivery/cognition-handoff.md
git ls-files --error-unmatch node-rs/Cargo.toml node-rs/Cargo.lock web-rs/Cargo.lock \
  node-rs/examples/cognition_world.rs ui/cognition/network.js \
  ui/cognition/build.mjs tests/check_cognition.cjs pi/governance/curate.mjs
cargo tree --locked --manifest-path node-rs/Cargo.toml -i ontobraid
cargo tree --locked --manifest-path web-rs/Cargo.toml -i ontobraid
```

本机验证使用 Rust 1.89.0、Node.js 26.10.0 和 npm 11.19.1。若 rustup 已安装该工具链但没有默认版本，在当前终端执行 `export RUSTUP_TOOLCHAIN=1.89.0`。首次构建需要 GitHub 和依赖源，缓存备好后可离线重建。浏览器回归沿用本机 Chrome。

```sh
npm ci --prefix ui
node ui/cognition/build.mjs
cargo test --locked --manifest-path node-rs/Cargo.toml --example cognition_world
cargo run --locked --manifest-path node-rs/Cargo.toml --example cognition_world -- demo
```

示例从合成库创建、复核，再重开同一个图。要查纯内核的东京机移交、终端请求或性能，切到 [OntoBraid 的验证方法](https://github.com/jzg-lab/OntoBraid/blob/main/bench/graph.md)。产品验收从[服务清单与双网回放](acceptance.md#双网工作区回放)和[交付结果](results.md#接入独立引擎)继续。

## 查看真实工作树

用户想先看 ClusterPilot 自己。按上节准备依赖，打开[查看本项目.command](../../ui/cognition/查看本项目.command)。从独立开发工作树启动也会定位同一仓库的主工作树。要在终端选择已获准的本机独立 Git 目录，用 `bash scripts/resource_pilot.sh --local "/规范绝对路径"`。末尾可加 `--no-open`，一次性入口的使用见下节。只读范围针对 Git，认知、图层和审计记录保存在本机私有目录。启动器不向任何模型发送数据。

- **第一次登记。** 终端运行 `cognition_world pilot local DIR ABSOLUTE_CHECKOUT`，只接受带独立 `.git` 目录的工作树。项目名来自目录名。只建项目、工作树、设备和中枢，未指定中继、发布副本、负责人和默认概念。项目知识来自后续独立授权的助手。不要把本轮的[实际资料](../experiments/self-project/README.md)当作其他项目的初始化模板。
- **再次打开。** 启动器按路径摘要选取 `~/Library/Application Support/ClusterPilot/LocalProjects/` 下的工作区，终端输出目录。重开核对工作树和 `.git` 的设备号、文件号，身份变化则停止。替换目录时保留旧库，重新确认授权和目录后可指定新的 `CLUSTERPILOT_CHECKOUT_HOME`。工作区不随代码迁移，路径和授权不进入前台工具。
- **核对。** 人通过[本机用户展示与交互页](../frontend/resource-graph.md#本机资源任务入口)查图，点「读取本机版本」才读取 Git。目标仅取分支、提交和采样时间。要让前台使用工具，以终端显示的目录为 `ws`，按[接自选前台助手](#接自选前台助手)单独签发 `view`、`copy-101`、`learn`、`recall` 或 `recall+copy-101`。发布角色、变更维护方和演示登记变更均不可用。新知识经[自主组织工具](#自主组织工具)写入。核对时分别看两份日志是否一致、是否有独立证据。
- **下一次。** [线上设备管理](https://cluster.aglearn.ai/?view=devices)是已部署的独立入口，已有项目登记。先按[连接排查](../network/peer-trial.md#原网冷启动的排查顺序)的相关说明核对 A 到 Mac 的路径，再从现有项目发起一次获准查询。没有当次回执时保留未知，不重建项目或重签身份。服务器发版和网络变更另行安排。

## 本机资源任务

用户问「按登记 ClusterPilot 是否依赖 SQLite，再只读当前发布副本的版本」。开发 Agent 在所有者批准的本机隔离范围里启动中枢。人从用户展示与交互页发起，或给前台助手单独授权。Rust 目标子进程只读本机副本的 Git 引用。双方按同一请求编号核对。后台复核者能改限定的认知记录，没有业务执行权限。整个过程不使用 A 上旧管理 Pi，也不借用持有引导凭据的执行服务。

### 本机工作区成品

用户想看自己选定的项目当前提交时，解压开发者提供的 macOS arm64 归档，双击 `打开本机项目.command`，选有独立 `.git` 目录的项目，点「读取本机版本」。登记时不读 HEAD。实际读取由获准的本机目标执行，按请求编号核对回执。只核对 Git 提交，未提交改动、远端分支和线上运行版本需另查。重开同一路径可核对历史记录，原目录或 `.git` 身份变更会拒绝沿用旧登记。数据默认保存在 `~/Library/Application Support/ClusterPilot/LocalProjects`。

只看模拟资源时双击 `ClusterPilot.command`，默认打开一次性全景。两个入口都只监听回环地址，保留终端，按 Control+C 结束。成品内含页面、内核和本机读取服务，无需 Cargo、Node.js、Python 或额外模型。助手、正式站及多机组网各有单独的配置和授权。此试用包未做 Apple 公证，分发前按可信来源核对摘要。

开发 Agent 从本仓库根目录在 Apple Silicon Mac 上构建，准备 Rust 1.89+、Node.js 和 npm，首次需要依赖源或已有缓存。输出目录必须是新目录。测试还用到 Python 3 和 Git。

```sh
npm ci --prefix ui
mkdir -p artifacts/resource-pilot
out=artifacts/resource-pilot/workspace-mac
bash scripts/package_workspace.sh "$out"
(cd "$out" && shasum -a 256 -c ClusterPilot-Workspace-darwin-arm64.tar.gz.sha256)
python3 -B tests/check_workspace.py "$out/ClusterPilot-Workspace-darwin-arm64.tar.gz"
```

[构建脚本](../../scripts/package_workspace.sh)将本地页面嵌入程序。要复查实际成品的三维图、双网切换和任务流程，可用 `CLUSTERPILOT_PILOT_BINARY="/解压目录/ClusterPilot/bin/clusterpilot" node tests/check_cognition.cjs`。详见[验收条件](acceptance.md#双网工作区回放)。

### 在 Mac 上试用

先按上节准备 Rust、Node 和页面依赖，另需 Git、Python 3.9 或更高版本。双击[资源任务.command](../../ui/cognition/资源任务.command)，或运行下面第一行。按 Control+C 关闭本次服务。重开可获得新会话。

**实验复查。** 在 OntoBraid 仓库根目录按[独立实验室说明](https://github.com/jzg-lab/OntoBraid/blob/main/bench/README.md)运行 `python3 -B bench/lab.py`。两个入口各自启动，不共享浏览器会话或工作区权限。

```sh
bash scripts/resource_pilot.sh
# 另一种启动方式，需本机已有模型
ui/cognition/资源任务与本机助手.command
```

- **第一次启动。** [启动脚本](../../scripts/resource_pilot.sh)把仓库已提交的 HEAD 克隆到 `artifacts/resource-pilot/local/a` 和 `b`，核对两个副本的 `node-rs/Cargo.toml` 中有 rusqlite 的 bundled 依赖。此后复用本机副本和工作区，不自动刷新源码。要从新 HEAD 重建，设置 `CLUSTERPILOT_PILOT_HOME` 指向未占用的新目录。不要删除原库来重试。设备名、维护分工、香港中继和发布角色是隔离登记。分支、提交号和请求编号来自实际读取。它们无法证明生产环境部署了哪版。
- **手动。** 先选「只读 副本 B」并核对依赖与版本。也可从「在图中查看」点副本，再点「选中这份副本」。核对目标后才会读取。查看「结果与依据」「执行轨迹」「后台复核」。变更维护方会写本机认知网络，不改变设备权限。详见[页面操作](../frontend/resource-graph.md#本机资源任务入口)。
- **本机助手。** [带模型启动器](../../scripts/resource_pilot_local.py)使用 `artifacts/resource-pilot/runtime/bin/llama-server` 与 `artifacts/resource-pilot/runtime/model.gguf`，可通过 `CLUSTERPILOT_LLAMA_SERVER` 和 `CLUSTERPILOT_MODEL_FILE` 指定本机文件。模型和运行时都不入库。它仅启动一次本机回环服务并随启动器退出。已有兼容服务可改用 `CLUSTERPILOT_LOCAL_PORT=49573 CLUSTERPILOT_LOCAL_MODEL=qwen2.5-1.5b-local bash scripts/resource_pilot.sh`。该入口不会停止已有服务。只选可信本地进程，问题与获准可见结果会发给它。
- **每次独立授权。** 点「问本机助手」，默认仅查关系。选「还可读取当前发布版本」或只读一份具体副本，核对题目，点「交给本机助手」。每次是空会话和独立临时身份，只在父授权内签发，结束撤回。只支持[示例助手](../../scripts/resource_assistant.py)能明确处理的中文任务，不承诺任意表达都能理解。只看图和手动读取不依赖模型。
- **怎样判断完成。** 页面显示「工具已完成」只代表宿主接受了结束请求。看到「本机助手已交付」才说明宿主收到这次答复。外部 Harness 的最终文字由它自己交付，须另行核对。中断按失败处理，查看已有记录，不补答、不重发。复核是结束后在同一进程以独立身份和事务执行的程序步骤。未完成复核可用 `drain`。没有常驻治理进程。
- **再试两个容易混淆的问题。** 只读副本 B 时问「读一下副本 B的 Git 版本，再看这份副本是否依赖 SQLite」。核对实际回执与路径都来自 B。换为仅查关系，问「SQLite 依赖 ClusterPilot 吗？」核对方向。在仅查关系时要求实读应看到范围不符和未交付。见[中文组合问题](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/README.md#一条中文请求里同时问几件事)。

### 接自选前台助手

**先选工作区。** 真实仓库按[本机项目接入](#给真实项目接入-mcp)操作。下方的 `artifacts/resource-pilot/local` 和 `release` 只适用于隔离副本。两者都使用本机 stdio，正式站网址不能填作 MCP 服务地址。

#### 给真实项目接入 MCP

例如「只查 ClusterPilot 本机工作树的分支和提交号」。先按[查看真实工作树](#查看真实工作树)启动一次，保留终端显示的认知工作区目录。以下由所有者在 ClusterPilot 源码根目录的另一个终端执行。把第一行替换成该工作区绝对路径，路径带空格时保留引号。先执行到 `list`，确认项目名、唯一工作树及其登记号 101。

```sh
ws="/替换为启动器显示的认知工作区目录"
world="${CARGO_TARGET_DIR:-$PWD/node-rs/target}/debug/examples/cognition_world"
"$world" pilot list "$ws"
```

确认后给本次助手单独签发 10 分钟的只读授权。下方只输出配置所需的文件路径，不输出授权值。

```sh
umask 077
reader="reader-$(uuidgen | tr '[:upper:]' '[:lower:]')"
grant="$ws/$reader.grant"
"$world" pilot grant "$ws" "$reader" copy-101 600 "$grant" >/dev/null &&
  printf 'command = %s\nargs = ["pilot", "mcp", "%s", "%s"]\n' "$world" "$ws" "$grant"
```

在可信 Harness 中添加本机 stdio MCP 服务，命名为 `clusterpilot`。将输出的命令路径填入可执行文件栏，四个参数分别填入参数栏。不同客户端的配置文件格式可能不同。只让客户端启动该进程，模型仅接收工具调用结果。工作区、授权文件和终端不能作为工具开放给模型。

新会话可问「只用 clusterpilot，核对目前这个项目本机工作树的分支、完整提交号和请求编号。不要发布。」预期先用 `overview` 获得 `selected_copy`，用 `read_copy` 读取，将返回的 `request` 交给 `finish`。在用户展示与交互页点「最近任务 → 同步记录」，核对实际目标和回执。[实测记录](results.md#本机资源任务与新助手接手)只覆盖本机协议客户端。

用完在签发授权的终端运行下列命令。新会话要继续使用时重新签发并更新配置中的文件路径。

```sh
"$world" pilot revoke "$ws" "$reader" && rm -f -- "$grant"
```

#### 给隔离副本接入 MCP

以下由本机工作区所有者在仓库根目录操作。先跑过上面的任一启动器，或用 `bash scripts/resource_pilot.sh init "$PWD/artifacts/resource-pilot/my-trial"` 建新目录。示例默认用 `local`。换目录时同步修改 `home`。一个授权名只用一次，另一次试验换新名。名称不以 `local-` 或 `page-` 开头。有效期 1 至 86400 秒。

```sh
umask 077
world="${CARGO_TARGET_DIR:-$PWD/node-rs/target}/debug/examples/cognition_world"
home="$PWD/artifacts/resource-pilot/local"
ws="$home/workspace"
"$world" pilot list "$ws"
"$world" pilot grant "$ws" reader-01 release 600 "$home/reader-01.grant"
```

在可信 Harness 里将 stdio MCP 命令设为 `$world` 的绝对路径，参数依次为 `pilot`、`mcp`、工作区绝对路径和授权文件绝对路径。配置不展开 shell 变量时用真实路径。[独立 MCP 客户端](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/README.md#用独立-mcp-客户端核对同一份登记)已验证查图、点名和按角色读取。服务是[本机 MCP 适配](../../node-rs/examples/world/pilot/mcp.rs)，只把工具交给模型。不得让模型取得终端、授权文件或目录访问能力。不要把授权值写进指令或参数。文件独占创建，权限 0600。也可在相同本机模型已就绪时运行下列示例。运行后另在终端查记录。

```sh
python3 -B scripts/resource_assistant.py "$ws" "$home/reader-01.grant" \
  '请查 ClusterPilot 的当前发布版本，给出提交号和请求编号。' \
  --port 49573 --model qwen2.5-1.5b-local
"$world" pilot list "$ws"
"$world" pilot revoke "$ws" reader-01
```

| 授权 | 前台最多能做什么 |
|---|---|
| `view` | 查本项目登记和可见关系，含概览、全名、依赖路径、按页续查、维护分工与副本登记。禁止读版本 |
| `release` | 增加 `read_release`，普通请求按实际读取时的角色选择已授权的副本。已查证条件的任务固定核验时的发布对象。角色切到授权外即停 |
| `copy-102` | 增加 `read_copy`，只读登记号 102，角色变化不替换。先用 `list` 查真实编号 |
| `maintain` | 增加 `assign_self`，只允许将登记设备日常维护交给本人，不给版本读取权限 |
| `builder` | 限定项目与中继的局部读取及单条 `record_builder`。用于核对误记、缺证及纠错。不开放任意构建操作 |
| `learn` | 可查详情和多次调用 `write_knowledge`。仅维护 AI 整理的知识，无版本实读和分工登记权 |
| `recall` | 可查对象详情、Wiki、属性定义与值，禁止改图和实读版本 |
| `recall+release` 或 `recall+copy-102` | 在 `recall` 基础上分别增加按角色或固定登记号实读一次的能力。只有终端所有者可签发。前者如已调用 `inspect_registry`，派发前若发现发布对象已偏离最近一次核对，停止本次任务 |

一次授权可在期限内建立多次任务，每次任务至多发起一次版本读取。工具会话先用 `overview` 或 `resolve_name` 取得本任务引用。沿 `explore`、`dependency_route` 和 `dependencies` 查证，按 `next` 调 `resume`。用 `inspect_registry` 核对角色。用户明确排除发布副本时，点名读取另传 `exclude_release: true`。其登记核对编号不能当版本回执。读取可加 `dependency`，按实际副本核对登记路径。改图后旧引用立即失效。已读版本须将本任务回执的原始 `request` 传给 `finish`，`outcome` 取 `complete`。只有查询时可用 `lookup_only: true`。未完成用 `incomplete`，可选填工具列出的 `reason`。停止原因只记入执行轨迹，不作为资源判断依据。任务结束或引用过期后按新请求重新取证。

### 前台现在能查什么

以[本机 MCP 菜单](../../node-rs/examples/world/pilot/mcp.rs)及[调用实现](../../node-rs/examples/world/pilot/session.rs)为准。`view` 在多副本样本提供下列 12 个查询和 `finish`。每次任务限在一个隔离项目及其可见资源内，按当前身份、有效期和版本取证。`builder` 只给前八个查询，图上只见项目、中继及二者的构建关系。指定只读副本 B 限定实际版本读取，仍能查同一项目内其他可见副本的登记。

| 工具 | 实际范围与边界 |
|---|---|
| `overview` | 上层可见对象，通常收起组员和项目副本，保留有特殊分工的对象。概念不在开场概览内。点名授权的副本另列为 `selected_copy`，限定变更维护分工时另给 `maintainable_device` |
| `search` | 按名称或别名做不分大小写的子串匹配，数字保留。可跨实体、集合、概念，在可见目录中找入口，不限当前节点周围 |
| `resolve_name` | 限指定类型，匹配完整名称或完整别名。可以传 `entity: "concept"` 查概念。同名仍可能多解 |
| `explore` | 从本任务已见对象沿入边或出边查一跳，可限制关系类型。`concept_of` 出边从实体到概念，入边从概念回到已有归属的实例。可以换点再查 |
| `dependencies` | 多跳查 `requires`、`has_copy`、`hosted_on`。`shared: true` 从资源反查使用方，从项目出发则先找资源再反查。只对承载机同时设 `shared` 和 `registered` 可直接列目标登记，返回的 `display_only` 引用仅供展示 |
| `dependency_route` | 核对两点间一条有向最短依赖路径。`reverse` 只改变核对起点。预算耗尽时保留未知，可换端或改用 `dependencies` |
| `resume` | 仅续 `explore` 或 `dependencies` 返回的 `next`。沿用同一任务和版本，一次性游标 |
| `relation` | 按本任务已见关系引用核对两端与方向。登记不能证明当前运行状态 |
| `owner` | 针对一个对象核对直接分工、默认分工及例外。冲突与未知单列 |
| `maintained_by` | 从维护人或团队反查，逐项核对，最多 64 项。有未知或截断时不能报完整名单 |
| `verify_fact` | 本机多副本试点。传本任务的 `project` 和 `device` 引用，`topic=owner` 查承载机维护人，`topic=builder` 查中继当前构建登记。返回来源、版本、观测秒、核验编号与值，`null` 保留未知。单份真实工作树和仅能登记构建的身份没有这个工具 |
| `inspect_registry` | 用项目引用查目标端当前全部副本登记、发布角色和可读标记。能看到尚未入图的副本。检查 `usage.status`、目标和版本，至多三条用法仅供参考。核对编号不能充当读版本的回执 |

**读多大。** [内核](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/query.rs)按对象编号遍历可见目录，名称检索可能查看许多行。前三个工具每页最多 64 个对象。`learn` 和三种 `recall` 授权可把返回的 `after` 传给原工具继续查，同名仍需核对。旧身份菜单不变。返回 `truncated: true` 时不能断定唯一或完整。关系遍历每次预算为扫描 2,048 项、输出 16 条关系，路径中段可以省略。16 是返回量，不限制为 16 跳。每个任务最多 128 次非结束调用。实读须另获 `read_copy` 或 `read_release` 授权。

**三个入口的差别。** [本机示例助手](../../scripts/resource_assistant.py)先取概览，程序按中文表达和已知名称挑选动作，必要时核对全名或登记，模型最多选九轮。模型不能随意调用上述全部工具。[开发页](../../ui/cognition/dialogs.js)的「查找概念」空输入只列概念，输入文字后先取最多 80 项混合结果再筛概念，可能遗漏后面的命中。内核另有按网分层、候选筛选、影响分析和模式发现能力。MCP 仅在独立知识权限下开放 `details`，不提供正文搜索、原始证据或向量搜索。

**哪些知识会留下。** 两份副本的隔离[资源任务](../../node-rs/examples/world/pilot/catalog.rs)初建时预置「设备」「版本库」等样本。网页助手只有查询和获准实读。外接助手分别取得 `maintain` 或 `builder` 后，能直接写对应的一条分工，单任务最多改一次。独立的 `learn` 可以多次组织知识。查到新副本时，[后台补录的内容](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/delivery/results.md#补录一个副本会同步增加抽象网成员吗)与[旧的双网整理试验](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#双网怎样按变化整理)分开看。

### 自主组织工具

所有者在独立本机认知工作区使用上述 `pilot grant` 和 `pilot mcp`。为前台签发 `learn`，为后任另签 `recall` 或带指定读取权的组合，不转交上一份授权。工具按[本机菜单](../../node-rs/examples/world/pilot/mcp.rs)动态列出。旧的网页助手、管理员和 `builder` 不会自动获得新权限。项目内原有完整拓扑读权能看到新对象的名称与边。Wiki 与属性需要额外授权，本机试点按整个项目授予，不能用于跨团队保密分区。

| 请求 | 如何使用 |
|---|---|
| 先查已有对象 | `resolve_name` 支持自定实体类型。`details(object)` 返回该对象说明、字段、定义、归属和冲突。`source: agent` 表明由助手整理。`unknown` 或 `conflict` 为真时保留未知。`explore` 可以用 `predicate` 限制自定义关系，和 `kind` 二选一 |
| 写入 | `write_knowledge(evidence,changes)` 给出短来源和理由。每批 1 至 32 项，可多次提交。`entity`、`group`、`concept` 用 `$` 开头的临时名，同批可跨项引用。旧对象只传本任务工具给的引用。整批通过才落库，旧引用与游标立即失效。用 `refs` 中的新引用读回 |
| 组织与修正 | `note` 留说明，`attribute` 留具体值，`define` 定义属性。`rename` 更正 AI 创建的对象名，省略 `aliases` 沿用原别名，传列表则替换。`relate` 表达同一张网内的自定义联系，`member` 表达自建集合成员，`concept_of` 由实体指向概念。`unlink`、`clear_note`、`clear_attribute` 撤回 AI 整理的对应内容。新概念的 `basis` 记录 2 至 32 个不同的实体引用，归属另写。见[归纳与归属](../architecture/resource-model.md#ai-自行组织的知识) |
| 核对 | `finish` 后由独立复核身份检查本次改动。用 `pilot log DIR TASK` 读 `entry.review.knowledge`。`paired` 核对两份日志，`current` 和 `superseded` 区分当前与后来的改动，`concepts` 是归纳依据。`missing_evidence` 保留为缺独立证据。复查用 `pilot review DIR TASK` |
| 可选 Pi | 对尚未核实的新概念，从管理员记录取得概念号。所有者执行 `pilot explain DIR TASK LOCAL_PORT MODEL CONCEPT_ID`，使用本机治理进程。只发名称、理由、样本总数及至多八个样本的名称、类型与当前归属状态。只可留下一条待查问题或等待。用 `pilot log` 看 `concept_notes`。不传任务全文，不执行资源操作，不自动连边。同版本已有结论可复用 |

终端运行[可复现实验](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/README.md#自主组织和条件读取)。[授权入口](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/kernel.rs)保留普通策略只读，只有[专用事务](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/knowledge.rs)允许写入。不能用通用工具更改业务登记、责任、授权、观测和回执。AI 整理的内容不能覆盖人工登记或移除。写入有效不代表判断已核实。

### 查看和演化工作区

- 在所有者终端用 `"$world" pilot log "$ws" TASK` 看两份日志和复核结果，`"$world" pilot receipt "$ws" REQUEST` 对原始回执。替换示例中的大写编号。任务编号与每次目标调用编号用途不同。进程突然消失时，下次 `serve`、`mcp` 或 `pilot drain "$ws"` 只收尾已失去进程锁的任务。若复核未存成，按任务执行 `pilot review "$ws" TASK`。
- 在**隔离库**里用 `pilot switch "$ws" 102` 改发布角色。用 `pilot turnover "$ws" 101` 模拟同一台设备换代，整机副本旧读取授权失效。用 `pilot add "$ws" COPY.json` 登记一个新的本机副本，文件只给 `name` 和规范的绝对目录 `path`。核对副本登记后后台只补证实的副本、项目与承载关系。新副本须另获授权。所有者重开页面可获得当前目录的新授权。
- 要试“如果「雾岛机」现在仍由运维团队维护，读取「雾岛展览」当前发布副本的 Git 版本”，用[隔离样本和本机助手](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/benchmark/grounding/README.md#本机验证)。终端所有者可用 `pilot checks "$ws" owner` 或 `pilot checks "$ws" builder` 找最近八次单关系核验，再按 `pilot log "$ws" TASK` 查原始轨迹和派发。核验后发生角色切换或构建登记换版，不能沿用旧决定。下一轮先换陌生项目，复测[缺证与默认例外](results.md#事实日志与局部核验)。
- 用 `pilot builder "$ws" yes`、`no` 或 `unknown` 更新独立的构建职责登记。缺证不清除关系。新依据优先复核最近未明修改，已确认分工发生变化则另记任务。同来源版本可排定同秒的先后，同版本矛盾保留争议。确有未核实的构建职责时，可在准备好 `pi/governance` 依赖后显式调用 `pilot explain "$ws" TASK LOCAL_PORT MODEL`，只让本机治理 Pi 选择补查来源。结论与[实际限制](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/README.md#后台复核能做什么)分开核对。
- 复建多副本隔离对照时参考[样本清单](../../scripts/resource_pilot.sh)，用 `pilot init NEW_WORKSPACE MANIFEST.json` 指定一个项目、一个承载设备、一个中继、一项共同依赖、2 至 32 个不同 Git 目录和唯一的发布角色。仅用独立副本，必须有独立的 `.git` 目录。清单中的共同依赖会登记给所有初始副本，需事先核实。不要用它指向生产路径。以 `pilot serve NEW_WORKSPACE 0` 启动。上述命令省略的可执行文件前缀均为 `"$world"`。

## 启动双网工作区

单独复查图时运行[双网回放](acceptance.md#双网工作区回放)，核对[全景与分层三维回放](results.md#全景与分层三维回放)和[本机治理的实测与未完成项](results.md#双网工作区与本机治理)。[本机宿主](../../node-rs/examples/cognition_world.rs)与[用户展示与交互页的开发版](../../ui/cognition/app.js)独立于已发布页面和旧 Pi 扩展。开发 Agent 只在本机运行，不需要设备引导凭据。

在已装好项目依赖及 Python 3.9 或更高版本的 macOS 上，可双击[预览.command](../../ui/cognition/预览.command)，先打开[全景](../frontend/figures/cognition-atlas-2026-12-20.jpg)。点「立体」看按登记分开的点群，再点「查看周围」，拖动核对两台渲染机的前后位置。详见[从全景进入局部](../frontend/resource-graph.md#从全景进入局部)。终端执行 `ui/cognition/预览.command --no-open` 时使用终端提示的工作区地址。图数据来自临时演示。也可按下列命令分别构建和运行。

```sh
node ui/cognition/build.mjs
cargo build --locked --manifest-path node-rs/Cargo.toml --example cognition_world
world="${CARGO_TARGET_DIR:-$PWD/node-rs/target}/debug/examples/cognition_world"
"$world" demo
node tests/check_cognition.cjs
"$world" serve 0
```

浏览器脚本会自行启动和关闭隔离的临时服务，手动预览可以跳过这一步。直接运行 `serve` 时，打开不带参数的回环地址进入东京机 21。若从预览脚本进入，可在全景查找「东京机 21」再点「查看周围」。切换直连和四跳，核对工作室官网、两份副本、页面服务和内容库。打开「属性」检查缺值，再从抽象网的「服务器」反查五台设备。回到东京机 21，预览移交、确认、查看记录、撤销。打开「分层管理」增加一个位置，确认列表仍只有一个对象。按 Ctrl+C 正常关闭后清理演示库。样例使用预先给定的工作室词表和登记，启动页面不调用模型。

在 `serve` 打印的地址末尾加下列参数，或在页面点「示例」。[操作说明](../frontend/resource-graph.md#按问题生成画面)和[本轮实测](results.md#双网映射与查询投影)区分三维层、二维概念、投影和已存事实。宿主启动时载入整份页面，修改前端后须重新构建并重启演示。

| 临时样本入口 | 核对重点 |
| --- | --- |
| `?view=atlas`、`?view=atlas&layout=sphere`、`?view=atlas&layout=layers` | 分别打开平面、完整球体、分层展开。选中素材库，拖到 40% 看[半球剖面](../frontend/resource-graph.md#从全景进入局部)，点「只看直连」核对服务、项目和设备 |
| `?view=studio` | 直接进入素材库的[局部透视模型](../frontend/figures/cognition-studio-devices-2026-12-22.jpg)，核对渲染服务所在的两台机器，隐藏某一层，再缩小返回全景 |
| `?view=mapping` 或 `?view=concept` | 立体物件与概念的映射，或抽象网上的反向定位 |
| `?view=patterns` | [发现共性](../frontend/resource-graph.md#从抽象网发现共性)。点「客户审片」与「素材库」之间的连线，推演忽略 #1005，再恢复原图 |
| `?example=impact&view=mapping` | 从东京机 21 回查官网，核对两条路径和未查全的范围 |
| `?example=dependencies` | 从财务对账往下找两台机器，试按设备重排 |
| `?example=shared&layout=flow` | 同一订单库由两个业务共用 |
| `?example=route&layout=flow` | 官网到东京机 21 的单向最短路径 |

本机资源任务和持久工作区也支持表中的三种全景地址。保留本次启动链接的片段，在 `#` 前加入全景参数。页面按本工作区的登记和权限打开，不载入工作室样本。不加参数启动资源任务时，仍先显示任务面板。按[本机资源任务入口](../frontend/resource-graph.md#本机资源任务入口)核对副本所在设备和读取目标。

### 新建可保留的工作区

```sh
world="${CARGO_TARGET_DIR:-$PWD/node-rs/target}/debug/examples/cognition_world"
parent="$(mktemp -d)"
workspace="$parent/world"
"$world" create "$workspace"
"$world" sample | "$world" ingest "$workspace"
printf '%s\n' '{"read":{"op":"search","term":"东京机","limit":8}}' | "$world" query "$workspace"
"$world" open "$workspace" 0
```

选择长期目录时将 `workspace` 换成自己控制的新目录。不要传入现有节点数据库。终端展示的完整链接带本次进程的临时访问凭据，私下打开，勿发给他人、勿写入验收记录。关闭后在同一目录重跑 `open` 取新链接。页面使用本机工作区的受信编辑身份，限改层级与对象位置，不能上传资料、配置模型或给设备下指令。页面修改立即落库。另一个进程改变图后，点击「同步内核」重新取当前版本。终端 `query` 为只读身份，不能用页面的引用或授权。

### 用本机模型整理

```sh
npm ci --ignore-scripts --prefix pi/governance
npm test --prefix pi/governance
# 由宿主指定本机兼容服务的端口及已装载模型标识
"$world" govern "$workspace" "$LOCAL_PORT" "$LOCAL_MODEL"
```

[Pi 治理进程](../../pi/governance/curate.mjs)通过回环地址 `127.0.0.1` 上的 `/v1/chat/completions` 取流式结构化回复。使用兼容 JSON Schema 的本机服务和本机模型，先核实服务不会转发资料。仓库不携带模型权重，不读取外部 API 密钥。生产资料需要独立授权。两段治理提示直接从[资源模型](../architecture/resource-model.md#内置治理-pi-基础提示词草案)加载。

新登记到达时可用 `"$world" cycle "$workspace" "$LOCAL_PORT" "$LOCAL_MODEL" < inventory.json` 顺序登记和整理。若后半段失败，前半段的有效登记已落库，修复模型服务后重跑 `govern`。一次输入为一个不超过 8 MiB 的 JSON 对象，字段与[样本生成器](../../node-rs/examples/world/fixture.rs)一致。来源序号递增，`observed` 与 `until` 用 Unix 秒。单个资产本次提供的属性清单替换其分类线索，读数明确为空时传 `null`。省略一项资产不表示它已下线。如有独立类别声明，用 `categories` 传递。[省略、替换与撤回](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#双网怎样按变化整理)含义不同。普通 `sample` 只提供字段线索，不能仅凭五个设备都有月费就把它们归为月租资源。模型不参与普通查询。

## 已确认的设计

- **目的。** 让个人、OPC、小团队和小企业换一个助手也能认清资源、选对对象、按授权办事。用户只提设想时，AI 仍要从底层设备、服务和副本查到执行条件。见[愿景](../product/vision.md)和[已确认的取舍](../product/roadmap.md#认知框架阶段小结)。
- **两张网。** 实体网允许分层、跨层直连和多重放置。抽象网先按一个平面组织概念。跨网用实体归属概念，允许多对多，继承字段定义，实际值各自维护。集合负责组织成员。用户展示与交互页的三维坐标不参与身份或授权。见[双网设计](https://github.com/jzg-lab/OntoBraid/blob/main/research/cognition-kernel.md#实体网与抽象网)。
- **抽象网演化。** [认知演化图](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#认知怎样生长和精简)是长期目标。演示已有两个预设概念，另可从原始关系[发现共性](#接手抽象网)。程序能汇总显式用途，治理 Pi 可受限解释。Wiki 提炼和精简仍待验证，FCA 暂缓。
- **按问题展开。** 首次看获准概览，保留独立对象和关键例外。已知对象直接沿线索走，必要时可深查。普通特征可以只作属性或说明。影响决策的概括要能下查依据，未知与冲突要保留。已发现风险和是否查全分别回答。见[探索尺度](../architecture/resource-model.md#外部-ai-探索资源的三个尺度)。
- **谁维护。** 前台助手有权直接改图，当前指令有关键歧义时才问用户。后台按任务对照改图日志、执行轨迹和独立事实，程序先核对，语义整理留给治理 Pi。日常缺项等新证据，不让用户维护审核队列。见[局部复核](../architecture/resource-model.md#任务结束后如何对照两份日志)。

## 工作从哪里接

[五块实施顺序](../product/roadmap.md#认知引擎实施顺序)中的程序部分已有样本。[选型依据](https://github.com/jzg-lab/OntoBraid/blob/main/research/references.md#认知内核的存储取舍)解释为什么从轻量本地实现起步。SQLite 主库配自研双向 CSR，A 默认在内存查，B 经 `checkpoint` 生成只读映射快照后启用。这里的 A、B 是索引方式，文档中承担管理职责的机器 A 是另一个概念。

| 要核对的问题 | 从哪里看 | 容易误解的边界 |
| --- | --- | --- |
| 事实在哪里，改图后怎样重开 | [主库与增量](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/storage.rs) · [快照](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/snapshot.rs) · [存储测试](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/tests.rs) | 主库是恢复依据。快照可以重建。切勿把内存索引、演示库或快照当作完整备份 |
| 一个对象如何跨层、跨网 | [类型与规则](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/model.rs) · [层级](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/levels.rs) · [局部投影](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/projection.rs) · [查询](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/query.rs) | `plane` 取本页投影，`explore` 逐步展开，`route` 查已知两端之间的最短路径。具体限制见[调用边界](https://github.com/jzg-lab/OntoBraid/blob/main/research/cognition-formalism.md#内核调用边界) |
| 全景、三维局部和查询投影怎样切换 | [分页](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/atlas.rs) · [点图](../../ui/cognition/network.js) · [布局](../../ui/cognition/layout.js) · [分层](../../ui/cognition/strata.js) · [局部模型](../../ui/cognition/space.js) · [切换](../../ui/cognition/canvas.js) · [投影](../../ui/cognition/projection.js) | `atlas` 给人按页看全景。助手从受限概览或指定对象起查。画面省略的关系仍需查证，位置变化不等于事实变化。见[回放](results.md#全景与分层三维回放) |
| 新助手能读写什么 | [JSON 入口](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/tool.rs) · [授权与提交](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/kernel.rs) | 本地接口是 `stamp`、`levels`、`atlas`、`project`、`read`、`map`、`patterns`、`patterns_without`、`preview`、`simulate`、`apply`。宿主绑定身份、时钟和任务。演示身份可写。[资源任务助手](#本机资源任务)用独立授权和专用工具 |
| 改错、漏改与重复回执 | [日志与复核](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/journal.rs) · [场景测试](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/scenarios.rs) | 已有按任务复核和有限规则的纠正。治理 Pi 的[提示词草案](../architecture/resource-model.md#内置治理-pi-基础提示词草案)与这里的开发交接提示词用途不同 |
| 怎样交给目标执行 | [副本预检](https://github.com/jzg-lab/OntoBraid/blob/0090095a4210c3e6af22c36f4016ad4aa1c08ece/src/cognition/handoff.rs) · [本机目标](../../node-rs/examples/world/pilot/target.rs) · [任务与复核](../../node-rs/examples/world/pilot/session.rs) | 本机私有管道已打通，跨机使用的[原有读取服务](../architecture/access.md#已登记项目的版本读取)仍需单独接入 |

## 接手抽象网

从[开发版双网工作区](#启动双网工作区)进入 `?view=patterns`，核对服务和项目两个视角。独立空库、增量计算、调用预算和预期计数见 [OntoBraid 回放](https://github.com/jzg-lab/OntoBraid/blob/main/bench/graph.md#接手抽象网)。

## 前台 Agent 只读接入

给助手签发本次需要的[只读工具](#接自选前台助手)，只提供用户问题、身份可见的对象和工具返回。对同名、撤权、查询截断和缺少证据分别检查。中断或未交付按失败记录。

### 准备两份独立登记

[合成样本、建库与三组对照](https://github.com/jzg-lab/OntoBraid/blob/main/bench/graph.md#准备两份独立登记)在 OntoBraid 维护。开发 Agent 从管理员端查日志和判据，前台不读取题库或其他任务的答案。

## 建议的下一次验证

**先验证能否留下有用的新知识。** 从[输出上限对照](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/growth/headroom-01/summary.json)和[读错例外](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/growth/comparison.md)选择失败样本，另备未见说法，换一个已获准的模型复查。用同一个工作区和不同任务身份，先添加一个新实例，再提供若干确有共性和几项例外的观察。由前台自己选择留下什么，允许不建概念。核对真实写入、更正、两份日志、后台复查、重启后的可见性以及另一位助手的任务结果。独立登记和实读回执仍由原来的服务负责。见[本机补录样本](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/delivery/results.md#补录一个副本会同步增加抽象网成员吗)。

**资源执行方面另行验证。**

用户问「这个项目的发布副本现在是什么版本，上次预览用了哪次提交，线上正在跑哪版？」先复核[本轮结果与边界](results.md#本机资源任务与新助手接手)。已有工具能实读本机副本的 HEAD。后两问需要独立的构建输入和运行采样，没有依据就明确说明。隔离样本的发布角色不代表线上部署。

1. 所有者指定新项目、独立副本、调用者、可用动作与期限。没有新增授权时用另一份合成登记。给未参与调试的新助手一套独立 Harness，通过 [stdio MCP](../../node-rs/examples/world/pilot/mcp.rs) 查图和读取，记录是否需要提示、实际调用和最终答复。
2. 先验证按角色选定和点名固定、同一提交、撤权、换代、不应执行的请求。另用独立的写入授权，移交维护方或故意写错职责。改变独立登记后，核对两份日志和下一位获准助手的答案。不要把上一个助手的旧会话交给它。
3. 按[原判据](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/benchmark/README.md#修改前后怎么比)在[独立实验区](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/README.md)另存新批次。正确交付、错读、漏读、保留未知和中断分开记。先看任务完成和实际目标，再看成本。按[验收标准](acceptance.md#资源管理试点验收)注明仍未覆盖的权限和来源。生产中枢、异机服务、常驻治理和正式页面需另行验证。

## 新窗口提示词

以下交给开发 Agent。前台助手只看本次用户问题、获准工具和实际返回。

```text
请在 ClusterPilot 接手本机资源任务 MVP。通用内核和实验在 OntoBraid，先核对 node-rs/Cargo.toml 的固定版本。用户已指定本项目主工作树作为第一份真实项目。线上已有登记，开发版独立运行。先看 git status、AGENTS.md、README.md、docs/delivery/cognition-handoff.md 的「查看真实工作树」和「本机资源任务」、docs/experiments/self-project/README.md 及 docs/delivery/acceptance.md 的「资源管理试点验收」。保留并行窗口改动，先检查内核、示例、前端和验收样本是否齐全。

先运行 python3 -B docs/experiments/self-project/audit.py，再按交接复建本机入口。已能从获准 Git 副本真实读版本、按回执交付、用独立身份改图、按两份日志和当前登记复核并让新会话接手。带模型入口是受限中文助手。对照自由调用的已有失败，别把工具完成计作用户已得到答复。中断记失败，不自动重发或补答。

按 docs/product/roadmap.md 的「自主组织与检索实验」和 docs/delivery/acceptance.md 的「自主组织与新助手接手」继续。先读本页「自主组织工具」和 docs/delivery/results.md 中的「自主组织和条件读取」。前台已能独立写入，后台按任务复核。下一步验证后任怎样区分有权限、条件成立和缺依据，尤其是撤销、同名和例外。不要预设分类答案。单例补录、已有概念复用、多实例归纳分开测试。语义搜索和查询预算后续另测。不要把答案、核对脚本、整张图、所有者的命令行或凭据交给被测助手。结果和失败单独归档，先核对准确性和实际交付，再看工具数、耗时与 Token。

没有外部 Harness 或新项目授权时先做隔离样本，记录未测条件。不要使用真实设备、部署、借用管理 Pi 或引导凭据。新增难题和复测按 docs/experiments/README.md 指引，在 OntoBraid 的实验区单独归档。
```
