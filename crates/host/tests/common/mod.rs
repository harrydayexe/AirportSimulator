//! Helpers shared by the integration tests: a group of brand new replicas
//! on the perfect network.
#![allow(dead_code)] // Each test file uses a different part.

use det::{Config, Durable, Ms, NodeId, Term};
use host::{
    node::Replica,
    seeds::{Seeds, Stream},
    sim::Sim,
};

/// The perfect network's fixed delay.
pub const DELAY: Ms = Ms(5);

/// `size` brand new replicas, numbered from 1, each with its generator from
/// the seed, handed to a `Sim`.
pub fn group(seed: u64, size: u32) -> Sim<Replica> {
    let seeds = Seeds::new(seed);
    let ids: Vec<NodeId> = (1..=size).map(NodeId).collect();
    let replicas = ids
        .iter()
        .map(|&id| {
            let peers = ids.iter().copied().filter(|&p| p != id).collect();
            let rng = seeds.rng(Stream::Node { id, life: 0 });
            let durable = Durable::new(Term(0), None, Vec::new());
            Replica::new(id, peers, Config::default(), durable, rng, Ms(0))
        })
        .collect();
    Sim::new(seeds, DELAY, replicas)
}
