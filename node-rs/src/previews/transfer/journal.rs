//! Durable decisions. The spool also holds a copy of the last signed
//! event so that losing the final file cannot restore an earlier authority.
//! Only a single additional, linked event may repair a torn commit.
use super::*;

pub(super) const LAST: u32 = 4095;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    position: u32,
    previous: String,
    state: Statement,
    signature: String,
}

impl Event {
    fn message(&self) -> io::Result<Vec<u8>> {
        let mut bytes = b"clusterpilot preview decision v1\0".to_vec();
        serde_json::to_writer(&mut bytes, &(self.position, &self.previous, &self.state))?;
        Ok(bytes)
    }
    fn encode(
        key: &Ed25519KeyPair,
        position: u32,
        previous: String,
        state: Statement,
    ) -> io::Result<Vec<u8>> {
        let mut event = Self {
            position,
            previous,
            state,
            signature: String::new(),
        };
        event.signature = STANDARD.encode(key.sign(&event.message()?).as_ref());
        let raw = serde_json::to_vec(&event)?;
        require(raw.len() <= MAX_RECORD as usize)?;
        Ok(raw)
    }
}

pub(super) fn first(key: &Ed25519KeyPair, root: &Path, spool: &Path) -> io::Result<()> {
    let raw = Event::encode(key, 0, String::new(), Statement::default())?;
    create(&root.join("00000000.event"), &raw)?;
    File::open(root)?.sync_all()?;
    create(&spool.join(MARKER), &raw)
}

pub(super) fn replace(dir: &Path, name: &str, data: &[u8]) -> io::Result<()> {
    // A single writer holds both directory locks. A leftover scratch file
    // after a crash cannot be interpreted as an accepted decision.
    let pending = dir.join(".handoff.pending");
    match fs::symlink_metadata(&pending) {
        Ok(m) if m.is_file() => fs::remove_file(&pending)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        _ => return Err(invalid("unexpected transfer scratch entry")),
    }
    create(&pending, data)?;
    fs::rename(pending, dir.join(name))?;
    File::open(dir)?.sync_all()
}

impl Link {
    fn event(&self, pos: u32) -> io::Result<(Event, Vec<u8>)> {
        let raw = regular(&self.root.join(format!("{pos:08}.event")), MAX_RECORD)?;
        let event: Event = serde_json::from_slice(&raw)?;
        let signature = STANDARD
            .decode(&event.signature)
            .map_err(|_| invalid("decision signature"))?;
        UnparsedPublicKey::new(&ED25519, self.key.public_key().as_ref())
            .verify(&event.message()?, &signature)
            .map_err(|_| invalid("invalid decision"))?;
        let s = &event.state;
        require(
            event.position == pos
                && ((pos == 0 && event.previous.is_empty() && s == &Statement::default())
                    || (pos > 0
                        && lower_hex(&event.previous, 64)
                        && s.scope == self.scope
                        && s.at_ms <= millis()
                        && s.stage != Stage::Open)),
        )?;
        Ok((event, raw))
    }

    pub(super) fn verify_history(&self) -> io::Result<()> {
        let (pos, _) = self.load()?;
        let mut digest = String::new();
        for n in 0..=pos {
            let (event, raw) = self.event(n)?;
            require(event.previous == digest)?;
            digest = hex_digest(&raw);
        }
        Ok(())
    }

    pub(super) fn load(&self) -> io::Result<(u32, Statement)> {
        let mut count = 0u32;
        let mut last = 0u32;
        for entry in fs::read_dir(&self.root)? {
            let name = entry?.file_name();
            let Some(value) = name.to_str().and_then(|x| x.strip_suffix(".event")) else {
                continue;
            };
            require(value.len() == 8 && value.bytes().all(|n| n.is_ascii_digit()))?;
            let pos = value
                .parse::<u32>()
                .map_err(|_| invalid("invalid transfer sequence"))?;
            count += 1;
            last = last.max(pos);
            require(count <= LAST + 1 && last <= LAST)?;
        }
        require(count == last + 1)?;
        let (event, raw) = self.event(last)?;
        let floor = regular(&self.spool.join(MARKER), MAX_RECORD)?;
        if floor != raw {
            require(
                last > 0
                    && hex_digest(&floor) == event.previous
                    && self.event(last - 1)?.1 == floor,
            )?;
            // The event reached the log before its matching spool marker.
            self._lock.sync_all()?;
            replace(&self.spool, MARKER, &raw)?;
        }
        Ok((last, event.state))
    }

    pub(super) fn append(&self, pos: u32, state: Statement) -> io::Result<Proof> {
        require(pos < LAST)?;
        let (_, head) = self.event(pos)?;
        require(head == regular(&self.spool.join(MARKER), MAX_RECORD)?)?;
        let raw = Event::encode(&self.key, pos + 1, hex_digest(&head), state.clone())?;
        let name = format!("{:08}.event", pos + 1);
        require(
            matches!(fs::symlink_metadata(self.root.join(&name)),Err(e) if e.kind()==io::ErrorKind::NotFound),
        )?;
        replace(&self.root, &name, &raw)?;
        replace(&self.spool, MARKER, &raw)?;
        Proof::sign(state, &self.key)
    }
}
