//! Replicas on an unreliable network: messages late, out of order, lost,
//! repeated, and links cut one way or both (Phase 2 spec, ticket C4). Every
//! link misbehaves alike, the driver's included, and the run still ends as
//! one airport fed the scenario would.
use det::{Config, Ms, NodeId, Role};
use host::{
    airport::scenario::{self, Scenario},
    checker::SameAnswer,
    event::Event,
    network::{NetworkConfig, Permille},
    node::{AirportMessage, Node},
    run::{DRIVER, RunConfig, RunNode, build},
    sim::Sim,
    trace::{DropReason, TraceEvent},
};

/// Long enough for any of these runs to finish many times over.
const LIMIT: Ms = Ms(100_000_000);

/// A network that delays each message by 1 to 60 ms, loses one in twenty
/// and repeats one in twenty.
fn unreliable() -> NetworkConfig {
    NetworkConfig {
        min_delay: Ms(1),
        max_delay: Ms(60),
        loss: Permille(50),
        duplication: Permille(50),
    }
}

/// The first 60 commands of a demo scenario from `seed`: some traffic and
/// a few ticks of airport time.
fn short(seed: u64) -> Scenario {
    let mut scenario = scenario::demo(seed, 1, 20, 20);
    scenario.commands.truncate(60);
    scenario
}

/// Play the rest of the run, settle, and check its report: every rule held,
/// the last ("same answer as one airport") included.
fn ends_like_one_airport(sim: &mut Sim<RunNode>, scenario: &Scenario) {
    let answer = SameAnswer::new(scenario).unwrap();
    let seed = sim.seeds().root();
    assert_eq!(sim.play(LIMIT), Ok(true), "seed {seed}: unfinished");
    // Calm, then long enough for every replica to learn what is committed.
    sim.set_network(NetworkConfig::calm());
    let base = Config::default().base_election_timeout;
    let settle = sim.now() + Ms(10 * base.0);
    sim.run_until(settle).unwrap();
    let report = sim.report(&answer);
    assert!(report.passed(), "{report}");
}

/// Step until a replica other than any in `not` leads, and return it.
/// One cut off may still believe it leads an earlier term.
fn until_a_leader_other_than(sim: &mut Sim<RunNode>, not: &[NodeId]) -> NodeId {
    loop {
        let leader = sim
            .replicas()
            .find(|r| r.status().role == Role::Leader && !not.contains(&r.id()));
        if let Some(leader) = leader {
            return leader.id();
        }
        assert!(sim.now() < LIMIT);
        assert_eq!(sim.step(), Ok(true));
    }
}

fn config(replicas: u32, network: NetworkConfig) -> RunConfig {
    RunConfig {
        replicas,
        network,
        ..RunConfig::default()
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn one_three_and_five_replicas_on_an_unreliable_network_end_like_one_airport() {
    for seed in 0..10 {
        let scenario = short(seed);
        for replicas in [1, 3, 5] {
            let mut sim = build(seed, &scenario, config(replicas, unreliable())).unwrap();
            ends_like_one_airport(&mut sim, &scenario);
        }
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn delays_longer_than_the_election_timeout_still_end_like_one_airport() {
    let slow = NetworkConfig {
        min_delay: Ms(1),
        max_delay: Ms(400),
        loss: Permille(100),
        duplication: Permille(100),
    };
    for seed in 0..8 {
        let scenario = short(seed);
        // Progress is slow while it lasts; only safety is at stake.
        let mut sim = build(seed, &scenario, config(3, slow)).unwrap();
        sim.run_until(Ms(20_000)).unwrap();
        ends_like_one_airport(&mut sim, &scenario);
    }
}

#[test]
fn the_driver_s_links_misbehave_like_any_other() {
    let lossy = NetworkConfig {
        loss: Permille(200),
        duplication: Permille(200),
        ..unreliable()
    };
    let scenario = short(3);
    let mut sim = build(3, &scenario, config(3, lossy)).unwrap();
    sim.set_tracing(true);
    ends_like_one_airport(&mut sim, &scenario);
    let records = sim.trace().records();
    let lost = |driver_sent: bool| {
        records.iter().any(|r| match &r.event {
            TraceEvent::Dropped {
                from,
                to,
                why: DropReason::Lost,
                ..
            } => (if driver_sent { *from } else { *to }) == DRIVER,
            _ => false,
        })
    };
    assert!(lost(true), "no request lost");
    assert!(lost(false), "no reply lost");
    let repeated = records
        .iter()
        .any(|r| matches!(&r.event, TraceEvent::Duplicated { from, .. } if *from == DRIVER));
    assert!(repeated, "no request repeated");
}

/// Block every link between `node` and the other nodes of the run, in the
/// directions asked, now.
fn cut_off(sim: &mut Sim<RunNode>, node: NodeId, incoming: bool, outgoing: bool, block: bool) {
    let others: Vec<NodeId> = (0..=3).map(NodeId).filter(|&n| n != node).collect();
    for other in others {
        let mut links = Vec::new();
        if outgoing {
            links.push((node, other));
        }
        if incoming {
            links.push((other, node));
        }
        for (from, to) in links {
            let event: Event<AirportMessage> = if block {
                Event::Block { from, to }
            } else {
                Event::Unblock { from, to }
            };
            sim.inject(sim.now(), event);
        }
    }
    sim.run_until(sim.now()).unwrap();
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_leader_cut_off_is_replaced_and_catches_up_once_it_is_back() {
    for seed in 0..10 {
        // Both ways, only what it sends, and only what it hears.
        for (incoming, outgoing) in [(true, true), (false, true), (true, false)] {
            let scenario = short(seed);
            let mut sim = build(seed, &scenario, config(3, unreliable())).unwrap();
            let half = scenario.commands.len() / 2;
            while sim.driver().answered() < half {
                assert_eq!(sim.step(), Ok(true));
            }
            let old = until_a_leader_other_than(&mut sim, &[]);
            cut_off(&mut sim, old, incoming, outgoing, true);
            if outgoing {
                // The others hear nothing from it, and elect another.
                until_a_leader_other_than(&mut sim, &[old]);
            } else {
                // It hears nothing; the others still hear its heartbeats
                // and stay with it, but the driver gets no answers.
                sim.run_until(sim.now() + Ms(3_000)).unwrap();
            }
            cut_off(&mut sim, old, incoming, outgoing, false);
            assert_eq!(sim.network().blocked().count(), 0);
            ends_like_one_airport(&mut sim, &scenario);
        }
    }
}

#[test]
fn a_one_way_partition_shows_in_the_trace() {
    let scenario = short(1);
    let mut sim = build(1, &scenario, RunConfig::default()).unwrap();
    sim.set_tracing(true);
    let (one, two) = (NodeId(1), NodeId(2));
    sim.inject(Ms(0), Event::Block { from: one, to: two });
    sim.inject(Ms(1_000), Event::Unblock { from: one, to: two });
    ends_like_one_airport(&mut sim, &scenario);
    let records = sim.trace().records();
    let lines: Vec<String> = records.iter().map(ToString::to_string).collect();
    assert!(lines.contains(&"        0 ms  link node 1 -> node 2 blocked".to_owned()));
    assert!(lines.contains(&"     1000 ms  link node 1 -> node 2 unblocked".to_owned()));
    for record in records {
        if let TraceEvent::Dropped { from, to, why, .. } = &record.event {
            // A perfect network loses nothing: only the blocked link drops.
            assert_eq!((*from, *to, *why), (one, two, DropReason::Blocked));
            assert!(record.at <= Ms(1_000));
        }
    }
    assert!(
        records
            .iter()
            .any(|r| matches!(r.event, TraceEvent::Dropped { .. }))
    );
}

#[test]
fn the_same_seed_misbehaves_the_same_way() {
    let scenario = short(2);
    let run = |seed| {
        let mut sim = build(seed, &scenario, config(3, unreliable())).unwrap();
        sim.set_tracing(true);
        assert_eq!(sim.play(LIMIT), Ok(true));
        sim.trace().to_json()
    };
    let first = run(2);
    assert!(first.contains(r#""why":"lost""#) && first.contains(r#""event":"duplicated""#));
    assert_eq!(first, run(2));
    assert_ne!(first, run(3));
}
