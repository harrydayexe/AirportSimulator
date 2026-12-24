//! Replicas crash and restart on the perfect network: the group elects a new
//! leader, the driver's scenario still finishes with the right outputs, and a
//! restarted replica rebuilds its airport from the log until it matches the
//! others (Phase 2 spec, ticket C3).
use det::{Config, Ms, NodeId, Payload, Role};
use host::{
    airport::scenario::{self, Scenario},
    checker::AsReplica,
    event::Event,
    node::{Node, Replica},
    run::{DRIVER, RunConfig, RunDurable, RunNode, build},
    sim::Sim,
    trace::TraceEvent,
};

/// Long enough for any of these runs to finish many times over.
const LIMIT: Ms = Ms(10_000_000);

/// How many 1.5 s rounds a run whose leader crashes every round may take:
/// several times what it needs (about 90 rounds, 135 s simulated), and few
/// enough that one that never finishes fails in seconds rather than hanging.
/// Counted, not read off the clock, which stands still while nothing is due.
const CRASHING_ROUNDS: u32 = 400;

/// The longest election timeout a replica can draw: twice the base.
fn longest_timeout() -> Ms {
    let base = Config::default().base_election_timeout;
    base + base
}

/// The running replica that leads, if exactly one does.
fn leader(sim: &Sim<RunNode>) -> Option<NodeId> {
    let mut leaders = sim.replicas().filter(|r| r.status().role == Role::Leader);
    let leader = leaders.next()?;
    assert!(leaders.next().is_none(), "two running leaders");
    Some(leader.id())
}

/// Step until `done` holds, failing if it does not by `deadline`.
fn step_until(sim: &mut Sim<RunNode>, deadline: Ms, done: impl Fn(&Sim<RunNode>) -> bool) {
    while !done(sim) {
        assert!(sim.now() <= deadline, "not done by {deadline}");
        assert_eq!(sim.step(), Ok(true), "the run went quiet");
    }
}

/// Crash or restart `node` now, and step until it has happened.
fn fault(sim: &mut Sim<RunNode>, event: Event<host::node::AirportMessage>) {
    let [node] = event.nodes()[..] else {
        panic!("a crash or restart names one node")
    };
    let running = matches!(event, Event::Restart { .. });
    sim.inject(sim.now(), event);
    let deadline = sim.now();
    step_until(sim, deadline, |sim| sim.is_running(node) == running);
}

/// Play the rest of the scenario, then a while longer so that every running
/// replica learns everything is committed, and check the driver's outputs
/// and every running replica against one airport fed the same commands.
fn finishes_like_one_airport(sim: &mut Sim<RunNode>, scenario: &Scenario, seed: u64) {
    assert_eq!(sim.play(LIMIT), Ok(true), "seed {seed}: unfinished");
    let settle = sim.now() + longest_timeout() + longest_timeout();
    sim.run_until(settle).unwrap();
    let alone = scenario::run(scenario).unwrap();
    assert!(
        sim.driver().outputs() == alone.outputs.as_slice(),
        "seed {seed}: the driver's outputs differ from one airport's"
    );
    let leader = leader(sim).unwrap_or_else(|| panic!("seed {seed}: no leader"));
    let lead = sim.node(leader).and_then(RunNode::as_replica).unwrap();
    for replica in sim.replicas() {
        let id = replica.id();
        assert_eq!(
            format!("{:016x}", replica.airport().fingerprint()),
            alone.end.fingerprint,
            "seed {seed}, replica {id}"
        );
        assert_eq!(replica.log(), lead.log(), "seed {seed}, replica {id}");
        assert_eq!(
            replica.last_applied(),
            lead.last_applied(),
            "seed {seed}, replica {id}"
        );
    }
}

/// Requests in `replica`'s log that repeat one earlier in it.
fn repeats(replica: &Replica) -> usize {
    let mut seen = std::collections::BTreeSet::new();
    replica
        .log()
        .iter()
        .filter_map(|e| match &e.payload {
            Payload::Command(request) => Some((request.client, request.seq)),
            Payload::Noop => None,
        })
        .filter(|&key| !seen.insert(key))
        .count()
}

/// Crash the leader half way through a scenario, see another elected, finish
/// the scenario, then restart the old leader and see it catch up.
fn the_leader_crashes_and_comes_back(seed: u64, replicas: u32) {
    let scenario = scenario::demo(seed, 1, 20, 20);
    let config = RunConfig {
        replicas,
        ..RunConfig::default()
    };
    let mut sim = build(seed, &scenario, config).unwrap();
    sim.set_tracing(true);
    let half = scenario.commands.len() / 2;
    step_until(&mut sim, LIMIT, |sim| sim.driver().answered() >= half);
    let old = leader(&sim).unwrap_or_else(|| panic!("seed {seed}: no leader"));
    let before = sim.node(old).and_then(RunNode::as_replica).unwrap();
    let (log, term) = (before.log().to_vec(), before.status().term);

    let crashed_at = sim.now();
    fault(&mut sim, Event::Crash { node: old });
    // H12: its host keeps its member's durable state, and nothing else.
    let host = sim.host(old).unwrap();
    let Some(RunDurable::Replica(kept)) = host.kept() else {
        panic!("seed {seed}: kept nothing for replica {old}")
    };
    assert_eq!((&kept.log, kept.term), (&log, term), "seed {seed}");
    assert!(sim.node(old).is_none());

    // A new leader within a few election timeouts.
    let deadline = crashed_at + longest_timeout() + longest_timeout() + longest_timeout();
    step_until(&mut sim, deadline, |sim| leader(sim).is_some());
    let new = leader(&sim).unwrap();
    assert_ne!(new, old, "seed {seed}");
    assert!(sim.node(new).unwrap().as_replica().unwrap().status().term > term);

    // The scenario finishes without the old leader.
    finishes_like_one_airport(&mut sim, &scenario, seed);
    assert!(!sim.is_running(old));

    // Restarted, it is a follower with the log it kept, and a new life.
    fault(&mut sim, Event::Restart { node: old });
    let back = sim.node(old).and_then(RunNode::as_replica).unwrap();
    assert_eq!(back.status().role, Role::Follower, "seed {seed}");
    assert_eq!(back.log(), log.as_slice(), "seed {seed}");
    assert_eq!(back.last_applied().index.0, 0, "seed {seed}");
    assert_eq!(sim.host(old).unwrap().life(), 1);
    assert!(sim.host(old).unwrap().kept().is_none());

    // It catches up: the same log, the same airport, the same fingerprint.
    finishes_like_one_airport(&mut sim, &scenario, seed);
    let back = sim.node(old).and_then(RunNode::as_replica).unwrap();
    assert_eq!(back.status().role, Role::Follower, "seed {seed}");
    assert!(sim.failure().is_none());

    // The trace shows both, and nothing reaching the crashed replica.
    let records = sim.trace().records();
    let crashed = records
        .iter()
        .position(|r| r.event == TraceEvent::Crashed { node: old })
        .unwrap();
    let restarted = records
        .iter()
        .position(|r| r.event == TraceEvent::Restarted { node: old, life: 1 })
        .unwrap();
    assert!(crashed < restarted);
    for record in &records[crashed..restarted] {
        match &record.event {
            TraceEvent::Delivered { to, .. } => assert_ne!(*to, old, "seed {seed}"),
            TraceEvent::Woken { node } | TraceEvent::Changed { node, .. } => {
                assert_ne!(*node, old, "seed {seed}");
            }
            _ => {}
        }
    }
    assert_eq!(
        records[crashed].to_string(),
        format!("{:>9} ms  node {old} crashed", records[crashed].at)
    );
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn three_replicas_survive_their_leader_crashing_and_coming_back() {
    for seed in 0..6 {
        the_leader_crashes_and_comes_back(seed, 3);
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn five_replicas_survive_their_leader_crashing_and_coming_back() {
    for seed in 0..3 {
        the_leader_crashes_and_comes_back(seed, 5);
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_follower_crashed_for_a_while_catches_up_after_restarting() {
    for seed in 0..4 {
        let scenario = scenario::demo(seed, 1, 20, 20);
        let mut sim = build(seed, &scenario, RunConfig::default()).unwrap();
        let quarter = scenario.commands.len() / 4;
        step_until(&mut sim, LIMIT, |sim| sim.driver().answered() >= quarter);
        let leader = leader(&sim).unwrap();
        let follower = NodeId(if leader == NodeId(1) { 2 } else { 1 });
        fault(&mut sim, Event::Crash { node: follower });
        // The other two carry on, a majority without it.
        let half = scenario.commands.len() / 2;
        step_until(&mut sim, LIMIT, |sim| sim.driver().answered() >= half);
        fault(&mut sim, Event::Restart { node: follower });
        finishes_like_one_airport(&mut sim, &scenario, seed);
        let back = sim.node(follower).and_then(RunNode::as_replica).unwrap();
        assert_eq!(back.status().role, Role::Follower, "seed {seed}");
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn leaders_crashing_again_and_again_still_play_the_scenario_once() {
    // Every 1.5 s of simulated time the leader crashes, and comes back
    // 0.6 s later. Requests are lost with it and sent again, so some are
    // committed twice; the replicas apply each once.
    let mut repeated = 0;
    for seed in 0..6 {
        let scenario = scenario::demo(seed, 1, 20, 20);
        let mut sim = build(seed, &scenario, RunConfig::default()).unwrap();
        let mut crashes = 0;
        let mut rounds = 0;
        while !sim.driver().is_finished() {
            rounds += 1;
            assert!(
                rounds <= CRASHING_ROUNDS,
                "seed {seed}: no end to the scenario"
            );
            if sim.play(sim.now() + Ms(1_500)) == Ok(true) {
                break;
            }
            let Some(old) = leader(&sim) else { continue };
            fault(&mut sim, Event::Crash { node: old });
            sim.inject(sim.now() + Ms(600), Event::Restart { node: old });
            crashes += 1;
        }
        // Any restart still pending happens before the end.
        sim.run_until(sim.now() + Ms(600)).unwrap();
        assert!(sim.replicas().count() == 3, "seed {seed}");
        assert!(crashes > 2, "seed {seed}: only {crashes} crashes");
        finishes_like_one_airport(&mut sim, &scenario, seed);
        repeated += repeats(sim.replicas().next().unwrap());
    }
    assert!(repeated > 0, "no request was ever committed twice");
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_same_seed_crashes_the_same_way() {
    let scenario = scenario::demo(4, 1, 10, 10);
    let run = || {
        let mut sim = build(4, &scenario, RunConfig::default()).unwrap();
        sim.set_tracing(true);
        sim.inject(Ms(2_000), Event::Crash { node: NodeId(2) });
        sim.inject(Ms(2_500), Event::Restart { node: NodeId(2) });
        sim.inject(Ms(4_000), Event::Crash { node: NodeId(1) });
        sim.inject(Ms(4_100), Event::Restart { node: NodeId(1) });
        assert_eq!(sim.play(LIMIT), Ok(true));
        (sim.now(), sim.trace().to_json())
    };
    assert_eq!(run(), run());
}

#[test]
#[should_panic(expected = "may not crash")]
fn the_driver_never_crashes() {
    let scenario = scenario::demo(1, 1, 1, 1);
    let mut sim = build(1, &scenario, RunConfig::default()).unwrap();
    fault(&mut sim, Event::Crash { node: DRIVER });
}
