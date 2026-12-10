//! A whole replicated run: one [`Driver`] and the replicas of one airport,
//! each behind its own host, handed to one [`Sim`].
//!
//! A `Sim` runs nodes of one type, and a run has two kinds of node. They are
//! joined in [`RunNode`], an enum that is a [`Node`] by passing every call on
//! to the node it holds. The `Sim` and its hosts stay generic and never learn
//! which kind they are running; checkers find the replicas through
//! [`AsReplica`], and the trace reads each node through [`Observe`].

use std::fmt;

use airport::{AirportConfig, Command, ConfigError, scenario::Scenario};
use det::{ClientId, Config, Durable, Index, Ms, NodeId, Rng, Term};
use node::{AirportMessage, ClientConfig, Effect, Input, Node, Replica, message::Request};
use serde::Serialize;

use crate::{
    checker::{AsReplica, Failure, Progress, SameAnswer, airport_checkers, raft_checkers},
    driver::{Driver, DriverView},
    faults::{Level, Schedule},
    host::{Rebuild, SimHost},
    network::NetworkConfig,
    observe::{self, Observe, ReplicaView},
    seeds::{Seeds, Stream},
    sim::Sim,
};

/// The driver's address. Replicas are numbered from 1.
pub const DRIVER: NodeId = NodeId(0);

/// Who the replicas know the driver as.
pub const DRIVER_CLIENT: ClientId = ClientId(0);

/// One node of a run: the driver, or a replica. Each is boxed, so that the
/// `Sim` moves only a pointer about whichever is the larger.
pub enum RunNode {
    /// The scenario driver.
    Driver(Box<Driver>),
    /// One copy of the airport.
    Replica(Box<Replica>),
}

impl RunNode {
    /// This node as the driver, read-only, or `None` if it is a replica.
    #[must_use]
    pub fn as_driver(&self) -> Option<&Driver> {
        match self {
            RunNode::Driver(driver) => Some(driver),
            RunNode::Replica(_) => None,
        }
    }
}

/// What a [`RunNode`] keeps across a crash: that of the node it holds.
#[derive(Debug, PartialEq, Eq)]
pub enum RunDurable {
    /// The driver's, which is nothing: it never crashes.
    Driver,
    /// A replica's: its Raft member's durable state.
    Replica(Durable<Request<Command>>),
}

impl Node for RunNode {
    type Message = AirportMessage;
    type Durable = RunDurable;

    fn id(&self) -> NodeId {
        match self {
            RunNode::Driver(driver) => driver.id(),
            RunNode::Replica(replica) => replica.id(),
        }
    }

    fn step(&mut self, now: Ms, input: Input<AirportMessage>) -> Vec<Effect<AirportMessage>> {
        match self {
            RunNode::Driver(driver) => driver.step(now, input),
            RunNode::Replica(replica) => replica.step(now, input),
        }
    }

    fn next_wake(&self) -> Option<Ms> {
        match self {
            RunNode::Driver(driver) => driver.next_wake(),
            RunNode::Replica(replica) => replica.next_wake(),
        }
    }

    fn into_durable(self) -> RunDurable {
        match self {
            // The driver keeps nothing.
            RunNode::Driver(_) => RunDurable::Driver,
            RunNode::Replica(replica) => RunDurable::Replica(replica.into_durable()),
        }
    }
}

impl AsReplica for RunNode {
    fn as_replica(&self) -> Option<&Replica> {
        match self {
            RunNode::Driver(_) => None,
            RunNode::Replica(replica) => Some(replica),
        }
    }
}

/// What the trace shows of a [`RunNode`]: the view of the node it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunView {
    /// The driver's view.
    Driver(DriverView),
    /// A replica's view.
    Replica(ReplicaView),
}

impl fmt::Display for RunView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunView::Driver(view) => view.fmt(f),
            RunView::Replica(view) => view.fmt(f),
        }
    }
}

impl Observe for RunNode {
    type View = RunView;

    fn view(&self) -> RunView {
        match self {
            RunNode::Driver(driver) => RunView::Driver(driver.view()),
            RunNode::Replica(replica) => RunView::Replica(replica.view()),
        }
    }

    fn describe(message: &AirportMessage) -> String {
        observe::describe(message)
    }

    fn applied(&self) -> Index {
        match self {
            RunNode::Driver(driver) => driver.applied(),
            RunNode::Replica(replica) => replica.applied(),
        }
    }

    fn fingerprint_at(&self, index: Index) -> Option<u64> {
        match self {
            RunNode::Driver(driver) => Observe::fingerprint_at(driver.as_ref(), index),
            RunNode::Replica(replica) => Observe::fingerprint_at(replica.as_ref(), index),
        }
    }

    fn is_client(&self) -> bool {
        match self {
            RunNode::Driver(driver) => driver.is_client(),
            RunNode::Replica(replica) => replica.is_client(),
        }
    }
}

/// The settings of a run, apart from its seed and scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunConfig {
    /// How many replicas the airport has, numbered from 1. At least one.
    pub replicas: u32,
    /// How the network treats messages, from the start of the run.
    pub network: NetworkConfig,
    /// Every replica's Raft settings.
    pub raft: Config,
    /// The driver's group client settings.
    pub client: ClientConfig,
}

impl Default for RunConfig {
    /// Three replicas on a perfect network with a 5 ms delay.
    fn default() -> Self {
        Self {
            replicas: 3,
            network: NetworkConfig::fixed(Ms(5)),
            raft: Config::default(),
            client: ClientConfig::default(),
        }
    }
}

/// The run of `scenario` from `seed`: brand new replicas of its airport,
/// each with its own generator from the seed, and a driver that will play
/// its commands at them, all handed to a [`Sim`] with every checker of
/// Raft's rules and of the airport's on. Tracing is off.
///
/// Every replica's host can crash it and build it again ([`Event::Crash`],
/// [`Event::Restart`]); the driver's cannot, since the driver runs for the
/// whole run.
///
/// # Errors
/// If the scenario's airport is not valid.
///
/// # Panics
/// If `config` asks for no replicas, or its settings are not valid. Both are
/// bugs in the caller.
///
/// [`Event::Crash`]: crate::event::Event::Crash
/// [`Event::Restart`]: crate::event::Event::Restart
pub fn build(
    seed: u64,
    scenario: &Scenario,
    config: RunConfig,
) -> Result<Sim<RunNode>, ConfigError> {
    assert!(
        config.replicas > 0,
        "build: a run needs at least one replica"
    );
    let seeds = Seeds::new(seed);
    let ids: Vec<NodeId> = (1..=config.replicas).map(NodeId).collect();
    let mut hosts = Vec::new();
    for &id in &ids {
        let peers: Vec<NodeId> = ids.iter().copied().filter(|&p| p != id).collect();
        let replica = Replica::new(
            id,
            peers.clone(),
            config.raft,
            scenario.airport.clone(),
            Durable::new(Term(0), None, Vec::new()),
            seeds.rng(Stream::Node { id, life: 0 }),
            Ms(0),
        )?;
        let rebuild = rebuild_replica(peers, config.raft, scenario.airport.clone());
        hosts.push(SimHost::restartable(
            RunNode::Replica(Box::new(replica)),
            rebuild,
        ));
    }
    let driver = Driver::new(
        DRIVER,
        DRIVER_CLIENT,
        ids,
        config.client,
        scenario.commands.clone(),
    );
    hosts.push(SimHost::new(RunNode::Driver(Box::new(driver))));
    let mut sim = Sim::with_hosts(seeds, config.network, hosts);
    for checker in raft_checkers().into_iter().chain(airport_checkers()) {
        sim.add_checker(checker);
    }
    Ok(sim)
}

/// The run of `scenario` from `seed`, as [`build`] makes it, with the
/// fault schedule for `level` from the same seed added: the network the
/// level calls for until `heal_at`, the level's faults, and a heal at
/// `heal_at`. Returns the schedule too, which says when the run should end
/// ([`Schedule::end`]).
///
/// # Errors
/// If the scenario's airport is not valid.
///
/// # Panics
/// As [`build`] does.
pub fn build_with_faults(
    seed: u64,
    scenario: &Scenario,
    config: RunConfig,
    level: Level,
    heal_at: Ms,
) -> Result<(Sim<RunNode>, Schedule), ConfigError> {
    let mut sim = build(seed, scenario, config)?;
    let replicas: Vec<NodeId> = (1..=config.replicas).map(NodeId).collect();
    let schedule = Schedule::generate(&sim.seeds(), level, &replicas, &[DRIVER], heal_at);
    sim.add_schedule(&schedule);
    Ok((sim, schedule))
}

/// How a replica's host builds it again after a crash: with the same peers,
/// Raft settings and airport as before, from its member's durable state. The
/// airport and the table of clients start brand new, to be rebuilt from the
/// log.
fn rebuild_replica(peers: Vec<NodeId>, raft: Config, airport: AirportConfig) -> Rebuild<RunNode> {
    Box::new(move |id: NodeId, durable: RunDurable, rng: Rng, now: Ms| {
        let RunDurable::Replica(durable) = durable else {
            unreachable!("replica {id}: kept the driver's durable state")
        };
        let replica = Replica::new(id, peers.clone(), raft, airport.clone(), durable, rng, now)
            .expect("the airport was valid when the run was built");
        RunNode::Replica(Box::new(replica))
    })
}

/// What a run says about itself at its end, a line at a time: the rules
/// checked after every event, then the two judged at the end, [`Progress`]
/// (spec ticket E3) and, always the last line, [`SameAnswer`] (spec ticket
/// E2). Once a checker has stopped the run, those two are not judged: it
/// did not run to the end they are judged at, and its first broken rule is
/// already known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The seed the run was started from.
    pub seed: u64,
    /// The simulated time the run ended at.
    pub at: Ms,
    /// How many of the scenario's commands the driver had answered.
    pub answered: usize,
    /// How many commands the scenario has.
    pub commands: usize,
    /// The first rule a checker found broken after an event, if any.
    pub failure: Option<Failure>,
    /// Why the group had not made progress by the end of the run, or `None`
    /// if it had, or if a checker stopped the run ([`Report::failure`]) and
    /// it was not judged.
    pub progress: Option<Failure>,
    /// Why the run's answer differs from one airport's, or `None` if it is
    /// the same, or if a checker stopped the run ([`Report::failure`]) and it
    /// was not judged.
    pub same_answer: Option<Failure>,
    /// One airport's final fingerprint, as 16 hexadecimal digits.
    pub fingerprint: String,
}

impl Report {
    /// Whether every rule held, the two judged at the end included.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.failure.is_none() && self.progress.is_none() && self.same_answer.is_none()
    }

    /// The first rule found broken: after an event, or else at the end of
    /// the run, or `None` if every rule held.
    #[must_use]
    pub fn first_failure(&self) -> Option<&Failure> {
        self.failure
            .as_ref()
            .or(self.progress.as_ref())
            .or(self.same_answer.as_ref())
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "seed {}, ended at {} ms", self.seed, self.at)?;
        writeln!(
            f,
            "driver answered {} of {} commands",
            self.answered, self.commands
        )?;
        if let Some(failure) = &self.failure {
            let stopped = format!("not judged: the run stopped at {} ms", failure.at);
            writeln!(f, "{failure}")?;
            writeln!(f, "{}: {stopped}", Progress::RULE)?;
            return write!(f, "{}: {stopped}", SameAnswer::RULE);
        }
        writeln!(f, "every checker held")?;
        match &self.progress {
            None => writeln!(f, "{}: held", Progress::RULE)?,
            Some(failure) => writeln!(f, "{failure}")?,
        }
        match &self.same_answer {
            None => write!(
                f,
                "{}: held, fingerprint {}",
                SameAnswer::RULE,
                self.fingerprint
            ),
            Some(failure) => write!(f, "{failure}"),
        }
    }
}

impl Sim<RunNode> {
    /// The report of this run as it stands, judged against `answer`, one
    /// airport's answer for the run's scenario, once every checker has had
    /// its last look ([`Sim::check_at_end`]). Call it once the run is over:
    /// for a run with a fault schedule, at the schedule's end, as
    /// [`Sim::finish`] does. If a checker stopped the run, [`Progress`] and
    /// [`SameAnswer`] are not judged.
    #[must_use]
    pub fn report(&mut self, answer: &SameAnswer) -> Report {
        // A checker's failure is kept by the `Sim`, and is in the report.
        let _ = self.check_at_end();
        let driver = self.driver();
        let failure = |violation: crate::checker::Violation| Failure {
            seed: self.seeds().root(),
            at: self.now(),
            rule: violation.rule,
            detail: violation.detail,
        };
        let (progress, same_answer) = if self.failure().is_some() {
            (None, None)
        } else {
            (
                Progress::check(self).err().map(failure),
                answer.check(self).err().map(failure),
            )
        };
        Report {
            seed: self.seeds().root(),
            at: self.now(),
            answered: driver.answered(),
            commands: driver.commands(),
            failure: self.failure().cloned(),
            progress,
            same_answer,
            fingerprint: answer.fingerprint().to_owned(),
        }
    }

    /// The run's driver.
    ///
    /// # Panics
    /// If the run has none, which [`build`] never makes.
    #[must_use]
    pub fn driver(&self) -> &Driver {
        self.node(DRIVER)
            .and_then(RunNode::as_driver)
            .expect("every run has a driver")
    }

    /// Every replica of the run, in `NodeId` order.
    pub fn replicas(&self) -> impl Iterator<Item = &Replica> {
        self.nodes().filter_map(AsReplica::as_replica)
    }

    /// Play a run built with `schedule` ([`build_with_faults`]) to the end
    /// of the schedule, [`Schedule::AFTER_HEAL`] after its heal, or until a
    /// checker fails, and report on it, judged against `answer`. The run
    /// always ends: one that would sit forever with no leader stops at the
    /// end of its schedule, and its report says it made no progress
    /// ([`Progress`]).
    pub fn finish(&mut self, schedule: &Schedule, answer: &SameAnswer) -> Report {
        // A checker's failure is kept by the `Sim`, and is in the report.
        let _ = self.run_until(schedule.end());
        self.report(answer)
    }

    /// Step until the driver has every answer, or the next event is later
    /// than `limit`. Returns whether the driver finished.
    ///
    /// # Errors
    /// The [`Failure`] if a checker fails the run on the way.
    pub fn play(&mut self, limit: Ms) -> Result<bool, Failure> {
        while !self.driver().is_finished() {
            if self.next_event_at().is_none_or(|at| at > limit) {
                return Ok(false);
            }
            self.step()?;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use airport::{AirportConfig, Command};

    use super::*;

    fn scenario(commands: Vec<Command>) -> Scenario {
        Scenario {
            airport: AirportConfig::single_runway(),
            commands,
        }
    }

    #[test]
    fn a_run_has_its_replicas_then_the_driver() {
        let sim = build(1, &scenario(Vec::new()), RunConfig::default()).unwrap();
        let ids: Vec<NodeId> = sim.nodes().map(Node::id).collect();
        assert_eq!(ids, [0, 1, 2, 3].map(NodeId));
        assert_eq!(sim.replicas().count(), 3);
        assert_eq!(sim.driver().commands(), 0);
        assert!(sim.driver().is_client());
        // The driver starts at time 0.
        assert_eq!(sim.next_event_at(), Some(Ms(0)));
    }

    #[test]
    fn an_invalid_airport_is_refused() {
        let mut bad = scenario(Vec::new());
        bad.airport.runways.clear();
        assert!(build(1, &bad, RunConfig::default()).is_err());
    }

    #[test]
    fn views_name_their_kind() {
        let sim = build(
            1,
            &scenario(vec![Command::AdvanceTime { now_ms: 1 }]),
            RunConfig::default(),
        )
        .unwrap();
        let views: Vec<String> = sim
            .nodes()
            .map(|n| serde_json::to_string(&n.view()).unwrap())
            .collect();
        assert_eq!(
            views[0],
            r#"{"kind":"driver","answered":0,"commands":1,"outstanding":null,"leader":1}"#
        );
        assert!(
            views[1].starts_with(r#"{"kind":"replica","role":"follower","term":0,"last_log":0,"#),
            "{}",
            views[1]
        );
        assert_eq!(
            sim.node(DRIVER).unwrap().view().to_string(),
            "answered 0 of 1 commands, waiting on nothing, believes 1 leads"
        );
    }

    /// Fails the run at its first event.
    struct Never;

    impl crate::checker::Checker<RunNode> for Never {
        fn check(&mut self, _: &Sim<RunNode>) -> Result<(), crate::checker::Violation> {
            Err(crate::checker::Violation {
                rule: "never",
                detail: "an event happened".into(),
            })
        }
    }

    #[test]
    fn a_run_a_checker_stopped_is_not_judged_at_the_end() {
        let scenario = scenario(vec![Command::AdvanceTime { now_ms: 1 }]);
        let answer = SameAnswer::new(&scenario).unwrap();
        let mut sim = build(4, &scenario, RunConfig::default()).unwrap();
        sim.add_checker(Box::new(Never));
        assert!(sim.play(Ms(10_000)).is_err());
        let report = sim.report(&answer);
        assert!(!report.passed());
        assert_eq!(report.first_failure().map(|f| f.rule), Some("never"));
        // The driver has no answer, yet neither rule judged at the end is
        // said to be broken.
        assert!(report.progress.is_none() && report.same_answer.is_none());
        assert_eq!(
            report.to_string(),
            "seed 4, ended at 0 ms\n\
             driver answered 0 of 1 commands\n\
             seed 4, at 0 ms: never broken: an event happened\n\
             progress once the faults stop: not judged: the run stopped at 0 ms\n\
             same answer as one airport: not judged: the run stopped at 0 ms"
        );
    }

    #[test]
    #[should_panic(expected = "at least one replica")]
    fn a_run_needs_a_replica() {
        let config = RunConfig {
            replicas: 0,
            ..RunConfig::default()
        };
        let _ = build(1, &scenario(Vec::new()), config);
    }
}
