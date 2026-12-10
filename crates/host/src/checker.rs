//! Checkers: rules that must hold after every event of every run.
//!
//! A [`Checker`] runs inside the [`Sim`] after every event and fails the run
//! if its rule is broken. It takes one last look when the run ends
//! ([`Checker::at_end`]), for whatever it only samples as the run goes. Checkers belong to the simulation, not to the
//! system: no node and no host knows they exist, and they are the one place
//! allowed to look at several nodes at once. They see a replica only through
//! its read-only accessors ([`AsReplica`] hands them a shared reference, and
//! [`Inspect`] names the accessors they use).
//!
//! Like `tests/invariants.rs` in the airport crate, a checker may share types
//! with the code it checks but none of its logic: it works out what must be
//! true from what it can see, and remembers what it needs across the run.
//! Crashed replicas are out of sight, so whatever a rule needs to remember
//! across a crash, such as what was committed at each position, the checker
//! keeps itself.
//!
//! | ID | Checker | Rule |
//! |---|---|---|
//! | CH1 | [`OneLeaderPerTerm`] | one leader per term |
//! | CH2 | [`LeadersOnlyAppend`] | leaders only append |
//! | CH3 | [`LogsMatch`] | logs match |
//! | CH4 | [`LeadersAreComplete`] | leaders are complete |
//! | CH5 | [`SameEntryAtEachPosition`] | same entry at each position |
//! | CH6 | [`TermsOnlyRise`] | terms only rise |
//! | CH7 | [`OneVotePerTerm`] | one vote per term |
//! | CH8 | [`CommitOnlyRises`] | commit only rises |
//! | CH9 | [`ReplicasAgree`] | replicas agree |
//! | CH10 | [`ExactlyOnce`] | exactly once |
//! | CH11 | [`SameAnswer`] | same answer as one airport (at the end of a run) |
//! | CH12 | [`Progress`] | progress once the faults stop (at the end of a run) |
//!
//! [`Sim`]: crate::sim::Sim

mod airport_rules;
mod progress;
mod raft_rules;

use std::fmt;

use airport::Command;
use det::{Entry, Index, Ms, NodeId, Status};
use node::{Node, Replica, message::Request};
use serde::Serialize;

pub use airport_rules::{ExactlyOnce, ReplicasAgree, SameAnswer};
pub use progress::Progress;
pub use raft_rules::{
    CommitOnlyRises, LeadersAreComplete, LeadersOnlyAppend, LogsMatch, OneLeaderPerTerm,
    OneVotePerTerm, SameEntryAtEachPosition, TermsOnlyRise,
};

use crate::{host::SimHost, observe::Observe, sim::Sim};

/// A broken rule, as a checker reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// The rule, in the words of the spec's table (for example "one leader
    /// per term").
    pub rule: &'static str,
    /// What the checker saw that breaks it.
    pub detail: String,
}

/// Why a run stopped: a broken rule, with everything needed to replay it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// The seed the run was started from.
    pub seed: u64,
    /// The simulated time of the event after which the rule was found
    /// broken, or of the end of the run for a rule judged there. A rule a
    /// checker samples (CH2, CH3 and CH8, see [`Shadow`]) may have been
    /// broken a little earlier.
    pub at: Ms,
    /// The rule that broke.
    pub rule: &'static str,
    /// What the checker saw.
    pub detail: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "seed {}, at {} ms: {} broken: {}",
            self.seed, self.at, self.rule, self.detail
        )
    }
}

/// A rule the [`Sim`] checks after every event.
pub trait Checker<N: Observe> {
    /// Look at the run as it is after an event, remember whatever the rule
    /// needs from it, and say whether the rule still holds. Gets the `Sim`
    /// read-only, so it cannot change the run.
    ///
    /// # Errors
    /// The [`Violation`] if the rule is broken.
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation>;

    /// Look at the run one last time, once it has ended, for whatever
    /// [`Checker::check`] only samples. The run is as it was after its last
    /// event, already checked. Most checkers miss nothing, and do nothing.
    ///
    /// # Errors
    /// The [`Violation`] if the rule is broken.
    fn at_end(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        let _ = sim;
        Ok(())
    }
}

/// How checkers find the replicas among a run's nodes. A run's nodes are all
/// of one type; once other kinds of node join the replicas, that type says
/// here which of them are replicas.
pub trait AsReplica {
    /// This node as a replica, read-only, or `None` if it is not one.
    fn as_replica(&self) -> Option<&Replica>;
}

impl AsReplica for Replica {
    fn as_replica(&self) -> Option<&Replica> {
        Some(self)
    }
}

/// One entry of a replica's log.
pub type LogEntry = Entry<Request<Command>>;

/// Everything a checker reads of a replica: a few of its read-only
/// accessors, and nothing else.
///
/// [`Replica`] is the one real implementation. Each checker's unit tests
/// implement it for made-up replicas in states a correct one never reaches,
/// to see the checker fail.
pub trait Inspect {
    /// The replica's address, which is also its Raft member's name.
    fn id(&self) -> NodeId;

    /// The other members of its Raft group.
    fn peers(&self) -> &[NodeId];

    /// Its member's role, election term and commit position.
    fn status(&self) -> Status;

    /// Whom its member voted for in its current election term, if anyone.
    fn voted_for(&self) -> Option<NodeId>;

    /// Its member's whole log.
    fn log(&self) -> &[LogEntry];

    /// The last log position it has applied; 0 for none.
    fn applied(&self) -> Index;

    /// Its fingerprint (of its airport and table of clients together)
    /// straight after it applied position `index`, or `None` if it has not.
    fn fingerprint_at(&self, index: Index) -> Option<u64>;
}

impl Inspect for Replica {
    fn id(&self) -> NodeId {
        Node::id(self)
    }

    fn peers(&self) -> &[NodeId] {
        Replica::peers(self)
    }

    fn status(&self) -> Status {
        Replica::status(self)
    }

    fn voted_for(&self) -> Option<NodeId> {
        Replica::voted_for(self)
    }

    fn log(&self) -> &[LogEntry] {
        Replica::log(self)
    }

    fn applied(&self) -> Index {
        self.last_applied().index
    }

    fn fingerprint_at(&self, index: Index) -> Option<u64> {
        Replica::fingerprint_at(self, index)
    }
}

/// The members of one Raft group, in order: a replica and its peers.
type Group = Vec<NodeId>;

/// The name of the Raft group `member` belongs to: the smallest id among
/// its members. A run may hold several groups (one per airport, later area
/// controllers too), each with its own terms and its own log, so records
/// about a group are kept under its name. Every node belongs to one group
/// at most, so no two groups share a name.
fn group(member: &impl Inspect) -> NodeId {
    member
        .peers()
        .iter()
        .copied()
        .fold(member.id(), NodeId::min)
}

/// A log position, or a count of positions, as a `usize`.
///
/// # Panics
/// If it does not fit, which no log in memory can reach.
fn to_usize(index: Index) -> usize {
    usize::try_from(index.0).expect("a log position fits in usize")
}

/// Every how many looks at a log a [`Shadow`] compares the whole of it.
const WHOLE_LOOK_EVERY: u32 = 128;

/// A checker's copy of one member's log as it last saw it, to tell how much
/// of the log has stayed the same since.
///
/// Comparing a whole log after every event would make a run's checking cost
/// grow with the square of its length. Every step that changes a correct
/// log changes its end (appending, or cutting off and appending), so the
/// shadow first looks at the last entry the copy and the log share: if it
/// is unchanged, and the log was not cut, the log has only grown. Anything
/// else (an entry changed or removed at the end) and every
/// [`WHOLE_LOOK_EVERY`]th look compare the two from position 1, so that a
/// change further back is still found, at worst a little later than it was
/// made: the [`Failure`] then gives the time it was found. So that a change
/// is not lost with the run, the checkers that keep shadows compare every
/// log whole at its end ([`Checker::at_end`]); [`LeadersOnlyAppend`] also
/// compares a leader's whole log when its stretch of leadership ends.
#[derive(Debug, Default)]
struct Shadow {
    /// The log as last seen.
    log: Vec<LogEntry>,
    /// How many times the shadow has been compared with the log.
    looks: u32,
}

impl Shadow {
    /// A copy of `log`.
    fn of(log: &[LogEntry]) -> Self {
        Self {
            log: log.to_vec(),
            looks: 0,
        }
    }

    /// Make the next look ([`Shadow::update`]) compare the whole log.
    fn look_whole_next(&mut self) {
        self.looks = WHOLE_LOOK_EVERY - 1;
    }

    /// Compare `log` with the copy, and return how many of its entries,
    /// from position 1, are unchanged since the last look. The copy then
    /// becomes `log`.
    fn update(&mut self, log: &[LogEntry]) -> usize {
        self.looks = (self.looks + 1) % WHOLE_LOOK_EVERY;
        let common = self.log.len().min(log.len());
        let grown = common == 0 || self.log[common - 1] == log[common - 1];
        let unchanged = if grown && self.looks != 0 {
            common
        } else {
            self.log
                .iter()
                .zip(log)
                .position(|(was, is)| was != is)
                .unwrap_or(common)
        };
        self.log.truncate(unchanged);
        self.log.extend_from_slice(&log[unchanged..]);
        unchanged
    }
}

/// Every running replica of the run, in `NodeId` order, with the life its
/// host is on (0 until its first restart).
fn running<N: Observe + AsReplica>(sim: &Sim<N>) -> impl Iterator<Item = (&Replica, u32)> {
    sim.nodes()
        .filter_map(AsReplica::as_replica)
        .map(|replica| {
            let life = sim.host(Node::id(replica)).map_or(0, SimHost::life);
            (replica, life)
        })
}

/// Every checker of Raft's rules (CH1 to CH8), fresh for a new run.
#[must_use]
pub fn raft_checkers<N: Observe + AsReplica>() -> Vec<Box<dyn Checker<N>>> {
    vec![
        Box::new(OneLeaderPerTerm::default()),
        Box::new(LeadersOnlyAppend::default()),
        Box::new(LogsMatch::default()),
        Box::new(LeadersAreComplete::default()),
        Box::new(SameEntryAtEachPosition::default()),
        Box::new(TermsOnlyRise::default()),
        Box::new(OneVotePerTerm::default()),
        Box::new(CommitOnlyRises::default()),
    ]
}

/// Every checker of the airport's rules that runs after each event (CH9 and
/// CH10), fresh for a new run. The third rule, [`SameAnswer`], can only be
/// judged at the end of a run, like [`Progress`].
#[must_use]
pub fn airport_checkers<N: Observe + AsReplica>() -> Vec<Box<dyn Checker<N>>> {
    vec![
        Box::new(ReplicasAgree::default()),
        Box::new(ExactlyOnce::default()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_reads_as_one_line_with_its_seed_and_time() {
        let failure = Failure {
            seed: 42,
            at: Ms(1_250),
            rule: OneLeaderPerTerm::RULE,
            detail: "nodes 1 and 3 have both been leader in term 2".into(),
        };
        assert_eq!(
            failure.to_string(),
            "seed 42, at 1250 ms: one leader per term broken: \
             nodes 1 and 3 have both been leader in term 2"
        );
    }

    #[test]
    fn a_shadow_sees_a_log_grow_or_be_cut() {
        use fake::entry;
        let log: Vec<LogEntry> = (1..=4).map(|n| entry(1, 0, n)).collect();
        let mut shadow = Shadow::of(&log[..2]);
        assert_eq!(shadow.update(&log), 2);
        assert_eq!(shadow.update(&log), 4);
        assert_eq!(shadow.update(&log[..3]), 3);
        // The last entry replaced.
        let mut changed = log[..3].to_vec();
        changed[2] = entry(2, 0, 3);
        assert_eq!(shadow.update(&changed), 2);
        assert_eq!(shadow.log, changed);
    }

    #[test]
    fn a_shadow_finds_a_change_further_back_at_its_next_whole_look() {
        use fake::entry;
        let log: Vec<LogEntry> = (1..=4).map(|n| entry(1, 0, n)).collect();
        let mut changed = log.clone();
        changed[1] = entry(1, 7, 2);
        let mut shadow = Shadow::of(&log);
        // Seen as unchanged until the whole log is compared.
        for _ in 1..WHOLE_LOOK_EVERY {
            assert_eq!(shadow.update(&changed), 4);
            shadow.log.clone_from(&log);
        }
        assert_eq!(shadow.update(&changed), 1);
    }
}

/// A made-up replica for the checkers' unit tests, which can be put in any
/// state, including ones a correct replica never reaches.
#[cfg(test)]
pub(crate) mod fake {
    use airport::Command;
    use det::{ClientId, Entry, Index, NodeId, Payload, Role, Status, Term, seq::Seq};
    use node::message::Request;

    use super::{Inspect, LogEntry};

    /// What a checker would read of one replica.
    #[derive(Clone, Debug)]
    pub struct Fake {
        /// Its address.
        pub id: NodeId,
        /// The rest of its group.
        pub peers: Vec<NodeId>,
        /// Its member's status.
        pub status: Status,
        /// Its member's vote.
        pub vote: Option<NodeId>,
        /// Its member's log.
        pub log: Vec<LogEntry>,
        /// Its fingerprint after each position applied: the last position
        /// applied is the length.
        pub fingerprints: Vec<u64>,
    }

    impl Fake {
        /// Replica `id` of the group of 1, 2 and 3, a brand new follower.
        pub fn new(id: u32) -> Self {
            Self {
                id: NodeId(id),
                peers: [1, 2, 3]
                    .into_iter()
                    .filter(|&p| p != id)
                    .map(NodeId)
                    .collect(),
                status: Status {
                    role: Role::Follower,
                    term: Term(0),
                    commit: Index(0),
                },
                vote: None,
                log: Vec::new(),
                fingerprints: Vec::new(),
            }
        }

        /// This replica as `role` in `term`.
        pub fn as_(mut self, role: Role, term: u64) -> Self {
            self.status.role = role;
            self.status.term = Term(term);
            self
        }

        /// This replica with an entry of each of these terms, the `n`th
        /// carrying request `n` (counting from 1) of client 0.
        pub fn with_log(mut self, terms: &[u64]) -> Self {
            self.log = terms
                .iter()
                .zip(1..)
                .map(|(&term, n)| entry(term, 0, n))
                .collect();
            self
        }

        /// This replica with commit position `commit`.
        pub fn committed(mut self, commit: u64) -> Self {
            self.status.commit = Index(commit);
            self
        }
    }

    /// An entry of `term` carrying request `n` (counting from 1) of
    /// `client`, which advances the airport's clock to `n` seconds.
    pub fn entry(term: u64, client: u32, n: u64) -> LogEntry {
        let seq = (0..n).fold(Seq::default(), |s, _| s.next());
        Entry {
            term: Term(term),
            payload: Payload::Command(Request {
                client: ClientId(client),
                seq,
                command: Command::AdvanceTime { now_ms: n * 1_000 },
            }),
        }
    }

    impl Inspect for Fake {
        fn id(&self) -> NodeId {
            self.id
        }

        fn peers(&self) -> &[NodeId] {
            &self.peers
        }

        fn status(&self) -> Status {
            self.status
        }

        fn voted_for(&self) -> Option<NodeId> {
            self.vote
        }

        fn log(&self) -> &[LogEntry] {
            &self.log
        }

        fn applied(&self) -> Index {
            Index(u64::try_from(self.fingerprints.len()).unwrap())
        }

        fn fingerprint_at(&self, index: Index) -> Option<u64> {
            let i = usize::try_from(index.0.checked_sub(1)?).ok()?;
            self.fingerprints.get(i).copied()
        }
    }
}
