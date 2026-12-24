//! One seeded trial: a short scenario played by a replicated run under the
//! fault schedule of one [`Level`], judged by every checker (spec ticket
//! F1).
//!
//! A trial is fixed by its seed, its level and its number of replicas: the
//! seed picks the scenario's traffic, the schedule of faults and every
//! replica's generator, so the same three numbers always give the same run.
//! In a build with the deliberate mistakes of spec ticket E4, it is also
//! fixed by the switches it is played with ([`Switches`]); in a normal build
//! there are none.
//! The command line sweeps trials seed after seed and replays the one that
//! failed, and the browser shows the trace of one; both go through here, as
//! do the host's own fault tests, so they all play exactly the same runs.
//!
//! A trial played with its trace on is a [`Replay`] (spec ticket G1): the
//! nodes as they started, the trace, and how the run ended, as JSON that the
//! command line (`replay --json`) and the browser (`runTrial`) both print,
//! so that the two can be compared entry by entry (ticket F2).

use std::fmt;

use airport::scenario::{self, Scenario};
use det::{Ms, NodeId};
use node::Node;
use serde::{Serialize, Serializer};

use crate::{
    checker::SameAnswer,
    faults::{Level, Schedule},
    mistakes::Switches,
    observe::Observe,
    run::{Report, RunConfig, RunNode, RunView, build_with_faults},
    sim::Sim,
    trace::Trace,
};

/// When a trial's fault schedule heals. The run ends
/// [`Schedule::AFTER_HEAL`] later.
pub const HEAL: Ms = Ms(15_000);

/// How many commands a trial's scenario has.
pub const COMMANDS: usize = 120;

/// The scenario a trial from `seed` plays: the first [`COMMANDS`] commands
/// of an hour of demo traffic from `seed`, at 30 arrivals and 30 departures
/// an hour. Traffic, a wind change and ticks of airport time, enough to keep
/// the driver busy while the faults happen.
#[must_use]
pub fn short_scenario(seed: u64) -> Scenario {
    let mut scenario = scenario::demo(seed, 1, 30, 30);
    scenario.commands.truncate(COMMANDS);
    scenario
}

/// What fixes one trial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trial {
    /// The seed everything in the run comes from.
    pub seed: u64,
    /// How hard the faults are.
    pub level: Level,
    /// How many replicas the airport has: at least one, and at most
    /// [`Trial::MAX_REPLICAS`].
    pub replicas: u32,
    /// The deliberate mistakes it is played with: none in a normal build.
    pub mistakes: Switches,
}

impl Trial {
    /// The number of replicas a trial has unless told otherwise.
    pub const REPLICAS: u32 = 3;

    /// The most replicas a trial may have; the command line refuses more.
    /// Nine tolerates four replicas failing at once, more than any test
    /// needs, and keeps one seed well under a second: a run's cost grows
    /// faster than its number of replicas (a calm seed takes over a second
    /// with 20). It is also far below what the fault schedule can split into
    /// two sides (fewer than 64 nodes, the driver included).
    pub const MAX_REPLICAS: u32 = 9;

    /// The trial of `seed` at `level`, with [`Trial::REPLICAS`] replicas
    /// and no mistakes.
    #[must_use]
    pub fn new(seed: u64, level: Level) -> Self {
        Self {
            seed,
            level,
            replicas: Self::REPLICAS,
            mistakes: Switches::NONE,
        }
    }

    /// The trial's run, built but not yet played, with its schedule of
    /// faults and one airport's answer for its scenario to judge it by.
    /// Turn tracing on ([`Sim::set_tracing`]) before playing it to keep a
    /// trace, then play it with [`Sim::finish`], with the trial's mistakes
    /// switched on ([`Switches::make`]) throughout.
    ///
    /// # Panics
    /// If the trial has no replicas, a bug in the caller. A trial with more
    /// than [`Trial::MAX_REPLICAS`] is not refused here, but may be stopped
    /// by an assertion or take minutes, so callers refuse it first.
    #[must_use]
    pub fn build(&self) -> (Sim<RunNode>, Schedule, SameAnswer) {
        let scenario = short_scenario(self.seed);
        let answer = SameAnswer::new(&scenario).expect("the demo airport is valid");
        let config = RunConfig {
            replicas: self.replicas,
            ..RunConfig::default()
        };
        let (sim, schedule) = build_with_faults(self.seed, &scenario, config, self.level, HEAL)
            .expect("the demo airport is valid");
        (sim, schedule, answer)
    }

    /// Play the trial to its end, with tracing off, and report on it.
    ///
    /// # Panics
    /// As [`Trial::build`] does, or if an assertion in the code stops the
    /// run.
    #[must_use]
    pub fn run(&self) -> Report {
        let _on = self.mistakes.make();
        let (mut sim, schedule, answer) = self.build();
        sim.finish(&schedule, &answer)
    }

    /// Play the trial to its end with the trace on, and keep everything
    /// needed to watch it again.
    ///
    /// # Panics
    /// As [`Trial::run`] does. A caller that can catch the panic of an
    /// assertion, and still wants the trace up to it, builds the replay in
    /// steps instead: [`Trial::build`], [`Replay::watch`], [`Sim::finish`],
    /// then [`Replay::new`].
    #[must_use]
    pub fn replay(&self) -> Replay {
        let _on = self.mistakes.make();
        let (mut sim, schedule, answer) = self.build();
        let start = Replay::watch(&mut sim);
        let report = sim.finish(&schedule, &answer);
        Replay::new(self, start, &sim, Ok(&report))
    }
}

/// A trial played with its trace on: what the web view walks through to
/// show one run, record by record.
///
/// Its JSON is an object with the trial's `seed` (as decimal digits, since a
/// browser cannot hold every 64-bit number exactly), `level` and
/// `replicas`; `mistakes`, the numbers of its switches, only if it has any;
/// `start`, each node's view before anything happened; `trace`,
/// every record in order ([`Trace::to_json`]); and `end`, how it ended.
/// Each node's view at any point is the last `changed` record for it, or
/// its `start` view if there is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Replay {
    /// The seed the run was started from.
    #[serde(serialize_with = "as_digits")]
    pub seed: u64,
    /// How hard the faults were.
    pub level: Level,
    /// How many replicas the airport had.
    pub replicas: u32,
    /// The deliberate mistakes it was played with, if any.
    #[serde(skip_serializing_if = "none")]
    pub mistakes: Switches,
    /// Every node's view when tracing started, before the run's first
    /// event, in `NodeId` order: the driver, then the replicas.
    pub start: Vec<Start>,
    /// Everything that happened, in order.
    pub trace: Trace<RunView>,
    /// How the run ended.
    pub end: End,
}

/// One node's view when a [`Replay`] started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Start {
    /// The node.
    pub node: NodeId,
    /// Its view.
    pub view: RunView,
}

/// How the run of a [`Replay`] ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum End {
    /// It played to the end of its schedule and every rule held.
    Passed {
        /// The simulated time it ended at.
        at: Ms,
        /// How many of the scenario's commands the driver had answered.
        answered: usize,
        /// How many commands the scenario has.
        commands: usize,
        /// One airport's final fingerprint for the scenario, which every
        /// replica reached.
        fingerprint: String,
    },
    /// A rule broke: one checked after every event, which stopped the run
    /// there, or one judged at the end of the run.
    Failed {
        /// The simulated time it ended at.
        at: Ms,
        /// How many of the scenario's commands the driver had answered.
        answered: usize,
        /// How many commands the scenario has.
        commands: usize,
        /// The rule that broke first.
        rule: &'static str,
        /// What its checker saw.
        detail: String,
        /// One airport's final fingerprint for the scenario.
        fingerprint: String,
    },
    /// An assertion in the code stopped the run.
    Stopped {
        /// The simulated time it stopped at.
        at: Ms,
        /// What the assertion said.
        message: String,
    },
}

impl Replay {
    /// Turn the trace of `sim`, a run not yet played, on, and return each
    /// node's view as it is now: the [`Replay::start`] of its replay.
    pub fn watch(sim: &mut Sim<RunNode>) -> Vec<Start> {
        sim.set_tracing(true);
        sim.nodes()
            .map(|node| Start {
                node: node.id(),
                view: node.view(),
            })
            .collect()
    }

    /// The replay of `trial`, whose run `sim` was watched from `start`
    /// ([`Replay::watch`]) and has ended: with its `report`, or stopped by
    /// an assertion that said the message in the `Err`.
    #[must_use]
    pub fn new(
        trial: &Trial,
        start: Vec<Start>,
        sim: &Sim<RunNode>,
        ended: Result<&Report, &str>,
    ) -> Self {
        let end = match ended {
            Err(message) => End::Stopped {
                at: sim.now(),
                message: message.to_owned(),
            },
            Ok(report) => match report.first_failure() {
                None => End::Passed {
                    at: report.at,
                    answered: report.answered,
                    commands: report.commands,
                    fingerprint: report.fingerprint.clone(),
                },
                Some(failure) => End::Failed {
                    at: report.at,
                    answered: report.answered,
                    commands: report.commands,
                    rule: failure.rule,
                    detail: failure.detail.clone(),
                    fingerprint: report.fingerprint.clone(),
                },
            },
        };
        Self {
            seed: trial.seed,
            level: trial.level,
            replicas: trial.replicas,
            mistakes: trial.mistakes,
            start,
            trace: sim.trace().clone(),
            end,
        }
    }

    /// The replay as one JSON object.
    ///
    /// # Panics
    /// Never: every part of a replay serialises.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a replay serialises to JSON")
    }
}

/// Whether `mistakes` holds no switch: a replay's JSON then leaves them out.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde hands a field over by reference"
)]
fn none(mistakes: &Switches) -> bool {
    mistakes.is_empty()
}

/// Write a number as a string of its decimal digits.
fn as_digits<T: fmt::Display, S: Serializer>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_scenario_is_the_start_of_the_demo() {
        let scenario = short_scenario(3);
        assert_eq!(scenario.commands.len(), COMMANDS);
        let demo = scenario::demo(3, 1, 30, 30);
        assert_eq!(scenario.commands[..], demo.commands[..COMMANDS]);
        assert_ne!(short_scenario(4), scenario);
    }

    #[test]
    fn a_trial_passes_and_says_so_the_same_way_twice() {
        let trial = Trial::new(1, Level::Rough);
        let report = trial.run();
        assert!(report.passed(), "{report}");
        assert_eq!(report.seed, 1);
        assert_eq!(report.answered, COMMANDS);
        assert_eq!(trial.run(), report);
    }

    #[test]
    #[ignore = "simulation: run by `just sims`"]
    fn a_replay_is_the_run_with_its_trace() {
        let trial = Trial::new(2, Level::Rough);
        let replay = trial.replay();
        assert_eq!(trial.replay(), replay);
        let report = trial.run();
        assert_eq!(
            replay.end,
            End::Passed {
                at: report.at,
                answered: COMMANDS,
                commands: COMMANDS,
                fingerprint: report.fingerprint.clone(),
            }
        );
        // The trace is the one a run built by hand records.
        let (mut sim, schedule, answer) = trial.build();
        sim.set_tracing(true);
        assert_eq!(sim.finish(&schedule, &answer), report);
        assert_eq!(sim.trace(), &replay.trace);
        // The driver, then the replicas, each as it was before anything
        // happened.
        let nodes: Vec<u32> = replay.start.iter().map(|start| start.node.0).collect();
        assert_eq!(nodes, [0, 1, 2, 3]);
        assert!(matches!(replay.start[0].view, RunView::Driver(_)));
        assert!(matches!(replay.start[1].view, RunView::Replica(view) if view.term.0 == 0));
    }

    #[test]
    fn a_replay_writes_its_seed_as_digits() {
        let trial = Trial::new(u64::MAX, Level::Calm);
        let json: serde_json::Value = serde_json::from_str(&trial.replay().to_json()).unwrap();
        assert_eq!(json["seed"], "18446744073709551615");
        assert_eq!(json["level"], "calm");
        assert_eq!(json["replicas"], 3);
        assert_eq!(json["end"]["outcome"], "passed");
        assert_eq!(json["start"][0]["view"]["kind"], "driver");
        assert_eq!(json["start"][1]["view"]["role"], "follower");
        assert!(json["trace"].as_array().is_some_and(|t| !t.is_empty()));
    }

    #[test]
    fn a_replay_says_which_rule_broke_or_what_stopped_it() {
        let trial = Trial::new(0, Level::Calm);
        let (mut sim, schedule, answer) = trial.build();
        let start = Replay::watch(&mut sim);
        let mut report = sim.finish(&schedule, &answer);
        let stopped = Replay::new(&trial, start.clone(), &sim, Err("H1: no"));
        assert_eq!(
            stopped.end,
            End::Stopped {
                at: sim.now(),
                message: "H1: no".into()
            }
        );
        report.same_answer = Some(crate::checker::Failure {
            seed: 0,
            at: report.at,
            rule: SameAnswer::RULE,
            detail: "differs".into(),
        });
        let failed = Replay::new(&trial, start, &sim, Ok(&report));
        let json: serde_json::Value = serde_json::from_str(&failed.to_json()).unwrap();
        assert_eq!(json["end"]["outcome"], "failed");
        assert_eq!(json["end"]["rule"], SameAnswer::RULE);
        assert_eq!(json["end"]["detail"], "differs");
    }

    #[test]
    fn every_copy_of_a_message_is_closed_once_at_most() {
        use std::collections::BTreeMap;

        use crate::trace::{DropReason, TraceEvent};
        // A hostile run, with crashes, blocked links, losses and repeats.
        let replay = Trial::new(2, Level::Hostile).replay();
        let mut open: BTreeMap<(NodeId, NodeId, &str), i64> = BTreeMap::new();
        let mut crashed = 0;
        for record in replay.trace.records() {
            let (from, to, message, change) = match &record.event {
                TraceEvent::Sent { from, to, message }
                | TraceEvent::Requested { from, to, message }
                | TraceEvent::Duplicated { from, to, message } => (from, to, message, 1),
                TraceEvent::Delivered { from, to, message }
                | TraceEvent::Received { from, to, message } => (from, to, message, -1),
                TraceEvent::Dropped {
                    from,
                    to,
                    message,
                    why,
                } => {
                    crashed += i32::from(*why == DropReason::Crashed);
                    (from, to, message, -1)
                }
                _ => continue,
            };
            let count = open.entry((*from, *to, message.as_str())).or_default();
            *count += change;
            assert!(*count >= 0, "closed more than sent: {record}");
        }
        assert!(crashed > 0, "no message reached a crashed replica");
    }

    #[test]
    fn a_trial_has_the_replicas_it_asks_for() {
        let trial = Trial {
            replicas: 5,
            ..Trial::new(0, Level::Calm)
        };
        let (sim, schedule, _) = trial.build();
        assert_eq!(sim.replicas().count(), 5);
        assert_eq!(schedule.end(), HEAL + Schedule::AFTER_HEAL);
    }
}
