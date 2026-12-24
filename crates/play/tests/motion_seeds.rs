//! P4: the planner invariants M1 to M6 over seeds of a disrupted day on
//! each preset, and of a busy one with a long stop, sampled every 250 ms of sim time, and forced blends kept
//! rare. `PLAY_MOTION_SEEDS` (a range such as `0..1000`) and
//! `PLAY_MOTION_HOURS` (24 for whole days) run more, best with
//! `--release`; `PLAY_MOTION_PRESET` keeps to one preset, by its serde
//! name; `PLAY_MOTION_VERBOSE` prints each run's count. The default, six
//! hours of one seed, is small enough for a debug build. `PLAY_DESIGNS` is
//! how many airports drawn at random to play as well, one for each seed.
//!
//! Forced blends are held to 2% of movements, not the plan's 1%: on a
//! runway shared by landings and take-offs the airport sends whichever
//! waiting departure fits the next gap, which the scene cannot foresee
//! without the airport's own plan. Over whole days they run near 0.5% at
//! `ParallelsAndCrossing` and 1.5% to 2% at the other invented airports.
//! Four real ones, where planes queue across or beside busy runways, have
//! limits of their own: see [`most_forced`]. So do designs, taken together.

mod designs;

use std::collections::BTreeSet;

use airport::command::StopScope;
use airport::{MS_PER_HOUR, MS_PER_MINUTE, Ms};
use play::demand::TrafficLevel;
use play::geom::{distance3, turn_between};
use play::motion::FrameColumns;
use play::session::{Session, SessionOptions};
use play::surprise::SurpriseLevel;
use play::track::{Leg, MAX_SPEED_DM_S, Motion, Phase};
use play::{Preset, Site};

/// A test setting from the environment, if set.
#[expect(
    clippy::disallowed_methods,
    reason = "seed counts and hours are test configuration, not simulation input"
)]
fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn seeds() -> std::ops::Range<u64> {
    setting("PLAY_MOTION_SEEDS")
        .and_then(|s| {
            let (a, b) = s.split_once("..")?;
            Some(a.parse().ok()?..b.parse().ok()?)
        })
        .unwrap_or(0..1)
}

/// How long to play at `site` for: a real airport or a designed one is
/// busier, so half as long.
fn hours(site: Site) -> u64 {
    setting("PLAY_MOTION_HOURS")
        .and_then(|h| h.parse().ok())
        .unwrap_or(if site.operations().is_some() { 3 } else { 6 })
}

fn presets() -> Vec<Preset> {
    let only = setting("PLAY_MOTION_PRESET");
    let chosen: Vec<Preset> = Preset::ALL
        .into_iter()
        .filter(|p| {
            only.as_ref()
                .is_none_or(|name| serde_json::to_string(p).unwrap().trim_matches('"') == name)
        })
        .collect();
    assert!(!chosen.is_empty(), "no preset called {only:?}");
    chosen
}

const STEP_MS: Ms = 250;

/// How many of a thousand movements at `preset` may be forced: a little
/// over what twenty disrupted days there bring. A single day may bring
/// twice as many.
fn most_forced(preset: Preset) -> u64 {
    match preset {
        Preset::Dubai => 60,
        Preset::Heathrow | Preset::Kennedy | Preset::SanFrancisco => 40,
        Preset::SingleRunway => 30,
        _ => 20,
    }
}

/// The legs of aircraft `id` in use about `t`.
fn recent_legs(session: &Session, id: u32, t: Ms) -> Vec<&Leg> {
    session.planner().tracks()[&id]
        .legs
        .iter()
        .filter(|l| l.end_ms.is_none_or(|e| e + 5_000 >= t) && l.start_ms <= t + 1_000)
        .collect()
}

/// The most an aircraft on the ground may turn in a second: 45 degrees.
const MAX_TURN_DD: i32 = 450;

/// Positions one second apart are at most 200 m apart (M3), nothing on the
/// ground turns more than [`MAX_TURN_DD`] in that second, nothing is
/// below ground or outside the scene, rows are in order, and no two
/// aircraft share a point while standing (M4).
fn check_frame(session: &Session, now: &FrameColumns, second_ago: Option<&FrameColumns>, t: Ms) {
    let bounds = session.scene().bounds;
    assert!(
        now.ids.windows(2).all(|w| w[0] < w[1]),
        "rows out of order at {t}"
    );
    let mut standing = BTreeSet::new();
    for i in 0..now.len() {
        let (x, y, z) = (
            i64::from(now.x[i]),
            i64::from(now.y[i]),
            i64::from(now.z[i]),
        );
        assert!(z >= 0, "{} below ground at {t}", now.ids[i]);
        assert!(
            bounds.contains((x, y)),
            "{} {:?} outside the scene at {t}: ({x}, {y}, {z}) in {bounds:?}",
            now.ids[i],
            Phase::ALL[usize::from(now.phase[i])]
        );
        let phase = Phase::ALL[usize::from(now.phase[i])];
        let leg = session.planner().tracks()[&now.ids[i]].leg_at(t);
        let still = leg.is_some_and(|l| matches!(l.motion, Motion::Still { .. }));
        let standing_place = matches!(
            phase,
            Phase::AtGate | Phase::AtStand | Phase::WaitingForGate | Phase::Stopped
        );
        if still && standing_place {
            assert!(
                standing.insert((x, y)),
                "M4: two aircraft at ({x}, {y}) at {t}"
            );
        }
        if z == 0 && session.scene().runways_under((x, y)).next().is_some() {
            assert!(
                matches!(
                    phase,
                    Phase::Approach
                        | Phase::Rollout
                        | Phase::Stopped
                        | Phase::TakeOffRoll
                        | Phase::Climb
                        | Phase::HoldingShort
                        | Phase::TaxiIn
                        | Phase::TaxiOut
                        | Phase::WaitingForGate
                ),
                "M5: {} {phase:?} on a runway at {t}",
                now.ids[i]
            );
        }
        if let Some(before) = second_ago
            && let Ok(j) = before.ids.binary_search(&now.ids[i])
        {
            let then = (
                i64::from(before.x[j]),
                i64::from(before.y[j]),
                i64::from(before.z[j]),
            );
            let turned = turn_between(before.heading[j], now.heading[i]);
            assert!(
                then.2 > 0 || z > 0 || turned.abs() <= MAX_TURN_DD,
                "{} {phase:?} turned {turned} tenths of a degree in the second to {t}, at ({x}, {y}): {:#?}",
                now.ids[i],
                recent_legs(session, now.ids[i], t)
            );
            let moved = distance3(then, (x, y, z));
            assert!(
                moved <= MAX_SPEED_DM_S + 1,
                "M3: {} {phase:?} moved {moved} dm in the second to {t}, from {then:?} to {:?}: {:#?}",
                now.ids[i],
                (x, y, z),
                recent_legs(session, now.ids[i], t)
            );
        }
    }
}

/// Runs `session` to its end, calling `meddle` every minute and checking
/// every frame.
fn play_through(session: &mut Session, mut meddle: impl FnMut(&mut Session, Ms)) {
    let mut ring: Vec<FrameColumns> = vec![FrameColumns::default(); 4];
    let mut sampled: u64 = 0;
    let end = hours(session.options().site) * MS_PER_HOUR;
    let mut t = 0;
    while t < end {
        let next = t + MS_PER_MINUTE;
        session.advance_to(next);
        meddle(session, next);
        let mut s = t + STEP_MS;
        while s <= next {
            let slot = usize::try_from(sampled % 4).unwrap();
            let second_ago = std::mem::take(&mut ring[slot]);
            let mut frame = FrameColumns::default();
            session.planner().frame(s, &mut frame);
            check_frame(session, &frame, (sampled >= 4).then_some(&second_ago), s);
            ring[slot] = frame;
            sampled += 1;
            s += STEP_MS;
        }
        t = next;
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_planner_invariants_hold_over_disrupted_days() {
    for preset in presets() {
        let mut movements = 0;
        let mut forced = 0;
        for seed in seeds() {
            let mut session = Session::new(SessionOptions {
                seed,
                site: preset.into(),
                surprises: SurpriseLevel::Occasional,
                ..SessionOptions::default()
            });
            let runway = session.scene().runways[0].name.clone();
            play_through(&mut session, |session, at| {
                if at == 90 * MS_PER_MINUTE {
                    assert!(session.close_runway(&runway, 30).accepted);
                }
            });
            movements += session.planner().movements();
            forced += session.planner().forced_blends();
            if setting("PLAY_MOTION_VERBOSE").is_some() {
                eprintln!(
                    "seed {seed} {preset:?}: {} forced in {}",
                    session.planner().forced_blends(),
                    session.planner().movements()
                );
            }
            assert_eq!(
                session.airport().stats().rejected,
                0,
                "seed {seed} {preset:?}"
            );
        }
        eprintln!("{preset:?}: {forced} forced blends in {movements} movements");
        assert!(
            forced * 1_000 < movements * most_forced(preset),
            "{preset:?}: {forced} forced blends in {movements} movements"
        );
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_planner_invariants_hold_when_a_busy_airport_reopens_after_a_long_stop() {
    for seed in seeds() {
        for preset in presets() {
            let mut session = Session::new(SessionOptions {
                seed,
                site: preset.into(),
                traffic: TrafficLevel::Busy,
                surprises: SurpriseLevel::Occasional,
                ..SessionOptions::default()
            });
            let terminal = session.scene().terminals[0].name.clone();
            let gates = u16::try_from(session.scene().terminals[0].stands.len()).unwrap();
            play_through(&mut session, |session, at| {
                let result = match at / MS_PER_MINUTE {
                    70 => session.set_gates(&terminal, 1),
                    80 => session.ground_stop(StopScope::Departures),
                    150 => session.lift_ground_stop(),
                    170 => session.set_gates(&terminal, gates),
                    _ => return,
                };
                assert!(result.accepted, "seed {seed} {preset:?}: {result:?}");
            });
            assert!(session.planner().movements() > 0, "seed {seed} {preset:?}");
        }
    }
}

/// How many of a thousand movements may be forced over all the designs.
const MOST_FORCED_AT_DESIGNS: u64 = 40;

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_planner_invariants_hold_at_any_design() {
    let count = setting("PLAY_DESIGNS").map_or(20, |n| n.parse().unwrap());
    let (mut movements, mut forced) = (0, 0);
    for seed in seeds().start..seeds().start + count {
        let design = designs::random(seed);
        let mut session = Session::new(SessionOptions {
            seed,
            site: design.into(),
            surprises: SurpriseLevel::Occasional,
            ..SessionOptions::default()
        });
        let runway = session.scene().runways[0].name.clone();
        let code = design.code();
        let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            play_through(&mut session, |session, at| {
                if at == 90 * MS_PER_MINUTE {
                    assert!(session.close_runway(&runway, 30).accepted);
                }
            });
        }));
        assert!(played.is_ok(), "seed {seed} at {code}");
        assert_eq!(
            session.airport().stats().rejected,
            0,
            "seed {seed} at {code}"
        );
        let here = (
            session.planner().movements(),
            session.planner().forced_blends(),
        );
        if setting("PLAY_MOTION_VERBOSE").is_some() {
            eprintln!("seed {seed} {code}: {} forced in {}", here.1, here.0);
        }
        movements += here.0;
        forced += here.1;
    }
    eprintln!("{count} designs: {forced} forced blends in {movements} movements");
    assert!(forced * 1_000 < movements * MOST_FORCED_AT_DESIGNS);
}
