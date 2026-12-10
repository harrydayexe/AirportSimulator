//! Helpers shared by the integration tests: a group of brand new replicas
//! on the perfect network.
#![allow(dead_code)] // Each test file uses a different part.

use det::{Config, Durable, Ms, NodeId, Term};
use host::{
    airport::AirportConfig,
    network::NetworkConfig,
    node::Replica,
    seeds::{Seeds, Stream},
    sim::Sim,
};

/// The perfect network's fixed delay.
pub const DELAY: Ms = Ms(5);

/// The airport every test group replicates.
pub fn airport() -> AirportConfig {
    AirportConfig::demo()
}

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
            Replica::new(id, peers, Config::default(), airport(), durable, rng, Ms(0))
                .expect("the demo airport is valid")
        })
        .collect();
    Sim::new(seeds, NetworkConfig::fixed(DELAY), replicas)
}
