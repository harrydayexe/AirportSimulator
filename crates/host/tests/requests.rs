//! Requests sent straight to the leader of replicas on the perfect network
//! are applied by every replica and answered by the leader (Phase 2 spec,
//! ticket D1b).
//!
//! The replies need somewhere to go, so each run has one node besides the
//! replicas: an inbox that only collects them. The test itself hands each
//! request to the leader, as if the inbox had sent it.
mod common;

use std::fmt;

use common::DELAY;
use det::{ClientId, Config, Durable, Index, Ms, NodeId, Role, Term, seq::Seq};
use host::{
    airport::{Airport, Command, Output, scenario},
    checker::{AsReplica, raft_checkers},
    event::Event,
    network::NetworkConfig,
    node::{
        AirportMessage, Effect, Input, Node, Replica,
        message::{ClientReply, Message, Request},
    },
    observe::{Observe, ReplicaView},
    seeds::{Seeds, Stream},
    sim::Sim,
    trace::{Fingerprint, TraceEvent},
};
use serde::Serialize;

/// The inbox's address, apart from any replica's.
const INBOX: NodeId = NodeId(100);

/// How long a group has to elect its first leader.
const ELECTION: Ms = Ms(3_000);

/// A node of these runs: a replica, or the inbox.
enum TestNode {
    /// One copy of the airport, boxed since it is much the larger.
    Replica(Box<Replica>),
    /// Collects every reply sent to it, and sends nothing.
    Inbox(Vec<ClientReply<Output>>),
}

/// What the trace shows of a [`TestNode`].
#[derive(Clone, Debug, PartialEq, Serialize)]
enum TestView {
    /// A replica's own view.
    Replica(ReplicaView),
    /// How many replies the inbox holds.
    Inbox(usize),
}

impl fmt::Display for TestView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TestView::Replica(view) => view.fmt(f),
            TestView::Inbox(replies) => write!(f, "holding {replies} replies"),
        }
    }
}

impl Node for TestNode {
    type Message = AirportMessage;

    /// These runs crash nothing.
    type Durable = ();

    fn id(&self) -> NodeId {
        match self {
            TestNode::Replica(replica) => replica.id(),
            TestNode::Inbox(_) => INBOX,
        }
    }

    fn step(&mut self, now: Ms, input: Input<AirportMessage>) -> Vec<Effect<AirportMessage>> {
        match self {
            TestNode::Replica(replica) => replica.step(now, input),
            TestNode::Inbox(replies) => {
                if let Input::Message {
                    message: Message::Reply(reply),
                    ..
                } = input
                {
                    replies.push(reply);
                }
                Vec::new()
            }
        }
    }

    fn next_wake(&self) -> Option<Ms> {
        match self {
            TestNode::Replica(replica) => replica.next_wake(),
            TestNode::Inbox(_) => None,
        }
    }

    fn into_durable(self) {}
}

impl Observe for TestNode {
    type View = TestView;

    fn view(&self) -> TestView {
        match self {
            TestNode::Replica(replica) => TestView::Replica(replica.view()),
            TestNode::Inbox(replies) => TestView::Inbox(replies.len()),
        }
    }

    fn describe(message: &AirportMessage) -> String {
        Replica::describe(message)
    }

    fn applied(&self) -> Index {
        self.as_replica().map_or(Index(0), Observe::applied)
    }

    fn fingerprint_at(&self, index: Index) -> Option<u64> {
        self.as_replica()?.fingerprint_at(index)
    }
}

impl AsReplica for TestNode {
    fn as_replica(&self) -> Option<&Replica> {
        match self {
            TestNode::Replica(replica) => Some(replica),
            TestNode::Inbox(_) => None,
        }
    }
}

/// `size` brand new replicas of the airport `scenario` describes, and the
/// inbox, with every Raft checker on and the trace recording.
fn group(seed: u64, size: u32, scenario: &scenario::Scenario) -> Sim<TestNode> {
    let seeds = Seeds::new(seed);
    let ids: Vec<NodeId> = (1..=size).map(NodeId).collect();
    let mut nodes: Vec<TestNode> = ids
        .iter()
        .map(|&id| {
            let peers = ids.iter().copied().filter(|&p| p != id).collect();
            let replica = Replica::new(
                id,
                peers,
                Config::default(),
                scenario.airport.clone(),
                Durable::new(Term(0), None, Vec::new()),
                seeds.rng(Stream::Node { id, life: 0 }),
                Ms(0),
            )
            .expect("the demo airport is valid");
            TestNode::Replica(Box::new(replica))
        })
        .collect();
    nodes.push(TestNode::Inbox(Vec::new()));
    let mut sim = Sim::new(seeds, NetworkConfig::fixed(DELAY), nodes);
    for checker in raft_checkers() {
        sim.add_checker(checker);
    }
    sim.set_tracing(true);
    sim
}

/// The replies the inbox holds.
fn inbox(sim: &Sim<TestNode>) -> &[ClientReply<Output>] {
    match sim.node(INBOX) {
        Some(TestNode::Inbox(replies)) => replies,
        _ => unreachable!("every run has an inbox"),
    }
}

fn replicas(sim: &Sim<TestNode>) -> impl Iterator<Item = &Replica> {
    sim.nodes().filter_map(AsReplica::as_replica)
}

/// The one leader, once the group has elected it.
fn leader(sim: &mut Sim<TestNode>, seed: u64) -> NodeId {
    sim.run_until(ELECTION).unwrap();
    let mut leaders = replicas(sim).filter(|r| r.status().role == Role::Leader);
    let leader = leaders
        .next()
        .unwrap_or_else(|| panic!("seed {seed}: no leader"));
    assert!(leaders.next().is_none(), "seed {seed}: two leaders");
    leader.id()
}

/// Hand `request` to `to` as if the inbox had sent it, and run until the
/// inbox holds one more reply. Returns that reply.
fn ask(sim: &mut Sim<TestNode>, to: NodeId, request: Request<Command>) -> &ClientReply<Output> {
    let before = inbox(sim).len();
    let event = Event::Deliver {
        from: INBOX,
        to,
        message: Message::Request(request),
    };
    sim.inject(sim.now(), event);
    let deadline = sim.now() + Ms(1_000);
    while inbox(sim).len() == before {
        assert!(sim.now() <= deadline, "no reply by {deadline}");
        assert_eq!(sim.step(), Ok(true), "the run stopped with no reply");
    }
    assert_eq!(inbox(sim).len(), before + 1, "more than one reply");
    inbox(sim).last().unwrap()
}

/// The first `count` commands of a one-hour demo scenario: time passing,
/// landings, departures and a change of wind.
fn scenario(seed: u64, count: usize) -> scenario::Scenario {
    let mut scenario = scenario::demo(seed, 1, 40, 40);
    scenario.commands.truncate(count);
    scenario
}

/// Sends every command of a scenario straight to the leader of `size`
/// replicas, one at a time, and checks each answer and every replica's
/// airport against one airport fed the same commands.
fn requests_are_answered_and_applied_everywhere(seed: u64, size: u32) {
    let scenario = scenario(seed, 120);
    let mut sim = group(seed, size, &scenario);
    let leader = leader(&mut sim, seed);
    let mut expected = Airport::new(scenario.airport.clone()).unwrap();
    let mut seq = Seq::default();
    let mut answered = 0;
    for command in &scenario.commands {
        seq = seq.next();
        let outputs = expected.apply(command);
        answered += outputs.len();
        let request = Request {
            client: ClientId(1),
            seq,
            command: command.clone(),
        };
        let reply = ask(&mut sim, leader, request);
        assert_eq!(reply, &ClientReply::Done { seq, outputs }, "seed {seed}");
    }
    assert!(answered > 0, "seed {seed}: the airport said nothing");
    assert!(expected.stats().accepted > 0, "seed {seed}: no traffic");
    // A heartbeat later, the followers know everything is committed.
    let settle = sim.now() + Config::default().heartbeat_interval + DELAY + DELAY;
    sim.run_until(settle).unwrap();
    assert_eq!(inbox(&sim).len(), scenario.commands.len(), "seed {seed}");

    // The leader's empty entry, then one entry per command, all applied by
    // every replica, with the same fingerprint at every position.
    let last = Index(u64::try_from(scenario.commands.len()).unwrap() + 1);
    let lead = sim.node(leader).and_then(AsReplica::as_replica).unwrap();
    for replica in replicas(&sim) {
        let id = replica.id();
        assert_eq!(replica.last_applied().index, last, "seed {seed}, {id}");
        for i in 1..=last.0 {
            let at = Index(i);
            assert_eq!(
                replica.fingerprint_at(at),
                lead.fingerprint_at(at),
                "seed {seed}: replica {id} at {at}"
            );
        }
        assert_eq!(replica.airport(), &expected, "seed {seed}, {id}");
        assert_eq!(
            replica.airport().fingerprint(),
            expected.fingerprint(),
            "seed {seed}, {id}"
        );
        assert_eq!(
            replica.last_applied().fingerprint,
            replica.fingerprint(),
            "seed {seed}, {id}"
        );
    }
    // The same as running the scenario on one airport.
    let alone = scenario::run(&scenario).unwrap();
    assert_eq!(
        format!("{:016x}", expected.fingerprint()),
        alone.end.fingerprint
    );

    // The trace has one record per position applied, per replica, in order.
    for replica in replicas(&sim) {
        let applied: Vec<(Index, u64)> = sim
            .trace()
            .records()
            .iter()
            .filter_map(|record| match record.event {
                TraceEvent::Applied {
                    node,
                    index,
                    fingerprint: Fingerprint(fingerprint),
                } if node == replica.id() => Some((index, fingerprint)),
                _ => None,
            })
            .collect();
        let expected: Vec<(Index, u64)> = (1..=last.0)
            .map(|i| (Index(i), replica.fingerprint_at(Index(i)).unwrap()))
            .collect();
        assert_eq!(applied, expected, "seed {seed}, {}", replica.id());
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn three_replicas_answer_every_request_and_agree_at_every_position() {
    for seed in 0..5 {
        requests_are_answered_and_applied_everywhere(seed, 3);
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn one_and_five_replicas_answer_every_request_and_agree_at_every_position() {
    for seed in 0..3 {
        requests_are_answered_and_applied_everywhere(seed, 1);
        requests_are_answered_and_applied_everywhere(seed, 5);
    }
}

#[test]
fn a_follower_sends_the_client_to_the_leader() {
    let scenario = scenario(1, 1);
    let mut sim = group(1, 3, &scenario);
    let leader = leader(&mut sim, 1);
    let follower = replicas(&sim).map(Node::id).find(|&id| id != leader);
    let request = Request {
        client: ClientId(1),
        seq: Seq::default().next(),
        command: scenario.commands[0].clone(),
    };
    let reply = ask(&mut sim, follower.unwrap(), request);
    assert_eq!(reply, &ClientReply::NotLeader { hint: Some(leader) });
    // Refused, so stored nowhere.
    for replica in replicas(&sim) {
        assert_eq!(replica.log().len(), 1, "only the leader's empty entry");
    }
}

#[test]
fn the_trace_says_what_was_applied() {
    let scenario = scenario(2, 3);
    let mut sim = group(2, 3, &scenario);
    let leader = leader(&mut sim, 2);
    let _ = ask(
        &mut sim,
        leader,
        Request {
            client: ClientId(1),
            seq: Seq::default().next(),
            command: scenario.commands[0].clone(),
        },
    );
    let fingerprint = sim
        .node(leader)
        .and_then(AsReplica::as_replica)
        .unwrap()
        .last_applied()
        .fingerprint;
    let line = format!("node {leader} applied entry 2, fingerprint {fingerprint:016x}");
    let text = sim.trace().to_string();
    assert!(text.contains(&line), "{text}");
    let json: serde_json::Value = serde_json::from_str(&sim.trace().to_json()).unwrap();
    let record = json
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["event"] == "applied" && r["node"] == leader.0 && r["index"] == 2)
        .unwrap();
    assert_eq!(record["fingerprint"], format!("{fingerprint:016x}"));
}
