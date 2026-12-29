use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use ring::hmac;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    io::{Read, Write},
    net::ToSocketAddrs,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

const AUTHORITY: &str = "127.0.0.1:7412";
const DEFAULT_NAMES: [(&str, &str); 2] = [("A", "中控 A"), ("B", "节点 B")];
const HISTORY_FIELDS: [&str; 6] = [
    "request_id",
    "state",
    "target_version",
    "sampled_at",
    "recorded_at",
    "action",
];
const HISTORY_STATES: [&str; 11] = [
    "matching_sample",
    "matching_refusal",
    "source_missing",
    "target_missing",
    "conflicting_records",
    "different_outcomes",
    "identity_mismatch",
    "sample_mismatch",
    "expired_at_target",
    "sample_not_received",
    "needs_review",
];
type PeerObservations = (Option<(BTreeMap<String, String>, i64)>, Option<i64>);

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

struct Inner {
    token: Vec<u8>,
    authority: String,
    state_dir: PathBuf,
    assets: PathBuf,
    controller: reqwest::Client,
    model: reqwest::Client,
    controller_port: u16,
    controller_token: PathBuf,
    inventory_token: PathBuf,
    peer_snapshot: PathBuf,
    receipts: PathBuf,
    chat: Mutex<Connection>,
    names_lock: Mutex<()>,
}

#[derive(Debug)]
struct UiError {
    status: StatusCode,
    message: String,
}

impl UiError {
    fn bad(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }
    fn unavailable(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            message: message.into(),
        }
    }
    fn forbidden(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            message: message.into(),
        }
    }
    fn internal() -> Self {
        Self::unavailable("本机服务暂时不可用，请稍后重试。")
    }
}

impl IntoResponse for UiError {
    fn into_response(self) -> Response {
        response(self.status, json!({"error":self.message}))
    }
}

#[derive(Deserialize)]
struct ChatInput {
    prompt: String,
    selection: Option<String>,
    id: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct ModelConfig {
    endpoint: String,
    model: String,
    key: String,
}

impl AppState {
    pub fn open(token: Vec<u8>, state_dir: PathBuf, assets: PathBuf) -> std::io::Result<Self> {
        Self::open_with_authority(token, state_dir, assets, AUTHORITY.into())
    }

    pub fn open_with_authority(
        token: Vec<u8>,
        state_dir: PathBuf,
        assets: PathBuf,
        authority: String,
    ) -> std::io::Result<Self> {
        if token.len() < 32 {
            return Err(std::io::Error::other(
                "UI token must contain at least 32 bytes",
            ));
        }
        fs::create_dir_all(&state_dir)?;
        let meta = fs::symlink_metadata(&state_dir)?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(std::io::Error::other("unsafe UI state directory"));
        }
        fs::set_permissions(&state_dir, fs::Permissions::from_mode(0o700))?;
        let db_path = state_dir.join("web-chat.sqlite3");
        if let Ok(meta) = fs::symlink_metadata(&db_path)
            && (!meta.is_file()
                || meta.file_type().is_symlink()
                || meta.permissions().mode() & 0o077 != 0)
        {
            return Err(std::io::Error::other("unsafe UI conversation database"));
        }
        let chat = Connection::open(&db_path).map_err(io_other)?;
        fs::set_permissions(&db_path, fs::Permissions::from_mode(0o600))?;
        chat.execute_batch(
            "CREATE TABLE IF NOT EXISTS turns (
                id TEXT PRIMARY KEY,
                prompt TEXT NOT NULL,
                state TEXT NOT NULL,
                reply TEXT NOT NULL DEFAULT ''
            );",
        )
        .map_err(io_other)?;
        if !chat
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('turns') WHERE name='selection')",
                [],
                |row| row.get::<_, bool>(0),
            )
            .map_err(io_other)?
        {
            chat.execute("ALTER TABLE turns ADD COLUMN selection TEXT", [])
                .map_err(io_other)?;
        }
        chat.execute(
            "UPDATE turns SET state='error', reply=?1 WHERE state='working'",
            params!["页面服务已重启。请先核对任务结果，再决定是否重发。"],
        )
        .map_err(io_other)?;
        let controller = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(io_other)?;
        let model = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(35))
            .build()
            .map_err(io_other)?;
        let port = env::var("CLUSTERPILOT_CONTROLLER_PORT")
            .unwrap_or_else(|_| "7410".into())
            .parse::<u16>()
            .map_err(|_| std::io::Error::other("invalid controller port"))?;
        if port == 0 {
            return Err(std::io::Error::other("invalid controller port"));
        }
        Ok(Self(Arc::new(Inner {
            token,
            authority,
            state_dir,
            assets,
            controller,
            model,
            controller_port: port,
            controller_token: env::var_os("CLUSTERPILOT_AGENT_TOKEN_FILE")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/etc/clusterpilot/agent.token")),
            inventory_token: env::var_os("CLUSTERPILOT_INVENTORY_TOKEN_FILE")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/etc/clusterpilot/inventory.token")),
            peer_snapshot: env::var_os("CLUSTERPILOT_PEER_SNAPSHOT")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/run/clusterpilot-peers/list.json")),
            receipts: env::var_os("CLUSTERPILOT_RECEIPTS_FILE")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/opt/clusterpilot/owner-receipts.json")),
            chat: Mutex::new(chat),
            names_lock: Mutex::new(()),
        })))
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(asset))
        .route("/style.css", get(asset))
        .route("/static/app.js", get(asset))
        .route("/static/scene.js", get(asset))
        .route("/api/{*path}", post(api))
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(16 * 1024))
        .with_state(state)
}

async fn not_found() -> Response {
    response(StatusCode::NOT_FOUND, json!({}))
}

async fn asset(
    State(state): State<AppState>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    if headers.get(header::HOST).and_then(|v| v.to_str().ok()) != Some(state.0.authority.as_str()) {
        return response(StatusCode::NOT_FOUND, json!({}));
    }
    let path = request.uri().path();
    let (file, mime) = match path {
        "/" => ("index.html", "text/html; charset=utf-8"),
        "/style.css" => ("style.css", "text/css; charset=utf-8"),
        "/static/app.js" => ("static/app.js", "text/javascript; charset=utf-8"),
        "/static/scene.js" => ("static/scene.js", "text/javascript; charset=utf-8"),
        _ => return response(StatusCode::NOT_FOUND, json!({})),
    };
    let mut result = match fs::read(state.0.assets.join(file)) {
        Ok(bytes) => Response::new(Body::from(bytes)),
        Err(_) => {
            return response(
                StatusCode::NOT_FOUND,
                json!({"error":"缺少前端文件，请先构建用户展示与交互页。"}),
            );
        }
    };
    *result.status_mut() = StatusCode::OK;
    result
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    harden(result)
}

async fn api(
    State(state): State<AppState>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let expected_origin = format!("http://{}", state.0.authority);
    if headers.get(header::HOST).and_then(|v| v.to_str().ok()) != Some(state.0.authority.as_str())
        || headers.get(header::ORIGIN).and_then(|v| v.to_str().ok())
            != Some(expected_origin.as_str())
    {
        return UiError::forbidden("请从此 Mac 的专用入口重新打开页面。").into_response();
    }
    let supplied = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let expected = format!("Bearer {}", String::from_utf8_lossy(&state.0.token));
    if supplied.len() != expected.len()
        || !bool::from(supplied.as_bytes().ct_eq(expected.as_bytes()))
    {
        return UiError::forbidden("请从此 Mac 的专用入口重新打开页面。").into_response();
    }
    let media = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !media
        .split(';')
        .next()
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
    {
        return response(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            json!({"error":"需要 JSON 请求。"}),
        );
    }
    if request.uri().query().is_some() {
        return response(StatusCode::BAD_REQUEST, json!({"error":"请求格式无效。"}));
    }
    let path = request.uri().path().to_owned();
    let raw = match axum::body::to_bytes(request.into_body(), 16 * 1024).await {
        Ok(v) => v,
        Err(_) => {
            return response(
                StatusCode::BAD_REQUEST,
                json!({"error":"请求格式或长度无效。"}),
            );
        }
    };
    let data: Value = match serde_json::from_slice::<Value>(&raw) {
        Ok(v) if v.is_object() => v,
        _ => {
            return response(
                StatusCode::BAD_REQUEST,
                json!({"error":"请求或 A 的配置响应无效。请检查后重试。"}),
            );
        }
    };
    match api_action(&state, &path, data, &headers).await {
        Ok((status, data)) => response(status, data),
        Err(err) => err.into_response(),
    }
}

async fn api_action(
    state: &AppState,
    path: &str,
    data: Value,
    headers: &HeaderMap,
) -> Result<(StatusCode, Value), UiError> {
    match path {
        "/api/chat" => chat_history(state),
        "/api/chat/send" => {
            let pairing = headers
                .get("x-clusterpilot-pairing")
                .is_some_and(|v| v == "1");
            let services = headers
                .get("x-clusterpilot-services")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            chat_send(state, data, pairing, services)
        }
        "/api/inventory" => inventory(state).await.map(|v| (StatusCode::OK, v)),
        "/api/names" => names(state, data).await,
        "/api/status" => config_status(state).map(|v| (StatusCode::OK, v)),
        "/api/nodes" => controller(state, "/v1/nodes", None).await,
        "/api/projects" if data.as_object().is_some_and(Map::is_empty) => {
            controller(state, "/v1/projects", None).await
        }
        "/api/revision" | "/api/projects" => {
            let (node, project) = node_project(&data)?;
            let action = if path == "/api/revision" {
                "revision"
            } else {
                "history"
            };
            controller(
                state,
                &format!("/v1/nodes/{node}/projects/{project}/{action}"),
                None,
            )
            .await
        }
        "/api/candidates" => candidates(state, &data).await,
        "/api/services" => {
            let node = data
                .get("node")
                .and_then(Value::as_str)
                .filter(|n| valid_id(n))
                .ok_or_else(|| UiError::bad("缺少自检设备。"))?;
            controller(state, &format!("/v1/nodes/{node}/services"), None).await
        }
        "/api/hostname" | "/api/resources" => {
            let node = data.get("node").and_then(Value::as_str).unwrap_or("B");
            if !valid_id(node) {
                return Err(UiError::bad("节点编号无效。"));
            }
            let action = path.rsplit('/').next().unwrap_or("resources");
            controller(state, &format!("/v1/nodes/{node}/{action}"), None).await
        }
        "/api/test" | "/api/save" => model_action(state, path, data).await,
        _ => Err(UiError {
            status: StatusCode::NOT_FOUND,
            message: "".into(),
        }),
    }
}

fn node_project(data: &Value) -> Result<(&str, &str), UiError> {
    let obj = data
        .as_object()
        .ok_or_else(|| UiError::bad("项目或节点编号无效。"))?;
    if obj.len() != 2 {
        return Err(UiError::bad("项目或节点编号无效。"));
    }
    let node = obj
        .get("node")
        .and_then(Value::as_str)
        .ok_or_else(|| UiError::bad("项目或节点编号无效。"))?;
    let project = obj
        .get("project")
        .and_then(Value::as_str)
        .ok_or_else(|| UiError::bad("项目或节点编号无效。"))?;
    if !valid_id(node) || !valid_id(project) {
        return Err(UiError::bad("项目或节点编号无效。"));
    }
    Ok((node, project))
}

fn valid_id(input: &str) -> bool {
    (1..=64).contains(&input.len())
        && input
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

async fn controller(
    state: &AppState,
    path: &str,
    token: Option<&str>,
) -> Result<(StatusCode, Value), UiError> {
    if !path.starts_with("/v1/") || path.contains(['?', '#']) || path.contains("..") {
        return Err(UiError::bad("请求地址无效。"));
    }
    let secret = match token {
        Some(value) => value.to_owned(),
        None => read_secret(&state.0.controller_token)?,
    };
    let url = format!("http://127.0.0.1:{}{}", state.0.controller_port, path);
    let call = state.0.controller.get(url).bearer_auth(secret);
    let response = call
        .send()
        .await
        .map_err(|_| UiError::unavailable("未收到本机调用服务的回复，无法确认本次请求的结果。"))?;
    let status =
        StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let bytes = limited_body(response, 8 * 1024 * 1024)
        .await
        .map_err(|err| match err {
            BodyReadError::TooLarge => UiError::unavailable("本机服务回复超过大小限制。"),
            BodyReadError::Network => UiError::internal(),
        })?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| UiError::unavailable("未收到有效的中枢回复。"))?;
    Ok((status, value))
}

async fn candidates(state: &AppState, data: &Value) -> Result<(StatusCode, Value), UiError> {
    let obj = data
        .as_object()
        .ok_or_else(|| UiError::bad("请核对筛选条件。"))?;
    let allowed: HashSet<&str> = ["cpu_threads", "memory_mib", "disk_mib", "arch", "os"]
        .into_iter()
        .collect();
    if obj.keys().any(|key| !allowed.contains(key.as_str()))
        || obj.values().any(|v| !v.as_str().is_some_and(valid_id))
    {
        return Err(UiError::bad("请核对筛选条件。"));
    }
    let mut url = reqwest::Url::parse(&format!(
        "http://127.0.0.1:{}/v1/candidates",
        state.0.controller_port
    ))
    .map_err(|_| UiError::internal())?;
    for (key, value) in obj {
        url.query_pairs_mut()
            .append_pair(key, value.as_str().unwrap_or(""));
    }
    let token = read_secret(&state.0.controller_token)?;
    let result = state
        .0
        .controller
        .get(url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| UiError::unavailable("未收到本机调用服务的回复，无法确认本次请求的结果。"))?;
    let status = StatusCode::from_u16(result.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let bytes = limited_body(result, 8 * 1024 * 1024)
        .await
        .map_err(|err| match err {
            BodyReadError::TooLarge => UiError::unavailable("本机服务回复超过大小限制。"),
            BodyReadError::Network => UiError::internal(),
        })?;
    let value = serde_json::from_slice(&bytes)
        .map_err(|_| UiError::unavailable("未收到有效的中枢回复。"))?;
    Ok((status, value))
}

enum BodyReadError {
    TooLarge,
    Network,
}

async fn limited_body(response: reqwest::Response, limit: usize) -> Result<Vec<u8>, BodyReadError> {
    let mut stream = response.bytes_stream();
    let mut body = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| BodyReadError::Network)?;
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(BodyReadError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn read_secret(path: &Path) -> Result<String, UiError> {
    let raw =
        fs::read_to_string(path).map_err(|_| UiError::unavailable("本机调用凭据暂时不可用。"))?;
    let value = raw.trim();
    if value.is_empty() || value.contains(['\r', '\n']) {
        return Err(UiError::unavailable("本机调用凭据暂时不可用。"));
    }
    Ok(value.to_owned())
}

async fn inventory(state: &AppState) -> Result<Value, UiError> {
    let token = read_secret(&state.0.inventory_token)?;
    let (status, mut nodes) = controller(state, "/v1/inventory", Some(&token)).await?;
    if !status.is_success() {
        return Ok(nodes);
    }
    let rows = nodes
        .as_array_mut()
        .ok_or_else(|| UiError::unavailable("无法读取 A 的设备目录。"))?;
    if rows.iter().any(|node| {
        !node.is_object() || node.get("source").and_then(Value::as_str).unwrap_or("A") != "A"
    }) {
        return Err(UiError::unavailable("设备目录与 A 的观察来源不一致。"));
    }
    let (observed, observed_at) = peer_snapshot(&state.0.peer_snapshot);
    for node in rows.iter_mut() {
        let mut link = "unknown";
        if let Some((peers, _)) = observed.as_ref() {
            let address = node
                .get("private_ip")
                .and_then(Value::as_str)
                .or_else(|| node.get("private_host").and_then(Value::as_str))
                .and_then(resolve_address);
            if let Some(address) = address {
                link = match peers.get(&address).map(String::as_str) {
                    Some("p2p") => "direct",
                    Some(cost) if cost.starts_with("relay") => "relay",
                    Some(_) => "visible",
                    None => "absent",
                };
            }
        }
        if let Some(obj) = node.as_object_mut() {
            obj.insert("link".into(), json!(link));
        }
    }
    let names = read_names(state, None, None)?;
    let peer_history = load_history(&state.0.receipts, rows);
    Ok(json!({
        "nodes": rows,
        "peer_history": peer_history,
        "names": names,
        "at": now_unix(),
        "observed_at": observed_at,
        "source": "A",
        "agent": "management"
    }))
}

fn resolve_address(value: &str) -> Option<String> {
    if value.parse::<std::net::IpAddr>().is_ok() {
        return Some(value.to_owned());
    }
    (value, 0)
        .to_socket_addrs()
        .ok()?
        .next()
        .map(|addr| addr.ip().to_string())
}

fn peer_snapshot(path: &Path) -> PeerObservations {
    let file = match fs::File::open(path) {
        Ok(v) => v,
        Err(_) => return (None, None),
    };
    let stamp = match file.metadata().and_then(|m| m.modified()) {
        Ok(v) => v,
        Err(_) => return (None, None),
    };
    let stamp = match stamp.duration_since(UNIX_EPOCH) {
        Ok(v) => v.as_secs() as i64,
        Err(_) => return (None, None),
    };
    let now = now_unix();
    if now - stamp < 0 || now - stamp >= 18 {
        return (None, None);
    }
    let mut bytes = Vec::new();
    if file.take(65537).read_to_end(&mut bytes).is_err() || bytes.len() > 65536 {
        return (None, None);
    }
    let rows: Vec<Value> = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return (None, None),
    };
    let mut peers = BTreeMap::new();
    for row in rows {
        let (Some(ip), Some(cost)) = (
            row.get("ipv4").and_then(Value::as_str),
            row.get("cost").and_then(Value::as_str),
        ) else {
            return (None, None);
        };
        peers.insert(ip.to_owned(), cost.to_owned());
    }
    (Some((peers, stamp)), Some(stamp))
}

async fn names(state: &AppState, data: Value) -> Result<(StatusCode, Value), UiError> {
    let requested = if data.as_object().is_some_and(Map::is_empty) {
        None
    } else {
        let object = data
            .as_object()
            .ok_or_else(|| UiError::bad("请选择有效设备并填写名称。"))?;
        if object.len() != 2 || !object.contains_key("node") || !object.contains_key("name") {
            return Err(UiError::bad("请选择有效设备并填写名称。"));
        }
        let requested = data
            .get("node")
            .and_then(Value::as_str)
            .ok_or_else(|| UiError::bad("请选择有效设备并填写名称。"))?;
        if !DEFAULT_NAMES.iter().any(|(id, _)| *id == requested) {
            let inventory = inventory(state).await?;
            if !inventory
                .get("nodes")
                .and_then(Value::as_array)
                .is_some_and(|nodes| {
                    nodes
                        .iter()
                        .any(|node| node.get("id").and_then(Value::as_str) == Some(requested))
                })
            {
                return Err(UiError::bad("请选择有效设备并填写名称。"));
            }
        }
        Some(requested)
    };
    let node = data.get("node").and_then(Value::as_str);
    let name = data.get("name").and_then(Value::as_str);
    let result = read_names(state, requested, node.zip(name))?;
    Ok((StatusCode::OK, result))
}

fn read_names(
    state: &AppState,
    allowed_specific: Option<&str>,
    change: Option<(&str, &str)>,
) -> Result<Value, UiError> {
    let _guard = state.0.names_lock.lock().map_err(|_| UiError::internal())?;
    let path = state.0.state_dir.join("device-names.json");
    let mut values = Map::new();
    for (id, name) in DEFAULT_NAMES {
        values.insert(id.into(), json!(name));
    }
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.is_file()
            || meta.file_type().is_symlink()
            || meta.permissions().mode() & 0o077 != 0
        {
            return Err(UiError::bad("设备名称文件权限或格式无效。"));
        }
        let stored: Value = read_json_file(&path, 65536)?;
        let object = stored
            .as_object()
            .ok_or_else(|| UiError::bad("设备名称文件格式无效。"))?;
        for (key, value) in object {
            if valid_id(key) && value.as_str().is_some() {
                values.insert(key.clone(), value.clone());
            }
        }
    }
    if let Some((node, raw_name)) = change {
        if !valid_id(node) || raw_name.chars().any(char::is_control) {
            return Err(UiError::bad("请选择有效设备并填写名称。"));
        }
        let node_allowed =
            DEFAULT_NAMES.iter().any(|(id, _)| *id == node) || allowed_specific == Some(node);
        let name = raw_name.trim();
        if !node_allowed
            || name.is_empty()
            || name.chars().count() > 48
            || name.chars().any(char::is_control)
        {
            return Err(UiError::bad("名称须为 1 至 48 个可显示字符。"));
        }
        values.insert(node.to_owned(), json!(name));
        write_private(&path, &Value::Object(values.clone()))
            .map_err(|_| UiError::unavailable("无法保存设备名称。"))?;
    }
    Ok(Value::Object(values))
}

fn config_status(state: &AppState) -> Result<Value, UiError> {
    let current = read_object(&state.0.state_dir.join("settings.json"))?;
    let model = current.get("defaultModel").cloned().unwrap_or(Value::Null);
    let provider = current
        .get("defaultProvider")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut status = json!({"model":model,"provider":provider,"endpoint":"","hasSavedKey":false});
    let valid_provider = provider
        .strip_prefix("clusterpilot-")
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    if !valid_provider {
        return Ok(status);
    }
    let catalog = read_object(&state.0.state_dir.join("models.json"))?;
    let entry = catalog
        .pointer(&format!("/providers/{provider}"))
        .cloned()
        .unwrap_or(Value::Null);
    if entry.get("api").and_then(Value::as_str) != Some("openai-completions") {
        return Ok(status);
    }
    let Some(endpoint) = entry.get("baseUrl").and_then(Value::as_str) else {
        return Ok(status);
    };
    status["endpoint"] = json!(endpoint);
    let Some(literal) = entry.get("apiKey").and_then(Value::as_str) else {
        return Ok(status);
    };
    let mut literal = literal.to_owned();
    if literal.is_empty() || literal.starts_with('!') {
        return Ok(status);
    }
    if let Some(rest) = literal.strip_prefix('$')
        && rest.starts_with('!')
    {
        literal = rest.to_owned();
    }
    if literal.replace("$$", "").contains('$') {
        return Ok(status);
    }
    status["hasSavedKey"] = json!(true);
    Ok(status)
}

async fn model_action(
    state: &AppState,
    path: &str,
    mut data: Value,
) -> Result<(StatusCode, Value), UiError> {
    let obj = data
        .as_object_mut()
        .ok_or_else(|| UiError::bad("请求格式无效。"))?;
    let ticket = obj.remove("ticket").unwrap_or_else(|| json!({}));
    if obj.len() != 3
        || !["endpoint", "model", "key"]
            .iter()
            .all(|k| obj.get(*k).is_some_and(Value::is_string))
    {
        return Err(UiError::bad("请求或 A 的配置响应无效。请检查后重试。"));
    }
    let model_input = ModelConfig {
        endpoint: obj["endpoint"].as_str().unwrap_or_default().to_owned(),
        model: obj["model"].as_str().unwrap_or_default().to_owned(),
        key: obj["key"].as_str().unwrap_or_default().to_owned(),
    };
    let resolved = if model_input.key.is_empty() && (path == "/api/test" || path == "/api/save") {
        resolve_saved_input(state, model_input)?
    } else {
        validate_model_input(model_input)?
    };
    if path == "/api/test" {
        probe_model(state, &resolved).await?;
        let expires = now_unix() + 600;
        let digest = ticket_digest(&state.0.token, &resolved, expires);
        return Ok((StatusCode::OK, json!({"expires":expires,"digest":digest})));
    }
    if path != "/api/save" {
        return Err(UiError {
            status: StatusCode::NOT_FOUND,
            message: String::new(),
        });
    }
    let expires = ticket
        .get("expires")
        .and_then(Value::as_i64)
        .ok_or_else(|| UiError::bad("配置已修改或测试已过期，请重新测试。"))?;
    let supplied = ticket.get("digest").and_then(Value::as_str).unwrap_or("");
    let expected = ticket_digest(&state.0.token, &resolved, expires);
    if expires < now_unix()
        || supplied.len() != expected.len()
        || !bool::from(supplied.as_bytes().ct_eq(expected.as_bytes()))
    {
        return Err(UiError::bad("配置已修改或测试已过期，请重新测试。"));
    }
    let saved = save_model(state, &resolved)?;
    Ok((StatusCode::OK, saved))
}

fn resolve_saved_input(state: &AppState, mut input: ModelConfig) -> Result<ModelConfig, UiError> {
    let status = config_status(state)?;
    let provider = status.get("provider").and_then(Value::as_str).unwrap_or("");
    if !status["hasSavedKey"].as_bool().unwrap_or(false) || !provider.starts_with("clusterpilot-") {
        return Err(UiError::bad("请填写此模型服务的 API 密钥。"));
    }
    let catalog = read_object(&state.0.state_dir.join("models.json"))?;
    let entry = catalog
        .pointer(&format!("/providers/{provider}"))
        .cloned()
        .unwrap_or(Value::Null);
    let encoded = entry.get("apiKey").and_then(Value::as_str).unwrap_or("");
    let encoded = encoded
        .strip_prefix("$")
        .filter(|v| v.starts_with('!'))
        .unwrap_or(encoded);
    let saved_key = encoded.replace("$$", "$");
    input.key = saved_key;
    let input = validate_model_input(input)?;
    if input.endpoint != status["endpoint"].as_str().unwrap_or("") {
        return Err(UiError::bad("API 地址已更改，请填写该地址的密钥。"));
    }
    Ok(input)
}

fn validate_model_input(input: ModelConfig) -> Result<ModelConfig, UiError> {
    let valid_text = |s: &str| {
        !s.trim().is_empty() && s.is_ascii() && s.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
    };
    if !valid_text(&input.endpoint) || !valid_text(&input.model) || !valid_text(&input.key) {
        return Err(UiError::bad("请填写有效的 API 地址、模型 ID 和密钥。"));
    }
    let mut url = reqwest::Url::parse(input.endpoint.trim()).map_err(|_| {
        UiError::bad("请使用 HTTPS API 基础地址。A 本机模型也可使用回环 HTTP 地址。")
    })?;
    let host = url.host_str().unwrap_or("");
    let local = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    let has_userinfo = url
        .as_str()
        .split_once("://")
        .and_then(|(_, rest)| rest.split('/').next())
        .is_some_and(|authority| authority.contains('@'));
    if has_userinfo
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https" || (url.scheme() == "http" && local))
    {
        return Err(UiError::bad(
            "请使用 HTTPS API 基础地址。A 本机模型也可使用回环 HTTP 地址。",
        ));
    }
    let mut path = url.path().trim_end_matches('/').to_owned();
    if path.ends_with("/chat/completions") {
        path.truncate(path.len() - "/chat/completions".len());
    }
    if path.is_empty() {
        path = "/v1".into();
    }
    url.set_path(&path);
    Ok(ModelConfig {
        endpoint: url.to_string().trim_end_matches('/').to_owned(),
        model: input.model.trim().to_owned(),
        key: input.key.trim().to_owned(),
    })
}

fn ticket_digest(secret: &[u8], input: &ModelConfig, expires: i64) -> String {
    let bytes = serde_json::to_vec(&(input, expires)).unwrap_or_default();
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let tag = hmac::sign(&key, &bytes);
    tag.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

async fn probe_model(state: &AppState, input: &ModelConfig) -> Result<(), UiError> {
    let url = format!("{}/chat/completions", input.endpoint.trim_end_matches('/'));
    let body = json!({"model":input.model,"messages":[{"role":"user","content":"Reply OK."}],"stream":false});
    let response = state
        .0
        .model
        .post(url)
        .bearer_auth(&input.key)
        .json(&body)
        .send()
        .await
        .map_err(|err| {
            let detail = if err.is_timeout() {
                "A 等待模型服务连接或回复超时（35 秒）。"
            } else if err.is_connect() {
                "A 与模型服务的连接失败或中断。请核对域名、证书、端口和服务监听地址。"
            } else {
                "A 与模型服务的 TLS 或 HTTP 请求失败。"
            };
            UiError::bad(detail)
        })?;
    let status = response.status();
    if status.as_u16() == 403
        && response
            .headers()
            .get("server")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("cloudflare"))
    {
        let ray = response
            .headers()
            .get("cf-ray")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let blocked = match limited_body(response, 64).await {
            Ok(body) => String::from_utf8_lossy(&body)
                .trim()
                .eq_ignore_ascii_case("error code: 1010"),
            Err(_) => false,
        };
        if !blocked {
            return Err(UiError::bad(format!(
                "模型接口返回 HTTP {}。请核对 API 地址、模型 ID 和密钥。",
                status.as_u16()
            )));
        }
        return Err(UiError::bad(if ray.is_empty() {
            "服务商的 Cloudflare 网关拒绝了此客户端（HTTP 403 / 1010）。请让服务商核查 API 客户端访问规则。".into()
        } else {
            format!(
                "服务商的 Cloudflare 网关拒绝了此客户端（HTTP 403 / 1010）。请让服务商核查 API 客户端访问规则。Ray ID {ray}"
            )
        }));
    }
    if !status.is_success() {
        return Err(UiError::bad(format!(
            "模型接口返回 HTTP {}。请核对 API 地址、模型 ID 和密钥。",
            status.as_u16()
        )));
    }
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = limited_body(response, 1024 * 1024)
        .await
        .map_err(|err| match err {
            BodyReadError::TooLarge => UiError::bad("模型回复超过测试上限 1 MiB。"),
            BodyReadError::Network => UiError::bad("模型回复无法读取。"),
        })?;
    if bytes.is_empty() {
        return Err(UiError::bad("模型接口返回成功状态，但响应体为空。"));
    }
    let body = String::from_utf8_lossy(&bytes);
    if content_type.starts_with("text/event-stream") || body.trim_start().starts_with("data:") {
        return Err(UiError::bad(
            "请求指定了 stream=false，服务仍返回 SSE 流。当前连接测试需要非流式 JSON 回复。",
        ));
    }
    if content_type.starts_with("text/html") || body.trim_start().starts_with('<') {
        return Err(UiError::bad(
            "请求返回了网页。请核对提供方文档中的 API 基础地址及版本路径。",
        ));
    }
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| UiError::bad("模型服务已响应，但返回内容无法解析为 JSON。"))?;
    let choice = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|v| v.first())
        .ok_or_else(|| {
            UiError::bad(
                "模型接口已返回 JSON，但缺少 Chat Completions 的 choices 结果。请核对接口协议。",
            )
        })?;
    let message = choice
        .get("message")
        .ok_or_else(|| UiError::bad("返回结果缺少 Chat Completions 的 assistant 消息。"))?;
    if message.get("role").and_then(Value::as_str) != Some("assistant") {
        return Err(UiError::bad(
            "返回结果缺少 Chat Completions 的 assistant 消息。",
        ));
    }
    if message
        .get("content")
        .and_then(Value::as_str)
        .is_none_or(|v| v.trim().is_empty())
    {
        return Err(UiError::bad(
            "模型已回复，但 assistant 消息没有非空文本 content。",
        ));
    }
    Ok(())
}

fn save_model(state: &AppState, input: &ModelConfig) -> Result<Value, UiError> {
    let lock = state.0.state_dir.join("settings.json.lock");
    fs::create_dir(&lock).map_err(|_| UiError::bad("Pi 正在写入设置，请稍后重试。"))?;
    let result = (|| {
        let settings_path = state.0.state_dir.join("settings.json");
        let catalog_path = state.0.state_dir.join("models.json");
        let mut settings = read_object(&settings_path)?;
        let mut catalog = read_object(&catalog_path)?;
        let providers = catalog
            .as_object_mut()
            .ok_or_else(|| UiError::bad("Pi 模型目录格式有误。"))?
            .entry("providers")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| UiError::bad("Pi 模型目录的 providers 格式有误。"))?;
        let provider = format!("clusterpilot-{}", random_hex_8());
        let mut literal = input.key.replace('$', "$$");
        if literal.starts_with('!') {
            literal.insert(0, '$');
        }
        providers.insert(
            provider.clone(),
            json!({
                "api":"openai-completions",
                "baseUrl":input.endpoint,
                "apiKey":literal,
                "models":[{"id":input.model}]
            }),
        );
        write_private(&catalog_path, &catalog)?;
        let settings = settings
            .as_object_mut()
            .ok_or_else(|| UiError::bad("Pi 设置文件格式有误。"))?;
        settings.insert("defaultProvider".into(), json!(provider));
        settings.insert("defaultModel".into(), json!(input.model));
        write_private(&settings_path, &Value::Object(settings.clone()))?;
        Ok(
            json!({"model":input.model,"provider":provider,"endpoint":input.endpoint,"hasSavedKey":true}),
        )
    })();
    let _ = fs::remove_dir(&lock);
    result
}

fn random_hex_8() -> String {
    let mut bytes = [0u8; 8];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
        .expect("system randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn read_object(path: &Path) -> Result<Value, UiError> {
    let value = match read_json_file(path, 2 * 1024 * 1024) {
        Ok(v) => v,
        Err(err) if err.status == StatusCode::NOT_FOUND => json!({}),
        Err(err) => return Err(err),
    };
    if !value.is_object() {
        return Err(UiError::bad("Pi 现有配置格式有误。"));
    }
    Ok(value)
}

fn read_json_file(path: &Path, max: usize) -> Result<Value, UiError> {
    let meta = fs::symlink_metadata(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            UiError {
                status: StatusCode::NOT_FOUND,
                message: String::new(),
            }
        } else {
            UiError::unavailable("无法读取本机设置文件。")
        }
    })?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() as usize > max {
        return Err(UiError::bad("本机设置文件权限或大小无效。"));
    }
    let raw = fs::read(path).map_err(|_| UiError::unavailable("无法读取本机设置文件。"))?;
    serde_json::from_slice(&raw).map_err(|_| UiError::bad("本机设置文件格式无效。"))
}

fn write_private(path: &Path, value: &Value) -> Result<(), UiError> {
    let parent = path.parent().ok_or_else(UiError::internal)?;
    fs::create_dir_all(parent).map_err(|_| UiError::unavailable("无法保存本机设置。"))?;
    let nonce = random_hex_8();
    let temp = parent.join(format!(".clusterpilot-{nonce}.pending"));
    let raw = serde_json::to_vec_pretty(value).map_err(|_| UiError::internal())?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .map_err(|_| UiError::unavailable("无法保存本机设置。"))?;
    let result = (|| {
        file.write_all(&raw)?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        fs::File::open(parent)?.sync_all()?;
        Ok::<(), std::io::Error>(())
    })();
    let _ = fs::remove_file(&temp);
    result.map_err(|_| UiError::unavailable("无法保存本机设置。"))
}

fn chat_history(state: &AppState) -> Result<(StatusCode, Value), UiError> {
    let db = state.0.chat.lock().map_err(|_| UiError::internal())?;
    let mut stmt = db
        .prepare("SELECT id,prompt,state,reply,selection FROM turns ORDER BY rowid DESC LIMIT 50")
        .map_err(|_| UiError::internal())?;
    let rows = stmt.query_map([], |row| {
        Ok(json!({"id":row.get::<_,String>(0)?,"prompt":row.get::<_,String>(1)?,"state":row.get::<_,String>(2)?,"reply":row.get::<_,String>(3)?,"selection":row.get::<_,Option<String>>(4)?}))
    }).map_err(|_| UiError::internal())?;
    let mut turns = Vec::new();
    for row in rows {
        turns.push(row.map_err(|_| UiError::internal())?);
    }
    turns.reverse();
    Ok((
        StatusCode::OK,
        json!({"turns":turns,"supports_selection":true}),
    ))
}

fn chat_send(
    state: &AppState,
    data: Value,
    pairing: bool,
    services: &str,
) -> Result<(StatusCode, Value), UiError> {
    let request: ChatInput =
        serde_json::from_value(data).map_err(|_| UiError::bad("发送编号或任务内容无效。"))?;
    let selection = request.selection.as_deref().unwrap_or_default();
    if request.prompt.trim().is_empty()
        || request.prompt.chars().count() + selection.chars().count() > 3000
        || !valid_uuid(&request.id)
    {
        return Err(UiError::bad("发送编号或任务内容无效。"));
    }
    let prompt = request.prompt.trim().to_owned();
    {
        let mut db = state.0.chat.lock().map_err(|_| UiError::internal())?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| UiError::internal())?;
        let existing: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT prompt,selection FROM turns WHERE id=?1",
                [&request.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|_| UiError::internal())?;
        if let Some((old, selection)) = existing {
            if old != prompt || selection != request.selection {
                return Err(UiError::bad("发送编号已用于其他任务。"));
            }
            tx.commit().map_err(|_| UiError::internal())?;
            return Ok((StatusCode::ACCEPTED, json!({"accepted":true})));
        }
        let _admission = crate::project_release::admission_lock()
            .map_err(|_| UiError::bad("管理服务正在切换版本，请稍后再提交任务。"))?;
        let running: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM turns WHERE state='working')",
                [],
                |row| row.get(0),
            )
            .map_err(|_| UiError::internal())?;
        if running {
            return Err(UiError::bad("管理员正在执行上一条任务，请等回复后再发送。"));
        }
        tx.execute(
            "INSERT INTO turns(id,prompt,selection,state) VALUES(?1,?2,?3,'working')",
            params![request.id, prompt, request.selection],
        )
        .map_err(|_| UiError::internal())?;
        tx.commit().map_err(|_| UiError::internal())?;
    }
    let app = state.clone();
    let message =
        json!({"prompt":prompt, "selection":request.selection, "pairing":pairing}).to_string();
    let services = services.to_owned();
    tokio::spawn(async move {
        run_chat(app, request.id, message, services).await;
    });
    Ok((StatusCode::ACCEPTED, json!({"accepted":true})))
}

fn valid_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        })
}

async fn run_chat(state: AppState, id: String, prompt: String, services: String) {
    let result = ask_agent(&prompt, &services).await;
    let (status, reply) = match result {
        Ok(reply) => ("done", reply),
        Err(_) => (
            "error",
            "未收到管理员的完整回复。请检查 A 的模型连接，并核对已执行的操作后再重发。".to_owned(),
        ),
    };
    if let Ok(db) = state.0.chat.lock() {
        let _ = db.execute(
            "UPDATE turns SET state=?1, reply=?2 WHERE id=?3",
            params![status, reply, id],
        );
    }
}

async fn ask_agent(prompt: &str, services: &str) -> Result<String, UiError> {
    let directory = PathBuf::from(
        env::var("PI_CODING_AGENT_DIR").unwrap_or_else(|_| "/var/lib/clusterpilot-agent".into()),
    );
    let sessions = directory.join("web-pi-sessions");
    fs::create_dir_all(&sessions).map_err(|_| UiError::internal())?;
    fs::set_permissions(&sessions, fs::Permissions::from_mode(0o700))
        .map_err(|_| UiError::internal())?;
    let mut child = Command::new("/opt/clusterpilot/bin/clusterpilot-agent")
        .env("CLUSTERPILOT_WEB_CHAT", "1")
        .env("CLUSTERPILOT_WEB_SERVICES", services)
        .args([
            "--print",
            "--mode",
            "json",
            "--system-prompt",
            "你是 ClusterPilot 的资源管理员。",
            "--no-prompt-templates",
            "--session-dir",
        ])
        .arg(&sessions)
        .args(["--session-id", "90b8ea37-e005-4ead-ab8c-ce3dddb5e950"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| UiError::internal())?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        stdin
            .write_all(prompt.as_bytes())
            .await
            .map_err(|_| UiError::internal())?;
    }
    let (output, status) = timeout(Duration::from_secs(360), async {
        let mut output = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            let mut limited = stdout.take(8 * 1024 * 1024 + 1);
            limited
                .read_to_end(&mut output)
                .await
                .map_err(|_| UiError::internal())?;
        }
        if output.len() > 8 * 1024 * 1024 {
            return Err(UiError::internal());
        }
        let status = child.wait().await.map_err(|_| UiError::internal())?;
        Ok::<_, UiError>((output, status))
    })
    .await
    .map_err(|_| UiError::internal())??;
    if !status.success() {
        return Err(UiError::internal());
    }
    let mut answer = String::new();
    for line in output.split(|b| *b == b'\n') {
        let Ok(event) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let message = event.get("message").unwrap_or(&Value::Null);
        if event.get("type").and_then(Value::as_str) == Some("message_end")
            && message.get("role").and_then(Value::as_str) == Some("assistant")
        {
            answer.clear();
            if message.get("stopReason").and_then(Value::as_str) == Some("stop")
                && let Some(content) = message.get("content").and_then(Value::as_array)
            {
                answer = content
                    .iter()
                    .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n")
                    .trim()
                    .to_owned();
            }
        }
    }
    if answer.is_empty() {
        Err(UiError::internal())
    } else {
        Ok(answer)
    }
}

fn load_history(path: &Path, nodes: &[Value]) -> Value {
    let node_ids: HashSet<&str> = nodes
        .iter()
        .filter_map(|n| n.get("id").and_then(Value::as_str))
        .collect();
    if !node_ids.contains("B") || !node_ids.contains("C") {
        return Value::Null;
    }
    let Ok(value) = read_json_file(path, 65536) else {
        return Value::Null;
    };
    if value.get("source").and_then(Value::as_str) != Some("B")
        || value.get("agent").and_then(Value::as_str) != Some("observer")
        || value.get("target").and_then(Value::as_str) != Some("C")
        || value
            .get("generated_at")
            .and_then(Value::as_i64)
            .is_none_or(|v| v <= 0 || v > now_unix() + 10)
    {
        return Value::Null;
    }
    let Some(rows) = value.get("rows").and_then(Value::as_array) else {
        return Value::Null;
    };
    if rows.is_empty() || rows.len() > 40 {
        return Value::Null;
    }
    let mut seen = HashSet::new();
    let cleaned: Option<Vec<Value>> = rows
        .iter()
        .map(|row| clean_history_row(row, &mut seen))
        .collect();
    match cleaned {
        Some(rows) => {
            json!({"source":"B","agent":"observer","target":"C","generated_at":value["generated_at"],"rows":rows})
        }
        None => Value::Null,
    }
}

pub(crate) fn clean_history_row(row: &Value, seen: &mut HashSet<String>) -> Option<Value> {
    if row
        .get("action")
        .and_then(Value::as_str)
        .is_none_or(|v| !["hostname", "resources"].contains(&v))
        || row
            .get("state")
            .and_then(Value::as_str)
            .is_none_or(|v| !HISTORY_STATES.contains(&v))
    {
        return None;
    }
    let id = row.get("request_id").and_then(Value::as_str)?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) || !seen.insert(id.to_owned()) {
        return None;
    }
    let version = row.get("target_version")?;
    if !version.is_null() && version.as_u64().is_none_or(|v| v > (1u64 << 53) - 1) {
        return None;
    }
    let state = row["state"].as_str()?;
    let sampled = row.get("sampled_at")?;
    if (state == "matching_sample") != sampled.is_string() {
        return None;
    }
    for field in ["sampled_at", "recorded_at"] {
        let value = row.get(field)?;
        if !value.is_null() && !value.as_str().is_some_and(valid_stamp) {
            return None;
        }
    }
    let mut output = Map::new();
    for field in HISTORY_FIELDS {
        output.insert(field.into(), row.get(field)?.clone());
    }
    Some(Value::Object(output))
}

pub(crate) fn valid_stamp(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 30
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[10] == b'T'
        && bytes[13] == b':'
        && bytes[16] == b':'
        && bytes[19] == b'.'
        && bytes[29] == b'Z'
        && time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
            .is_ok()
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| [4, 7, 10, 13, 16, 19, 29].contains(&i) || b.is_ascii_digit())
}

pub(crate) fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|v| v.as_secs() as i64)
        .unwrap_or(0)
}

fn response(status: StatusCode, value: Value) -> Response {
    let result = (status, Json(value)).into_response();
    harden(result)
}

fn harden(mut result: Response) -> Response {
    let headers = result.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("content-security-policy", HeaderValue::from_static("default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'"));
    result
}

fn io_other(error: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn chat_keeps_legacy_turns_and_binds_retry_to_selection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("web-chat.sqlite3");
        Connection::open(&path).unwrap().execute_batch(
            "CREATE TABLE turns(id TEXT PRIMARY KEY, prompt TEXT, state TEXT, reply TEXT DEFAULT '');
             INSERT INTO turns(id,prompt,state) VALUES('old','原消息','done');"
        ).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let state = AppState::open(vec![0; 32], dir.path().into(), dir.path().into()).unwrap();
        let id = "12345678-1234-1234-1234-123456789012";
        let mut request = json!({"id":id,"prompt":"新机器找谁加？","selection":"土耳其 D"});
        // No await here: check the queued turn before the agent process can start.
        assert!(chat_send(&state, request.clone(), false, "private").is_ok());
        assert!(chat_send(&state, request.clone(), false, "").is_ok());
        request["selection"] = Value::Null;
        assert!(chat_send(&state, request, false, "").is_err());
        let history = chat_history(&state).unwrap().1;
        assert!(!history.to_string().contains("private"));
        let turns = history["turns"].as_array().unwrap();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0]["prompt"], "原消息");
        assert!(turns[0]["selection"].is_null());
        assert_eq!(turns[1]["prompt"], "新机器找谁加？");
        assert_eq!(turns[1]["selection"], "土耳其 D");
    }

    #[test]
    fn model_endpoint_requires_secure_or_local_url() {
        let valid = validate_model_input(ModelConfig {
            endpoint: "https://models.example/v1/chat/completions".into(),
            model: "x".into(),
            key: "k".into(),
        })
        .unwrap();
        assert_eq!(valid.endpoint, "https://models.example/v1");
        assert!(
            validate_model_input(ModelConfig {
                endpoint: "http://models.example/v1".into(),
                model: "x".into(),
                key: "k".into()
            })
            .is_err()
        );
        assert!(
            validate_model_input(ModelConfig {
                endpoint: "http://127.0.0.1:1234/v1".into(),
                model: "x".into(),
                key: "k".into()
            })
            .is_ok()
        );
    }

    #[test]
    fn history_filters_fields_and_rejects_duplicate_ids() {
        let mut seen = HashSet::new();
        let row = json!({"request_id":"0123456789abcdef0123456789abcdef","state":"matching_sample","target_version":2,"sampled_at":"2026-12-16T00:00:00.000000000Z","recorded_at":"2026-12-16T00:00:01.000000000Z","action":"resources","source_token":"hidden"});
        let cleaned = clean_history_row(&row, &mut seen).unwrap();
        assert!(cleaned.get("source_token").is_none());
        assert!(clean_history_row(&row, &mut seen).is_none());
    }

    #[test]
    fn ticket_is_bound_to_config_and_expiry() {
        let a = ModelConfig {
            endpoint: "https://a.example/v1".into(),
            model: "m".into(),
            key: "secret".into(),
        };
        let b = ModelConfig {
            key: "other".into(),
            ..a.clone()
        };
        assert_ne!(
            ticket_digest(b"a sufficiently long secret key", &a, 100),
            ticket_digest(b"a sufficiently long secret key", &b, 100)
        );
        assert_ne!(
            ticket_digest(b"a sufficiently long secret key", &a, 100),
            ticket_digest(b"a sufficiently long secret key", &a, 101)
        );
    }

    #[tokio::test]
    async fn loopback_http_keeps_host_origin_and_bearer_checks() {
        let root = std::env::temp_dir().join(format!("clusterpilot-ui-test-{}", random_hex_8()));
        let state_dir = root.join("state");
        let assets = root.join("assets");
        std::fs::create_dir_all(assets.join("static")).unwrap();
        std::fs::write(assets.join("index.html"), b"<html>ok</html>").unwrap();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let authority = listener.local_addr().unwrap().to_string();
        let origin = format!("http://{authority}");
        let token = "integration-test-token-that-is-long-enough".to_owned();
        let state = AppState::open_with_authority(
            token.as_bytes().to_vec(),
            state_dir,
            assets,
            authority.clone(),
        )
        .unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, router(state)).await;
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://{authority}");

        let page = client
            .get(&base)
            .header(header::HOST.as_str(), &authority)
            .send()
            .await
            .unwrap();
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(
            page.headers().get("content-security-policy").unwrap(),
            "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'"
        );

        let denied = client
            .post(format!("{base}/api/status"))
            .header(header::HOST.as_str(), &authority)
            .header(header::ORIGIN.as_str(), "https://attacker.invalid")
            .header(header::AUTHORIZATION.as_str(), format!("Bearer {token}"))
            .header(header::CONTENT_TYPE.as_str(), "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);

        let allowed = client
            .post(format!("{base}/api/status"))
            .header(header::HOST.as_str(), &authority)
            .header(header::ORIGIN.as_str(), &origin)
            .header(header::AUTHORIZATION.as_str(), format!("Bearer {token}"))
            .header(header::CONTENT_TYPE.as_str(), "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(allowed.status(), StatusCode::OK);
        assert_eq!(
            allowed.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );

        server.abort();
        let _ = std::fs::remove_dir_all(root);
    }
}
