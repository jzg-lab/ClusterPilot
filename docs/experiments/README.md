# ClusterPilot 怎样使用 OntoBraid

给接手资源管理层的开发 Agent。用户要求核对发布副本时，ClusterPilot 先用 OntoBraid 查项目、登记和依据，再按本次授权向目标核验，最后交付实际回执。引擎在宿主进程内运行。产品启动不需要另装引擎服务、实验题库或模型。

## 改动放在哪里

| 要做什么 | 唯一维护位置 |
| --- | --- |
| 改存储、双网、查询、权限、日志、核验和治理算法 | [OntoBraid 内核](https://github.com/jzg-lab/OntoBraid/tree/main/src/cognition)。[节点清单](../../node-rs/Cargo.toml)启用 `resources`，[节点入口](../../node-rs/src/lib.rs)沿用现有导出，[Web](../../web-rs/Cargo.toml)经节点使用同一内核 |
| 改本机工作区、二维或三维图形、交互和打包 | 本仓库维护[可视化入口](../../ui/cognition/app.js)、[页面构建](../../ui/cognition/build.mjs)、[本机服务](../../node-rs/examples/world/server.rs)、[产品样本](../../node-rs/examples/world/fixture.rs)和[工作区归档](../../scripts/package_workspace.sh)。[本机使用说明](../delivery/cognition-handoff.md#本机工作区成品) |
| 改设备、项目、凭据、用户展示与交互页、执行或回执 | 本仓库的 [设备清单](../../node-rs/src/service_inventory/records.rs)、[产品服务](../../node-rs/src/bin/clusterpilot-services.rs)、[前台工具](../../node-rs/examples/world/pilot/mcp.rs)、[页面会话](../../ui/cognition/view.js)和[两份日志的复核](../architecture/resource-model.md#任务结束后如何对照两份日志)。[治理 Pi](../../pi/governance/curate.mjs)读取本产品的两段提示词 |
| 查产品验收和现场问题 | [首个真实项目](self-project/README.md)、[限期自检](self-project/README.md#四台服务器的限期自检)、[清单迁移](self-project/README.md#服务清单与认知网络分离)、[条件读取](growth/comparison.md)和[接入结果](../delivery/results.md#接入独立引擎)。历史快照里的旧路径保留原样 |
| 设计实验、查看题面、判据、失败轨迹、模型及成绩 | [OntoBraid Bench](https://github.com/jzg-lab/OntoBraid/blob/main/bench/README.md) · [历史版本与查漏方法](https://github.com/jzg-lab/OntoBraid/blob/main/bench/editions/README.md) · [研究资料](https://github.com/jzg-lab/OntoBraid/blob/main/research/README.md)。只在独立仓库开实验室。[两边各自启动](../frontend/resource-graph.md#产品页面与实验室的边界)。题面、答案与管理凭据不得进入被测助手上下文 |

## 核对实际版本

ClusterPilot 构建时将 [固定版本的内核](https://github.com/jzg-lab/OntoBraid/tree/0090095a4210c3e6af22c36f4016ad4aa1c08ece)编入程序。这份[上游导出](https://github.com/jzg-lab/OntoBraid/blob/main/docs/embedding.md)只有 `src/`、清单和锁文件。首次从源码构建需访问 GitHub 和依赖源，或预先准备缓存。只改前端时，安装本仓库的 npm 依赖即可构建页面。成品启动不依赖源码仓库、Cargo、实验室或其他引擎进程。

从根目录核对 [Cargo.toml](../../node-rs/Cargo.toml)、[节点锁文件](../../node-rs/Cargo.lock)和 [Web 锁文件](../../web-rs/Cargo.lock)。两条依赖树应各自解析到同一份 `ontobraid`。浏览器验收使用项目安装的 Playwright 与本机 Chrome。

```sh
cargo tree --locked --manifest-path node-rs/Cargo.toml -i ontobraid
cargo tree --locked --manifest-path web-rs/Cargo.toml -i ontobraid
cargo test --locked --manifest-path node-rs/Cargo.toml --all-features --all-targets
cargo test --locked --manifest-path web-rs/Cargo.toml --all-targets
python3 -B docs/experiments/self-project/audit.py
python3 -B scripts/check_docs.py
```

需要复查页面和前台任务时，按[双网工作区回放](../delivery/acceptance.md#双网工作区回放)对照服务登记、实读、撤权、重开和回执。首次成功构建后可用 `CARGO_NET_OFFLINE=true` 验证相同目标。目标平台改变时先补齐对应依赖。

## 怎样升级

1. 先在 OntoBraid 修改并验证，上游按[导出步骤](https://github.com/jzg-lab/OntoBraid/blob/main/docs/embedding.md)保存经过测试的源码版本。发布新版本不会改变这里的行为。
2. 将 `node-rs/Cargo.toml` 中 `ontobraid` 的 `rev` 改成新源码的完整提交号。用下列命令重算锁文件，检查改动范围。不要直接改缓存、依赖相邻目录或跟随浮动分支。
3. 复跑上节命令及浏览器验收。把版本与回执记入[产品结果](../delivery/results.md#接入独立引擎)，量表和逐次轨迹放在上游。发布和真实设备访问取决于另外的授权。回退时一起恢复清单和两份锁文件，先在副本上验证数据格式。

```sh
cargo tree --manifest-path node-rs/Cargo.toml -i ontobraid
cargo tree --manifest-path web-rs/Cargo.toml -i ontobraid
git diff -- node-rs/Cargo.toml node-rs/Cargo.lock web-rs/Cargo.lock
```
