//! Update only the local, per-peer TCP forwards in a supervised no-TUN
//! instance. Neither a remote request nor the CLI supplies a destination.
use super::*;
use observe::Observer;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};

type Rules = BTreeSet<(SocketAddrV4, SocketAddrV4)>;

fn expected(plan: &Plan, me: &str, base: u16) -> Result<Rules> {
    let subnet = plan.device(me)?.ipv4.octets();
    let mut rules = Rules::new();
    for peer in plan.devices.iter().filter(|d| d.id != me) {
        let octets = peer.ipv4.octets();
        if octets[..3] != subnet[..3] || peer.sync.port() < 1024 {
            return Err(bad("unexpected forwarding destination"));
        }
        let bind = SocketAddrV4::new(Ipv4Addr::LOCALHOST, base + u16::from(octets[3]));
        let destination = SocketAddrV4::new(peer.ipv4, peer.sync.port());
        rules.insert((bind, destination));
    }
    Ok(rules)
}

fn parse_rules(raw: &[u8]) -> Result<Rules> {
    #[derive(Deserialize)]
    struct Address {
        port: u16,
        ip: HashMap<String, HashMap<String, u32>>,
    }
    impl Address {
        fn socket(&self) -> Result<SocketAddrV4> {
            let ip = self
                .ip
                .get("Ipv4")
                .and_then(|v| v.get("addr"))
                .ok_or_else(|| bad("expected IPv4 address in forwarding rules"))?;
            Ok(SocketAddrV4::new(Ipv4Addr::from(*ip), self.port))
        }
    }
    #[derive(Deserialize)]
    struct Rule {
        bind_addr: Address,
        dst_addr: Address,
        socket_type: u8,
    }
    #[derive(Deserialize)]
    struct List {
        cfgs: Vec<Rule>,
    }
    let mut result = Rules::new();
    for entry in serde_json::from_slice::<List>(raw)?.cfgs {
        let pair = (entry.bind_addr.socket()?, entry.dst_addr.socket()?);
        if entry.socket_type != 0 || *pair.0.ip() != Ipv4Addr::LOCALHOST || !result.insert(pair) {
            return Err(bad("unexpected TCP forward or duplicate"));
        }
    }
    Ok(result)
}

pub(super) fn refresh(dir: &Path, instance: &str, previous: &str, digest: &str) -> Result<Value> {
    let (ctx, before, after) = {
        let store = Store::open(dir)?;
        let ctx = Context::new(&store)?;
        let base = wire::forwards(dir)?.ok_or_else(|| bad("no local forwarding profile"))?;
        let me = &ctx.local.id;
        let old = store
            .chain
            .iter()
            .rev()
            .find(|item| item.plan().digest().is_ok_and(|v| v == previous))
            .ok_or_else(|| bad("prior forwarding decision not found"))?
            .plan();
        ctx.plan.live(crate::now())?;
        if !id(instance)
            || store.state.head.digest != digest
            || !ctx.local.registered(old)
            || ctx.plan.publisher(me)
            || old.publisher(me)
            || ctx.plan.device(me)? != old.device(me)?
            || !old.contacts.iter().filter(|c| c.id != *me).eq(ctx
                .plan
                .contacts
                .iter()
                .filter(|c| c.id != *me))
        {
            return Err(bad("local topology changed, full reconfiguration required"));
        }
        let before = expected(old, me, base)?;
        let after = expected(&ctx.plan, me, base)?;
        (ctx, before, after)
    };
    let observer: Observer = decode(&dir.join("observer.json"))?;
    let me = ctx.plan.device(&ctx.local.id)?;
    let local = observer.local(me)?;
    let observed = || parse_rules(&observer.run(&["-i", instance, "port-forward", "list"])?);
    if observed()? != before {
        return Err(bad(
            "live forwarding state differs from previous signed decision",
        ));
    }
    let mut removed = 0;
    let mut added = 0;
    for (bind, destination) in before.difference(&after) {
        observer.run(&[
            "-i",
            instance,
            "port-forward",
            "remove",
            "tcp",
            &bind.to_string(),
            &destination.to_string(),
        ])?;
        // A stale listener, or an unrelated process owning this bind, cannot
        // be counted as a successful update just because list has changed.
        drop(TcpListener::bind(bind)?);
        removed += 1;
    }
    for (bind, destination) in after.difference(&before) {
        drop(TcpListener::bind(bind)?);
        observer.run(&[
            "-i",
            instance,
            "port-forward",
            "add",
            "tcp",
            &bind.to_string(),
            &destination.to_string(),
        ])?;
        if !matches!(TcpListener::bind(bind), Err(e) if e.kind() == std::io::ErrorKind::AddrInUse) {
            return Err(bad("forward configured without an active listener"));
        }
        added += 1;
    }
    if observed()? != after
        || observer.local(me)? != local
        || Store::open(dir)?.participant()? != &ctx.plan
    {
        return Err(bad("forwarding state or identity changed during update"));
    }
    Ok(json!({"head":Head::of(&ctx.plan)?, "added":added, "removed":removed}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forward_set_uses_only_the_signed_address_and_sync_port() {
        let lab = crate::network::tests::Fixture::new();
        let plan = lab.owner.plan().unwrap();
        let before = expected(plan, "host1", 13000).unwrap();
        let mut changed = plan.clone();
        changed.devices[3].ipv4 = "10.10.1.22".parse().unwrap();
        let after = expected(&changed, "host1", 13000).unwrap();
        assert_eq!(before.intersection(&after).count(), 4);
        assert!(after.contains(&(
            "127.0.0.1:13022".parse().unwrap(),
            "10.10.1.22:8004".parse().unwrap()
        )));
        changed.devices[3].ipv4 = "10.10.2.22".parse().unwrap();
        assert!(expected(&changed, "host1", 13000).is_err());
    }
    #[test]
    fn easytier_forward_list_must_be_unambiguous() {
        let mut data = json!({"cfgs":[{"bind_addr":{"port":18603,"ip":{"Ipv4":{"addr":2130706433}}},
            "dst_addr":{"port":18200,"ip":{"Ipv4":{"addr":181745153}}},"socket_type":0}]});
        let parse = |v: &Value| parse_rules(&serde_json::to_vec(v).unwrap());
        assert_eq!(
            parse(&data).unwrap().into_iter().next().unwrap(),
            (
                "127.0.0.1:18603".parse().unwrap(),
                "10.213.54.1:18200".parse().unwrap()
            )
        );
        assert!(parse(&json!({"cfgs":[data["cfgs"][0],data["cfgs"][0]]})).is_err());
        data["cfgs"][0]["socket_type"] = json!(1);
        assert!(parse(&data).is_err());
        data["cfgs"][0]["socket_type"] = json!(0);
        data["cfgs"][0]["bind_addr"]["ip"]["Ipv4"]["addr"] = json!(0);
        assert!(parse(&data).is_err());
    }
}
