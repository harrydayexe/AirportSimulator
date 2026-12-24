//! The airport's rules, end to end (Phase 2 spec, ticket E2): replicas that
//! applied a position agree on it, each request changes an airport once
//! per life, and a whole run ends exactly as one airport fed its scenario
//! would, which is the last line of the run's report.
use det::{Config, Ms, NodeId, Role};
use host::{
    airport::scenario::{self, Scenario},
    checker::{ExactlyOnce, ReplicasAgree, SameAnswer},
    event::Event,
    node::Node,
    run::{RunConfig, RunNode, build},
    sim::Sim,
};

/// Long enough for any of these runs to finish many times over.
const LIMIT: Ms = Ms(10_000_000);

/// How many 1.5 s rounds a run whose leader crashes every round may take:
/// several times what it needs (about 90 rounds, 135 s simulated), and few
/// enough that one that never finishes fails in seconds rather than hanging.
/// Counted, not read off the clock, which stands still while nothing is due.
const CRASHING_ROUNDS: u32 = 400;

/// Two of the longest election timeouts: time enough after the driver
/// finishes for every running replica to learn what is committed.
fn settle_time() -> Ms {
    let base = Config::default().base_election_timeout;
    Ms(4 * base.0)
}

/// The running replica that leads, if one does.
fn leader(sim: &Sim<RunNode>) -> Option<NodeId> {
    sim.replicas()
        .find(|r| r.status().role == Role::Leader)
        .map(Node::id)
}

/// Play the rest of the run, settle, and check its report: every rule held,
/// and the last line is the verdict of "same answer as one airport".
fn ends_like_one_airport(sim: &mut Sim<RunNode>, scenario: &Scenario) {
    let answer = SameAnswer::new(scenario).unwrap();
    assert_eq!(sim.play(LIMIT), Ok(true));
    let settle = sim.now() + settle_time();
    sim.run_until(settle).unwrap();
    let report = sim.report(&answer);
    assert!(report.passed(), "{report}");
    let text = report.to_string();
    let last = text.lines().last().unwrap();
    assert_eq!(
        last,
        format!(
            "same answer as one airport: held, fingerprint {}",
            answer.fingerprint()
        )
    );
    assert_eq!(report.answered, scenario.commands.len());
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn one_three_and_five_replicas_end_like_one_airport() {
    for seed in 0..3 {
        let scenario = scenario::demo(seed, 1, 20, 20);
        for replicas in [1, 3, 5] {
            let config = RunConfig {
                replicas,
                ..RunConfig::default()
            };
            let mut sim = build(seed, &scenario, config).unwrap();
            ends_like_one_airport(&mut sim, &scenario);
        }
    }
}

/// Run until the driver has `answered` answers.
fn play_until_answered(sim: &mut Sim<RunNode>, answered: usize) {
    while sim.driver().answered() < answered {
        assert_eq!(sim.step(), Ok(true));
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_replica_crashed_and_restarted_part_way_ends_like_one_airport() {
    for seed in 0..4 {
        let scenario = scenario::demo(seed, 1, 20, 20);
        for crash_leader in [true, false] {
            let mut sim = build(seed, &scenario, RunConfig::default()).unwrap();
            play_until_answered(&mut sim, scenario.commands.len() / 3);
            let lead = leader(&sim).unwrap();
            let node = if crash_leader {
                lead
            } else {
                NodeId(lead.0 % 3 + 1)
            };
            sim.inject(sim.now(), Event::Crash { node });
            sim.inject(sim.now() + Ms(1_500), Event::Restart { node });
            ends_like_one_airport(&mut sim, &scenario);
            assert_eq!(sim.host(node).unwrap().life(), 1, "seed {seed}");
            // The restarted replica applied everything again.
            let back = sim.replicas().find(|r| r.id() == node).unwrap();
            let first = sim.replicas().next().unwrap();
            assert_eq!(back.last_applied(), first.last_applied(), "seed {seed}");
        }
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn leaders_crashing_again_and_again_still_end_like_one_airport() {
    // Requests are lost with each leader and sent again, so some are
    // committed twice: the exactly-once rule has repeats to look at.
    for seed in 0..3 {
        let scenario = scenario::demo(seed, 1, 20, 20);
        let mut sim = build(seed, &scenario, RunConfig::default()).unwrap();
        let mut rounds = 0;
        while sim.play(sim.now() + Ms(1_500)) == Ok(false) {
            rounds += 1;
            assert!(
                rounds <= CRASHING_ROUNDS,
                "seed {seed}: no end to the scenario"
            );
            if let Some(node) = leader(&sim) {
                sim.inject(sim.now(), Event::Crash { node });
                sim.inject(sim.now() + Ms(600), Event::Restart { node });
                sim.run_until(sim.now()).unwrap();
            }
        }
        sim.run_until(sim.now() + Ms(600)).unwrap();
        assert_eq!(sim.replicas().count(), 3);
        ends_like_one_airport(&mut sim, &scenario);
    }
}

#[test]
fn a_run_cut_short_is_reported_as_not_the_same_answer() {
    let scenario = scenario::demo(1, 1, 10, 10);
    let answer = SameAnswer::new(&scenario).unwrap();
    let mut sim = build(1, &scenario, RunConfig::default()).unwrap();
    assert_eq!(sim.play(Ms(3_000)), Ok(false));
    let report = sim.report(&answer);
    assert!(!report.passed());
    assert!(report.failure.is_none(), "no checker failed on the way");
    let text = report.to_string();
    let last = text.lines().last().unwrap();
    assert!(
        last.starts_with(&format!(
            "seed 1, at {} ms: same answer as one airport broken: the driver collected",
            sim.now()
        )),
        "{last}"
    );
    // The progress line before it says the same, in its own words.
    let progress = text.lines().nth(3).unwrap();
    assert!(
        progress.contains("progress once the faults stop broken: the driver has the answers to"),
        "{progress}"
    );
    assert_eq!(text.lines().count(), 5);
}

#[test]
fn the_airport_checkers_name_their_rules() {
    assert_eq!(ReplicasAgree::RULE, "replicas agree");
    assert_eq!(ExactlyOnce::RULE, "exactly once");
    assert_eq!(SameAnswer::RULE, "same answer as one airport");
}
