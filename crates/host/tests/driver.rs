//! The driver plays a whole demo scenario at the replicas of its airport on
//! the perfect network, and gets the same answers as one airport fed the
//! same commands (Phase 2 spec, ticket D4).
use det::Ms;
use host::{
    airport::scenario::{self, Scenario},
    node::Node,
    run::{DRIVER, RunConfig, RunNode, build},
    sim::Sim,
    trace::TraceEvent,
};

/// Long enough for any of these runs to finish many times over.
const LIMIT: Ms = Ms(10_000_000);

/// Plays `scenario` from `seed` to the end and checks the driver's outputs
/// and every replica's airport against `scenario::run`. Returns the run.
fn plays_like_one_airport(seed: u64, scenario: &Scenario, config: RunConfig) -> Sim<RunNode> {
    let mut sim = build(seed, scenario, config).unwrap();
    assert_eq!(sim.play(LIMIT), Ok(true), "seed {seed}: unfinished");
    // A heartbeat later the followers know everything is committed.
    let settle = sim.now()
        + config.raft.heartbeat_interval
        + config.network.max_delay
        + config.network.max_delay;
    sim.run_until(settle).unwrap();

    let alone = scenario::run(scenario).unwrap();
    let driver = sim.driver();
    assert_eq!(driver.answered(), scenario.commands.len(), "seed {seed}");
    assert!(
        driver.outputs() == alone.outputs.as_slice(),
        "seed {seed}: the driver's outputs differ from one airport's"
    );
    let first = sim.replicas().next().unwrap().last_applied();
    for replica in sim.replicas() {
        assert_eq!(
            format!("{:016x}", replica.airport().fingerprint()),
            alone.end.fingerprint,
            "seed {seed}, replica {}",
            replica.id()
        );
        assert_eq!(replica.airport().snapshot(), alone.end, "seed {seed}");
        // The same entries applied, so the same table of clients too.
        assert_eq!(replica.last_applied(), first, "seed {seed}");
    }
    sim
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn three_replicas_play_a_whole_demo_like_one_airport() {
    for seed in 0..4 {
        let scenario = scenario::demo(seed, 1, 40, 40);
        let sim = plays_like_one_airport(seed, &scenario, RunConfig::default());
        assert!(sim.failure().is_none());
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn three_replicas_play_the_default_six_hour_demo_like_one_airport() {
    let options = host::DemoOptions::default();
    let scenario = scenario::demo(
        options.seed,
        options.hours,
        options.arrivals_per_hour,
        options.departures_per_hour,
    );
    let _ = plays_like_one_airport(options.seed, &scenario, RunConfig::default());
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn one_and_five_replicas_play_a_whole_demo_like_one_airport() {
    for seed in 0..2 {
        let scenario = scenario::demo(seed, 1, 20, 20);
        for replicas in [1, 5] {
            let config = RunConfig {
                replicas,
                ..RunConfig::default()
            };
            let _ = plays_like_one_airport(seed, &scenario, config);
        }
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_same_seed_plays_the_same_run() {
    let scenario = scenario::demo(3, 1, 10, 10);
    let run = || {
        let mut sim = build(3, &scenario, RunConfig::default()).unwrap();
        sim.set_tracing(true);
        assert_eq!(sim.play(LIMIT), Ok(true));
        (sim.now(), sim.trace().to_json())
    };
    assert_eq!(run(), run());
}

#[test]
fn the_trace_shows_the_drivers_requests_and_the_replies_it_received() {
    let scenario = scenario::demo(2, 1, 5, 5);
    let mut sim = build(2, &scenario, RunConfig::default()).unwrap();
    sim.set_tracing(true);
    assert_eq!(sim.play(LIMIT), Ok(true));
    let records = sim.trace().records();

    // The first request goes to replica 1 at time 0, before any leader is
    // elected, and is refused one network hop each way later.
    let first = records
        .iter()
        .find(|r| matches!(r.event, TraceEvent::Requested { .. }))
        .unwrap();
    assert_eq!(first.at, Ms(0));
    assert_eq!(
        first.to_string(),
        format!(
            "        0 ms  node 0 -> node 1  requested Request from client 0, Seq(1): {:?}",
            scenario.commands[0]
        )
    );
    let reply = records
        .iter()
        .find(|r| matches!(r.event, TraceEvent::Received { .. }))
        .unwrap();
    assert_eq!(
        reply.to_string(),
        "       10 ms  node 1 -> node 0  received Reply not leader, no hint"
    );

    // Every message the driver sends is a request, and every one it is
    // handed a reply; none is recorded as a plain send or delivery.
    for record in records {
        match &record.event {
            TraceEvent::Requested { from, .. } => assert_eq!(*from, DRIVER),
            TraceEvent::Received { to, .. } => assert_eq!(*to, DRIVER),
            TraceEvent::Sent { from, .. } => assert_ne!(*from, DRIVER),
            TraceEvent::Delivered { to, .. } => assert_ne!(*to, DRIVER),
            _ => {}
        }
    }
    // One answer per command, the last of them saying the driver is done.
    let done = format!(
        "node 0 is now answered {0} of {0} commands",
        scenario.commands.len()
    );
    assert!(sim.trace().to_string().contains(&done));
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn on_the_perfect_network_no_request_is_resent_after_a_timeout() {
    let scenario = scenario::demo(1, 1, 40, 40);
    let mut sim = build(1, &scenario, RunConfig::default()).unwrap();
    sim.set_tracing(true);
    assert_eq!(sim.play(LIMIT), Ok(true));
    // Every request the driver sent beyond one per command answered a
    // refusal: none was resent for want of an answer.
    let count = |f: fn(&TraceEvent<_>) -> bool| {
        sim.trace().records().iter().filter(|r| f(&r.event)).count()
    };
    let requested = count(|e| matches!(e, TraceEvent::Requested { .. }));
    let refused = count(
        |e| matches!(e, TraceEvent::Received { message, .. } if message.starts_with("Reply not leader")),
    );
    assert!(refused > 0, "the first request goes out before any leader");
    assert_eq!(requested, scenario.commands.len() + refused);
    // So each command is in the log once.
    let settle = sim.now() + Ms(100);
    sim.run_until(settle).unwrap();
    for replica in sim.replicas() {
        let requests = replica
            .log()
            .iter()
            .filter(|e| matches!(e.payload, det::Payload::Command(_)))
            .count();
        assert_eq!(requests, scenario.commands.len());
    }
}
