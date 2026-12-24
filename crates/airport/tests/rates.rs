//! Runway throughput under heavy demand (design tickets AL7 and AL8): the
//! rates the scheduler reaches with each layout, against the figures the
//! design's prototype gave.

use airport::scenario::{Scenario, Timed, run, script};
use airport::traffic::{TrafficParams, generate};
use airport::{AirportConfig, Command, MS_PER_HOUR, Ms, Output, RunwayConfig, RunwayMode};

const HOURS: u64 = 4;

/// Runway `low`/`high` of 3 500 m on `heading` with its centre at `x`,
/// `y`.
fn runway(low: &str, high: &str, heading: u16, x: i32, y: i32) -> RunwayConfig {
    RunwayConfig::new(low, high, heading, 3_500).at(x, y)
}

/// Movements an hour over the first four hours, averaged over seeds 0 to
/// 9: the default mix, 100 arrivals and 100 departures an hour, no hold
/// limit, wind from 135 at 8 knots.
fn rate(runways: &[RunwayConfig], extra: &[Command]) -> u64 {
    let mut total = 0;
    for seed in 0..10 {
        let mut config = AirportConfig::new("Rates", runways.to_vec());
        config.max_arrival_hold_ms = None;
        let mut timed: Vec<Timed> = extra
            .iter()
            .map(|command| Timed {
                at_ms: 0,
                command: command.clone(),
            })
            .collect();
        timed.push(Timed {
            at_ms: 0,
            command: Command::SetWind {
                direction_deg: 135,
                speed_kt: 8,
                gust_kt: None,
            },
        });
        timed.extend(generate(&TrafficParams::new(
            seed,
            HOURS * MS_PER_HOUR,
            100,
            100,
        )));
        let end_ms: Ms = HOURS * MS_PER_HOUR;
        let result = run(&Scenario {
            airport: config,
            commands: script(timed, 60_000, end_ms),
        })
        .unwrap();
        total += result
            .outputs
            .iter()
            .filter(|o| {
                matches!(o, Output::Landed { at_ms, .. } | Output::Departed { at_ms, .. } if *at_ms < end_ms)
            })
            .count() as u64;
    }
    total.div_ceil(10 * HOURS)
}

fn parallels(apart: i32) -> Vec<RunwayConfig> {
    vec![
        runway("09L", "27R", 90, 0, 0),
        runway("09R", "27L", 90, 0, -apart),
    ]
}

fn assert_near(layout: &str, got: u64, expected: u64) {
    eprintln!("{layout}: {got} an hour, expected {expected}");
    assert!(
        got.abs_diff(expected) <= 3,
        "{layout}: {got} an hour, expected {expected} +- 3"
    );
}

// One test per layout, so that they run side by side.

#[test]
#[ignore = "simulation: run by `just sims`"]
fn one_runway() {
    assert_near("one runway", rate(&[runway("09", "27", 90, 0, 0)], &[]), 60);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn two_crossing_runways() {
    let crossing = [runway("09", "27", 90, 0, 0), runway("18", "36", 180, 0, 0)];
    assert_near("two crossing", rate(&crossing, &[]), 76);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn two_close_parallels() {
    assert_near("two close parallels", rate(&parallels(500), &[]), 80);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn two_medium_parallels() {
    assert_near("two medium parallels", rate(&parallels(900), &[]), 104);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn two_independent_parallels() {
    assert_near(
        "two independent parallels",
        rate(&parallels(1_500), &[]),
        123,
    );
}

/// One parallel for landings, the other for take-offs.
fn split() -> [Command; 2] {
    [
        Command::SetRunwayMode {
            runway: "09L".into(),
            mode: RunwayMode::Landings,
        },
        Command::SetRunwayMode {
            runway: "09R".into(),
            mode: RunwayMode::TakeOffs,
        },
    ]
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn two_independent_parallels_split_by_mode() {
    assert_near(
        "two independent parallels, split",
        rate(&parallels(1_500), &split()),
        88,
    );
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn two_close_parallels_split_by_mode() {
    assert_near(
        "two close parallels, split",
        rate(&parallels(500), &split()),
        79,
    );
}
