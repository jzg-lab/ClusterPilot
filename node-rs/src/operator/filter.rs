//! Linux only, dedicated per-installation IPv4 TUN. Fail closed on ambiguous
//! ownership or missing readback, and never modify another interface.
use super::*;
use std::{collections::BTreeSet, net::Ipv4Addr};
#[derive(Default)]
pub(super) struct Guard {
    installed: bool,
    version: u64,
    refresh: Option<Instant>,
    stopping: bool,
}
fn nft(args: &[&str], input: &str) -> Result<Vec<u8>> {
    process::output(
        process::command("/usr/sbin/nft").args(args),
        2,
        Some(input.as_bytes()),
        None,
    )
    .map_err(|_| bad("failed to apply or inspect dedicated overlay filter"))
}
fn rows(raw: &[u8]) -> Result<Vec<Value>> {
    #[derive(Deserialize)]
    struct Nft {
        nftables: Vec<Value>,
    }
    Ok(serde_json::from_slice::<Nft>(raw)
        .map_err(|_| bad("invalid nftables readback"))?
        .nftables)
}
fn owner(raw: &[u8], table: &str, iface: &str) -> Result<()> {
    let foreign = || bad("unexpected filter table already exists");
    let mut required = vec![
        "table",
        "set",
        "input",
        "forward",
        "input/iifname/return",
        "input/iifname/return",
        "input/iifname/drop",
        "forward/iifname/drop",
        "forward/oifname/drop",
    ];
    for row in rows(raw)? {
        let m = row
            .as_object()
            .filter(|o| o.len() == 1)
            .ok_or_else(foreign)?;
        let (kind, v) = m.iter().next().unwrap();
        if kind == "metainfo" {
            continue;
        }
        if v["family"] != "inet" || (kind != "table" && v["table"] != table) {
            return Err(foreign());
        }
        let k = match kind.as_str() {
            "table" if v["name"] == table => "table".into(),
            "set" if v["name"] == "peers" && v["type"] == "ipv4_addr" => "set".into(),
            "chain"
                if v["type"] == "filter"
                    && v["name"] == v["hook"]
                    && v["prio"] == -25
                    && matches!(text(&v["name"]), "input" | "forward") =>
            {
                text(&v["name"]).to_owned()
            }
            "rule" => {
                let expr = v["expr"]
                    .as_array()
                    .filter(|a| a.len() >= 2)
                    .ok_or_else(foreign)?;
                let check = &expr[0]["match"];
                if check["op"] != "==" || check["right"] != iface {
                    return Err(foreign());
                }
                let end = expr.last().unwrap();
                let verdict = if end.get("return").is_some() && expr.len() >= 4 {
                    let s = &expr[2]["match"];
                    if s["op"] != "=="
                        || s["right"] != "@peers"
                        || s["left"]["payload"]["protocol"] != "ip"
                        || s["left"]["payload"]["field"] != "saddr"
                    {
                        return Err(foreign());
                    }
                    "return"
                } else if end.get("drop").is_some()
                    && (expr.len() == 2 || expr.len() == 3 && expr[1].get("counter").is_some())
                {
                    "drop"
                } else {
                    return Err(foreign());
                };
                format!(
                    "{}/{}/{}",
                    text(&v["chain"]),
                    text(&check["left"]["meta"]["key"]),
                    verdict
                )
            }
            _ => return Err(foreign()),
        };
        let i = required.iter().position(|&s| s == k).ok_or_else(foreign)?;
        required.swap_remove(i);
    }
    if !required.is_empty() {
        return Err(foreign());
    }
    Ok(())
}
fn peers(table: &str) -> Result<BTreeSet<Ipv4Addr>> {
    parse_peers(
        &nft(&["-j", "list", "set", "inet", table, "peers"], "")?,
        table,
    )
}
fn parse_peers(raw: &[u8], table: &str) -> Result<BTreeSet<Ipv4Addr>> {
    let mut set = BTreeSet::new();
    let mut found = false;
    for row in rows(raw)? {
        let Some(s) = row.get("set") else { continue };
        if found
            || s["family"] != "inet"
            || s["table"] != table
            || s["name"] != "peers"
            || s["type"] != "ipv4_addr"
        {
            return Err(bad("unexpected overlay allow set"));
        }
        found = true;
        if let Some(entries) = s.get("elem") {
            for e in entries.as_array().ok_or_else(|| bad("invalid allow set"))? {
                let ip = text(&e["elem"]["val"])
                    .parse()
                    .map_err(|_| bad("invalid overlay address"))?;
                if !set.insert(ip) {
                    return Err(bad("duplicate address"));
                }
            }
        }
    }
    if !found {
        return Err(bad("missing overlay allow set"));
    }
    Ok(set)
}
fn table(c: &Config) -> String {
    format!("cp_node_{}", &sha(c.instance.as_bytes())[..16])
}
fn batch(
    c: &Config,
    s: &[mesh::Source],
    first: bool,
    t: i64,
) -> Result<(String, BTreeSet<Ipv4Addr>)> {
    let table = table(c);
    let iface = c.iface();
    let ip = c.ip;
    let port = c.sync;
    let mut data = if first {
        format!(
            r#"create table inet {table}
add set inet {table} peers {{ type ipv4_addr; flags timeout; }}
add chain inet {table} input {{ type filter hook input priority -25; policy accept; }}
add rule inet {table} input iifname "{iface}" ip daddr {ip} ip saddr @peers tcp dport {port} return
add rule inet {table} input iifname "{iface}" ip daddr {ip} ip saddr @peers meta l4proto tcp ct direction reply ct state established return
add rule inet {table} input iifname "{iface}" counter drop
add chain inet {table} forward {{ type filter hook forward priority -25; policy accept; }}
add rule inet {table} forward iifname "{iface}" drop
add rule inet {table} forward oifname "{iface}" drop
"#
        )
    } else {
        format!("flush set inet {table} peers\n")
    };
    let mut expected = BTreeSet::new();
    for src in s {
        let addr = src.ipv4;
        if !addr.is_private() || addr == ip || expected.contains(&addr) {
            return Err(bad("invalid peer set"));
        }
        let ttl = (src.expires_unix - t - 1).min(15);
        if ttl > 0 {
            data.push_str(&format!(
                "add element inet {table} peers {{ {addr} timeout {ttl}s }}\n"
            ));
            expected.insert(addr);
        }
    }
    Ok((data, expected))
}
impl Guard {
    pub fn stop(&mut self, c: &Config) -> Result<()> {
        if !c.native && !self.installed {
            return Ok(());
        }
        self.refresh = None;
        self.stopping = true;
        let table = table(c);
        let iface = c.iface();
        let mut present = false;
        for r in rows(&nft(&["-j", "list", "tables"], "")?)? {
            if !r.is_object() {
                return Err(bad("invalid nftables table entry"));
            }
            if let Some(t) = r.get("table") {
                if text(&t["family"]).is_empty() || text(&t["name"]).is_empty() {
                    return Err(bad("invalid nftables table name"));
                }
                if t["family"] == "inet" && t["name"] == table {
                    present = true
                }
            }
        }
        if present {
            owner(
                &nft(&["-j", "list", "table", "inet", &table], "")?,
                &table,
                &iface,
            )?;
            nft(&["-f", "-"], &format!("flush set inet {table} peers\n"))?;
            if !peers(&table)?.is_empty() {
                return Err(bad("could not confirm empty overlay allow set"));
            }
        }
        for entry in fs::read_dir("/sys/class/net")? {
            if entry?.file_name() == std::ffi::OsStr::new(&iface) {
                return Err(bad("overlay interface remains, cannot confirm teardown"));
            }
        }
        if present {
            nft(&["delete", "table", "inet", &table], "")?;
        }
        self.installed = false;
        self.stopping = false;
        Ok(())
    }
    pub fn update(&mut self, c: &Config, s: &Snapshot) -> Result<()> {
        if !c.native {
            return Ok(());
        }
        if self.stopping {
            return Err(bad("previous overlay filter shutdown is not confirmed"));
        }
        if self.installed
            && self.version == s.status.head.version
            && self.refresh.is_some_and(|r| r > Instant::now())
        {
            return Ok(());
        }
        if !self.installed {
            self.stop(c)?
        }
        let name = table(c);
        if self.installed {
            owner(
                &nft(&["-j", "list", "table", "inet", &name], "")?,
                &name,
                &c.iface(),
            )?
        }
        let (data, expected) = batch(c, &s.ingress.sources, !self.installed, now())?;
        nft(&["-f", "-"], &data)?;
        self.installed = true;
        if peers(&name)? != expected {
            return Err(bad("kernel addresses differ from signed set"));
        }
        self.version = s.status.head.version;
        self.refresh = Some(Instant::now() + Duration::from_secs(4));
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_ownership_rejected() {
        for doc in [
            json!({}),
            json!({"nftables":[]}),
            json!({"nftables":[{"table":{"family":"inet","name":"cp"}}]}),
            json!({"nftables":[{"chain":{"family":"inet","table":"cp","hook":"forward","name":"forward","type":"filter","prio":-20}}]}),
        ] {
            assert!(owner(doc.to_string().as_bytes(), "cp", "cp0").is_err())
        }
    }
    #[test]
    fn empty_must_be_proved() {
        let mut v = json!({"nftables":[{"set":{"family":"inet","table":"cp","type":"ipv4_addr","name":"peers"}}]});
        assert!(
            parse_peers(v.to_string().as_bytes(), "cp")
                .unwrap()
                .is_empty()
        );
        v["nftables"][0]["set"]["elem"] = json!([{"elem":{"val":"192.168.1.1"}}]);
        assert_eq!(
            parse_peers(v.to_string().as_bytes(), "cp").unwrap().len(),
            1
        );
        assert!(parse_peers(v.to_string().as_bytes(), "foreign").is_err());
        v["nftables"][0]["set"]["elem"] = json!([{}]);
        assert!(parse_peers(v.to_string().as_bytes(), "cp").is_err());
    }
}
