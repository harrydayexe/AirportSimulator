//! Random-input testing of the airport state machine (design section 8,
//! layer 2). Each seed invents an airport and a jumble of commands, then a
//! checker replays the outputs and looks for a broken rule:
//!
//! - **Separation.** Two aircraft never use a runway closer together than
//!   the tables require for that pair.
//! - **One at a time.** A runway never has two aircraft on it at once.
//! - **Closures respected.** Nothing moves on a closed runway, during an
//!   inspection or during a ground stop.
//! - **Layout respected.** Nothing moves on a runway that is not in use, or
//!   while an aircraft is still on a runway that crosses it.
//! - **Emergencies first.** No ordinary flight takes a slot that delays a
//!   declared emergency on the same runway.
//! - **Nobody moves before they asked**, an ordinary arrival never holds past
//!   its limit, and outputs are never dated after the clock.
//! - **Inspections** follow exactly the mayday landings that need them.
//! - **Totals** in the stats match the outputs.
//! - **No lost flights, no duplicated flights.** Every accepted flight ends
//!   exactly once: landed, departed or diverted.
//!
//! The checker shares the data tables with the airport but none of its
//! logic. A failure prints its seed; rerun with that seed to replay it.
//!
//! The airport's own whole-state scan (`Airport::check_invariants`, A1 to
//! A12) also runs after every command here, because the tests build the
//! crate with the `paranoid` feature.

mod ground_model;

use std::collections::BTreeMap;

use ground_model::GroundModel;

use airport::command::{DivertReason, GoAroundReason, Onward};
use airport::data::{
    AIRCRAFT_TYPES, AircraftType, GO_AROUND_MS, LOW_VISIBILITY_SEPARATION_NM, MAX_ARRIVAL_HOLD_MS,
    MAX_CLOSURE_MS, MAX_DETOUR_M, MAX_FINAL_APPROACH_NM, MAX_GATES, MAX_RUNWAY_LENGTH_M,
    MAX_TIME_MS, METRES_PER_NM, MIN_RADAR_SEPARATION_NM, SIN_E4, WET_EXTRA_OCCUPANCY_MS,
    WET_LENGTH_PERCENT, WakeScheme, aircraft, aircraft_index, approach_separation_nm,
    arrival_occupancy_ms, departure_occupancy_ms, departure_separation_ms,
};
use airport::rng::Rng;
use airport::scenario::{Scenario, Timed, run, script};
use airport::{
    Airport, AirportConfig, Command, Emergency, GroundConfig, MS_PER_HOUR, MS_PER_MINUTE, Ms,
    Output, Reason, RunwayConfig, RunwayMode, RunwayUse, StopScope, Surface, TaxiTable, Visibility,
    policy,
};

const MODES: [RunwayMode; 4] = [
    RunwayMode::Mixed,
    RunwayMode::Landings,
    RunwayMode::TakeOffs,
    RunwayMode::Standby,
];

const SCOPES: [StopScope; 3] = [StopScope::All, StopScope::Arrivals, StopScope::Departures];

const VISIBILITIES: [Visibility; 2] = [Visibility::Good, Visibility::Low];

const SURFACES: [Surface; 2] = [Surface::Dry, Surface::Wet];

const REASONS: [Reason; 5] = [
    Reason::Maintenance,
    Reason::Storm,
    Reason::Curfew,
    Reason::Incident,
    Reason::Other,
];

/// A random value in `0..n`, in whatever integer type the caller needs.
fn below<T: TryFrom<u64>>(rng: &mut Rng, n: u64) -> T
where
    T::Error: std::fmt::Debug,
{
    T::try_from(rng.below(n)).expect("a value below n fits the target type")
}

/// A random position in a list of `len` items.
fn index(rng: &mut Rng, len: usize) -> usize {
    below(rng, len as u64)
}

/// Near parallels at every spacing, so that close, medium and independent
/// pairs all turn up, with now and then a runway across them.
fn near_parallels(rng: &mut Rng) -> AirportConfig {
    let heading = below::<u16>(rng, 180);
    let mut runways = Vec::new();
    let mut y = 0;
    for i in 0..2 + rng.below(3) {
        let mut runway = RunwayConfig::new(
            &format!("P{i}"),
            &format!("Q{i}"),
            heading + below::<u16>(rng, 12),
            2_000 + 500 * below::<u32>(rng, 4),
        )
        .at(below::<i32>(rng, 1_001) - 500, y);
        runway.crosswind_limit_kt = 20 + below::<u16>(rng, 15);
        runways.push(runway);
        y -= 300 + below::<i32>(rng, 1_300);
    }
    if rng.below(3) == 0 {
        runways.push(RunwayConfig::new("X1", "X2", (heading + 90) % 180, 3_000).at(0, y / 2));
    }
    let mut config = AirportConfig::new("Parallels", runways);
    if rng.below(2) == 0 {
        config.ground = Some(GroundConfig::new(&[(0, 1_500)], 1 + below::<u16>(rng, 12)));
    }
    config
}

fn random_airport(rng: &mut Rng) -> AirportConfig {
    let mut config = match rng.below(7) {
        0 => AirportConfig::single_runway(),
        1 => AirportConfig::demo(),
        2 => AirportConfig::demo_with_ground(),
        3 => near_parallels(rng),
        _ => {
            // Up to the most an airport may have, so `reconfigure` searches
            // the largest sets it ever will.
            let count = 1 + rng.below(12);
            let mut runways = Vec::new();
            for i in 0..count {
                let heading = below(rng, 180);
                let mut runway = RunwayConfig::new(
                    &format!("L{i}"),
                    &format!("H{i}"),
                    heading,
                    1_500 + 500 * below::<u32>(rng, 6),
                );
                runway.exit_extra_ms = 5_000 * rng.below(4);
                runway.crosswind_limit_kt = 15 + below::<u16>(rng, 20);
                runways.push(runway);
            }
            let mut config = AirportConfig::new("Random", runways);
            if rng.below(2) == 0 {
                // Laid out on the ground: crossings come from the positions.
                for runway in &mut config.runways {
                    runway.centre_m = Some((position(rng), position(rng)));
                }
                if rng.below(3) != 0 {
                    let terminals: Vec<(i32, i32)> = (0..=rng.below(3))
                        .map(|_| (position(rng), position(rng)))
                        .collect();
                    config.ground = Some(GroundConfig::new(&terminals, 1 + below::<u16>(rng, 12)));
                }
            } else {
                for a in 0..count {
                    for b in a + 1..count {
                        if rng.below(3) == 0 {
                            config.crossings.push((format!("L{a}"), format!("H{b}")));
                        }
                    }
                }
            }
            config
        }
    };
    if let Some(ground) = &mut config.ground {
        ground.turnaround_ms = (1 + rng.below(90)) * MS_PER_MINUTE;
    }
    if rng.below(4) == 0 {
        for runway in &mut config.runways {
            runway.mode = MODES[index(rng, MODES.len())];
        }
    }
    // Now and then a final so long that flying it takes more than the 12
    // minutes of a go-around.
    config.final_approach_nm = if rng.below(8) == 0 {
        13 + below::<u32>(rng, 38)
    } else {
        3 + below::<u32>(rng, 10)
    };
    if rng.below(2) == 0 {
        for runway in &mut config.runways {
            runway.jet_exit_percent = (rng.below(4) != 0).then(|| 50 + below::<u8>(rng, 51));
        }
        if let Some(ground) = &mut config.ground {
            ground.detour_m = below(rng, 2_000);
        }
    }
    config.mayday_inspection_ms = rng.below(20) * MS_PER_MINUTE;
    if rng.below(2) == 0 {
        config.max_mayday_stop_ms = rng.below(30) * MS_PER_MINUTE;
    }
    config.max_arrival_hold_ms = match rng.below(3) {
        0 => None,
        _ => Some((10 + rng.below(60)) * MS_PER_MINUTE),
    };
    if rng.below(2) == 0 {
        settle(rng, &mut config);
    }
    config
}

/// Turns on some of the settings that real airports use.
fn settle(rng: &mut Rng, config: &mut AirportConfig) {
    config.separate_landing_lengths = rng.below(2) == 0;
    config.staggered_approaches = rng.below(2) == 0;
    if rng.below(2) == 0 {
        config.wake = WakeScheme::Recat;
    }
    for _ in 0..rng.below(3) {
        let ty = &AIRCRAFT_TYPES[index(rng, AIRCRAFT_TYPES.len())];
        config.short_field.push(ty.icao.to_owned());
    }
    if rng.below(2) == 0 {
        for runway in &mut config.runways {
            let half = u64::from(runway.length_m / 2) + 1;
            runway.displaced_m = (below(rng, half), below(rng, half));
        }
    }
    let ends = 2 * config.runways.len();
    if let Some(ground) = &mut config.ground
        && rng.below(2) == 0
    {
        let terminals = ground.terminals.len();
        let mut table = |rows: usize, columns: usize| -> Vec<Vec<u32>> {
            (0..rows)
                .map(|_| (0..columns).map(|_| below(rng, 9_000)).collect())
                .collect()
        };
        ground.taxi = Some(TaxiTable {
            to_terminals_m: table(ends, terminals),
            to_ends_m: table(terminals, ends),
            between_ends_m: table(ends, ends),
        });
    }
}

/// A plan for some of the runways of `airport`, now and then for none.
fn random_plan(rng: &mut Rng, airport: &AirportConfig) -> Vec<RunwayUse> {
    if rng.below(5) == 0 {
        return Vec::new();
    }
    let mut plan = Vec::new();
    for runway in &airport.runways {
        if rng.below(3) != 0 {
            let end = [&runway.low, &runway.high][index(rng, 2)].clone();
            let mode = MODES[index(rng, MODES.len())];
            plan.push(RunwayUse { end, mode });
        }
    }
    plan
}

/// Every name a runway answers to, and every terminal's name.
fn names(config: &AirportConfig) -> (Vec<String>, Vec<String>) {
    let runways = config
        .runways
        .iter()
        .flat_map(|r| [r.low.clone(), r.high.clone(), r.name()])
        .collect();
    let terminals = config
        .ground
        .iter()
        .flat_map(|g| g.terminals.iter().map(|t| t.name.clone()))
        .collect();
    (runways, terminals)
}

/// Pushes a valid configuration to its limits: the longest final, runways
/// up to the longest allowed, and everything spread out to the edge of the
/// airport.
fn stretch(rng: &mut Rng, config: &mut AirportConfig) {
    let far = |rng: &mut Rng| below::<i32>(rng, 28_285) - 14_142;
    config.final_approach_nm = MAX_FINAL_APPROACH_NM - below::<u32>(rng, 40);
    for runway in &mut config.runways {
        runway.length_m = MAX_RUNWAY_LENGTH_M - below::<u32>(rng, 3_000);
        if runway.centre_m.is_some() {
            runway.centre_m = Some((far(rng), far(rng)));
        }
        runway.jet_exit_percent = (rng.below(2) == 0).then_some(100);
        runway.displaced_m = (0, runway.length_m / 2);
    }
    if let Some(ground) = &mut config.ground {
        for terminal in &mut ground.terminals {
            terminal.position_m = (far(rng), far(rng));
        }
        ground.detour_m = MAX_DETOUR_M;
    }
    config.validate().unwrap();
}

/// A coordinate within 3 km of the origin.
fn position(rng: &mut Rng) -> i32 {
    below::<i32>(rng, 6_001) - 3_000
}

/// A name the airport has never heard of, now and then empty or very long.
fn unknown_name(rng: &mut Rng) -> String {
    match rng.below(3) {
        0 => String::new(),
        1 => "Z".repeat(1_000),
        _ => "NOBODY".to_owned(),
    }
}

/// One random command that disrupts the airport at `at_ms`, or one it must
/// refuse: a closure, a reopening, wind, a ground stop or its end, or an
/// emergency for one of `flights` (with sometimes a second declaration).
fn disruption(
    rng: &mut Rng,
    airport: &AirportConfig,
    at_ms: Ms,
    flights: &[(String, Ms)],
) -> Vec<Timed> {
    let mut timed = Vec::new();
    let runway = &airport.runways[index(rng, airport.runways.len())];
    let reason = REASONS[index(rng, REASONS.len())];
    let command = match rng.below(13) {
        12 => Command::UseRunways {
            plan: random_plan(rng, airport),
        },
        0 | 1 => Command::CloseRunway {
            runway: runway.low.clone(),
            reason,
            reopens_ms: at_ms + 1 + rng.below(4 * MS_PER_HOUR),
        },
        2 | 3 => Command::OpenRunway {
            runway: runway.name(),
            reason,
        },
        4 | 5 => {
            // Light winds half the time, so planes on approach often see a
            // runway turn round and carry on.
            let limit = if rng.below(2) == 0 { 45 } else { 13 };
            let speed_kt = below(rng, limit);
            Command::SetWind {
                direction_deg: below(rng, 361),
                speed_kt,
                gust_kt: (rng.below(3) == 0).then(|| speed_kt + below::<u16>(rng, 15)),
            }
        }
        6 => Command::GroundStop {
            reason,
            scope: SCOPES[index(rng, SCOPES.len())],
        },
        7 => Command::LiftGroundStop { reason },
        11 if rng.below(2) == 0 => Command::SetConditions {
            visibility: VISIBILITIES[index(rng, VISIBILITIES.len())],
            surface: SURFACES[index(rng, SURFACES.len())],
        },
        10 => Command::SetRunwayMode {
            runway: if rng.below(2) == 0 {
                runway.name()
            } else {
                runway.low.clone()
            },
            mode: MODES[index(rng, MODES.len())],
        },
        9 if airport.ground.is_some() => {
            let terminals = &airport.ground.as_ref().unwrap().terminals;
            Command::SetGates {
                terminal: terminals[index(rng, terminals.len())].name.clone(),
                gates: below(rng, 13),
            }
        }
        8 if !flights.is_empty() => {
            let (flight, filed_ms) = &flights[index(rng, flights.len())];
            let declared_ms = filed_ms + rng.below(40 * MS_PER_MINUTE);
            // Mostly one the airport allows; the longest is a minute over.
            let longest_ms = airport.max_mayday_stop_ms + MS_PER_MINUTE;
            let declare = |rng: &mut Rng| {
                let kind = [Emergency::PanPan, Emergency::Mayday][index(rng, 2)];
                let stops = kind == Emergency::Mayday || rng.below(8) == 0;
                Command::DeclareEmergency {
                    flight: flight.clone(),
                    kind,
                    stops_ms: if stops && rng.below(3) != 0 {
                        rng.below(longest_ms + 1)
                    } else {
                        0
                    },
                }
            };
            timed.push(Timed {
                at_ms: declared_ms,
                command: declare(rng),
            });
            // Sometimes declared again: a repeat, an upgrade or a
            // downgrade.
            if rng.below(3) == 0 {
                timed.push(Timed {
                    at_ms: declared_ms + rng.below(10 * MS_PER_MINUTE),
                    command: declare(rng),
                });
            }
            return timed;
        }
        _ => refusal(rng, airport, at_ms, runway, reason),
    };
    timed.push(Timed { at_ms, command });
    timed
}

/// One random command the airport must refuse.
fn refusal(
    rng: &mut Rng,
    airport: &AirportConfig,
    at_ms: Ms,
    runway: &RunwayConfig,
    reason: Reason,
) -> Command {
    match rng.below(10) {
        9 => Command::UseRunways {
            plan: [
                runway.low.clone(),
                match rng.below(3) {
                    0 => runway.high.clone(),
                    1 => runway.name(),
                    _ => unknown_name(rng),
                },
            ]
            .into_iter()
            .map(|end| RunwayUse {
                end,
                mode: MODES[index(rng, MODES.len())],
            })
            .collect(),
        },
        0 => Command::RequestLanding {
            flight: format!("X{}", rng.below(1_000)),
            aircraft: unknown_name(rng),
            earliest_ms: at_ms,
            onward: None,
            hold_ms: None,
        },
        4 => Command::RequestLanding {
            flight: format!("X{}", rng.below(1_000)),
            aircraft: "A320".to_owned(),
            earliest_ms: at_ms,
            onward: None,
            hold_ms: Some(MAX_ARRIVAL_HOLD_MS + 1 + rng.below(MS_PER_HOUR)),
        },
        1 => Command::DeclareEmergency {
            flight: unknown_name(rng),
            kind: Emergency::Mayday,
            stops_ms: 0,
        },
        // An onward flight with no gates, its arrival's own identifier,
        // or a time too far ahead.
        7 => {
            let flight = format!("X{}", rng.below(1_000));
            let same = airport.ground.is_some() && rng.below(2) == 0;
            Command::RequestLanding {
                flight: flight.clone(),
                aircraft: "A320".to_owned(),
                earliest_ms: at_ms,
                onward: Some(Onward {
                    flight: if same { flight } else { format!("{flight}b") },
                    earliest_ms: if same {
                        at_ms
                    } else {
                        MAX_TIME_MS - rng.below(MS_PER_HOUR)
                    },
                }),
                hold_ms: None,
            }
        }
        2 => Command::CloseRunway {
            runway: unknown_name(rng),
            reason,
            reopens_ms: at_ms + 1,
        },
        6 => Command::SetGates {
            terminal: if rng.below(2) == 0 {
                unknown_name(rng)
            } else {
                "T1".to_owned()
            },
            gates: 201 + below::<u16>(rng, u64::from(u16::MAX - 201)),
        },
        5 => Command::CloseRunway {
            runway: runway.high.clone(),
            reason,
            reopens_ms: if rng.below(2) == 0 {
                at_ms - rng.below(at_ms + 1)
            } else {
                at_ms + MAX_CLOSURE_MS + 1 + rng.below(MS_PER_HOUR)
            },
        },
        3 => Command::OpenRunway {
            runway: unknown_name(rng),
            reason,
        },
        8 => Command::SetRunwayMode {
            runway: unknown_name(rng),
            mode: RunwayMode::Landings,
        },
        _ if rng.below(2) == 0 => Command::SetWind {
            direction_deg: 361 + below::<u16>(rng, u64::from(u16::MAX - 361)),
            speed_kt: below(rng, 45),
            gust_kt: None,
        },
        _ => {
            let speed_kt = 1 + below::<u16>(rng, 44);
            Command::SetWind {
                direction_deg: below(rng, 361),
                speed_kt,
                gust_kt: Some(below(rng, u64::from(speed_kt))),
            }
        }
    }
}

fn random_scenario(seed: u64) -> Scenario {
    let (airport, timed, (clear_ms, end_ms), mut rng) = random_timed(seed);
    let tick_ms = [1_000, 5_000, 30_000, 4 * MS_PER_MINUTE][index(&mut rng, 4)];
    let mut commands = script(timed, tick_ms, end_ms);

    // `script` only ever moves time forward. Drop in a few clocks that go
    // backwards, which the airport must ignore.
    for _ in 0..rng.below(5) {
        let at = index(&mut rng, commands.len() + 1);
        let now_ms = rng.below(clear_ms);
        commands.insert(at, Command::AdvanceTime { now_ms });
    }

    Scenario { airport, commands }
}

/// Once the faults have cleared at `clear_ms`, every flight must finish:
/// lift every restriction, calm the wind and let the queue drain.
fn clearing(timed: &mut Vec<Timed>, airport: &AirportConfig, clear_ms: Ms) {
    for reason in REASONS {
        timed.push(Timed {
            at_ms: clear_ms,
            command: Command::LiftGroundStop { reason },
        });
        for runway in &airport.runways {
            timed.push(Timed {
                at_ms: clear_ms,
                command: Command::OpenRunway {
                    runway: runway.name(),
                    reason,
                },
            });
        }
    }
    timed.push(Timed {
        at_ms: clear_ms,
        command: Command::UseRunways { plan: Vec::new() },
    });
    timed.push(Timed {
        at_ms: clear_ms,
        command: Command::SetWind {
            direction_deg: 0,
            speed_kt: 0,
            gust_kt: None,
        },
    });
    timed.push(Timed {
        at_ms: clear_ms,
        command: Command::SetConditions {
            visibility: Visibility::Good,
            surface: Surface::Dry,
        },
    });
}

/// A random airport, the commands to send it and when, when every
/// disruption is undone and when the run ends, with the generator ready for
/// any further choices.
fn random_timed(seed: u64) -> (AirportConfig, Vec<Timed>, (Ms, Ms), Rng) {
    let mut rng = Rng::new(seed);
    let airport = random_airport(&mut rng);
    let duration = (1 + rng.below(6)) * MS_PER_HOUR;
    let mut timed = Vec::new();
    let mut flights = Vec::new();

    for i in 0..rng.below(400) {
        let flight = format!("F{i}");
        let aircraft = AIRCRAFT_TYPES[index(&mut rng, AIRCRAFT_TYPES.len())]
            .icao
            .to_owned();
        let earliest_ms = rng.below(duration);
        let at_ms = earliest_ms.saturating_sub(rng.below(30 * MS_PER_MINUTE));
        let command = if rng.below(2) == 0 {
            // At an airport with gates, half the arrivals leave again as an
            // onward flight, which may ask to go before the arrival can.
            let onward = (airport.ground.is_some() && rng.below(2) == 0).then(|| Onward {
                flight: format!("F{i}b"),
                earliest_ms: earliest_ms.saturating_sub(30 * MS_PER_MINUTE)
                    + rng.below(3 * MS_PER_HOUR),
            });
            // Now and then a plane with little fuel to spare, or plenty.
            let hold_ms = (rng.below(3) == 0).then(|| rng.below(90) * MS_PER_MINUTE);
            Command::RequestLanding {
                flight: flight.clone(),
                aircraft,
                earliest_ms,
                onward,
                hold_ms,
            }
        } else {
            Command::RequestDeparture {
                flight: flight.clone(),
                aircraft,
                earliest_ms,
            }
        };
        // Now and then the same request is sent twice.
        if rng.below(20) == 0 {
            timed.push(Timed {
                at_ms: at_ms + rng.below(MS_PER_MINUTE),
                command: command.clone(),
            });
        }
        timed.push(Timed { at_ms, command });
        flights.push((flight, at_ms));
    }

    for _ in 0..rng.below(40) {
        let at_ms = rng.below(duration);
        timed.extend(disruption(&mut rng, &airport, at_ms, &flights));
    }

    // The schedule generators from `policy`, now and then.
    if rng.below(4) == 0 {
        let start = rng.below(24) * MS_PER_HOUR;
        let end = rng.below(24) * MS_PER_HOUR;
        timed.extend(policy::curfew(start, end, duration));
    }
    if rng.below(4) == 0 {
        let runway = &airport.runways[index(&mut rng, airport.runways.len())];
        let length = (1 + rng.below(60)) * MS_PER_MINUTE;
        let every = length + rng.below(2 * MS_PER_HOUR);
        timed.extend(policy::maintenance(
            &runway.name(),
            rng.below(duration),
            length,
            every,
            duration,
        ));
    }

    let clear_ms = duration + 40 * MS_PER_MINUTE;
    clearing(&mut timed, &airport, clear_ms);
    // With gates, the line for them drains at the rate they turn round.
    let mut drain_ms = 30 * MS_PER_HOUR;
    if let Some(ground) = &airport.ground {
        let gates: u64 = ground.terminals.iter().map(|t| u64::from(t.gates)).sum();
        drain_ms += flights.len() as u64 * ground.turnaround_ms / gates;
        for terminal in &ground.terminals {
            timed.push(Timed {
                at_ms: clear_ms,
                command: Command::SetGates {
                    terminal: terminal.name.clone(),
                    gates: terminal.gates,
                },
            });
        }
    }

    (airport, timed, (clear_ms, clear_ms + drain_ms), rng)
}

#[derive(Clone, Copy)]
struct Moved {
    landing: bool,
    at_ms: Ms,
    vacated_ms: Ms,
    ty: &'static AircraftType,
    /// Whether the flight had declared no emergency.
    ordinary: bool,
    /// Position of the command that produced the movement.
    step: usize,
    /// For a landing, the position of the command that started its approach.
    approach_step: Option<usize>,
}

#[derive(Default)]
struct RunwayRecord {
    /// Every movement on the runway, in order.
    history: Vec<Moved>,
    /// When the runway last became usable, or `None` while it is closed.
    open_since: Option<Ms>,
    /// Why the runway is closed, and when each closure ends.
    closures: BTreeMap<Reason, Ms>,
    inspection_until: Ms,
}

impl RunwayRecord {
    fn last(movements: &[Moved], landing: bool) -> Option<Moved> {
        movements
            .iter()
            .rev()
            .find(|m| m.landing == landing)
            .copied()
    }
}

struct FlightRecord {
    landing: bool,
    ty: &'static AircraftType,
    /// The clock when the request was accepted.
    filed_ms: Ms,
    /// The runway end, start and promised landing time of its approach,
    /// while it is on one.
    approach: Option<(String, Ms, Ms, usize)>,
    /// Whether it was already on approach when it first declared.
    declared_on_approach: bool,
    /// When it last went around, if it has.
    went_around_ms: Option<Ms>,
    /// The earliest the flight may move: the time it asked for, or the
    /// time it asked if that was later. For an onward flight not yet pushed
    /// back, the earliest it may push back.
    ready_ms: Ms,
    /// When its delay starts counting.
    due_ms: Ms,
    /// For an arrival, how long past `ready_ms` it can hold: its own, or
    /// the airport's limit.
    hold_ms: Option<Ms>,
    /// For an arrival, the flight it leaves as.
    onward: Option<String>,
    /// For an onward flight, the arrival it leaves as.
    onward_of: Option<String>,
    /// The clock and the step when it first declared an emergency.
    declared: Option<(Ms, usize)>,
    /// The most serious emergency it has declared.
    emergency: Option<Emergency>,
    /// How long it stands on the runway if it lands.
    stops_ms: Ms,
    ended: u32,
}

/// What sets the time between two arrivals now, beside their types.
#[derive(Clone, Copy)]
struct Spacing {
    final_nm: u64,
    min_nm: u32,
    wake: WakeScheme,
    /// Whether two close or medium parallels need only half the usual gap
    /// between them.
    staggered: bool,
}

impl Spacing {
    fn now(config: &AirportConfig, visibility: Visibility) -> Self {
        Self {
            final_nm: u64::from(config.final_approach_nm),
            min_nm: min_nm(visibility),
            wake: config.wake,
            staggered: config.staggered_approaches && visibility == Visibility::Good,
        }
    }
}

/// Required time between two arrivals, worked out from the tables without
/// using the airport's own code.
fn arrival_gap(leader: &AircraftType, follower: &AircraftType, spacing: Spacing) -> Ms {
    let final_nm = spacing.final_nm;
    let sep = u64::from(approach_separation_nm(
        spacing.wake,
        leader.wake,
        follower.wake,
        spacing.min_nm,
    ));
    let vl = u64::from(leader.approach_speed_kt);
    let vf = u64::from(follower.approach_speed_kt);
    // Milliseconds for `nm` at `kt`, as an exact fraction over `kt`.
    let ms = |nm: u64| nm * MS_PER_HOUR;
    if vf >= vl {
        ms(sep).div_ceil(vf)
    } else {
        // Must hold when the leader is at the start of the final approach:
        // follower's time for (final + sep) minus leader's time for final.
        let follower_scaled = ms(final_nm + sep) * vl;
        let leader_scaled = ms(final_nm) * vf;
        (follower_scaled - leader_scaled).div_ceil(vl * vf)
    }
}

/// Time to fly the final approach at the type's approach speed, worked out
/// without the airport's own code.
/// How long a plane that goes around takes to be back: 12 minutes, or its
/// whole final approach again if that is longer.
fn fly_round(ty: &AircraftType, final_nm: u64) -> Ms {
    GO_AROUND_MS.max(approach_time(ty, final_nm))
}

fn approach_time(ty: &AircraftType, final_nm: u64) -> Ms {
    (final_nm * MS_PER_HOUR).div_ceil(u64::from(ty.approach_speed_kt))
}

/// Minimum time from `leader` using a runway to the next movement there,
/// with landings `spacing` apart. The leader keeps the runway until it
/// vacates it, whatever the surface is now.
fn gap_after(leader: &Moved, landing: bool, ty: &AircraftType, spacing: Spacing) -> Ms {
    let occupancy = leader.vacated_ms - leader.at_ms;
    let separation = match (leader.landing, landing) {
        (true, true) => arrival_gap(leader.ty, ty, spacing),
        (false, false) => departure_separation_ms(leader.ty.wake, ty.wake),
        _ => 0,
    };
    occupancy.max(separation)
}

/// How two runways affect each other, worked out without the airport's
/// own code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rel {
    Crossing,
    Close,
    Medium,
    Independent,
}

fn sin_e4(deg: u16) -> i64 {
    let d = usize::from(deg % 360);
    let s = |i: usize| i64::from(SIN_E4[i]);
    match d {
        0..=90 => s(d),
        91..=180 => s(180 - d),
        181..=270 => -s(d - 180),
        _ => -s(360 - d),
    }
}

/// Whether two runway headings are within 15 degrees, whichever way round.
fn near_parallel(a: u16, b: u16) -> bool {
    let apart = (a % 180).abs_diff(b % 180);
    apart.min(180 - apart) <= 15
}

/// The ends in use in calm air with nothing closed: the low end of each
/// runway, except that one within 15 degrees of an earlier listed runway
/// faces the way the first of those does.
fn calm_ends(config: &AirportConfig) -> Vec<String> {
    let mut facing: Vec<u16> = Vec::new();
    for runway in &config.runways {
        let leader = facing
            .iter()
            .zip(&config.runways)
            .find(|(_, earlier)| near_parallel(earlier.heading_deg, runway.heading_deg))
            .map(|(&f, _)| f);
        let low = runway.heading_deg % 360;
        let turned = leader.is_some_and(|f| {
            let apart = (low + 360 - f) % 360;
            apart.min(360 - apart) > 90
        });
        facing.push(if turned { (low + 180) % 360 } else { low });
    }
    config
        .runways
        .iter()
        .zip(&facing)
        .map(|(r, &f)| {
            if f == r.heading_deg % 360 {
                r.low.clone()
            } else {
                r.high.clone()
            }
        })
        .collect()
}

/// For each runway, the bit mask of the runways it crosses: those named in
/// `crossings`, or with positions, those whose centrelines meet, from
/// threshold to threshold (half a length either side of the centre,
/// rounded towards the centre).
fn crossing_masks(config: &AirportConfig) -> Vec<u16> {
    let runways = &config.runways;
    let mut masks = vec![0u16; runways.len()];
    let mut join = |a: usize, b: usize| {
        masks[a] |= 1 << b;
        masks[b] |= 1 << a;
    };
    for (x, y) in &config.crossings {
        join(
            config.runway_index(x).unwrap(),
            config.runway_index(y).unwrap(),
        );
    }
    let ends = |r: &RunwayConfig| {
        let (cx, cy) = r.centre_m.map(|(x, y)| (i64::from(x), i64::from(y)))?;
        let length = i64::from(r.length_m);
        let hx = sin_e4(r.heading_deg) * length / 20_000;
        let hy = sin_e4(r.heading_deg + 90) * length / 20_000;
        Some(((cx - hx, cy - hy), (cx + hx, cy + hy)))
    };
    for a in 0..runways.len() {
        for b in a + 1..runways.len() {
            if let (Some(p), Some(q)) = (ends(&runways[a]), ends(&runways[b]))
                && meet(p, q)
            {
                join(a, b);
            }
        }
    }
    masks
}

type Seg = ((i64, i64), (i64, i64));

/// Whether two segments share a point, touching included.
fn meet((p1, p2): Seg, (q1, q2): Seg) -> bool {
    let side = |a: (i64, i64), b: (i64, i64), c: (i64, i64)| {
        let v = i128::from(b.0 - a.0) * i128::from(c.1 - a.1)
            - i128::from(b.1 - a.1) * i128::from(c.0 - a.0);
        v.signum()
    };
    let on = |a: (i64, i64), b: (i64, i64), c: (i64, i64)| {
        side(a, b, c) == 0
            && c.0 >= a.0.min(b.0)
            && c.0 <= a.0.max(b.0)
            && c.1 >= a.1.min(b.1)
            && c.1 <= a.1.max(b.1)
    };
    let (d1, d2) = (side(q1, q2, p1), side(q1, q2, p2));
    let (d3, d4) = (side(p1, p2, q1), side(p1, p2, q2));
    (d1 * d2 < 0 && d3 * d4 < 0)
        || on(q1, q2, p1)
        || on(q1, q2, p2)
        || on(p1, p2, q1)
        || on(p1, p2, q2)
}

/// Distance in metres from `point` to the centreline of `runway`.
fn off_centreline(point: (i32, i32), runway: &RunwayConfig) -> i64 {
    let (cx, cy) = runway.centre_m.unwrap();
    let dx = i64::from(cx) - i64::from(point.0);
    let dy = i64::from(cy) - i64::from(point.1);
    let (ux, uy) = (sin_e4(runway.heading_deg), sin_e4(runway.heading_deg + 90));
    (dx * uy - dy * ux).abs() / 10_000
}

/// The relation of every pair of runways, `rel[a][b]`.
fn relations(config: &AirportConfig, crossing: &[u16]) -> Vec<Vec<Rel>> {
    let runways = &config.runways;
    (0..runways.len())
        .map(|a| {
            (0..runways.len())
                .map(|b| {
                    let (ra, rb) = (&runways[a], &runways[b]);
                    let apart = (ra.heading_deg % 180).abs_diff(rb.heading_deg % 180);
                    let parallel = apart.min(180 - apart) <= 15;
                    if a == b || crossing[a] & (1 << b) != 0 {
                        Rel::Crossing
                    } else if !parallel || ra.centre_m.is_none() {
                        Rel::Independent
                    } else {
                        let spacing = off_centreline(ra.centre_m.unwrap(), rb)
                            .min(off_centreline(rb.centre_m.unwrap(), ra));
                        match spacing {
                            0..760 => Rel::Close,
                            760..1_035 => Rel::Medium,
                            _ => Rel::Independent,
                        }
                    }
                })
                .collect()
        })
        .collect()
}

/// Minimum time from `leader` on one runway to a movement on another
/// related by `rel`. A crossing runway is free once the leader has vacated
/// its own; its inspections are checked apart.
fn related_gap(rel: Rel, leader: &Moved, landing: bool, ty: &AircraftType, spacing: Spacing) -> Ms {
    match (rel, leader.landing, landing) {
        (Rel::Crossing, ..) => leader.vacated_ms - leader.at_ms,
        (Rel::Close | Rel::Medium, true, true) => {
            let gap = arrival_gap(leader.ty, ty, spacing);
            if spacing.staggered {
                gap.div_ceil(2)
            } else {
                gap
            }
        }
        (Rel::Close, false, false) => departure_separation_ms(leader.ty.wake, ty.wake),
        (Rel::Close, false, true) => (2 * MS_PER_HOUR).div_ceil(u64::from(ty.approach_speed_kt)),
        _ => 0,
    }
}

/// AL12: the least distance between landings in `visibility`.
fn min_nm(visibility: Visibility) -> u32 {
    match visibility {
        Visibility::Good => MIN_RADAR_SEPARATION_NM,
        Visibility::Low => LOW_VISIBILITY_SEPARATION_NM,
    }
}

/// AL12: whether the runway end called `end` is long enough for `ty` to land
/// on, or to take off from, on `surface`: 15% more when wet, rounded up to
/// the metre. A landing loses what lies before a displaced threshold.
fn long_enough(
    config: &AirportConfig,
    end: &str,
    ty: &AircraftType,
    landing: bool,
    surface: Surface,
) -> bool {
    let runway = &config.runways[config.runway_index(end).unwrap()];
    let dry = if landing && config.separate_landing_lengths {
        ty.landing_m
    } else {
        ty.runway_m
    };
    let needs = match surface {
        Surface::Dry => dry,
        Surface::Wet => (dry * WET_LENGTH_PERCENT).div_ceil(100),
    };
    let lost = if landing { displaced(runway, end) } else { 0 };
    needs + lost <= runway.length_m || config.short_field.iter().any(|t| t == ty.icao)
}

/// How far in from the end called `end` landings on `runway` start.
fn displaced(runway: &RunwayConfig, end: &str) -> u32 {
    if runway.high == end {
        runway.displaced_m.1
    } else {
        runway.displaced_m.0
    }
}

/// Whether a flight may land on, or take off from, a runway used for `mode`:
/// an emergency always may, unless the runway is on standby.
fn admits(mode: RunwayMode, landing: bool, emergency: bool) -> bool {
    match mode {
        RunwayMode::Standby => false,
        mode => emergency || mode.allows(landing),
    }
}

/// `ends` as they stood before a plan was sent, had each runway in it been
/// using the end it gives.
fn as_planned(config: &AirportConfig, ends: &[String], plan: &[RunwayUse]) -> Vec<String> {
    ends.iter()
        .map(|end| {
            let r = config.runway_index(end);
            plan.iter()
                .find(|u| config.runway_index(&u.end) == r)
                .map_or_else(|| end.clone(), |u| u.end.clone())
        })
        .collect()
}

/// The tailwind, in knots times 10 000, on a runway end facing
/// `heading_deg` in `wind`, at the gust speed if there is one.
fn tailwind_e4(
    (direction_deg, speed_kt, gust_kt): (u16, u16, Option<u16>),
    heading_deg: u16,
) -> i64 {
    let off = (direction_deg + 360 - heading_deg % 360) % 360;
    -i64::from(gust_kt.unwrap_or(speed_kt)) * sin_e4(off + 90)
}

/// AL9: the ends in use after a step, given the wind and the ends in use
/// before it. A runway with no near-parallel runway listed before it, or in
/// a runway plan, uses an end with at most 5 kt behind it, and turns round
/// only once the end it used had more; any other faces the way the first
/// such runway does. No runway in use has a crosswind, gusts included, over
/// its limit.
fn check_ends(
    config: &AirportConfig,
    planned: &[bool],
    wind: (u16, u16, Option<u16>),
    before: &[String],
    after: &[String],
) -> Result<(), String> {
    let heading = |end: &str| {
        let r = config.runway_index(end).unwrap();
        let runway = &config.runways[r];
        (
            r,
            runway.heading_deg + if runway.high == end { 180 } else { 0 },
        )
    };
    let end_of = |ends: &[String], r: usize| {
        ends.iter()
            .find(|end| config.runway_index(end) == Some(r))
            .map(|end| heading(end).1)
    };
    for end in after {
        let (r, facing) = heading(end);
        let runway = &config.runways[r];
        let off = (wind.0 + 360 - facing % 360) % 360;
        let crosswind = (i64::from(wind.2.unwrap_or(wind.1)) * sin_e4(off)).abs();
        if crosswind > i64::from(runway.crosswind_limit_kt) * 10_000 {
            return Err(format!("{end} in use with too much crosswind"));
        }
        let leader = (0..r).find(|&l| {
            let apart = (config.runways[l].heading_deg % 180).abs_diff(runway.heading_deg % 180);
            !planned[r] && apart.min(180 - apart) <= 15
        });
        if let Some(l) = leader {
            if let Some(leader_facing) = end_of(after, l) {
                let apart = (facing + 360 - leader_facing % 360) % 360;
                if apart.min(360 - apart) > 90 {
                    return Err(format!("{end} faces away from runway {l}"));
                }
            }
        } else {
            if tailwind_e4(wind, facing) > 50_000 {
                return Err(format!("{end} in use with a tailwind"));
            }
            if let Some(old) = end_of(before, r)
                && old != facing
                && tailwind_e4(wind, old) <= 50_000
            {
                return Err(format!("{end} turned round with little tailwind"));
            }
        }
    }
    Ok(())
}

/// AL10: whether ordinary landings, and take-offs, may go under `stops`.
fn free_to_go(stops_in_force: &BTreeMap<Reason, StopScope>) -> (bool, bool) {
    let arrivals = !stops_in_force
        .values()
        .any(|s| matches!(s, StopScope::All | StopScope::Arrivals));
    let departures = !stops_in_force
        .values()
        .any(|s| matches!(s, StopScope::All | StopScope::Departures));
    (arrivals, departures)
}

/// Every command a scenario sent, with the outputs it produced.
type Steps<'a> = [(&'a Command, Vec<Output>)];

/// Checks every rule over `steps`. With `complete` false the run was cut
/// short, so flights may still be waiting.
#[expect(
    clippy::too_many_lines,
    reason = "one pass over the outputs checks every rule; splitting it scatters the shared state"
)]
fn check(seed: u64, config: &AirportConfig, steps: &Steps, end: &Airport, complete: bool) {
    config.validate().unwrap();
    let rel = relations(config, &crossing_masks(config));
    let final_nm = u64::from(config.final_approach_nm);
    let fail = |what: &str, detail: &dyn std::fmt::Debug| -> ! {
        panic!("seed {seed}: {what}: {detail:?}");
    };

    let mut runways: Vec<RunwayRecord> = config
        .runways
        .iter()
        .map(|_| RunwayRecord {
            open_since: Some(0),
            ..RunwayRecord::default()
        })
        .collect();
    let mut active = calm_ends(config);
    // Direction, speed and gust, as last reported.
    let mut wind: (u16, u16, Option<u16>) = (0, 0, None);
    let mut ground = GroundModel::new(config);
    let mut runway_modes: Vec<RunwayMode> = config.runways.iter().map(|r| r.mode).collect();
    // Which runways were given their end by the last plan.
    let mut planned = vec![false; config.runways.len()];
    // AL12: the conditions as last reported.
    let mut visibility = Visibility::Good;
    let mut surface = Surface::Dry;
    // AL10: the stops in force, and when landings and take-offs were last
    // free to go again.
    let mut stops_in_force: BTreeMap<Reason, StopScope> = BTreeMap::new();
    let mut arrivals_clear_since: Ms = 0;
    let mut departures_clear_since: Ms = 0;
    let mut flights: BTreeMap<&str, FlightRecord> = BTreeMap::new();
    let mut clock: Ms = 0;
    // The last step that changed which runways may be used, or how.
    let mut last_disruption: Option<usize> = None;
    let mut rejected = 0u64;
    let mut diverted = 0u64;
    let mut cancelled = 0u64;
    let (mut arrival_delay, mut departure_delay) = (0, 0);

    for (step, (command, outputs)) in steps.iter().enumerate() {
        let clock_before = clock;
        let mut active_before = active.clone();
        let refused = outputs.iter().any(|o| matches!(o, Output::Rejected { .. }));
        if let Command::UseRunways { plan } = command
            && !refused
        {
            active_before = as_planned(config, &active, plan);
            for (r, runway) in config.runways.iter().enumerate() {
                planned[r] = plan.iter().any(|u| runway.is_named(&u.end));
            }
        }
        if let Command::AdvanceTime { now_ms } = command
            && !refused
        {
            clock = clock.max(*now_ms);
        }
        // A mayday landing's inspection must come straight after it, and so
        // must the cancellation of a diverted arrival's onward flight.
        let mut pending_inspection: Option<(usize, Ms, Ms)> = None;
        let mut pending_cancel: Option<(String, String, Ms)> = None;
        // AL11: a plane that goes around and cannot be back before its
        // holding time runs out must declare a pan-pan straight after.
        let mut pending_pan: Option<(String, Ms)> = None;

        for output in outputs {
            let mut low_fuel = false;
            if let Some((expected, went_ms)) = pending_pan.take() {
                match output {
                    Output::EmergencyDeclared {
                        flight,
                        at_ms,
                        kind: Emergency::PanPan,
                    } if *flight == expected && *at_ms == went_ms => low_fuel = true,
                    _ => fail("short of fuel after going around, but no pan-pan", output),
                }
            }
            if let Some((arrival, onward, diverted_ms)) = pending_cancel.take() {
                match output {
                    Output::Cancelled { flight, at_ms }
                        if *flight == onward && *at_ms == diverted_ms =>
                    {
                        let record = flights.get_mut(flight.as_str()).unwrap();
                        record.ended += 1;
                        cancelled += 1;
                        if let Some(model) = &mut ground
                            && let Err(why) = model.cancelled(&arrival, flight)
                        {
                            fail(&why, output);
                        }
                        continue;
                    }
                    _ => fail("a diverted arrival's onward flight not cancelled", output),
                }
            }
            if let Some(expected) = pending_inspection.take() {
                match output {
                    Output::RunwayInspection {
                        runway,
                        from_ms,
                        until_ms,
                    } if (config.runway_index(runway).unwrap(), *from_ms, *until_ms)
                        == expected =>
                    {
                        continue;
                    }
                    _ => fail("mayday landing without its inspection", output),
                }
            }

            // Outputs are not from the future.
            let at_ms = match output {
                Output::RunwayInspection { .. } => None,
                Output::Accepted { at_ms, .. }
                | Output::Rejected { at_ms, .. }
                | Output::Landed { at_ms, .. }
                | Output::Departed { at_ms, .. }
                | Output::Diverted { at_ms, .. }
                | Output::ApproachStarted { at_ms, .. }
                | Output::WentAround { at_ms, .. }
                | Output::EmergencyDeclared { at_ms, .. }
                | Output::RunwayClosed { at_ms, .. }
                | Output::RunwayOpened { at_ms, .. }
                | Output::ActiveRunways { at_ms, .. }
                | Output::WindChanged { at_ms, .. }
                | Output::ConditionsChanged { at_ms, .. }
                | Output::GroundStopStarted { at_ms, .. }
                | Output::GroundStopLifted { at_ms, .. }
                | Output::GateAssigned { at_ms, .. }
                | Output::Parked { at_ms, .. }
                | Output::WaitingForGate { at_ms, .. }
                | Output::LeftGate { at_ms, .. }
                | Output::PushedBack { at_ms, .. }
                | Output::Rerouted { at_ms, .. }
                | Output::Cancelled { at_ms, .. }
                | Output::RunwayModeChanged { at_ms, .. }
                | Output::GatesChanged { at_ms, .. } => Some(*at_ms),
            };
            if at_ms.is_some_and(|t| t > clock) {
                fail("output dated after the clock", output);
            }

            match output {
                Output::Accepted { flight, .. } => {
                    let mut hold_ms = None;
                    let (landing, earliest_ms, code, onward, onward_of) = match command {
                        Command::RequestLanding {
                            flight: asked,
                            earliest_ms,
                            aircraft,
                            onward,
                            hold_ms: own,
                        } if asked == flight => {
                            hold_ms = own.or(config.max_arrival_hold_ms);
                            (
                                true,
                                *earliest_ms,
                                aircraft,
                                onward.as_ref().map(|o| o.flight.clone()),
                                None,
                            )
                        }
                        Command::RequestLanding {
                            flight: arrival,
                            aircraft,
                            onward: Some(onward),
                            ..
                        } if onward.flight == *flight => (
                            false,
                            onward.earliest_ms,
                            aircraft,
                            None,
                            Some(arrival.clone()),
                        ),
                        Command::RequestDeparture {
                            earliest_ms,
                            aircraft,
                            ..
                        } => (false, *earliest_ms, aircraft, None, None),
                        _ => fail("accepted something that is not a request", output),
                    };
                    let ty = aircraft(aircraft_index(code).unwrap());
                    let ready_ms = if onward_of.is_some() {
                        earliest_ms
                    } else {
                        earliest_ms.max(clock)
                    };
                    if let (Some(arrival), Some(model)) = (&onward_of, &mut ground) {
                        if !flights.contains_key(arrival.as_str()) {
                            fail("an onward flight accepted before its arrival", output);
                        }
                        model.accepted_onward(arrival, flight, earliest_ms, ty);
                    } else if onward_of.is_some() {
                        fail("an onward flight at an airport without gates", output);
                    }
                    let record = FlightRecord {
                        landing,
                        ty,
                        filed_ms: clock,
                        approach: None,
                        declared_on_approach: false,
                        went_around_ms: None,
                        ready_ms,
                        due_ms: ready_ms,
                        hold_ms,
                        onward,
                        onward_of: onward_of.clone(),
                        declared: None,
                        emergency: None,
                        stops_ms: 0,
                        ended: 0,
                    };
                    if !landing
                        && onward_of.is_none()
                        && let Some(model) = &mut ground
                    {
                        model.accepted_departure(flight, record.ty, record.ready_ms);
                    }
                    if flights.insert(flight, record).is_some() {
                        fail("flight accepted twice", output);
                    }
                }
                Output::GateAssigned { .. }
                | Output::Parked { .. }
                | Output::WaitingForGate { .. }
                | Output::LeftGate { .. }
                | Output::GatesChanged { .. }
                | Output::PushedBack { .. }
                | Output::Rerouted { .. } => {
                    let Some(model) = &mut ground else {
                        fail("ground output at an airport without gates", output)
                    };
                    if let Err(why) = model.output(output, command, &active) {
                        fail(&why, output);
                    }
                    if let Output::PushedBack {
                        flight,
                        ready_ms,
                        at_ms,
                        ..
                    } = output
                    {
                        // A departure's delay counts from when it reaches
                        // its runway, or for an onward flight, from when it
                        // would have had it pushed back as early as it asked.
                        let record = flights.get_mut(flight.as_str()).unwrap();
                        record.due_ms = if record.onward_of.is_some() {
                            record.ready_ms + (ready_ms - at_ms)
                        } else {
                            *ready_ms
                        };
                        record.ready_ms = *ready_ms;
                    }
                }
                Output::Rejected { .. } => rejected += 1,
                Output::EmergencyDeclared {
                    flight,
                    kind,
                    at_ms,
                } => {
                    if ground.as_ref().is_some_and(|m| m.at_stand(flight)) {
                        fail("emergency for a flight still at its stand", output);
                    }
                    if let Some(model) = &mut ground {
                        model.declared(flight);
                    }
                    let asked = match command {
                        Command::DeclareEmergency {
                            flight: f,
                            kind: k,
                            stops_ms,
                        } if f == flight && k == kind => Some(*stops_ms),
                        _ => None,
                    };
                    if asked.is_none() && !low_fuel {
                        fail("an emergency nobody declared", output);
                    }
                    let allowed_ms = match kind {
                        Emergency::Mayday => config.max_mayday_stop_ms,
                        Emergency::PanPan => 0,
                    };
                    if asked.is_some_and(|ms| ms > allowed_ms) {
                        fail("a stop the airport does not allow", output);
                    }
                    let Some(record) = flights.get_mut(flight.as_str()) else {
                        fail("emergency for an unknown flight", output)
                    };
                    if record.ended != 0 {
                        fail("emergency after the flight ended", output);
                    }
                    if record.emergency.is_some_and(|e| *kind <= e) {
                        fail("emergency repeated or downgraded", output);
                    }
                    record.emergency = Some(*kind);
                    record.stops_ms = asked.unwrap_or(0);
                    if record.declared.is_none() {
                        record.declared = Some((*at_ms, step));
                        record.declared_on_approach = record.approach.is_some();
                    }
                }
                Output::ApproachStarted {
                    flight,
                    runway,
                    at_ms,
                    lands_ms,
                } => {
                    let Some(record) = flights.get_mut(flight.as_str()) else {
                        fail("unknown flight on approach", output)
                    };
                    if !record.landing || record.ended != 0 || record.approach.is_some() {
                        fail("approach by a flight that cannot start one", output);
                    }
                    let arrivals_stopped = !free_to_go(&stops_in_force).0;
                    if !active.contains(runway) || arrivals_stopped && record.emergency.is_none() {
                        fail("approach to a runway not in use", output);
                    }
                    let r = config.runway_index(runway).unwrap();
                    if !long_enough(config, runway, record.ty, true, surface) {
                        fail("approach to a runway too short for it", output);
                    }
                    if !admits(runway_modes[r], true, record.emergency.is_some()) {
                        fail("an approach to a runway not taking such landings", output);
                    }
                    if *at_ms < clock_before || *lands_ms < record.ready_ms {
                        fail("approach started in the past or lands too early", output);
                    }
                    if record
                        .went_around_ms
                        .is_some_and(|t| *lands_ms < t + fly_round(record.ty, final_nm))
                    {
                        fail("lands before it could fly round", output);
                    }
                    // Full length, unless the flight gave less notice than
                    // an approach takes and is starting it as it files.
                    let full = approach_time(record.ty, final_nm);
                    let length = lands_ms - at_ms;
                    if length != full && !(length < full && *at_ms == record.filed_ms) {
                        fail("approach of the wrong length", &(output, full));
                    }
                    record.approach = Some((runway.clone(), *at_ms, *lands_ms, step));
                }
                Output::WentAround {
                    flight,
                    runway,
                    at_ms,
                    reason,
                } => {
                    let Some(record) = flights.get_mut(flight.as_str()) else {
                        fail("unknown flight went around", output)
                    };
                    let Some((end, ..)) = record.approach.take() else {
                        fail("went around from no approach", output)
                    };
                    if end != *runway || *at_ms < clock_before {
                        fail("went around from another runway, or in the past", output);
                    }
                    record.went_around_ms = Some(*at_ms);
                    let ordinary = record.emergency.is_none();
                    let r = config.runway_index(runway).unwrap();
                    let emergency_waiting = flights
                        .values()
                        .any(|f| f.emergency.is_some() && f.ended == 0);
                    let why = match reason {
                        GoAroundReason::RunwayClosed => runways[r].open_since.is_none(),
                        GoAroundReason::RunwayChanged => {
                            last_disruption == Some(step) && runways[r].open_since.is_some()
                        }
                        GoAroundReason::Stopped => ordinary && !free_to_go(&stops_in_force).0,
                        GoAroundReason::Emergency => emergency_waiting,
                        GoAroundReason::Inspection => {
                            matches!(command, Command::DeclareEmergency { .. })
                        }
                        GoAroundReason::Conditions => {
                            last_disruption == Some(step)
                                && matches!(command, Command::SetConditions { .. })
                        }
                    };
                    if !why {
                        fail("went around for no such reason", output);
                    }
                    let record = &flights[flight.as_str()];
                    if ordinary
                        && record.hold_ms.is_some_and(|hold| {
                            at_ms + fly_round(record.ty, final_nm) > record.ready_ms + hold
                        })
                    {
                        pending_pan = Some((flight.clone(), *at_ms));
                    }
                }
                Output::Diverted {
                    flight,
                    reason,
                    at_ms,
                    delay_ms,
                } => {
                    diverted += 1;
                    let Some(record) = flights.get_mut(flight.as_str()) else {
                        fail("unknown flight diverted", output)
                    };
                    if *delay_ms != at_ms.saturating_sub(record.due_ms) {
                        fail("diverted with the wrong delay", output);
                    }
                    record.ended += 1;
                    pending_cancel = record.onward.clone().map(|o| (flight.clone(), o, *at_ms));
                    if !record.landing {
                        fail("a departure diverted", output);
                    }
                    if *at_ms < clock_before {
                        fail("diverted in the past", output);
                    }
                    let approach = record.approach.take();
                    match reason {
                        DivertReason::HoldLimit => {
                            let Some(hold) = record.hold_ms else {
                                fail("diverted with no hold limit", output)
                            };
                            if approach.is_some() {
                                fail("diverted at the hold limit while on approach", output);
                            }
                            if record.emergency.is_some() {
                                fail("an emergency diverted at the hold limit", output);
                            }
                            if *at_ms != record.ready_ms + hold {
                                fail("diverted at the wrong time", output);
                            }
                        }
                        DivertReason::NoRunway => {
                            if approach.is_none() && *at_ms < record.ready_ms {
                                fail("diverted before it asked to land", output);
                            }
                            let ty = record.ty;
                            if let Some(end) = active.iter().find(|end| {
                                let r = config.runway_index(end).unwrap();
                                runways[r].open_since.is_some()
                                    && long_enough(config, end, ty, true, surface)
                                    && runway_modes[r] != RunwayMode::Standby
                            }) {
                                fail("diverted with a runway to use", &(output, end));
                            }
                        }
                    }
                }
                Output::RunwayClosed {
                    runway,
                    at_ms,
                    reason,
                    reopens_ms,
                } => {
                    let r = config.runway_index(runway).unwrap();
                    if *reopens_ms <= *at_ms || *reopens_ms > at_ms + MAX_CLOSURE_MS {
                        fail("closed until a time out of range", output);
                    }
                    runways[r].closures.insert(*reason, *reopens_ms);
                    runways[r].open_since = None;
                    last_disruption = Some(step);
                }
                Output::RunwayOpened {
                    runway,
                    at_ms,
                    reason,
                    open,
                } => {
                    let r = config.runway_index(runway).unwrap();
                    let Some(reopens_ms) = runways[r].closures.remove(reason) else {
                        fail("opened for a reason it was not closed for", output)
                    };
                    let asked = matches!(
                        command,
                        Command::OpenRunway { reason: asked, .. } if asked == reason
                    );
                    if !asked && *at_ms != reopens_ms {
                        fail("reopened at the wrong time", &(output, reopens_ms));
                    }
                    if *open != runways[r].closures.is_empty() {
                        fail("open while closed for another reason", output);
                    }
                    if *open {
                        runways[r].open_since = Some(*at_ms);
                    }
                    last_disruption = Some(step);
                }
                Output::RunwayInspection { .. } => {
                    fail("inspection with no mayday landing", output);
                }
                Output::Cancelled { .. } => fail("cancelled with no diversion", output),
                Output::ActiveRunways { runways, .. } => {
                    active.clone_from(runways);
                    last_disruption = Some(step);
                }
                Output::GroundStopStarted {
                    at_ms,
                    reason,
                    scope,
                } => {
                    let asked = matches!(
                        command,
                        Command::GroundStop { reason: r, scope: s } if r == reason && s == scope
                    );
                    if !asked || stops_in_force.insert(*reason, *scope) == Some(*scope) {
                        fail("ground stop started without being asked", output);
                    }
                    let (arrivals, departures) = free_to_go(&stops_in_force);
                    if arrivals {
                        arrivals_clear_since = arrivals_clear_since.max(*at_ms);
                    }
                    if departures {
                        departures_clear_since = departures_clear_since.max(*at_ms);
                    }
                    if let Some(model) = &mut ground {
                        model.departures_stopped = !departures;
                    }
                    last_disruption = Some(step);
                }
                Output::GroundStopLifted {
                    at_ms,
                    reason,
                    clear,
                } => {
                    let (arrivals_before, departures_before) = free_to_go(&stops_in_force);
                    if stops_in_force.remove(reason).is_none()
                        || *clear != stops_in_force.is_empty()
                    {
                        fail("lifted a stop not in force, or wrongly clear", output);
                    }
                    let (arrivals, departures) = free_to_go(&stops_in_force);
                    if arrivals && !arrivals_before {
                        arrivals_clear_since = *at_ms;
                    }
                    if departures && !departures_before {
                        departures_clear_since = *at_ms;
                    }
                    if let Some(model) = &mut ground {
                        model.departures_stopped = !departures;
                    }
                    last_disruption = Some(step);
                }
                Output::WindChanged {
                    direction_deg,
                    speed_kt,
                    gust_kt,
                    ..
                } => {
                    if !matches!(command, Command::SetWind { .. })
                        || gust_kt.is_some_and(|gust| gust < *speed_kt)
                        || *direction_deg >= 360
                    {
                        fail("wind changed wrongly", output);
                    }
                    wind = (*direction_deg, *speed_kt, *gust_kt);
                    last_disruption = Some(step);
                }
                Output::ConditionsChanged {
                    visibility: now_seen,
                    surface: now_wet,
                    ..
                } => {
                    let asked = matches!(
                        command,
                        Command::SetConditions { visibility: v, surface: s }
                            if v == now_seen && s == now_wet
                    );
                    if !asked || (visibility, surface) == (*now_seen, *now_wet) {
                        fail("conditions changed without being asked", output);
                    }
                    visibility = *now_seen;
                    surface = *now_wet;
                    if let Some(model) = &mut ground {
                        model.wet = surface == Surface::Wet;
                    }
                    last_disruption = Some(step);
                }
                Output::RunwayModeChanged { runway, mode, .. } => {
                    let r = config.runway_index(runway).unwrap();
                    let asked = match command {
                        Command::SetRunwayMode {
                            runway: name,
                            mode: m,
                        } => config.runway_index(name) == Some(r) && m == mode,
                        Command::UseRunways { plan } => {
                            let job = plan.iter().find(|u| config.runways[r].is_named(&u.end));
                            *mode
                                == match job {
                                    Some(job) => job.mode,
                                    None if plan.is_empty() => RunwayMode::Mixed,
                                    None => RunwayMode::Standby,
                                }
                        }
                        _ => false,
                    };
                    if !asked || runway_modes[r] == *mode {
                        fail("mode changed without being asked", output);
                    }
                    runway_modes[r] = *mode;
                    if let Some(model) = &mut ground {
                        model.set_mode(r, *mode);
                    }
                    last_disruption = Some(step);
                }
                Output::Landed {
                    flight,
                    aircraft: code,
                    runway,
                    at_ms,
                    vacated_ms,
                    delay_ms,
                    emergency,
                    ..
                }
                | Output::Departed {
                    flight,
                    aircraft: code,
                    runway,
                    at_ms,
                    vacated_ms,
                    delay_ms,
                    emergency,
                } => {
                    let landing = matches!(output, Output::Landed { .. });
                    let ty = aircraft(aircraft_index(code).unwrap());
                    let r = config.runway_index(runway).unwrap();
                    let movement = Moved {
                        landing,
                        at_ms: *at_ms,
                        vacated_ms: *vacated_ms,
                        ty,
                        ordinary: emergency.is_none(),
                        step,
                        approach_step: None,
                    };
                    let taxied_ready = ground.as_ref().and_then(|m| m.ready(flight));
                    if let Some(model) = &mut ground {
                        if landing {
                            model.landed(flight, ty, runway, *vacated_ms);
                        } else if let Err(why) = model.departed(flight, runway, *at_ms) {
                            fail(&why, output);
                        }
                    }

                    let other_end_busy = flights.iter().any(|(id, f)| {
                        id != flight
                            && f.approach.as_ref().is_some_and(|(end, ..)| {
                                end != runway && config.runway_index(end) == Some(r)
                            })
                    });
                    let Some(flight_record) = flights.get_mut(flight.as_str()) else {
                        fail("unknown flight moved", output)
                    };
                    flight_record.ended += 1;
                    if flight_record.landing != landing {
                        fail("moved the wrong way", output);
                    }
                    // Every landing follows its own approach, to the same
                    // runway end and at the promised time.
                    let approach = flight_record.approach.take();
                    let movement = Moved {
                        approach_step: approach.as_ref().map(|a| a.3),
                        ..movement
                    };
                    if landing {
                        match &approach {
                            Some((end, _, lands_ms, _)) if end == runway && lands_ms == at_ms => {}
                            _ => fail("landed without its approach", &(output, approach)),
                        }
                    }
                    if *emergency != flight_record.emergency {
                        fail("wrong emergency reported", output);
                    }
                    // Nobody moves before they asked, and the delay is
                    // measured from then.
                    let ready_ms = flight_record.ready_ms;
                    let stops_ms = flight_record.stops_ms;
                    if *at_ms < ready_ms || *delay_ms != at_ms - flight_record.due_ms {
                        fail("moved before it was ready, or wrong delay", output);
                    }
                    if *at_ms < clock_before {
                        fail("movement decided in the past", output);
                    }
                    // Hold limit.
                    if landing
                        && emergency.is_none()
                        && flight_record.hold_ms.is_some_and(|hold| *delay_ms > hold)
                    {
                        fail("held past the limit", output);
                    }
                    if landing {
                        arrival_delay += delay_ms;
                    } else {
                        departure_delay += delay_ms;
                    }

                    if !long_enough(config, runway, ty, landing, surface) {
                        fail("runway too short", output);
                    }
                    if !landing && !admits(runway_modes[r], false, emergency.is_some()) {
                        fail("a take-off from a runway not taking such ones", output);
                    }
                    // Closures respected.
                    let (arrivals_free, departures_free) = free_to_go(&stops_in_force);
                    let held = if landing {
                        emergency.is_none() && (!arrivals_free || *at_ms < arrivals_clear_since)
                    } else {
                        !departures_free || *at_ms < departures_clear_since
                    };
                    if held {
                        fail("moved during a ground stop", output);
                    }
                    match runways[r].open_since {
                        Some(since) if *at_ms >= since => {}
                        _ => fail("moved on a closed runway", output),
                    }
                    if *at_ms < runways[r].inspection_until {
                        fail("moved during an inspection", output);
                    }
                    // Layout respected: a landing may finish on the end its
                    // runway has turned away from, but nothing uses the end
                    // in use while a plane is on approach to the other.
                    let runway_in_use =
                        active.iter().any(|end| config.runway_index(end) == Some(r));
                    if !(active.contains(runway) || landing && runway_in_use) {
                        fail("moved on a runway not in use", output);
                    }
                    if other_end_busy && active.contains(runway) {
                        fail(
                            "moved while a plane is on approach to the other end",
                            output,
                        );
                    }
                    // Runways that affect each other: every recent pair of
                    // movements is far enough apart in time, in whichever
                    // order they went. At one instant either order will do.
                    for (c, other) in runways.iter().enumerate() {
                        let relation = rel[r][c];
                        if c == r || relation == Rel::Independent {
                            continue;
                        }
                        if relation == Rel::Crossing && *at_ms < other.inspection_until {
                            fail("moved during an inspection of a crossing runway", output);
                        }
                        for m in other
                            .history
                            .iter()
                            .rev()
                            .take_while(|m| m.at_ms + MS_PER_HOUR > *at_ms)
                        {
                            let after = related_gap(
                                relation,
                                m,
                                landing,
                                ty,
                                Spacing::now(config, visibility),
                            );
                            let before = related_gap(
                                relation,
                                &movement,
                                m.landing,
                                m.ty,
                                Spacing::now(config, visibility),
                            );
                            let apart = match m.at_ms.cmp(at_ms) {
                                std::cmp::Ordering::Less => *at_ms >= m.at_ms + after,
                                std::cmp::Ordering::Greater => m.at_ms >= at_ms + before,
                                std::cmp::Ordering::Equal => after == 0 || before == 0,
                            };
                            if !apart {
                                fail(
                                    &format!("too close to a movement on a {relation:?} runway"),
                                    &(output, m.at_ms),
                                );
                            }
                        }
                    }
                    // One at a time, and separation.
                    let record = &runways[r];
                    for last in [
                        RunwayRecord::last(&record.history, true),
                        RunwayRecord::last(&record.history, false),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        if *at_ms < last.vacated_ms {
                            fail("two aircraft on one runway", output);
                        }
                    }
                    if landing {
                        let wet = if surface == Surface::Wet {
                            WET_EXTRA_OCCUPANCY_MS
                        } else {
                            0
                        };
                        let occupancy = rolling_ms(&config.runways[r], runway, ty)
                            + config.runways[r].exit_extra_ms
                            + wet
                            + stops_ms;
                        if !matches!(output, Output::Landed { stopped_ms, .. } if *stopped_ms == stops_ms)
                        {
                            fail("stood on the runway for the wrong time", output);
                        }
                        if *vacated_ms != at_ms + occupancy {
                            fail("wrong arrival occupancy", output);
                        }
                        if let Some(leader) = RunwayRecord::last(&record.history, true)
                            && *at_ms
                                < leader.at_ms
                                    + arrival_gap(leader.ty, ty, Spacing::now(config, visibility))
                        {
                            fail("arrivals too close", output);
                        }
                    } else {
                        if *vacated_ms != at_ms + departure_occupancy_ms(ty.wake) {
                            fail("wrong departure occupancy", output);
                        }
                        if let Some(leader) = RunwayRecord::last(&record.history, false)
                            && *at_ms
                                < leader.at_ms + departure_separation_ms(leader.ty.wake, ty.wake)
                        {
                            fail("departures too close", output);
                        }
                    }

                    // Emergencies first. If the movement just before this
                    // emergency, on its runway or one related to it, was an
                    // ordinary flight that went after the emergency was
                    // declared, and was not already on approach then, no
                    // such flight may have delayed it:
                    // the emergency must go no later than it could have
                    // without that flight. Only checked when nothing else
                    // about the runways changed in between, so that the
                    // bound below is all that could have held it back.
                    let suspect = |m: &Moved, declared_step: usize| {
                        m.ordinary
                            && m.step > declared_step
                            && m.approach_step.is_none_or(|s| s > declared_step)
                    };
                    if !movement.ordinary
                        && !flight_record.declared_on_approach
                        && let Some((declared_ms, declared_step)) = flight_record.declared
                        && last_disruption.is_none_or(|d| d < declared_step)
                        && (0..runways.len()).any(|c| {
                            (c == r || rel[r][c] != Rel::Independent)
                                && runways[c]
                                    .history
                                    .iter()
                                    .rev()
                                    .find(|m| m.at_ms <= *at_ms)
                                    .is_some_and(|m| suspect(m, declared_step))
                        })
                    {
                        // A landing must also fly its approach from when it
                        // could first start it, unless it gave short notice.
                        let flying = match &approach {
                            Some((_, start, lands_ms, _))
                                if landing && lands_ms - start == approach_time(ty, final_nm) =>
                            {
                                lands_ms - start
                            }
                            _ => 0,
                        };
                        let back_ms = flight_record
                            .went_around_ms
                            .map_or(0, |t| t + fly_round(ty, final_nm));
                        let own = &runways[r];
                        let mut earliest = ready_ms
                            .max(back_ms)
                            .max(taxied_ready.unwrap_or(0))
                            .max(declared_ms + flying)
                            .max(if landing { 0 } else { departures_clear_since })
                            .max(own.open_since.unwrap_or(0) + flying)
                            .max(own.inspection_until);
                        // Every movement that could have held it back, except
                        // the ordinary ones decided after it declared.
                        let innocent = |m: &&Moved| !suspect(m, declared_step);
                        for landed in [true, false] {
                            if let Some(leader) = own
                                .history
                                .iter()
                                .rev()
                                .filter(innocent)
                                .find(|m| m.landing == landed)
                            {
                                earliest = earliest.max(
                                    leader.at_ms
                                        + gap_after(
                                            leader,
                                            landing,
                                            ty,
                                            Spacing::now(config, visibility),
                                        ),
                                );
                            }
                        }
                        for (c, other) in runways.iter().enumerate() {
                            let relation = rel[r][c];
                            if c == r || relation == Rel::Independent {
                                continue;
                            }
                            if relation == Rel::Crossing {
                                earliest = earliest.max(other.inspection_until);
                            }
                            for m in other
                                .history
                                .iter()
                                .rev()
                                .take_while(|m| m.at_ms + MS_PER_HOUR > *at_ms)
                                .filter(innocent)
                                .filter(|m| m.at_ms <= *at_ms)
                            {
                                earliest = earliest.max(
                                    m.at_ms
                                        + related_gap(
                                            relation,
                                            m,
                                            landing,
                                            ty,
                                            Spacing::now(config, visibility),
                                        ),
                                );
                            }
                        }
                        if *at_ms > earliest {
                            fail(
                                "an ordinary flight delayed an emergency",
                                &(output, earliest),
                            );
                        }
                    }

                    let record = &mut runways[r];
                    record.history.push(movement);
                    // A mayday landing shuts the runway for inspection.
                    if landing
                        && *emergency == Some(Emergency::Mayday)
                        && config.mayday_inspection_ms > 0
                    {
                        let until = vacated_ms + config.mayday_inspection_ms;
                        record.inspection_until = record.inspection_until.max(until);
                        pending_inspection = Some((r, *vacated_ms, until));
                    }
                }
            }
        }
        if pending_inspection.is_some() || pending_cancel.is_some() || pending_pan.is_some() {
            fail(
                "mayday landing without its inspection, or a lost cancellation",
                command,
            );
        }
        if let Some(model) = &mut ground
            && let Err(why) = model.end_of_step(clock, &active)
        {
            fail(&why, command);
        }
        if let Err(why) = check_ends(config, &planned, wind, &active_before, &active) {
            fail(&why, command);
        }
        if let Command::UseRunways { plan } = command
            && !refused
        {
            let kept = config.runways.iter().zip(&runway_modes).all(|(r, mode)| {
                let job = plan.iter().find(|u| r.is_named(&u.end));
                match job {
                    Some(job) => job.mode == *mode,
                    None if plan.is_empty() => *mode == RunwayMode::Mixed,
                    None => *mode == RunwayMode::Standby,
                }
            });
            if !kept {
                fail("a plan not carried out", &(command, &runway_modes));
            }
        }
        // A closure ends while its reopening time is still ahead.
        for record in &runways {
            if record.closures.values().any(|&t| t <= clock) {
                fail("closure outlived its reopening time", &record.closures);
            }
        }
    }

    // Totals, at whatever point the run stopped.
    let stats = end.stats();
    let count = |landing: bool| -> u64 {
        runways
            .iter()
            .flat_map(|r| &r.history)
            .filter(|m| m.landing == landing)
            .count() as u64
    };
    assert_eq!(stats.landed, count(true), "seed {seed}: landed");
    assert_eq!(stats.departed, count(false), "seed {seed}: departed");
    assert_eq!(
        stats.arrival_delay_ms, arrival_delay,
        "seed {seed}: arrival delay"
    );
    assert_eq!(
        stats.departure_delay_ms, departure_delay,
        "seed {seed}: departure delay"
    );
    assert_eq!(stats.rejected, rejected, "seed {seed}: rejected");
    assert_eq!(stats.diverted, diverted, "seed {seed}: diverted");
    assert_eq!(stats.cancelled, cancelled, "seed {seed}: cancelled");
    assert_eq!(
        stats.accepted,
        flights.len() as u64,
        "seed {seed}: accepted"
    );

    // No duplicated flights, and once the run is complete, no lost ones.
    for (flight, record) in &flights {
        let ended = record.ended;
        if ended > 1 || (complete && ended != 1) {
            fail("flight did not end exactly once", &(flight, ended));
        }
    }
    if complete {
        if end.queue_len() != 0 || end.approach_count() != 0 {
            fail("flights left in the queue", &end.snapshot().queue);
        }
        if ground.as_ref().is_some_and(|m| !m.is_empty()) {
            fail("planes left on the ground", &end.snapshot().ground);
        }
        assert_eq!(
            stats.accepted,
            stats.landed + stats.departed + stats.diverted + stats.cancelled,
            "seed {seed}"
        );
    }
}

/// Runs `commands` and returns each with its outputs. A refusal must change
/// nothing but the count of refusals: the state after it equals the state
/// before plus one other refusal.
fn run_steps<'a>(
    airport: &mut Airport,
    commands: &'a [Command],
) -> Vec<(&'a Command, Vec<Output>)> {
    let refuse = Command::SetWind {
        direction_deg: 361,
        speed_kt: 0,
        gust_kt: None,
    };
    commands
        .iter()
        .map(|command| {
            // Cloning before every tick would be slow, and a tick is only
            // refused past the time cap, which the scenarios never reach.
            let before = (!matches!(command, Command::AdvanceTime { .. })).then(|| airport.clone());
            let outputs = airport.apply(command);
            if let Some(mut before) = before
                && matches!(outputs[..], [Output::Rejected { .. }])
            {
                before.apply(&refuse);
                assert!(
                    before == *airport,
                    "{command:?} was refused but changed the state"
                );
            }
            (command, outputs)
        })
        .collect()
}

fn run_and_check(seed: u64) {
    let scenario = random_scenario(seed);
    let mut airport = Airport::new(scenario.airport.clone()).unwrap();
    let steps = run_steps(&mut airport, &scenario.commands);
    check(seed, &scenario.airport, &steps, &airport, true);

    // Run it twice: the same commands give the same outputs and state.
    let outputs: Vec<Output> = steps.into_iter().flat_map(|(_, o)| o).collect();
    let again = run(&scenario).unwrap();
    assert_eq!(again.outputs, outputs, "seed {seed}");
    assert_eq!(again.end, airport.snapshot(), "seed {seed}");
}

/// How long a landing takes to roll to its exit on a dry runway: the time
/// for its wake class or, for a jet with a jet exit, the time to cover the
/// distance from where it touches down at the mean of its approach speed and
/// 15 m/s, if longer.
fn rolling_ms(runway: &RunwayConfig, end: &str, ty: &AircraftType) -> Ms {
    let usual = arrival_occupancy_ms(ty.wake);
    let Some(percent) = runway.jet_exit_percent.filter(|_| ty.jet) else {
        return usual;
    };
    let metres = u64::from(runway.length_m * u32::from(percent) / 100 - displaced(runway, end));
    let metres_an_hour = u64::from(ty.approach_speed_kt) * METRES_PER_NM + 15 * 3_600;
    usual.max((metres * 2 * MS_PER_HOUR).div_ceil(metres_an_hour))
}

/// The seeds to try: `AIRPORT_SEEDS=first..last` if set, otherwise `0..100`.
fn seeds() -> std::ops::Range<u64> {
    seeds_or(0..100)
}

/// The seeds to try: `AIRPORT_SEEDS=first..last` if set, otherwise `default`.
#[expect(
    clippy::disallowed_methods,
    reason = "the seed range is test configuration, not simulation input"
)]
fn seeds_or(default: std::ops::Range<u64>) -> std::ops::Range<u64> {
    let range = std::env::var("AIRPORT_SEEDS").ok().and_then(|v| {
        let (a, b) = v.split_once("..")?;
        Some(a.parse().ok()?..b.parse().ok()?)
    });
    range.unwrap_or(default)
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn no_rule_is_broken_by_random_commands() {
    // Set AIRPORT_SEEDS=first..last to try other seeds, e.g. 500..5000.
    for seed in seeds() {
        run_and_check(seed);
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn no_rule_is_broken_at_any_point_in_a_run() {
    // The drain at the end could hide a rule that is broken only for a
    // while. Every rule but "no lost flights" holds at any cut, so stop
    // each run at a random point and check there.
    for seed in seeds() {
        let scenario = random_scenario(seed);
        let cut = index(&mut Rng::new(seed ^ 0xC07), scenario.commands.len() + 1);
        let mut airport = Airport::new(scenario.airport.clone()).unwrap();
        let steps = run_steps(&mut airport, &scenario.commands[..cut]);
        airport.check_invariants();
        check(seed, &scenario.airport, &steps, &airport, false);
    }
}

/// A random run with a storm of disruptions on top: every kind of
/// disruptive command, many times over, while the flights are due. The
/// run's own clearing step then undoes them all.
fn storm(seed: u64) -> Scenario {
    let (airport, mut timed, (clear_ms, end_ms), mut rng) = random_timed(seed);
    let flights: Vec<(String, Ms)> = timed
        .iter()
        .filter_map(|t| match &t.command {
            Command::RequestLanding { flight, .. } | Command::RequestDeparture { flight, .. } => {
                Some((flight.clone(), t.at_ms))
            }
            _ => None,
        })
        .collect();
    for _ in 0..200 {
        let at_ms = rng.below(clear_ms);
        timed.extend(disruption(&mut rng, &airport, at_ms, &flights));
    }
    timed.retain(|t| t.at_ms <= clear_ms);
    let tick_ms = [1_000, 30_000, 4 * MS_PER_MINUTE][index(&mut rng, 3)];
    Scenario {
        commands: script(timed, tick_ms, end_ms),
        airport,
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_airport_recovers_from_any_storm() {
    // Once every disruption is undone, every flight finishes and nothing is
    // left waiting: not in the queue and not on approach.
    for seed in seeds() {
        let scenario = storm(seed);
        let mut airport = Airport::new(scenario.airport.clone()).unwrap();
        let steps = run_steps(&mut airport, &scenario.commands);
        check(seed, &scenario.airport, &steps, &airport, true);
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_demo_breaks_no_rule() {
    for seed in 0..5 {
        let scenario = airport::scenario::demo(seed, 6, 45, 45);
        let mut airport = Airport::new(scenario.airport.clone()).unwrap();
        let steps = run_steps(&mut airport, &scenario.commands);
        check(seed, &scenario.airport, &steps, &airport, true);
    }
}

#[test]
fn time_in_a_script_only_moves_forward() {
    // Before the backward clocks are dropped in, as `script` builds it.
    for seed in seeds() {
        let mut rng = Rng::new(seed);
        let timed: Vec<Timed> = (0..50)
            .map(|_| Timed {
                at_ms: rng.below(10 * MS_PER_HOUR),
                command: Command::GroundStop {
                    scope: StopScope::All,
                    reason: Reason::Other,
                },
            })
            .collect();
        let mut sent: Vec<Ms> = timed.iter().map(|t| t.at_ms).collect();
        sent.sort_unstable();
        let tick_ms = 1 + rng.below(MS_PER_HOUR);
        let commands = script(timed, tick_ms, 12 * MS_PER_HOUR);
        let mut clock: Option<Ms> = None;
        let mut sent = sent.into_iter();
        for command in &commands {
            match command {
                Command::AdvanceTime { now_ms } => {
                    assert!(clock.is_none_or(|c| *now_ms > c), "seed {seed}");
                    clock = Some(*now_ms);
                }
                _ => assert_eq!(Some(clock.unwrap_or(0)), sent.next(), "seed {seed}"),
            }
        }
        assert_eq!(sent.next(), None, "seed {seed}");
    }
}

/// A random value anywhere in `u64`, biased towards the edges.
fn extreme(rng: &mut Rng) -> Ms {
    match rng.below(6) {
        0 => 0,
        1 => u64::MAX,
        2 => u64::MAX - rng.below(1_000),
        3 => MAX_TIME_MS - 1 + rng.below(3),
        4 => rng.below(10 * MS_PER_HOUR),
        _ => rng.next_u64(),
    }
}

/// A name that may or may not be one the airport knows.
fn some_name(rng: &mut Rng, known: &[String]) -> String {
    if known.is_empty() || rng.below(3) == 0 {
        unknown_name(rng)
    } else {
        known[index(rng, known.len())].clone()
    }
}

/// An emergency for a flight that may not exist, with any stop at all.
fn any_emergency(rng: &mut Rng, flights: &[String]) -> Command {
    Command::DeclareEmergency {
        flight: some_name(rng, flights),
        kind: [Emergency::PanPan, Emergency::Mayday][index(rng, 2)],
        stops_ms: extreme(rng),
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn no_command_can_crash_the_airport() {
    for seed in seeds() {
        let mut rng = Rng::new(seed);
        let mut config = random_airport(&mut rng);
        if rng.below(2) == 0 {
            stretch(&mut rng, &mut config);
        }
        let (runway_names, terminal_names) = names(&config);
        let codes: Vec<String> = AIRCRAFT_TYPES.iter().map(|t| t.icao.to_owned()).collect();
        let mut airport = Airport::new(config).unwrap();
        let mut flights: Vec<String> = Vec::new();
        for _ in 0..300 {
            let reason = REASONS[index(&mut rng, REASONS.len())];
            let command = match rng.below(9) {
                0 | 1 => {
                    let flight = some_name(&mut rng, &flights);
                    let flight = if flight == "NOBODY" {
                        format!("F{}", flights.len())
                    } else {
                        flight
                    };
                    flights.push(flight.clone());
                    let aircraft = some_name(&mut rng, &codes);
                    let earliest_ms = extreme(&mut rng);
                    if rng.below(2) == 0 {
                        let onward = (rng.below(3) == 0).then(|| Onward {
                            flight: some_name(&mut rng, &flights),
                            earliest_ms: extreme(&mut rng),
                        });
                        Command::RequestLanding {
                            flight,
                            aircraft,
                            earliest_ms,
                            onward,
                            hold_ms: (rng.below(2) == 0).then(|| extreme(&mut rng)),
                        }
                    } else {
                        Command::RequestDeparture {
                            flight,
                            aircraft,
                            earliest_ms,
                        }
                    }
                }
                2 => Command::AdvanceTime {
                    now_ms: extreme(&mut rng),
                },
                3 => any_emergency(&mut rng, &flights),
                4 => Command::CloseRunway {
                    runway: some_name(&mut rng, &runway_names),
                    reason,
                    reopens_ms: extreme(&mut rng),
                },
                5 => Command::OpenRunway {
                    runway: some_name(&mut rng, &runway_names),
                    reason,
                },
                6 => Command::SetWind {
                    direction_deg: below(&mut rng, u64::from(u16::MAX) + 1),
                    speed_kt: below(&mut rng, u64::from(u16::MAX) + 1),
                    gust_kt: (rng.below(2) == 0).then(|| below(&mut rng, u64::from(u16::MAX) + 1)),
                },
                7 if rng.below(2) == 0 => Command::SetRunwayMode {
                    runway: some_name(&mut rng, &runway_names),
                    mode: MODES[index(&mut rng, MODES.len())],
                },
                7 if rng.below(2) == 0 => Command::SetGates {
                    terminal: some_name(&mut rng, &terminal_names),
                    gates: match rng.below(3) {
                        0 => u16::MAX,
                        _ => below(&mut rng, u64::from(MAX_GATES) + 2),
                    },
                },
                8 => Command::SetConditions {
                    visibility: VISIBILITIES[index(&mut rng, VISIBILITIES.len())],
                    surface: SURFACES[index(&mut rng, SURFACES.len())],
                },
                _ if rng.below(2) == 0 => Command::GroundStop {
                    reason,
                    scope: SCOPES[index(&mut rng, SCOPES.len())],
                },
                _ => Command::LiftGroundStop { reason },
            };
            let unknown_aircraft = matches!(
                &command,
                Command::RequestLanding { aircraft, .. } | Command::RequestDeparture { aircraft, .. }
                    if aircraft_index(aircraft).is_none()
            );
            let outputs = airport.apply(&command);
            if unknown_aircraft {
                assert!(
                    matches!(outputs[..], [Output::Rejected { .. }]),
                    "seed {seed}: {command:?} gave {outputs:?}"
                );
            }
        }
        airport.check_invariants();
    }
}

/// Every output of a run, in an order that does not depend on how the
/// clock ticked: by the time it happened, then by what it says.
fn in_time_order(outputs: Vec<Output>) -> Vec<Output> {
    let mut keyed: Vec<(Ms, String, Output)> = outputs
        .into_iter()
        .map(|o| {
            let at_ms = match &o {
                Output::RunwayInspection { from_ms, .. } => *from_ms,
                Output::Accepted { at_ms, .. }
                | Output::Rejected { at_ms, .. }
                | Output::Landed { at_ms, .. }
                | Output::Departed { at_ms, .. }
                | Output::Diverted { at_ms, .. }
                | Output::ApproachStarted { at_ms, .. }
                | Output::WentAround { at_ms, .. }
                | Output::EmergencyDeclared { at_ms, .. }
                | Output::RunwayClosed { at_ms, .. }
                | Output::RunwayOpened { at_ms, .. }
                | Output::ActiveRunways { at_ms, .. }
                | Output::WindChanged { at_ms, .. }
                | Output::ConditionsChanged { at_ms, .. }
                | Output::GroundStopStarted { at_ms, .. }
                | Output::GroundStopLifted { at_ms, .. }
                | Output::GateAssigned { at_ms, .. }
                | Output::Parked { at_ms, .. }
                | Output::WaitingForGate { at_ms, .. }
                | Output::LeftGate { at_ms, .. }
                | Output::PushedBack { at_ms, .. }
                | Output::Rerouted { at_ms, .. }
                | Output::Cancelled { at_ms, .. }
                | Output::RunwayModeChanged { at_ms, .. }
                | Output::GatesChanged { at_ms, .. } => *at_ms,
            };
            (at_ms, format!("{o:?}"), o)
        })
        .collect();
    keyed.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    keyed.into_iter().map(|(_, _, o)| o).collect()
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_tick_never_changes_the_outcome() {
    // The same commands at the same times, with the clock ticking every
    // second, every 7 s, every minute, or only when a command is due. Each
    // seed plays its run four times with fine ticks, so fewer by default.
    for seed in seeds_or(0..25) {
        let (config, timed, (_, end_ms), _) = random_timed(seed);
        let mut runs = [1_000, 7_000, MS_PER_MINUTE, end_ms].map(|tick_ms| {
            let scenario = Scenario {
                airport: config.clone(),
                commands: script(timed.clone(), tick_ms, end_ms),
            };
            let result = run(&scenario).unwrap();
            let mut end = result.end;
            end.fingerprint.clear();
            (in_time_order(result.outputs), end)
        });
        let first = runs[0].clone();
        for (i, other) in runs.iter_mut().enumerate().skip(1) {
            assert!(
                first.0 == other.0,
                "seed {seed}: outputs differ with tick {i}"
            );
            assert_eq!(first.1.queue, other.1.queue, "seed {seed}: tick {i}");
            assert_eq!(first.1.stats, other.1.stats, "seed {seed}: tick {i}");
        }
    }
}
