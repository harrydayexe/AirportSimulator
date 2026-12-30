//! Which runways each real airport uses in each wind, and what it does when
//! one of them closes.

use airport::MS_PER_MINUTE;
use airport::command::{RunwayMode, StopScope};
use airport::data::{AIRCRAFT_TYPES, aircraft_index};
use play::demand::TrafficLevel;
use play::surprise::{SurpriseKind, SurpriseLevel};
use play::{Preset, Session, SessionOptions};

/// An airport's code, the wind, the ends that land and the ends that take
/// off.
type Row = (
    &'static str,
    (u16, u16),
    &'static [&'static str],
    &'static [&'static str],
);

const TABLE: [Row; 22] = [
    ("LHR", (240, 9), &["27R"], &["27L"]),
    ("LHR", (0, 0), &["27R"], &["27L"]),
    ("LHR", (70, 8), &["09L"], &["09R"]),
    ("LGW", (240, 8), &["26L"], &["26L"]),
    ("LGW", (70, 8), &["08R"], &["08R"]),
    ("LCY", (240, 9), &["27"], &["27"]),
    ("CDG", (240, 9), &["26L", "27R"], &["26R", "27L"]),
    ("CDG", (50, 8), &["08R", "09L"], &["08L", "09R"]),
    ("DXB", (310, 9), &["30L"], &["30R"]),
    ("DXB", (120, 7), &["12L"], &["12R"]),
    ("HKG", (80, 10), &["07L", "07R"], &["07C", "07R"]),
    ("HKG", (250, 8), &["25R", "25L"], &["25C", "25L"]),
    ("JFK", (310, 12), &["31R", "31L"], &["31L"]),
    ("JFK", (200, 11), &["22L", "22R"], &["22R", "31L"]),
    ("JFK", (40, 11), &["04R", "04L"], &["04L", "31L"]),
    ("JFK", (140, 9), &["13L", "13R"], &["13R"]),
    (
        "ORD",
        (260, 10),
        &["27R", "27C", "28C"],
        &["27L", "28R", "22L"],
    ),
    (
        "ORD",
        (80, 10),
        &["09L", "09C", "10C"],
        &["09R", "10L", "04R"],
    ),
    (
        "ATL",
        (290, 8),
        &["26R", "27L", "28"],
        &["26L", "27R", "28"],
    ),
    ("ATL", (90, 8), &["08L", "09R", "10"], &["08R", "09L", "10"]),
    ("SFO", (280, 14), &["28R", "28L"], &["01L", "01R", "28L"]),
    ("SFO", (160, 14), &["19R", "19L"], &["10L", "10R"]),
];

fn calm_day(preset: Preset) -> Session {
    Session::new(SessionOptions {
        preset,
        traffic: TrafficLevel::Quiet,
        surprises: SurpriseLevel::Off,
        ..SessionOptions::default()
    })
}

fn named(code: &str) -> Preset {
    let coded = |p: &Preset| p.layout().is_some_and(|l| l.code == code);
    Preset::REAL
        .into_iter()
        .find(coded)
        .expect("a real airport")
}

/// The ends that land and those that take off, sorted.
fn in_use(session: &Session) -> [Vec<String>; 2] {
    let runways = session.snapshot().runways;
    [true, false].map(|landing| {
        let mut ends: Vec<String> = runways
            .iter()
            .filter(|r| r.mode.allows(landing))
            .filter_map(|r| r.active_end.clone())
            .collect();
        ends.sort_unstable();
        ends
    })
}

fn sorted(ends: &[&str]) -> Vec<String> {
    let mut ends: Vec<String> = ends.iter().map(|&e| e.to_owned()).collect();
    ends.sort_unstable();
    ends
}

fn assert_uses(session: &Session, lands: &[&str], takes_off: &[&str]) {
    assert_eq!(
        in_use(session),
        [sorted(lands), sorted(takes_off)],
        "{:?} in {:?}",
        session.options().preset,
        session.snapshot().wind
    );
}

#[test]
fn every_wind_gives_the_plan_it_does_in_life() {
    for preset in Preset::REAL {
        let mut session = calm_day(preset);
        let code = preset.layout().unwrap().code;
        let rows = || TABLE.iter().filter(|row| row.0 == code);
        assert!(rows().count() > 0, "{code}");
        // Twice, so that each plan also follows every other.
        for (_, (from, kt), lands, takes_off) in rows().chain(rows()) {
            assert!(session.set_wind(*from, *kt, None).accepted);
            assert_uses(&session, lands, takes_off);
            session.skip(1);
            assert_uses(&session, lands, takes_off);
        }
    }
}

/// A type that can't take off on the plan in use stays at its gate for as long
/// as the wind does, and in the end every gate is held by one that can't leave.
/// Only a plan for when a runway is closed may leave a type out for a while.
#[test]
fn every_type_can_land_and_take_off_in_every_usual_wind() {
    for preset in Preset::REAL {
        let operations = preset.operations().unwrap();
        let config = preset.config();
        let mut session = calm_day(preset);
        for &(_, from, kt) in operations.winds {
            assert!(session.set_wind(from, kt, None).accepted);
            let [lands, takes_off] = in_use(&session);
            for (icao, _) in operations.types {
                let ty = &AIRCRAFT_TYPES[usize::from(aircraft_index(icao).unwrap())];
                let short_field = operations.short_field.contains(icao);
                let runway = |end: &String| &config.runways[config.runway_index(end).unwrap()];
                let lands_on = |end| {
                    // The longer displacement of the two, to be safe.
                    let (low_m, high_m) = runway(end).displaced_m;
                    runway(end).length_m - low_m.max(high_m) >= ty.landing_m
                };
                assert!(
                    short_field || lands.iter().any(lands_on),
                    "{preset:?} in {from}/{kt}: {icao} can't land on {lands:?}"
                );
                assert!(
                    short_field || takes_off.iter().any(|e| runway(e).length_m >= ty.runway_m),
                    "{preset:?} in {from}/{kt}: {icao} can't take off on {takes_off:?}"
                );
            }
        }
    }
}

#[test]
fn the_airport_starts_on_its_first_plan_and_says_so_nowhere() {
    for preset in Preset::REAL {
        let mut session = calm_day(preset);
        let first = preset.operations().unwrap().plans[0];
        let ends = |landing| {
            let of = first.iter().filter(move |(_, mode)| mode.allows(landing));
            of.map(|(end, _)| *end).collect::<Vec<&str>>()
        };
        assert_uses(&session, &ends(true), &ends(false));
        assert_eq!(session.events(), []);
    }
}

#[test]
fn closing_a_runway_at_gatwick_brings_the_other_into_use_until_it_reopens() {
    let mut session = calm_day(named("LGW"));
    assert_uses(&session, &["26L"], &["26L"]);
    let label = |session: &Session, r: usize| session.airfield().runways[r].label.clone();
    let runways = session.airfield().runways.clone();
    let main = runways.iter().position(|r| r.name == "08R/26L").unwrap();
    assert_eq!(label(&session, main), "08R/26L");
    assert_eq!(label(&session, 1 - main), "08L/26R on standby");
    assert!(session.close_runway("08R/26L", 30).accepted);
    assert_uses(&session, &["26R"], &["26R"]);
    session.skip(29);
    assert_uses(&session, &["26R"], &["26R"]);
    session.skip(2);
    assert_uses(&session, &["26L"], &["26L"]);
    // Reopened by hand it goes back at once.
    assert!(session.close_runway("08R/26L", 60).accepted);
    session.skip(5);
    assert!(session.open_runway("08R/26L").accepted);
    assert_uses(&session, &["26L"], &["26L"]);
}

/// A session at ten in the morning, stopped at a minute when `coming`
/// planes or more are on approach.
fn with_planes_on_approach(preset: Preset, coming: usize) -> Session {
    let mut session = Session::new(SessionOptions {
        seed: 1,
        preset,
        surprises: SurpriseLevel::Off,
        ..SessionOptions::default()
    });
    session.skip(90);
    for _ in 0..120 {
        let runways = session.snapshot().runways;
        if runways.iter().map(|r| r.approaches.len()).sum::<usize>() >= coming {
            return session;
        }
        session.skip(1);
    }
    panic!("{preset:?} never has {coming} planes on approach");
}

/// How many planes have diverted once those now on approach have had the
/// time to fly round and land.
fn diverted_after(mut session: Session) -> u64 {
    session.skip(30);
    session.snapshot().stats.diverted
}

#[test]
fn closing_the_runway_in_use_at_gatwick_sends_planes_round_to_the_other() {
    let mut session = with_planes_on_approach(Preset::Gatwick, 2);
    assert!(session.close_runway("08R/26L", 60).accepted);
    assert_eq!(diverted_after(session), 0);
    let mut session = with_planes_on_approach(Preset::Gatwick, 2);
    assert!(session.trigger(SurpriseKind::Incident).accepted);
    assert_eq!(diverted_after(session), 0);
}

#[test]
fn a_wind_that_needs_other_runways_at_kennedy_sends_planes_round_to_them() {
    for from in [0, 40, 180, 220] {
        let mut session = with_planes_on_approach(Preset::Kennedy, 2);
        assert!(session.set_wind(from, 30, None).accepted);
        assert_eq!(diverted_after(session), 0, "wind from {from}");
    }
}

#[test]
fn closing_a_runway_at_heathrow_puts_both_jobs_on_the_other() {
    for (closed, left) in [("09L/27R", "27L"), ("09R/27L", "27R")] {
        let mut session = calm_day(Preset::Heathrow);
        assert!(session.close_runway(closed, 60).accepted);
        assert_uses(&session, &[left], &[left]);
        session.skip(61);
        assert_uses(&session, &["27R"], &["27L"]);
    }
}

#[test]
fn closing_the_long_runway_at_kennedy_moves_it_to_the_22s() {
    let mut session = calm_day(Preset::Kennedy);
    assert!(session.close_runway("13R/31L", 60).accepted);
    assert_uses(&session, &["22L", "22R"], &["22R"]);
}

#[test]
fn a_runway_being_inspected_is_left_out_until_that_is_over() {
    let mut session = calm_day(Preset::Gatwick);
    session.skip(120);
    let main = |session: &Session| {
        let runways = session.snapshot().runways;
        let main = runways.into_iter().find(|r| r.name == "08R/26L");
        main.unwrap()
    };
    assert!(
        session
            .trigger(play::surprise::SurpriseKind::Mayday)
            .accepted
    );
    let mut minutes = 0;
    while main(&session).inspection_until_ms.is_none() {
        session.skip(1);
        minutes += 1;
        assert!(minutes < 60, "the mayday never landed");
    }
    session.skip(1);
    assert_uses(&session, &["26R"], &["26R"]);
    while let Some(until) = main(&session).inspection_until_ms {
        session.advance_to(until.max(session.now_ms() + 1));
    }
    session.advance_to(session.now_ms() + MS_PER_MINUTE);
    assert_uses(&session, &["26L"], &["26L"]);
}

#[test]
fn a_user_who_picks_the_runways_keeps_them() {
    let mut session = calm_day(Preset::Heathrow);
    assert!(
        !session
            .set_runway_mode("nowhere", RunwayMode::Mixed)
            .accepted
    );
    assert!(session.set_wind(70, 8, None).accepted);
    assert_uses(&session, &["09L"], &["09R"]);
    assert!(
        session
            .set_runway_mode("09L/27R", RunwayMode::Mixed)
            .accepted
    );
    assert_uses(&session, &["09L"], &["09L", "09R"]);
    // The wind still turns the runways round, but their jobs stay.
    assert!(session.set_wind(240, 9, None).accepted);
    session.skip(5);
    assert_uses(&session, &["27R"], &["27L", "27R"]);
}

#[test]
fn an_airport_changes_plan_at_the_same_moment_however_time_is_cut_up() {
    let mut by_minute = calm_day(Preset::SanFrancisco);
    let mut in_one = calm_day(Preset::SanFrancisco);
    for session in [&mut by_minute, &mut in_one] {
        session.skip(30);
        assert!(session.close_runway("10L/28R", 17).accepted);
        assert!(session.ground_stop(StopScope::Departures).accepted);
        assert!(session.set_wind(160, 14, Some(20)).accepted);
    }
    for _ in 0..90 {
        by_minute.skip(1);
    }
    in_one.skip(90);
    assert_eq!(by_minute.fingerprint(), in_one.fingerprint());
    assert_eq!(in_use(&by_minute), in_use(&in_one));
}

#[test]
fn an_invented_airport_has_no_plans_and_chooses_its_own_ends() {
    let mut session = calm_day(Preset::MidfieldTerminal);
    assert!(session.set_wind(270, 12, None).accepted);
    session.skip(60);
    assert_uses(&session, &["27R", "27L"], &["27R", "27L"]);
    let modes = session.events();
    assert!(
        modes
            .iter()
            .all(|e| e.kind != play::events::EventKind::RunwayMode),
        "{modes:?}"
    );
    assert!(!matches!(
        session.snapshot().runways[0].mode,
        RunwayMode::Standby
    ));
}
