//! The checkers of Raft's safety rules (spec tickets E1a and E1b).
//!
//! With [`OneLeaderPerTerm`], the first four of E1b's rules make up the five
//! guarantees the Raft paper states: election safety, leader append-only,
//! log matching, leader completeness and state machine safety. The last
//! three check what a member keeps across a crash, and that what has been
//! committed stays committed.

use std::collections::{BTreeMap, btree_map::Entry as Slot};

use det::{Index, NodeId, Role, Status, Term};

use node::Replica;

use super::{
    AsReplica, Checker, Group, Inspect, LogEntry, Shadow, Violation, group, running, to_usize,
};
use crate::{observe::Observe, sim::Sim};

/// No two members of a group are ever leader in the same election term,
/// across the whole run (spec ticket E1a, invariant CH1).
///
/// Remembers, for each group and term, the first member it saw lead, and
/// fails when it sees another. A run may hold several groups (one per
/// airport, later area controllers too), each with its own terms, so each
/// group is told apart by its members.
#[derive(Debug, Default)]
pub struct OneLeaderPerTerm {
    /// Who has led each group in each term.
    leaders: BTreeMap<(Group, Term), NodeId>,
}

impl OneLeaderPerTerm {
    /// The rule's name in failures.
    pub const RULE: &'static str = "one leader per term";

    /// Take note of one member's status, as seen after an event. `peers` are
    /// the other members of its group.
    ///
    /// # Errors
    /// If the member is leader in a term in which another member of its
    /// group has already been seen leading.
    pub fn observe(
        &mut self,
        id: NodeId,
        peers: &[NodeId],
        status: Status,
    ) -> Result<(), Violation> {
        if status.role != Role::Leader {
            return Ok(());
        }
        let mut group: Group = peers.to_vec();
        group.push(id);
        group.sort_unstable();
        match self.leaders.entry((group, status.term)) {
            Slot::Vacant(first) => {
                first.insert(id);
                Ok(())
            }
            Slot::Occupied(seen) if *seen.get() == id => Ok(()),
            Slot::Occupied(seen) => Err(Violation {
                rule: Self::RULE,
                detail: format!(
                    "nodes {} and {id} have both been leader in term {}",
                    seen.get(),
                    status.term
                ),
            }),
        }
    }
}

impl<N: Observe + AsReplica> Checker<N> for OneLeaderPerTerm {
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        for (replica, _) in running(sim) {
            self.observe(replica.id(), replica.peers(), replica.status())?;
        }
        Ok(())
    }
}

/// One stretch of a member's leadership: the life and term it leads in, and
/// its log as last seen.
#[derive(Debug)]
struct Tenure {
    /// The life of the member that leads.
    life: u32,
    /// The term it leads.
    term: Term,
    /// Its log as last seen while leading.
    log: Shadow,
}

/// While a member is leader, it never removes or changes an entry in its
/// own log (spec ticket E1b, invariant CH2).
///
/// Keeps a copy of each leader's log from the moment it is first seen
/// leading, and after every event checks how much of it is unchanged in the
/// leader's log (see [`Shadow`] for how much of the log that looks at).
///
/// When a stretch of leadership ends, the copy is compared whole with the
/// member's log as it is then, so that a change the samples have not yet
/// seen is not forgotten with it. The step that ends the stretch may rightly
/// change the log: a member that steps down for a leader of a later term
/// takes that leader's entries in place of its own from the first position
/// where their terms differ. So only an entry found replaced by another of
/// the same term, which no step of a correct member does, is reported then;
/// an entry replaced by one of another term in a stretch's last few looks
/// can still go unseen. At the end of a run, every running leader's whole
/// log is compared ([`Checker::at_end`]).
#[derive(Debug, Default)]
pub struct LeadersOnlyAppend {
    /// Each member seen leading, while it still leads.
    tenures: BTreeMap<NodeId, Tenure>,
}

impl LeadersOnlyAppend {
    /// The rule's name in failures.
    pub const RULE: &'static str = "leaders only append";

    /// Take note of one member, in life `life` of its host, as seen after an
    /// event.
    ///
    /// # Errors
    /// If it leads the same term in the same life as when last seen, and its
    /// log has lost or changed an entry since.
    ///
    /// Also if it led in an earlier life or term, or has stopped leading,
    /// and an entry of its log as last seen while leading has since been
    /// replaced by another of the same term.
    pub fn observe(&mut self, member: &impl Inspect, life: u32) -> Result<(), Violation> {
        let id = member.id();
        let Status { role, term, .. } = member.status();
        let log = member.log();
        let leads = role == Role::Leader;
        let Some(tenure) = self
            .tenures
            .get_mut(&id)
            .filter(|tenure| leads && tenure.life == life && tenure.term == term)
        else {
            if let Some(ended) = self.tenures.remove(&id) {
                Self::ended(id, &ended, log)?;
            }
            if leads {
                let tenure = Tenure {
                    life,
                    term,
                    log: Shadow::of(log),
                };
                self.tenures.insert(id, tenure);
            }
            return Ok(());
        };
        let kept = tenure.log.log.len();
        let unchanged = tenure.log.update(log);
        if unchanged == kept {
            return Ok(());
        }
        let detail = if unchanged == log.len() {
            format!(
                "node {id}, leader of term {term}, cut its log from {kept} entries to {}",
                log.len()
            )
        } else {
            format!(
                "node {id}, leader of term {term}, changed the entry at position {}",
                unchanged + 1
            )
        };
        Err(Violation {
            rule: Self::RULE,
            detail,
        })
    }

    /// Compare the whole log of `tenure`, a stretch of leadership of member
    /// `id` that has ended, as last seen, with the member's `log` now.
    ///
    /// # Errors
    /// If, at the first position where the two differ, the entry has been
    /// replaced by another of the same term.
    fn ended(id: NodeId, tenure: &Tenure, log: &[LogEntry]) -> Result<(), Violation> {
        let was = &tenure.log.log;
        match was.iter().zip(log).position(|(was, is)| was != is) {
            Some(at) if was[at].term == log[at].term => Err(Violation {
                rule: Self::RULE,
                detail: format!(
                    "node {id}, leader of term {}, changed the entry at position {}",
                    tenure.term,
                    at + 1
                ),
            }),
            _ => Ok(()),
        }
    }

    /// Make the next look at each leader's log compare the whole of it.
    fn look_whole_next(&mut self) {
        for tenure in self.tenures.values_mut() {
            tenure.log.look_whole_next();
        }
    }
}

impl<N: Observe + AsReplica> Checker<N> for LeadersOnlyAppend {
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        for (replica, life) in running(sim) {
            self.observe(replica, life)?;
        }
        Ok(())
    }

    fn at_end(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        self.look_whole_next();
        self.check(sim)
    }
}

/// If two members' logs have an entry with the same term at the same
/// position, their logs are identical from position 1 up to that position
/// (spec ticket E1b, invariant CH3).
///
/// Compares every two running members of a group after every event. The
/// rule is about the logs as they are at each moment, but comparing two
/// whole logs after every event would cost too much, so the checker
/// remembers, for each two members, how many entries from position 1 their
/// logs were last seen to share. A [`Shadow`] of each log says how much of
/// it is unchanged since, which is still shared; only the rest is compared
/// again. At the end of a run every log is compared whole
/// ([`Checker::at_end`]).
#[derive(Debug, Default)]
pub struct LogsMatch {
    /// Each member's log as last seen.
    shadows: BTreeMap<NodeId, Shadow>,
    /// For each two members of a group, the smaller id first: how many
    /// entries from position 1 their logs share.
    shared: BTreeMap<(NodeId, NodeId), usize>,
}

impl LogsMatch {
    /// The rule's name in failures.
    pub const RULE: &'static str = "logs match";

    /// Take note of every running member, as seen after an event, and
    /// compare the logs of every two of them that are in one group.
    ///
    /// # Errors
    /// If, at or after the first position where two such logs differ, both
    /// have an entry of the same term at the same position.
    pub fn observe<M: Inspect>(&mut self, members: &[&M]) -> Result<(), Violation> {
        // How much of each log is unchanged since it was last seen, which
        // is all that can still be shared with another.
        for member in members {
            let id = member.id();
            let unchanged = if let Some(shadow) = self.shadows.get_mut(&id) {
                shadow.update(member.log())
            } else {
                self.shadows.insert(id, Shadow::of(member.log()));
                0
            };
            for (&(a, b), shared) in &mut self.shared {
                if a == id || b == id {
                    *shared = (*shared).min(unchanged);
                }
            }
        }
        for (i, a) in members.iter().enumerate() {
            for b in &members[i + 1..] {
                // Groups never overlap, so a peer of `a` is in its group.
                if a.peers().contains(&b.id()) {
                    self.compare(*a, *b)?;
                }
            }
        }
        Ok(())
    }

    /// Compare the logs of two members of one group, from the end of what
    /// they were last seen to share.
    fn compare(&mut self, one: &impl Inspect, other: &impl Inspect) -> Result<(), Violation> {
        let key = (one.id().min(other.id()), one.id().max(other.id()));
        let shared = self.shared.entry(key).or_default();
        let (ours, theirs) = (one.log(), other.log());
        let common = ours.len().min(theirs.len());
        *shared += ours[*shared..common]
            .iter()
            .zip(&theirs[*shared..common])
            .take_while(|(mine, yours)| mine == yours)
            .count();
        let first = *shared;
        // Past what they share, no position may hold entries of one term.
        let same_term = (first..common)
            .rev()
            .find(|&position| ours[position].term == theirs[position].term);
        match same_term {
            None => Ok(()),
            Some(position) => Err(Violation {
                rule: Self::RULE,
                detail: format!(
                    "nodes {} and {} both have an entry of term {} at position {}, \
                     but their logs differ at position {}",
                    one.id(),
                    other.id(),
                    ours[position].term,
                    position + 1,
                    first + 1
                ),
            }),
        }
    }

    /// Make the next look at each log compare the whole of it.
    fn look_whole_next(&mut self) {
        for shadow in self.shadows.values_mut() {
            shadow.look_whole_next();
        }
    }
}

impl<N: Observe + AsReplica> Checker<N> for LogsMatch {
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        let members: Vec<&Replica> = running(sim).map(|(replica, _)| replica).collect();
        self.observe(&members)
    }

    fn at_end(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        self.look_whole_next();
        self.check(sim)
    }
}

/// Add to `record`, the entries known committed in `member`'s group, any
/// that `member` now says are committed, each tagged with `tag()`. Only
/// entries its log holds are added.
fn note_commits<T>(record: &mut Vec<(LogEntry, T)>, member: &impl Inspect, tag: impl Fn() -> T) {
    let log = member.log();
    let commit = to_usize(member.status().commit).min(log.len());
    if commit > record.len() {
        let new = log[record.len()..commit].iter().map(|e| (e.clone(), tag()));
        record.extend(new);
    }
}

/// Once an entry is committed, every member that becomes leader in a later
/// term has it in its log (spec ticket E1b, invariant CH4).
///
/// Records, for each group, the entry at each committed position and the
/// term in which it was first seen committed: the term of the first member
/// seen reporting a commit position that covers it. That term is never
/// earlier than the one the entry was really committed in, so the checker
/// never asks a leader for an entry it need not hold. Each leader's log is
/// compared with each committed entry once per stretch of leadership.
#[derive(Debug, Default)]
pub struct LeadersAreComplete {
    /// For each group, the entry committed at each position and the term it
    /// was first seen committed in.
    committed: BTreeMap<NodeId, Vec<(LogEntry, Term)>>,
    /// For each member seen leading: the life and term it leads in, and how
    /// many committed positions have been compared with its log since.
    checked: BTreeMap<NodeId, (u32, Term, usize)>,
}

impl LeadersAreComplete {
    /// The rule's name in failures.
    pub const RULE: &'static str = "leaders are complete";

    /// Take note of one member, in life `life` of its host, as seen after an
    /// event.
    ///
    /// # Errors
    /// If it leads a term and its log lacks an entry committed in an earlier
    /// term.
    pub fn observe(&mut self, member: &impl Inspect, life: u32) -> Result<(), Violation> {
        let id = member.id();
        let Status { role, term, .. } = member.status();
        let record = self.committed.entry(group(member)).or_default();
        note_commits(record, member, || term);
        if role != Role::Leader {
            self.checked.remove(&id);
            return Ok(());
        }
        let from = match self.checked.get(&id) {
            Some(&(l, t, n)) if l == life && t == term => n,
            _ => 0,
        };
        let log = member.log();
        for (i, (entry, committed_in)) in record.iter().enumerate().skip(from) {
            if *committed_in < term && log.get(i) != Some(entry) {
                return Err(Violation {
                    rule: Self::RULE,
                    detail: format!(
                        "node {id} leads term {term} without the entry committed at position {} in term {committed_in}",
                        i + 1
                    ),
                });
            }
        }
        self.checked.insert(id, (life, term, record.len()));
        Ok(())
    }
}

impl<N: Observe + AsReplica> Checker<N> for LeadersAreComplete {
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        for (replica, life) in running(sim) {
            self.observe(replica, life)?;
        }
        Ok(())
    }
}

/// No two replicas ever apply different entries at the same position (spec
/// ticket E1b, invariant CH5).
///
/// A replica applies an entry in the same step its member commits it, so
/// the entry at an applied position of its log, seen straight after that
/// step, is the one it applied. The checker records, for each group, the
/// first entry seen applied at each position, and compares every later one
/// with it, including those a replica applies again after a restart.
#[derive(Debug, Default)]
pub struct SameEntryAtEachPosition {
    /// For each group, the entry applied at each position.
    applied: BTreeMap<NodeId, Vec<LogEntry>>,
    /// For each replica: its life, and how many positions it has been seen
    /// to apply in that life.
    seen: BTreeMap<NodeId, (u32, usize)>,
}

impl SameEntryAtEachPosition {
    /// The rule's name in failures.
    pub const RULE: &'static str = "same entry at each position";

    /// Take note of one replica, in life `life` of its host, as seen after
    /// an event.
    ///
    /// # Errors
    /// If a position it has applied since last seen holds an entry other
    /// than the one applied there before, or lies beyond its log.
    pub fn observe(&mut self, member: &impl Inspect, life: u32) -> Result<(), Violation> {
        let id = member.id();
        let from = match self.seen.get(&id) {
            Some(&(l, n)) if l == life => n,
            _ => 0,
        };
        let applied = to_usize(member.applied());
        let record = self.applied.entry(group(member)).or_default();
        let log = member.log();
        for i in from..applied {
            let Some(entry) = log.get(i) else {
                return Err(Violation {
                    rule: Self::RULE,
                    detail: format!(
                        "node {id} has applied position {}, beyond the {} entries of its log",
                        i + 1,
                        log.len()
                    ),
                });
            };
            match record.get(i) {
                Some(first) if first != entry => {
                    return Err(Violation {
                        rule: Self::RULE,
                        detail: format!(
                            "node {id} applied an entry of term {} at position {}, \
                             where an entry of term {} was applied before",
                            entry.term,
                            i + 1,
                            first.term
                        ),
                    });
                }
                Some(_) => {}
                None => record.push(entry.clone()),
            }
        }
        self.seen.insert(id, (life, applied.max(from)));
        Ok(())
    }
}

impl<N: Observe + AsReplica> Checker<N> for SameEntryAtEachPosition {
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        for (replica, life) in running(sim) {
            self.observe(replica, life)?;
        }
        Ok(())
    }
}

/// A member's election term never decreases, including across a crash and
/// restart (spec ticket E1b, invariant CH6).
///
/// Remembers each member's term as last seen, by its address, which stays
/// the same through every life.
#[derive(Debug, Default)]
pub struct TermsOnlyRise {
    /// Each member's term as last seen.
    terms: BTreeMap<NodeId, Term>,
}

impl TermsOnlyRise {
    /// The rule's name in failures.
    pub const RULE: &'static str = "terms only rise";

    /// Take note of one member, as seen after an event.
    ///
    /// # Errors
    /// If its term is lower than when last seen.
    pub fn observe(&mut self, member: &impl Inspect) -> Result<(), Violation> {
        let id = member.id();
        let term = member.status().term;
        if let Some(&last) = self.terms.get(&id)
            && term < last
        {
            return Err(Violation {
                rule: Self::RULE,
                detail: format!("node {id}'s term fell from {last} to {term}"),
            });
        }
        self.terms.insert(id, term);
        Ok(())
    }
}

impl<N: Observe + AsReplica> Checker<N> for TermsOnlyRise {
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        for (replica, _) in running(sim) {
            self.observe(replica)?;
        }
        Ok(())
    }
}

/// A member's recorded vote never changes within an election term,
/// including across a crash and restart (spec ticket E1b, invariant CH7).
///
/// Remembers, for each member and term, the first vote it was seen to hold.
/// Seeing it in that term again with another vote, or with none, breaks the
/// rule.
#[derive(Debug, Default)]
pub struct OneVotePerTerm {
    /// The vote each member was first seen holding in each term.
    votes: BTreeMap<(NodeId, Term), NodeId>,
}

impl OneVotePerTerm {
    /// The rule's name in failures.
    pub const RULE: &'static str = "one vote per term";

    /// Take note of one member, as seen after an event.
    ///
    /// # Errors
    /// If it has voted before in its current term, and now holds another
    /// vote or none.
    pub fn observe(&mut self, member: &impl Inspect) -> Result<(), Violation> {
        let id = member.id();
        let term = member.status().term;
        let vote = member.voted_for();
        match (self.votes.entry((id, term)), vote) {
            (Slot::Vacant(slot), Some(vote)) => {
                slot.insert(vote);
                Ok(())
            }
            (Slot::Vacant(_), None) => Ok(()),
            (Slot::Occupied(first), Some(vote)) if *first.get() == vote => Ok(()),
            (Slot::Occupied(first), vote) => {
                let now = vote.map_or_else(|| "no one".to_owned(), |v| format!("node {v}"));
                Err(Violation {
                    rule: Self::RULE,
                    detail: format!(
                        "node {id} voted for node {} in term {term}, and now holds a vote for {now}",
                        first.get()
                    ),
                })
            }
        }
    }
}

impl<N: Observe + AsReplica> Checker<N> for OneVotePerTerm {
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        for (replica, _) in running(sim) {
            self.observe(replica)?;
        }
        Ok(())
    }
}

/// Within one life of a member, its commit position never decreases, and a
/// committed entry is never removed from any log (spec ticket E1b,
/// invariant CH8).
///
/// Remembers each member's commit position in its current life, the entry
/// committed at each position of each group, and for each member how many
/// of those its log holds, from position 1 without a gap. A log is durable,
/// so that count may never fall, not even across a crash. A member's log
/// must also reach its own commit position. A [`Shadow`] of each log says
/// how much of it is unchanged since last seen, and still holds what it
/// held; only the rest is compared again. At the end of a run every log is
/// compared whole ([`Checker::at_end`]).
#[derive(Debug, Default)]
pub struct CommitOnlyRises {
    /// Each member's life and commit position as last seen.
    commits: BTreeMap<NodeId, (u32, Index)>,
    /// For each group, the entry committed at each position.
    committed: BTreeMap<NodeId, Vec<(LogEntry, ())>>,
    /// For each member: its log as last seen, and how many committed
    /// entries it held then, from position 1.
    held: BTreeMap<NodeId, (Shadow, usize)>,
}

impl CommitOnlyRises {
    /// The rule's name in failures.
    pub const RULE: &'static str = "commit only rises";

    /// Take note of one member, in life `life` of its host, as seen after an
    /// event.
    ///
    /// # Errors
    /// If its commit position fell within one life, its log is shorter than
    /// its commit position, or its log no longer holds a committed entry it
    /// held before.
    pub fn observe(&mut self, member: &impl Inspect, life: u32) -> Result<(), Violation> {
        let id = member.id();
        let commit = member.status().commit;
        if let Some(&(last_life, last)) = self.commits.get(&id)
            && last_life == life
            && commit < last
        {
            return Err(Self::violation(format!(
                "node {id}'s commit position fell from {last} to {commit} in life {life}"
            )));
        }
        self.commits.insert(id, (life, commit));
        let log = member.log();
        if log.len() < to_usize(commit) {
            return Err(Self::violation(format!(
                "node {id} has commit position {commit} but only {} log entries",
                log.len()
            )));
        }
        let record = self.committed.entry(group(member)).or_default();
        note_commits(record, member, || ());
        let (still, before) = match self.held.get_mut(&id) {
            Some((shadow, held)) => (shadow.update(log).min(*held), Some(*held)),
            None => (0, None),
        };
        let common = record.len().min(log.len());
        let holds = still
            + record[still..common]
                .iter()
                .zip(&log[still..common])
                .take_while(|((committed, ()), entry)| committed == *entry)
                .count();
        if let Some(before) = before
            && holds < before
        {
            return Err(Self::violation(format!(
                "node {id}'s log no longer holds the entry committed at position {}",
                holds + 1
            )));
        }
        match self.held.get_mut(&id) {
            Some((_, held)) => *held = holds,
            None => {
                self.held.insert(id, (Shadow::of(log), holds));
            }
        }
        Ok(())
    }

    /// A violation of this rule.
    fn violation(detail: String) -> Violation {
        Violation {
            rule: Self::RULE,
            detail,
        }
    }

    /// Make the next look at each log compare the whole of it.
    fn look_whole_next(&mut self) {
        for (shadow, _) in self.held.values_mut() {
            shadow.look_whole_next();
        }
    }
}

impl<N: Observe + AsReplica> Checker<N> for CommitOnlyRises {
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        for (replica, life) in running(sim) {
            self.observe(replica, life)?;
        }
        Ok(())
    }

    fn at_end(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        self.look_whole_next();
        self.check(sim)
    }
}

#[cfg(test)]
mod tests {
    use det::{Index, Payload};

    use super::*;
    use crate::checker::{
        WHOLE_LOOK_EVERY,
        fake::{Fake, entry},
    };

    fn status(role: Role, term: u64) -> Status {
        Status {
            role,
            term: Term(term),
            commit: Index(0),
        }
    }

    const GROUP: [NodeId; 3] = [NodeId(1), NodeId(2), NodeId(3)];

    /// Node `id` of `GROUP` is seen with `role` in `term`.
    fn see(
        checker: &mut OneLeaderPerTerm,
        id: u32,
        role: Role,
        term: u64,
    ) -> Result<(), Violation> {
        let id = NodeId(id);
        let peers: Vec<NodeId> = GROUP.into_iter().filter(|&p| p != id).collect();
        checker.observe(id, &peers, status(role, term))
    }

    #[test]
    fn one_leader_per_term_in_turn_is_fine() {
        let mut checker = OneLeaderPerTerm::default();
        see(&mut checker, 1, Role::Candidate, 1).unwrap();
        see(&mut checker, 1, Role::Leader, 1).unwrap();
        see(&mut checker, 2, Role::Follower, 1).unwrap();
        see(&mut checker, 1, Role::Leader, 1).unwrap();
        see(&mut checker, 2, Role::Candidate, 2).unwrap();
        see(&mut checker, 3, Role::Leader, 3).unwrap();
        see(&mut checker, 1, Role::Follower, 3).unwrap();
    }

    #[test]
    fn two_leaders_at_once_in_one_term_fail() {
        let mut checker = OneLeaderPerTerm::default();
        see(&mut checker, 1, Role::Leader, 2).unwrap();
        let violation = see(&mut checker, 3, Role::Leader, 2).unwrap_err();
        assert_eq!(violation.rule, "one leader per term");
        assert_eq!(
            violation.detail,
            "nodes 1 and 3 have both been leader in term 2"
        );
    }

    #[test]
    fn a_second_leader_long_after_the_first_still_fails() {
        // The rule holds over the whole run, not at one instant: node 1 led
        // term 2 and has moved on, yet node 2 leading term 2 is still wrong.
        let mut checker = OneLeaderPerTerm::default();
        see(&mut checker, 1, Role::Leader, 2).unwrap();
        see(&mut checker, 1, Role::Follower, 3).unwrap();
        see(&mut checker, 3, Role::Leader, 3).unwrap();
        assert!(see(&mut checker, 2, Role::Leader, 2).is_err());
    }

    #[test]
    fn separate_groups_have_separate_terms() {
        let mut checker = OneLeaderPerTerm::default();
        see(&mut checker, 1, Role::Leader, 1).unwrap();
        // Node 7, alone in its own group, also leads a term 1.
        checker
            .observe(NodeId(7), &[], status(Role::Leader, 1))
            .unwrap();
        // Nodes 4 and 5 form a third.
        checker
            .observe(NodeId(4), &[NodeId(5)], status(Role::Leader, 1))
            .unwrap();
        assert!(
            checker
                .observe(NodeId(5), &[NodeId(4)], status(Role::Leader, 1))
                .is_err()
        );
    }

    #[test]
    fn a_leader_that_appends_is_fine_and_its_next_tenure_starts_afresh() {
        let mut checker = LeadersOnlyAppend::default();
        let leader = Fake::new(1).as_(Role::Leader, 2).with_log(&[1, 2]);
        checker.observe(&leader, 0).unwrap();
        let longer = leader.clone().with_log(&[1, 2, 2, 2]);
        checker.observe(&longer, 0).unwrap();
        // As a follower its log may be cut; leading again, it starts afresh.
        let follower = Fake::new(1).as_(Role::Follower, 3).with_log(&[1]);
        checker.observe(&follower, 0).unwrap();
        checker
            .observe(&Fake::new(1).as_(Role::Leader, 5).with_log(&[1, 5]), 0)
            .unwrap();
    }

    #[test]
    fn a_leader_that_cuts_its_log_fails() {
        let mut checker = LeadersOnlyAppend::default();
        let leader = Fake::new(1).as_(Role::Leader, 2).with_log(&[1, 2, 2]);
        checker.observe(&leader, 0).unwrap();
        let cut = leader.with_log(&[1, 2]);
        let violation = checker.observe(&cut, 0).unwrap_err();
        assert_eq!(violation.rule, "leaders only append");
        assert_eq!(
            violation.detail,
            "node 1, leader of term 2, cut its log from 3 entries to 2"
        );
    }

    #[test]
    fn a_leader_that_changes_its_last_entry_fails_at_once() {
        let mut checker = LeadersOnlyAppend::default();
        let mut leader = Fake::new(1).as_(Role::Leader, 2).with_log(&[1, 2, 2]);
        checker.observe(&leader, 0).unwrap();
        // Overwritten in place, then appended to.
        leader.log[2] = entry(2, 7, 3);
        leader.log.push(entry(2, 0, 4));
        let violation = checker.observe(&leader, 0).unwrap_err();
        assert_eq!(
            violation.detail,
            "node 1, leader of term 2, changed the entry at position 3"
        );
    }

    #[test]
    fn a_leader_that_changes_an_entry_further_back_fails_at_a_whole_look() {
        let mut checker = LeadersOnlyAppend::default();
        let mut leader = Fake::new(1).as_(Role::Leader, 2).with_log(&[1, 2, 2]);
        checker.observe(&leader, 0).unwrap();
        leader.log[1] = entry(2, 7, 2);
        let looks = (1..=WHOLE_LOOK_EVERY)
            .position(|_| checker.observe(&leader, 0).is_err())
            .unwrap();
        assert!(looks < WHOLE_LOOK_EVERY as usize);
    }

    #[test]
    fn a_change_further_back_is_found_when_the_leader_steps_down() {
        let mut checker = LeadersOnlyAppend::default();
        let mut leader = Fake::new(1).as_(Role::Leader, 2).with_log(&[1, 2, 2]);
        checker.observe(&leader, 0).unwrap();
        leader.log[1] = entry(2, 7, 2);
        // Too few looks for a whole one.
        for _ in 0..50 {
            checker.observe(&leader, 0).unwrap();
        }
        let follower = leader.clone().as_(Role::Follower, 3);
        let violation = checker.observe(&follower, 0).unwrap_err();
        assert_eq!(
            violation.detail,
            "node 1, leader of term 2, changed the entry at position 2"
        );
        // So it is too when the member is next seen leading another term,
        // or in another life.
        for (role, term, life) in [(Role::Leader, 5, 0), (Role::Leader, 2, 1)] {
            let mut checker = LeadersOnlyAppend::default();
            checker
                .observe(&leader.clone().with_log(&[1, 2, 2]), 0)
                .unwrap();
            checker.observe(&leader, 0).unwrap();
            let again = leader.clone().as_(role, term);
            assert!(checker.observe(&again, life).is_err());
        }
    }

    #[test]
    fn a_leader_stepping_down_may_take_a_later_leaders_entries() {
        let mut checker = LeadersOnlyAppend::default();
        let leader = Fake::new(1).as_(Role::Leader, 2).with_log(&[1, 2, 2]);
        checker.observe(&leader, 0).unwrap();
        // In one step, node 1 hears from the leader of term 3, steps down,
        // and replaces its own entries from position 2 with that leader's.
        let follower = Fake::new(1).as_(Role::Follower, 3).with_log(&[1, 3]);
        checker.observe(&follower, 0).unwrap();
    }

    #[test]
    fn a_change_further_back_is_found_at_the_end_of_the_run() {
        let mut checker = LeadersOnlyAppend::default();
        let mut leader = Fake::new(1).as_(Role::Leader, 2).with_log(&[1, 2, 2]);
        checker.observe(&leader, 0).unwrap();
        leader.log[1] = entry(2, 7, 2);
        checker.observe(&leader, 0).unwrap();
        // The run ends: the checker's last look compares the whole log.
        checker.look_whole_next();
        assert!(checker.observe(&leader, 0).is_err());

        // The same for logs that part further back.
        let mut checker = LogsMatch::default();
        let a = Fake::new(1).with_log(&[1, 1, 2]);
        let mut b = Fake::new(2).with_log(&[1, 1, 2]);
        checker.observe(&[&a, &b]).unwrap();
        b.log[1] = entry(1, 7, 2);
        checker.observe(&[&a, &b]).unwrap();
        checker.look_whole_next();
        assert!(checker.observe(&[&a, &b]).is_err());

        // And for a committed entry changed further back.
        let mut checker = CommitOnlyRises::default();
        let committed = Fake::new(1).with_log(&[1, 1, 1]).committed(3);
        checker.observe(&committed, 0).unwrap();
        let mut holder = Fake::new(2).with_log(&[1, 1, 1]);
        checker.observe(&holder, 0).unwrap();
        holder.log[0] = entry(1, 7, 1);
        checker.observe(&holder, 0).unwrap();
        checker.look_whole_next();
        let violation = checker.observe(&holder, 0).unwrap_err();
        assert_eq!(
            violation.detail,
            "node 2's log no longer holds the entry committed at position 1"
        );
    }

    /// What a brand new `LogsMatch` says of these members.
    fn logs_match(members: &[&Fake]) -> Result<(), Violation> {
        LogsMatch::default().observe(members)
    }

    #[test]
    fn logs_that_differ_only_after_their_last_shared_term_match() {
        // Node 2 holds entries of term 2 that node 3, cut off in term 2,
        // never got, and node 3 has one of term 3 from a later leader.
        let a = Fake::new(2).with_log(&[1, 1, 2, 2]);
        let b = Fake::new(3).with_log(&[1, 1, 3]);
        let mut c = Fake::new(1);
        logs_match(&[&a, &b, &c]).unwrap();
        c.log.clone_from(&a.log);
        logs_match(&[&a, &b, &c]).unwrap();
    }

    #[test]
    fn logs_that_share_a_term_after_differing_fail() {
        // Same term at position 3, but different entries at position 2.
        let a = Fake::new(1).with_log(&[1, 1, 2]);
        let mut b = Fake::new(2).with_log(&[1, 1, 2]);
        b.log[1] = entry(1, 7, 2);
        let violation = logs_match(&[&a, &b]).unwrap_err();
        assert_eq!(violation.rule, "logs match");
        assert_eq!(
            violation.detail,
            "nodes 1 and 2 both have an entry of term 2 at position 3, \
             but their logs differ at position 2"
        );
        // Two entries of one term at one position that differ fail too.
        let mut c = Fake::new(3).with_log(&[1, 1, 2]);
        c.log[2] = entry(2, 7, 3);
        assert!(logs_match(&[&a, &c]).is_err());
        // Members of different groups are not compared.
        let mut stranger = b.clone();
        stranger.id = NodeId(9);
        stranger.peers = Vec::new();
        logs_match(&[&a, &stranger]).unwrap();
    }

    #[test]
    fn logs_that_part_after_matching_fail() {
        let mut checker = LogsMatch::default();
        let a = Fake::new(1).with_log(&[1, 1, 2]);
        let mut b = Fake::new(2).with_log(&[1, 1, 2]);
        for _ in 0..3 {
            checker.observe(&[&a, &b]).unwrap();
        }
        // Node 2's last entry is replaced by another of the same term.
        b.log[2] = entry(2, 7, 3);
        assert!(checker.observe(&[&a, &b]).is_err());
    }

    #[test]
    fn a_log_changed_while_its_member_was_down_is_compared_again() {
        let mut checker = LogsMatch::default();
        let a = Fake::new(1).with_log(&[1, 1, 2]);
        let mut b = Fake::new(2).with_log(&[1, 1, 2]);
        checker.observe(&[&a, &b]).unwrap();
        // Node 1 is crashed while node 2's last entry is replaced by
        // another of the same term.
        b.log[2] = entry(2, 7, 3);
        checker.observe(&[&b]).unwrap();
        assert!(checker.observe(&[&a, &b]).is_err());
    }

    #[test]
    fn a_leader_holding_every_earlier_commit_is_complete() {
        let mut checker = LeadersAreComplete::default();
        // Node 1 commits two entries in term 1.
        let one = Fake::new(1)
            .as_(Role::Leader, 1)
            .with_log(&[1, 1])
            .committed(2);
        checker.observe(&one, 0).unwrap();
        // Node 2 leads term 2 with both, and adds its own.
        let two = Fake::new(2).as_(Role::Leader, 2).with_log(&[1, 1, 2]);
        checker.observe(&two, 0).unwrap();
        // A leader of the commit's own term need not be checked against it.
        let mut checker = LeadersAreComplete::default();
        checker.observe(&one, 0).unwrap();
        let same_term = Fake::new(3).as_(Role::Leader, 1).with_log(&[1]);
        checker.observe(&same_term, 0).unwrap();
    }

    #[test]
    fn a_leader_missing_an_earlier_commit_fails() {
        let mut checker = LeadersAreComplete::default();
        let one = Fake::new(1)
            .as_(Role::Follower, 1)
            .with_log(&[1, 1])
            .committed(2);
        checker.observe(&one, 0).unwrap();
        // Node 3 leads term 2 with only the first.
        let three = Fake::new(3).as_(Role::Leader, 2).with_log(&[1, 2]);
        let violation = checker.observe(&three, 0).unwrap_err();
        assert_eq!(violation.rule, "leaders are complete");
        assert_eq!(
            violation.detail,
            "node 3 leads term 2 without the entry committed at position 2 in term 1"
        );
    }

    #[test]
    fn an_entry_committed_while_a_leader_leads_is_checked_too() {
        let mut checker = LeadersAreComplete::default();
        let three = Fake::new(3).as_(Role::Leader, 3).with_log(&[1, 2]);
        checker.observe(&three, 0).unwrap();
        // A follower of term 2 reports an entry committed in term 2, which
        // the leader of term 3 does not hold.
        let two = Fake::new(2)
            .as_(Role::Follower, 2)
            .with_log(&[1, 1])
            .committed(2);
        checker.observe(&two, 0).unwrap();
        assert!(checker.observe(&three, 0).is_err());
    }

    /// A fake that has applied every entry of `log`, with fingerprints
    /// that do not matter here.
    fn applied(id: u32, terms: &[u64]) -> Fake {
        let mut fake = Fake::new(id).with_log(terms);
        let len = u64::try_from(terms.len()).unwrap();
        fake.fingerprints = (0..len).collect();
        fake.status.commit = Index(len);
        fake
    }

    #[test]
    fn replicas_applying_the_same_entries_pass_even_after_a_restart() {
        let mut checker = SameEntryAtEachPosition::default();
        checker.observe(&applied(1, &[1, 1, 2]), 0).unwrap();
        checker.observe(&applied(2, &[1, 1]), 0).unwrap();
        // Node 2 restarts and applies everything again.
        checker.observe(&applied(2, &[1]), 1).unwrap();
        checker.observe(&applied(2, &[1, 1, 2, 2]), 1).unwrap();
    }

    #[test]
    fn a_replica_applying_another_entry_at_a_position_fails() {
        let mut checker = SameEntryAtEachPosition::default();
        checker.observe(&applied(1, &[1, 1]), 0).unwrap();
        let violation = checker.observe(&applied(2, &[1, 2]), 0).unwrap_err();
        assert_eq!(violation.rule, "same entry at each position");
        assert_eq!(
            violation.detail,
            "node 2 applied an entry of term 2 at position 2, where an entry of term 1 was applied before"
        );
    }

    #[test]
    fn a_replica_applying_another_entry_after_a_restart_fails() {
        let mut checker = SameEntryAtEachPosition::default();
        checker.observe(&applied(1, &[1, 1]), 0).unwrap();
        let mut again = applied(1, &[1, 1]);
        again.log[1].payload = Payload::Noop;
        assert!(checker.observe(&again, 1).is_err());
    }

    #[test]
    fn a_replica_applying_beyond_its_log_fails() {
        let mut checker = SameEntryAtEachPosition::default();
        let mut beyond = applied(1, &[1, 1]);
        beyond.log.pop();
        let violation = checker.observe(&beyond, 0).unwrap_err();
        assert_eq!(
            violation.detail,
            "node 1 has applied position 2, beyond the 1 entries of its log"
        );
    }

    #[test]
    fn terms_that_rise_or_stay_pass_and_a_fall_fails() {
        let mut checker = TermsOnlyRise::default();
        for term in [0, 1, 1, 4] {
            checker
                .observe(&Fake::new(1).as_(Role::Follower, term))
                .unwrap();
        }
        // Another member is remembered apart.
        checker
            .observe(&Fake::new(2).as_(Role::Follower, 2))
            .unwrap();
        // Node 1 comes back from a crash having forgotten its term.
        let violation = checker
            .observe(&Fake::new(1).as_(Role::Follower, 3))
            .unwrap_err();
        assert_eq!(violation.rule, "terms only rise");
        assert_eq!(violation.detail, "node 1's term fell from 4 to 3");
    }

    /// Node 1 in `term`, holding `vote`.
    fn voter(term: u64, vote: Option<u32>) -> Fake {
        let mut fake = Fake::new(1).as_(Role::Follower, term);
        fake.vote = vote.map(NodeId);
        fake
    }

    #[test]
    fn one_vote_held_through_a_term_passes() {
        let mut checker = OneVotePerTerm::default();
        for (term, vote) in [
            (1, None),
            (1, Some(2)),
            (1, Some(2)),
            (2, None),
            (2, Some(3)),
        ] {
            checker.observe(&voter(term, vote)).unwrap();
        }
    }

    #[test]
    fn a_second_vote_in_a_term_fails() {
        let mut checker = OneVotePerTerm::default();
        checker.observe(&voter(1, Some(2))).unwrap();
        let violation = checker.observe(&voter(1, Some(3))).unwrap_err();
        assert_eq!(violation.rule, "one vote per term");
        assert_eq!(
            violation.detail,
            "node 1 voted for node 2 in term 1, and now holds a vote for node 3"
        );
    }

    #[test]
    fn a_vote_forgotten_in_a_restart_fails() {
        let mut checker = OneVotePerTerm::default();
        checker.observe(&voter(1, Some(2))).unwrap();
        // Back from a crash in the same term, with no vote.
        let violation = checker.observe(&voter(1, None)).unwrap_err();
        assert_eq!(
            violation.detail,
            "node 1 voted for node 2 in term 1, and now holds a vote for no one"
        );
    }

    #[test]
    fn commits_that_rise_pass_and_start_again_after_a_restart() {
        let mut checker = CommitOnlyRises::default();
        let log = [1, 1, 2];
        checker
            .observe(&Fake::new(1).with_log(&log).committed(1), 0)
            .unwrap();
        checker
            .observe(&Fake::new(1).with_log(&log).committed(3), 0)
            .unwrap();
        // After a crash the commit position starts again from 0.
        checker.observe(&Fake::new(1).with_log(&log), 1).unwrap();
        // A follower's uncommitted entry may be replaced.
        checker
            .observe(&Fake::new(2).with_log(&[1, 1, 3]).committed(2), 0)
            .unwrap();
        checker
            .observe(&Fake::new(2).with_log(&[1, 1, 2]).committed(2), 0)
            .unwrap();
    }

    #[test]
    fn a_commit_that_falls_within_a_life_fails() {
        let mut checker = CommitOnlyRises::default();
        let log = [1, 1, 2];
        checker
            .observe(&Fake::new(1).with_log(&log).committed(3), 2)
            .unwrap();
        let violation = checker
            .observe(&Fake::new(1).with_log(&log).committed(2), 2)
            .unwrap_err();
        assert_eq!(violation.rule, "commit only rises");
        assert_eq!(
            violation.detail,
            "node 1's commit position fell from 3 to 2 in life 2"
        );
    }

    #[test]
    fn a_commit_beyond_the_log_fails() {
        let mut checker = CommitOnlyRises::default();
        let violation = checker
            .observe(&Fake::new(1).with_log(&[1]).committed(2), 0)
            .unwrap_err();
        assert_eq!(
            violation.detail,
            "node 1 has commit position 2 but only 1 log entries"
        );
    }

    #[test]
    fn a_committed_entry_removed_from_a_log_fails_even_across_a_crash() {
        let mut checker = CommitOnlyRises::default();
        checker
            .observe(&Fake::new(1).with_log(&[1, 1]).committed(2), 0)
            .unwrap();
        // Node 2 holds both committed entries, though it does not know yet
        // that they are committed.
        checker.observe(&Fake::new(2).with_log(&[1, 1]), 0).unwrap();
        // Restarted, its log has lost the second.
        let violation = checker
            .observe(&Fake::new(2).with_log(&[1, 3]), 1)
            .unwrap_err();
        assert_eq!(
            violation.detail,
            "node 2's log no longer holds the entry committed at position 2"
        );
    }
}
