# 第一轮运行说明

本页供开发 Agent 在本地复现 A、B 的主机名查询，并为两机部署准备配置。管理员配置长期授权，Pi 在 A 上发起查询，B 读取本机信息。执行记录和真机通过条件见 [MVP 验收标准](06-mvp-acceptance.md)。

## 本地运行

在仓库根目录构建。主体为 Go 标准库程序，在 Linux 或 macOS 构建。使用自然语言入口时，由用户在 Pi 中配置自己选择的模型 API。下文的 Agent 令牌用于向 ClusterPilot 主服务表明调用身份，模型认证由 Pi 的配置处理。

```sh
go test -race ./...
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

用已配置模型的 Pi 加载 [ClusterPilot 扩展](pi/clusterpilot.ts)。它提供列出可查询节点和读取主机名两个工具，凭据由扩展从文件读取。启动后可对 Pi 说“列出可管理的节点，查 B 的主机名”。用返回的请求 ID 在 `a.jsonl` 和 `b.jsonl` 查找同一条查询记录。

```sh
CLUSTERPILOT_AGENT_TOKEN_FILE="$PWD/agent.token" \
  pi --no-extensions --no-mcp --no-tools \
  --tools clusterpilot_nodes,clusterpilot_hostname -e /path/to/ClusterPilot/pi/clusterpilot.ts
```

若修改 A 的端口，启动 Pi 时通过 `CLUSTERPILOT_CONTROLLER_PORT` 指定同一端口。模拟无授权身份时，以 `guest.token` 启动另一 Pi 实例。停掉 B 的进程可以复现不可达，重启后查询应返回新采样。

## 转到两台服务器

1. 沿用两台机器现有的登录入口，按 A1 配置和核对 EasyTier 的双向节点名解析及连通性。
2. A 的主服务继续只监听回环地址。B 将接口绑定在其 EasyTier 私网地址，通过访问控制只向 A 开放该端口。A 以 B 的私网节点名访问；部署时签发带该 DNS 名称的 TLS 证书，并在 A 上配置对应信任证书。
3. 以不同的低权限系统账号运行 A 的主服务和 Pi。管理员维护主服务配置。Pi 账号只能读取自己的 Agent 凭据，A 的主服务读取各 Agent 凭据及 A 到 B 的服务凭据。B 端仅节点服务账号可读取服务凭据及 TLS 私钥。分别限制审计日志、凭据和配置所在目录的读取及写入权限，服务配置使用绝对路径。
4. 用实际 Agent 验证 A2–A4，在两台机器上收集脱敏日志。A5 依赖独立执行服务及其凭据隔离，按验收文档另行验证。
