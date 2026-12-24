# 前端任务书 · 从三维物件看懂和修正资源关系

给接手**用户展示与交互页**的前端开发 Agent。需要验证真实的本机 Git 读取时，从[资源任务入口](#本机资源任务入口)开始。用户点官网预览问「香港也和官网连着，它存了我的代码吗？这张图画错了我能改吗？」先用[双网工作区](../delivery/cognition-handoff.md#启动双网工作区)从全景查到局部、关系方向和依据。要验证微缩工作室里修正关系和模拟读取的交互，另看[离线原型](#先从一件作品看清一组关系)。

**资源知识与执行日志分开展示。** 资源图按层展示实体、集合和已核实的持续联系，沿归属可查抽象概念的定义。画「工作室拥有家庭机 01」，购买和转让动作只在日志中查看。确认转让生效后撤下旧归属。q1、q2、q3 这样的单次执行也只在日志中展示，可从项目或设备详情进入执行历史查看。

先读[开发约定](../../AGENTS.md)、[三层协作](../architecture/system.md#三层协作与两个入口)和[关系治理](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#一次修正怎样完成)。**确认的方向**是人和 AI 按权限使用同一张资源关系网。本机任务明确标出隔离登记、真实读取和缺少的证据。下文的本机工作区与模拟样本不连接生产设备。正式站从[现实空间](current-page.md#快速上手)进入，用[线上接口](frontend-architecture.md#域名首页和设备管理)核对项目登记、设备目录、[服务清单](current-page.md#已授权设备自检)和获准的容量读取。

**离线原型。** 微缩工作室在独立入口并行开发，先[核对版本](implementation.md)。缺少工作室素材时，可用下图和[样本说明](data-model.md#五种视角的样本)核对五种视角的设计。记录时把已测与待接入的交互分开。

**双网工作区。** [本机开发页](../../ui/cognition/app.js)用 `atlas` 打开[全景](#从全景进入局部)，用 `project` 读取周围关系，用 `map` 取得[按问题组织的画面](#按问题生成画面)。离线工作室仍独立运行。两个入口都没有接入正式设备。

选择东京机 21，从直连扩大到 2、4、8 或 16 跳。拖动旋转、Shift 加拖动平移、滚轮缩放。键盘聚焦画布后用方向键、加减键和 Home。图层面板能临时显隐、调层距和标注。只有「分层管理」保存后才改变共享层级或放置记录。跨层重复放置沿用同一身份，清单只计一次。点线或关系旁的书本查方向、版本和依据。进入「记录」才拉取工作区近期修改及整理记录。

打开[双网映射](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-mapping-2026-12-20.jpg)，虚线随所选实体连接到获准的概念卡片。读数来自该实例，定义来自概念，缺账单的月费显示为待核对。点概念进入[二维抽象网](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-abstract-2026-12-20.jpg)，沿实例归属回到设备。无 WebGL 时保留可缩放的点图，查询可切换路径图和清单，仍能通过「关系」查看概念和原始依据。展示和写入范围由[本机适配器](../../node-rs/examples/world/server.rs)控制。

**助手入口。** 无第三层助手也能浏览、核验和编辑。在本机资源任务里可显式启用一个只读前台助手。拥有独立写权的[前台助手](../architecture/system.md#前台助手如何直接修改认知)另从终端接入。治理 Pi 在后台协助核验，不接管前台任务。

## 开发版测试实验室入口

开发者问「这次改动让哪些题变好，又在哪些题上做错了事？」默认只开工作区。确认独立仓库可信后，用 `CLUSTERPILOT_BRAIN_ROOT` 指定其绝对路径，从[本机开发版启动器](../delivery/cognition-handoff.md#在-mac-上试用)进入，点[右上角的测试实验室](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-lab-entry.png)。同一标签页进入独立的只读后台，按题查看每轮结果、筛选关键异常或[对比两批](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-lab-compare.png)。点「返回工作区」重新读取当前工作区。正在执行资源任务或保存修改时，入口暂时不可用。实验室不执行任务，也不发起测试。

[启动程序](../../scripts/cognition_dev.py)仅在显式指定路径时执行[独立仓库的启动程序](https://github.com/jzg-lab/OntoBraid/blob/main/bench/lab.py)，让本机实验管理员在独立端口建立会话。此入口与 Studio 使用[同一份批次索引](https://github.com/jzg-lab/OntoBraid/blob/main/bench/README.md)，包含早期实验和接回宿主后的对照。[工作区](../../ui/cognition/app.js)仅在当前浏览记录里保存该端口，普通地址另开时隐藏入口。管理员身份由[实验室服务](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/benchmark/README.md#管理员怎么查看)逐次核对。题目、答案、实验记录和会话凭据都不进入工作区页面包、`/rpc` 或助手工具。正式用户展示与交互页没有这个入口。

## 本机资源任务入口

用户想看本机真实工作树时，打开[查看本项目](../delivery/cognition-handoff.md#查看真实工作树)。[本机用户展示与交互页](../experiments/self-project/first/board.jpg)标出「本机真实项目」。点「在图中查看」进入[实体网](../experiments/self-project/first/graph.jpg)，点「读取本机版本」取得指定工作树的回执。AI 备注只供查证。[后台复核](../experiments/self-project/first/review.jpg)将两份日志的对应情况和缺少独立证据的数量分开显示。下表专用于两份隔离副本。

用户问「当前发布的是哪份代码，它依赖 SQLite 吗？」按[本机资源任务](../delivery/cognition-handoff.md#本机资源任务)启动。开发版用户展示与交互页通过[本机回环接口](../../node-rs/examples/world/pilot/page.rs)读取持久工作区。目标子进程从独立登记指定的 Git 目录读版本，页面不接收目录、终端命令或授权文件。

| 用户动作 | 页面应当呈现的结果 |
| --- | --- |
| 从「资源任务」点「在图中查看」 | 从设备向上找副本。点副本下的机器名核对「位于」的登记依据。纯中继不会据此成为副本所在设备。可切到[立体全景](#从全景进入局部)，再点「返回上个对象」回到同一项目 |
| 点副本名，再点「选中这份副本」 | [返回时预选该份](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/figures/graph.png)。点选、拖动、切换到全景、抽象或查询视图都不触发 Git 读取。未获准版本读取的副本显示「仅登记」 |
| 选「跟随当前发布角色」或「只读 副本 B」，点「核对依赖并读版本」 | 跟随角色在实际读取时核对。点名不改选。结果给出实际副本、分支、提交、采样时间和编号。优先展示经本次副本的路径。若只有项目路径，明确标出本次副本的[依赖仍未证实](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/runs/journey-02/new-release.json) |
| 启用本机模型后点「问本机助手」 | [每次确认本次权限和问题](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/figures/ask.png)，默认仅查关系。可另选一项只读动作，再点「交给本机助手」。完成时在[结果与依据](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/figures/delivery.png)区分本机助手的答复与目标回执。无交付只展示实际动作，不代答 |
| 选「变更维护方」并确认 | 直接保存本机分工。查[维护移交](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/runs/journey-02/transfer.json)的前后差异，不会向设备发指令。再看[下一位助手的查询](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/runs/journey-02/successor.json)。终端另一位前台写入的错误也能沿任务看到[后台更正](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/figures/correction.png) |
| 点「核对副本登记」或「同步记录」 | 前者按当前登记发起一次核对，后台可[补入漏记的副本](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/figures/added.png)，无权读版本时按钮不可用。后者只刷新任务记录，不重复执行。重新打开同一工作区仍可查历史 |

**验收要看同一任务。** 选中「最近任务」的一项，分别核对「结果与依据」「执行轨迹」和「后台复核」。任务编号关联两份日志，目标请求编号关联一次读取。终端助手的「工具已完成」不能当作已将文字答复交给用户。核对移动宽度下的[三份副本反查](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/experiments/pilot/figures/mobile-three.png)，编号、路径和切换操作都应可读。入口代码在 [pilot.js](../../ui/cognition/pilot.js)，从仓库根目录按[复验命令](../delivery/results.md#本机资源任务与新助手接手)构建后运行 `node tests/check_cognition.cjs`。

## 从全景进入局部

用户想知道「哪些项目在用同一套素材，数据落在哪台机器」。先看点群，再顺着所选对象的几条线看层级和依据。开发版的每个视角都从当前主体获准的登记绘制，切换相机不会写入内核。

![双网工作区中的平面点群与同页关系](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-atlas-2026-12-20.jpg)

1. **先找对象。** 在[点图](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/ui/cognition/network.js)里平移或缩放，悬停预览直连，点选后在侧栏核对邻居。点群颜色帮助分辨区域，点径随连接数和视角变化。相邻、同色和大小都不能证明隶属或重要性。名称争用位置时先保留所选项、路径和主要节点。[放大](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-atlas-zoom-2026-12-20.jpg)会补出周围名称。密集的跨群连线可以共用中段，放大或点「展开跨群连线」会分开。高亮线单独绘制。
2. **看上下游。** 点「立体」，用滑杆把[完整球体](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-atlas-sphere-2026-12-22.jpg)打开到[半球剖面](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-atlas-cutaway-2026-12-22.jpg)，再[分层展开](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-atlas-spatial-2026-12-22.jpg)。三处文字都可以点，拖动滑杆随时接手。拖动画布旋转，Shift 加拖动平移。放大后展开会保持所选点的位置。「只看直连」让素材库和邻居一起入画。点选项目或主机，在侧栏核对关系方向和依据。
3. **近看实物。** 双击、点「查看周围」或对准点继续放大到约 5.5 倍，进入两跳局部。实体用[透视模型](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-studio-2026-12-20.jpg)，概念进入二维抽象网。拖动或点「旋转 45°」能看到[同一层的前后排](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-studio-orbit-2026-12-20.jpg)。点线查原关系，缩小至 55% 以下返回上一级点图。查询投影保留问题起点，需用「退出投影」返回。
4. **区分缺失和省略。** [全景接口](https://github.com/jzg-lab/OntoBraid/blob/main/research/cognition-formalism.md#内核调用边界)按身份分页，超过上限会提示「部分连接」。外圈标记发现了跨页连接，右侧可点「跨页查看」。点图的连线只表达双方关系。多方共同条件在关系详情或清单中一起核对。任何范围的空白都不能证明业务无依赖。

![剖面中从外向内找到设备、服务、数据和项目，虚线标出球外的抽象网](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-atlas-cutaway-2026-12-22.jpg)

**怎样读球面。** 工作室的实体从外向内依次是硬件与设备、软件与服务、数据与副本、业务与项目。集合在球体和剖面中靠近球心，展开后回到登记位置。抽象网悬在球外，用虚线和菱形标出，展开后位于最上方。内层只用淡白轮廓提示，颜色跟随点群。疏密由登记数量和投影视角决定。没有为配合画面增删节点、建立集合或改写归属。

**怎样展开。** [球面投影](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/ui/cognition/orbit.js)复用同一批点和连线。前 40% 从球面开一个逐渐扩大的口，保留的曲面到达半球后直接展平。后 60% 拉开各层，外侧实体落在底部。[层序与轮廓](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/ui/cognition/strata.js)按登记深度合并同高层。额外放置用空心轮廓表示，同一身份只计一次。未分层对象单列。可用登记高度少于两种或超过八种时，页面显示「自由布局」并隐藏滑杆，此时纵深只用于分散重叠的点。

**从机器往上读。** 实体网的三维局部有直接位置登记时，默认打开「图层 → 按设备对齐」。从底部机器沿同色托盘往上看，资源名下方列出机器名。悬停机器或用键盘聚焦，查看当前范围内的同机资源。点资源名切换对象，点下方机器名核对这条部署的登记来源。关闭「按设备对齐」可回到[原来的前后排布局](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-studio-motion-2026-12-20.gif)。

![从底部四台机器向上核对服务和数据的部署位置](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-studio-devices-2026-12-22.jpg)

[设备布局](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/ui/cognition/deployment.js)只采用当前模型范围内指向设备的 `hosted_on` 记录。工作室中渲染服务横跨渲染机 A、B，镜头索引只在 B。多机资源保留一个身份。跨越无关设备或与同层资源重叠时另放托盘，按名称和原始连线核对。没有直接位置的项目保留中性托盘。依赖、包含副本和同色都不能证明部署。全景的颜色区分点群，查询投影另有分组选项。

**画面开销。** [场景切换](../../ui/cognition/canvas.js)默认在 16 个位置、36 条双方连线以内展示模型，超出时先显示点图。点「局部模型」后，每组保留所选位置，另放最多 11 个位置，可前后翻组。每组最多画 36 条线，多方共同条件保留全部参与者或整体省略。侧栏的直接关系和查询对象每次显示 20 条，清单仍可查本次返回的全部对象。当前阈值用于本机开发版，未当作生产容量承诺。

[位置计算](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/ui/cognition/layout.js)只使用编号、锚点标记和连接端点。达到 96 个对象时优先在短时 Worker 中排布，完成或离开后结束。画布最多约 420 万像素，按交互、内容变化和尺寸变化重画。重复的机箱部件合并绘制，离开模型时释放几何体、材质、纹理和渲染上下文。实测及局限见[全景和局部模型回放](../delivery/results.md#全景与分层三维回放)。

**设计参考。** 参考 [Obsidian Graph view](https://obsidian.md/help/plugins/graph) 的全局与局部浏览、[GraphMaps](https://arxiv.org/abs/1506.06745) 的多尺度阅读，以及 [Sigma.js](https://www.sigmajs.org/) 的大图交互。页面使用项目已有的三维组件和单张二维画布，自行处理按登记分层、按问题突出路径和跨页说明。

## 从抽象网发现共性

用户问「订单库和素材库迁移前，有没有相同的事要核对？」在[本机工作区](../delivery/cognition-handoff.md#接手抽象网)点「抽象网 → 发现共性」，或直接打开演示的 `?view=patterns`。从未建立概念的工作区也能进入。中枢按当前身份沿具体实体的直接关系比较，右上角「已存概念」回到正式定义和已登记的成员。

![两个库各有两个不同项目直接依赖，右侧列出另一种服务共用结构](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-patterns-2026-12-21.jpg)

1. **并排核对参与者。** 每行中间是一个库，两侧是使用者。箭头按原始方向画。切换到「多个服务直接依赖同一个数据库」，核对同一个素材库在两种结构中各出现一次。项目、服务和副本分别计数。
2. **问一条线有没有影响。** 点客户审片到素材库的连线查原始登记，再选「推演忽略这条关系」。[灰色虚线](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-patterns-without-2026-12-21.jpg)只在这次推演中排除。项目共用条件剩下一个符合的库，服务共用仍有两个。点「恢复原图」可立即比较。整个过程不写图，不调用模型。
3. **核对实际影响。** 点素材库看三维局部。选「查素材库的使用方」沿当前有效登记再查多跳。客户审片还可能经过副本依赖它。仅凭共用情况无法判断能否切换、停机是否安全。
4. **看清范围。** 「工作室样本」固定比较 18 个实体。「当前对象附近」用当前深度取中心，再看各中心的一跳邻居。「登记实体」[每批最多 128 个中心](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-patterns-dense-2026-12-21.jpg)，上一批和下一批独立计算。邻居可以在批次外，分在不同批次的两个中心不会自动合计。要一起比较，按编号[指定中心](../delivery/cognition-handoff.md#接手抽象网)。每种结构最多取 6 例，画面每组显示 2 例，每例最多画 4 条线。[窄屏](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-patterns-390-2026-12-21.jpg)可纵向滚动。检查右侧「查看读取范围」的重查、复用和返回数量。

开发 Agent 从[页面取数与对照](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/ui/cognition/patterns.js)和[调用边界](https://github.com/jzg-lab/OntoBraid/blob/main/research/cognition-formalism.md#内核调用边界)核对。未查完的中心只给数量下限，省略部分例子也会提示。同步版本后重查，退出旧推演。复验见[局部图模式与使用统计回放](../delivery/results.md#局部图模式与使用统计回放)。

## 先从一件作品看清一组关系

![现有离线原型中的官网作品、参与设备和构建助手](figures/atelier-projects-2026-12-14.jpg)

上图是起点。保留暖白地球、微缩工作室、屏幕上的作品和五种视角。下面是这次应能从物件追到的**局部关系**。每条线上的动词都要能回答「它们到底是什么关系」。用户不必先读懂整张图。

```mermaid
flowchart LR
  subgraph K["长期资源知识"]
    P["官网项目"] -->|登记的代码副本| W["小银盒"]
    P -->|登记的只读副本| L["随行 MacBook"]
    H["香港 B"]
    C["东京 C"]
  end
  subgraph Lg["执行日志 · 单独查询"]
    Q1["q1 · 版本读取"] --> Q2["q2 · 构建预览"] --> Q3["q3 · 测试预览"]
    Q2 -->|输入版本 6b037ad| V["代码版本"]
    Q2 -->|产出| A["预览 a1"]
    Q3 -->|测试| A
    W -.->|发起 q2| Q2
    H -.->|中继 q2| Q2
    C -.->|执行 q2| Q2
  end
```

**最容易画错的地方。** 现有样本 `world-data.js` 中，香港的 `copies.website` 是转发角色说明，`projects.website.devices` 表示该项目的执行参与设备。它们不能当作「保存源码副本」的证明。随行 MacBook 有只读副本，却没有参与 q2。服务器 01 是模型槽位。q2 的中继与执行事实留在日志，不会因此变成资源本体里的长期关系。

## 按问题生成画面

**本机开发版已接入结构化查询。** 用户点「示例」选「财务对账用哪些机器」，再点东京数据库主机，从「从此查询」选「停机会影响谁」。两次查询共用[同一张网](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#同一张网按问题投影)。[示例](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/src/fixture.rs)只给出问题、起点和必要的终点，答案从当前登记读取。「示例」仅在临时演示出现。自有工作区从具体对象发起。助手的自然语言入口和与离线工作室的五种视角联动仍待接入。

![东京机 21 的停机影响与两个概念的映射](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-projection-2026-12-20.jpg)

| 用户想核对的事 | 如何操作和判读 |
| --- | --- |
| 为什么可能影响官网 | [查询投影](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/ui/cognition/projection.js)保持问题起点。选择目标或切换路径，高亮随之更新。橙色为当前路径，灰色为其他查询联系，箭头保留原事实方向。点中间对象核对属性不会换掉问题。点「退出投影」回到查询前的对象 |
| 哪些机器承载[财务对账](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-finance-2026-12-20.jpg) | 三维视图可按登记层、相距跳数或部署设备分组。只有存在直接部署登记才归到具体设备下。切换[路径图](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-paths-2026-12-20.jpg)或清单仍用这批结果。附加概念卡片单独读取，不增加查询命中数 |
| 哪些项目[共用订单库](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-shared-2026-12-20.jpg) | 以资源或项目起查，按不同项目身份归并。看路径上的箭头和动词，区分谁依赖谁。同一业务经多条路径到达仍只算一个项目 |
| 同机两份副本怎么查 | 选官网为起点，在问题菜单用「自定义路径」依次选「包含副本」「部署在」。可逐步选正反向并重复整组规则。用「两点如何相连」只沿一个方向查最短路径。缺口保留，省略中间段时不画虚构直连 |
| 哪些设备在预算内 | 选概念后点「筛选实例」，按定义的单位比较。[符合、明确不符与待核对](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/docs/frontend/figures/cognition-filter-2026-12-20.jpg)分别计数。界面一次用一个条件，最多核对本次可见的 128 个不同实例，截断时保留部分结果提示 |

[三维场景](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/ui/cognition/space.js)的局部和查询共用[按密度切换的规则](#从全景进入局部)。[路径图](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/ui/cognition/diagram.js)超过 42 个对象或 64 条连线时改画点图，仍可用「只看路径」突出当前路径。切换清单由人决定。自定义路径分批读取，首批最多 128 条关系，有游标时可继续到展示上限。更大范围从中间对象另查。侧栏按[有界路径选择](https://github.com/jzg-lab/OntoBraid/blob/c49132e5669d92feaa1f15e6406a635617abd5dd/studio/ui/cognition/paths.js)展示代表路径。切换画面不改变登记或版本。实测见[查询投影回放](../delivery/results.md#双网映射与查询投影)。

**首版按[三个尺度](../architecture/resource-model.md#外部-ai-探索资源的三个尺度)组织探索。** 从全局看业务、能力与资源概貌，选中项目看局部依赖，点开设备查具体动作、限制与依据。用户已选中设备时直接从该对象展开，不强制搜索或返回全局。搜索可帮助找到入口。列表和三维画面共用同一批授权结果，三维坐标只决定物件摆放，不能证明依赖关系。

**交互验收示例。** 选中东京机问「关掉它会影响什么？」保持选中机身和返回位置，突出已核实的受影响业务。点一项能顺着依赖找到依据与核对时间。另列「还不能确认」及原因，不能用空画面暗示安全。搜索结果只把人带到候选项。选中同一对象后，沿用同一套[影响核验](../architecture/resource-model.md#从已知对象核对停机影响)。助手接收经允许传递的引用后用自己的身份重查。换机或撤权时清掉旧结论，不自动选中同名设备。全程只读。

**后续接入正式用户展示与交互页时**，沿用下面的分工。

1. **选择问题。** 点选对象和关系即可发起查询。有助手时可用自然语言提出相同请求。两种入口都组合受限的只读规则。无需模型也能沿关系探索。
2. **取得投影。** 中枢按调用者权限返回可见对象、联系、分组、依据引用和缺口。AI 和前端都使用这些结果。页面不下载完整私图再隐藏节点，也不接受 AI 提供的可执行脚本。
3. **自动绘制。** 让通用布局代码从焦点和关系计算位置。可按业务分层、按设备聚合或换成列表。按身份复用物件，跨组出现的同一订单库只计一份。反查时保留原始动词，例如「财务对账依赖订单库」。窄屏和环状依赖可用可展开的路径列表。
4. **保留上下文。** 切换时保留仍可见的选中对象，可沿线核对依据。拖动、折叠或调层只改画面。修改共享归属、请求真实操作分别走下文的修正和授权流程。未查全时标明「影响尚未核实」，不能显示「可以安全关机」。

**观察项，待定。** 记录用户是否反复提出同一问题，再评估保存与复用视图。当前无需制作视图库或专用编辑器。

## 一份关系如何映射到画面

| 核心数据 | 在场景中看见什么 | 点开后能核对什么 |
| --- | --- | --- |
| 有身份的对象，如设备、服务、项目、产物 | 设备模型、服务入口、作品或文件。未知类型用名称和通用图标 | 名称、用途、所在关系、获准的动作。用 [3W1H](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#从-3w1h-设计第二层)检查信息是否够用 |
| 实体网中的集合 | 收起时显示「海外服务器」及负责团队。东京机 21 单独移交，折叠后仍提示这项例外。未分组的 Mac 直接可见 | 展开看获准成员，重叠集合中的同一设备保持同一身份。未查全时标明范围 |
| 抽象网中的概念 | 选中东京机，看见它属于「服务器」和「月租资源」 | 点「每月运行成本」分开核对字段定义和这台机器的账单。缺值显示未知 |
| 经治理的持续关系 | 二方联系可直接写「官网代码副本登记在小银盒」。多方共同条件可选中整组，有一处文字说明 | 按角色查看适用条件、更新时间和依据。不能把共同条件拆成互相独立的连线，不能把团队职责画成每个人都获准操作 |
| 执行日志入口 | 项目或设备详情提供「查看执行历史」，时间线显示 q1、q2、q3。地图回放单独表现某次路径 | 按权限查询日志编号、参与角色、输入、输出、时间和回执。日志不被转换成资源网中的单次关系 |
| 路径观察、服务观察、项目登记 | 地图回放表现当时的传输方向。工作室只突出本次分工。资源视角标明采样时间 | 历史中继、当前可达、登记副本分别查询。当前证据不足就写「尚未确认」 |
| 推断、人的定义、可核实的观察 | 推断标明未核实，已生效的分工显示当前结果，冲突标「待核对」 | 可查依据和主动纠正。只在需要人决定时给出问题或建议。过期或矛盾不能只用颜色表达 |
| 本次获准的动作与回执 | 在目标物件旁显示可做的下一步。执行中、受阻、结果未知分别说明 | 看具体目标、输入、权限和影响。操作后沿原编号找结果，缺少证据不承诺成功 |
| 布置、别名、镜头、过滤条件 | 可拖动模型、换视角或调整排序 | 只更新个人展示。移动设备模型不会迁移副本，删除一条说明不会停止服务 |

**让人看清 Where。** 地球能指明东京在哪里。选中官网项目时，看见它登记了哪些设备、服务和副本。若问题是某次预览由谁构建，再打开 q2 的执行日志查看输入、参与者和产物。只展开与当前问题有关的信息。

**资源图、日志时间线和路径回放是不同视图。** 地理看地点与当前或历史路径，资源看设备、项目、服务和依赖，组织看归属，项目看副本与作品。执行日志时间线查看 q1、q2、q3。选中香港 B 的资源身份不会把 q2 的中继日志变成它与官网项目的长期关系。各视图可以带着当前项目或设备上下文互相打开。

## 三段连续操作

### 先认识

1. 从官网项目详情查看登记的代码副本和相关服务。若要了解预览 a1 怎样生成，打开执行历史中的 q2 日志。日志详情说明东京 C 执行、香港 B 中继、小银盒发起。
2. 在日志详情里核对 q2 的输入版本和产物，再查看 q1 的版本记录。两个版本不同不能说明先后，也不能证明两者之间的文件交接。
3. 点「现在能关香港吗」。过去转发过 q2 不能证明当前依赖，缺当前路径、替代或其他任务证据就给出待核对项。预演期间不发出停机请求。

### 在关系上修正认知

**前台助手已改完时，先显示结果。** 以[东京机 21](https://github.com/jzg-lab/OntoBraid/blob/main/research/cognition-kernel.md#东京机-21-单独移交)为例。用户说「以后由我维护」，获准的助手保存后，设备显示本人维护，团队视角保留其余分工。用户可直接指出「我说的是另一台」。已生效的普通修改无需再点一次同意。若有两台同名设备，前台助手可先请用户在图上点选。

**按需看过程。** 用户点「谁改了这里」时，从[认知网络操作日志](../architecture/resource-model.md#任务结束后如何对照两份日志)展示改动人、时间和前后差异。点「当时做了什么」时，按权限展开相关查询、调用与回执。后台后来纠正过就显示新结果，可追溯先后变化。日常不把两份日志或全部未知项铺在首页。

模拟一次误判「香港 B 保存了官网源码」。q2 只证明香港中继了这次请求，副本要另查登记。第一轮模拟程序先查证、必要时由治理 Pi 处理分歧，用户只看整理后的结果，未核实的存放位置保留未知。第二轮由有权用户主动点开有误的解释，按下表验证纠正与撤回。两轮都保留原始 q2 日志。

| 步骤 | 用户看到和可以做的事 |
| --- | --- |
| 核对 | 用户主动纠正或需要确认时，并列显示旧解释、拟改内容、提出者、证据和影响范围。q2 只能证明这次执行角色，不能证明代码长期存放位置。仅有查看权时只读 |
| 修改 | 有权者依据副本登记或自己的明确说明修正长期资源关系。q2 的执行细节仍保留在日志。也能驳回或取消，草稿不改变已确认结论 |
| 预览 | 高亮将变的关系。重要修改按[影响预演](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#修改前如何预演影响)并列展示同一问题的前后答案，突出新增或消失的风险、依据和未知项。重大风险须由有权的人确认。预览不更改网络、权限、源文件或历史回执 |
| 保存 | 本轮模拟中枢复查范围、修改权和基准版本。成功后更新资源知识快照，保留焦点。q2 的日志内容和编号不变 |
| 复核 | 从香港、官网、构建助手及同范围的 AI 查询样本反查。撤回仅恢复允许恢复的解释或待核对建议。任何时候都不能让错误推断冒充回执 |

模拟另一位维护者先保存的情况。版本冲突时展示新旧差异，保留仍有权查看的草稿供重新核对。保存失败不提前改图。撤权或切换身份时立即清掉旧图、建议、动画、引用、搜索、草稿和返回历史，拒绝迟到回复。真实写入必须等中枢提供受控接口，禁止浏览器直接写数据库。

### 再使用

从项目进入一个**已登记的副本**，点「查版本」。先显示本次目标、只读范围与结果去向。明确发起后，用隔离样本回放一次版本、采样时间和请求编号。仅有查看关系的权限时不能读取。目标拒绝时显示拒绝，回执超时只核对原编号。按[资源动态分镜](resource-activity.md)复用聚焦与补收回执的处理。预览、发布、修改关系分别验权。

## 普通用户如何理解关系和回答问题

**当前交互样例。** 从官网项目查看登记的副本和服务。想知道预览 a1 如何产生时，再打开[执行日志中的 q2](../architecture/resource-model.md#资源知识与执行日志的边界)，查看谁发起、谁中继、谁执行及使用的版本。若要确认预览是否包含后来修改的代码，还需核对输入交接记录。

**同一件事只显示一个问题。** 用途不明和解释冲突共用[对外求助](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#对外求助)。中枢选定求助对象，已由获准助手补齐并核实的线索无需再问用户。需要用户回答时，在对应物件旁显示一个简单问题。补充依据和不同说法可以展开查看，无需用户判断属于哪种治理问题。

**语音和文字都能直接回答，目标交互待实现。** 例如用户点麦克风说「这是旧博客的库，文章还要留」。将回答关联到当前问题，显示系统理解的用途与保留要求，允许纠正。若「旧博客」指向两个项目，只追问是哪一个。无需外部助手，也不触发停机或删除。首轮离线原型可模拟转写结果，单独标明未验证语音识别。建议默认不保存原始录音，转写方式和数据去向待定。

例如「这批图片里有还没公开的设计稿吗？有的话，这批图片只能留在本地。」允许用自己的话回答、改正、选「不确定」或稍后处理。回答后显示这次判断有什么变化，还能做什么。未核实前不外发。即使素材都已公开，仍需核对调用权限。无外部助手时参照[第一次使用](user-experience.md#第一次使用)。

**单独展示业务风险与审批。** 业务中断或重大风险直接说明影响、已知情况和处置进展。回答问题、看过报告均不代表批准迁移。

## 治理近期表现

**后续可选设计，未接入真实数据。** 先从具体对象查看变更和任务记录，单独的统计界面留待真实需求验证。用户问「最近助手还会选错那台机器吗？」在用户展示与交互页从当前项目按需查看近期表现。沿用所在场景的视觉风格和交互方式。这里仅说明需要传达的信息，具体画面留给前端设计。日常不弹窗、不发例行提醒，业务中断风险仍须立即报告。

- **先看结果。** 围绕[两项目标和四个观察方面](https://github.com/jzg-lab/OntoBraid/blob/main/research/resource-model.md#怎样判断治理是否有用)呈现近期变化。说明比较时段、已核对样本量和待核对数量。样本不足或范围变化时保留说明，数据缺失不能算成零。首版不合成总分。
- **再看具体问题。** 点开「选错资源」查看获准的案例，解释当时选了谁、为什么有疑问、是否已复核。只有获准的开发或维护人员才能进一步对照脱敏请求编号、关系版本、依据和修正前后表现。开发身份本身不授予访问权。
- **按需看开销。** 查看同类任务的查询次数、求助和模型开销。比较时显示任务量、计量范围和缺口。移动端和键盘用户也能核对同样的信息。

## 接手顺序与验收

1. 按[原型评审](implementation.md#原型评审)构建现有页面，先跑一次原回归。核对[现有模块](frontend-architecture.md#五种视角的实现)和[样本差异](data-model.md#五种视角的样本)。资源网和日志时间线分别适配，别把日志解析成持久关系。试验数据与真实接口保持隔离。
2. 在适配处统一生成资源知识的可见对象和重要关系索引。执行日志独立保留请求编号和角色记录。让场景、详情、日志列表和 AI 对照样本读取各自的来源。复用导航 `navigation.js`、详情 `inspector.js`和场景 `atelier.js`。先做只读再加模拟修正。
3. 将上述三段操作加入[原型回归](../../tests/check_concept.cjs)。额外测无客户的内部项目、同一设备多项目、同一助手多项目、新关系类型、授权收窄、重复回执和冲突。日志增多时本体不随每个 q2 膨胀，且不得把隐藏对象或数量送入视图。
4. 复查桌面、390 和 320 像素窄屏、键盘、减少动态效果及无三维渲染。线条不可点时能用列表完成同样操作。运行 `npm run concept --prefix ui` 和 `node tests/check_concept.cjs`。交付离线页面、修改前后截图、同范围人和 AI 的答案对照、失败与未测项，写入[实测结果](../delivery/results.md)。对照[资源管理验收](../delivery/acceptance.md#资源管理试点验收)分别说明模拟与真实能力。

**留给实战。** 自然语言改图、批量整理、本体版本管理界面、实时订阅和更多视角都可后续探索。首轮要验证的是用户能否看懂一条关系、修对它、据此选对动作并看到结果。
