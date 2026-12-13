"""Fixed operations run under the Pi account on A. Input is a single JSON request on stdin."""
import contextlib
import ipaddress
import json
import os
import re
from pathlib import Path
import secrets
import socket
import ssl
from http.client import HTTPException
import tempfile
from urllib import error, parse, request


class ConfigError(Exception):
    pass


def read_object(path):
    try:
        value = json.loads(path.read_text())
    except FileNotFoundError:
        return {}
    if not isinstance(value, dict):
        raise ConfigError("Pi 现有配置格式有误。")
    return value


def write_private(path, value):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False, mode="w") as tmp:
        try:
            json.dump(value, tmp, ensure_ascii=False, indent=2)
            tmp.flush()
            os.fsync(tmp.fileno())
            os.replace(tmp.name, path)
        finally:
            Path(tmp.name).unlink(missing_ok=True)


def model_input(data):
    values = []
    for name in ("endpoint", "model", "key"):
        value = data.get(name)
        if not isinstance(value, str) or not value.strip() or not value.isascii() or not value.isprintable():
            raise ConfigError("请填写有效的 API 地址、模型 ID 和密钥。")
        values.append(value.strip())
    endpoint, model, key = values
    url = parse.urlsplit(endpoint)
    local = url.hostname == "localhost"
    with contextlib.suppress(ValueError):
        local = ipaddress.ip_address(url.hostname or "").is_loopback
    if (not url.hostname or url.username is not None or url.password is not None or url.query or url.fragment
            or not (url.scheme == "https" or (url.scheme == "http" and local))):
        raise ConfigError("请使用 HTTPS API 基础地址。A 本机模型也可使用回环 HTTP 地址。")
    path = url.path.rstrip("/")
    if not path:
        path = "/v1"
    else:
        path = path.removesuffix("/chat/completions")
    return url._replace(path=path).geturl(), model, key


class NoRedirect(request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def probe(endpoint, model, key):
    body = {"model": model, "messages": [{"role": "user", "content": "Reply OK."}], "stream": False}
    call = request.Request(endpoint + "/chat/completions", data=json.dumps(body).encode(),
                           headers={"Authorization": "Bearer " + key, "Content-Type": "application/json"})
    try:
        with request.build_opener(NoRedirect).open(call, timeout=35) as response:
            content_type = response.headers.get_content_type()
            raw = response.read(1024 * 1024 + 1)
    except error.HTTPError as exc:
        with exc:
            if (exc.code == 403 and exc.headers.get("Server", "").lower() == "cloudflare"
                    and exc.read(64).strip().lower() == b"error code: 1010"):
                ray = exc.headers.get("CF-Ray", "")
                detail = "服务商的 Cloudflare 网关拒绝了此客户端（HTTP 403 / 1010）。请让服务商核查 API 客户端访问规则。"
                if re.fullmatch(r"[0-9a-fA-F]{16,32}-[A-Za-z]{3}", ray):
                    detail += " Ray ID " + ray
                raise ConfigError(detail) from None
            raise ConfigError(f"模型接口返回 HTTP {exc.code}。请核对 API 地址、模型 ID 和密钥。") from None
    except (OSError, HTTPException) as exc:
        reason = exc.reason if isinstance(exc, error.URLError) else exc
        if isinstance(reason, socket.gaierror):
            detail = "A 无法解析模型服务域名。"
        elif isinstance(reason, ssl.SSLCertVerificationError):
            detail = "A 未能验证服务端 TLS 证书，请检查证书域名与证书链。"
        elif isinstance(reason, ssl.SSLError):
            detail = "A 与模型服务的 TLS 握手失败。"
        elif isinstance(reason, TimeoutError):
            detail = "A 等待模型服务连接或回复超时（35 秒）。"
        elif isinstance(reason, ConnectionRefusedError):
            detail = "连接被拒绝，请核对端口和服务监听地址。"
        else:
            detail = "A 与模型服务的连接失败或中断（" + type(reason).__name__ + "）。"
        raise ConfigError(detail) from None
    if len(raw) > 1024 * 1024:
        raise ConfigError("模型回复超过测试上限 1 MiB。")
    if not raw.strip():
        raise ConfigError("模型接口返回成功状态，但响应体为空。")
    if content_type == "text/event-stream" or raw.lstrip().startswith(b"data:"):
        raise ConfigError("请求指定了 stream=false，服务仍返回 SSE 流。当前连接测试需要非流式 JSON 回复。")
    if content_type == "text/html" or raw.lstrip().startswith(b"<"):
        raise ConfigError("请求返回了网页。请核对提供方文档中的 API 基础地址及版本路径。")
    try:
        result = json.loads(raw)
    except (ValueError, UnicodeError):
        raise ConfigError("模型服务已响应，但返回内容无法解析为 JSON。") from None
    if not isinstance(result, dict) or not isinstance(result.get("choices"), list) or not result["choices"]:
        raise ConfigError("模型接口已返回 JSON，但缺少 Chat Completions 的 choices 结果。请核对接口协议。")
    choice = result["choices"][0]
    message = choice.get("message") if isinstance(choice, dict) else None
    if not isinstance(message, dict) or message.get("role") != "assistant":
        raise ConfigError("返回结果缺少 Chat Completions 的 assistant 消息。")
    if not isinstance(message.get("content"), str) or not message["content"].strip():
        raise ConfigError("模型已回复，但 assistant 消息没有非空文本 content。")


def saved_config(directory):
    current = read_object(directory / "settings.json")
    model, provider = current.get("defaultModel"), current.get("defaultProvider")
    status = {"model": model, "provider": provider, "endpoint": "", "hasSavedKey": False}
    # Only reuse literal credentials from providers created by this page.
    if not isinstance(provider, str) or not re.fullmatch(r"clusterpilot-[0-9a-f]{16}", provider):
        return status, None
    entry = read_object(directory / "models.json").get("providers", {}).get(provider, {})
    endpoint, literal = entry.get("baseUrl"), entry.get("apiKey")
    if entry.get("api") != "openai-completions" or not isinstance(endpoint, str):
        return status, None
    status["endpoint"] = endpoint
    if not isinstance(literal, str) or not literal or literal.startswith("!"):
        return status, None
    literal = literal.removeprefix("$") if literal.startswith("$!") else literal
    if "$" in literal.replace("$$", ""):
        return status, None
    status["hasSavedKey"] = True
    return status, literal.replace("$$", "$")


def resolve_input(directory, data):
    if data.get("key") == "":
        saved, key = saved_config(directory)
        if not key:
            raise ConfigError("请填写此模型服务的 API 密钥。")
        endpoint, model, key = model_input({**data, "key": key})
        if endpoint != saved["endpoint"]:
            raise ConfigError("API 地址已更改，请填写该地址的密钥。")
        return endpoint, model, key
    return model_input(data)


def configure(directory, op, data):
    settings_path = directory / "settings.json"
    if op == "status":
        return saved_config(directory)[0]
    endpoint, model, key = model_input(data)
    if op == "test":
        probe(endpoint, model, key)
        return {}
    if op != "save":
        raise ConfigError("未知操作。")
    directory.mkdir(parents=True, exist_ok=True, mode=0o700)
    # Pi's settings manager uses proper-lockfile with this same directory lock.
    lock = directory / "settings.json.lock"
    try:
        lock.mkdir(mode=0o700)
    except FileExistsError:
        raise ConfigError("Pi 正在写入设置，请稍后重试。") from None
    try:
        current = read_object(settings_path)
        path = directory / "models.json"
        catalog = read_object(path)
        providers = catalog.setdefault("providers", {})
        if not isinstance(providers, dict):
            raise ConfigError("Pi 模型目录的 providers 格式有误。")
        # Stage a fresh provider before changing the default. Existing sessions can still resolve the old name.
        provider = "clusterpilot-" + secrets.token_hex(8)
        literal = key.replace("$", "$$")
        if literal.startswith("!"):
            literal = "$" + literal
        providers[provider] = {"api": "openai-completions", "baseUrl": endpoint, "apiKey": literal,
                               "models": [{"id": model}]}
        write_private(path, catalog)
        current.update(defaultProvider=provider, defaultModel=model)
        write_private(settings_path, current)
        return {"model": model, "provider": provider, "endpoint": endpoint, "hasSavedKey": True}
    finally:
        lock.rmdir()
