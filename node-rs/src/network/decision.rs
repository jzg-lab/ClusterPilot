//! One Paxos instance per parent digest. A management transition must also
//! reach a majority of the incoming set. Crash faults, not Byzantine consensus.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub(super) struct Ballot {
    pub counter: u64,
    pub proposer: String,
}
impl Ballot {
    pub fn check(&self, p: &Plan) -> Result<()> {
        if self.counter == 0 || !p.manager(&self.proposer) {
            return Err(bad("not a manager ballot"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Approval {
    pub plan: Plan,
    pub by: String,
    pub signature: String,
    pub owner: Option<String>,
}
impl Approval {
    pub fn check(&self, prev: &Plan, trust: &Identity, history: &History) -> Result<()> {
        self.plan.check(&trust.network, &trust.root)?;
        history.check(Some(prev), &self.plan)?;
        if !prev.manager(&self.by) {
            return Err(bad("approval requires an existing manager"));
        }
        let hash = self.plan.digest()?;
        verify(
            &prev.device(&self.by)?.public,
            "approval",
            &hash,
            &self.signature,
        )?;
        match (self.plan.protected_change(prev), &self.owner) {
            (true, Some(sig)) => verify(&trust.root, "designation", &hash, sig),
            (false, None) => Ok(()),
            _ => Err(bad(
                "expected owner designation only for a change of privileged roles",
            )),
        }
    }
    pub fn digest(&self) -> Result<String> {
        digest("approved", self)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Vote {
    pub who: String,
    pub signature: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Decision {
    pub approval: Approval,
    pub ballot: Ballot,
    pub votes: Vec<Vote>,
}
impl Decision {
    pub fn plan(&self) -> &Plan {
        &self.approval.plan
    }
    pub fn check(&self, prev: Option<&Plan>, trust: &Identity, history: &History) -> Result<()> {
        let Some(old) = prev else {
            self.plan().check(&trust.network, &trust.root)?;
            history.check(None, self.plan())?;
            if !self.votes.is_empty()
                || !self.approval.by.is_empty()
                || self.approval.owner.is_some()
                || self.ballot != Ballot::default()
            {
                return Err(bad("invalid genesis"));
            }
            return verify(
                &trust.root,
                "genesis",
                &self.plan().digest()?,
                &self.approval.signature,
            );
        };
        self.approval.check(old, trust, history)?;
        self.ballot.check(old)?;
        let hash = self.approval.digest()?;
        let mut voters = BTreeSet::new();
        for vote in &self.votes {
            if (!old.manager(&vote.who) && !self.plan().manager(&vote.who))
                || !voters.insert(vote.who.as_str())
            {
                return Err(bad("duplicate or ineligible voter"));
            }
            verify(
                &old.device(&vote.who)?.public,
                "accepted",
                &(&self.ballot, &hash),
                &vote.signature,
            )?;
        }
        for p in [old, self.plan()] {
            let count = p
                .managers
                .iter()
                .filter(|id| voters.contains(id.as_str()))
                .count();
            if count <= p.managers.len() / 2 {
                return Err(bad("insufficient manager confirmations"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Accepted {
    pub ballot: Ballot,
    pub hash: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Promise {
    pub who: String,
    pub last: Option<Accepted>,
    pub signature: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Prepare {
    pub parent: String,
    pub ballot: Ballot,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Accept {
    pub prepare: Prepare,
    pub promises: Vec<Promise>,
    pub approval: Approval,
}

impl Prepare {
    // A quorum must disclose the last accepted value. Only the highest such
    // value can be recovered, even if the first proposer crashed before pushing.
    pub fn required(&self, old: &Plan, promises: &[Promise]) -> Result<Option<String>> {
        self.ballot.check(old)?;
        if self.parent != old.digest()?
            || promises.len() <= old.managers.len() / 2
            || promises.len() > old.managers.len()
        {
            return Err(bad("missing prepare quorum or stale parent"));
        }
        let mut voters = BTreeSet::new();
        let mut highest: Option<&Accepted> = None;
        for p in promises {
            if !old.manager(&p.who) || !voters.insert(&p.who) {
                return Err(bad("invalid promise voter"));
            }
            verify(
                &old.device(&p.who)?.public,
                "promise",
                &(self, &p.last),
                &p.signature,
            )?;
            if let Some(last) = &p.last {
                last.ballot.check(old)?;
                if last.ballot > self.ballot
                    || highest.is_some_and(|h| h.ballot == last.ballot && h.hash != last.hash)
                {
                    return Err(bad("inconsistent promise history"));
                }
                if highest.is_none_or(|h| last.ballot > h.ballot) {
                    highest = Some(last);
                }
            }
        }
        Ok(highest.map(|a| a.hash.clone()))
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Slot {
    pub promised: Ballot,
    pub accepted: Option<(Ballot, Approval)>,
}

impl Slot {
    pub fn promise(
        &mut self,
        from: &str,
        prepare: &Prepare,
        old: &Plan,
        local: &Local,
    ) -> Result<Promise> {
        prepare.ballot.check(old)?;
        if prepare.parent != old.digest()?
            || from != prepare.ballot.proposer
            || !old.manager(&local.id)
            || prepare.ballot < self.promised
        {
            return Err(bad("stale or unauthorized prepare"));
        }
        self.promised = prepare.ballot.clone();
        let last = match &self.accepted {
            Some((b, a)) => Some(Accepted {
                ballot: b.clone(),
                hash: a.digest()?,
            }),
            None => None,
        };
        let signature = local.sign("promise", &(prepare, &last))?;
        Ok(Promise {
            who: local.id.clone(),
            last,
            signature,
        })
    }

    pub fn accept(&mut self, from: &str, a: &Accept, old: &Plan, local: &Local) -> Result<Vote> {
        let b = &a.prepare.ballot;
        let hash = a.approval.digest()?;
        if from != b.proposer
            || b < &self.promised
            || (!old.manager(&local.id) && !a.approval.plan.manager(&local.id))
            || a.prepare
                .required(old, &a.promises)?
                .is_some_and(|required| required != hash)
        {
            return Err(bad("stale, conflicting or unauthorized acceptance"));
        }
        if let Some((previous, recorded)) = &self.accepted
            && b == previous
            && recorded.digest()? != hash
        {
            return Err(bad("conflicting approval in one ballot"));
        }
        self.promised = b.clone();
        self.accepted = Some((b.clone(), a.approval.clone()));
        Ok(Vote {
            who: local.id.clone(),
            signature: local.sign("accepted", &(b, hash))?,
        })
    }
}
