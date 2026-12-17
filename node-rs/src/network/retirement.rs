//! A retired device may attest to the first decision excluding its key.
//! This one-purpose receipt cannot vote, enroll, synchronize or prove that
//! the old process has stopped. It can travel over a separate operator path.
use super::*;
use std::time::{Duration, Instant};

pub(crate) const DRAIN: Duration = Duration::from_millis(800);

// The local forward mapping is stable for this installation. Native TUN
// nodes have no such file. Its advisory lock is separate from the store lock
// and vanishes on a crash. A notification must never delay membership commit.
pub(super) fn hold_forward(dir: &Path) -> Option<File> {
    let file = File::open(dir.join("forward-base.json")).ok()?;
    file.try_lock_shared().ok()?;
    Some(file)
}

pub(super) fn draining(dir: &Path) -> bool {
    File::open(dir.join("forward-base.json"))
        .is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

// Called only on the synchronous supervisor thread. No store lock is held.
pub(crate) fn finish_forward(dir: &Path) {
    let end = Instant::now() + DRAIN;
    while Instant::now() < end && draining(dir) {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn removal<'a>(s: &'a Store, who: &str, incarnation: u64) -> Result<(&'a Device, Head, i64)> {
    for pair in s.chain.windows(2) {
        if let Some(prior) = pair[0].plan().get(who)
            && prior.incarnation == incarnation
            && pair[1]
                .plan()
                .get(who)
                .is_none_or(|d| d.public != prior.public)
        {
            let removed = pair[1].plan();
            return Ok((prior, Head::of(removed)?, removed.issued_unix));
        }
    }
    Err(bad("no signed retirement for this identity"))
}

pub(super) fn issue(s: &Store) -> Result<Receipt> {
    if s.local.registered(s.plan()?) {
        return Err(bad("current members cannot attest to retirement"));
    }
    let who = s.local.id.clone();
    let prior = s
        .chain
        .iter()
        .rev()
        .filter_map(|item| item.plan().get(&who))
        .find(|d| d.public == s.local.public)
        .ok_or_else(|| bad("no previously enrolled local identity"))?;
    let incarnation = prior.incarnation;
    let (_, stored, _) = removal(s, &who, incarnation)?;
    let at_unix = crate::now();
    let signature = s
        .local
        .sign("retirement", &(&who, incarnation, &stored, at_unix))?;
    Ok(Receipt {
        who,
        incarnation,
        stored,
        at_unix,
        signature,
    })
}

fn check(s: &Store, who: &str, incarnation: u64, receipt: &Receipt) -> Result<()> {
    let (prior, head, issued) = removal(s, who, incarnation)?;
    if receipt.who != who
        || receipt.incarnation != incarnation
        || receipt.stored != head
        || receipt.at_unix < issued
        || receipt.at_unix > crate::now() + 5
    {
        return Err(bad(
            "retirement receipt does not match this generation or decision",
        ));
    }
    verify(
        &prior.public,
        "retirement",
        &(who, incarnation, &head, receipt.at_unix),
        &receipt.signature,
    )
}

fn path(s: &Store, who: &str, incarnation: u64) -> Result<PathBuf> {
    if !id(who) || incarnation == 0 {
        return Err(bad("invalid retired identity"));
    }
    Ok(s.path.join(format!("retirement-{incarnation}-{who}.json")))
}

pub(super) fn saved(s: &Store, who: &str, incarnation: u64) -> Result<Option<Receipt>> {
    let file = path(s, who, incarnation)?;
    if !file.try_exists()? {
        return Ok(None);
    }
    let receipt = decode(&file)?;
    check(s, who, incarnation, &receipt)?;
    Ok(Some(receipt))
}

pub(super) fn record(s: &Store, who: &str, incarnation: u64, receipt: &Receipt) -> Result<Value> {
    let current = s.participant()?;
    if !current.manager(&s.local.id) {
        return Err(bad("current manager required to record retirement receipt"));
    }
    current.live(crate::now())?;
    check(s, who, incarnation, receipt)?;
    // Preserve the first independently verified acknowledgement. Replaying a
    // valid receipt cannot advance its timestamp or any network decision.
    let stored = match saved(s, who, incarnation)? {
        Some(first) => first,
        None => {
            write_json(&path(s, who, incarnation)?, receipt)?;
            receipt.clone()
        }
    };
    Ok(
        json!({"state":"acknowledged","device":who,"incarnation":incarnation,
        "decided":stored.stored,"at_unix":stored.at_unix,"revocation_proven":false}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_live_userspace_channels_delay_teardown() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        assert!(hold_forward(dir).is_none());
        assert!(!draining(dir));
        write_json(&dir.join("forward-base.json"), &15201).unwrap();
        let first = hold_forward(dir).unwrap();
        let other = hold_forward(dir).unwrap();
        assert!(draining(dir));
        drop(first);
        assert!(draining(dir));
        let start = Instant::now();
        finish_forward(dir);
        assert!((DRAIN..DRAIN + Duration::from_secs(1)).contains(&start.elapsed()));
        drop(other);
        assert!(!draining(dir));
    }
    use crate::network::tests::Fixture;

    #[test]
    fn retirement_receipts_are_bound_to_a_removed_key_and_its_first_exclusion() {
        let mut lab = Fixture::new();
        let mut next = lab.next();
        let peer = next.devices.pop().unwrap();
        let removal = lab.signed(next, &[0, 1]);
        assert!(issue(&lab.peers[5]).is_err());
        let ordinary = lab.peers[5].receipt().unwrap();
        for n in [0, 3, 5] {
            lab.peers[n].commit(removal.clone()).unwrap();
        }
        let proof = issue(&lab.peers[5]).unwrap();
        let manager = &lab.peers[0];
        assert!(record(manager, &peer.id, 1, &ordinary).is_err());
        assert!(record(manager, "host5", 1, &proof).is_err());
        assert!(record(manager, &peer.id, 2, &proof).is_err());
        assert!(record(&lab.peers[3], &peer.id, 1, &proof).is_err());
        let mut corrupt = proof.clone();
        corrupt.stored.digest.push('a');
        assert!(record(manager, &peer.id, 1, &corrupt).is_err());
        corrupt = proof.clone();
        corrupt.signature = ordinary.signature;
        assert!(record(manager, &peer.id, 1, &corrupt).is_err());
        assert!(saved(manager, &peer.id, 1).unwrap().is_none());
        let initial = record(manager, &peer.id, 1, &proof).unwrap();
        assert_eq!(initial["revocation_proven"], false);
        assert_eq!(initial, record(manager, &peer.id, 1, &proof).unwrap());
        assert_eq!(initial["decided"], json!(manager.state.head));
        assert!(!manager.state.receipts.contains_key(&peer.id));
        assert!(lab.peers[5].participant().is_err());
    }
}
