//! Checkers: rules that must hold after every event of every run.
//!
//! A [`Checker`] runs inside the [`Sim`] after every event and fails the run
//! if its rule is broken. Checkers belong to the simulation, not to the
//! system: no node and no host knows they exist, and they are the one place
//! allowed to look at several nodes at once. They see a replica only through
//! its read-only accessors ([`AsReplica`] hands them a shared reference).
//!
//! Like `tests/invariants.rs` in the airport crate, a checker may share types
//! with the code it checks but none of its logic: it works out what must be
//! true from what it can see, and remembers what it needs across the run.
//!
//! [`Sim`]: crate::sim::Sim

use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
};

use det::{Ms, NodeId, Role, Status, Term};
use node::{Node, Replica};
use serde::Serialize;

use crate::{observe::Observe, sim::Sim};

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
    /// The simulated time of the event after which the rule was broken.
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

/// Every checker of Raft's rules, fresh for a new run.
#[must_use]
pub fn raft_checkers<N: Observe + AsReplica>() -> Vec<Box<dyn Checker<N>>> {
    vec![Box::new(OneLeaderPerTerm::default())]
}

/// The members of one Raft group, in order: a replica and its peers.
type Group = Vec<NodeId>;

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
            Entry::Vacant(first) => {
                first.insert(id);
                Ok(())
            }
            Entry::Occupied(seen) if *seen.get() == id => Ok(()),
            Entry::Occupied(seen) => Err(Violation {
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
        for replica in sim.nodes().filter_map(AsReplica::as_replica) {
            self.observe(replica.id(), replica.peers(), replica.status())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use det::Index;

    use super::*;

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
}
