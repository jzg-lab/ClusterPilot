use super::{
    http::{Gateway, error, result},
    owner::{Error, Login, Sessions},
    server::{Entry, serve_io},
};
use axum::{Router, body::Body, http::Request, response::Response};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};
use time::{Duration, OffsetDateTime as Time, format_description::well_known::Rfc3339};
use tokio::{io::AsyncWriteExt, net::TcpListener, process::Command, time::timeout};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer},
};

impl Gateway {
    pub(super) fn restart(&self) -> Response {
        let mut current = self.sessions.lock().unwrap();
        let path = current.path.clone();
        *current = Sessions::open(path, "localhost", &self.origin).unwrap();
        axum::http::StatusCode::NO_CONTENT.into_response()
    }
}
use axum::response::IntoResponse;
fn open(path: &Path) -> Sessions {
    Sessions::open(path.to_path_buf(), "localhost", "https://localhost").unwrap()
}
#[test]
fn restart_and_revocation() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("owner.json");
    let mut s = open(&file);
    let now = Time::now_utc();
    let opts = Login {
        previous: "",
        name: "Linux",
        remember: true,
    };
    let code = s.issue(false, now).unwrap();
    let first = s.exchange(&code, "A", false, opts, now).unwrap();
    assert_eq!(s.exchange(&code, "B", false, opts, now), Err(Error::Denied));
    let ticket = s.issue(true, now).unwrap();
    let second = s
        .exchange(
            &ticket,
            "C",
            true,
            Login {
                remember: false,
                ..opts
            },
            now,
        )
        .unwrap();
    assert!(s.verified(&second, now).is_ok());
    assert!(s.lookup(&first, now - Duration::seconds(1)).is_none());
    assert!(s.lookup(&first, now + Duration::days(30)).is_none());
    let mut s = open(&file);
    assert!(s.lookup(&second, now).is_none());
    assert!(s.lookup(&first, now).is_some());
    assert!(matches!(s.verified(&first, now), Err(Error::Verify)));
    assert_eq!(s.remove(&first, "others", "", now), Err(Error::Verify));
    let body = s.access(&first, now).unwrap().to_string();
    for forbidden in ["digest", "handle", "credential", first.as_str()] {
        assert!(!body.contains(forbidden))
    }
    s.revoke_all().unwrap();
    assert!(open(&file).lookup(&first, now).is_none());
}
#[test]
fn private_owner_state_and_grant_frequency() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("owner.json");
    let mut s = open(&file);
    let now = Time::now_utc();
    let opts = Login {
        previous: "",
        name: "Linux",
        remember: true,
    };
    let code = s.issue(false, now).unwrap();
    for _ in 0..8 {
        assert_eq!(
            s.exchange("wrong", "A", false, opts, now),
            Err(Error::Denied)
        )
    }
    assert_eq!(
        s.exchange(&code, "A", false, opts, now),
        Err(Error::Limited)
    );
    assert_eq!(
        s.exchange(&code, "B", false, opts, now + Duration::minutes(5)),
        Err(Error::Denied)
    );
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    assert!(Sessions::open(file, "localhost", "https://localhost").is_err());
}
async fn backend(req: Request<Body>) -> Response {
    let headers = req.headers();
    if headers["authorization"] != "Bearer local-test"
        || headers.contains_key("cookie")
        || headers.contains_key("x-forwarded-for")
        || headers.contains_key("forwarded")
    {
        return error(401, "bad headers");
    }
    let now = Time::now_utc();
    let stamp = now.format(&Rfc3339).unwrap();
    let revision = json!({"branch":"main","commit":"e".repeat(40)});
    match req.uri().path() {
        "/api/inventory" => result(
            &json!({"source":"A","agent":"management","nodes":[{"id":"C","projects":[{"project":"ClusterPilot","node":"C"}],"kind":"server","agents":["management"],"link":"direct"}],"names":{"C":"测试设备"},"at":now.unix_timestamp()}),
        ),
        "/api/projects" => result(
            &json!({"source":"A","agent":"management","project":"ClusterPilot","node":"C","rows":[
 {"request_id":"a".repeat(32),"at":stamp,"sampled_at":stamp,"result":"ok","change":"commit_changed","revision":revision},
 {"request_id":"b".repeat(32),"at":(now-Duration::minutes(1)).format(&Rfc3339).unwrap(),"result":"request_expired"}]}),
        ),
        "/api/revision" => result(
            &json!({"project":"ClusterPilot","node":"C","sampled_at":stamp,"request_id":"a".repeat(32),"revision":revision}),
        ),
        "/api/status" => axum::response::Redirect::temporary("/api/inventory").into_response(),
        "/api/chat" => Body::from(vec![b' '; (8 << 20) + 1]).into_response(),
        _ => error(404, "not found"),
    }
}
async fn fixture(path: PathBuf, site: &str) -> Arc<Gateway> {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(socket, Router::new().fallback(backend))
            .await
            .unwrap();
    });
    let state = Sessions::open(path, "localhost", site).unwrap();
    Gateway::new(
        state,
        site.into(),
        "../ui/web-dist".into(),
        format!("http://{addr}"),
        "local-test".into(),
    )
    .unwrap()
}
#[tokio::test]
async fn http_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let site = "https://localhost";
    let gate = fixture(dir.path().join("owner.json"), site).await;
    let peer = "127.0.0.1:3322".parse().unwrap();
    let request = |path: &str| {
        Request::post(path)
            .header("host", "localhost")
            .header("content-type", "application/json")
            .header("origin", site)
    };
    for (path, status) in [
        ("/issue", 404),
        ("/handoff", 404),
        ("/revoke-all", 404),
        ("/api/inventory", 401),
        ("/api/inventory?q=1", 403),
        ("/links/v1/check", 404),
    ] {
        let r = gate
            .handle(request(path).body(Body::from("{}")).unwrap(), peer)
            .await;
        assert_eq!(r.status(), status);
        assert_eq!(r.headers()["cache-control"], "private, no-store")
    }
    let req = request("/login")
        .header("origin", site)
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(gate.handle(req, peer).await.status(), 403);
    let code = gate
        .sessions
        .lock()
        .unwrap()
        .issue(false, Time::now_utc())
        .unwrap();
    let login = gate
        .handle(
            request("/login")
                .body(Body::from(json!({"code":code}).to_string()))
                .unwrap(),
            peer,
        )
        .await;
    assert_eq!(login.status(), 204);
    let cookie = login.headers()["set-cookie"].to_str().unwrap();
    for attr in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/"] {
        assert!(cookie.contains(attr))
    }
    for (path, status) in [
        ("/api/inventory", 200),
        ("/api/status", 502),
        ("/api/chat", 502),
    ] {
        let req = request(path)
            .header("cookie", cookie)
            .header("authorization", "untrusted")
            .header("x-forwarded-for", "example")
            .body(Body::from("{}"))
            .unwrap();
        assert_eq!(gate.handle(req, peer).await.status(), status);
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires npm run build:web --prefix ui and Chrome"]
#[allow(deprecated)] // Test CA only. Match the gateway’s ring provider.
async fn browser_login() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("owner.json");
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let site = format!("https://localhost:{}", socket.local_addr().unwrap().port());
    let gate = fixture(file.clone(), &site).await;
    let args = {
        let mut s = gate.sessions.lock().unwrap();
        json!({"site":site,"ticket":s.issue(true,Time::now_utc()).unwrap(),"code":s.issue(false,Time::now_utc()).unwrap()})
    };
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![cert.cert.der().clone()],
        PrivatePkcs8KeyDer::from(cert.key_pair.serialize_der()).into(),
    )
    .unwrap();
    let accept = TlsAcceptor::from(Arc::new(config));
    let server = tokio::spawn(async move {
        while let Ok((io, peer)) = socket.accept().await {
            let gate = gate.clone();
            let accept = accept.clone();
            tokio::spawn(async move {
                if let Ok(stream) = accept.accept(io).await {
                    serve_io(stream, Entry::Secure(peer), gate).await;
                }
            });
        }
    });
    let mut child = Command::new("node")
        .arg("../tests/check_web.cjs")
        .stdin(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(args.to_string().as_bytes())
        .await
        .unwrap();
    let exit = timeout(std::time::Duration::from_secs(100), child.wait())
        .await
        .unwrap()
        .unwrap();
    server.abort();
    assert!(exit.success());
    let state: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(state["keys"], json!([]));
    assert_eq!(state["browsers"], json!([]));
}
