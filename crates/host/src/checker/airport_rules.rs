//! The checkers of the airport's rules, above the Raft level (spec ticket
//! E2): replicas that applied the same position agree, each request changes
//! an airport at most once per life, and a whole run ends exactly where one
//! airport fed the scenario would.

use std::collections::{BTreeMap, btree_map::Entry as Slot};

use airport::{
    ConfigError, Output,
    scenario::{self, Scenario},
};
use det::{ClientId, Index, NodeId, Payload, seq::Seq};

use super::{AsReplica, Checker, Inspect, Violation, group, running, to_usize};
use crate::{observe::Observe, run::RunNode, sim::Sim};

/// Any two replicas that have applied the same position report the same
/// fingerprint at it (spec ticket E2, invariant CH9).
///
/// Records, for each group, the first fingerprint seen at each position,
/// and compares every replica's with it as it applies, including what a
/// replica applies again after a restart.
#[derive(Debug, Default)]
pub struct ReplicasAgree {
    /// For each group, the fingerprint after each position.
    fingerprints: BTreeMap<NodeId, Vec<u64>>,
    /// For each replica: its life, and how many positions it has been seen
    /// to apply in that life.
    seen: BTreeMap<NodeId, (u32, usize)>,
}

impl ReplicasAgree {
    /// The rule's name in failures.
    pub const RULE: &'static str = "replicas agree";

    /// Take note of one replica, in life `life` of its host, as seen after
    /// an event.
    ///
    /// # Errors
    /// If its fingerprint at a position it has applied since last seen
    /// differs from the one first seen there, or it reports none.
    pub fn observe(&mut self, replica: &impl Inspect, life: u32) -> Result<(), Violation> {
        let id = replica.id();
        let from = match self.seen.get(&id) {
            Some(&(l, n)) if l == life => n,
            _ => 0,
        };
        let applied = to_usize(replica.applied());
        let record = self.fingerprints.entry(group(replica)).or_default();
        for i in from..applied {
            let index = Index(i as u64 + 1);
            let Some(fingerprint) = replica.fingerprint_at(index) else {
                return Err(Violation {
                    rule: Self::RULE,
                    detail: format!(
                        "replica {id} has applied position {index} but reports no fingerprint at it"
                    ),
                });
            };
            match record.get(i) {
                Some(&first) if first != fingerprint => {
                    return Err(Violation {
                        rule: Self::RULE,
                        detail: format!(
                            "replica {id} has fingerprint {fingerprint:016x} at position {index}, \
                             where another had {first:016x}"
                        ),
                    });
                }
                Some(_) => {}
                None => record.push(fingerprint),
            }
        }
        self.seen.insert(id, (life, applied.max(from)));
        Ok(())
    }
}

impl<N: Observe + AsReplica> Checker<N> for ReplicasAgree {
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        for (replica, life) in running(sim) {
            self.observe(replica, life)?;
        }
        Ok(())
    }
}

/// What [`ExactlyOnce`] knows of one life of one replica.
#[derive(Debug, Default)]
struct Life {
    /// Which life of the replica.
    number: u32,
    /// How many positions it has been seen to apply in this life.
    seen: usize,
    /// For each client's request that changed the replica, the position
    /// at which it did.
    changed: BTreeMap<(ClientId, Seq), Index>,
}

/// For each client and `seq`, each replica changes its airport at most once
/// per life, however many times the request appears in the log (spec ticket
/// E2, invariant CH10).
///
/// A replica's fingerprint covers its airport and its table of clients, and
/// applying a request it has not applied before always changes the table.
/// One it has already applied must change neither. So, for each position a
/// replica applies, the checker reads the request at that position of its
/// log and whether the fingerprint after it differs from the one before,
/// and fails on the second change made by the same request in one life. The
/// first position of a life has no fingerprint before it; whatever request
/// is there cannot have been applied before in that life, so it is counted
/// as a change.
#[derive(Debug, Default)]
pub struct ExactlyOnce {
    /// For each replica, what is known of its current life.
    replicas: BTreeMap<NodeId, Life>,
}

impl ExactlyOnce {
    /// The rule's name in failures.
    pub const RULE: &'static str = "exactly once";

    /// Take note of one replica, in life `life` of its host, as seen after
    /// an event.
    ///
    /// # Errors
    /// If a request at a position it has applied since last seen changed it,
    /// and the same request had already changed it in this life.
    pub fn observe(&mut self, replica: &impl Inspect, life: u32) -> Result<(), Violation> {
        let id = replica.id();
        let state = self.replicas.entry(id).or_default();
        if state.number != life {
            *state = Life {
                number: life,
                ..Life::default()
            };
        }
        let applied = to_usize(replica.applied());
        let log = replica.log();
        for i in state.seen..applied {
            let Some(Payload::Command(request)) = log.get(i).map(|e| &e.payload) else {
                continue;
            };
            let index = Index(i as u64 + 1);
            let changed =
                i == 0 || replica.fingerprint_at(index) != replica.fingerprint_at(Index(i as u64));
            if !changed {
                continue;
            }
            match state.changed.entry((request.client, request.seq)) {
                Slot::Vacant(slot) => {
                    slot.insert(index);
                }
                Slot::Occupied(first) => {
                    return Err(Violation {
                        rule: Self::RULE,
                        detail: format!(
                            "replica {id} applied client {}'s {:?} at positions {} and {index}, in life {life}",
                            request.client,
                            request.seq,
                            first.get()
                        ),
                    });
                }
            }
        }
        state.seen = state.seen.max(applied);
        Ok(())
    }
}

impl<N: Observe + AsReplica> Checker<N> for ExactlyOnce {
    fn check(&mut self, sim: &Sim<N>) -> Result<(), Violation> {
        for (replica, life) in running(sim) {
            self.observe(replica, life)?;
        }
        Ok(())
    }
}

/// At the end of a run, every live replica's airport fingerprint, and the
/// driver's collected outputs in order, equal what `scenario::run` gives for
/// the same scenario with no replication at all (spec ticket E2, invariant
/// CH11).
///
/// With one client sending one request at a time, the agreed log holds the
/// scenario's commands in the scenario's order, so a correct run ends in
/// exactly the state Phase 1 computes, however the network behaved. Phase
/// 1's own tests show that state obeys the aviation rules, so they are not
/// checked again here.
///
/// Unlike the other checkers this one is not run after every event: it can
/// only be judged once the run is over. It is the last line of the run's
/// [`Report`](crate::run::Report).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SameAnswer {
    /// Every output of one airport fed the scenario, in order.
    outputs: Vec<Output>,
    /// That airport's fingerprint at the end, as 16 hexadecimal digits.
    fingerprint: String,
}

impl SameAnswer {
    /// The rule's name in failures.
    pub const RULE: &'static str = "same answer as one airport";

    /// The answer one airport gives for `scenario`: its outputs and final
    /// fingerprint, from `scenario::run`.
    ///
    /// # Errors
    /// If the scenario's airport is not valid.
    pub fn new(scenario: &Scenario) -> Result<Self, ConfigError> {
        let alone = scenario::run(scenario)?;
        Ok(Self {
            outputs: alone.outputs,
            fingerprint: alone.end.fingerprint,
        })
    }

    /// One airport's final fingerprint, as 16 hexadecimal digits.
    #[must_use]
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// One airport's outputs, in order.
    #[must_use]
    pub fn outputs(&self) -> &[Output] {
        &self.outputs
    }

    /// Judge a finished run: its driver's outputs and every running
    /// replica's airport.
    ///
    /// # Errors
    /// The [`Violation`] if either differs from one airport's.
    pub fn check(&self, sim: &Sim<RunNode>) -> Result<(), Violation> {
        let airports = sim.replicas().map(|r| (r.id(), r.airport().fingerprint()));
        self.compare(sim.driver().outputs(), airports)
    }

    /// Compare a driver's collected `outputs` and the final airport
    /// fingerprint of each replica in `airports` with one airport's.
    ///
    /// # Errors
    /// The [`Violation`] if the outputs differ, or any fingerprint does.
    pub fn compare(
        &self,
        outputs: &[Output],
        airports: impl IntoIterator<Item = (NodeId, u64)>,
    ) -> Result<(), Violation> {
        if outputs != self.outputs.as_slice() {
            let first = outputs
                .iter()
                .zip(&self.outputs)
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| outputs.len().min(self.outputs.len()));
            return Err(Violation {
                rule: Self::RULE,
                detail: format!(
                    "the driver collected {} outputs where one airport gives {}, \
                     the first difference at output {}",
                    outputs.len(),
                    self.outputs.len(),
                    first + 1
                ),
            });
        }
        for (id, fingerprint) in airports {
            let fingerprint = format!("{fingerprint:016x}");
            if fingerprint != self.fingerprint {
                return Err(Violation {
                    rule: Self::RULE,
                    detail: format!(
                        "replica {id}'s airport ends with fingerprint {fingerprint}, \
                         where one airport ends with {}",
                        self.fingerprint
                    ),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use airport::{AirportConfig, Command};

    use super::*;
    use crate::checker::fake::{Fake, entry};

    /// A fake with these log entries (term 1, client 0, request `n`), each
    /// applied, with these fingerprints after them.
    fn replica(id: u32, requests: &[u64], fingerprints: &[u64]) -> Fake {
        let mut fake = Fake::new(id);
        fake.log = requests.iter().map(|&n| entry(1, 0, n)).collect();
        fake.fingerprints = fingerprints.to_vec();
        fake
    }

    #[test]
    fn replicas_with_the_same_fingerprints_agree_even_after_a_restart() {
        let mut checker = ReplicasAgree::default();
        checker.observe(&replica(1, &[1, 2], &[10, 20]), 0).unwrap();
        checker.observe(&replica(2, &[1], &[10]), 0).unwrap();
        checker
            .observe(&replica(2, &[1, 2, 3], &[10, 20, 30]), 0)
            .unwrap();
        // Restarted, node 1 applies everything again.
        checker.observe(&replica(1, &[1, 2, 3], &[10]), 1).unwrap();
        checker
            .observe(&replica(1, &[1, 2, 3], &[10, 20, 30]), 1)
            .unwrap();
    }

    #[test]
    fn replicas_with_different_fingerprints_at_a_position_fail() {
        let mut checker = ReplicasAgree::default();
        checker.observe(&replica(1, &[1, 2], &[10, 20]), 0).unwrap();
        let violation = checker
            .observe(&replica(3, &[1, 2], &[10, 21]), 0)
            .unwrap_err();
        assert_eq!(violation.rule, "replicas agree");
        assert_eq!(
            violation.detail,
            "replica 3 has fingerprint 0000000000000015 at position 2, \
             where another had 0000000000000014"
        );
    }

    #[test]
    fn a_restarted_replica_that_rebuilds_differently_fails() {
        let mut checker = ReplicasAgree::default();
        checker.observe(&replica(1, &[1, 2], &[10, 20]), 0).unwrap();
        assert!(checker.observe(&replica(1, &[1, 2], &[11]), 1).is_err());
    }

    #[test]
    fn a_repeat_that_changes_nothing_passes() {
        let mut checker = ExactlyOnce::default();
        // Request 1 at positions 1 and 3, a no-op entry at 2: the repeat
        // leaves the fingerprint as it was.
        let mut fake = replica(1, &[1, 1, 1], &[10, 10, 10]);
        fake.log[1].payload = Payload::Noop;
        checker.observe(&fake, 0).unwrap();
        // Request 2 changes it once, then repeats.
        fake.log.extend([entry(1, 0, 2), entry(1, 0, 2)]);
        fake.fingerprints.extend([20, 20]);
        checker.observe(&fake, 0).unwrap();
        // After a restart the same requests change it once each again.
        checker
            .observe(&replica(1, &[1, 2, 2], &[10, 20, 20]), 1)
            .unwrap();
    }

    #[test]
    fn a_repeat_that_changes_the_airport_fails() {
        let mut checker = ExactlyOnce::default();
        checker.observe(&replica(1, &[1, 2], &[10, 20]), 0).unwrap();
        // Request 2 is committed again, and applied again.
        let violation = checker
            .observe(&replica(1, &[1, 2, 2], &[10, 20, 30]), 0)
            .unwrap_err();
        assert_eq!(violation.rule, "exactly once");
        assert_eq!(
            violation.detail,
            "replica 1 applied client 0's Seq(2) at positions 2 and 3, in life 0"
        );
    }

    #[test]
    fn requests_of_other_clients_are_told_apart() {
        let mut checker = ExactlyOnce::default();
        let mut fake = replica(1, &[1], &[10]);
        fake.log.push(entry(1, 5, 1));
        fake.fingerprints.push(11);
        checker.observe(&fake, 0).unwrap();
        // Client 5's request 1 changes it a second time: that fails.
        fake.log.push(entry(1, 5, 1));
        fake.fingerprints.push(12);
        assert!(checker.observe(&fake, 0).is_err());
    }

    fn scenario() -> Scenario {
        Scenario {
            airport: AirportConfig::single_runway(),
            commands: vec![
                Command::RequestLanding {
                    flight: "BA1".into(),
                    aircraft: "A320".into(),
                    earliest_ms: 0,
                    onward: None,
                    hold_ms: None,
                },
                Command::AdvanceTime { now_ms: 600_000 },
            ],
        }
    }

    #[test]
    fn the_answer_of_one_airport_is_the_same_answer() {
        let scenario = scenario();
        let answer = SameAnswer::new(&scenario).unwrap();
        let alone = scenario::run(&scenario).unwrap();
        assert!(!answer.outputs().is_empty());
        let fingerprint = u64::from_str_radix(answer.fingerprint(), 16).unwrap();
        answer
            .compare(
                &alone.outputs,
                [(NodeId(1), fingerprint), (NodeId(2), fingerprint)],
            )
            .unwrap();
    }

    #[test]
    fn missing_outputs_or_another_airport_fail() {
        let answer = SameAnswer::new(&scenario()).unwrap();
        let outputs = answer.outputs().to_vec();
        let fingerprint = u64::from_str_radix(answer.fingerprint(), 16).unwrap();
        let violation = answer
            .compare(&outputs[..1], [(NodeId(1), fingerprint)])
            .unwrap_err();
        assert_eq!(violation.rule, "same answer as one airport");
        assert_eq!(
            violation.detail,
            format!(
                "the driver collected 1 outputs where one airport gives {}, \
                 the first difference at output 2",
                outputs.len()
            )
        );
        let mut swapped = outputs.clone();
        swapped.swap(0, 1);
        assert!(answer.compare(&swapped, []).is_err());
        let violation = answer
            .compare(&outputs, [(NodeId(1), fingerprint), (NodeId(2), 7)])
            .unwrap_err();
        assert_eq!(
            violation.detail,
            format!(
                "replica 2's airport ends with fingerprint 0000000000000007, \
                 where one airport ends with {}",
                answer.fingerprint()
            )
        );
    }

    #[test]
    fn an_invalid_airport_has_no_answer() {
        let mut bad = scenario();
        bad.airport.runways.clear();
        assert!(SameAnswer::new(&bad).is_err());
    }
}
