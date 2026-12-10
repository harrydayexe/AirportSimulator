//! The checker of progress once the faults stop (spec ticket E3): after the
//! heal at the end of a fault schedule, and a fixed stretch of calm, the
//! group has a leader, the driver has every answer, and the replicas have
//! all applied the same last position.

use std::fmt::Write as _;

use det::{NodeId, Role};

use super::{AsReplica, Inspect, Violation};
use crate::{run::RunNode, sim::Sim};

/// Within a fixed stretch of simulated time after the heal, there is a
/// leader, the driver has received the outputs of every command in the
/// scenario, and every replica has applied the same last position (spec
/// ticket E3, invariant CH12).
///
/// Safety is checked after every event; this is the one rule about
/// liveness. Before the heal, the hostile level may keep the group from
/// making any progress for as long as it likes. After it, every replica is
/// running, every link is open and the network is calm, so a correct group
/// elects a leader and finishes the scenario within
/// [`Schedule::AFTER_HEAL`](crate::faults::Schedule::AFTER_HEAL). A run in
/// which it does not is a failure, with its seed, like any other: the run
/// itself always ends, at the end of its schedule.
///
/// Like [`SameAnswer`](super::SameAnswer) it is judged once, at the end of
/// the run, and is a line of the run's [`Report`](crate::run::Report).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress;

impl Progress {
    /// The rule's name in failures.
    pub const RULE: &'static str = "progress once the faults stop";

    /// Judge a run at its end.
    ///
    /// # Errors
    /// The [`Violation`] naming the first of the three conditions that does
    /// not hold.
    pub fn check(sim: &Sim<RunNode>) -> Result<(), Violation> {
        let driver = sim.driver();
        let replicas: Vec<(NodeId, Option<&dyn Inspect>)> = driver
            .client()
            .replicas()
            .iter()
            .map(|&id| {
                let replica = sim
                    .node(id)
                    .and_then(AsReplica::as_replica)
                    .map(|r| r as &dyn Inspect);
                (id, replica)
            })
            .collect();
        Self::judge(driver.answered(), driver.commands(), &replicas)
    }

    /// Judge the end of a run from what the driver says (`answered` of
    /// `commands`) and every replica of the group, `None` for one that is
    /// crashed.
    ///
    /// # Errors
    /// The [`Violation`] naming the first of the three conditions that does
    /// not hold.
    pub fn judge(
        answered: usize,
        commands: usize,
        replicas: &[(NodeId, Option<&dyn Inspect>)],
    ) -> Result<(), Violation> {
        let fail = |detail: String| {
            Err(Violation {
                rule: Self::RULE,
                detail,
            })
        };
        if let Some((id, _)) = replicas.iter().find(|(_, r)| r.is_none()) {
            return fail(format!("replica {id} is not running"));
        }
        let running: Vec<&dyn Inspect> = replicas.iter().filter_map(|&(_, r)| r).collect();
        // A leader of the latest term: one cut off in an earlier term may
        // still believe it leads, but leads nobody.
        let latest = running.iter().map(|r| r.status().term).max();
        let leads = running
            .iter()
            .any(|r| r.status().role == Role::Leader && Some(r.status().term) == latest);
        if !leads {
            let mut roles = String::new();
            for r in &running {
                let status = r.status();
                let _ = write!(
                    roles,
                    ", replica {} {} in term {}",
                    r.id(),
                    format!("{:?}", status.role).to_lowercase(),
                    status.term
                );
            }
            return fail(format!("no leader at the end{roles}"));
        }
        if answered < commands {
            return fail(format!(
                "the driver has the answers to {answered} of {commands} commands"
            ));
        }
        let first = running.first().map(|r| r.applied());
        if running.iter().any(|r| Some(r.applied()) != first) {
            let mut applied = String::new();
            for r in &running {
                let _ = write!(applied, ", replica {} {}", r.id(), r.applied());
            }
            return fail(format!(
                "the replicas end at different last positions applied{applied}"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::fake::Fake;

    fn judge(answered: usize, replicas: &[Option<&Fake>]) -> Result<(), Violation> {
        let replicas: Vec<(NodeId, Option<&dyn Inspect>)> = replicas
            .iter()
            .zip(1..)
            .map(|(r, id)| (NodeId(id), r.map(|r| r as &dyn Inspect)))
            .collect();
        Progress::judge(answered, 10, &replicas)
    }

    /// Replica `id` in `term`, as `role`, having applied `applied`
    /// positions.
    fn replica(id: u32, role: Role, term: u64, applied: u64) -> Fake {
        let mut fake = Fake::new(id).as_(role, term);
        fake.fingerprints = (0..applied).collect();
        fake
    }

    #[test]
    fn a_led_group_that_finished_and_agrees_has_made_progress() {
        let leader = replica(1, Role::Leader, 3, 12);
        let follower = replica(2, Role::Follower, 3, 12);
        let other = replica(3, Role::Follower, 3, 12);
        assert_eq!(
            judge(10, &[Some(&leader), Some(&follower), Some(&other)]),
            Ok(())
        );
    }

    #[test]
    fn a_group_with_no_leader_has_not() {
        let candidate = replica(1, Role::Candidate, 4, 12);
        let follower = replica(2, Role::Follower, 3, 12);
        let failure = judge(10, &[Some(&candidate), Some(&follower)]).unwrap_err();
        assert_eq!(failure.rule, Progress::RULE);
        assert_eq!(
            failure.detail,
            "no leader at the end, replica 1 candidate in term 4, replica 2 follower in term 3"
        );
    }

    #[test]
    fn a_leader_of_an_earlier_term_does_not_count() {
        let stale = replica(1, Role::Leader, 2, 12);
        let candidate = replica(2, Role::Candidate, 3, 12);
        let failure = judge(10, &[Some(&stale), Some(&candidate)]).unwrap_err();
        assert!(
            failure.detail.starts_with("no leader"),
            "{}",
            failure.detail
        );
    }

    #[test]
    fn a_crashed_replica_is_no_progress() {
        let leader = replica(1, Role::Leader, 3, 12);
        let failure = judge(10, &[Some(&leader), None]).unwrap_err();
        assert_eq!(failure.detail, "replica 2 is not running");
    }

    #[test]
    fn an_unfinished_driver_is_no_progress() {
        let leader = replica(1, Role::Leader, 3, 12);
        let failure = judge(9, &[Some(&leader)]).unwrap_err();
        assert_eq!(
            failure.detail,
            "the driver has the answers to 9 of 10 commands"
        );
    }

    #[test]
    fn replicas_that_end_apart_have_not_made_progress() {
        let leader = replica(1, Role::Leader, 3, 12);
        let behind = replica(2, Role::Follower, 3, 11);
        let failure = judge(10, &[Some(&leader), Some(&behind)]).unwrap_err();
        assert_eq!(
            failure.detail,
            "the replicas end at different last positions applied, replica 1 12, replica 2 11"
        );
    }
}
