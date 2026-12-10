//! One seeded trial: a short scenario played by a replicated run under the
//! fault schedule of one [`Level`], judged by every checker (spec ticket
//! F1).
//!
//! A trial is fixed by its seed, its level and its number of replicas: the
//! seed picks the scenario's traffic, the schedule of faults and every
//! replica's generator, so the same three numbers always give the same run.
//! The command line sweeps trials seed after seed and replays the one that
//! failed, and the browser shows the trace of one; both go through here, as
//! do the host's own fault tests, so they all play exactly the same runs.

use airport::scenario::{self, Scenario};
use det::Ms;

use crate::{
    checker::SameAnswer,
    faults::{Level, Schedule},
    run::{Report, RunConfig, RunNode, build_with_faults},
    sim::Sim,
};

/// When a trial's fault schedule heals. The run ends
/// [`Schedule::AFTER_HEAL`] later.
pub const HEAL: Ms = Ms(15_000);

/// How many commands a trial's scenario has.
pub const COMMANDS: usize = 120;

/// The scenario a trial from `seed` plays: the first [`COMMANDS`] commands
/// of an hour of demo traffic from `seed`, at 30 arrivals and 30 departures
/// an hour. Traffic, a wind change and ticks of airport time, enough to keep
/// the driver busy while the faults happen.
#[must_use]
pub fn short_scenario(seed: u64) -> Scenario {
    let mut scenario = scenario::demo(seed, 1, 30, 30);
    scenario.commands.truncate(COMMANDS);
    scenario
}

/// What fixes one trial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trial {
    /// The seed everything in the run comes from.
    pub seed: u64,
    /// How hard the faults are.
    pub level: Level,
    /// How many replicas the airport has. At least one.
    pub replicas: u32,
}

impl Trial {
    /// The number of replicas a trial has unless told otherwise.
    pub const REPLICAS: u32 = 3;

    /// The trial of `seed` at `level`, with [`Trial::REPLICAS`] replicas.
    #[must_use]
    pub fn new(seed: u64, level: Level) -> Self {
        Self {
            seed,
            level,
            replicas: Self::REPLICAS,
        }
    }

    /// The trial's run, built but not yet played, with its schedule of
    /// faults and one airport's answer for its scenario to judge it by.
    /// Turn tracing on ([`Sim::set_tracing`]) before playing it to keep a
    /// trace, then play it with [`Sim::finish`].
    ///
    /// # Panics
    /// If the trial has no replicas, a bug in the caller.
    #[must_use]
    pub fn build(&self) -> (Sim<RunNode>, Schedule, SameAnswer) {
        let scenario = short_scenario(self.seed);
        let answer = SameAnswer::new(&scenario).expect("the demo airport is valid");
        let config = RunConfig {
            replicas: self.replicas,
            ..RunConfig::default()
        };
        let (sim, schedule) = build_with_faults(self.seed, &scenario, config, self.level, HEAL)
            .expect("the demo airport is valid");
        (sim, schedule, answer)
    }

    /// Play the trial to its end, with tracing off, and report on it.
    ///
    /// # Panics
    /// As [`Trial::build`] does, or if an assertion in the code stops the
    /// run.
    #[must_use]
    pub fn run(&self) -> Report {
        let (mut sim, schedule, answer) = self.build();
        sim.finish(&schedule, &answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_scenario_is_the_start_of_the_demo() {
        let scenario = short_scenario(3);
        assert_eq!(scenario.commands.len(), COMMANDS);
        let demo = scenario::demo(3, 1, 30, 30);
        assert_eq!(scenario.commands[..], demo.commands[..COMMANDS]);
        assert_ne!(short_scenario(4), scenario);
    }

    #[test]
    fn a_trial_passes_and_says_so_the_same_way_twice() {
        let trial = Trial::new(1, Level::Rough);
        let report = trial.run();
        assert!(report.passed(), "{report}");
        assert_eq!(report.seed, 1);
        assert_eq!(report.answered, COMMANDS);
        assert_eq!(trial.run(), report);
    }

    #[test]
    fn a_trial_has_the_replicas_it_asks_for() {
        let trial = Trial {
            replicas: 5,
            ..Trial::new(0, Level::Calm)
        };
        let (sim, schedule, _) = trial.build();
        assert_eq!(sim.replicas().count(), 5);
        assert_eq!(schedule.end(), HEAL + Schedule::AFTER_HEAL);
    }
}
