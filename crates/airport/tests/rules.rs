//! Unit tests of the airport state machine: given this state and this
//! command, expect that state. Expected values are worked out by hand from
//! the tables in `data.rs`, and the working is shown beside each one.

use airport::command::{DivertReason, GoAroundReason};
use airport::data::WakeScheme;
use airport::{
    Airport, AirportConfig, Command, ConfigError, Emergency, GroundConfig, MS_PER_DAY, MS_PER_HOUR,
    MS_PER_MINUTE, Ms, Output, Reason, RejectReason, RunwayConfig, RunwayMode, RunwayUse,
    StopScope, Surface, TaxiTable, Visibility,
};

fn land(flight: &str, aircraft: &str, earliest_ms: Ms) -> Command {
    Command::RequestLanding {
        flight: flight.into(),
        aircraft: aircraft.into(),
        earliest_ms,
        onward: None,
        hold_ms: None,
    }
}

/// A landing that can hold for only `hold_ms` past `earliest_ms`.
fn land_holding(flight: &str, aircraft: &str, earliest_ms: Ms, hold_ms: Ms) -> Command {
    Command::RequestLanding {
        flight: flight.into(),
        aircraft: aircraft.into(),
        earliest_ms,
        onward: None,
        hold_ms: Some(hold_ms),
    }
}

fn depart(flight: &str, aircraft: &str, earliest_ms: Ms) -> Command {
    Command::RequestDeparture {
        flight: flight.into(),
        aircraft: aircraft.into(),
        earliest_ms,
    }
}

fn wind(direction_deg: u16, speed_kt: u16) -> Command {
    Command::SetWind {
        direction_deg,
        speed_kt,
        gust_kt: None,
    }
}

/// Closes `runway` until the end of the first day, which is longer than
/// any test that uses it runs.
fn close(runway: &str, reason: Reason) -> Command {
    close_until(runway, reason, MS_PER_DAY)
}

fn close_until(runway: &str, reason: Reason, reopens_ms: Ms) -> Command {
    Command::CloseRunway {
        runway: runway.into(),
        reason,
        reopens_ms,
    }
}

fn open(runway: &str, reason: Reason) -> Command {
    Command::OpenRunway {
        runway: runway.into(),
        reason,
    }
}

fn emergency(flight: &str, kind: Emergency) -> Command {
    Command::DeclareEmergency {
        flight: flight.into(),
        kind,
        stops_ms: 0,
    }
}

/// A mayday that will stand on its runway for `stops_ms`.
fn mayday_stopping(flight: &str, stops_ms: Ms) -> Command {
    Command::DeclareEmergency {
        flight: flight.into(),
        kind: Emergency::Mayday,
        stops_ms,
    }
}

fn single() -> Airport {
    Airport::new(AirportConfig::single_runway()).unwrap()
}

fn demo() -> Airport {
    Airport::new(AirportConfig::demo()).unwrap()
}

/// Applies commands, panicking if any is rejected.
fn send(airport: &mut Airport, commands: &[Command]) -> Vec<Output> {
    let mut out = Vec::new();
    for command in commands {
        out.extend(airport.apply(command));
    }
    assert!(
        !out.iter().any(|o| matches!(o, Output::Rejected { .. })),
        "unexpected rejection in {out:?}"
    );
    out
}

/// Advances the clock to `to` in steps of `step`.
fn advance(airport: &mut Airport, to: Ms, step: Ms) -> Vec<Output> {
    let mut out = Vec::new();
    let mut now = airport.now_ms();
    while now < to {
        now = (now + step).min(to);
        out.extend(airport.apply(&Command::AdvanceTime { now_ms: now }));
    }
    out
}

/// `(flight, runway, time)` of every landing and take-off, in output order.
fn movements(outputs: &[Output]) -> Vec<(&str, &str, Ms)> {
    outputs
        .iter()
        .filter_map(|o| match o {
            Output::Landed {
                flight,
                runway,
                at_ms,
                ..
            }
            | Output::Departed {
                flight,
                runway,
                at_ms,
                ..
            } => Some((flight.as_str(), runway.as_str(), *at_ms)),
            _ => None,
        })
        .collect()
}

fn times(outputs: &[Output]) -> Vec<Ms> {
    movements(outputs).iter().map(|m| m.2).collect()
}

fn order(outputs: &[Output]) -> Vec<&str> {
    movements(outputs).iter().map(|m| m.0).collect()
}

// ---------------------------------------------------------------------------
// Done-when: a flooded single runway matches the hand-worked rate.
// ---------------------------------------------------------------------------

/// Floods the single runway with `count` identical flights, all wanting to
/// move at time zero, and returns the movement times over three hours.
fn flood(mut airport: Airport, landing: bool, aircraft: &str, count: u32, step: Ms) -> Vec<Ms> {
    for i in 0..count {
        let id = format!("F{i}");
        let command = if landing {
            land(&id, aircraft, 0)
        } else {
            depart(&id, aircraft, 0)
        };
        send(&mut airport, &[command]);
    }
    times(&advance(&mut airport, 3 * MS_PER_HOUR, step))
}

fn in_second_hour(times: &[Ms]) -> usize {
    times
        .iter()
        .filter(|t| (MS_PER_HOUR..2 * MS_PER_HOUR).contains(*t))
        .count()
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn flooded_runway_lands_a320s_at_the_hand_worked_rate() {
    // A320 behind A320: both medium, so the 3 nm radar minimum applies.
    // At 137 kt that is 3 / 137 h = 78 832.1 ms, rounded up to 78 833 ms.
    // The A320 clears the runway in 50 s, which is less, so separation is
    // the limit. Landings fall at k * 78 833 ms. In the second hour those
    // are k = 46 (3 626 318 ms) to k = 91 (7 173 803 ms): 46 landings,
    // matching 3 600 / 78.833 = 45.7 an hour.
    let times = flood(single(), true, "A320", 300, 1_000);
    for (k, t) in times.iter().enumerate() {
        assert_eq!(*t, k as Ms * 78_833);
    }
    assert_eq!(in_second_hour(&times), 46);
    // Three hours hold k = 0 to 136 (136 * 78 833 = 10 721 288 ms).
    assert_eq!(times.len(), 137);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_rate_does_not_depend_on_how_often_the_clock_ticks() {
    let fine = flood(single(), true, "A320", 300, 1_000);
    let coarse = flood(single(), true, "A320", 300, 7 * MS_PER_MINUTE);
    assert_eq!(fine, coarse);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn flooded_runway_lands_heavies_at_the_hand_worked_rate() {
    // B77W behind B77W: heavy behind heavy is 4 nm. At 149 kt that is
    // 4 / 149 h = 96 644.3 ms, rounded up to 96 645 ms: 37.2 an hour.
    // Second hour: k = 38 (3 672 510 ms) to k = 74 (7 151 730 ms), 37 landings.
    let times = flood(single(), true, "B77W", 200, 1_000);
    assert!(times.windows(2).all(|w| w[1] - w[0] == 96_645));
    assert_eq!(in_second_hour(&times), 37);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn flooded_runway_departs_a320s_at_the_hand_worked_rate() {
    // Medium behind medium has no wake minimum, so the one-minute departure
    // interval applies. The take-off roll takes 40 s, which is less.
    // One a minute is exactly 60 an hour.
    let times = flood(single(), false, "A320", 300, 1_000);
    assert!(times.windows(2).all(|w| w[1] - w[0] == 60_000));
    assert_eq!(in_second_hour(&times), 60);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn slow_exits_make_runway_occupancy_the_limit() {
    // With exits that cost an extra 40 s, an A320 occupies the runway for
    // 50 + 40 = 90 s, more than the 78.8 s separation. One landing every
    // 90 s is exactly 40 an hour.
    let mut config = AirportConfig::single_runway();
    config.runways[0].exit_extra_ms = 40_000;
    let times = flood(Airport::new(config).unwrap(), true, "A320", 300, 1_000);
    assert!(times.windows(2).all(|w| w[1] - w[0] == 90_000));
    assert_eq!(in_second_hour(&times), 40);
}

// ---------------------------------------------------------------------------
// Aspect 1: landing separation.
// ---------------------------------------------------------------------------

#[test]
fn a_light_stays_six_miles_behind_a_heavy() {
    // PC12 (85 kt) behind B77W (149 kt) on a 6 nm final. The slower
    // follower is closest when the heavy starts its approach, so:
    // (6 + 6) / 85 h - 6 / 149 h = 508 235.3 - 144 966.4 = 363 268.9 ms.
    let mut a = single();
    send(&mut a, &[land("H", "B77W", 0), land("L", "PC12", 0)]);
    assert_eq!(times(&advance(&mut a, MS_PER_HOUR, 1_000)), [0, 363_269]);
}

#[test]
fn a_heavy_behind_a_light_needs_only_the_radar_minimum() {
    // B77W behind PC12: no wake minimum, 3 nm at 149 kt = 72 483.2 ms.
    let mut a = single();
    send(&mut a, &[land("L", "PC12", 0), land("H", "B77W", 0)]);
    assert_eq!(times(&advance(&mut a, MS_PER_HOUR, 1_000)), [0, 72_484]);
}

#[test]
fn a_super_needs_the_widest_gaps_behind_it() {
    // A320 (137 kt) behind A388 (138 kt): 7 nm, slower follower.
    // (6 + 7) / 137 h - 6 / 138 h = 341 605.8 - 156 521.7 = 185 084.1 ms.
    let mut a = single();
    send(&mut a, &[land("S", "A388", 0), land("M", "A320", 0)]);
    assert_eq!(times(&advance(&mut a, MS_PER_HOUR, 1_000)), [0, 185_085]);
}

#[test]
fn departures_wait_two_minutes_behind_a_heavy() {
    let mut a = single();
    send(
        &mut a,
        &[
            depart("H", "B77W", 0),
            depart("M", "A320", 0),
            depart("M2", "A320", 0),
            depart("L", "PC12", 0),
        ],
    );
    // Heavy, then medium 2 min later, then medium 1 min later (no wake
    // minimum), then light 2 min behind the medium.
    assert_eq!(
        times(&advance(&mut a, MS_PER_HOUR, 1_000)),
        [0, 120_000, 180_000, 300_000]
    );
}

#[test]
fn wake_still_applies_across_a_departure_in_between() {
    // Heavy lands at 0 and is clear at 55 s. A departure rolls at 55 s and
    // is airborne 40 s later, at 95 s. The light arrival still owes the
    // heavy its wake gap (363 269 ms, as above), not just the 95 s.
    let mut a = single();
    send(
        &mut a,
        &[
            land("H", "B77W", 0),
            depart("D", "A320", 0),
            land("L", "PC12", 0),
        ],
    );
    assert_eq!(
        times(&advance(&mut a, MS_PER_HOUR, 1_000)),
        [0, 55_000, 363_269]
    );
}

// ---------------------------------------------------------------------------
// Aspect 2: flight performance.
// ---------------------------------------------------------------------------

#[test]
fn the_order_of_the_queue_changes_how_many_get_through() {
    // Two B738 (144 kt) and two AT76 (113 kt), all medium, 3 nm apart.
    //   fast behind fast: 3 / 144 h                 =  75 000 ms
    //   slow behind slow: 3 / 113 h                 =  95 575.2 -> 95 576 ms
    //   fast behind slow: 3 / 144 h                 =  75 000 ms
    //   slow behind fast: 9 / 113 h - 6 / 144 h     = 136 725.7 -> 136 726 ms
    let run = |types: [&str; 4]| {
        let mut a = single();
        for (i, ty) in types.iter().enumerate() {
            // One millisecond apart to fix the order.
            send(&mut a, &[land(&format!("F{i}"), ty, i as Ms)]);
        }
        times(&advance(&mut a, MS_PER_HOUR, 1_000))
    };
    // Grouped: 75 000 + 136 726 + 95 576.
    assert_eq!(
        run(["B738", "B738", "AT76", "AT76"]),
        [0, 75_000, 211_726, 307_302]
    );
    // Alternating: 136 726 + 75 000 + 136 726. The same four aircraft take
    // 41 s longer.
    assert_eq!(
        run(["B738", "AT76", "B738", "AT76"]),
        [0, 136_726, 211_726, 348_452]
    );
}

#[test]
fn an_aircraft_is_refused_where_no_runway_is_long_enough() {
    // An A380 needs 3 000 m.
    let config = AirportConfig::new("Short", vec![RunwayConfig::new("09", "27", 90, 2_400)]);
    let mut a = Airport::new(config).unwrap();
    assert_eq!(
        a.apply(&land("BIG", "A388", 0)),
        [Output::Rejected {
            subject: "BIG".into(),
            at_ms: 0,
            reason: RejectReason::NoSuitableRunway
        }]
    );
    assert!(matches!(
        a.apply(&land("SMALL", "E190", 0))[..],
        [Output::Accepted { .. }]
    ));
}

#[test]
fn an_aircraft_waits_for_a_runway_long_enough() {
    // The demo airport's parallels are closed, leaving the 2 400 m runway.
    // The B738 (2 300 m) can use it; the departing A380 has to wait for a
    // parallel.
    let mut a = demo();
    send(
        &mut a,
        &[
            close("09L", Reason::Storm),
            close("09R", Reason::Storm),
            depart("BIG", "A388", 0),
            land("SMALL", "B738", 0),
        ],
    );
    let out = advance(&mut a, 10 * MS_PER_MINUTE, 1_000);
    assert_eq!(movements(&out), [("SMALL", "18", 0)]);
    send(&mut a, &[open("09L", Reason::Storm)]);
    let out = advance(&mut a, 20 * MS_PER_MINUTE, 1_000);
    assert_eq!(movements(&out), [("BIG", "09L", 600_000)]);
}

// ---------------------------------------------------------------------------
// Aspect 3: runway exit time.
// ---------------------------------------------------------------------------

#[test]
fn a_departure_waits_for_the_arrival_to_turn_off() {
    // A medium arrival occupies the runway for 50 s.
    let mut a = single();
    send(&mut a, &[land("A", "A320", 0), depart("D", "A320", 0)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(times(&out), [0, 50_000]);
    assert!(matches!(out[0], Output::ApproachStarted { at_ms: 0, .. }));
    assert!(matches!(
        out[1],
        Output::Landed {
            vacated_ms: 50_000,
            ..
        }
    ));
}

#[test]
fn an_arrival_waits_for_the_departure_to_lift_off() {
    // A heavy's take-off roll occupies the runway for 50 s.
    let mut a = single();
    send(&mut a, &[depart("D", "B77W", 0), land("A", "A320", 0)]);
    assert_eq!(times(&advance(&mut a, MS_PER_HOUR, 1_000)), [0, 50_000]);
}

#[test]
fn occupancy_depends_on_the_aircraft_and_the_exits() {
    // Light 40 s, medium 50 s, heavy 55 s, super 60 s; plus 5 s on the demo
    // airport's southern runway.
    for (aircraft, expected) in [
        ("PC12", 40_000),
        ("A320", 50_000),
        ("B77W", 55_000),
        ("A388", 60_000),
    ] {
        let mut a = single();
        send(&mut a, &[land("A", aircraft, 0), depart("D", "PC12", 0)]);
        assert_eq!(times(&advance(&mut a, MS_PER_HOUR, 1_000)), [0, expected]);
    }
    let mut a = demo();
    send(
        &mut a,
        &[
            close("09L", Reason::Maintenance),
            land("A", "A320", 0),
            depart("D", "A320", 0),
        ],
    );
    assert_eq!(times(&advance(&mut a, MS_PER_HOUR, 1_000)), [0, 55_000]);
}

#[test]
fn a_runway_holds_one_aircraft_at_a_time() {
    let mut a = single();
    for i in 0..40 {
        let ty = ["A320", "B77W", "PC12", "A388"][i % 4];
        let cmd = if i % 3 == 0 {
            depart(&format!("F{i}"), ty, 0)
        } else {
            land(&format!("F{i}"), ty, 0)
        };
        send(&mut a, &[cmd]);
    }
    let out = advance(&mut a, 3 * MS_PER_HOUR, 1_000);
    let spans: Vec<(Ms, Ms)> = out
        .iter()
        .filter_map(|o| match o {
            Output::Landed {
                at_ms, vacated_ms, ..
            }
            | Output::Departed {
                at_ms, vacated_ms, ..
            } => Some((*at_ms, *vacated_ms)),
            _ => None,
        })
        .collect();
    assert_eq!(spans.len(), 40);
    assert!(spans.windows(2).all(|w| w[1].0 >= w[0].1));
}

// ---------------------------------------------------------------------------
// Aspect 4: emergencies.
// ---------------------------------------------------------------------------

#[test]
fn an_emergency_jumps_the_queue() {
    let mut a = single();
    for i in 0..5 {
        send(&mut a, &[land(&format!("F{i}"), "A320", 0)]);
    }
    let out = send(&mut a, &[emergency("F4", Emergency::PanPan)]);
    assert_eq!(
        out,
        [Output::EmergencyDeclared {
            flight: "F4".into(),
            at_ms: 0,
            kind: Emergency::PanPan
        }]
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(order(&out), ["F4", "F0", "F1", "F2", "F3"]);
    // A pan-pan does not close the runway: gaps stay at 78 833 ms.
    assert!(times(&out).windows(2).all(|w| w[1] - w[0] == 78_833));
}

#[test]
fn a_mayday_goes_ahead_of_a_pan_pan() {
    let mut a = single();
    for i in 0..4 {
        send(&mut a, &[land(&format!("F{i}"), "A320", 0)]);
    }
    send(
        &mut a,
        &[
            emergency("F2", Emergency::PanPan),
            emergency("F3", Emergency::Mayday),
        ],
    );
    assert_eq!(
        order(&advance(&mut a, MS_PER_HOUR, 1_000)),
        ["F3", "F2", "F0", "F1"]
    );
}

#[test]
fn a_pan_pan_can_be_upgraded_but_a_mayday_cannot_be_downgraded() {
    let mut a = single();
    send(&mut a, &[land("F", "A320", 0)]);
    assert_eq!(send(&mut a, &[emergency("F", Emergency::PanPan)]).len(), 1);
    assert_eq!(send(&mut a, &[emergency("F", Emergency::Mayday)]).len(), 1);
    assert_eq!(send(&mut a, &[emergency("F", Emergency::PanPan)]).len(), 0);
    let out = advance(&mut a, MS_PER_MINUTE, 1_000);
    assert!(matches!(
        out[1],
        Output::Landed {
            emergency: Some(Emergency::Mayday),
            ..
        }
    ));
}

#[test]
fn the_runway_is_inspected_after_a_mayday_landing() {
    let mut a = single();
    send(
        &mut a,
        &[
            land("NEXT", "A320", 0),
            depart("DEP", "A320", 0),
            land("MAYDAY", "A320", 0),
            emergency("MAYDAY", Emergency::Mayday),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    // The mayday lands at 0 and turns off at 50 s. The runway is then shut
    // for the 15 minute inspection, until 950 s. The arrival lands then,
    // and the departure follows once it has turned off 50 s later.
    assert_eq!(
        movements(&out),
        [
            ("MAYDAY", "09", 0),
            ("NEXT", "09", 950_000),
            ("DEP", "09", 1_000_000)
        ]
    );
    assert!(out.contains(&Output::RunwayInspection {
        runway: "09/27".into(),
        from_ms: 50_000,
        until_ms: 950_000
    }));
}

#[test]
fn others_keep_moving_until_they_would_delay_the_emergency() {
    // A mayday is ten minutes out. Flights in the queue keep landing every
    // 78 833 ms while each can still be followed by the mayday on time:
    // the last one must land by 600 000 - 78 833 = 521 167 ms. Landings at
    // k * 78 833 fit up to k = 6 (472 998 ms). The mayday then lands at
    // exactly ten minutes, and the rest wait out the inspection.
    let mut a = single();
    for i in 0..10 {
        send(&mut a, &[land(&format!("F{i}"), "A320", 0)]);
    }
    send(
        &mut a,
        &[
            land("MAYDAY", "A320", 10 * MS_PER_MINUTE),
            emergency("MAYDAY", Emergency::Mayday),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    let m = movements(&out);
    assert_eq!(m[6], ("F6", "09", 472_998));
    assert_eq!(m[7], ("MAYDAY", "09", 600_000));
    assert_eq!(m[8], ("F7", "09", 600_000 + 50_000 + 15 * MS_PER_MINUTE));
}

#[test]
fn an_emergency_never_diverts_at_the_hold_limit() {
    // A mayday lands at once and its runway is inspected for three hours:
    // until 50 000 + 10 800 000 = 10 850 000. NORMAL and PAN wait behind it.
    let mut config = AirportConfig::single_runway();
    config.mayday_inspection_ms = 3 * MS_PER_HOUR;
    config.max_arrival_hold_ms = Some(45 * MS_PER_MINUTE);
    let mut a = Airport::new(config).unwrap();
    send(
        &mut a,
        &[
            land("MAYDAY", "A320", 0),
            emergency("MAYDAY", Emergency::Mayday),
            land("NORMAL", "A320", 0),
            land("PAN", "A320", 0),
            emergency("PAN", Emergency::PanPan),
        ],
    );
    let out = advance(&mut a, 2 * MS_PER_HOUR, MS_PER_MINUTE);
    assert_eq!(diverted(&out), [("NORMAL", 45 * MS_PER_MINUTE)]);
    assert_eq!(a.queue_len(), 1);
    // With no runway it could use, it diverts at once.
    let out = send(&mut a, &[close("09", Reason::Storm)]);
    assert_eq!(diverted(&out), [("PAN", 2 * MS_PER_HOUR)]);
}

// ---------------------------------------------------------------------------
// Runways, wind and closures.
// ---------------------------------------------------------------------------

#[test]
fn runways_are_used_into_the_wind() {
    let mut a = demo();
    assert_eq!(a.active_runways(), ["09L", "09R", "18"]);
    // Straight across 18/36: no reason to turn it round.
    let out = send(&mut a, &[wind(270, 10)]);
    assert_eq!(a.active_runways(), ["27R", "27L", "18"]);
    assert_eq!(
        out[1],
        Output::ActiveRunways {
            at_ms: 0,
            runways: vec!["27R".into(), "27L".into(), "18".into()]
        }
    );
    // From 080 at 10 kt: a 9.8 kt tailwind on 27R turns the parallels
    // round, but 18 has only 1.7 kt behind it (10 cos 80) and stays.
    send(&mut a, &[wind(80, 10)]);
    assert_eq!(a.active_runways(), ["09L", "09R", "18"]);
    // From 020: 9.4 kt behind 18 (10 cos 20), 3.4 kt into 09.
    send(&mut a, &[wind(20, 10)]);
    assert_eq!(a.active_runways(), ["09L", "09R", "36"]);
    send(&mut a, &[wind(360, 5)]);
    assert_eq!(a.active_runways(), ["09L", "09R", "36"]);
}

#[test]
fn a_crosswind_over_the_limit_takes_a_runway_out_of_use() {
    let mut a = demo();
    // Southerly at exactly the 25 kt limit: the parallels stay in use.
    send(&mut a, &[wind(180, 25)]);
    assert_eq!(a.active_runways(), ["09L", "09R", "18"]);
    // One knot more and only the north-south runway is left.
    send(&mut a, &[wind(180, 26)]);
    assert_eq!(a.active_runways(), ["18"]);
    send(&mut a, &[wind(350, 40)]);
    assert_eq!(a.active_runways(), ["36"]);
    // 40 kt from 230: 40 degrees off the parallels (crosswind 25.7 kt) and
    // 50 degrees off runway 18 (30.6 kt). Nothing is usable.
    send(&mut a, &[wind(230, 40)]);
    assert!(a.active_runways().is_empty());
    // 36 kt from 230 is 23.1 kt across the parallels and 27.6 kt across 18.
    send(&mut a, &[wind(230, 36)]);
    assert_eq!(a.active_runways(), ["27R", "27L"]);
}

#[test]
fn every_usable_runway_is_in_use() {
    // Two short parallels and a long runway crossing one of them: all three
    // are used, crossing or not.
    let mut config = AirportConfig::new(
        "Cross",
        vec![
            RunwayConfig::new("09L", "27R", 90, 2_000),
            RunwayConfig::new("09R", "27L", 90, 2_000),
            RunwayConfig::new("18", "36", 180, 3_500),
        ],
    );
    config.crossings = vec![("18".into(), "09R".into())];
    let mut a = Airport::new(config).unwrap();
    assert_eq!(a.active_runways(), ["09L", "09R", "18"]);
    // From 240: 8.7 kt behind 09 (10 cos 30), 5 kt into 18.
    send(&mut a, &[wind(240, 10)]);
    assert_eq!(a.active_runways(), ["27R", "27L", "18"]);
    send(&mut a, &[close("18", Reason::Maintenance)]);
    assert_eq!(a.active_runways(), ["27R", "27L"]);
}

#[test]
fn a_new_runway_waits_for_the_crossing_one_to_clear() {
    // An A320 lands on 09L at 0 and is on the runway until 50 s. The next,
    // 78 833 ms behind on 09L, does better on 18, which crosses 09L: it
    // lands as soon as the first has turned off, at 50 000.
    let mut a = demo();
    send(&mut a, &[close("09R", Reason::Maintenance)]);
    send(&mut a, &[land("A", "A320", 0), land("B", "A320", 0)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("A", "09L", 0), ("B", "18", 50_000)]);
}

#[test]
fn nothing_moves_on_a_closed_runway() {
    // The runway reopens by itself at 20 minutes, when the arrival is due.
    let mut a = single();
    send(
        &mut a,
        &[close_until("27", Reason::Storm, 20 * MS_PER_MINUTE)],
    );
    assert!(a.active_runways().is_empty());
    send(
        &mut a,
        &[
            land("A", "A320", 20 * MS_PER_MINUTE),
            depart("D", "A320", 0),
        ],
    );
    assert_eq!(advance(&mut a, 20 * MS_PER_MINUTE - 1, 1_000), []);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(
        out[0],
        Output::RunwayOpened {
            runway: "09/27".into(),
            at_ms: 20 * MS_PER_MINUTE,
            reason: Reason::Storm,
            open: true
        }
    );
    // The departure goes when the runway opens. The arrival flies its
    // approach first: 6 nm at 137 kt is 157 665 ms.
    assert_eq!(times(&out), [1_200_000, 1_200_000 + 157_665]);
}

#[test]
fn overlapping_closures_are_lifted_separately() {
    let mut a = single();
    send(
        &mut a,
        &[
            close("09", Reason::Storm),
            close("09", Reason::Maintenance),
            depart("A", "A320", 0),
        ],
    );
    // Closing twice for the same reason says nothing new.
    assert_eq!(a.apply(&close("09", Reason::Storm)), []);
    advance(&mut a, MS_PER_MINUTE, 1_000);
    let out = send(&mut a, &[open("09", Reason::Storm)]);
    assert!(matches!(
        out[..],
        [Output::RunwayOpened { open: false, .. }]
    ));
    assert_eq!(advance(&mut a, 2 * MS_PER_MINUTE, 1_000), []);
    send(&mut a, &[open("09", Reason::Maintenance)]);
    assert_eq!(times(&advance(&mut a, 3 * MS_PER_MINUTE, 1_000)), [120_000]);
}

#[test]
fn nothing_moves_during_a_ground_stop() {
    let mut a = demo();
    send(&mut a, &[land("A", "A320", 0), land("B", "A320", 0)]);
    send(&mut a, &[stop(Reason::Storm), stop(Reason::Curfew)]);
    assert_eq!(advance(&mut a, 5 * MS_PER_MINUTE, 1_000), []);
    let out = send(&mut a, &[lift(Reason::Storm)]);
    assert!(matches!(
        out[..],
        [Output::GroundStopLifted { clear: false, .. }]
    ));
    assert_eq!(advance(&mut a, 10 * MS_PER_MINUTE, 1_000), []);
    send(&mut a, &[lift(Reason::Curfew)]);
    let out = advance(&mut a, 13 * MS_PER_MINUTE, 1_000);
    assert_eq!(
        movements(&out),
        [("A", "09L", 757_665), ("B", "09R", 757_665)]
    );
}

#[test]
fn parallel_runways_share_the_queue() {
    // Four A320s wanting to land at once. The parallels are independent, so
    // F0 and F1 land together. 18 crosses both, so F2 waits there until
    // both have turned off: 50 000 + 5 000 for 09R's slow exit = 55 000.
    // F3 is 78 833 behind F0 on 09L, but F2 is on 18 until 105 000.
    let mut a = demo();
    for i in 0..4 {
        send(&mut a, &[land(&format!("F{i}"), "A320", 0)]);
    }
    assert_eq!(
        movements(&advance(&mut a, MS_PER_HOUR, 1_000)),
        [
            ("F0", "09L", 0),
            ("F1", "09R", 0),
            ("F2", "18", 55_000),
            ("F3", "09L", 105_000)
        ]
    );
}

// ---------------------------------------------------------------------------
// The queue.
// ---------------------------------------------------------------------------

#[test]
fn flights_are_served_in_the_order_of_the_time_they_asked_for() {
    let mut a = single();
    send(
        &mut a,
        &[
            land("LATE", "A320", 300_000),
            land("EARLY", "A320", 100_000),
            depart("MIDDLE", "A320", 200_000),
        ],
    );
    assert_eq!(
        movements(&advance(&mut a, MS_PER_HOUR, 1_000)),
        [
            ("EARLY", "09", 100_000),
            ("MIDDLE", "09", 200_000),
            ("LATE", "09", 300_000)
        ]
    );
}

#[test]
fn a_flight_cannot_move_before_it_asked() {
    let mut a = single();
    advance(&mut a, MS_PER_MINUTE, 1_000);
    // Asking at one minute for a slot at time zero gets one minute.
    send(&mut a, &[land("A", "A320", 0)]);
    let out = advance(&mut a, 2 * MS_PER_MINUTE, 1_000);
    assert!(matches!(
        out[..],
        [
            Output::ApproachStarted { .. },
            Output::Landed {
                at_ms: 60_000,
                delay_ms: 0,
                ..
            }
        ]
    ));
}

#[test]
fn a_departure_slips_into_a_gap_without_delaying_anyone() {
    // Two A320 arrivals want 0 s and 200 s. A departure filed after them
    // wants 60 s. The runway is free from 50 s; the departure needs 40 s
    // and so fits well before the second arrival.
    let mut a = single();
    send(
        &mut a,
        &[
            land("A1", "A320", 0),
            land("A2", "A320", 200_000),
            depart("D", "A320", 60_000),
        ],
    );
    assert_eq!(
        movements(&advance(&mut a, MS_PER_HOUR, 1_000)),
        [("A1", "09", 0), ("D", "09", 60_000), ("A2", "09", 200_000)]
    );
}

#[test]
fn an_arrival_with_no_runway_diverts_when_its_time_comes() {
    let mut a = demo();
    send(
        &mut a,
        &[close("09L", Reason::Storm), close("09R", Reason::Storm)],
    );
    // The A380 cannot use the short runway and the long ones stay shut. It
    // is checked when the clock reaches the time it asked for, however the
    // clock ticks.
    send(&mut a, &[land("BIG", "A388", 5 * MS_PER_MINUTE)]);
    send(&mut a, &[depart("DEP", "A388", 5 * MS_PER_MINUTE)]);
    let out = advance(&mut a, 3 * MS_PER_HOUR, 7 * MS_PER_MINUTE);
    assert_eq!(
        out,
        [Output::Diverted {
            flight: "BIG".into(),
            at_ms: 5 * MS_PER_MINUTE,
            delay_ms: 0,
            reason: DivertReason::NoRunway
        }]
    );
    // Departures wait on the ground for as long as it takes.
    assert_eq!(a.queue_len(), 1);
    assert_eq!(a.stats().diverted, 1);
}

#[test]
fn bad_commands_are_rejected_and_change_nothing() {
    let mut a = single();
    send(&mut a, &[land("A", "A320", 0)]);
    let before = a.fingerprint();
    let rejected = |a: &mut Airport, command: Command| match &a.apply(&command)[..] {
        [Output::Rejected { reason, .. }] => *reason,
        other => panic!("expected a rejection, got {other:?}"),
    };
    assert_eq!(
        rejected(&mut a, land("A", "B738", 0)),
        RejectReason::DuplicateFlight
    );
    assert_eq!(
        rejected(&mut a, depart("B", "ZZZZ", 0)),
        RejectReason::UnknownAircraft
    );
    assert_eq!(
        rejected(&mut a, close("04", Reason::Storm)),
        RejectReason::UnknownRunway
    );
    assert_eq!(
        rejected(&mut a, emergency("NOBODY", Emergency::Mayday)),
        RejectReason::UnknownFlight
    );
    assert_eq!(rejected(&mut a, wind(361, 10)), RejectReason::InvalidWind);
    assert_eq!(a.stats().rejected, 5);
    assert_eq!(a.queue_len(), 1);
    // Only the count of rejections has changed.
    assert_ne!(a.fingerprint(), before);
    // A flight that has landed cannot declare an emergency or come back.
    advance(&mut a, MS_PER_MINUTE, 1_000);
    assert_eq!(
        rejected(&mut a, emergency("A", Emergency::Mayday)),
        RejectReason::UnknownFlight
    );
    assert_eq!(
        rejected(&mut a, land("A", "A320", 0)),
        RejectReason::DuplicateFlight
    );
}

#[test]
fn time_never_goes_backwards() {
    let mut a = single();
    advance(&mut a, MS_PER_MINUTE, 1_000);
    let before = a.fingerprint();
    assert_eq!(a.apply(&Command::AdvanceTime { now_ms: 5 }), []);
    assert_eq!(a.now_ms(), MS_PER_MINUTE);
    assert_eq!(a.fingerprint(), before);
}

// ---------------------------------------------------------------------------
// Done-when: the same commands give the same fingerprint.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_same_commands_give_the_same_fingerprint() {
    let scenario = airport::scenario::demo(42, 6, 40, 40);
    let first = airport::scenario::run(&scenario).unwrap();
    let second = airport::scenario::run(&scenario).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.end.fingerprint, second.end.fingerprint);

    // Fingerprints agree after every single command, not just at the end.
    let mut a = Airport::new(scenario.airport.clone()).unwrap();
    let mut b = Airport::new(scenario.airport.clone()).unwrap();
    for command in &scenario.commands {
        assert_eq!(a.apply(command), b.apply(command));
        assert_eq!(a.fingerprint(), b.fingerprint());
    }

    let other = airport::scenario::run(&airport::scenario::demo(43, 6, 40, 40)).unwrap();
    assert_ne!(first.end.fingerprint, other.end.fingerprint);
}

#[test]
fn the_fingerprint_covers_the_whole_state() {
    let base = || {
        let mut a = demo();
        send(&mut a, &[land("A", "A320", MS_PER_HOUR)]);
        a
    };
    let reference = base().fingerprint();
    assert_eq!(base().fingerprint(), reference);
    for command in [
        Command::AdvanceTime { now_ms: 1 },
        land("B", "A320", MS_PER_HOUR),
        emergency("A", Emergency::PanPan),
        close("18", Reason::Storm),
        wind(90, 1),
        stop(Reason::Storm),
    ] {
        let mut a = base();
        a.apply(&command);
        assert_ne!(a.fingerprint(), reference, "{command:?} left no trace");
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_demo_shows_a_little_of_everything() {
    let result = airport::scenario::run(&airport::scenario::demo(1, 6, 40, 40)).unwrap();
    let count = |f: fn(&Output) -> bool| result.outputs.iter().filter(|o| f(o)).count();
    assert!(count(|o| matches!(o, Output::Landed { .. })) > 150);
    assert!(count(|o| matches!(o, Output::Departed { .. })) > 150);
    assert_eq!(count(|o| matches!(o, Output::RunwayClosed { .. })), 1);
    assert_eq!(count(|o| matches!(o, Output::RunwayInspection { .. })), 1);
    assert!(count(|o| matches!(o, Output::ActiveRunways { .. })) >= 4);
    assert!(result.end.queue.is_empty(), "the queue drains by the end");
    let stats = result.end.stats;
    assert_eq!(stats.accepted, 480);
    assert_eq!(
        stats.accepted,
        stats.landed + stats.departed + stats.diverted
    );
}

#[test]
fn times_past_the_cap_are_rejected() {
    use airport::data::{MAX_FILING_AHEAD_MS, MAX_TIME_MS};
    let rejected = |a: &mut Airport, command: Command| match &a.apply(&command)[..] {
        [Output::Rejected { reason, .. }] => *reason,
        other => panic!("expected a rejection, got {other:?}"),
    };
    // Default demo airport: arrivals hold at most 45 minutes, so a request
    // at u64::MAX used to overflow `ready_ms + hold` on the next tick.
    let mut a = demo();
    assert_eq!(
        rejected(&mut a, land("A", "A320", u64::MAX)),
        RejectReason::InvalidTime
    );
    // 120 hours ahead is the most a flight plan may be filed in advance.
    assert!(matches!(
        a.apply(&land("B", "A320", MAX_FILING_AHEAD_MS))[..],
        [Output::Accepted { .. }]
    ));
    assert_eq!(
        rejected(&mut a, depart("C", "A320", MAX_FILING_AHEAD_MS + 1)),
        RejectReason::InvalidTime
    );
    // The clock itself stops at about 100 years.
    assert_eq!(
        rejected(&mut a, Command::AdvanceTime { now_ms: u64::MAX }),
        RejectReason::InvalidTime
    );
    assert_eq!(a.now_ms(), 0);
    a.apply(&Command::AdvanceTime {
        now_ms: MAX_TIME_MS,
    });
    assert_eq!(a.now_ms(), MAX_TIME_MS);
    a.check_invariants();
}

// ---------------------------------------------------------------------------
// Commands that change nothing.
// ---------------------------------------------------------------------------

fn stop(reason: Reason) -> Command {
    stop_only(reason, StopScope::All)
}

fn stop_only(reason: Reason, scope: StopScope) -> Command {
    Command::GroundStop { reason, scope }
}

fn lift(reason: Reason) -> Command {
    Command::LiftGroundStop { reason }
}

fn at(now_ms: Ms) -> Command {
    Command::AdvanceTime { now_ms }
}

/// Applies `command` and checks it said nothing and left no trace.
fn assert_no_trace(a: &mut Airport, command: &Command) {
    let before = a.fingerprint();
    assert_eq!(a.apply(command), [], "{command:?} said something");
    assert_eq!(a.fingerprint(), before, "{command:?} left a trace");
}

#[test]
fn a_command_that_changes_nothing_says_nothing_and_leaves_no_trace() {
    let mut a = demo();
    send(
        &mut a,
        &[close("18", Reason::Storm), stop(Reason::Storm), wind(0, 5)],
    );
    for command in [
        close("18", Reason::Storm),
        open("18", Reason::Other),
        stop(Reason::Storm),
        lift(Reason::Other),
        wind(360, 5),
        at(a.now_ms()),
    ] {
        assert_no_trace(&mut a, &command);
    }
}

#[test]
fn undoing_a_change_restores_the_fingerprint() {
    let mut a = demo();
    let start = a.fingerprint();
    for (change, undo) in [
        (close("18", Reason::Storm), open("36", Reason::Storm)),
        (stop(Reason::Curfew), lift(Reason::Curfew)),
        (
            close("09L", Reason::Incident),
            open("27R", Reason::Incident),
        ),
    ] {
        send(&mut a, &[change.clone(), undo]);
        assert_eq!(a.fingerprint(), start, "{change:?} was not undone");
    }
}

#[test]
fn advancing_to_the_same_time_twice_does_nothing_more() {
    let mut a = single();
    for i in 0..5 {
        send(&mut a, &[land(&format!("F{i}"), "A320", 0)]);
    }
    assert!(!a.apply(&at(100_000)).is_empty());
    assert_no_trace(&mut a, &at(100_000));
}

// ---------------------------------------------------------------------------
// Emergencies, inspections and holding.
// ---------------------------------------------------------------------------

fn queue_order(a: &Airport) -> Vec<String> {
    a.snapshot().queue.into_iter().map(|q| q.flight).collect()
}

#[test]
fn declaring_the_same_emergency_again_changes_nothing() {
    let mut a = single();
    send(
        &mut a,
        &[
            land("X", "A320", 0),
            land("Y", "A320", 0),
            emergency("X", Emergency::PanPan),
            emergency("Y", Emergency::PanPan),
        ],
    );
    assert_eq!(queue_order(&a), ["X", "Y"]);
    assert_no_trace(&mut a, &emergency("X", Emergency::PanPan));
    assert_eq!(queue_order(&a), ["X", "Y"]);
}

#[test]
fn a_downgrade_changes_nothing() {
    let mut a = single();
    send(
        &mut a,
        &[land("X", "A320", 0), emergency("X", Emergency::Mayday)],
    );
    assert_no_trace(&mut a, &emergency("X", Emergency::PanPan));
}

#[test]
fn a_pan_pan_goes_first_but_closes_nothing() {
    let mut a = single();
    send(
        &mut a,
        &[
            land("A", "A320", 0),
            land("P", "A320", 0),
            emergency("P", Emergency::PanPan),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("P", "09", 0), ("A", "09", 78_833)]);
    assert!(
        !out.iter()
            .any(|o| matches!(o, Output::RunwayInspection { .. }))
    );
}

#[test]
fn no_inspection_when_the_airport_sets_none() {
    let mut config = AirportConfig::single_runway();
    config.mayday_inspection_ms = 0;
    let mut a = Airport::new(config).unwrap();
    send(
        &mut a,
        &[
            land("M", "A320", 0),
            emergency("M", Emergency::Mayday),
            land("N", "A320", 0),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert!(out.iter().any(|o| matches!(
        o,
        Output::Landed {
            at_ms: 0,
            emergency: Some(Emergency::Mayday),
            ..
        }
    )));
    assert!(
        !out.iter()
            .any(|o| matches!(o, Output::RunwayInspection { .. }))
    );
    // The next arrival follows at the normal A320 gap.
    assert_eq!(times(&out), [0, 78_833]);
}

#[test]
fn a_mayday_departure_closes_nothing() {
    let mut a = single();
    send(
        &mut a,
        &[depart("D", "A320", 0), emergency("D", Emergency::Mayday)],
    );
    let out = advance(&mut a, MS_PER_MINUTE, 1_000);
    assert!(matches!(
        out[..],
        [Output::Departed {
            at_ms: 0,
            emergency: Some(Emergency::Mayday),
            ..
        }]
    ));
}

#[test]
fn an_inspection_holds_the_crossing_runway_too() {
    // The inspection covers the pavement the two runways share, so the
    // crossing runway waits for it as well. A mayday lands on 27R at 0 and
    // clears at 50 s; the inspection runs to 950 s. At 1 s a southerly gale
    // leaves only runway 18, which crosses 27R. The E190 lands on 18 when
    // the inspection ends, not at 50 s when 27R was physically clear.
    let mut a = demo();
    send(
        &mut a,
        &[
            wind(270, 10),
            land("M", "A320", 0),
            emergency("M", Emergency::Mayday),
        ],
    );
    let out = advance(&mut a, 1_000, 1_000);
    assert_eq!(movements(&out), [("M", "27R", 0)]);
    send(&mut a, &[wind(180, 30), land("E", "E190", 1_000)]);
    assert_eq!(a.active_runways(), ["18"]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("E", "18", 950_000)]);
}

/// Five A320s ready at 0 on the single runway, holding at most two gaps.
fn holding_airport() -> Airport {
    let mut config = AirportConfig::single_runway();
    config.max_arrival_hold_ms = Some(2 * 78_833);
    let mut a = Airport::new(config).unwrap();
    for i in 0..5 {
        send(&mut a, &[land(&format!("F{i}"), "A320", 0)]);
    }
    a
}

fn diverted(outputs: &[Output]) -> Vec<(&str, Ms)> {
    outputs
        .iter()
        .filter_map(|o| match o {
            Output::Diverted { flight, at_ms, .. } => Some((flight.as_str(), *at_ms)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_flight_may_land_exactly_at_its_limit_but_not_after() {
    let mut a = holding_airport();
    let out = advance(&mut a, 400_000, 1_000);
    assert_eq!(times(&out), [0, 78_833, 157_666]);
    assert_eq!(diverted(&out), [("F3", 157_666), ("F4", 157_666)]);
}

#[test]
fn diversion_times_do_not_depend_on_the_tick() {
    let fine = advance(&mut holding_airport(), 400_000, 1_000);
    let coarse = holding_airport().apply(&at(400_000));
    assert_eq!(fine, coarse);
}

#[test]
fn arrivals_divert_during_a_ground_stop() {
    let mut a = demo();
    send(&mut a, &[stop(Reason::Storm), land("A", "A320", 0)]);
    let out = advance(&mut a, 46 * MS_PER_MINUTE, 1_000);
    assert_eq!(diverted(&out), [("A", 45 * MS_PER_MINUTE)]);
}

#[test]
fn a_flight_about_to_divert_holds_no_one_else_up() {
    // Arrivals hold for at most 100 s. The C172 would have to wait 618 863
    // ms behind the A380 (8 nm on a 6 nm final at 65 kt, behind 138 kt), so
    // it will divert and claims no slot. The A320 asking for 600 000 ms
    // lands then, rather than 78 833 ms behind the C172's slot.
    let mut config = AirportConfig::single_runway();
    config.max_arrival_hold_ms = Some(100_000);
    let mut a = Airport::new(config).unwrap();
    send(
        &mut a,
        &[
            land("BIG", "A388", 0),
            land("SMALL", "C172", 0),
            land("NEXT", "A320", 600_000),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("BIG", "09", 0), ("NEXT", "09", 600_000)]);
    assert_eq!(diverted(&out), [("SMALL", 100_000)]);
}

#[test]
fn a_request_for_the_past_is_ready_now() {
    let mut a = single();
    advance(&mut a, 100_000, 100_000);
    send(&mut a, &[land("A", "A320", 5)]);
    let out = advance(&mut a, 200_000, 1_000);
    assert!(matches!(
        out[..],
        [
            Output::ApproachStarted { .. },
            Output::Landed {
                at_ms: 100_000,
                delay_ms: 0,
                ..
            }
        ]
    ));
}

// ---------------------------------------------------------------------------
// Wind.
// ---------------------------------------------------------------------------

#[test]
fn every_runway_out_of_limits_diverts_arrivals_and_holds_departures() {
    let mut a = single();
    let out = send(&mut a, &[wind(0, 26)]);
    assert!(out.contains(&Output::ActiveRunways {
        at_ms: 0,
        runways: vec![]
    }));
    let out = send(&mut a, &[land("A", "A320", 0), depart("D", "A320", 0)]);
    assert_eq!(diverted(&out), [("A", 0)]);
    assert_eq!(advance(&mut a, 600_000, 1_000), []);
    let out = send(&mut a, &[wind(0, 25)]);
    assert!(out.contains(&Output::ActiveRunways {
        at_ms: 600_000,
        runways: vec!["09".into()]
    }));
    let out = advance(&mut a, 800_000, 1_000);
    assert_eq!(movements(&out), [("D", "09", 600_000)]);
}

#[test]
fn a_crosswind_exactly_on_the_limit_is_allowed() {
    let mut a = single();
    let out = send(&mut a, &[wind(0, 25)]);
    assert!(matches!(out[..], [Output::WindChanged { .. }]));
    assert_eq!(a.active_runways(), ["09"]);
}

#[test]
fn turning_the_runway_round_does_not_reset_separation() {
    let mut a = single();
    send(
        &mut a,
        &[wind(270, 11), land("A", "A320", 0), land("B", "A320", 0)],
    );
    assert_eq!(movements(&advance(&mut a, 1_000, 1_000)), [("A", "27", 0)]);
    let out = send(&mut a, &[wind(90, 11)]);
    assert!(out.contains(&Output::ActiveRunways {
        at_ms: 1_000,
        runways: vec!["09".into()]
    }));
    // B was on approach to 27, now with 11 kt behind it, and goes around,
    // which takes 12 minutes, so
    // it lands on 09 at 1 000 + 720 000 ms, well clear of A.
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("B", "09", 721_000)]);
}

fn gusting(direction_deg: u16, speed_kt: u16, gust_kt: u16) -> Command {
    Command::SetWind {
        direction_deg,
        speed_kt,
        gust_kt: Some(gust_kt),
    }
}

fn wind_changes(outputs: &[Output]) -> usize {
    outputs
        .iter()
        .filter(|o| matches!(o, Output::WindChanged { .. }))
        .count()
}

#[test]
fn a_light_wind_either_side_of_straight_across_changes_nothing() {
    let mut a = single();
    for _ in 0..5 {
        for direction in [179, 181] {
            let out = send(&mut a, &[wind(direction, 1)]);
            assert_eq!(out.len(), 1);
            assert_eq!(wind_changes(&out), 1);
            assert_eq!(a.active_runways(), ["09"]);
        }
    }
}

/// A lands on 09 at 300 000; at 200 000 the wind swings from 090 to 270
/// at `speed_kt` in 30 degree steps. Returns what each step said.
fn swing_round(speed_kt: u16) -> (Airport, Vec<Vec<Output>>) {
    let mut a = single();
    send(&mut a, &[land("A", "A320", 300_000)]);
    advance(&mut a, 200_000, 1_000);
    let steps = (1..=6)
        .map(|step| send(&mut a, &[wind(90 + step * 30, speed_kt)]))
        .collect();
    (a, steps)
}

fn turned(outputs: &[Output]) -> bool {
    outputs
        .iter()
        .any(|o| matches!(o, Output::ActiveRunways { .. }))
}

#[test]
fn the_runway_turns_round_once_and_a_plane_on_approach_lands() {
    // The tailwind on 09 at 10 kt: 120 and 150 none, 180 none (straight
    // across), 210 exactly 5 kt (10 cos 60), 240 8.7 kt, 270 10 kt. It
    // turns at 240, and A, never more than 10 kt behind, lands on 09.
    let (mut a, steps) = swing_round(10);
    let turns: Vec<bool> = steps.iter().map(|s| turned(s)).collect();
    assert_eq!(turns, [false, false, false, false, true, false]);
    assert_eq!(a.active_runways(), ["27"]);
    assert!(steps.iter().all(|s| went_around(s).is_empty()));
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("A", "09", 300_000)]);
}

#[test]
fn at_eleven_knots_the_plane_on_approach_goes_around() {
    // At 11 kt, 210 is 5.5 kt behind 09, so it turns there; at 270 A has
    // 11 kt behind it and goes around, landing on 27 12 minutes later.
    let (mut a, steps) = swing_round(11);
    let turns: Vec<bool> = steps.iter().map(|s| turned(s)).collect();
    assert_eq!(turns, [false, false, false, true, false, false]);
    let around: Vec<usize> = steps.iter().map(|s| went_around(s).len()).collect();
    assert_eq!(around, [0, 0, 0, 0, 0, 1]);
    assert_eq!(
        went_around(&steps[5]),
        [("A", GoAroundReason::RunwayChanged)]
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("A", "27", 920_000)]);
}

#[test]
fn nothing_goes_ahead_of_a_landing_on_the_old_end() {
    // A lands on 09 at 300 000 and is on the runway for 50 s. The runway
    // turns to 27 at 200 000; D, ready at once, waits until A is off.
    let mut a = single();
    send(&mut a, &[land("A", "A320", 300_000)]);
    advance(&mut a, 200_000, 1_000);
    send(&mut a, &[wind(270, 10), depart("D", "A320", 200_000)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(
        movements(&out),
        [("A", "09", 300_000), ("D", "27", 350_000)]
    );
}

#[test]
fn gusts_count_for_crosswinds_and_tailwinds() {
    let mut a = single();
    // From 270 at 4 kt, 09 has 4 kt behind it, within the 5 kt allowed.
    send(&mut a, &[wind(270, 4)]);
    assert_eq!(a.active_runways(), ["09"]);
    // Gusting 6 kt it is not.
    send(&mut a, &[gusting(270, 4, 6)]);
    assert_eq!(a.active_runways(), ["27"]);
    // Straight across at 20 kt is within the 25 kt limit; gusting 26 kt
    // is not.
    send(&mut a, &[gusting(0, 20, 25)]);
    assert_eq!(a.active_runways(), ["27"]);
    send(&mut a, &[gusting(0, 20, 26)]);
    assert!(a.active_runways().is_empty());
    // A gust below the wind is refused; one equal to it is not.
    let out = a.apply(&gusting(0, 20, 19));
    assert!(matches!(
        &out[..],
        [Output::Rejected {
            reason: RejectReason::InvalidWind,
            ..
        }]
    ));
    assert_eq!(wind_changes(&send(&mut a, &[gusting(0, 20, 20)])), 1);
}

#[test]
fn near_parallel_runways_face_the_way_the_first_listed_does() {
    // 09/27 and 10/28, 10 degrees apart, with a 45 kt crosswind limit.
    // From 180 at 40 kt there is no tailwind on 27, but 6.9 kt behind 28
    // (40 cos 80). Alone, 10/28 would turn round; beside 09/27 it follows.
    let runways = |names: &[(&str, &str, u16)]| {
        let runways = names
            .iter()
            .map(|(low, high, heading)| {
                let mut runway = RunwayConfig::new(low, high, *heading, 3_500);
                runway.crosswind_limit_kt = 45;
                runway
            })
            .collect();
        Airport::new(AirportConfig::new("Near", runways)).unwrap()
    };
    let mut pair = runways(&[("09", "27", 90), ("10", "28", 100)]);
    let mut alone = runways(&[("10", "28", 100)]);
    for a in [&mut pair, &mut alone] {
        send(a, &[wind(270, 10)]);
        send(a, &[wind(180, 40)]);
    }
    assert_eq!(pair.active_runways(), ["27", "28"]);
    assert_eq!(alone.active_runways(), ["10"]);
}

#[test]
fn in_calm_air_the_demo_uses_the_low_end_of_every_runway() {
    assert_eq!(demo().active_runways(), ["09L", "09R", "18"]);
}

// ---------------------------------------------------------------------------
// Ground stops and curfews.
// ---------------------------------------------------------------------------

#[test]
fn movements_resume_only_when_every_ground_stop_is_lifted() {
    let mut a = single();
    send(
        &mut a,
        &[
            stop(Reason::Storm),
            stop(Reason::Curfew),
            land("A", "A320", 0),
        ],
    );
    advance(&mut a, 10_000, 1_000);
    let out = send(&mut a, &[lift(Reason::Storm)]);
    assert!(matches!(
        out[..],
        [Output::GroundStopLifted { clear: false, .. }]
    ));
    assert_eq!(advance(&mut a, 20_000, 1_000), []);
    let out = send(&mut a, &[lift(Reason::Curfew)]);
    assert!(matches!(
        out[..],
        [Output::GroundStopLifted { clear: true, .. }]
    ));
    // Its approach starts when the last stop is lifted and takes 157 665 ms.
    let out = advance(&mut a, 200_000, 1_000);
    assert!(matches!(
        out[..],
        [
            Output::ApproachStarted { at_ms: 20_000, .. },
            Output::Landed {
                at_ms: 177_665,
                delay_ms: 177_665,
                ..
            }
        ]
    ));
}

#[test]
fn nothing_moves_during_a_curfew() {
    use airport::scenario::{Scenario, Timed, run, script};
    use airport::{MS_PER_DAY, policy};
    let mut timed = policy::curfew(23 * MS_PER_HOUR, 6 * MS_PER_HOUR, 2 * MS_PER_DAY);
    for h in 0..48 {
        let earliest_ms = h * MS_PER_HOUR + 30 * MS_PER_MINUTE;
        timed.push(Timed {
            at_ms: earliest_ms,
            command: depart(&format!("D{h}"), "A320", earliest_ms),
        });
    }
    let result = run(&Scenario {
        airport: AirportConfig::single_runway(),
        commands: script(timed, 5_000, 3 * MS_PER_DAY),
    })
    .unwrap();
    let departed = times(&result.outputs);
    assert_eq!(departed.len(), 48);
    let curfews = [
        23 * MS_PER_HOUR..30 * MS_PER_HOUR,
        47 * MS_PER_HOUR..54 * MS_PER_HOUR,
    ];
    for t in &departed {
        assert!(!curfews.iter().any(|c| c.contains(t)), "departed at {t}");
    }
    // The six before the first curfew go on time.
    for (h, t) in departed.iter().take(6).enumerate() {
        assert_eq!(*t, h as Ms * MS_PER_HOUR + 30 * MS_PER_MINUTE);
    }
    assert!(result.end.queue.is_empty());
}

// ---------------------------------------------------------------------------
// The tick is not part of the run.
// ---------------------------------------------------------------------------

/// A heavy lands at 0; a light arrival must then wait 363 269 ms behind it;
/// a departure wants 100 000 ms.
fn tick_example() -> Airport {
    let mut a = single();
    send(
        &mut a,
        &[
            land("L", "B77W", 0),
            land("F", "PC12", 0),
            depart("G", "A320", 100_000),
        ],
    );
    a
}

#[test]
fn the_tick_does_not_change_the_run() {
    // The departure slips into the gap ahead of F (40 s on the runway, long
    // before 363 269 ms). The clock steps from one decision to the next, so
    // one coarse step reaches 100 000 ms before F's approach starts at
    // 363 269 - 254 118 = 109 151 ms (6 nm at 85 kt is 254 117.6 ms), and
    // decides the same as fine ticks.
    let fine = advance(&mut tick_example(), 500_000, 1_000);
    let expected = [("L", "09", 0), ("G", "09", 100_000), ("F", "09", 363_269)];
    assert_eq!(movements(&fine), expected);
    let coarse = tick_example().apply(&at(500_000));
    assert_eq!(movements(&coarse), expected);
    assert!(coarse.contains(&Output::ApproachStarted {
        flight: "F".into(),
        runway: "09".into(),
        at_ms: 109_151,
        lands_ms: 363_269
    }));
}

#[test]
fn the_worked_examples_of_the_approach_design() {
    // One runway, A320s filed at 0. An approach is 6 nm at 137 kt:
    // 157 664.2 ms, rounded up to 157 665 ms.
    let approach = |out: &[Output], flight: &str| {
        out.iter()
            .find_map(|o| match o {
                Output::ApproachStarted {
                    flight: f,
                    at_ms,
                    lands_ms,
                    ..
                } if f == flight => Some((*at_ms, *lands_ms)),
                _ => None,
            })
            .unwrap()
    };
    // A lands from 600 000: its approach starts 157 665 ms before.
    let mut a = single();
    send(&mut a, &[land("A", "A320", 600_000)]);
    let out = a.apply(&at(MS_PER_HOUR));
    assert_eq!(approach(&out, "A"), (442_335, 600_000));

    // D departs from 590 000 and is airborne 40 s later, at 630 000. A
    // lands behind it then, so its approach starts at 472 335.
    let mut a = single();
    send(
        &mut a,
        &[depart("D", "A320", 590_000), land("A", "A320", 600_000)],
    );
    let out = a.apply(&at(MS_PER_HOUR));
    assert_eq!(times(&out), [590_000, 630_000]);
    assert_eq!(approach(&out, "A"), (472_335, 630_000));

    // A ground stop until 300 000: the approach starts then.
    let mut a = single();
    send(&mut a, &[stop(Reason::Storm), land("A", "A320", 100_000)]);
    a.apply(&at(300_000));
    send(&mut a, &[lift(Reason::Storm)]);
    let out = a.apply(&at(MS_PER_HOUR));
    assert_eq!(approach(&out, "A"), (300_000, 457_665));
}

#[test]
fn a_mayday_makes_a_plane_on_approach_go_around() {
    // A is due at 300 000 and starts its approach at 142 335. E is due at
    // 330 000 and declares a mayday at 200 000. E starts its approach at
    // once and lands at 200 000 + 157 665 = 357 665, which is too close
    // behind A (78 833 ms), so A goes around. E turns off 50 s later and
    // the runway is inspected for 15 minutes, until 1 307 665, when A
    // lands.
    let mut a = single();
    send(
        &mut a,
        &[land("A", "A320", 300_000), land("E", "A320", 330_000)],
    );
    let out = advance(&mut a, 200_000, 1_000);
    assert!(out.contains(&Output::ApproachStarted {
        flight: "A".into(),
        runway: "09".into(),
        at_ms: 142_335,
        lands_ms: 300_000
    }));
    send(&mut a, &[emergency("E", Emergency::Mayday)]);
    let out = advance(&mut a, 2 * MS_PER_HOUR, 1_000);
    assert_eq!(
        out[..2],
        [
            Output::ApproachStarted {
                flight: "E".into(),
                runway: "09".into(),
                at_ms: 200_000,
                lands_ms: 357_665
            },
            Output::WentAround {
                flight: "A".into(),
                runway: "09".into(),
                at_ms: 200_000,
                reason: GoAroundReason::Emergency
            }
        ]
    );
    assert_eq!(
        movements(&out),
        [("E", "09", 357_665), ("A", "09", 1_307_665)]
    );
    assert!(out.contains(&Output::RunwayInspection {
        runway: "09/27".into(),
        from_ms: 407_665,
        until_ms: 1_307_665
    }));
}

// ---------------------------------------------------------------------------
// Snapshots, clones and the demo.
// ---------------------------------------------------------------------------

#[test]
fn a_snapshot_describes_the_state() {
    let mut a = demo();
    send(
        &mut a,
        &[
            land("A", "A320", 0),
            land("B", "A320", 0),
            emergency("B", Emergency::PanPan),
        ],
    );
    let snapshot = a.snapshot();
    let queue: Vec<(&str, Option<Emergency>)> = snapshot
        .queue
        .iter()
        .map(|q| (q.flight.as_str(), q.emergency))
        .collect();
    assert_eq!(queue, [("B", Some(Emergency::PanPan)), ("A", None)]);
    let cross = &snapshot.runways[2];
    assert_eq!(cross.name, "18/36");
    assert_eq!(cross.active_end.as_deref(), Some("18"));
    assert!(
        snapshot
            .runways
            .iter()
            .all(|r| r.inspection_until_ms.is_none())
    );
    assert_eq!(snapshot.fingerprint, format!("{:016x}", a.fingerprint()));
    assert_eq!(snapshot.fingerprint.len(), 16);

    // An inspection shows while it is under way, and not after.
    let mut a = single();
    send(
        &mut a,
        &[land("M", "A320", 0), emergency("M", Emergency::Mayday)],
    );
    advance(&mut a, 1_000, 1_000);
    assert_eq!(a.snapshot().runways[0].inspection_until_ms, Some(950_000));
    advance(&mut a, 950_000, 50_000);
    assert_eq!(a.snapshot().runways[0].inspection_until_ms, None);
}

#[test]
fn a_clone_is_independent() {
    let original = demo();
    let mut copy = original.clone();
    assert_eq!(copy, original);
    let before = original.fingerprint();
    copy.apply(&land("A", "A320", 0));
    assert_eq!(original.fingerprint(), before);
    assert_ne!(copy, original);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_demo_never_sends_a_command_that_is_refused() {
    for seed in 0..40 {
        let result = airport::scenario::run(&airport::scenario::demo(seed, 6, 45, 45)).unwrap();
        assert_eq!(result.end.stats.rejected, 0, "seed {seed}");
    }
}

// ---------------------------------------------------------------------------
// Go-arounds and closures.
// ---------------------------------------------------------------------------

/// Two parallel runways far apart, so neither affects the other.
fn two_runways() -> Airport {
    Airport::new(AirportConfig::new(
        "Two",
        vec![
            RunwayConfig::new("09L", "27R", 90, 3_500),
            RunwayConfig::new("09R", "27L", 90, 3_500),
        ],
    ))
    .unwrap()
}

fn went_around(outputs: &[Output]) -> Vec<(&str, GoAroundReason)> {
    outputs
        .iter()
        .filter_map(|o| match o {
            Output::WentAround { flight, reason, .. } => Some((flight.as_str(), *reason)),
            _ => None,
        })
        .collect()
}

#[test]
fn closing_a_runway_sends_its_plane_round_to_the_other() {
    // An A320 is due on each runway at 300 000 and starts its approach at
    // 300 000 - 157 665 = 142 335. Closing 09L at 200 000 sends its plane
    // round: it can land again 12 minutes later, at 920 000, on 09R.
    let mut a = two_runways();
    send(
        &mut a,
        &[land("A", "A320", 300_000), land("B", "A320", 300_000)],
    );
    advance(&mut a, 200_000, 1_000);
    let out = send(&mut a, &[close("09L", Reason::Incident)]);
    assert_eq!(went_around(&out), [("A", GoAroundReason::RunwayClosed)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(
        movements(&out),
        [("B", "09R", 300_000), ("A", "09R", 920_000)]
    );
    // Its delay still counts from the time it asked for.
    assert!(out.iter().any(|o| matches!(
        o,
        Output::Landed {
            delay_ms: 620_000,
            ..
        }
    )));
}

#[test]
fn a_low_fuel_plane_that_goes_around_declares_a_pan_pan_and_lands_first() {
    // 09L is too short for a B738, so sixteen of them, all asking for 0,
    // use 09R one behind the other: 3 nm at 144 kt is 75 000 ms, so F12 is
    // due at 900 000. A, an A320 that can hold for only 10 minutes, asks for
    // 300 000 and takes 09L, on approach from 142 335.
    //
    // 09L closes at 200 000. A goes round and could be back at 200 000 +
    // 720 000 = 920 000, past its limit of 300 000 + 600 000. It has burnt
    // the fuel to go elsewhere, so it declares a pan-pan instead of
    // diverting, and takes 09R at 920 000: 78 833 behind F11 at 825 000
    // (3 nm at 137 kt) is 903 833, early enough. F12, which asked before A,
    // now lands behind it: 3 nm at 144 kt after 920 000 is 995 000.
    let mut config = AirportConfig::new(
        "Two",
        vec![
            RunwayConfig::new("09L", "27R", 90, 2_100),
            RunwayConfig::new("09R", "27L", 90, 3_500),
        ],
    );
    config.max_arrival_hold_ms = None;
    let mut a = Airport::new(config).unwrap();
    for i in 0..16 {
        send(&mut a, &[land(&format!("F{i}"), "B738", 0)]);
    }
    send(
        &mut a,
        &[land_holding("A", "A320", 300_000, 10 * MS_PER_MINUTE)],
    );
    let mut out = advance(&mut a, 200_000, 1_000);
    let closed = send(&mut a, &[close("09L", Reason::Incident)]);
    assert_eq!(went_around(&closed), [("A", GoAroundReason::RunwayClosed)]);
    assert_eq!(
        closed.last(),
        Some(&Output::EmergencyDeclared {
            flight: "A".into(),
            at_ms: 200_000,
            kind: Emergency::PanPan,
        })
    );
    assert_eq!(diverted(&closed), []);
    out.extend(advance(&mut a, MS_PER_HOUR, 1_000));
    let landed = movements(&out);
    let near: Vec<_> = landed
        .iter()
        .filter(|m| ["F11", "A", "F12"].contains(&m.0))
        .collect();
    assert_eq!(
        near,
        [
            &("F11", "09R", 825_000),
            &("A", "09R", 920_000),
            &("F12", "09R", 995_000)
        ]
    );
}

#[test]
fn a_plane_with_its_own_fuel_diverts_when_that_runs_out() {
    // The airport lets planes hold for 45 minutes, but B can hold for only
    // 2 minutes. Behind A, B could land at 78 833, but it diverts at
    // 120 000. C, with as much fuel as it likes, waits as long as it must.
    let mut config = AirportConfig::single_runway();
    config.max_arrival_hold_ms = Some(45 * MS_PER_MINUTE);
    let mut a = Airport::new(config).unwrap();
    send(
        &mut a,
        &[
            land("A", "A320", 0),
            emergency("A", Emergency::Mayday),
            land_holding("B", "A320", 0, 2 * MS_PER_MINUTE),
            land_holding("C", "A320", 0, 24 * MS_PER_HOUR),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(diverted(&out), [("B", 120_000)]);
    // The inspection after A's mayday runs from 50 000 to 950 000.
    assert_eq!(movements(&out), [("A", "09", 0), ("C", "09", 950_000)]);
    let snapshot_holds: Vec<Option<Ms>> = {
        let mut b = Airport::new(AirportConfig::single_runway()).unwrap();
        send(
            &mut b,
            &[
                land_holding("D", "A320", 60_000, MS_PER_MINUTE),
                land("E", "A320", 60_000),
            ],
        );
        b.snapshot().queue.iter().map(|q| q.diverts_ms).collect()
    };
    assert_eq!(snapshot_holds, [Some(120_000), None]);
}

#[test]
fn a_plane_cannot_say_it_holds_for_more_than_a_day() {
    let mut a = single();
    let out = a.apply(&land_holding("A", "A320", 0, 24 * MS_PER_HOUR + 1));
    assert!(matches!(
        out[..],
        [Output::Rejected {
            reason: RejectReason::InvalidTime,
            ..
        }]
    ));
    assert_eq!(a.queue_len(), 0);
}

#[test]
fn turning_the_runway_round_sends_a_plane_on_approach_round() {
    let mut a = single();
    send(&mut a, &[land("A", "A320", 300_000)]);
    advance(&mut a, 200_000, 1_000);
    // 11 kt behind it on 09 is more than a plane on approach may have.
    let out = send(&mut a, &[wind(270, 11)]);
    assert_eq!(went_around(&out), [("A", GoAroundReason::RunwayChanged)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("A", "27", 920_000)]);
}

#[test]
fn after_going_around_a_plane_flies_a_long_final_all_over_again() {
    // A 50 nm final at the PC12's 85 kt takes 50 * 3 600 000 / 85 =
    // 2 117 648 ms, longer than the 12 minute go-around. P, due at
    // 3 000 000, starts its approach at 882 352 and goes around at 900 000:
    // it lands a whole final later, at 3 017 648, not before it asked.
    let mut config = AirportConfig::single_runway();
    config.final_approach_nm = 50;
    let mut a = Airport::new(config).unwrap();
    send(&mut a, &[land("P", "PC12", 3_000_000)]);
    advance(&mut a, 900_000, 900_000);
    let out = send(&mut a, &[stop(Reason::Storm), lift(Reason::Storm)]);
    assert_eq!(went_around(&out), [("P", GoAroundReason::Stopped)]);
    let out = advance(&mut a, 10_000_000, 60_000);
    assert_eq!(movements(&out), [("P", "09", 3_017_648)]);
}

#[test]
fn a_ground_stop_sends_a_plane_on_approach_round() {
    let mut a = single();
    send(&mut a, &[land("A", "A320", 300_000)]);
    advance(&mut a, 200_000, 1_000);
    let out = send(&mut a, &[stop(Reason::Storm)]);
    assert_eq!(went_around(&out), [("A", GoAroundReason::Stopped)]);
    advance(&mut a, 250_000, 1_000);
    send(&mut a, &[lift(Reason::Storm)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("A", "09", 920_000)]);
}

#[test]
fn a_mayday_on_approach_sends_the_plane_behind_round_for_the_inspection() {
    // A is due at 300 000 and B 78 833 ms behind it, at 378 833; both are
    // on approach by 250 000. A declares a mayday: it turns off at 350 000
    // and the runway is inspected until 1 250 000, which covers B. B goes
    // round, can land again at 250 000 + 720 000 = 970 000, and lands when
    // the inspection ends.
    let mut a = single();
    send(
        &mut a,
        &[land("A", "A320", 300_000), land("B", "A320", 300_000)],
    );
    advance(&mut a, 250_000, 1_000);
    assert_eq!(a.approach_count(), 2);
    let out = send(&mut a, &[emergency("A", Emergency::Mayday)]);
    assert_eq!(went_around(&out), [("B", GoAroundReason::Inspection)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(
        movements(&out),
        [("A", "09", 300_000), ("B", "09", 1_250_000)]
    );
}

#[test]
fn closing_every_runway_diverts_what_is_in_the_air_and_holds_the_rest() {
    // Five A320s ask for 0 on the single runway, 78 833 ms apart. By
    // 100 000, F0 and F1 have landed, F2 and F3 are on approach and F4 is
    // holding. The runway closes until 1 000 000: those three divert, the
    // ones on approach without going around first. The departure goes at
    // exactly the reopening time, and the arrival due later still lands.
    let mut a = single();
    for i in 0..5 {
        send(&mut a, &[land(&format!("F{i}"), "A320", 0)]);
    }
    send(
        &mut a,
        &[depart("D", "A320", 0), land("L", "A320", 1_200_000)],
    );
    let out = advance(&mut a, 100_000, 1_000);
    assert_eq!(times(&out), [0, 78_833]);
    assert_eq!(a.approach_count(), 2);
    let out = send(&mut a, &[close_until("09", Reason::Storm, 1_000_000)]);
    assert_eq!(
        diverted(&out),
        [("F4", 100_000), ("F2", 100_000), ("F3", 100_000)]
    );
    assert!(went_around(&out).is_empty());
    let out = advance(&mut a, MS_PER_HOUR, 7 * MS_PER_MINUTE);
    assert_eq!(
        movements(&out),
        [("D", "09", 1_000_000), ("L", "09", 1_200_000)]
    );
    assert_eq!(a.stats().diverted, 3);
}

#[test]
fn a_closure_needs_a_reopening_time_after_the_clock_and_within_a_day() {
    let mut a = single();
    advance(&mut a, MS_PER_MINUTE, 1_000);
    for reopens_ms in [0, MS_PER_MINUTE, MS_PER_MINUTE + MS_PER_DAY + 1] {
        assert!(matches!(
            a.apply(&close_until("09", Reason::Storm, reopens_ms))[..],
            [Output::Rejected {
                reason: RejectReason::InvalidTime,
                ..
            }]
        ));
    }
    assert_eq!(a.active_runways(), ["09"]);
    let longest = MS_PER_MINUTE + MS_PER_DAY;
    let out = send(&mut a, &[close_until("09", Reason::Storm, longest)]);
    assert_eq!(
        out[0],
        Output::RunwayClosed {
            runway: "09/27".into(),
            at_ms: MS_PER_MINUTE,
            reason: Reason::Storm,
            reopens_ms: longest
        }
    );
    // The same time again says nothing; a new time replaces it.
    assert_no_trace(&mut a, &close_until("09", Reason::Storm, longest));
    let out = send(
        &mut a,
        &[close_until("09", Reason::Storm, 2 * MS_PER_MINUTE)],
    );
    assert!(matches!(
        out[..],
        [Output::RunwayClosed {
            reopens_ms: 120_000,
            ..
        }]
    ));
    let out = advance(&mut a, 3 * MS_PER_MINUTE, MS_PER_HOUR);
    assert_eq!(
        out[0],
        Output::RunwayOpened {
            runway: "09/27".into(),
            at_ms: 120_000,
            reason: Reason::Storm,
            open: true
        }
    );
    assert_eq!(a.active_runways(), ["09"]);
}

// ---------------------------------------------------------------------------
// Gates and taxiing.
// ---------------------------------------------------------------------------

/// Runway 09/27, 3 500 m, centred on the origin, and one terminal of
/// `gates` gates 700 m east of it: a 90 713 ms taxi
/// (700 * 3 600 000 / (15 * 1 852) = 90 712.7). Turnarounds take an hour.
fn gated(gates: u16) -> Airport {
    let mut config = AirportConfig::new(
        "Gated",
        vec![RunwayConfig::new("09", "27", 90, 3_500).at(0, 0)],
    );
    config.max_arrival_hold_ms = None;
    config.ground = Some(GroundConfig::new(&[(700, 0)], gates));
    Airport::new(config).unwrap()
}

fn set_gates(terminal: &str, gates: u16) -> Command {
    Command::SetGates {
        terminal: terminal.into(),
        gates,
    }
}

/// `(flight, what, time)` of every ground event, in output order.
fn ground_events(outputs: &[Output]) -> Vec<(&str, String, Ms)> {
    outputs
        .iter()
        .filter_map(|o| match o {
            Output::GateAssigned {
                flight,
                gate,
                at_ms,
                ..
            } => Some((flight.as_str(), format!("gate {gate}"), *at_ms)),
            Output::Parked {
                flight,
                gate,
                at_ms,
                ..
            } => Some((flight.as_str(), format!("parked {gate}"), *at_ms)),
            Output::LeftGate {
                flight,
                gate,
                at_ms,
                ..
            } => Some((flight.as_str(), format!("left {gate}"), *at_ms)),
            Output::WaitingForGate { flight, at_ms } => {
                Some((flight.as_str(), "waiting".to_owned(), *at_ms))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_third_arrival_waits_for_the_first_to_leave() {
    // A320s land at 0, 300 000 and 600 000 and are clear 50 000 ms later.
    // A and B take the two gates and park 90 713 ms after that; each stays
    // an hour. C finds both gates taken, so it waits until A leaves at
    // 140 713 + 3 600 000 = 3 740 713, then taxis to gate 1.
    // C leaves an hour after parking, at 7 431 426.
    let mut a = gated(2);
    send(
        &mut a,
        &[
            land("A", "A320", 0),
            land("B", "A320", 300_000),
            land("C", "A320", 600_000),
        ],
    );
    let out = advance(&mut a, 5 * MS_PER_HOUR, 60_000);
    assert_eq!(times(&out), [0, 300_000, 600_000]);
    let events = ground_events(&out);
    let expected: Vec<(&str, String, Ms)> = vec![
        ("A", "gate 1".into(), 50_000),
        ("A", "parked 1".into(), 140_713),
        ("B", "gate 2".into(), 350_000),
        ("B", "parked 2".into(), 440_713),
        ("C", "waiting".into(), 650_000),
        ("A", "left 1".into(), 3_740_713),
        ("C", "gate 1".into(), 3_740_713),
        ("C", "parked 1".into(), 3_831_426),
        ("B", "left 2".into(), 4_040_713),
        ("C", "left 1".into(), 7_431_426),
    ];
    assert_eq!(events, expected);
}

#[test]
fn closed_gates_park_nobody_new_and_reopening_clears_the_line_in_order() {
    // With every gate shut, all three wait as they clear the runway. At
    // 1 000 000 two gates open: A and B take them at once, in the order
    // they joined the line, and C takes gate 1 when A leaves, at
    // 1 000 000 + 90 713 + 3 600 000 = 4 690 713.
    let mut a = gated(2);
    let out = send(&mut a, &[set_gates("T1", 0)]);
    assert_eq!(
        out,
        [Output::GatesChanged {
            terminal: "T1".into(),
            at_ms: 0,
            gates: 0
        }]
    );
    send(
        &mut a,
        &[
            land("A", "A320", 0),
            land("B", "A320", 300_000),
            land("C", "A320", 600_000),
        ],
    );
    let out = advance(&mut a, 1_000_000, 60_000);
    let waits: Vec<(&str, String, Ms)> = vec![
        ("A", "waiting".into(), 50_000),
        ("B", "waiting".into(), 350_000),
        ("C", "waiting".into(), 650_000),
    ];
    assert_eq!(ground_events(&out), waits);
    assert_eq!(a.snapshot().ground.unwrap().waiting, ["A", "B", "C"]);
    let out = send(&mut a, &[set_gates("T1", 2)]);
    assert_eq!(
        ground_events(&out),
        [
            ("A", "gate 1".into(), 1_000_000),
            ("B", "gate 2".into(), 1_000_000)
        ]
    );
    let out = advance(&mut a, 6 * MS_PER_HOUR, 60_000);
    assert!(ground_events(&out).contains(&("C", "gate 1".into(), 4_690_713)));
    assert!(a.snapshot().ground.unwrap().waiting.is_empty());
}

#[test]
fn a_plane_at_a_gate_that_closes_stays_until_it_leaves() {
    // A parks at gate 1 at 140 713. The gate closes under it; A still
    // leaves at 3 740 713, and B, clear at 350 000, waits all along.
    let mut a = gated(1);
    send(&mut a, &[land("A", "A320", 0), land("B", "A320", 300_000)]);
    advance(&mut a, 200_000, 60_000);
    send(&mut a, &[set_gates("T1", 0)]);
    let out = advance(&mut a, 5 * MS_PER_HOUR, 60_000);
    let events: Vec<(&str, String, Ms)> = vec![
        ("B", "waiting".into(), 350_000),
        ("A", "left 1".into(), 3_740_713),
    ];
    assert_eq!(ground_events(&out), events);
}

#[test]
fn bad_gate_commands_are_rejected() {
    let mut a = gated(2);
    for (command, reason) in [
        (set_gates("T9", 1), RejectReason::UnknownTerminal),
        (set_gates("T1", 201), RejectReason::TooManyGates),
    ] {
        assert!(matches!(
            a.apply(&command)[..],
            [Output::Rejected { reason: r, .. }] if r == reason
        ));
    }
    assert!(matches!(
        single().apply(&set_gates("T1", 1))[..],
        [Output::Rejected {
            reason: RejectReason::UnknownTerminal,
            ..
        }]
    ));
    // The same number again says nothing.
    assert_no_trace(&mut a, &set_gates("T1", 2));
}

/// Parallel runways 09L/27R and 09R/27L, 3 500 m, centred 700 m north and
/// south of the origin, and terminal T1 at (-1 000, 600). Taking off to
/// the east, the planes start from the west thresholds, (-1 750, 700) and
/// (-1 750, -700): 850 m from the terminal to 09L, a taxi of
/// 850 * 3 600 000 / 27 780 = 110 151.2, so 110 152 ms; and 2 050 m to
/// 09R, 265 658.7, so 265 659 ms.
fn gated_parallels() -> Airport {
    let mut config = AirportConfig::new(
        "Gated parallels",
        vec![
            RunwayConfig::new("09L", "27R", 90, 3_500).at(0, 700),
            RunwayConfig::new("09R", "27L", 90, 3_500).at(0, -700),
        ],
    );
    config.ground = Some(GroundConfig::new(&[(-1_000, 600)], 10));
    Airport::new(config).unwrap()
}

/// `(flight, runway, at, ready)` of every pushback and reroute.
fn taxis(outputs: &[Output]) -> Vec<(&str, &str, Ms, Ms)> {
    outputs
        .iter()
        .filter_map(|o| match o {
            Output::PushedBack {
                flight,
                runway,
                at_ms,
                ready_ms,
            }
            | Output::Rerouted {
                flight,
                runway,
                at_ms,
                ready_ms,
            } => Some((flight.as_str(), runway.as_str(), *at_ms, *ready_ms)),
            _ => None,
        })
        .collect()
}

#[test]
fn departures_spread_over_the_runways_by_taxi_time_and_queue() {
    // Each departure already heading for a runway adds a minute to it. 09L
    // costs 110 152, then 170 152, then 230 152, then 290 152, which is more
    // than 09R's 265 659. Each reaches its runway after 4 minutes' start-up
    // and its taxi: 240 000 + 110 152 = 350 152 for 09L.
    let mut a = gated_parallels();
    let out = send(
        &mut a,
        &[
            depart("D1", "A320", 0),
            depart("D2", "A320", 0),
            depart("D3", "A320", 0),
            depart("D4", "A320", 0),
        ],
    );
    assert_eq!(
        taxis(&out),
        [
            ("D1", "09L", 0, 350_152),
            ("D2", "09L", 0, 350_152),
            ("D3", "09L", 0, 350_152),
            ("D4", "09R", 0, 505_659),
        ]
    );
    let out = advance(&mut a, MS_PER_HOUR, 60_000);
    let firsts: Vec<_> = movements(&out)
        .into_iter()
        .filter(|m| m.0 == "D1" || m.0 == "D4")
        .collect();
    assert_eq!(firsts, [("D1", "09L", 350_152), ("D4", "09R", 505_659)]);
    // Its delay counts from when it reached the runway.
    assert!(out.iter().any(|o| matches!(
        o,
        Output::Departed { flight, delay_ms: 0, .. } if flight == "D1"
    )));
}

#[test]
fn a_departure_stays_at_its_stand_until_a_runway_is_open() {
    // Both runways shut until 600 000: the departure pushes back then, and
    // reaches 09L at 600 000 + 240 000 + 110 152 = 950 152.
    let mut a = gated_parallels();
    send(
        &mut a,
        &[
            close_until("09L", Reason::Storm, 600_000),
            close_until("09R", Reason::Storm, 600_000),
            depart("D", "A320", 0),
        ],
    );
    assert_eq!(a.snapshot().ground.unwrap().stands.len(), 1);
    // Not yet pushed back, so it cannot declare an emergency.
    assert!(matches!(
        a.apply(&emergency("D", Emergency::Mayday))[..],
        [Output::Rejected {
            reason: RejectReason::UnknownFlight,
            ..
        }]
    ));
    let out = advance(&mut a, MS_PER_HOUR, 60_000);
    assert_eq!(taxis(&out), [("D", "09L", 600_000, 950_152)]);
    assert_eq!(movements(&out), [("D", "09L", 950_152)]);
}

#[test]
fn a_departure_whose_runway_closes_taxis_on_to_another() {
    // D heads for 09L, due at 350 152. At 100 000 09L closes, so it taxis
    // on from 09L's threshold to 09R's, 1 400 m: 5 040 000 000 / 27 780 =
    // 181 425.5, so 181 426 ms, and arrives at 350 152 + 181 426 = 531 578.
    let mut a = gated_parallels();
    send(&mut a, &[depart("D", "A320", 0)]);
    advance(&mut a, 100_000, 60_000);
    let out = send(&mut a, &[close("09L", Reason::Incident)]);
    assert_eq!(taxis(&out), [("D", "09R", 100_000, 531_578)]);
    let out = advance(&mut a, MS_PER_HOUR, 60_000);
    assert_eq!(movements(&out), [("D", "09R", 531_578)]);
}

#[test]
fn a_departure_with_nowhere_to_go_waits_and_goes_when_a_runway_opens() {
    // 09R closes, then 09L while D is on its way there, so D waits at 09L's
    // threshold. When 09R reopens at 1 000 000, D taxis over: 1 000 000 +
    // 181 426.
    let mut a = gated_parallels();
    send(&mut a, &[depart("D", "A320", 0)]);
    advance(&mut a, 100_000, 60_000);
    let out = send(
        &mut a,
        &[
            close_until("09R", Reason::Incident, 1_000_000),
            close_until("09L", Reason::Incident, 2 * MS_PER_HOUR),
        ],
    );
    assert!(taxis(&out).is_empty());
    let out = advance(&mut a, MS_PER_HOUR, 60_000);
    assert_eq!(taxis(&out), [("D", "09R", 1_000_000, 1_181_426)]);
    assert_eq!(movements(&out), [("D", "09R", 1_181_426)]);
}

// ---------------------------------------------------------------------------
// AL6: turnarounds.
// ---------------------------------------------------------------------------

fn land_then(flight: &str, earliest_ms: Ms, onward: &str, leaves_ms: Ms) -> Command {
    Command::RequestLanding {
        flight: flight.into(),
        aircraft: "A320".into(),
        earliest_ms,
        onward: Some(airport::command::Onward {
            flight: onward.into(),
            earliest_ms: leaves_ms,
        }),
        hold_ms: None,
    }
}

/// The onward flight's pushback and take-off: `(pushed back, ready,
/// departed, delay)`.
fn onward_times(outputs: &[Output], onward: &str) -> (Ms, Ms, Ms, Ms) {
    let pushed = outputs.iter().find_map(|o| match o {
        Output::PushedBack {
            flight,
            at_ms,
            ready_ms,
            ..
        } if flight == onward => Some((*at_ms, *ready_ms)),
        _ => None,
    });
    let departed = outputs.iter().find_map(|o| match o {
        Output::Departed {
            flight,
            at_ms,
            delay_ms,
            ..
        } if flight == onward => Some((*at_ms, *delay_ms)),
        _ => None,
    });
    let ((pushed, ready), (departed, delay)) = (pushed.unwrap(), departed.unwrap());
    (pushed, ready, departed, delay)
}

#[test]
fn a_one_hour_stop_on_landings_makes_the_onward_departure_late() {
    // A, an A320, asks to land at 600 000 and leave again as A2 at
    // 4 400 000. Taxi from the terminal at (700, 0) to the 09 threshold at
    // (-1 750, 0) is 2 450 m at 15 kt: ceil(2 450 x 3 600 000 / 27 780)
    // = 317 495 ms, so with 240 000 to start up A2 is due at the runway at
    // 4 400 000 + 557 495 = 4 957 495.
    //
    // Without the stop A lands at 600 000, is clear at 650 000, parks at
    // 650 000 + 90 713 = 740 713 and is turned round at 4 340 713, before
    // A2 may leave: A2 pushes back at 4 400 000, is ready and departs at
    // 4 957 495, on time.
    let mut calm = gated(4);
    send(&mut calm, &[land_then("A", 600_000, "A2", 4_400_000)]);
    let out = advance(&mut calm, 3 * MS_PER_HOUR, 60_000);
    assert_eq!(
        onward_times(&out, "A2"),
        (4_400_000, 4_957_495, 4_957_495, 0)
    );

    // With every movement stopped for the first hour, A starts its 157 665
    // ms approach as the stop lifts and lands at 3 757 665, is clear at
    // 3 807 665 and parks at 3 898 378. Its turnaround ends at 7 498 378,
    // when A2 pushes back; it is ready at 7 498 378 + 557 495 = 8 055 873.
    // A2 is 8 055 873 - 4 957 495 = 3 098 378 ms late: A's 3 157 665 ms
    // less the 59 287 ms its turnaround had to spare.
    let mut stopped = gated(4);
    let out = send(
        &mut stopped,
        &[
            stop(Reason::Storm),
            land_then("A", 600_000, "A2", 4_400_000),
        ],
    );
    let accepted: Vec<&str> = out
        .iter()
        .filter_map(|o| match o {
            Output::Accepted { flight, .. } => Some(flight.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(accepted, ["A", "A2"]);
    let mut out = advance(&mut stopped, MS_PER_HOUR, 60_000);
    out.extend(send(
        &mut stopped,
        &[Command::LiftGroundStop {
            reason: Reason::Storm,
        }],
    ));
    out.extend(advance(&mut stopped, 3 * MS_PER_HOUR, 60_000));
    assert_eq!(
        movements(&out),
        [("A", "09", 3_757_665), ("A2", "09", 8_055_873)]
    );
    let events = ground_events(&out);
    let expected: Vec<(&str, String, Ms)> = vec![
        ("A", "gate 1".into(), 3_807_665),
        ("A", "parked 1".into(), 3_898_378),
        ("A", "left 1".into(), 7_498_378),
    ];
    assert_eq!(events, expected);
    assert_eq!(
        onward_times(&out, "A2"),
        (7_498_378, 8_055_873, 8_055_873, 3_098_378)
    );
    assert_eq!(stopped.stats().departure_delay_ms, 3_098_378);
}

#[test]
fn a_diverted_arrival_cancels_its_onward_flight() {
    // With the only runway closed, A has nowhere to land when its time
    // comes at 600 000, so it diverts and A2 is cancelled at once.
    let mut a = gated(4);
    send(
        &mut a,
        &[
            Command::CloseRunway {
                runway: "09".into(),
                reason: Reason::Storm,
                reopens_ms: 2 * MS_PER_HOUR,
            },
            land_then("A", 600_000, "A2", 4_400_000),
        ],
    );
    // A2 has not pushed back, so no emergency can be declared for it.
    let out = a.apply(&emergency("A2", Emergency::Mayday));
    assert!(matches!(
        &out[..],
        [Output::Rejected {
            reason: RejectReason::UnknownFlight,
            ..
        }]
    ));
    let out = advance(&mut a, MS_PER_HOUR, 60_000);
    assert_eq!(
        out,
        [
            Output::Diverted {
                flight: "A".into(),
                at_ms: 600_000,
                delay_ms: 0,
                reason: DivertReason::NoRunway,
            },
            Output::Cancelled {
                flight: "A2".into(),
                at_ms: 600_000,
            },
        ]
    );
    let stats = a.stats();
    assert_eq!((stats.accepted, stats.diverted, stats.cancelled), (2, 1, 1));
}

#[test]
fn a_bad_onward_flight_refuses_the_whole_request() {
    let rejected = |airport: &mut Airport, command: Command| {
        let before = airport.clone();
        let out = airport.apply(&command);
        let [
            Output::Rejected {
                subject, reason, ..
            },
        ] = &out[..]
        else {
            panic!("{out:?}");
        };
        assert_eq!(airport.stats().accepted, before.stats().accepted);
        (subject.clone(), *reason)
    };
    // No gates to turn round at.
    let mut plain = single();
    assert_eq!(
        rejected(&mut plain, land_then("A", 0, "A2", MS_PER_HOUR)),
        ("A".into(), RejectReason::NoGates)
    );
    let mut a = gated(4);
    send(&mut a, &[depart("D", "A320", MS_PER_HOUR)]);
    // An identifier already used, or the arrival's own.
    assert_eq!(
        rejected(&mut a, land_then("A", 0, "D", MS_PER_HOUR)),
        ("D".into(), RejectReason::DuplicateFlight)
    );
    assert_eq!(
        rejected(&mut a, land_then("A", 0, "A", MS_PER_HOUR)),
        ("A".into(), RejectReason::DuplicateFlight)
    );
    // Too far ahead.
    assert_eq!(
        rejected(&mut a, land_then("A", 0, "A2", 121 * MS_PER_HOUR)),
        ("A2".into(), RejectReason::InvalidTime)
    );
    // Nothing was kept: both identifiers are still free.
    send(&mut a, &[land_then("A", 0, "A2", MS_PER_HOUR)]);
}

// ---------------------------------------------------------------------------
// AL7: runways that affect each other.
// ---------------------------------------------------------------------------

/// 09L/27R at the origin and 09R/27L `apart` metres south, both 3 500 m.
fn parallels(apart: i32) -> Airport {
    parallels_of(apart, 3_500)
}

fn parallels_of(apart: i32, left_m: u32) -> Airport {
    let mut config = AirportConfig::new(
        "Parallels",
        vec![
            RunwayConfig::new("09L", "27R", 90, left_m).at(0, 0),
            RunwayConfig::new("09R", "27L", 90, 3_500).at(0, -apart),
        ],
    );
    config.max_arrival_hold_ms = None;
    Airport::new(config).unwrap()
}

/// Runs `commands` at time 0 and returns every movement in the next hour.
fn moves(airport: &mut Airport, commands: &[Command]) -> Vec<(String, String, Ms)> {
    send(airport, commands);
    movements(&advance(airport, MS_PER_HOUR, 1_000))
        .into_iter()
        .map(|(f, r, t)| (f.to_owned(), r.to_owned(), t))
        .collect()
}

fn owned(list: &[(&str, &str, Ms)]) -> Vec<(String, String, Ms)> {
    list.iter()
        .map(|(f, r, t)| ((*f).to_owned(), (*r).to_owned(), *t))
        .collect()
}

#[test]
fn crossing_runways_take_one_plane_at_a_time() {
    // 18/36 crosses 09/27 at the middle. Each movement waits only for the
    // runway time of the one before on the other runway: an A320 lands in
    // 50 000 ms and takes off in 40 000.
    let crossing = || {
        let mut config = AirportConfig::new(
            "Cross",
            vec![
                RunwayConfig::new("09", "27", 90, 3_500).at(0, 0),
                RunwayConfig::new("18", "36", 180, 3_500).at(0, 0),
            ],
        );
        config.max_arrival_hold_ms = None;
        Airport::new(config).unwrap()
    };
    // Landing then landing: B goes on 18 at 50 000 rather than 78 833
    // behind A on 09.
    let mut a = crossing();
    assert_eq!(
        moves(&mut a, &[land("A", "A320", 0), land("B", "A320", 0)]),
        owned(&[("A", "09", 0), ("B", "18", 50_000)])
    );
    // Take-off then take-off: D2 goes on 18 at 40 000 rather than 60 000
    // behind D1 on 09.
    let mut a = crossing();
    assert_eq!(
        moves(&mut a, &[depart("D1", "A320", 0), depart("D2", "A320", 0)]),
        owned(&[("D1", "09", 0), ("D2", "18", 40_000)])
    );
    // Landing then take-off: 50 000 on either runway; 09 is listed first.
    let mut a = crossing();
    assert_eq!(
        moves(&mut a, &[land("A", "A320", 0), depart("D", "A320", 0)]),
        owned(&[("A", "09", 0), ("D", "09", 50_000)])
    );
    // Take-off then landing: 40 000 on either.
    let mut a = crossing();
    assert_eq!(
        moves(&mut a, &[depart("D", "A320", 0), land("A", "A320", 0)]),
        owned(&[("D", "09", 0), ("A", "09", 40_000)])
    );
}

#[test]
fn close_parallels_separate_approaches_and_departures_but_not_rollouts() {
    // 500 m apart. Landing then landing keeps the 3 nm approach gap, 78 833
    // ms for two A320s, on either runway; 09L is listed first.
    let mut a = parallels(500);
    assert_eq!(
        moves(&mut a, &[land("A", "A320", 0), land("B", "A320", 0)]),
        owned(&[("A", "09L", 0), ("B", "09L", 78_833)])
    );
    // Take-off then take-off keeps the 60 000 ms departure separation.
    let mut a = parallels(500);
    assert_eq!(
        moves(&mut a, &[depart("D1", "A320", 0), depart("D2", "A320", 0)]),
        owned(&[("D1", "09L", 0), ("D2", "09L", 60_000)])
    );
    // Landing then take-off: nothing; the landing rolls out on its own
    // runway while D goes from the other.
    let mut a = parallels(500);
    assert_eq!(
        moves(&mut a, &[land("A", "A320", 0), depart("D", "A320", 0)]),
        owned(&[("D", "09R", 0), ("A", "09L", 0)])
    );
    // Take-off then landing: the landing must be 2 nm out, 2 x 3 600 000 /
    // 137 kt = 52 555 ms. 09L is too short for an A320 here, so A can only
    // use 09R, while the PC12 takes off from 09L. (At one instant the two
    // could go in the other order, landing first, so A asks for 10 000.)
    let mut a = parallels_of(500, 1_500);
    assert_eq!(
        moves(&mut a, &[depart("D", "PC12", 0), land("A", "A320", 10_000)]),
        owned(&[("D", "09L", 0), ("A", "09R", 52_555)])
    );
}

#[test]
fn medium_parallels_separate_only_approaches() {
    // 900 m apart.
    let mut a = parallels(900);
    assert_eq!(
        moves(&mut a, &[land("A", "A320", 0), land("B", "A320", 0)]),
        owned(&[("A", "09L", 0), ("B", "09L", 78_833)])
    );
    let mut a = parallels(900);
    assert_eq!(
        moves(&mut a, &[depart("D1", "A320", 0), depart("D2", "A320", 0)]),
        owned(&[("D1", "09L", 0), ("D2", "09R", 0)])
    );
    let mut a = parallels_of(900, 1_500);
    assert_eq!(
        moves(&mut a, &[depart("D", "PC12", 0), land("A", "A320", 10_000)]),
        owned(&[("D", "09L", 0), ("A", "09R", 10_000)])
    );
}

#[test]
fn independent_parallels_never_wait_for_each_other() {
    // 1 500 m apart.
    let mut a = parallels(1_500);
    assert_eq!(
        moves(&mut a, &[land("A", "A320", 0), land("B", "A320", 0)]),
        owned(&[("A", "09L", 0), ("B", "09R", 0)])
    );
}

/// A PC12 on approach to 09L when an A320, which only 09R is long enough
/// for, declares an emergency: the runways' `apart` decides whether the
/// PC12 must go around. Returns the go-arounds.
fn emergency_beside(apart: i32) -> Vec<Output> {
    let mut a = parallels_of(apart, 1_500);
    send(&mut a, &[land("A", "PC12", 300_000)]);
    advance(&mut a, 100_000, 1_000);
    send(
        &mut a,
        &[
            land("B", "A320", 100_000),
            emergency("B", Emergency::PanPan),
        ],
    );
    let out = advance(&mut a, 101_000, 1_000);
    assert!(
        out.iter().any(|o| matches!(
            o,
            Output::ApproachStarted { flight, runway, lands_ms: 100_000, .. }
                if flight == "B" && runway == "09R"
        )),
        "{out:?}"
    );
    out.into_iter()
        .filter(|o| matches!(o, Output::WentAround { .. }))
        .collect()
}

#[test]
fn an_emergency_breaks_approaches_to_related_runways() {
    // A, a PC12, lands on 09L at 300 000 after a 254 118 ms approach. B
    // files at 100 000 and declares at once, so it may land at once on 09R.
    // On close or medium parallels A must then be an approach gap behind:
    // a light behind a medium needs 5 nm, (6 + 5) nm at 85 kt less 6 nm
    // at 137 kt = 465 883 - 157 665 = 308 218 ms, past 300 000. A goes
    // around. On independent parallels it carries on.
    let around = Output::WentAround {
        flight: "A".into(),
        runway: "09L".into(),
        at_ms: 100_000,
        reason: GoAroundReason::Emergency,
    };
    assert_eq!(emergency_beside(500), std::slice::from_ref(&around));
    assert_eq!(emergency_beside(900), [around]);
    assert_eq!(emergency_beside(1_500), []);
}

// ---------------------------------------------------------------------------
// AL8: runway modes.
// ---------------------------------------------------------------------------

fn mode(runway: &str, mode: RunwayMode) -> Command {
    Command::SetRunwayMode {
        runway: runway.into(),
        mode,
    }
}

#[test]
fn ordinary_flights_use_only_runways_whose_mode_allows_them() {
    // Independent parallels, 09L for landings and 09R for take-offs. Each
    // pair queues on its own runway: B 78 833 behind A, D2 60 000 behind
    // D1, though the other runway is free.
    let mut a = parallels(1_500);
    let out = send(
        &mut a,
        &[
            mode("09L", RunwayMode::Landings),
            mode("27L", RunwayMode::TakeOffs),
        ],
    );
    assert_eq!(
        out,
        [
            Output::RunwayModeChanged {
                runway: "09L/27R".into(),
                at_ms: 0,
                mode: RunwayMode::Landings
            },
            Output::RunwayModeChanged {
                runway: "09R/27L".into(),
                at_ms: 0,
                mode: RunwayMode::TakeOffs
            },
        ]
    );
    assert_eq!(
        moves(
            &mut a,
            &[
                land("A", "A320", 0),
                land("B", "A320", 0),
                depart("D1", "A320", 0),
                depart("D2", "A320", 0),
            ]
        ),
        owned(&[
            ("D1", "09R", 0),
            ("A", "09L", 0),
            ("D2", "09R", 60_000),
            ("B", "09L", 78_833)
        ])
    );
}

#[test]
fn an_emergency_may_use_any_runway() {
    // Both runways take landings only, so D waits until it declares, then
    // goes at once.
    let mut a = parallels(1_500);
    send(
        &mut a,
        &[
            mode("09L", RunwayMode::Landings),
            mode("09R", RunwayMode::Landings),
            depart("D", "A320", 0),
        ],
    );
    assert_eq!(movements(&advance(&mut a, 600_000, 1_000)), []);
    send(&mut a, &[emergency("D", Emergency::PanPan)]);
    let out = advance(&mut a, 601_000, 1_000);
    assert_eq!(movements(&out), [("D", "09L", 600_000)]);
}

#[test]
fn a_change_of_mode_never_breaks_an_approach() {
    // A starts its 157 665 ms approach to 09L at 0. 09L then turns to
    // take-offs only; A lands all the same, and B, asking later, uses 09R.
    let mut a = parallels(1_500);
    send(&mut a, &[land("A", "A320", 157_665)]);
    advance(&mut a, 1_000, 1_000);
    let out = send(&mut a, &[mode("09L", RunwayMode::TakeOffs)]);
    assert_eq!(out.len(), 1);
    send(&mut a, &[land("B", "A320", 200_000)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert!(!out.iter().any(|o| matches!(o, Output::WentAround { .. })));
    assert_eq!(
        movements(&out),
        [("A", "09L", 157_665), ("B", "09R", 200_000)]
    );
}

#[test]
fn with_no_runway_for_landings_arrivals_hold_to_their_limit() {
    // The runway is usable, so A does not divert at once: it holds, and
    // diverts at the 45 minute limit.
    let mut config = AirportConfig::single_runway();
    config.max_arrival_hold_ms = Some(45 * MS_PER_MINUTE);
    let mut a = Airport::new(config).unwrap();
    send(
        &mut a,
        &[mode("27", RunwayMode::TakeOffs), land("A", "A320", 0)],
    );
    let out = advance(&mut a, MS_PER_HOUR, 60_000);
    assert_eq!(
        out,
        [Output::Diverted {
            flight: "A".into(),
            at_ms: 45 * MS_PER_MINUTE,
            delay_ms: 45 * MS_PER_MINUTE,
            reason: DivertReason::HoldLimit,
        }]
    );
}

#[test]
fn a_departure_whose_runway_stops_taking_off_taxis_on_to_another() {
    // As when 09L closes: D heads for 09L, due at 350 152, and at 100 000
    // taxis on to 09R, 181 426 ms further, arriving at 531 578.
    let mut a = gated_parallels();
    send(&mut a, &[depart("D", "A320", 0)]);
    advance(&mut a, 100_000, 60_000);
    let out = send(&mut a, &[mode("09L", RunwayMode::Landings)]);
    assert_eq!(taxis(&out), [("D", "09R", 100_000, 531_578)]);
    let out = advance(&mut a, MS_PER_HOUR, 60_000);
    assert_eq!(movements(&out), [("D", "09R", 531_578)]);
}

#[test]
fn a_departure_waiting_for_a_runway_goes_at_once_when_it_declares() {
    // With no runway taking off, D waits at the start of 09L, where it was
    // heading. A pan-pan may use any runway, so D is ready there at once.
    let mut a = gated_parallels();
    send(&mut a, &[depart("D", "A320", 0)]);
    advance(&mut a, 100_000, 60_000);
    send(
        &mut a,
        &[
            mode("09R", RunwayMode::Landings),
            mode("09L", RunwayMode::Landings),
        ],
    );
    assert_eq!(movements(&advance(&mut a, 600_000, 60_000)), []);
    let out = send(&mut a, &[emergency("D", Emergency::PanPan)]);
    assert_eq!(taxis(&out), [("D", "09L", 600_000, 600_000)]);
    let out = advance(&mut a, MS_PER_HOUR, 60_000);
    assert_eq!(movements(&out), [("D", "09L", 600_000)]);
}

#[test]
fn a_departure_taxiing_to_a_runway_that_turns_round_heads_for_the_new_end() {
    // D pushes back at 0 for 09, whose threshold is 1 750 m west of the
    // centre, 2 450 m from the terminal: 240 000 to start up and
    // 2 450 * 3 600 000 / (15 * 1 852) = 317 495 to taxi, ready at 557 495.
    // At 100 000 the runway turns to 27: D goes on to the 09 threshold,
    // then taxis the 3 500 m runway length to 27's, 453 564 ms more.
    let mut a = gated(5);
    let out = send(&mut a, &[depart("D", "A320", 0)]);
    assert_eq!(taxis(&out), [("D", "09", 0, 557_495)]);
    advance(&mut a, 100_000, 100_000);
    let out = send(&mut a, &[wind(270, 10)]);
    assert_eq!(taxis(&out), [("D", "27", 100_000, 1_011_059)]);
    let out = advance(&mut a, MS_PER_HOUR, 60_000);
    assert_eq!(movements(&out), [("D", "27", 1_011_059)]);
}

#[test]
fn bad_or_repeated_mode_commands() {
    let mut a = single();
    let out = a.apply(&mode("99", RunwayMode::Landings));
    assert!(matches!(
        &out[..],
        [Output::Rejected {
            reason: RejectReason::UnknownRunway,
            ..
        }]
    ));
    assert_eq!(a.apply(&mode("09", RunwayMode::Mixed)), []);
    assert_eq!(a.snapshot().runways[0].mode, RunwayMode::Mixed);
}

// ---------------------------------------------------------------------------
// AL10: stops for arrivals only, departures only, or both.
// ---------------------------------------------------------------------------

#[test]
fn stopping_arrivals_sends_the_plane_round_but_departures_carry_on() {
    // A is due at 300 000 and is on approach by 200 000. D, due at the same
    // time, would have to wait behind A until it turned off at 350 000.
    // Stopping arrivals sends A round, so D goes on time. A can land again
    // 12 minutes after going round, at 200 000 + 720 000 = 920 000, and
    // the stop is lifted before then.
    let mut a = single();
    send(
        &mut a,
        &[land("A", "A320", 300_000), depart("D", "A320", 300_000)],
    );
    advance(&mut a, 200_000, 1_000);
    let out = send(&mut a, &[stop_only(Reason::Storm, StopScope::Arrivals)]);
    assert_eq!(went_around(&out), [("A", GoAroundReason::Stopped)]);
    let mut out = advance(&mut a, 250_000, 1_000);
    out.extend(send(&mut a, &[lift(Reason::Storm)]));
    out.extend(advance(&mut a, MS_PER_HOUR, 1_000));
    assert_eq!(
        movements(&out),
        [("D", "09", 300_000), ("A", "09", 920_000)]
    );
}

#[test]
fn stopped_arrivals_hold_and_divert_only_at_their_limit() {
    // The runways can still be used, so A holds until 45 minutes after the
    // time it asked for rather than diverting at once.
    let mut a = demo();
    send(
        &mut a,
        &[
            stop_only(Reason::Storm, StopScope::Arrivals),
            land("A", "A320", 0),
        ],
    );
    let out = advance(&mut a, 44 * MS_PER_MINUTE, 1_000);
    assert_eq!(diverted(&out), []);
    let out = advance(&mut a, 46 * MS_PER_MINUTE, 1_000);
    assert_eq!(diverted(&out), [("A", 45 * MS_PER_MINUTE)]);
}

#[test]
fn stopping_departures_lets_arrivals_land() {
    // A lands on time at 300 000 and is clear at 350 000. D waits until the
    // stop is lifted at 600 000 and goes then.
    let mut a = single();
    send(
        &mut a,
        &[
            stop_only(Reason::Curfew, StopScope::Departures),
            land("A", "A320", 300_000),
            depart("D", "A320", 300_000),
        ],
    );
    let mut out = advance(&mut a, 600_000, 1_000);
    out.extend(send(&mut a, &[lift(Reason::Curfew)]));
    out.extend(advance(&mut a, MS_PER_HOUR, 1_000));
    assert_eq!(
        movements(&out),
        [("A", "09", 300_000), ("D", "09", 600_000)]
    );
    assert_eq!(went_around(&out), []);
}

#[test]
fn an_emergency_lands_during_any_stop_and_keeps_its_approach() {
    // E (pan-pan) and N both ask for 300 000; N is 78 833 behind E, due at
    // 378 833. At 250 000 both are on approach: E since 142 335 and N since
    // 221 168. Stopping everything sends N round, but E lands on time.
    let mut a = single();
    send(
        &mut a,
        &[
            land("E", "A320", 300_000),
            land("N", "A320", 300_000),
            emergency("E", Emergency::PanPan),
        ],
    );
    advance(&mut a, 250_000, 1_000);
    assert_eq!(a.approach_count(), 2);
    let out = send(&mut a, &[stop(Reason::Storm)]);
    assert_eq!(went_around(&out), [("N", GoAroundReason::Stopped)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("E", "09", 300_000)]);

    // And one that declares while the stop is in force lands too: its
    // approach starts as it declares, at 3 600 000, and takes 157 665 ms.
    let out = send(&mut a, &[emergency("N", Emergency::PanPan)]);
    assert_eq!(out.len(), 1);
    let out = advance(&mut a, 2 * MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("N", "09", 3_757_665)]);
}

#[test]
fn a_new_scope_for_the_same_reason_replaces_the_old_one() {
    let mut a = single();
    let out = send(&mut a, &[stop_only(Reason::Storm, StopScope::Arrivals)]);
    assert_eq!(
        out,
        [Output::GroundStopStarted {
            at_ms: 0,
            reason: Reason::Storm,
            scope: StopScope::Arrivals
        }]
    );
    assert_no_trace(&mut a, &stop_only(Reason::Storm, StopScope::Arrivals));
    let out = send(&mut a, &[stop_only(Reason::Storm, StopScope::Departures)]);
    assert_eq!(
        out,
        [Output::GroundStopStarted {
            at_ms: 0,
            reason: Reason::Storm,
            scope: StopScope::Departures
        }]
    );
    let stops = a.snapshot().ground_stops;
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].scope, StopScope::Departures);
    let out = send(&mut a, &[lift(Reason::Storm)]);
    assert_eq!(
        out,
        [Output::GroundStopLifted {
            at_ms: 0,
            reason: Reason::Storm,
            clear: true
        }]
    );
}

#[test]
fn a_stop_without_a_scope_stops_everything() {
    let command: Command =
        serde_json::from_str(r#"{"type": "ground_stop", "reason": "storm"}"#).unwrap();
    assert_eq!(command, stop(Reason::Storm));
}

/// One gate at (700, 0), turned round in ten minutes.
fn one_quick_gate() -> Airport {
    let mut config = AirportConfig::new(
        "Gated",
        vec![RunwayConfig::new("09", "27", 90, 3_500).at(0, 0)],
    );
    config.max_arrival_hold_ms = None;
    let mut ground = GroundConfig::new(&[(700, 0)], 1);
    ground.turnaround_ms = 10 * MS_PER_MINUTE;
    config.ground = Some(ground);
    Airport::new(config).unwrap()
}

#[test]
fn stopping_departures_keeps_planes_at_their_gates_so_arrivals_wait() {
    // A lands at 0, is clear at 50 000 and parks at gate 1 after a 700 m
    // taxi of 90 713 ms, at 140 713. Its turnaround ends at 740 713, when
    // it would leave as A2 and free the gate before B is clear at
    // 1 050 000. With departures stopped, A2 stays at the gate, so B waits.
    // Lifting the stop at 2 000 000 lets A2 push back and B take the gate,
    // parking at 2 090 713.
    let mut free = one_quick_gate();
    send(
        &mut free,
        &[land_then("A", 0, "A2", 0), land("B", "A320", 1_000_000)],
    );
    let out = advance(&mut free, 2 * MS_PER_HOUR, 60_000);
    assert!(ground_events(&out).contains(&("B", "gate 1".into(), 1_050_000)));

    let mut a = one_quick_gate();
    send(
        &mut a,
        &[
            stop_only(Reason::Storm, StopScope::Departures),
            land_then("A", 0, "A2", 0),
            land("B", "A320", 1_000_000),
        ],
    );
    let mut out = advance(&mut a, 2_000_000, 60_000);
    out.extend(send(&mut a, &[lift(Reason::Storm)]));
    out.extend(advance(&mut a, 2 * MS_PER_HOUR, 60_000));
    let events: Vec<(&str, String, Ms)> = ground_events(&out).into_iter().take(6).collect();
    let expected: Vec<(&str, String, Ms)> = vec![
        ("A", "gate 1".into(), 50_000),
        ("A", "parked 1".into(), 140_713),
        ("B", "waiting".into(), 1_050_000),
        ("A", "left 1".into(), 2_000_000),
        ("B", "gate 1".into(), 2_000_000),
        ("B", "parked 1".into(), 2_090_713),
    ];
    assert_eq!(events, expected);
    // A2 starts up for 240 000 ms and taxis 2 450 m to the 09 threshold in
    // 317 495 ms. It was due there at 557 495 and leaves 2 000 000 late.
    assert_eq!(
        onward_times(&out, "A2"),
        (2_000_000, 2_557_495, 2_557_495, 2_000_000)
    );
}

// ---------------------------------------------------------------------------
// AL12: visibility and wet runways.
// ---------------------------------------------------------------------------

fn conditions(visibility: Visibility, surface: Surface) -> Command {
    Command::SetConditions {
        visibility,
        surface,
    }
}

#[test]
fn low_visibility_spaces_landings_six_miles_apart() {
    // A320 behind A320 has no wake minimum, so the 3 nm radar minimum
    // becomes 6 nm: 6 / 137 h = 157 664.2 ms, rounded up.
    let mut a = single();
    let out = send(&mut a, &[conditions(Visibility::Low, Surface::Dry)]);
    assert_eq!(
        out,
        [Output::ConditionsChanged {
            at_ms: 0,
            visibility: Visibility::Low,
            surface: Surface::Dry,
        }]
    );
    send(&mut a, &[land("A", "A320", 0), land("B", "A320", 0)]);
    assert_eq!(times(&advance(&mut a, MS_PER_HOUR, 1_000)), [0, 157_665]);
}

#[test]
fn low_visibility_leaves_a_wider_wake_gap_alone() {
    // A320 behind A388 needs 7 nm of wake, more than 6, so the gap is the
    // same as in good visibility:
    // (6 + 7) / 137 h - 6 / 138 h = 341 605.8 - 156 521.7 = 185 084.1 ms.
    let mut a = single();
    send(
        &mut a,
        &[
            conditions(Visibility::Low, Surface::Dry),
            land("S", "A388", 0),
            land("M", "A320", 0),
        ],
    );
    assert_eq!(times(&advance(&mut a, MS_PER_HOUR, 1_000)), [0, 185_085]);
}

#[test]
fn a_wet_runway_keeps_a_landing_ten_seconds_longer() {
    // A medium landing occupies the runway for 50 s, 60 s when wet, so the
    // take-off behind it waits until 60 000.
    let mut a = single();
    send(
        &mut a,
        &[
            conditions(Visibility::Good, Surface::Wet),
            land("A", "A320", 0),
            depart("D", "A320", 0),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(times(&out), [0, 60_000]);
    assert!(out.iter().any(|o| matches!(
        o,
        Output::Landed {
            at_ms: 0,
            vacated_ms: 60_000,
            ..
        }
    )));
}

#[test]
fn a_landing_made_on_a_wet_runway_keeps_it_after_it_dries() {
    // A lands on the wet runway at 0 and turns off at 60 000. The runway
    // dries at 1 000, but A is still on it: D, asking for 1 000, waits for
    // 60 000, not the 50 000 a dry landing would need.
    let mut a = single();
    send(
        &mut a,
        &[
            conditions(Visibility::Good, Surface::Wet),
            land("A", "A320", 0),
        ],
    );
    let mut out = advance(&mut a, 1_000, 1_000);
    send(
        &mut a,
        &[
            conditions(Visibility::Good, Surface::Dry),
            depart("D", "A320", 1_000),
        ],
    );
    out.extend(advance(&mut a, MS_PER_HOUR, 1_000));
    assert_eq!(movements(&out), [("A", "09", 0), ("D", "09", 60_000)]);
}

#[test]
fn a_wet_runway_needs_fifteen_percent_more_length() {
    // A B738 needs 2 300 m dry and 2 300 x 1.15 = 2 645 m wet, more than
    // the 2 400 m runway, so an arrival has no runway and diverts as soon as
    // it asks to land. An A320 needs 2 000 x 1.15 = 2 300 m and still lands.
    // A departing B738 waits until the runway dries at 600 000; the A320 has
    // long turned off.
    let config = AirportConfig::new("Short", vec![RunwayConfig::new("09", "27", 90, 2_400)]);
    let mut a = Airport::new(config).unwrap();
    send(&mut a, &[conditions(Visibility::Good, Surface::Wet)]);
    let out = send(
        &mut a,
        &[
            land("B", "B738", 0),
            land("S", "A320", 0),
            depart("D", "B738", 0),
        ],
    );
    assert!(out.contains(&Output::Diverted {
        flight: "B".into(),
        at_ms: 0,
        delay_ms: 0,
        reason: DivertReason::NoRunway,
    }));
    let mut out = advance(&mut a, 600_000, 1_000);
    send(&mut a, &[conditions(Visibility::Good, Surface::Dry)]);
    out.extend(advance(&mut a, MS_PER_HOUR, 1_000));
    assert_eq!(movements(&out), [("S", "09", 0), ("D", "09", 600_000)]);
}

#[test]
fn worse_visibility_sends_round_an_approach_now_too_close() {
    // Two A320s ask for 300 000. A lands then; B is 3 nm behind at 300 000
    // + 78 833 = 378 833. Both are on approach (6 / 137 h = 157 665 ms) by
    // 250 000, when visibility drops: B now needs 6 nm, 157 665 ms, behind
    // A, so it goes round. A carries on. B can land again 12 minutes later,
    // at 250 000 + 720 000 = 970 000.
    let mut a = single();
    send(
        &mut a,
        &[land("A", "A320", 300_000), land("B", "A320", 300_000)],
    );
    let mut out = advance(&mut a, 250_000, 1_000);
    let changed = send(&mut a, &[conditions(Visibility::Low, Surface::Dry)]);
    assert_eq!(went_around(&changed), [("B", GoAroundReason::Conditions)]);
    out.extend(advance(&mut a, MS_PER_HOUR, 1_000));
    assert_eq!(
        movements(&out),
        [("A", "09", 300_000), ("B", "09", 970_000)]
    );
}

#[test]
fn a_runway_too_short_once_wet_sends_its_approach_to_another() {
    // A B738 asking for 300 000 takes 09L, listed first, on approach from
    // 300 000 - 6 / 144 h = 150 000. At 200 000 the runways get wet: 09L's
    // 2 400 m is less than the 2 645 m it now needs, so it goes round and
    // lands on 09R at 200 000 + 720 000 = 920 000, without diverting.
    let mut a = Airport::new(AirportConfig::new(
        "Two",
        vec![
            RunwayConfig::new("09L", "27R", 90, 2_400),
            RunwayConfig::new("09R", "27L", 90, 3_500),
        ],
    ))
    .unwrap();
    send(&mut a, &[land("B", "B738", 300_000)]);
    let mut out = advance(&mut a, 200_000, 1_000);
    assert!(out.iter().any(|o| matches!(
        o,
        Output::ApproachStarted { runway, at_ms: 150_000, .. } if runway == "09L"
    )));
    let changed = send(&mut a, &[conditions(Visibility::Good, Surface::Wet)]);
    assert_eq!(went_around(&changed), [("B", GoAroundReason::Conditions)]);
    assert_eq!(diverted(&changed), []);
    out.extend(advance(&mut a, MS_PER_HOUR, 1_000));
    assert_eq!(movements(&out), [("B", "09R", 920_000)]);
}

#[test]
fn better_conditions_break_no_approach_and_the_same_ones_change_nothing() {
    // Planned 6 nm apart in low visibility: A at 300 000, B at 300 000 +
    // 157 665 = 457 665. Better visibility leaves both where they are.
    let mut a = single();
    send(
        &mut a,
        &[
            conditions(Visibility::Low, Surface::Wet),
            land("A", "A320", 300_000),
            land("B", "A320", 300_000),
        ],
    );
    let mut out = advance(&mut a, 350_000, 1_000);
    assert_eq!(
        a.apply(&conditions(Visibility::Low, Surface::Wet)),
        [],
        "the same conditions again"
    );
    let changed = send(&mut a, &[conditions(Visibility::Good, Surface::Dry)]);
    assert_eq!(went_around(&changed), []);
    out.extend(advance(&mut a, MS_PER_HOUR, 1_000));
    assert_eq!(
        movements(&out),
        [("A", "09", 300_000), ("B", "09", 457_665)]
    );
}

#[test]
fn conditions_are_read_from_json() {
    let command: Command = serde_json::from_str(
        r#"{"type": "set_conditions", "visibility": "low", "surface": "wet"}"#,
    )
    .unwrap();
    assert_eq!(command, conditions(Visibility::Low, Surface::Wet));
}

/// Plays the case of a plane an emergency sends round that then declares a
/// pan-pan, with the clock ticking every `step`.
fn sent_round_short_of_fuel(step: Ms) -> Vec<Output> {
    let mut config = AirportConfig::single_runway();
    config.final_approach_nm = 50;
    let mut a = Airport::new(config).unwrap();
    send(
        &mut a,
        &[
            land_holding("A", "A320", 1_990_000, 0),
            land("E", "A320", 2_000_000),
        ],
    );
    let mut out = advance(&mut a, 700_000, step);
    out.extend(send(&mut a, &[emergency("E", Emergency::PanPan)]));
    out.extend(advance(&mut a, MS_PER_HOUR, step));
    out
}

#[test]
fn a_plane_sent_round_by_an_emergency_that_declares_is_planned_at_once() {
    // A 50 nm final at 137 kt takes 50 / 137 h = 1 313 868.6 ms, longer than
    // going round. A, which cannot hold at all, is on approach from
    // 1 990 000 - 1 313 869 = 676 131. At 700 000 E declares a pan-pan and
    // starts its approach at once, landing at 700 000 + 1 313 869 =
    // 2 013 869, too close ahead of A, which goes round. A is back at
    // 2 013 869, past its limit, so it declares a pan-pan too. It asked
    // before E, so it sorts ahead of it, and must still be planned at
    // 700 000, not whenever the clock next ticks: 3 nm behind E, 78 833 ms,
    // lands at 2 092 702 on an approach from 2 092 702 - 1 313 869 =
    // 778 833.
    for step in [1_000, MS_PER_HOUR] {
        let out = sent_round_short_of_fuel(step);
        assert_eq!(went_around(&out), [("A", GoAroundReason::Emergency)]);
        assert!(out.contains(&Output::EmergencyDeclared {
            flight: "A".into(),
            at_ms: 700_000,
            kind: Emergency::PanPan,
        }));
        assert!(
            out.contains(&Output::ApproachStarted {
                flight: "A".into(),
                runway: "09".into(),
                at_ms: 778_833,
                lands_ms: 2_092_702,
            }),
            "tick {step}: {out:?}"
        );
        assert_eq!(
            movements(&out),
            [("E", "09", 2_013_869), ("A", "09", 2_092_702)]
        );
    }
}

// ---------------------------------------------------------------------------
// Phase 3-4, T5: jets roll on to a far exit.

/// One 3 900 m runway 700 m north of the origin, with jets turning off 75%
/// of the way down, one terminal 300 m east of the origin, and every taxi
/// 600 m longer than it looks.
fn far_exit() -> AirportConfig {
    let mut runway = RunwayConfig::new("09", "27", 90, 3_900).at(0, 700);
    runway.jet_exit_percent = Some(75);
    let mut config = AirportConfig::new("Far exit", vec![runway]);
    let mut ground = GroundConfig::new(&[(300, 0)], 4);
    ground.detour_m = 600;
    config.ground = Some(ground);
    config
}

/// How long `aircraft` is on the runway of `config` and then taxiing in,
/// landing on 09, or on 27 if the wind is from the west.
fn roll_and_taxi(config: &AirportConfig, aircraft: &str, west: bool) -> (Ms, Ms) {
    let mut a = Airport::new(config.clone()).unwrap();
    if west {
        send(&mut a, &[wind(270, 15)]);
    }
    send(&mut a, &[land("L1", aircraft, 0)]);
    let out = advance(&mut a, MS_PER_HOUR, MS_PER_MINUTE);
    let (on, clear) = out
        .iter()
        .find_map(|o| match o {
            Output::Landed {
                runway,
                at_ms,
                vacated_ms,
                ..
            } => {
                assert_eq!(runway, if west { "27" } else { "09" });
                Some((*at_ms, *vacated_ms))
            }
            _ => None,
        })
        .expect("it lands");
    let parks = out
        .iter()
        .find_map(|o| match o {
            Output::GateAssigned {
                at_ms, parks_ms, ..
            } => {
                assert_eq!(*at_ms, clear);
                Some(*parks_ms)
            }
            _ => None,
        })
        .expect("it is given a gate");
    (clear - on, parks - clear)
}

#[test]
fn a_jet_rolls_on_to_the_far_exit_and_taxis_in_from_there() {
    let config = far_exit();
    // An A320 slows from 137 kt, 253 724 m an hour, to 15 m/s, 54 000 m an
    // hour, over 75% of 3 900 m: 2 x 2 925 x 3 600 000 / 307 724, so
    // 68 438 ms, more than a Medium's usual 50 s. From 09 it turns off
    // 975 m east of the centre: 675 + 700 + 600 m at 15 kt, 27 780 m an
    // hour, takes 1 975 x 3 600 000 / 27 780 = 255 939.5 ms. From 27 it
    // turns off 975 m west: 1 275 + 700 + 600 m take 333 693.3 ms.
    assert_eq!(roll_and_taxi(&config, "A320", false), (68_438, 255_940));
    assert_eq!(roll_and_taxi(&config, "A320", true), (68_438, 333_694));
    // An AT76 turns off at the centre from either end: 300 + 700 + 600 m
    // take 207 343.4 ms.
    assert_eq!(roll_and_taxi(&config, "AT76", false), (50_000, 207_344));
    assert_eq!(roll_and_taxi(&config, "AT76", true), (50_000, 207_344));
}

#[test]
fn a_wet_runway_and_a_slow_exit_come_on_top_of_the_long_roll() {
    let mut config = far_exit();
    config.runways[0].exit_extra_ms = 5_000;
    let mut a = Airport::new(config).unwrap();
    send(
        &mut a,
        &[
            Command::SetConditions {
                visibility: Visibility::Good,
                surface: Surface::Wet,
            },
            land("L1", "A320", 0),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, MS_PER_MINUTE);
    let on_it = out.iter().find_map(|o| match o {
        Output::Landed {
            at_ms, vacated_ms, ..
        } => Some(vacated_ms - at_ms),
        _ => None,
    });
    assert_eq!(on_it, Some(68_438 + 5_000 + 10_000));
}

#[test]
fn a_short_runway_never_takes_less_than_the_usual_time() {
    // 75% of 2 000 m is 1 500 m, which an A320 covers in 35.1 s.
    let mut config = far_exit();
    config.runways[0].length_m = 2_000;
    assert_eq!(roll_and_taxi(&config, "A320", false).0, 50_000);
}

#[test]
fn an_airport_without_the_new_settings_is_as_it_was() {
    let mut config = far_exit();
    config.runways[0].jet_exit_percent = None;
    config.ground.as_mut().unwrap().detour_m = 0;
    // 300 + 700 m from the centre take 129 589.6 ms.
    assert_eq!(roll_and_taxi(&config, "A320", false), (50_000, 129_590));
    // A configuration saved before they existed reads as one without them.
    let mut saved = serde_json::to_value(&config).unwrap();
    saved["runways"][0]
        .as_object_mut()
        .unwrap()
        .remove("jet_exit_percent");
    saved["ground"].as_object_mut().unwrap().remove("detour_m");
    let read: AirportConfig = serde_json::from_value(saved).unwrap();
    assert_eq!(read, config);
}

#[test]
fn an_exit_or_a_detour_outside_its_limits_is_refused() {
    for percent in [0, 49, 101] {
        let mut config = far_exit();
        config.runways[0].jet_exit_percent = Some(percent);
        assert!(config.validate().is_err(), "{percent}%");
    }
    let mut config = far_exit();
    config.ground.as_mut().unwrap().detour_m = 20_001;
    assert!(config.validate().is_err());
}

// ---------------------------------------------------------------------------
// Phase 3-4, T6: maydays that stop on the runway.

/// `config` with maydays allowed to stand on a runway for 15 minutes.
fn stopping(mut config: AirportConfig) -> Airport {
    config.max_mayday_stop_ms = 15 * MS_PER_MINUTE;
    Airport::new(config).unwrap()
}

#[test]
fn a_mayday_that_stops_keeps_the_runway_until_it_moves_off() {
    let mut a = stopping(AirportConfig::single_runway());
    send(
        &mut a,
        &[
            land("NEXT", "A320", 0),
            land("MAYDAY", "A320", 0),
            mayday_stopping("MAYDAY", 10 * MS_PER_MINUTE),
        ],
    );
    let standing = |a: &Airport| {
        let runway = a.snapshot().runways[0].clone();
        assert!(runway.inspection_until_ms.is_some());
        assert_eq!(runway.inspection_waits, a.now_ms() < 650_000);
        runway.standing.map(|s| (s.flight, s.runway))
    };
    let stopped = Some(("MAYDAY".to_owned(), "09".to_owned()));
    // It lands at 0, comes to a stop at 50 s, and stands there for ten
    // minutes, until 650 s. The 15 minute inspection then runs to 1 550 s,
    // when the arrival behind it lands.
    let mut out = advance(&mut a, 49_000, 1_000);
    assert_eq!(standing(&a), None);
    out.extend(advance(&mut a, 50_000, 1_000));
    assert_eq!(standing(&a), stopped);
    out.extend(advance(&mut a, 649_000, 1_000));
    assert_eq!(standing(&a), stopped);
    out.extend(advance(&mut a, 650_000, 1_000));
    assert_eq!(standing(&a), None);
    out.extend(advance(&mut a, MS_PER_HOUR, 1_000));
    assert!(out.contains(&Output::Landed {
        flight: "MAYDAY".into(),
        aircraft: "A320".into(),
        runway: "09".into(),
        at_ms: 0,
        vacated_ms: 650_000,
        stopped_ms: 600_000,
        delay_ms: 0,
        emergency: Some(Emergency::Mayday),
    }));
    assert!(out.contains(&Output::RunwayInspection {
        runway: "09/27".into(),
        from_ms: 650_000,
        until_ms: 1_550_000
    }));
    assert_eq!(
        movements(&out),
        [("MAYDAY", "09", 0), ("NEXT", "09", 1_550_000)]
    );
}

#[test]
fn a_landing_behind_a_mayday_that_stops_goes_around() {
    // A is due at 300 000 and B at 378 833, with no inspection to follow.
    // A stands on the runway from 350 000 to 950 000, which covers B. B
    // goes round, and can land again at 250 000 + 720 000 = 970 000.
    let mut config = AirportConfig::single_runway();
    config.mayday_inspection_ms = 0;
    let mut a = stopping(config);
    send(
        &mut a,
        &[land("A", "A320", 300_000), land("B", "A320", 300_000)],
    );
    advance(&mut a, 250_000, 1_000);
    assert_eq!(a.approach_count(), 2);
    let out = send(&mut a, &[mayday_stopping("A", 10 * MS_PER_MINUTE)]);
    assert_eq!(went_around(&out), [("B", GoAroundReason::Inspection)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(
        movements(&out),
        [("A", "09", 300_000), ("B", "09", 970_000)]
    );
}

#[test]
fn a_crossing_runway_waits_for_a_mayday_that_stops() {
    // As in `an_inspection_holds_the_crossing_runway_too`, but M stands on
    // 27R from 50 s for ten minutes, so the inspection ends at 1 550 s.
    let mut a = stopping(AirportConfig::demo());
    send(
        &mut a,
        &[
            wind(270, 10),
            land("M", "A320", 0),
            mayday_stopping("M", 10 * MS_PER_MINUTE),
        ],
    );
    let out = advance(&mut a, 1_000, 1_000);
    assert_eq!(movements(&out), [("M", "27R", 0)]);
    send(&mut a, &[wind(180, 30), land("E", "E190", 1_000)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("E", "18", 1_550_000)]);
}

#[test]
fn a_stop_the_airport_does_not_allow_is_refused() {
    let refused = |a: &mut Airport, command: &Command| {
        let before = a.snapshot();
        let out = a.apply(command);
        assert_eq!(a.snapshot().queue, before.queue);
        matches!(
            &out[..],
            [Output::Rejected {
                reason: RejectReason::InvalidTime,
                ..
            }]
        )
    };
    let mut a = stopping(AirportConfig::single_runway());
    send(&mut a, &[land("M", "A320", MS_PER_HOUR)]);
    assert!(refused(
        &mut a,
        &mayday_stopping("M", 15 * MS_PER_MINUTE + 1)
    ));
    let pan_pan = Command::DeclareEmergency {
        flight: "M".into(),
        kind: Emergency::PanPan,
        stops_ms: 1,
    };
    assert!(refused(&mut a, &pan_pan));
    send(&mut a, &[mayday_stopping("M", 15 * MS_PER_MINUTE)]);
    // An airport that says nothing about stops allows none.
    let mut a = single();
    send(&mut a, &[land("M", "A320", MS_PER_HOUR)]);
    assert!(refused(&mut a, &mayday_stopping("M", 1)));
}

#[test]
fn a_departure_that_declares_never_stops() {
    let mut a = stopping(AirportConfig::single_runway());
    send(
        &mut a,
        &[
            depart("D", "A320", 0),
            mayday_stopping("D", 10 * MS_PER_MINUTE),
            land("L", "A320", 0),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out)[0], ("D", "09", 0));
    assert_eq!(movements(&out)[1].0, "L");
    assert!(movements(&out)[1].2 < 5 * MS_PER_MINUTE);
}

#[test]
fn an_airport_that_allows_stops_changes_nothing_until_a_plane_makes_one() {
    let play = |mut a: Airport| {
        let mut out = Vec::new();
        for i in 0..12 {
            out.extend(send(&mut a, &[land(&format!("F{i}"), "A320", 0)]));
        }
        out.extend(send(&mut a, &[emergency("F9", Emergency::Mayday)]));
        out.extend(advance(&mut a, 2 * MS_PER_HOUR, 1_000));
        out
    };
    assert_eq!(
        play(single()),
        play(stopping(AirportConfig::single_runway()))
    );
}

#[test]
fn a_declaration_saved_before_stops_existed_still_reads() {
    let saved = r#"{"type":"declare_emergency","flight":"M","kind":"mayday"}"#;
    let read: Command = serde_json::from_str(saved).unwrap();
    assert_eq!(read, emergency("M", Emergency::Mayday));
}

// ---------------------------------------------------------------------------
// Phase 4-1, T3: settings that only the real airports switch on.

/// One 09/27 runway, `length_m` long, where landings and take-offs need
/// their own lengths.
fn landing_lengths(length_m: u32) -> Airport {
    let mut config = AirportConfig::new("Short", vec![RunwayConfig::new("09", "27", 90, length_m)]);
    config.separate_landing_lengths = true;
    Airport::new(config).unwrap()
}

fn refused(outputs: &[Output]) -> Option<RejectReason> {
    outputs.iter().find_map(|o| match o {
        Output::Rejected { reason, .. } => Some(*reason),
        _ => None,
    })
}

#[test]
fn a_landing_needs_less_runway_than_a_take_off_where_they_are_told_apart() {
    // A B77W needs 3 000 m to take off and 1 850 m to land: 1 850 x 1.15 =
    // 2 127.5, so 2 128 m on a wet runway.
    let mut a = landing_lengths(1_900);
    assert_eq!(
        refused(&a.apply(&depart("D", "B77W", 0))),
        Some(RejectReason::NoSuitableRunway)
    );
    send(&mut a, &[land("L", "B77W", 0)]);
    assert_eq!(
        movements(&advance(&mut a, MS_PER_MINUTE, 1_000)),
        [("L", "09", 0)]
    );
    for (length_m, lands) in [(2_127, false), (2_128, true)] {
        let mut a = landing_lengths(length_m);
        send(
            &mut a,
            &[
                conditions(Visibility::Good, Surface::Wet),
                land("L", "B77W", 0),
            ],
        );
        let out = advance(&mut a, MS_PER_MINUTE, 1_000);
        assert_eq!(movements(&out).len(), usize::from(lands), "{length_m} m");
    }
    // Without the setting it needs the same either way.
    let mut a = Airport::new(AirportConfig::new(
        "Short",
        vec![RunwayConfig::new("09", "27", 90, 1_900)],
    ))
    .unwrap();
    assert_eq!(
        refused(&a.apply(&land("L", "B77W", 0))),
        Some(RejectReason::NoSuitableRunway)
    );
}

#[test]
fn a_plane_that_could_land_but_never_leave_again_is_refused() {
    let mut config = AirportConfig::demo_with_ground();
    config.separate_landing_lengths = true;
    for runway in &mut config.runways {
        runway.length_m = 2_000;
    }
    let mut a = Airport::new(config).unwrap();
    assert_eq!(
        refused(&a.apply(&land_then("L", 0, "D", MS_PER_HOUR))),
        None,
        "an A320 may do both"
    );
    let heavy = Command::RequestLanding {
        flight: "H".into(),
        aircraft: "B77W".into(),
        earliest_ms: 0,
        onward: Some(airport::command::Onward {
            flight: "H2".into(),
            earliest_ms: MS_PER_HOUR,
        }),
        hold_ms: None,
    };
    assert_eq!(
        refused(&a.apply(&heavy)),
        Some(RejectReason::NoSuitableRunway)
    );
    assert_eq!(refused(&a.apply(&land("H", "B77W", 0))), None);
}

#[test]
fn a_landing_starts_at_the_displaced_threshold_and_a_take_off_does_not() {
    // Landings on 09 start 500 m in, so an A320 rolls 2 925 - 500 = 2 425 m
    // to the far exit: 2 x 2 425 x 3 600 000 / 307 724 = 56 739.2 ms. It
    // turns off at the same place, and landings on 27 are as before.
    let mut config = far_exit();
    config.runways[0].displaced_m = (500, 0);
    assert_eq!(roll_and_taxi(&config, "A320", false), (56_740, 255_940));
    assert_eq!(roll_and_taxi(&config, "A320", true), (68_438, 333_694));

    // Of 2 300 m, a landing on 09 has 1 900, too short for an A320's 2 000,
    // and one on 27 has it all. A take-off from 09 has it all too.
    let mut runway = RunwayConfig::new("09", "27", 90, 2_300);
    runway.displaced_m = (400, 0);
    let mut a = Airport::new(AirportConfig::new("Displaced", vec![runway])).unwrap();
    let out = send(&mut a, &[land("L", "A320", 0), depart("D", "A320", 0)]);
    assert_eq!(diverted(&out), [("L", 0)]);
    let out = advance(&mut a, MS_PER_MINUTE, 1_000);
    assert_eq!(movements(&out), [("D", "09", 0)]);
    // D left the runway at 40 000, so M, asking at 60 000, lands at once.
    send(&mut a, &[wind(270, 15), land("M", "A320", 0)]);
    let out = advance(&mut a, 5 * MS_PER_MINUTE, 1_000);
    assert_eq!(movements(&out), [("M", "27", MS_PER_MINUTE)]);
}

/// Runway 09/27 with terminal T1 of four gates and T2 of two. A landing on
/// either end is 1 000 m from T1 and 2 000 m from T2; the way out is 1 500
/// and 500 m.
fn taxi_table() -> AirportConfig {
    let mut config = AirportConfig::new(
        "Tables",
        vec![RunwayConfig::new("09", "27", 90, 3_500).at(0, 0)],
    );
    let mut ground = GroundConfig::new(&[(0, 300), (0, 600)], 4);
    ground.terminals[1].gates = 2;
    ground.taxi = Some(TaxiTable {
        to_terminals_m: vec![vec![1_000, 2_000]; 2],
        to_ends_m: vec![vec![1_500; 2], vec![500; 2]],
        between_ends_m: vec![vec![0, 3_000], vec![3_000, 0]],
    });
    config.ground = Some(ground);
    config
}

/// `(flight, terminal, taxi)` of every gate given.
fn gates_given(outputs: &[Output]) -> Vec<(&str, &str, Ms)> {
    outputs
        .iter()
        .filter_map(|o| match o {
            Output::GateAssigned {
                flight,
                terminal,
                at_ms,
                parks_ms,
                ..
            } => Some((flight.as_str(), terminal.as_str(), parks_ms - at_ms)),
            _ => None,
        })
        .collect()
}

#[test]
fn with_a_taxi_table_planes_go_to_the_emptiest_terminal_and_wait_only_when_all_are_full() {
    // At 27 780 m an hour, 1 000 m take 129 589.6 ms and 2 000 m 259 179.3.
    // Shares in use at T1 and T2 as each arrives: 0 and 0, so the shorter
    // taxi; 1/4 and 0; 1/4 and 1/2; 2/4 and 1/2, equal, so the shorter
    // taxi; 3/4 and 1/2; then T2 is full.
    let mut a = Airport::new(taxi_table()).unwrap();
    let ids = ["A", "B", "C", "D", "E", "F", "G"];
    let landings: Vec<Command> = ids.iter().map(|id| land(id, "A320", 0)).collect();
    send(&mut a, &landings);
    let out = advance(&mut a, 10 * MS_PER_MINUTE, 1_000);
    let (near, far) = (129_590, 259_180);
    assert_eq!(
        gates_given(&out),
        [
            ("A", "T1", near),
            ("B", "T2", far),
            ("C", "T1", near),
            ("D", "T1", near),
            ("E", "T2", far),
            ("F", "T1", near),
        ]
    );
    let waiting: Vec<_> = ground_events(&out)
        .into_iter()
        .filter(|(_, what, _)| what == "waiting")
        .collect();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].0, "G");
}

#[test]
fn a_taxi_table_times_the_way_out_and_from_one_end_to_the_other() {
    // From T1, where every departure of its own starts, 1 500 m to either
    // end: 194 384.4 ms, after 240 000 of starting up. When the runway turns
    // round it is 3 000 m to the other end: 388 768.9 ms more.
    let mut a = Airport::new(taxi_table()).unwrap();
    let out = send(&mut a, &[depart("D", "A320", 0)]);
    assert_eq!(taxis(&out), [("D", "09", 0, 434_385)]);
    let out = send(&mut a, &[wind(270, 15)]);
    assert_eq!(taxis(&out), [("D", "27", 0, 434_385 + 388_769)]);
}

#[test]
fn the_newer_wake_gaps_bring_landings_closer() {
    // An A320 behind a B77W on a 6 nm final: 10 / 137 h - 6 / 149 h =
    // 117 807.3 ms at 4 nm, where Doc 4444's 5 nm take 144 084.8.
    for (wake, gap_ms) in [(WakeScheme::Doc4444, 144_085), (WakeScheme::Recat, 117_808)] {
        let mut config = AirportConfig::single_runway();
        config.wake = wake;
        let mut a = Airport::new(config).unwrap();
        assert_eq!(
            moves(&mut a, &[land("A", "B77W", 0), land("B", "A320", 0)]),
            owned(&[("A", "09", 0), ("B", "09", gap_ms)])
        );
    }
}

#[test]
fn staggered_approaches_halve_the_gap_beside_until_pilots_cannot_see_far() {
    let staggered = |apart| {
        let mut config = parallels(apart).config().clone();
        config.staggered_approaches = true;
        Airport::new(config).unwrap()
    };
    let three = [
        land("A", "A320", 0),
        land("B", "A320", 0),
        land("C", "A320", 0),
    ];
    // The usual gap is 78 833 ms, so 39 417 beside A, and as much again
    // from B to C, which is just over the full gap behind A on 09L.
    for apart in [500, 900] {
        let mut a = staggered(apart);
        assert_eq!(
            moves(&mut a, &three),
            owned(&[("A", "09L", 0), ("B", "09R", 39_417), ("C", "09L", 78_834)])
        );
    }
    // In low visibility both runways count as one: 6 nm, 157 665 ms.
    let mut a = staggered(500);
    send(&mut a, &[conditions(Visibility::Low, Surface::Dry)]);
    assert_eq!(
        moves(&mut a, &three),
        owned(&[
            ("A", "09L", 0),
            ("B", "09L", 157_665),
            ("C", "09L", 315_330)
        ])
    );
}

#[test]
fn a_type_cleared_for_short_fields_uses_a_runway_too_short_for_it() {
    // An E190 needs 1 700 m, or 1 955 wet.
    let mut config = AirportConfig::new("Docks", vec![RunwayConfig::new("09", "27", 90, 1_508)]);
    config.short_field = vec!["E190".to_owned()];
    let mut a = Airport::new(config.clone()).unwrap();
    assert_eq!(
        refused(&a.apply(&land("BIG", "A320", 0))),
        Some(RejectReason::NoSuitableRunway)
    );
    assert_eq!(
        moves(
            &mut a,
            &[
                conditions(Visibility::Good, Surface::Wet),
                land("L", "E190", 0),
                depart("D", "E190", 0)
            ]
        ),
        owned(&[("L", "09", 0), ("D", "09", 60_000)])
    );
    config.short_field = vec!["B747".to_owned()];
    assert_eq!(
        config.validate(),
        Err(ConfigError::UnknownAircraft("B747".to_owned()))
    );
}

#[test]
fn nothing_uses_a_runway_on_standby_not_even_an_emergency() {
    let mut a = parallels(1_500);
    send(
        &mut a,
        &[
            mode("09L", RunwayMode::Standby),
            land("A", "A320", 0),
            land("M", "A320", 0),
            emergency("M", Emergency::PanPan),
            depart("D", "A320", 0),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out).len(), 3);
    assert!(
        movements(&out)
            .iter()
            .all(|(_, runway, _)| *runway == "09R")
    );
}

#[test]
fn with_every_runway_on_standby_arrivals_hold_but_an_approach_lands() {
    let mut a = parallels(1_500);
    send(
        &mut a,
        &[land("A", "A320", 200_000), land("B", "A320", 200_000)],
    );
    // Each approach takes 6 nm at 137 kt, 157 665 ms, so both have begun.
    advance(&mut a, 60_000, 1_000);
    send(
        &mut a,
        &[
            mode("09L", RunwayMode::Standby),
            mode("09R", RunwayMode::Standby),
            land("C", "A320", 100_000),
            depart("D", "A320", 0),
        ],
    );
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(
        movements(&out),
        [("A", "09L", 200_000), ("B", "09R", 200_000)]
    );
    // C holds until a runway comes into use again, then flies its approach.
    assert_eq!(diverted(&out), []);
    let out = send(&mut a, &[mode("09R", RunwayMode::Landings)]);
    assert_eq!(diverted(&out), []);
    let out = advance(&mut a, 2 * MS_PER_HOUR, 1_000);
    assert_eq!(movements(&out), [("C", "09R", MS_PER_HOUR + 157_665)]);
}

#[test]
fn a_plane_whose_runway_closes_goes_round_and_lands_on_the_one_on_standby() {
    let mut a = parallels(1_500);
    send(
        &mut a,
        &[
            mode("09R", RunwayMode::Standby),
            land("A", "A320", 200_000),
            land("B", "A320", 300_000),
        ],
    );
    // Each approach takes 157 665 ms, so both have begun.
    let out = advance(&mut a, 150_000, 1_000);
    assert_eq!(movements(&out), []);
    let out = send(
        &mut a,
        &[
            close("09L", Reason::Incident),
            use_runways(&[("09R", RunwayMode::Mixed)]),
        ],
    );
    assert_eq!(diverted(&out), []);
    assert_eq!(went_around(&out).len(), 2);
    // Each may land again 12 minutes later, in the order they asked, a gap
    // of 78 833 ms apart.
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    assert_eq!(
        movements(&out),
        [("A", "09R", 870_000), ("B", "09R", 870_000 + 78_833)]
    );
}

/// "Use these ends for these jobs."
fn use_runways(plan: &[(&str, RunwayMode)]) -> Command {
    Command::UseRunways {
        plan: plan
            .iter()
            .map(|(end, mode)| RunwayUse {
                end: (*end).to_owned(),
                mode: *mode,
            })
            .collect(),
    }
}

/// Every runway's end in use and mode.
fn in_use(airport: &Airport) -> Vec<(String, RunwayMode)> {
    airport
        .snapshot()
        .runways
        .into_iter()
        .map(|r| (r.active_end.expect("open"), r.mode))
        .collect()
}

fn pairs(list: &[(&str, RunwayMode)]) -> Vec<(String, RunwayMode)> {
    list.iter().map(|(e, m)| ((*e).to_owned(), *m)).collect()
}

#[test]
fn a_plan_uses_its_ends_for_its_jobs_and_puts_the_rest_on_standby() {
    use RunwayMode::{Landings, Mixed, Standby, TakeOffs};
    let mut a = parallels(1_500);
    assert_eq!(in_use(&a), pairs(&[("09L", Mixed), ("09R", Mixed)]));
    let plan = use_runways(&[("27R", Landings), ("27L", TakeOffs)]);
    send(&mut a, std::slice::from_ref(&plan));
    assert_eq!(in_use(&a), pairs(&[("27R", Landings), ("27L", TakeOffs)]));
    assert_eq!(
        moves(
            &mut a,
            &[
                land("A", "A320", 0),
                land("B", "A320", 0),
                depart("D", "A320", 0)
            ]
        ),
        owned(&[("D", "27L", 0), ("A", "27R", 0), ("B", "27R", 78_833)])
    );
    assert_no_trace(&mut a, &plan);
    send(&mut a, &[use_runways(&[("27L", Mixed)])]);
    assert_eq!(in_use(&a), pairs(&[("27R", Standby), ("27L", Mixed)]));
    // Left to itself the airport keeps the first runway's end, and the
    // second follows it.
    send(&mut a, &[use_runways(&[])]);
    assert_eq!(in_use(&a), pairs(&[("27R", Mixed), ("27L", Mixed)]));
}

#[test]
fn a_planned_runway_keeps_its_end_until_the_tailwind_turns_it() {
    use RunwayMode::{Landings, TakeOffs};
    let mut a = parallels(1_500);
    send(
        &mut a,
        &[
            use_runways(&[("27R", Landings), ("27L", TakeOffs)]),
            wind(90, 5),
        ],
    );
    let west = pairs(&[("27R", Landings), ("27L", TakeOffs)]);
    let east = pairs(&[("09L", Landings), ("09R", TakeOffs)]);
    assert_eq!(in_use(&a), west);
    send(&mut a, &[wind(90, 6)]);
    assert_eq!(in_use(&a), east);
    // It stays turned round until the wind turns it back.
    send(&mut a, &[wind(270, 5)]);
    assert_eq!(in_use(&a), east);
    send(&mut a, &[wind(270, 6)]);
    assert_eq!(in_use(&a), west);
    // An end given with too much wind behind it is turned round at once.
    send(&mut a, &[wind(90, 12), use_runways(&[("27R", Landings)])]);
    assert_eq!(in_use(&a)[0], ("09L".to_owned(), Landings));
}

#[test]
fn a_change_of_plan_breaks_no_approach_it_can_leave_alone() {
    // A and B begin their approaches at 200 000 - 157 665 = 42 335 ms. The
    // new plan turns A's runway round and puts B's on standby; both land
    // where they were going.
    let mut a = parallels(1_500);
    send(
        &mut a,
        &[land("A", "A320", 200_000), land("B", "A320", 200_000)],
    );
    advance(&mut a, 60_000, 1_000);
    let out = send(&mut a, &[use_runways(&[("27R", RunwayMode::Mixed)])]);
    assert_eq!(went_around(&out), []);
    send(&mut a, &[land("C", "A320", 0)]);
    let out = advance(&mut a, MS_PER_HOUR, 1_000);
    let moved = movements(&out);
    assert_eq!(moved[..2], [("A", "09L", 200_000), ("B", "09R", 200_000)]);
    assert_eq!((moved[2].0, moved[2].1), ("C", "27R"));
}

#[test]
fn a_plan_with_an_unknown_end_or_one_runway_twice_is_refused() {
    use RunwayMode::{Landings, TakeOffs};
    for (plan, subject, why) in [
        (
            vec![("27R", Landings), ("99", TakeOffs)],
            "99",
            RejectReason::UnknownRunway,
        ),
        // A full name doesn't say which end.
        (
            vec![("09L/27R", Landings)],
            "09L/27R",
            RejectReason::UnknownRunway,
        ),
        (
            vec![("27R", Landings), ("09L", TakeOffs)],
            "09L",
            RejectReason::RunwayUsedTwice,
        ),
    ] {
        let mut a = parallels(1_500);
        let before = in_use(&a);
        let out = a.apply(&use_runways(&plan));
        assert_eq!(
            out,
            [Output::Rejected {
                subject: subject.to_owned(),
                at_ms: 0,
                reason: why
            }]
        );
        assert_eq!(in_use(&a), before);
    }
}

#[test]
fn a_configuration_saved_before_phase_4_reads_as_one_without_its_settings() {
    let config = taxi_table();
    let mut plain = config.clone();
    plain.ground.as_mut().unwrap().taxi = None;
    let mut saved = serde_json::to_value(&plain).unwrap();
    for key in [
        "separate_landing_lengths",
        "wake",
        "staggered_approaches",
        "short_field",
    ] {
        assert!(saved.as_object_mut().unwrap().remove(key).is_some());
    }
    let runway = saved["runways"][0].as_object_mut().unwrap();
    assert!(runway.remove("displaced_m").is_some());
    let ground = saved["ground"].as_object_mut().unwrap();
    assert!(ground.remove("taxi").is_some());
    let read: AirportConfig = serde_json::from_value(saved).unwrap();
    assert_eq!(read, plain);
}

#[test]
fn a_threshold_past_the_centre_or_a_table_that_misses_a_place_is_refused() {
    let mut config = taxi_table();
    assert!(config.validate().is_ok());
    config.runways[0].displaced_m = (0, 1_751);
    assert_eq!(
        config.validate(),
        Err(ConfigError::OutOfRange("displaced_m"))
    );
    let broken: [fn(&mut TaxiTable); 4] = [
        |t| t.to_terminals_m.truncate(1),
        |t| t.to_ends_m[1].truncate(1),
        |t| t.between_ends_m.push(vec![0, 0]),
        |t| t.to_ends_m[0][0] = u32::MAX,
    ];
    for damage in broken {
        let mut config = taxi_table();
        damage(config.ground.as_mut().unwrap().taxi.as_mut().unwrap());
        assert_eq!(config.validate(), Err(ConfigError::BadTaxiTable));
    }
}
