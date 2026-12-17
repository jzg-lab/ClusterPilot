use super::*;
pub const ROSTER: &str = "clusterpilot/comparison/roster/v1\0";
pub const RECEIPT: &str = "clusterpilot/comparison/receipt/v1\0";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub network: String,
    pub controller: String,
    pub authority: String,
}
impl Pin {
    pub fn valid(&self) -> bool {
        label(&self.network) && label(&self.controller) && valid_key(&self.authority)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Roster {
    pub network: String,
    pub deployment: Deployment,
    pub report_keys: Map<String, String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    pub roster: Roster,
    pub signature: String,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub generation: u64,
    pub digest: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Receipt {
    pub network: String,
    pub node: String,
    pub incarnation: u64,
    pub boot: String,
    pub at_ms: i64,
    pub stored: Mark,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Local {
    pub node: String,
    pub incarnation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<Signed>,
}
impl Local {
    pub fn matches(&self, pin: &Pin, key: &str) -> bool {
        label(&self.node)
            && (1..=MAX).contains(&self.incarnation)
            && pin.valid()
            && self.current.as_ref().is_none_or(|c| {
                c.valid(pin)
                    && c.roster
                        .deployment
                        .hosts
                        .get(&self.node)
                        .is_some_and(|h| h.incarnation == self.incarnation)
                    && c.roster
                        .report_keys
                        .get(&self.node)
                        .is_some_and(|s| s == key)
            })
    }
}
impl Signed {
    pub fn valid(&self, pin: &Pin) -> bool {
        let r = &self.roster;
        if !pin.valid()
            || pin.network != r.network
            || pin.controller != r.deployment.controller
            || r.deployment.hosts.len() > 128
            || !message(ROSTER, r).is_ok_and(|m| verify(&pin.authority, &self.signature, &m))
        {
            return false;
        }
        let Ok(t) = Topology::new(r.deployment.clone()) else {
            return false;
        };
        let mut used = Set::from([&pin.authority]);
        r.report_keys.len() == t.members.len()
            && t.members.iter().all(|id| {
                r.report_keys
                    .get(id)
                    .is_some_and(|k| valid_key(k) && used.insert(k))
            })
    }
}
impl Roster {
    pub fn sign(self, key: &Ed25519KeyPair) -> io::Result<Signed> {
        let signature = STANDARD.encode(key.sign(&message(ROSTER, &self)?));
        Ok(Signed {
            roster: self,
            signature,
        })
    }
    pub fn mark(&self) -> Mark {
        Mark {
            generation: self.deployment.generation,
            digest: hex(&sha(&message(ROSTER, self).expect("serializable roster"))),
        }
    }
    pub fn extend(&self, old: &Self) -> bool {
        let (a, b) = (&self.deployment, &old.deployment);
        self.network == old.network
            && a.generation >= b.generation
            && a.hosts.len() >= b.hosts.len()
            && a.generation - b.generation == (a.hosts.len() - b.hosts.len()) as u64
            && a.controller == b.controller
            && a.contacts == b.contacts
            && a.admission_source == b.admission_source
            && a.publisher_relay == b.publisher_relay
            && b.hosts.iter().all(|(id, h)| {
                a.hosts.get(id) == Some(h) && self.report_keys.get(id) == old.report_keys.get(id)
            })
            && a.hosts.iter().all(|(id, h)| {
                b.hosts.contains_key(id)
                    || h.kind == "member" && h.incarnation == 1 && label(&h.domain)
            })
    }
    pub fn recognizes(&self, p: &Packet<Receipt>) -> bool {
        let r = &p.report;
        self.network == r.network
            && r.boot.len() == 24
            && r.at_ms > 0
            && self
                .deployment
                .hosts
                .get(&r.node)
                .is_some_and(|h| h.kind == "member" && h.incarnation == r.incarnation)
            && self
                .report_keys
                .get(&r.node)
                .is_some_and(|k| p.verifies(RECEIPT, k))
    }
    pub fn accepts(&self, p: &Packet<Receipt>, boot: &str, t: i64) -> bool {
        let m = &p.report;
        m.boot == boot
            && (t - 20000..=t + 5000).contains(&m.at_ms)
            && self.recognizes(p)
            && (m.stored == Mark::default()
                || m.stored == self.mark()
                || m.stored.generation > 0
                    && m.stored.generation < self.deployment.generation
                    && check_hex(&m.stored.digest, 64))
    }
}
