//! Long runs on the perfect network with every Raft checker on (Phase 2
//! spec, ticket E1a).
mod common;

use common::group;
use det::{Config, Durable, Ms, NodeId, Role, Term};
use host::{
    checker::raft_checkers,
    node::{Node, Replica},
    seeds::{Seeds, Stream},
    sim::Sim,
};

/// A long run: hundreds of heartbeats, many election timeouts.
const RUN: Ms = Ms(60_000);

/// `size` replicas from `seed`, with every Raft checker added.
fn checked(seed: u64, size: u32) -> Sim<Replica> {
    let mut sim = group(seed, size);
    for checker in raft_checkers() {
        sim.add_checker(checker);
    }
    sim
}

fn passes(seed: u64, size: u32) {
    let mut sim = checked(seed, size);
    if let Err(failure) = sim.run_until(RUN) {
        panic!("{size} replicas: {failure}");
    }
    // A group of more than one keeps busy with heartbeats to the end; a lone
    // leader has no one to send them to and goes quiet.
    if size > 1 {
        let heartbeat = Config::default().heartbeat_interval;
        assert!(sim.now() > Ms(RUN.0 - heartbeat.0), "seed {seed}");
    }
    let leaders = sim.nodes().filter(|r| r.status().role == Role::Leader);
    assert_eq!(leaders.count(), 1, "seed {seed}");
}

#[test]
fn three_replicas_pass_a_long_run() {
    for seed in 0..50 {
        passes(seed, 3);
    }
}

#[test]
fn one_and_five_replicas_pass_a_long_run() {
    for seed in 0..20 {
        passes(seed, 1);
        passes(seed, 5);
    }
}

#[test]
fn two_groups_in_one_run_each_have_their_own_terms() {
    // Replicas 1 and 2 form one group, replica 7 another on its own. Both
    // groups elect a leader in term 1, which breaks no rule.
    let seeds = Seeds::new(3);
    let replica = |id: u32, peers: &[u32]| {
        let id = NodeId(id);
        Replica::new(
            id,
            peers.iter().copied().map(NodeId).collect(),
            Config::default(),
            common::airport(),
            Durable::new(Term(0), None, Vec::new()),
            seeds.rng(Stream::Node { id, life: 0 }),
            Ms(0),
        )
        .unwrap()
    };
    let nodes = vec![replica(1, &[2]), replica(2, &[1]), replica(7, &[])];
    let mut sim = Sim::new(seeds, common::DELAY, nodes);
    for checker in raft_checkers() {
        sim.add_checker(checker);
    }
    sim.run_until(Ms(5_000)).unwrap();
    let mut leaders: Vec<(NodeId, Term)> = sim
        .nodes()
        .filter(|r| r.status().role == Role::Leader)
        .map(|r| (r.id(), r.status().term))
        .collect();
    assert_eq!(leaders.pop(), Some((NodeId(7), Term(1))));
    assert_eq!(leaders.len(), 1);
    assert_eq!(leaders[0].1, Term(1), "seed 3 has no split vote");
}
