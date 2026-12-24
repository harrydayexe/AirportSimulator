//! P4: the motion planner against scripted runs, with expected positions
//! worked out by hand from the presets' layouts rather than from the
//! planner's own geometry.

use std::collections::BTreeMap;

use airport::command::{Command, Emergency, Onward, Output, Reason, StopScope};
use airport::{Airport, Ms};
use play::Preset;
use play::motion::{FLAG_MAYDAY, FLAG_PAN_PAN, FrameColumns, Planner};
use play::scene::Scene;
use play::track::{Phase, Slot};

/// An airport and a planner fed together, as the session feeds them.
struct Rig {
    airport: Airport,
    planner: Planner,
    outputs: Vec<Output>,
    clock: Ms,
}

impl Rig {
    fn new(preset: Preset) -> Self {
        let config = preset.config();
        let scene = Scene::of(preset);
        let airport = Airport::new(config.clone()).unwrap();
        let modes = config.runways.iter().map(|r| r.mode).collect();
        let planner = Planner::new(scene, 7, &airport.active_runways(), modes);
        Self {
            airport,
            planner,
            outputs: Vec::new(),
            clock: 0,
        }
    }

    fn feed(&mut self, outputs: Vec<Output>) {
        for output in &outputs {
            self.planner.observe_output(output);
        }
        self.outputs.extend(outputs);
    }

    fn to(&mut self, now_ms: Ms) {
        self.clock = self.clock.max(now_ms);
        let now_ms = self.clock;
        let outputs = self.airport.apply(&Command::AdvanceTime { now_ms });
        self.feed(outputs);
        self.planner.settle(now_ms);
        self.planner.check_invariants(&self.airport.snapshot());
    }

    fn send(&mut self, at_ms: Ms, command: &Command) {
        self.to(at_ms);
        self.planner.observe_command(at_ms, command);
        let outputs = self.airport.apply(command);
        self.feed(outputs);
        self.planner.settle(at_ms);
        self.planner.check_invariants(&self.airport.snapshot());
    }

    /// Where aircraft `id` is at `t`, which advances the clock to `t` if
    /// it is behind.
    fn at(&mut self, id: u32, t: Ms) -> (i32, i32, i32, Phase) {
        self.to(t);
        let mut columns = FrameColumns::default();
        self.planner.frame(t, &mut columns);
        let row = columns
            .ids
            .iter()
            .position(|i| *i == id)
            .expect("aircraft in the frame");
        let phase = Phase::ALL[usize::from(columns.phase[row])];
        (columns.x[row], columns.y[row], columns.z[row], phase)
    }

    /// The flags of aircraft `id` at `t`, or `None` once it has left.
    fn flags(&mut self, id: u32, t: Ms) -> Option<u8> {
        self.to(t);
        let mut columns = FrameColumns::default();
        self.planner.frame(t, &mut columns);
        let row = columns.ids.iter().position(|i| *i == id)?;
        Some(columns.flags[row])
    }

    fn find<T>(&self, pick: impl Fn(&Output) -> Option<T>) -> T {
        self.outputs
            .iter()
            .find_map(pick)
            .expect("the output happened")
    }
}

fn landing(flight: &str, earliest_ms: Ms) -> Command {
    Command::RequestLanding {
        flight: flight.into(),
        aircraft: "A320".into(),
        earliest_ms,
        onward: None,
        hold_ms: None,
    }
}

fn near(actual: (i32, i32, i32), expected: (i32, i32, i32)) -> bool {
    (actual.0 - expected.0).abs() <= 2
        && (actual.1 - expected.1).abs() <= 2
        && (actual.2 - expected.2).abs() <= 2
}

#[test]
fn one_arrival_flies_lands_and_taxis_to_its_gate() {
    let mut rig = Rig::new(Preset::SingleRunway);
    assert_eq!(rig.airport.active_runways(), ["09"]);
    // Held by a stop on arrivals from the time it asks for, 1 minute, for a
    // quarter of its 380 s lap: from the west of the ring, by the final of
    // 09, to its north.
    rig.send(
        0,
        &Command::GroundStop {
            reason: Reason::Other,
            scope: StopScope::Arrivals,
        },
    );
    rig.send(0, &landing("BAW1", 60_000));
    let id = rig.planner.id_of("BAW1").unwrap();
    let (x, y, z, phase) = rig.at(id, 60_000);
    assert_eq!((x, y, z, phase), (-60_000, 0, 10_000, Phase::Holding));
    rig.send(
        155_000,
        &Command::LiftGroundStop {
            reason: Reason::Other,
        },
    );
    rig.to(155_001);
    // 6 nm at 137 kt is 157 665 ms.
    let (at, lands) = rig.find(|o| match o {
        Output::ApproachStarted {
            at_ms, lands_ms, ..
        } => Some((*at_ms, *lands_ms)),
        _ => None,
    });
    assert_eq!((at, lands), (155_000, 312_665));
    let (x, y, z, phase) = rig.at(id, 155_000);
    assert_eq!((x, y, z, phase), (0, 60_000, 10_000, Phase::Approach));
    // An A320 is best flown down at 81 m/s, 12 778 m in the time it has.
    // Joining the final 4 km out, 209.6 m up, comes nearest: 6 909 m to the
    // point 2 km north of there, 2 008 m to the final and 4 005.5 m down it,
    // 12 922.4 m in all. Half of the last part is left after 84.50% of the
    // time.
    let (x, y, z, phase) = rig.at(id, 155_000 + 133_230);
    assert!(near((x, y, z), (-36_000, 0, 1_048)), "{x} {y} {z}");
    assert_eq!(phase, Phase::Approach);
    let (x, y, z, _) = rig.at(id, lands);
    assert_eq!((x, y, z), (-16_000, 0, 0));
    let vacated = rig.find(|o| match o {
        Output::Landed { vacated_ms, .. } => Some(*vacated_ms),
        _ => None,
    });
    // Slowing evenly to a fifth of its first speed at the centre: halfway in
    // time, two thirds of the 1 600 m from the threshold.
    let (x, y, z, phase) = rig.at(id, u64::midpoint(lands, vacated));
    assert_eq!(phase, Phase::Rollout);
    assert!(near((x, y, z), (-5_333, 0, 0)), "{x}");
    // Clear at the runway's centre, then 900 m south to the terminal at
    // 15 kt: 900 x 3 600 000 / (15 x 1 852) = 116 630.6, so 116 631 ms.
    let (x, y, z, _) = rig.at(id, vacated);
    assert_eq!((x, y, z), (0, 0, 0));
    let parks = rig.find(|o| match o {
        Output::GateAssigned { parks_ms, gate, .. } => Some((*parks_ms, *gate)),
        _ => None,
    });
    assert_eq!(parks, (vacated + 116_631, 1));
    // The path is 900 m south, 60 m on down the pier and 50 m across to
    // gate 1: 1 010 m. Halfway in time is 505 m along, still going south.
    let (x, y, _, phase) = rig.at(id, vacated + 116_631 / 2);
    assert!(near((x, y, 0), (0, -5_050, 0)), "{x} {y}");
    assert_eq!(phase, Phase::TaxiIn);
    let (x, y, z, phase) = rig.at(id, parks.0);
    assert_eq!((x, y, z, phase), (-500, -9_600, 0, Phase::AtGate));
}

#[test]
fn a_waiting_plane_flies_on_round_the_ring_when_the_runways_turn_round() {
    let mut rig = Rig::new(Preset::ParallelsAndCrossing);
    let stop = Command::GroundStop {
        reason: Reason::Other,
        scope: StopScope::Arrivals,
    };
    rig.send(0, &stop);
    let flights = 12;
    for k in 0..flights {
        rig.send(0, &landing(&format!("BAW{k}"), k * 10_000));
    }
    let circle = Scene::of(Preset::ParallelsAndCrossing).ring;
    let before = rig.airport.active_runways();
    rig.send(
        300_000,
        &Command::SetWind {
            direction_deg: 270,
            speed_kt: 20,
            gust_kt: None,
        },
    );
    let mut last: Vec<(i32, i32, i32, Phase)> = Vec::new();
    for t in (300_000..700_000).step_by(1_000) {
        let now: Vec<_> = (0..flights)
            .map(|k| rig.at(rig.planner.id_of(&format!("BAW{k}")).unwrap(), t))
            .collect();
        for (i, p) in now.iter().enumerate() {
            assert_eq!(p.3, Phase::Holding, "BAW{i} at {t}");
            let (dx, dy) = (
                i64::from(p.0) - circle.centre.0,
                i64::from(p.1) - circle.centre.1,
            );
            let out = (dx * dx + dy * dy).isqrt();
            assert!(out.abs_diff(circle.radius) <= 20, "BAW{i}: {out} dm out");
            if let Some(was) = last.get(i) {
                let moved = (p.0 - was.0).abs().max((p.1 - was.1).abs());
                assert!(moved <= 1_100 && p.2 == was.2, "BAW{i} jumped at {t}");
            }
        }
        last = now;
    }
    assert_ne!(rig.airport.active_runways(), before);
}

#[test]
fn a_go_around_from_a_closure_is_continuous_and_lands_later() {
    let mut rig = Rig::new(Preset::ParallelsAndCrossing);
    rig.send(0, &landing("BAW1", 600_000));
    let id = rig.planner.id_of("BAW1").unwrap();
    // On final from 442 335 ms, to land at 600 000 ms.
    let mut last = rig.at(id, 499_000);
    let runway = rig.find(|o| match o {
        Output::ApproachStarted { runway, .. } => Some(runway.clone()),
        _ => None,
    });
    rig.send(
        500_000,
        &Command::CloseRunway {
            runway,
            reason: Reason::Incident,
            reopens_ms: 1_200_000,
        },
    );
    rig.to(500_001);
    assert!(
        rig.outputs
            .iter()
            .any(|o| matches!(o, Output::WentAround { .. }))
    );
    let mut phases = Vec::new();
    for t in (499_250..2_500_000).step_by(250) {
        if rig
            .outputs
            .iter()
            .any(|o| matches!(o, Output::Landed { .. }))
        {
            break;
        }
        let now = rig.at(id, t);
        let moved = i64::from(now.0 - last.0).abs() + i64::from(now.1 - last.1).abs();
        assert!(moved <= 2 * 500, "jumped {moved} dm at {t}");
        if phases.last() != Some(&now.3) {
            phases.push(now.3);
        }
        last = now;
    }
    assert_eq!(
        phases[..3],
        [Phase::Approach, Phase::GoAround, Phase::Holding]
    );
    assert!(
        rig.outputs
            .iter()
            .any(|o| matches!(o, Output::Landed { at_ms, .. } if *at_ms > 1_200_000))
    );
}

#[test]
fn a_reroute_mid_taxi_meets_both_ready_times() {
    let mut rig = Rig::new(Preset::ParallelsAndCrossing);
    rig.send(
        0,
        &Command::RequestDeparture {
            flight: "EZY1".into(),
            aircraft: "A320".into(),
            earliest_ms: 60_000,
        },
    );
    let id = rig.planner.id_of("EZY1").unwrap();
    assert_eq!(rig.at(id, 30_000).3, Phase::AtStand);
    rig.to(60_000);
    let (runway, ready) = rig.find(|o| match o {
        Output::PushedBack {
            runway, ready_ms, ..
        } => Some((runway.clone(), *ready_ms)),
        _ => None,
    });
    let scene = Scene::of(Preset::ParallelsAndCrossing);
    let old_end = scene.end_index(&runway).unwrap();
    let mid = (60_000 + 240_000 + ready) / 2;
    assert_eq!(rig.at(id, mid).3, Phase::TaxiOut);
    rig.send(
        mid,
        &Command::CloseRunway {
            runway: runway.clone(),
            reason: Reason::Incident,
            reopens_ms: 3_600_000,
        },
    );
    let (new_runway, new_ready) = rig.find(|o| match o {
        Output::Rerouted {
            runway, ready_ms, ..
        } => Some((runway.clone(), *ready_ms)),
        _ => None,
    });
    assert_ne!(new_runway, runway);
    // At the old ready time, at the old take-off point: the line was empty.
    let threshold = scene.ends[old_end].threshold;
    let (x, y, _, _) = rig.at(id, ready);
    assert_eq!((i64::from(x), i64::from(y)), threshold);
    let new_end = scene.end_index(&new_runway).unwrap();
    let (x, y, _, _) = rig.at(id, new_ready);
    assert_eq!((i64::from(x), i64::from(y)), scene.ends[new_end].threshold);
}

#[test]
fn an_onward_flight_keeps_its_aircraft_and_takes_a_new_name_at_pushback() {
    let mut rig = Rig::new(Preset::SingleRunway);
    rig.send(
        0,
        &Command::RequestLanding {
            flight: "BAW1".into(),
            aircraft: "A320".into(),
            earliest_ms: 0,
            onward: Some(Onward {
                flight: "BAW2".into(),
                earliest_ms: 3_600_000,
            }),
            hold_ms: None,
        },
    );
    let id = rig.planner.id_of("BAW1").unwrap();
    assert_eq!(rig.planner.id_of("BAW2"), Some(id));
    let roster = rig.planner.take_roster();
    assert_eq!(roster.len(), 1);
    assert!(roster[0].arriving && roster[0].flight == "BAW1");
    // Parked at 166 631 ms, it turns round for an hour.
    rig.to(3_800_000);
    let pushed = rig.find(|o| match o {
        Output::PushedBack { flight, at_ms, .. } => Some((flight.clone(), *at_ms)),
        _ => None,
    });
    assert_eq!(pushed.0, "BAW2");
    assert_eq!(rig.planner.flight_of(id), Some("BAW2"));
    assert_eq!(rig.planner.id_of("BAW1"), None);
    let roster = rig.planner.take_roster();
    assert!(
        roster
            .iter()
            .any(|r| r.id == id && r.flight == "BAW2" && !r.arriving && !r.removed)
    );
    assert_eq!(rig.at(id, pushed.1 + 1_000).3, Phase::Pushback);
    // It takes off and climbs away, then leaves the scene.
    rig.to(5_600_000);
    assert!(
        rig.outputs
            .iter()
            .any(|o| matches!(o, Output::Departed { flight, .. } if flight == "BAW2"))
    );
    assert!(
        rig.planner
            .take_roster()
            .iter()
            .any(|r| r.id == id && r.removed)
    );
    assert!(rig.planner.tracks().is_empty());
}

/// How far apart, by `x` plus `y`, aircraft `id` is at the end of each leg
/// and at the start of the next.
fn gaps(planner: &Planner, id: u32) -> Vec<i64> {
    let legs = &planner.tracks()[&id].legs;
    legs.windows(2)
        .map(|w| {
            let at = w[1].start_ms;
            let ((ax, ay, _), _) = w[0].at(at);
            let ((bx, by, _), _) = w[1].at(at);
            (ax - bx).abs() + (ay - by).abs()
        })
        .collect()
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_reroute_while_about_to_move_up_the_line_is_continuous() {
    // Step until a departure still taxiing to one place in its line is
    // already planned to move up to another once there.
    let moving_up = |rig: &Rig| {
        rig.planner.tracks().values().find_map(|track| {
            track.legs.windows(2).find_map(|w| {
                let taxiing = w[0].phase == Phase::TaxiOut
                    && w[0].start_ms < rig.clock
                    && w[0].end_ms.is_some_and(|e| e > rig.clock + 1_000);
                let moves_up = w[1].phase == Phase::HoldingShort && w[1].slot.is_none();
                (taxiing && moves_up).then_some((track.id, w[1].start_ms))
            })
        })
    };
    let (mut rig, id, old_ready) = (20..120)
        .find_map(|spacing_s| {
            let mut rig = Rig::new(Preset::ParallelsAndCrossing);
            for k in 0..12 {
                rig.send(
                    0,
                    &Command::RequestDeparture {
                        flight: format!("EZY{k}"),
                        aircraft: "A320".into(),
                        earliest_ms: 60_000 + k * spacing_s * 1_000,
                    },
                );
            }
            (61..1_200)
                .find_map(|s| {
                    rig.to(s * 1_000);
                    moving_up(&rig)
                })
                .map(|(id, ready)| (rig, id, ready))
        })
        .expect("a departure moves up while taxiing");
    let runway = rig
        .outputs
        .iter()
        .rev()
        .find_map(|o| match o {
            Output::PushedBack { flight, runway, .. }
                if rig.planner.flight_of(id) == Some(flight) =>
            {
                Some(runway.clone())
            }
            _ => None,
        })
        .expect("it was pushed back");
    let (x, y, _) = rig.planner.tracks()[&id].at(old_ready).0;
    let at = rig.clock;
    rig.send(
        at,
        &Command::CloseRunway {
            runway,
            reason: Reason::Incident,
            reopens_ms: 7_200_000,
        },
    );
    let flight = rig.planner.flight_of(id).unwrap().to_owned();
    assert!(
        rig.outputs
            .iter()
            .any(|o| matches!(o, Output::Rerouted { flight: f, .. } if *f == flight)),
        "{flight} was not rerouted"
    );
    assert_eq!(rig.planner.tracks()[&id].at(old_ready).0, (x, y, 0));
    while rig.clock < old_ready + 1_200_000 && rig.planner.tracks().contains_key(&id) {
        for gap in gaps(&rig.planner, id) {
            assert!(gap <= 2, "{flight} jumps {gap} dm between legs");
        }
        rig.to(rig.clock + 1_000);
    }
}

#[test]
fn a_departure_that_declares_an_emergency_goes_to_the_head_of_its_line() {
    let stop = |scope| Command::GroundStop {
        reason: Reason::Other,
        scope,
    };
    // The aircraft standing in the longest line, front first.
    let line = |rig: &Rig| {
        let mut lines: BTreeMap<usize, BTreeMap<usize, u32>> = BTreeMap::new();
        for track in rig.planner.tracks().values() {
            if let Some(Slot::Line(e, place)) = track.leg_at(rig.clock).and_then(|leg| leg.slot) {
                lines.entry(e).or_default().insert(place, track.id);
            }
        }
        let longest = lines.into_values().max_by_key(BTreeMap::len);
        longest.map_or_else(Vec::new, |l| l.into_values().collect::<Vec<u32>>())
    };
    for preset in [Preset::SingleRunway, Preset::MidfieldTerminal] {
        for kind in [Emergency::PanPan, Emergency::Mayday] {
            let mut rig = Rig::new(preset);
            for k in 0..12 {
                rig.send(
                    0,
                    &Command::RequestDeparture {
                        flight: format!("EZY{k}"),
                        aircraft: "A320".into(),
                        earliest_ms: 60_000,
                    },
                );
            }
            while line(&rig).len() < 3 {
                assert!(rig.clock < 3_600_000, "{preset:?}: no line of three");
                rig.to(rig.clock + 1_000);
            }
            // Nobody leaves, and those on their way arrive.
            rig.send(rig.clock, &stop(StopScope::Departures));
            rig.to(rig.clock + 1_200_000);
            let before = line(&rig);
            let (&last, rest) = before.split_last().unwrap();
            let flight = rig.planner.flight_of(last).unwrap().to_owned();
            rig.send(
                rig.clock,
                &Command::DeclareEmergency {
                    flight: flight.clone(),
                    kind,
                    stops_ms: 0,
                },
            );
            rig.to(rig.clock + 600_000);
            let expected: Vec<u32> = std::iter::once(last).chain(rest.iter().copied()).collect();
            assert_eq!(line(&rig), expected, "{preset:?} {kind:?}");
            let blends = rig.planner.forced_blends();
            rig.outputs.clear();
            rig.send(
                rig.clock,
                &Command::LiftGroundStop {
                    reason: Reason::Other,
                },
            );
            rig.to(rig.clock + 1_000);
            let went = rig
                .outputs
                .iter()
                .any(|o| matches!(o, Output::Departed { flight: f, .. } if *f == flight));
            assert!(went, "{preset:?} {kind:?}: {flight} was not sent first");
            assert_eq!(rig.planner.forced_blends(), blends, "{preset:?} {kind:?}");
        }
    }
}

#[test]
fn a_mayday_is_flagged_until_the_plane_parks_and_not_after() {
    let mut rig = Rig::new(Preset::SingleRunway);
    rig.send(
        0,
        &Command::RequestLanding {
            flight: "BAW1".into(),
            aircraft: "A320".into(),
            earliest_ms: 300_000,
            onward: Some(Onward {
                flight: "BAW2".into(),
                earliest_ms: 3_600_000,
            }),
            hold_ms: None,
        },
    );
    let id = rig.planner.id_of("BAW1").unwrap();
    rig.send(
        100_000,
        &Command::DeclareEmergency {
            flight: "BAW1".into(),
            kind: Emergency::Mayday,
            stops_ms: 0,
        },
    );
    rig.planner.take_roster();
    rig.to(360_000);
    let parks = rig.find(|o| match o {
        Output::GateAssigned { parks_ms, .. } => Some(*parks_ms),
        _ => None,
    });
    let mayday = |flags: Option<u8>| flags.unwrap() & FLAG_MAYDAY != 0;
    assert!(mayday(rig.flags(id, parks - 1)));
    assert!(rig.planner.take_roster().is_empty());
    assert!(!mayday(rig.flags(id, parks)));
    let roster = rig.planner.take_roster();
    assert_eq!(roster.len(), 1);
    assert_eq!((roster[0].id, roster[0].emergency), (id, None));
    assert_eq!(roster[0].notice, "");
    let pushed = 3_600_000 + parks;
    assert!(!mayday(rig.flags(id, pushed + 60_000)));
    assert_eq!(rig.planner.flight_of(id), Some("BAW2"));
    let roster = rig.planner.take_roster();
    assert_eq!(roster.len(), 1);
    assert_eq!(roster[0].emergency, None);
}

#[test]
fn parking_without_an_emergency_changes_nothing_in_the_roster() {
    let mut rig = Rig::new(Preset::SingleRunway);
    rig.send(0, &landing("BAW1", 300_000));
    rig.planner.take_roster();
    rig.to(900_000);
    assert!(
        rig.outputs
            .iter()
            .any(|o| matches!(o, Output::Parked { .. }))
    );
    assert!(rig.planner.take_roster().is_empty());
}

#[test]
fn a_departures_pan_pan_lasts_until_it_leaves_the_scene() {
    let mut rig = Rig::new(Preset::SingleRunway);
    rig.send(
        0,
        &Command::RequestDeparture {
            flight: "EZY1".into(),
            aircraft: "A320".into(),
            earliest_ms: 60_000,
        },
    );
    let id = rig.planner.id_of("EZY1").unwrap();
    rig.send(
        120_000,
        &Command::DeclareEmergency {
            flight: "EZY1".into(),
            kind: Emergency::PanPan,
            stops_ms: 0,
        },
    );
    let mut t = 120_000;
    let mut seen = 0;
    while let Some(flags) = rig.flags(id, t) {
        assert_ne!(flags & FLAG_PAN_PAN, 0, "at {t}");
        seen += 1;
        t += 5_000;
    }
    assert!(seen > 60, "in the scene for only {seen} checks");
    assert!(
        rig.outputs
            .iter()
            .any(|o| matches!(o, Output::Departed { .. }))
    );
}
