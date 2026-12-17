//! The issuer exports a sorted public subset only after matching every
//! running credential against the local restricted database.
use super::*;
use std::io::IsTerminal;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    pubkey: String,
    created_at_unix: i64,
    expiry_unix: i64,
    groups: Vec<String>,
    allowed_proxy_cidrs: Vec<String>,
    allow_relay: bool,
    reusable: bool,
    #[serde(default, rename = "secret")]
    _discard: Option<serde::de::IgnoredAny>,
}
struct Db(BTreeMap<String, Entry>);
impl<'de> Deserialize<'de> for Db {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Db;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("bounded membership database")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<Db, A::Error> {
                let mut rows = BTreeMap::new();
                while let Some((k, v)) = access.next_entry::<String, Entry>()? {
                    if rows.len() >= 256 || rows.insert(k, v).is_some() {
                        return Err(serde::de::Error::custom("duplicate or excessive entries"));
                    }
                }
                Ok(Db(rows))
            }
        }
        d.deserialize_map(Visitor)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    pub observed_unix: i64,
    pub members: Vec<Member>,
}
pub(super) fn commitment(rows: &[Member]) -> io::Result<String> {
    // Compatibility with the existing Python publisher, which recursively
    // sorts object keys before hashing this public roster.
    let mut ordered = rows.iter().collect::<Vec<_>>();
    ordered.sort_by(|a, b| a.id.cmp(&b.id));
    let canonical = ordered
        .into_iter()
        .map(|m| {
            let mut row = BTreeMap::new();
            row.insert("created_at_unix", json!(m.created_at_unix));
            row.insert("expiry_unix", json!(m.expiry_unix));
            row.insert("id", json!(m.id));
            row.insert("pubkey", json!(m.pubkey));
            row
        })
        .collect::<Vec<_>>();
    let mut data = b"ClusterPilot approved members v1\0".to_vec();
    serde_json::to_writer(&mut data, &canonical)?;
    Ok(sha(&data))
}
fn project(db: &[u8], live: &[u8], time: i64) -> io::Result<Snapshot> {
    let entries: Db = serde_json::from_slice(db)?;
    let runtime: RuntimeList = serde_json::from_slice(live)?;
    check(!entries.0.is_empty())?;
    let mut members = vec![];
    for (id, row) in entries.0 {
        check(
            row.groups.is_empty()
                && row.allowed_proxy_cidrs.is_empty()
                && !row.allow_relay
                && !row.reusable
                && row.expiry_unix > time,
        )?;
        members.push(Member {
            id,
            pubkey: row.pubkey,
            created_at_unix: row.created_at_unix,
            expiry_unix: row.expiry_unix,
        });
    }
    let mut p = Policy {
        network: "source".into(),
        version: 1,
        issued_unix: time,
        expires_unix: time + 1,
        members,
    };
    p.check("source", time).map_err(|_| invalid())?;
    // The database can contain longer original leases than the seven-day
    // projection. Compare actual expiry without truncation for this local check.
    p.expires_unix = i64::MAX;
    check(runtime.matches(&p, time))?;
    Ok(Snapshot {
        observed_unix: time,
        members: p.members,
    })
}
async fn inspect() -> io::Result<Snapshot> {
    let db = Path::new("/var/lib/clusterpilot-easytier/credentials.json");
    let start = now();
    let meta = db.symlink_metadata()?;
    check(meta.uid() == 0 && meta.mode() & 0o077 == 0)?;
    let data = read(db, (1 << 20) - 1)?;
    let live = run(
        Path::new("/opt/clusterpilot/bin/easytier-cli"),
        &["-p", "127.0.0.1:15888", "-o", "json", "credential", "list"],
        &[],
        3,
    )
    .await?;
    check(data == read(db, (1 << 20) - 1)? && (start..=start + 5).contains(&now()))?;
    project(&data, &live, start)
}
pub async fn source(args: &[String]) -> io::Result<()> {
    check(root() && args.len() == 1)?;
    if args[0] == "serve" {
        let dir = Path::new("/run/clusterpilot-admission-source");
        let meta = dir.symlink_metadata()?;
        check(
            dir.canonicalize()? == dir
                && meta.is_dir()
                && meta.uid() == 0
                && meta.mode() & 0o022 == 0,
        )?;
        let marker = dir.join("commitment");
        loop {
            match inspect().await {
                Ok(data) => atomic(&marker, commitment(&data.members)?.as_bytes(), 0o644)?,
                Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                    atomic(&marker, b"changed", 0o644)?
                }
                Err(_) => remove(&marker)?,
            }
            sleep(Duration::from_secs(15)).await
        }
    }
    let data = inspect().await?;
    match args[0].as_str() {
        "snapshot" if !io::stdout().is_terminal() => {
            io::stdout().write_all(&serde_json::to_vec(&json!(data))?)?
        }
        "commitment" => println!("{}", commitment(&data.members)?),
        "check" => println!("confirmed restricted members {}", data.members.len()),
        _ => return Err(invalid()),
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    #[test]
    fn public_fields_are_selected_before_exposure() {
        let v = json!({"groups":[],"allowed_proxy_cidrs":[],"allow_relay":false,"reusable":false,"expiry_unix":900000,"created_at_unix":90,"pubkey":STANDARD.encode([1;32]),"secret":"private"});
        let raw = serde_json::to_vec(&json!({"alpha":v})).unwrap();
        let mut live = json!({"credentials":[{"credential_id":"alpha","groups":[],"allowed_proxy_cidrs":[],"allow_relay":false,"reusable":false,"expiry_unix":900000}]});
        let rows = project(&raw, &serde_json::to_vec(&live).unwrap(), 100).unwrap();
        assert!(!json!(rows).to_string().contains("private"));
        assert!(
            project(
                format!(r#"{{"alpha":{v},"alpha":{v}}}"#).as_bytes(),
                &serde_json::to_vec(&live).unwrap(),
                100
            )
            .is_err()
        );
        live["credentials"][0]["allow_relay"] = json!(true);
        assert!(project(&raw, &serde_json::to_vec(&live).unwrap(), 100).is_err());
    }
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;
    #[test]
    fn approved_roster_digest_matches_legacy_sorted_python_json() {
        let rows = vec![
            Member {
                id: "C".into(),
                pubkey: "AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA=".into(),
                created_at_unix: 1797400001,
                expiry_unix: 1798000000,
            },
            Member {
                id: "B".into(),
                pubkey: "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=".into(),
                created_at_unix: 1797400000,
                expiry_unix: 1798000000,
            },
        ];
        assert_eq!(
            commitment(&rows).unwrap(),
            "3690c8a649334e6dfc25d0f05e49c6516134f63aa62ab9722ca69cfec0998246"
        );
    }
}
