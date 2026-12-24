//! A scenario is an airport and the full list of commands to feed it.
//! Running one is the whole of a Phase 1 simulation.

use serde::{Deserialize, Serialize};

use crate::command::{Command, Emergency, Output};
use crate::config::{AirportConfig, ConfigError};
use crate::data::MAX_CLOSURE_MS;
use crate::state::{Airport, Snapshot};
use crate::traffic::{TrafficParams, generate};
use crate::{MS_PER_HOUR, Ms, policy};

/// A command and the simulated time at which it is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timed {
    /// When the command is sent.
    pub at_ms: Ms,
    /// The command to send.
    pub command: Command,
}

/// An airport and every command it will receive, in order. Time passes only
/// through the `advance_time` commands in the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scenario {
    /// The airport to build.
    pub airport: AirportConfig,
    /// The commands to apply to it, in order.
    pub commands: Vec<Command>,
}

/// Everything a run produced.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunResult {
    /// Every output, in the order the airport produced them.
    pub outputs: Vec<Output>,
    /// The state before the first command.
    pub start: Snapshot,
    /// The state after the last command.
    pub end: Snapshot,
}

/// Turns timed commands into the list an airport is fed: the commands in
/// time order (ties keep their given order), with an `advance_time` before
/// each new moment and one every `tick_ms` up to `end_ms`.
///
/// # Panics
/// Never, unless the interleaving below is broken (SC1).
#[must_use]
pub fn script(mut timed: Vec<Timed>, tick_ms: Ms, end_ms: Ms) -> Vec<Command> {
    timed.sort_by_key(|t| t.at_ms);
    assert!(
        timed
            .last()
            .is_none_or(|t| t.at_ms < Ms::MAX - tick_ms.max(1)),
        "script: a command at the end of time"
    );
    let sent_at: Vec<Ms> = timed.iter().map(|t| t.at_ms).collect();
    let sent_last = sent_at.last().copied().unwrap_or(0);
    let tick_ms = tick_ms.max(1);
    let mut commands = Vec::new();
    let mut now = 0;
    let mut next_tick = tick_ms;
    let mut advance = |commands: &mut Vec<Command>, to: Ms| {
        while next_tick < to {
            commands.push(Command::AdvanceTime { now_ms: next_tick });
            next_tick += tick_ms;
        }
        if to > now {
            commands.push(Command::AdvanceTime { now_ms: to });
            now = to;
        }
        if next_tick == to {
            next_tick += tick_ms;
        }
    };
    for t in timed {
        advance(&mut commands, t.at_ms);
        commands.push(t.command);
    }
    advance(&mut commands, end_ms);

    // SC1: the clock only moves forward, every command is sent once, and
    // each is sent once the clock reads its own time.
    let mut clock: Option<Ms> = None;
    let mut sent_at = sent_at.into_iter();
    for command in &commands {
        if let Command::AdvanceTime { now_ms } = command {
            assert!(
                clock.is_none_or(|c| *now_ms > c),
                "script: clock not rising"
            );
            clock = Some(*now_ms);
        } else {
            let at_ms = sent_at.next().expect("script: more commands than given");
            assert_eq!(
                at_ms,
                clock.unwrap_or(0),
                "script: command sent at the wrong time"
            );
        }
    }
    assert!(sent_at.next().is_none(), "script: a command was lost");
    assert!(
        clock.is_none_or(|c| c <= end_ms.max(sent_last)),
        "script: the clock ran past the end"
    );
    commands
}

/// Feeds every command of `scenario` to a new airport.
///
/// # Errors
/// Returns an error if the airport configuration is invalid.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
pub fn run(scenario: &Scenario) -> Result<RunResult, ConfigError> {
    let mut airport = Airport::new(scenario.airport.clone())?;
    let start = airport.snapshot();
    assert!(
        start.now_ms == 0 && start.queue.is_empty(),
        "run: a new airport is not at rest"
    );
    let mut outputs = Vec::new();
    for command in &scenario.commands {
        outputs.extend(airport.apply(command));
    }
    let end = airport.snapshot();
    Ok(RunResult {
        outputs,
        start,
        end,
    })
}

/// How often the demonstration scenario advances the clock.
pub const DEMO_TICK_MS: Ms = 5_000;

/// The demonstration: seeded traffic at the demo airport over `hours`
/// hours, interrupted by a little of everything.
///
/// - A westerly wind to begin with, so the two parallel runways are in use.
/// - Maintenance closes runway 09R/27L from 20% to 35% of the way through,
///   or for [`MAX_CLOSURE_MS`] from 20% if that is shorter.
/// - From 50% to 66% a southerly gale puts the parallels out of crosswind
///   limits, leaving only the short crossing runway. Aircraft that need a
///   longer one hold, and divert if it lasts too long for them.
/// - The first arrival due after 80% declares a mayday.
///
/// The run continues for two hours after the last request so the queue can
/// drain.
#[must_use]
pub fn demo(seed: u64, hours: u32, arrivals_per_hour: u32, departures_per_hour: u32) -> Scenario {
    let duration = Ms::from(hours.max(1)) * MS_PER_HOUR;
    let percent = |p: Ms| duration / 100 * p;
    let mut timed = generate(&TrafficParams::new(
        seed,
        duration,
        arrivals_per_hour,
        departures_per_hour,
    ));

    let mayday = timed.iter().find_map(|t| match &t.command {
        Command::RequestLanding {
            flight,
            earliest_ms,
            ..
        } if *earliest_ms >= percent(80) => Some(Timed {
            at_ms: earliest_ms.saturating_sub(5 * 60_000).max(t.at_ms),
            command: Command::DeclareEmergency {
                flight: flight.clone(),
                kind: Emergency::Mayday,
                stops_ms: 0,
            },
        }),
        _ => None,
    });

    timed.extend(policy::wind_schedule(&[
        (0, 270, 10),
        (percent(50), 180, 32),
        (percent(66), 250, 14),
    ]));
    timed.extend(policy::maintenance(
        "09R/27L",
        percent(20),
        percent(15).min(MAX_CLOSURE_MS),
        0,
        duration,
    ));
    timed.extend(mayday);

    Scenario {
        airport: AirportConfig::demo(),
        commands: script(timed, DEMO_TICK_MS, duration + 2 * MS_PER_HOUR),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wind(at_ms: Ms) -> Timed {
        Timed {
            at_ms,
            command: Command::SetWind {
                direction_deg: 0,
                speed_kt: u16::try_from(at_ms).unwrap(),
                gust_kt: None,
            },
        }
    }

    #[test]
    fn script_interleaves_ticks_and_commands() {
        let commands = script(vec![wind(25), wind(0), wind(20), wind(25)], 10, 40);
        let summary: Vec<String> = commands
            .iter()
            .map(|c| match c {
                Command::AdvanceTime { now_ms } => format!("t{now_ms}"),
                Command::SetWind { speed_kt, .. } => format!("w{speed_kt}"),
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(
            summary,
            ["w0", "t10", "t20", "w20", "t25", "w25", "w25", "t30", "t40"]
        );
    }

    fn ticks(commands: &[Command]) -> Vec<String> {
        commands
            .iter()
            .map(|c| match c {
                Command::AdvanceTime { now_ms } => format!("t{now_ms}"),
                Command::SetWind { speed_kt, .. } => format!("w{speed_kt}"),
                Command::GroundStop { .. } => "stop".to_owned(),
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    #[test]
    fn the_last_tick_stops_at_the_end() {
        assert_eq!(ticks(&script(vec![], 10, 25)), ["t10", "t20", "t25"]);
    }

    #[test]
    fn a_zero_tick_is_treated_as_one() {
        assert_eq!(ticks(&script(vec![], 0, 3)), ["t1", "t2", "t3"]);
    }

    #[test]
    fn nothing_in_nothing_out() {
        assert_eq!(script(vec![], 10, 0), []);
    }

    #[test]
    fn a_command_after_the_end_is_still_sent() {
        assert_eq!(
            ticks(&script(vec![wind(50)], 10, 25)),
            ["t10", "t20", "t30", "t40", "t50", "w50"]
        );
    }

    #[test]
    fn commands_at_the_same_moment_keep_their_given_order() {
        // Two different commands, so a sort that swapped them would show.
        let stop = Timed {
            at_ms: 25,
            command: Command::GroundStop {
                reason: crate::Reason::Storm,
                scope: crate::StopScope::All,
            },
        };
        assert_eq!(
            ticks(&script(vec![wind(25), stop.clone()], 10, 30)),
            ["t10", "t20", "t25", "w25", "stop", "t30"]
        );
        assert_eq!(
            ticks(&script(vec![stop, wind(25)], 10, 30)),
            ["t10", "t20", "t25", "stop", "w25", "t30"]
        );
    }

    #[test]
    fn an_empty_scenario_ends_where_it_starts() {
        let result = run(&Scenario {
            airport: AirportConfig::demo(),
            commands: Vec::new(),
        })
        .unwrap();
        assert_eq!(result.start, result.end);
        assert!(result.outputs.is_empty());
    }

    #[test]
    #[ignore = "simulation: run by `just sims`"]
    fn stats_add_up_to_the_outputs() {
        let result = run(&demo(1, 6, 40, 40)).unwrap();
        let (mut arrivals, mut departures) = (0, 0);
        for output in &result.outputs {
            match output {
                Output::Landed { delay_ms, .. } => arrivals += delay_ms,
                Output::Departed { delay_ms, .. } => departures += delay_ms,
                _ => {}
            }
        }
        assert_eq!(result.end.stats.arrival_delay_ms, arrivals);
        assert_eq!(result.end.stats.departure_delay_ms, departures);
    }

    fn maintenance_reopening(scenario: &Scenario) -> Vec<Ms> {
        scenario
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::CloseRunway {
                    reason: crate::Reason::Maintenance,
                    reopens_ms,
                    ..
                } => Some(*reopens_ms),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_short_demo_closes_for_fifteen_percent_of_the_run() {
        let hours = 10;
        let duration = Ms::from(hours) * MS_PER_HOUR;
        assert_eq!(
            maintenance_reopening(&demo(1, hours, 20, 20)),
            [duration / 100 * 35]
        );
    }

    #[test]
    #[ignore = "simulation: run by `just sims`"]
    fn a_long_demo_closes_for_at_most_a_day() {
        let hours = 200;
        let duration = Ms::from(hours) * MS_PER_HOUR;
        let scenario = demo(1, hours, 20, 20);
        assert_eq!(
            maintenance_reopening(&scenario),
            [duration / 100 * 20 + MAX_CLOSURE_MS]
        );
        run(&scenario).unwrap();
    }

    #[test]
    fn a_run_result_survives_json() {
        let result = run(&demo(3, 1, 20, 20)).unwrap();
        let json = serde_json::to_string(&result).unwrap();
        let back: RunResult = serde_json::from_str(&json).unwrap();
        assert_eq!(back, result);
    }

    #[test]
    fn a_scenario_survives_a_round_trip_through_json() {
        let scenario = demo(3, 1, 20, 20);
        let json = serde_json::to_string(&scenario).unwrap();
        let back: Scenario = serde_json::from_str(&json).unwrap();
        assert_eq!(back, scenario);
    }
}
