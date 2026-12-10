//! A whole replicated run: one [`Driver`] and the replicas of one airport,
//! each behind its own host, handed to one [`Sim`].
//!
//! A `Sim` runs nodes of one type, and a run has two kinds of node. They are
//! joined in [`RunNode`], an enum that is a [`Node`] by passing every call on
//! to the node it holds. The `Sim` and its hosts stay generic and never learn
//! which kind they are running; checkers find the replicas through
//! [`AsReplica`], and the trace reads each node through [`Observe`].

use std::fmt;

use airport::{ConfigError, scenario::Scenario};
use det::{ClientId, Config, Durable, Index, Ms, NodeId, Term};
use node::{AirportMessage, ClientConfig, Effect, Input, Node, Replica};
use serde::Serialize;

use crate::{
    checker::{AsReplica, Failure, raft_checkers},
    driver::{Driver, DriverView},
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

impl Node for RunNode {
    type Message = AirportMessage;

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
    /// The perfect network's fixed delay.
    pub delay: Ms,
    /// Every replica's Raft settings.
    pub raft: Config,
    /// The driver's group client settings.
    pub client: ClientConfig,
}

impl Default for RunConfig {
    /// Three replicas on a network with a 5 ms delay.
    fn default() -> Self {
        Self {
            replicas: 3,
            delay: Ms(5),
            raft: Config::default(),
            client: ClientConfig::default(),
        }
    }
}

/// The run of `scenario` from `seed`: brand new replicas of its airport,
/// each with its own generator from the seed, and a driver that will play
/// its commands at them, all handed to a [`Sim`] with every Raft checker on.
/// Tracing is off.
///
/// # Errors
/// If the scenario's airport is not valid.
///
/// # Panics
/// If `config` asks for no replicas, or its settings are not valid. Both are
/// bugs in the caller.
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
    let mut nodes = Vec::new();
    for &id in &ids {
        let peers = ids.iter().copied().filter(|&p| p != id).collect();
        let replica = Replica::new(
            id,
            peers,
            config.raft,
            scenario.airport.clone(),
            Durable::new(Term(0), None, Vec::new()),
            seeds.rng(Stream::Node { id, life: 0 }),
            Ms(0),
        )?;
        nodes.push(RunNode::Replica(Box::new(replica)));
    }
    let driver = Driver::new(
        DRIVER,
        DRIVER_CLIENT,
        ids,
        config.client,
        scenario.commands.clone(),
    );
    nodes.push(RunNode::Driver(Box::new(driver)));
    let mut sim = Sim::new(seeds, config.delay, nodes);
    for checker in raft_checkers() {
        sim.add_checker(checker);
    }
    Ok(sim)
}

impl Sim<RunNode> {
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
        assert_eq!(views[0], r#"{"kind":"driver","answered":0,"commands":1}"#);
        assert_eq!(views[1], r#"{"kind":"replica","role":"follower","term":0}"#);
        assert_eq!(
            sim.node(DRIVER).unwrap().view().to_string(),
            "answered 0 of 1 commands"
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
