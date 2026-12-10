//! Replicas, each behind its own `SimHost` on the perfect network, elect a
//! leader and keep it (Phase 2 spec, ticket D1a).
use det::{Config, Durable, Ms, NodeId, Role, Status, Term};
use host::{
    node::{Node, Replica},
    seeds::{Seeds, Stream},
    sim::Sim,
};

/// The perfect network's fixed delay.
const DELAY: Ms = Ms(5);

/// How long each run lasts: many election timeouts and heartbeats.
const RUN: Ms = Ms(10_000);

/// `size` brand new replicas, numbered from 1, each with its generator from
/// the seed, handed to a `Sim`.
fn group(seed: u64, size: u32) -> Sim<Replica> {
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

/// Every replica's status, in `NodeId` order.
fn statuses(sim: &Sim<Replica>) -> Vec<(NodeId, Status)> {
    sim.nodes().map(|r| (r.id(), r.status())).collect()
}

/// The one leader, if exactly one replica is leader and every other is a
/// follower in its term.
fn settled_leader(statuses: &[(NodeId, Status)]) -> Option<(NodeId, Term)> {
    let mut leaders = statuses.iter().filter(|(_, s)| s.role == Role::Leader);
    let &(leader, Status { term, .. }) = leaders.next()?;
    let settled = leaders.next().is_none()
        && statuses
            .iter()
            .all(|(id, s)| s.term == term && (*id == leader || s.role == Role::Follower));
    settled.then_some((leader, term))
}

/// Each replica's role and term, in `NodeId` order.
fn roles_and_terms(statuses: &[(NodeId, Status)]) -> Vec<(NodeId, Role, Term)> {
    statuses
        .iter()
        .map(|(id, s)| (*id, s.role, s.term))
        .collect()
}

/// Runs `size` replicas from `seed` for [`RUN`] and returns when the group
/// first settled on a leader, and which leader in which term. Fails if a term
/// ever has two leaders, if it never settles, or if any role or term changes
/// once it has.
fn elect(seed: u64, size: u32) -> (Ms, NodeId, Term) {
    let mut sim = group(seed, size);
    let mut leaders: Vec<(Term, NodeId)> = Vec::new();
    let mut settled: Option<(Ms, Vec<(NodeId, Status)>)> = None;
    while sim.next_event_at().is_some_and(|at| at <= RUN) {
        assert!(sim.step());
        let now = statuses(&sim);
        for &(id, status) in &now {
            if status.role == Role::Leader && !leaders.contains(&(status.term, id)) {
                assert!(
                    leaders.iter().all(|&(term, _)| term != status.term),
                    "seed {seed}: two leaders in term {}",
                    status.term
                );
                leaders.push((status.term, id));
            }
        }
        match &settled {
            // Who leads in which term, not the commit position, which moves
            // on as the leader's empty entry is committed.
            Some((_, first)) => assert_eq!(
                roles_and_terms(&now),
                roles_and_terms(first),
                "seed {seed}: something changed at {} after the group settled",
                sim.now()
            ),
            None if settled_leader(&now).is_some() => settled = Some((sim.now(), now)),
            None => {}
        }
    }
    let (at, first) = settled.unwrap_or_else(|| panic!("seed {seed}: no leader by {RUN}"));
    let (leader, term) = settled_leader(&first).expect("checked when stored");
    (at, leader, term)
}

#[test]
fn three_replicas_elect_one_leader_and_keep_it() {
    let timeout = Config::default().base_election_timeout;
    for seed in 0..100 {
        let (at, leader, term) = elect(seed, 3);
        assert!(
            (1..=3).contains(&leader.0),
            "seed {seed}: leader {leader} is not a replica"
        );
        assert!(term >= Term(1));
        // A first election needs at least one timeout; a few cover split votes.
        assert!(
            at >= timeout && at <= Ms(timeout.0 * 10),
            "seed {seed}: settled at {at}"
        );
    }
}

#[test]
fn one_replica_elects_itself() {
    for seed in 0..10 {
        let (_, leader, term) = elect(seed, 1);
        assert_eq!((leader, term), (NodeId(1), Term(1)));
    }
}

#[test]
fn five_replicas_elect_one_leader_and_keep_it() {
    for seed in 0..50 {
        let _ = elect(seed, 5);
    }
}

#[test]
fn the_same_seed_elects_the_same_leader_at_the_same_time() {
    for seed in 0..10 {
        assert_eq!(elect(seed, 3), elect(seed, 3));
    }
}

#[test]
fn different_seeds_do_not_always_elect_the_same_replica() {
    let leaders: std::collections::BTreeSet<NodeId> =
        (0..20).map(|seed| elect(seed, 3).1).collect();
    assert!(leaders.len() > 1, "always {leaders:?}");
}
