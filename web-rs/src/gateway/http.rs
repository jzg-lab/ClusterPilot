use super::{
    owner::{Error, Login, Sessions, TRUST},
    passkey::LIFE,
    read,
};
use axum::{
    body::{Body, Bytes, to_bytes},
    http::{HeaderMap, HeaderValue, Request, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io,
    net::{IpAddr, Ipv6Addr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use time::OffsetDateTime as Time;
use tokio::sync::Semaphore;
const SESSION: &str = "__Host-clusterpilot";
const FLOW: &str = "__Host-clusterpilot-flow";
const EXPIRED: &str = "登录已到期，请重新登录。";
const FORMAT: &str = "请求格式或长度无效。";
const UNSUPPORTED: &str = "资源不存在。";
pub(super) struct Gateway {
    pub(super) sessions: Mutex<Sessions>,
    pub(super) network: Mutex<super::network::Controls>,
    pub(super) origin: String,
    assets: PathBuf,
    backend: String,
    secret: String,
    client: reqwest::Client,
    slots: Semaphore,
}
pub(super) fn message(status: u16, body: impl Into<Body>, kind: &str) -> Response {
    Response::builder()
        .status(status)
        .header("content-type", kind)
        .body(body.into())
        .unwrap()
}
pub(super) fn result(value: &Value) -> Response {
    message(200, value.to_string(), "application/json; charset=utf-8")
}
pub(super) fn error(status: u16, reason: &str) -> Response {
    message(
        status,
        json!({"error":reason}).to_string(),
        "application/json; charset=utf-8",
    )
}
fn missing() -> Response {
    error(404, UNSUPPORTED)
}
fn empty() -> Response {
    StatusCode::NO_CONTENT.into_response()
}
fn auth_error(e: Error, why: &str) -> Response {
    match e {
        Error::Limited => {
            let mut res = error(429, "请等待一分钟后再试。");
            res.headers_mut()
                .insert("retry-after", HeaderValue::from_static("60"));
            res
        }
        Error::Verify => error(403, "请先重新验证身份。"),
        Error::Denied => error(401, why),
        Error::Name => error(400, "名称最多 24 个字符，请勿使用控制字符。"),
        Error::Gone => error(409, "这条记录已失效，请刷新页面。"),
        Error::Full => error(409, "通行密钥已达上限，请先移除一枚不用的密钥。"),
        Error::Save => error(503, "无法保存登录设置，请稍后重试。"),
    }
}
fn only<'h>(h: &'h HeaderMap, name: &str) -> Option<&'h str> {
    let mut v = h.get_all(name).iter();
    let val = v.next()?.to_str().ok()?;
    v.next().is_none().then_some(val)
}
fn cookie<'h>(h: &'h HeaderMap, key: &str) -> &'h str {
    let mut values = h
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter_map(|(name, value)| (name == key).then_some(value));
    let value = values.next().unwrap_or("");
    if values.next().is_none() { value } else { "" }
}
fn send(res: &mut Response, name: &str, value: &str, ttl: i64) {
    let age = if value.is_empty() {
        "; Max-Age=0".to_owned()
    } else if ttl > 0 {
        format!("; Max-Age={ttl}")
    } else {
        String::new()
    };
    let h = format!("{name}={value}; Path=/; Secure; HttpOnly; SameSite=Strict{age}");
    res.headers_mut().append("set-cookie", h.parse().unwrap());
}
fn signed_in(value: &str, remember: bool) -> Response {
    let mut r = empty();
    send(
        &mut r,
        SESSION,
        value,
        if remember { TRUST.whole_seconds() } else { 0 },
    );
    r
}
fn browser_name(ua: &str) -> String {
    let first = |items: &[(&str, &'static str)]| {
        items.iter().find_map(|(k, v)| ua.contains(k).then_some(*v))
    };
    let os = first(&[
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("Macintosh", "Mac"),
        ("Windows", "Windows"),
        ("Linux", "Linux"),
    ])
    .unwrap_or("");
    let browser = first(&[
        ("Edg/", "Edge"),
        ("EdgiOS/", "Edge"),
        ("Firefox/", "Firefox"),
        ("FxiOS/", "Firefox"),
        ("Chrome/", "Chrome"),
        ("CriOS/", "Chrome"),
        ("Safari/", "Safari"),
    ])
    .unwrap_or("浏览器");
    format!("{os} {browser}").trim().into()
}
fn source(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("{}/64", Ipv6Addr::from(u128::from(ip) & (!0_u128 << 64))),
    }
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Input {
    code: String,
    ticket: String,
    remember: bool,
    kind: String,
    id: String,
    alias: String,
}
fn auth(s: &mut Sessions, path: &str, h: &HeaderMap, peer: SocketAddr, body: &[u8]) -> Response {
    let Ok(data) = serde_json::from_slice::<Input>(body) else {
        return error(400, FORMAT);
    };
    let login = cookie(h, SESSION);
    let flow = cookie(h, FLOW);
    let now = Time::now_utc();
    let name = browser_name(only(h, "user-agent").unwrap_or(""));
    let relog = |e| auth_error(e, "请重新登录。");
    let first = |e| auth_error(e, "请先登录。");
    match path {
        "/login" | "/auth/connect" => {
            let transfer = path == "/auth/connect";
            let (raw, why) = if transfer {
                (data.ticket, "连接已失效，请在管理 Mac 上重新打开启动器。")
            } else {
                (data.code, "登录码无效或已过期，请重新获取。")
            };
            let opts = Login {
                previous: login,
                name: &name,
                remember: data.remember,
            };
            s.exchange(&raw, &source(peer.ip()), transfer, opts, now)
                .map_or_else(|e| auth_error(e, why), |v| signed_in(&v, data.remember))
        }
        "/auth/trust" => s
            .trust(login, now)
            .map_or_else(relog, |v| signed_in(&v, true)),
        "/logout" => s.revoke(login).map_or_else(relog, |_| signed_in("", false)),
        "/auth/status" => result(&json!({"signedIn":s.lookup(login,now).is_some()})),
        "/auth/access" => s.access(login, now).map_or_else(first, |v| result(&v)),
        "/auth/rename" => s
            .rename(login, &data.id, &data.alias, now)
            .map_or_else(relog, |_| empty()),
        "/auth/remove" => s
            .remove(login, &data.kind, &data.id, now)
            .map_or_else(relog, |out| {
                let mut res = result(&json!({"signedOut":out}));
                if out {
                    send(&mut res, SESSION, "", 0)
                }
                res
            }),
        "/auth/login/start" | "/auth/register/start" => s
            .begin(
                login,
                flow,
                path == "/auth/register/start",
                data.remember,
                now,
            )
            .map_or_else(first, |(v, f)| {
                let mut res = result(&v);
                send(&mut res, FLOW, &f, LIFE);
                res
            }),
        "/auth/login/finish" | "/auth/register/finish" => {
            let mut res = match s.finish(
                login,
                flow,
                &name,
                path == "/auth/register/finish",
                body,
                now,
            ) {
                Err(e) => auth_error(e, "未能验证通行密钥，请重试或使用其他方式。"),
                Ok(None) => empty(),
                Ok(Some((v, remember))) => signed_in(&v, remember),
            };
            send(&mut res, FLOW, "", 0);
            res
        }
        _ => missing(),
    }
}
fn allowed(path: &str) -> bool {
    matches!(
        path,
        "/api/inventory"
            | "/api/nodes"
            | "/api/names"
            | "/api/candidates"
            | "/api/hostname"
            | "/api/resources"
            | "/api/projects"
            | "/api/revision"
            | "/api/chat"
            | "/api/chat/send"
            | "/api/status"
            | "/api/test"
            | "/api/save"
    )
}
fn media(name: &str) -> &'static str {
    if name.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if name.ends_with(".js") {
        "text/javascript; charset=utf-8"
    } else {
        "text/html; charset=utf-8"
    }
}
impl Gateway {
    pub(super) fn new(
        s: Sessions,
        origin: String,
        assets: PathBuf,
        backend: String,
        secret: String,
    ) -> io::Result<Arc<Self>> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(66))
            .pool_idle_timeout(Duration::from_secs(30))
            .build()
            .map_err(io::Error::other)?;
        Ok(Arc::new(Self {
            sessions: Mutex::new(s),
            network: Mutex::default(),
            origin,
            assets,
            backend,
            secret,
            client,
            slots: Semaphore::new(24),
        }))
    }
    fn valid(&self, login: &str) -> bool {
        self.sessions
            .lock()
            .is_ok_and(|s| s.lookup(login, Time::now_utc()).is_some())
    }
    fn page(&self, path: &str, login: &str) -> Response {
        let embedded: Option<&'static [u8]> = match path {
            "/login.js" => Some(include_bytes!("../../../deploy/web/login/login.js")),
            "/login.css" => Some(include_bytes!("../../../deploy/web/login/login.css")),
            "/access" => Some(include_bytes!("../../../deploy/web/login/index.html")),
            "/" if !self.valid(login) => {
                Some(include_bytes!("../../../deploy/web/login/index.html"))
            }
            _ => None,
        };
        if let Some(data) = embedded {
            return message(200, data, media(path));
        }
        if !self.valid(login) {
            return missing();
        }
        let name = match path {
            "/" => "index.html",
            "/style.css" | "/static/app.js" | "/static/scene.js" => &path[1..],
            _ => return missing(),
        };
        match read(&self.assets.join(name), 32 << 20, 0o002) {
            Ok(bytes) => message(200, bytes, media(name)),
            Err(_) => error(503, "网页资源暂时不可用。"),
        }
    }
    async fn forward(&self, path: &str, body: Bytes, login: &str) -> Response {
        let Ok(_slot) = self.slots.try_acquire() else {
            return error(503, "当前请求较多，请稍后再试。");
        };
        if serde_json::from_slice::<Value>(&body).is_err() {
            return error(400, FORMAT);
        }
        // Construct a fresh request. Never pass cookies, forward headers, or caller credentials.
        let Ok(mut res) = self
            .client
            .post(format!("{}{path}", self.backend))
            .header("origin", &self.backend)
            .header("content-type", "application/json")
            .bearer_auth(&self.secret)
            .body(body)
            .send()
            .await
        else {
            return error(502, "未收到中枢回复，请核实上次操作的结果。");
        };
        let bad = || error(502, "未收到有效的中枢回复。");
        if res.status().is_redirection() || res.content_length().is_some_and(|n| n > 8 << 20) {
            return bad();
        }
        let mut data = Vec::new();
        loop {
            match res.chunk().await {
                Ok(Some(b)) if data.len() + b.len() <= 8 << 20 => data.extend_from_slice(&b),
                Ok(None) => break,
                _ => return bad(),
            }
        }
        if serde_json::from_slice::<Value>(&data).is_err() {
            return bad();
        }
        if !self.valid(login) {
            return error(401, EXPIRED);
        }
        message(
            res.status().as_u16(),
            data,
            "application/json; charset=utf-8",
        )
    }
    async fn dispatch(&self, req: Request<Body>, peer: SocketAddr) -> Response {
        let (parts, body) = req.into_parts();
        let h = &parts.headers;
        let path = parts.uri.path();
        let host = self.origin.strip_prefix("https://").unwrap_or("");
        if !only(h, "host").is_some_and(|v| v == host || v.strip_suffix(":443") == Some(host))
            || parts.uri.authority().is_some()
            || path.contains('%')
        {
            return missing();
        }
        let login = cookie(h, SESSION);
        if path.starts_with("/links/") {
            if parts.method != "POST"
                || parts.uri.query().is_some()
                || only(h, "content-type") != Some("application/json")
                || ["origin", "cookie", "authorization", "content-encoding"]
                    .into_iter()
                    .any(|name| h.contains_key(name))
            {
                return missing();
            }
            let denied = || error(403, "设备回报未被接受。");
            let Ok(Ok(raw)) =
                tokio::time::timeout(Duration::from_secs(15), to_bytes(body, 4096)).await
            else {
                return denied();
            };
            let Ok(mut controls) = self.network.lock() else {
                return missing();
            };
            if if path.starts_with("/links/v1/roster") {
                controls.roster.is_none()
            } else {
                controls.network.is_none()
            } {
                return missing();
            }
            return controls.exchange(path, &raw, peer.ip()).map_or_else(
                |_| denied(),
                |out| message(200, out, "application/json; charset=utf-8"),
            );
        }
        match parts.method.as_str() {
            "GET" | "HEAD" => return self.page(path, login),
            "POST" => {
                if only(h, "origin") != Some(self.origin.as_str()) || parts.uri.query().is_some() {
                    return error(403, "请从本站发起请求。");
                }
            }
            _ => return missing(),
        }
        if only(h, "content-type")
            .and_then(|s| s.parse::<mime::Mime>().ok())
            .is_none_or(|m| m.essence_str() != "application/json")
            || h.contains_key("content-encoding")
        {
            return error(415, "需要 JSON 请求。");
        }
        #[cfg(test)]
        if path == "/fixture-restart" {
            return self.restart();
        }
        let sign = matches!(path, "/login" | "/logout") || path.starts_with("/auth/");
        let network = path.starts_with("/api/network/");
        if !sign && !network && !allowed(path) {
            return missing();
        }
        if !sign && !self.valid(login) {
            return error(401, if network { "请先登录。" } else { EXPIRED });
        }
        let limit = if matches!(path, "/auth/register/finish" | "/auth/login/finish") {
            32768
        } else if sign {
            512
        } else if network {
            1024
        } else {
            16384
        };
        let Ok(Ok(raw)) =
            tokio::time::timeout(Duration::from_secs(15), to_bytes(body, limit)).await
        else {
            return error(400, FORMAT);
        };
        if sign {
            let Ok(mut sessions) = self.sessions.lock() else {
                return auth_error(Error::Save, "");
            };
            return auth(&mut sessions, path, h, peer, &raw);
        }
        if network {
            let Ok(mut controls) = self.network.lock() else {
                return error(503, "网络设置尚未就绪。");
            };
            let Ok(s) = self.sessions.lock() else {
                return auth_error(Error::Save, "");
            };
            let now = Time::now_utc();
            let Some(user) = s.lookup(login, now) else {
                return error(401, "请先登录。");
            };
            return match controls.browser(path, &raw, user, now) {
                Ok(v) => result(&v),
                Err(403) => auth_error(Error::Verify, ""),
                Err(404) => missing(),
                Err(409) if path.contains("removal") => {
                    error(409, "退网预演已变化或过期，请重新核对影响。")
                }
                Err(409) if path.contains("roster") => {
                    error(409, "候选设备或名册版本已变化，请重新核对。")
                }
                Err(409) if path.contains("publishers") => {
                    error(409, "请刷新发布设备名册，核对设备身份、名称和当前状态。")
                }
                Err(409) => error(409, "请刷新策略，确认有两个节点近期连通所选入口。"),
                Err(503) if path.contains("roster") => {
                    error(503, "对照名册不可用，请核对本机状态。")
                }
                Err(503) if path.contains("publishers") => error(503, "发布设备名册暂时不可用。"),
                Err(503) => error(503, "网络设置尚未就绪。"),
                _ => error(400, "请检查请求字段。"),
            };
        }
        if !self.valid(login) {
            return error(401, EXPIRED);
        }
        self.forward(path, raw, login).await
    }
    pub(super) async fn handle(&self, req: Request<Body>, peer: SocketAddr) -> Response {
        let head = req.method() == "HEAD";
        let mut r = self.dispatch(req, peer).await;
        if head {
            *r.body_mut() = Body::empty()
        }
        for (name, value) in [
            ("cache-control", "private, no-store"),
            ("referrer-policy", "no-referrer"),
            ("x-frame-options", "DENY"),
            ("x-content-type-options", "nosniff"),
            ("x-robots-tag", "noindex, nofollow"),
            ("strict-transport-security", "max-age=86400"),
            ("cross-origin-opener-policy", "same-origin"),
            ("cross-origin-resource-policy", "same-origin"),
            (
                "content-security-policy",
                "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; object-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'",
            ),
        ] {
            r.headers_mut()
                .insert(name, HeaderValue::from_static(value));
        }
        r
    }
    pub(super) fn control(&self, req: Request<Body>) -> Response {
        if req.method() != "POST" || req.uri().query().is_some() {
            return missing();
        }
        let Ok(mut s) = self.sessions.lock() else {
            return error(503, "control unavailable");
        };
        let out = match req.uri().path() {
            "/issue" => s.issue(false, Time::now_utc()),
            "/handoff" => s.issue(true, Time::now_utc()),
            "/revoke-all" => s.revoke_all().map(|_| "ok".into()),
            _ => return missing(),
        };
        let mut res = out.map_or_else(
            |_| error(503, "control unavailable"),
            |s| message(200, format!("{s}\n"), "text/plain"),
        );
        res.headers_mut()
            .insert("cache-control", HeaderValue::from_static("no-store"));
        res
    }
}
