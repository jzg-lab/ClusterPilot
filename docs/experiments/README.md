# 认知引擎与产品验收

开发 Agent 在这里核对本产品使用的版本和工作区。运行 ClusterPilot 只需本仓库。通用引擎与研究记录由 [OntoBraid](https://github.com/jzg-lab/OntoBraid) 维护。

[双网工作台](https://github.com/jzg-lab/OntoBraid/blob/main/studio/README.md)用于独立演练。[题库与轨迹](https://github.com/jzg-lab/OntoBraid/blob/main/bench/README.md)汇合了两组历史批次。[研究资料](https://github.com/jzg-lab/OntoBraid/blob/main/research/README.md)收录双网理论、形式模型、存储选型和论文选题。新实验在 OntoBraid 维护。本仓库的双网界面、内核、治理提示词和本地示例继续用来验证产品接入。

**首个真实项目。** 查 [ClusterPilot 本机和线上版本记录](self-project/README.md)、[四台服务器的自检验收](self-project/README.md#四台服务器的限期自检)与[web26 清单迁移和按应用查看](self-project/README.md#服务清单与认知网络分离)。保留远程读取失败和本机两份实读回执。此轮独立于隔离模型对照和题库得分。

- 接产品先读[内核交接](../delivery/cognition-handoff.md#改动认知网络前的对照)和[验收结果](../delivery/results.md#认知内核本地原型)。本目录保留发布快照、脱敏回执及脚本直接依赖的服务发现样本。
- 查分数、模型版本、失败和探索轨迹，或准备新实验，读[独立引擎的阶段记录](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/README.md)。新增研究在该仓库另建目录。
- 查迁移前的任务和对照批次，读[历史实验室与复验方法](https://github.com/jzg-lab/OntoBraid/blob/main/docs/experiments/clusterpilot/README.md)。本机开发时可以[显式接入只读实验室](../frontend/resource-graph.md#开发版测试实验室入口)。题目和答案不进入助手工具。
