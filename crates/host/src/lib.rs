//! The simulated hosts (Phase 2).
//!
//! Every node (a replica, from the `node` crate) is run by a host, which is
//! its only contact with the outside world. This crate holds the simulated
//! kind: a [`host::SimHost`] per node, all plugged into one [`sim::Sim`] that
//! plays the network and the clock deterministically from a seed. Wrapped
//! twice: by the `cli` crate for bulk seeded runs, and by the `wasm` crate
//! for the browser demo. The nodes themselves do not depend on this crate, so
//! a production host can run the same node on its own machine with a real
//! network and clock.
//!
//! A replicated run ([`run::build`]) is the replicas of one airport and a
//! [`driver::Driver`], the one node that exists only in the simulation: it
//! plays a scenario's commands at the replicas, standing in for the
//! real-world sources of events. A replica's host can crash it, keeping only
//! its durable state (its fake disk), and later build it again from that
//! state ([`event::Event::Crash`], [`event::Event::Restart`]). Every message
//! crosses the [`network::Network`], which can delay, lose or repeat it, and
//! drops it if its link is blocked ([`event::Event::Block`]). A seeded
//! [`faults::Schedule`] at a chosen [`faults::Level`] does all of this to a
//! run ([`run::build_with_faults`]), and ends in a heal. A [`trial::Trial`]
//! is one such run of a short scenario, fixed by a seed, a level and a
//! number of replicas: what the command line sweeps seed after seed.
//!
//! The wrappers run a single airport, turning a scenario written as JSON
//! into the outputs of that airport, also as JSON; and they replay a trial
//! with its trace on ([`trial::Replay`], [`replay_json`]). Both go through
//! the functions here, so the command line and the browser run exactly the
//! same code. Built with the `mistakes` feature, both can also play a trial
//! broken on purpose by a switch of spec ticket E4 ([`mistakes`]).

pub use airport;
pub use node;
pub use raft;
pub mod checker;
pub mod clock;
pub mod driver;
pub mod event;
pub mod faults;
pub mod host;
pub mod mistakes;
pub mod network;
pub mod observe;
pub mod queue;
pub mod run;
pub mod seeds;
pub mod sim;
pub mod trace;
pub mod trial;

use airport::scenario::{self, RunResult, Scenario};

/// Options for the demonstration scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DemoOptions {
    /// Seed for the generator that places the flights.
    pub seed: u64,
    /// How many hours of traffic to generate.
    pub hours: u32,
    /// Arriving flights generated per hour.
    pub arrivals_per_hour: u32,
    /// Departing flights generated per hour.
    pub departures_per_hour: u32,
}

impl Default for DemoOptions {
    fn default() -> Self {
        Self {
            seed: 1,
            hours: 6,
            arrivals_per_hour: 40,
            departures_per_hour: 40,
        }
    }
}

/// The demonstration scenario (see [`scenario::demo`]) as JSON.
///
/// # Panics
/// Never: a [`Scenario`] always serialises.
#[must_use]
pub fn demo_scenario_json(options: DemoOptions) -> String {
    let scenario = scenario::demo(
        options.seed,
        options.hours,
        options.arrivals_per_hour,
        options.departures_per_hour,
    );
    serde_json::to_string(&scenario).expect("a Scenario always serialises")
}

/// Runs a scenario.
///
/// # Errors
/// Returns a message if the JSON is not a scenario or its airport is invalid.
pub fn run_scenario(scenario_json: &str) -> Result<RunResult, String> {
    let scenario: Scenario =
        serde_json::from_str(scenario_json).map_err(|e| format!("invalid scenario: {e}"))?;
    scenario::run(&scenario).map_err(|e| format!("invalid airport: {e}"))
}

/// Runs a scenario given as JSON and returns the [`RunResult`] as JSON.
///
/// # Errors
/// See [`run_scenario`].
pub fn run_scenario_json(scenario_json: &str) -> Result<String, String> {
    let result = run_scenario(scenario_json)?;
    serde_json::to_string(&result).map_err(|e| e.to_string())
}

/// The trial of `seed` at the fault level named `level` (`calm`, `rough` or
/// `hostile`), with [`trial::Trial::REPLICAS`] replicas and the switches of
/// spec ticket E4 numbered in `mistakes` on, played with its trace on: its
/// [`trial::Replay`] as JSON. `mistakes` is empty but for a build made to
/// show a mistake ([`mistakes`]).
///
/// # Errors
/// Returns a message if `level` names no level, or `mistakes` a switch this
/// build does not have (in a normal build, any at all).
///
/// # Panics
/// If an assertion in the code stops the run.
pub fn replay_json(seed: u64, level: &str, mistakes: &[u32]) -> Result<String, String> {
    let trial = trial::Trial {
        mistakes: mistakes::Switches::of(mistakes)?,
        ..trial::Trial::new(seed, level.parse()?)
    };
    Ok(trial.replay().to_json())
}

#[cfg(test)]
mod tests {
    use airport::command::Command;

    use super::*;

    #[test]
    #[ignore = "simulation: run by `just sims`"]
    fn runs_the_demo_from_json_the_same_way_twice() {
        let scenario = demo_scenario_json(DemoOptions::default());
        let first = run_scenario_json(&scenario).unwrap();
        assert_eq!(run_scenario_json(&scenario).unwrap(), first);
        assert!(first.contains("\"fingerprint\""));
    }

    #[test]
    fn reports_bad_input() {
        assert!(
            run_scenario_json("{")
                .unwrap_err()
                .starts_with("invalid scenario")
        );
        let no_runways = r#"{"airport":{"name":"X","runways":[]},"commands":[]}"#;
        assert!(
            run_scenario_json(no_runways)
                .unwrap_err()
                .starts_with("invalid airport")
        );
    }

    fn demo_json(options: DemoOptions) -> Scenario {
        serde_json::from_str(&demo_scenario_json(options)).unwrap()
    }

    #[test]
    fn the_demo_json_is_the_demo_scenario() {
        let parsed = demo_json(DemoOptions::default());
        assert_eq!(parsed, scenario::demo(1, 6, 40, 40));
        let count = |f: fn(&Command) -> bool| parsed.commands.iter().filter(|c| f(c)).count();
        assert_eq!(count(|c| matches!(c, Command::SetWind { .. })), 3);
        assert_eq!(count(|c| matches!(c, Command::CloseRunway { .. })), 1);
        assert_eq!(count(|c| matches!(c, Command::OpenRunway { .. })), 0);
        assert_eq!(count(|c| matches!(c, Command::DeclareEmergency { .. })), 1);
        assert_eq!(
            count(|c| matches!(
                c,
                Command::RequestLanding { .. } | Command::RequestDeparture { .. }
            )),
            480
        );
        let last_tick = parsed.commands.iter().rev().find_map(|c| match c {
            Command::AdvanceTime { now_ms } => Some(*now_ms),
            _ => None,
        });
        assert_eq!(last_tick, Some(28_800_000));
    }

    #[test]
    fn zero_hours_means_one_hour() {
        let with = |hours| {
            demo_scenario_json(DemoOptions {
                hours,
                ..DemoOptions::default()
            })
        };
        assert_eq!(with(0), with(1));
    }

    #[test]
    fn a_demo_with_no_traffic_still_runs() {
        let options = DemoOptions {
            arrivals_per_hour: 0,
            departures_per_hour: 0,
            ..DemoOptions::default()
        };
        let parsed = demo_json(options);
        assert!(
            !parsed
                .commands
                .iter()
                .any(|c| matches!(c, Command::DeclareEmergency { .. }))
        );
        let result = run_scenario(&demo_scenario_json(options)).unwrap();
        assert_eq!(result.end.stats, airport::state::Stats::default());
    }

    #[test]
    fn json_of_the_wrong_shape_is_an_invalid_scenario() {
        for json in ["{}", "[]", ""] {
            let error = run_scenario_json(json).unwrap_err();
            assert!(error.starts_with("invalid scenario"), "{json:?}: {error}");
        }
    }

    #[test]
    fn each_bad_airport_names_its_problem() {
        use airport::{AirportConfig, ConfigError, RunwayConfig};
        let runway = |low: &str, high: &str, heading| RunwayConfig::new(low, high, heading, 3_000);
        let mut duplicate = AirportConfig::demo();
        duplicate.runways[2].low = "09L".into();
        let mut heading = AirportConfig::single_runway();
        heading.runways[0].heading_deg = 360;
        let mut crossing = AirportConfig::demo();
        crossing.crossings.push(("18".into(), "04".into()));
        let many = AirportConfig::new(
            "Many",
            (0..13)
                .map(|i| runway(&format!("L{i}"), &format!("H{i}"), 90))
                .collect(),
        );
        for (config, error) in [
            (duplicate, ConfigError::DuplicateRunwayName("09L".into())),
            (heading, ConfigError::BadHeading("09/27".into())),
            (crossing, ConfigError::UnknownCrossing("04".into())),
            (many, ConfigError::TooManyRunways),
        ] {
            let scenario = Scenario {
                airport: config,
                commands: Vec::new(),
            };
            let message =
                run_scenario_json(&serde_json::to_string(&scenario).unwrap()).unwrap_err();
            assert!(message.starts_with("invalid airport: "), "{message}");
            assert!(message.contains(&error.to_string()), "{message}");
        }
    }

    #[test]
    fn a_replay_names_its_level() {
        let json = replay_json(5, "calm", &[]).unwrap();
        let trial = trial::Trial::new(5, faults::Level::Calm);
        assert_eq!(json, trial.replay().to_json());
        assert_eq!(
            replay_json(5, "stormy", &[]).unwrap_err(),
            "stormy is not a level: calm, rough or hostile"
        );
    }

    #[test]
    fn a_replay_plays_with_the_switches_asked_for() {
        // Switch 1 of spec ticket E4, caught at once at the hostile level.
        let json = replay_json(0, "hostile", &[1]).unwrap();
        let trial = trial::Trial {
            mistakes: mistakes::Switches::of(&[1]).unwrap(),
            ..trial::Trial::new(0, faults::Level::Hostile)
        };
        assert_eq!(json, trial.replay().to_json());
        let replay: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(replay["mistakes"], serde_json::json!([1]));
        assert_eq!(replay["end"]["outcome"], "failed");
        assert_eq!(
            replay_json(0, "hostile", &[11]).unwrap_err(),
            "there is no switch 11: the switches are 1 to 10"
        );
        // With no switch, the same seed passes, and its JSON says nothing
        // of switches.
        let plain: serde_json::Value =
            serde_json::from_str(&replay_json(0, "hostile", &[]).unwrap()).unwrap();
        assert_eq!(plain["end"]["outcome"], "passed");
        assert!(plain.get("mistakes").is_none());
    }

    #[test]
    fn the_two_entry_points_agree() {
        let json = demo_scenario_json(DemoOptions {
            hours: 1,
            ..DemoOptions::default()
        });
        let result = run_scenario(&json).unwrap();
        assert_eq!(
            serde_json::to_string(&result).unwrap(),
            run_scenario_json(&json).unwrap()
        );
    }
}
