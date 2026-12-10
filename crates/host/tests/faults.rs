//! Whole runs under a seeded schedule of faults, at each level (Phase 2
//! spec, tickets C5 and E3): every checker holds throughout, and once the
//! heal has come and gone the group makes progress, and the run ends
//! exactly as one airport fed its scenario would.
//!
//! A few seeds run in every `cargo test`. Set `FAULT_SEEDS=first..last` for
//! more, best in release: `FAULT_SEEDS=0..500 cargo test --release -p host
//! --test faults`.
use det::{Ms, NodeId};
use host::{
    airport::scenario::{self, Scenario},
    checker::{Progress, SameAnswer},
    event::Event,
    faults::{Fault, Level, Schedule},
    run::{RunConfig, RunNode, build_with_faults},
    sim::Sim,
    trace::TraceEvent,
};

/// When each schedule heals.
const HEAL: Ms = Ms(15_000);

/// The seeds to try: `FAULT_SEEDS=first..last` if set, otherwise `default`.
#[expect(
    clippy::disallowed_methods,
    reason = "the seed range is test configuration, not simulation input"
)]
fn seeds(default: std::ops::Range<u64>) -> std::ops::Range<u64> {
    let range = std::env::var("FAULT_SEEDS").ok().and_then(|v| {
        let (a, b) = v.split_once("..")?;
        Some(a.parse().ok()?..b.parse().ok()?)
    });
    range.unwrap_or(default)
}

/// The first 120 commands of a demo scenario from `seed`: traffic, a wind
/// change and ticks of airport time, enough to keep the driver busy while
/// the faults happen.
fn short(seed: u64) -> Scenario {
    let mut scenario = scenario::demo(seed, 1, 30, 30);
    scenario.commands.truncate(120);
    scenario
}

/// The run of `seed` at `level` with `replicas`, played to the end of its
/// schedule. Fails, naming the seed, if any rule breaks.
fn passes(seed: u64, level: Level, replicas: u32) -> Sim<RunNode> {
    let scenario = short(seed);
    let answer = SameAnswer::new(&scenario).unwrap();
    let config = RunConfig {
        replicas,
        ..RunConfig::default()
    };
    let (mut sim, schedule) = build_with_faults(seed, &scenario, config, level, HEAL).unwrap();
    let report = sim.finish(&schedule, &answer);
    assert!(report.passed(), "{level}, {replicas} replicas:\n{report}");
    sim
}

#[test]
fn calm_runs_pass() {
    for seed in seeds(0..4) {
        for replicas in [1, 3, 5] {
            passes(seed, Level::Calm, replicas);
        }
    }
}

#[test]
fn rough_runs_pass() {
    for seed in seeds(0..6) {
        for replicas in [3, 5] {
            passes(seed, Level::Rough, replicas);
        }
    }
}

#[test]
fn hostile_runs_pass() {
    for seed in seeds(0..6) {
        for replicas in [1, 3, 5] {
            passes(seed, Level::Hostile, replicas);
        }
    }
}

#[test]
fn a_hostile_run_takes_everything_down_and_heals() {
    let scenario = short(2);
    let (mut sim, schedule) =
        build_with_faults(2, &scenario, RunConfig::default(), Level::Hostile, HEAL).unwrap();
    sim.set_tracing(true);
    sim.run_until(schedule.end()).unwrap();
    let records = sim.trace().records();
    let count = |f: fn(&TraceEvent<_>) -> bool| records.iter().filter(|r| f(&r.event)).count();
    assert!(count(|e| matches!(e, TraceEvent::Crashed { .. })) > 0);
    assert!(count(|e| matches!(e, TraceEvent::Blocked { .. })) > 0);
    assert!(count(|e| matches!(e, TraceEvent::Dropped { .. })) > 0);
    assert!(count(|e| matches!(e, TraceEvent::Duplicated { .. })) > 0);
    let healed = records
        .iter()
        .position(|r| r.event == TraceEvent::Healed)
        .unwrap();
    assert_eq!(records[healed].at, HEAL);
    // After the heal: nothing lost, repeated or blocked, nobody crashed.
    for record in &records[healed..] {
        assert!(
            !matches!(
                record.event,
                TraceEvent::Crashed { .. }
                    | TraceEvent::Blocked { .. }
                    | TraceEvent::Duplicated { .. }
                    | TraceEvent::Dropped { .. }
            ),
            "{record}"
        );
    }
    assert_eq!(sim.replicas().count(), 3);
    assert!(sim.driver().is_finished());
}

#[test]
fn the_same_seed_and_level_give_the_same_run() {
    let scenario = short(5);
    let run = |seed, level| {
        let (mut sim, schedule) =
            build_with_faults(seed, &scenario, RunConfig::default(), level, HEAL).unwrap();
        sim.set_tracing(true);
        sim.run_until(HEAL).unwrap();
        (schedule, sim.trace().to_json())
    };
    for level in Level::ALL {
        assert_eq!(run(5, level), run(5, level), "{level}");
    }
    assert_ne!(run(5, Level::Rough).0, run(6, Level::Rough).0);
}

#[test]
fn a_rough_schedule_crashes_or_cuts_off_replicas_but_never_the_driver() {
    let replicas: Vec<NodeId> = (1..=3).map(NodeId).collect();
    let schedule = Schedule::generate(
        &host::seeds::Seeds::new(9),
        Level::Rough,
        &replicas,
        &[NodeId(0)],
        HEAL,
    );
    for (_, fault) in &schedule.faults {
        if let Fault::Crash { node } | Fault::Restart { node } = fault {
            assert_ne!(*node, NodeId(0));
        }
    }
    assert!(
        schedule
            .faults
            .iter()
            .any(|(_, f)| matches!(f, Fault::Block { .. }))
    );
}

#[test]
fn the_trace_does_not_change_a_run_full_of_faults() {
    let scenario = short(7);
    let run = |tracing| {
        let (mut sim, schedule) =
            build_with_faults(7, &scenario, RunConfig::default(), Level::Hostile, HEAL).unwrap();
        sim.set_tracing(tracing);
        sim.run_until(schedule.end()).unwrap();
        let replicas: Vec<_> = sim
            .replicas()
            .map(|r| (r.status(), r.log().len(), r.airport().fingerprint()))
            .collect();
        (
            sim.now(),
            sim.next_event_at(),
            sim.driver().answered(),
            replicas,
        )
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn a_group_that_can_never_elect_a_leader_after_the_heal_fails_with_its_seed() {
    // Two of three replicas crash just after the heal and never come back:
    // the one left can never win an election. The run still ends, at the
    // end of its schedule, and its report says why it failed.
    let scenario = short(4);
    let answer = SameAnswer::new(&scenario).unwrap();
    let (mut sim, schedule) =
        build_with_faults(4, &scenario, RunConfig::default(), Level::Calm, HEAL).unwrap();
    for node in [NodeId(1), NodeId(2)] {
        sim.inject(HEAL + Ms(1), Event::Crash { node });
    }
    let report = sim.finish(&schedule, &answer);
    assert!(!report.passed());
    assert!(report.failure.is_none(), "no safety rule broke");
    let progress = report.progress.as_ref().unwrap();
    assert_eq!(progress.rule, Progress::RULE);
    assert_eq!(progress.seed, 4);
    // Judged when the run ended, after the last event of its schedule.
    assert!(HEAL < progress.at && progress.at <= schedule.end());
    assert_eq!(progress.detail, "replica 1 is not running");
    assert_eq!(report.first_failure(), Some(progress));
    let line = format!(
        "seed 4, at {} ms: progress once the faults stop broken",
        progress.at
    );
    assert!(report.to_string().contains(&line), "{report}");
}

#[test]
fn a_group_cut_off_from_itself_after_the_heal_has_no_leader() {
    // Every link between replicas is blocked straight after a heal at the
    // start: each stands for election alone, again and again, and nobody
    // wins.
    let scenario = short(6);
    let answer = SameAnswer::new(&scenario).unwrap();
    let (mut sim, schedule) =
        build_with_faults(6, &scenario, RunConfig::default(), Level::Calm, Ms(0)).unwrap();
    for from in 1..=3 {
        for to in (1..=3).filter(|&to| to != from) {
            let (from, to) = (NodeId(from), NodeId(to));
            sim.inject(Ms(0), Event::Block { from, to });
        }
    }
    let report = sim.finish(&schedule, &answer);
    let progress = report.progress.as_ref().unwrap();
    assert!(
        progress
            .detail
            .starts_with("no leader at the end, replica 1 candidate"),
        "{progress}"
    );
    assert_eq!(sim.driver().answered(), 0);
}
