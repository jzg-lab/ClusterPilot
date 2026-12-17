//! Preserve the opt-in local transport binding for legacy installations.
//! Only two locally provisioned targets. The order cannot supply an address.
use super::*;
#[cfg(target_os = "macos")]
use tokio::net::{TcpListener, TcpSocket, TcpStream};
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Config {
    manager: Ipv4Addr,
}
#[cfg(target_os = "macos")]
async fn interfaces() -> io::Result<Vec<(String, std::num::NonZeroU32)>> {
    use nix::net::if_::{InterfaceFlags as Flags, if_nametoindex};
    let mut names = std::collections::BTreeSet::new();
    for i in nix::ifaddrs::getifaddrs()? {
        if i.flags.contains(Flags::IFF_UP | Flags::IFF_RUNNING)
            && !i
                .flags
                .intersects(Flags::IFF_LOOPBACK | Flags::IFF_POINTOPOINT)
            && i.interface_name
                .strip_prefix("en")
                .is_some_and(|s| s.parse::<u16>().is_ok())
            && i.address
                .as_ref()
                .and_then(|a| a.as_sockaddr_in())
                .is_some_and(|a| {
                    !a.ip().is_link_local() && !a.ip().is_unspecified() && !a.ip().is_loopback()
                })
        {
            names.insert(i.interface_name);
        }
    }
    let mut out = Vec::new();
    for name in names {
        let Ok(Ok(cmd)) = timeout(
            Duration::from_secs(1),
            tokio::process::Command::new("/sbin/route")
                .args(["-n", "get", "-ifscope", &name, "default"])
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("LANG", "C")
                .kill_on_drop(true)
                .output(),
        )
        .await
        else {
            continue;
        };
        if cmd.status.success()
            && String::from_utf8_lossy(&cmd.stdout)
                .split_whitespace()
                .collect::<Vec<_>>()
                .windows(2)
                .any(|pair| pair == ["interface:", &name])
            && let Some(index) = if_nametoindex(name.as_str())
                .ok()
                .and_then(std::num::NonZeroU32::new)
        {
            out.push((name, index))
        }
    }
    Ok(out)
}
#[cfg(target_os = "macos")]
async fn dial(target: std::net::SocketAddr) -> io::Result<TcpStream> {
    let interfaces = interfaces().await?;
    let count = interfaces.len() as u64;
    for (_, index) in interfaces {
        let sock = TcpSocket::new_v4()?;
        socket2::SockRef::from(&sock).bind_device_by_index_v4(Some(index))?;
        if let Ok(Ok(io)) = timeout(Duration::from_millis(5000 / count), sock.connect(target)).await
        {
            return Ok(io);
        }
    }
    Err(bad())
}
#[cfg(target_os = "macos")]
async fn pump(
    mut from: tokio::net::tcp::ReadHalf<'_>,
    mut to: tokio::net::tcp::WriteHalf<'_>,
) -> io::Result<()> {
    let mut buf = vec![0u8; 32768];
    loop {
        let n = timeout(Duration::from_secs(90), from.read(&mut buf)).await??;
        if n == 0 {
            return Ok(());
        }
        timeout(Duration::from_secs(15), to.write_all(&buf[..n])).await??;
    }
}
#[cfg(target_os = "macos")]
async fn serve(listener: TcpListener, target: std::net::SocketAddr) {
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(3));
    while let Ok((mut local, _)) = listener.accept().await {
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            continue;
        };
        tokio::spawn(async move {
            let _permit = permit;
            if let Ok(Ok(mut upstream)) = timeout(Duration::from_secs(6), dial(target)).await {
                let (a, b) = local.split();
                let (c, d) = upstream.split();
                tokio::select! {_=pump(a,d)=>{},_=pump(c,b)=>{}}
            }
        });
    }
}
pub(super) async fn setup(c: &Endpoints, serve_mode: bool) -> io::Result<Option<Ipv4Addr>> {
    let path = Path::new("physical.json");
    if c.role != "Mac"
        || matches!(path.symlink_metadata(),Err(e) if e.kind()==io::ErrorKind::NotFound)
    {
        return Ok(None);
    }
    let cfg: Config = file(path, 2048, true)?;
    if !cfg!(target_os = "macos")
        || [c.primary, c.relay].contains(&cfg.manager)
        || [cfg.manager, c.primary, c.relay].iter().any(|v| {
            let [x, y, ..] = v.octets();
            !routable(*v)
                || x == 0
                || x >= 240
                || x == 100 && (64..=127).contains(&y)
                || x == 198 && (18..=19).contains(&y)
        })
    {
        return Err(bad());
    }
    #[cfg(target_os = "macos")]
    if serve_mode {
        let a = TcpListener::bind(("127.0.0.1", 27461)).await?;
        let b = TcpListener::bind(("127.0.0.1", 27462)).await?;
        tokio::spawn(serve(a, (c.primary, 11010).into()));
        tokio::spawn(serve(b, (c.relay, 21776).into()));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = serve_mode;
    Ok(Some(cfg.manager))
}
pub(super) async fn http(manager: Option<Ipv4Addr>) -> io::Result<reqwest::Client> {
    if let Some(ip) = manager {
        #[cfg(target_os = "macos")]
        {
            let (name, _) = interfaces().await?.into_iter().next().ok_or_else(bad)?;
            return client()
                .interface(&name)
                .resolve("cluster.aglearn.ai", (ip, 443).into())
                .build()
                .map_err(|_| bad());
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = ip;
            return Err(bad());
        }
    }
    client().build().map_err(|_| bad())
}
