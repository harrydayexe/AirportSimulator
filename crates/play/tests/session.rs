//! P5 and P6: the live session, its slicing and its surprises.

use std::collections::BTreeMap;

use airport::command::{Emergency, StopScope, Surface, Visibility};
use airport::{MS_PER_HOUR, MS_PER_MINUTE, Ms};
use det::Rng;
use play::Preset;
use play::demand::{Demand, TrafficLevel};
use play::disruptions::DisruptionKind;
use play::events::{EventKind, EventLine};
use play::motion::FrameColumns;
use play::session::{CommandResult, MAX_TICK_MS, Session, SessionOptions, Speed};
use play::stops::stop_ms;
use play::surprise::{SurpriseKind, SurpriseLevel};
use play::track::Phase;

fn options(seed: u64, preset: Preset, surprises: SurpriseLevel) -> SessionOptions {
    SessionOptions {
        seed,
        site: preset.into(),
        surprises,
        ..SessionOptions::default()
    }
}

/// The user's commands of a scripted run, by sim time.
fn script(session: &mut Session, at: Ms) {
    let runway = session.scene().runways[0].name.clone();
    match at {
        t if t == 40 * MS_PER_MINUTE => {
            assert!(session.close_runway(&runway, 25).accepted);
        }
        t if t == 70 * MS_PER_MINUTE => {
            assert!(session.ground_stop(StopScope::Departures).accepted);
        }
        t if t == 85 * MS_PER_MINUTE => {
            assert!(session.lift_ground_stop().accepted);
            let _ = session.set_wind(270, 18, Some(30));
        }
        t if t == 100 * MS_PER_MINUTE => {
            let _ = session.set_surprises(SurpriseLevel::Frequent);
            let ids = session.frame().ids.clone();
            for id in ids {
                let _ = session.declare_emergency(id, Emergency::PanPan);
            }
        }
        _ => {}
    }
}

const SCRIPT_TIMES: [Ms; 4] = [
    40 * MS_PER_MINUTE,
    70 * MS_PER_MINUTE,
    85 * MS_PER_MINUTE,
    100 * MS_PER_MINUTE,
];

/// Lets time pass up to `end` in steps of `step`.
fn step_to(session: &mut Session, end: Ms, step: Ms) {
    while session.now_ms() < end {
        session.advance_to((session.now_ms() + step).min(end));
    }
}

/// Sample times for frames: every 10 minutes.
fn samples(end: Ms) -> Vec<Ms> {
    (1..=end / (10 * MS_PER_MINUTE))
        .map(|k| k * 10 * MS_PER_MINUTE)
        .collect()
}

/// Runs the script to `end`, stepping with `next(now, stop)`, and returns
/// the frames at the sample times and the final fingerprint.
fn run(
    session: &mut Session,
    end: Ms,
    mut next: impl FnMut(Ms, Ms) -> Ms,
) -> (Vec<FrameColumns>, String) {
    let mut stops: Vec<Ms> = samples(end).into_iter().chain(SCRIPT_TIMES).collect();
    stops.push(end);
    stops.sort_unstable();
    stops.dedup();
    let mut frames = Vec::new();
    for stop in stops {
        while session.now_ms() < stop {
            let to = next(session.now_ms(), stop).min(stop);
            session.advance_to(to);
        }
        if SCRIPT_TIMES.contains(&stop) {
            script(session, stop);
        }
        if stop % (10 * MS_PER_MINUTE) == 0 {
            frames.push(session.frame().clone());
        }
    }
    (frames, session.fingerprint())
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn slicing_the_ticks_never_changes_anything() {
    let end = 2 * MS_PER_HOUR + 30 * MS_PER_MINUTE;
    for (seed, preset) in [
        (3, Preset::ParallelsAndCrossing),
        (u64::MAX, Preset::SingleRunway),
        (11, Preset::CloseParallels),
    ] {
        let opts = options(seed, preset, SurpriseLevel::Frequent);
        let mut whole = Session::new(opts);
        let (frames, fingerprint) = run(&mut whole, end, |_, stop| stop);
        let mut rng = Rng::new(seed ^ 0x5eed);
        let mut sliced = Session::new(opts);
        sliced.set_speed(Speed::X120);
        let (sliced_frames, sliced_fingerprint) = run(&mut sliced, end, |now, _| {
            now + (1 + rng.below(u64::from(MAX_TICK_MS))) * 120
        });
        assert_eq!(fingerprint, sliced_fingerprint, "seed {seed}");
        assert_eq!(frames.len(), sliced_frames.len());
        for (k, (a, b)) in frames.iter().zip(&sliced_frames).enumerate() {
            assert_eq!(a, b, "seed {seed}, frame {k}");
        }
        assert!(
            frames.iter().any(|f| !f.is_empty()),
            "seed {seed}: nothing moved"
        );
    }
}

#[test]
fn tick_counts_at_most_a_quarter_second_at_the_session_speed() {
    let mut session = Session::new(SessionOptions::default());
    session.tick(100);
    assert_eq!(session.now_ms(), 2_000);
    session.tick(60_000);
    assert_eq!(session.now_ms(), 2_000 + 250 * 20);
    session.set_speed(Speed::Paused);
    session.tick(200);
    assert_eq!(session.now_ms(), 7_000);
    assert_eq!(session.clock_text(), "Day 1, 06:00");
    session.advance_to(18 * MS_PER_HOUR + 61 * MS_PER_MINUTE);
    assert_eq!(session.clock_text(), "Day 2, 01:01");
}

#[test]
fn a_command_at_the_time_of_a_request_applies_after_it() {
    let mut live = Session::new(options(
        21,
        Preset::ParallelsAndCrossing,
        SurpriseLevel::Off,
    ));
    live.advance_to(90 * MS_PER_MINUTE);
    let due = live.next_request_ms().expect("traffic");
    assert!(due > live.now_ms());
    let before = live.planner().tracks().keys().max().copied();
    live.advance_to(due);
    let newest = live.planner().tracks().keys().max().copied();
    assert_ne!(before, newest, "the request due at {due} has run");
    let id = newest.unwrap();
    let flight = live.planner().flight_of(id).unwrap().to_owned();
    let result: CommandResult = live.declare_emergency(id, Emergency::PanPan);
    assert!(result.accepted, "{}", result.message);
    live.advance_to(due + MS_PER_MINUTE);

    let declared = live
        .events()
        .into_iter()
        .filter(|e| e.kind == EventKind::Emergency && e.flight.as_deref() == Some(&flight))
        .count();
    assert_eq!(declared, 1);
}

#[test]
fn commands_are_checked_before_they_reach_the_airport() {
    let mut session = Session::new(options(2, Preset::SingleRunway, SurpriseLevel::Off));
    session.advance_to(MS_PER_HOUR);
    let refused = session.close_runway("09", 0);
    assert!(!refused.accepted && !refused.message.is_empty());
    assert!(!session.close_runway("09", 24 * 60 + 1).accepted);
    assert!(!session.set_gates("T9", 3).accepted);
    let stands = u16::try_from(session.scene().terminals[0].stands.len()).unwrap();
    assert!(!session.set_gates("T1", stands + 1).accepted);
    assert!(session.set_gates("T1", stands).accepted);
    assert!(
        !session
            .declare_emergency(u32::MAX, Emergency::Mayday)
            .accepted
    );
    let unknown = session.open_runway("04");
    assert!(!unknown.accepted && !unknown.message.is_empty());
    assert!(session.close_runway("27", 24 * 60).accepted);
}

/// Hours of the long run: 48 by default, `PLAY_HOURS` to change.
#[expect(
    clippy::disallowed_methods,
    reason = "the length of the run is test configuration, not simulation input"
)]
fn long_hours() -> u64 {
    std::env::var("PLAY_HOURS")
        .ok()
        .and_then(|h| h.parse().ok())
        .unwrap_or(48)
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn two_days_of_traffic_are_never_refused_and_the_queue_stays_bounded() {
    let hours = long_hours();
    for preset in Preset::INVENTED {
        let mut session = Session::new(options(13, preset, SurpriseLevel::Occasional));
        let mut longest = 0;
        for h in 1..=hours {
            session.advance_to(h * MS_PER_HOUR);
            longest = longest.max(session.airport().queue_len());
        }
        let stats = session.airport().stats();
        assert_eq!(stats.rejected, 0, "{preset:?}");
        assert_eq!(session.surprise_commands().1, 0, "{preset:?}");
        let demand = Demand::of(&preset.config(), TrafficLevel::Normal);
        let asked: u32 = (0..hours).map(|h| demand.arrivals.in_hour(true, h)).sum();
        let least = u64::from(asked) / 2;
        assert!(stats.landed > least, "{preset:?}: {stats:?}");
        assert!(longest < 80, "{preset:?}: queue reached {longest}");
        let history = session.history();
        assert_eq!(
            history.time_s.len(),
            288.min(usize::try_from(hours * 12 + 1).unwrap())
        );
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_calm_day_of_normal_traffic_diverts_nobody() {
    for preset in Preset::INVENTED {
        for seed in 1..=3 {
            let mut session = Session::new(options(seed, preset, SurpriseLevel::Off));
            session.advance_to(24 * MS_PER_HOUR);
            let stats = session.airport().stats();
            assert_eq!(stats.diverted, 0, "{preset:?}, seed {seed}: {stats:?}");
            assert!(stats.landed > 100, "{preset:?}, seed {seed}: {stats:?}");
        }
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn surprises_come_at_the_same_times_however_time_passes_and_are_never_refused() {
    let end = 8 * MS_PER_HOUR;
    let play = |step: Ms| {
        let mut session = Session::new(options(
            31,
            Preset::ParallelsAndCrossing,
            SurpriseLevel::Frequent,
        ));
        let mut alerts = Vec::new();
        for (stop, level) in [
            (200 * MS_PER_MINUTE, Some(SurpriseLevel::Occasional)),
            (300 * MS_PER_MINUTE, Some(SurpriseLevel::Frequent)),
            (end, None),
        ] {
            step_to(&mut session, stop, step);
            alerts.extend(surprise_lines(&mut session));
            if let Some(level) = level {
                assert!(session.set_surprises(level).accepted);
            }
        }
        assert_eq!(session.surprise_commands().1, 0);
        (alerts, session.fingerprint())
    };
    let by_minute = play(MS_PER_MINUTE);
    assert!(by_minute.0.len() >= 8, "{}", by_minute.0.len());
    assert_eq!(by_minute, play(MS_PER_HOUR));
}

#[test]
fn the_stats_count_what_happened() {
    let mut session = Session::new(options(4, Preset::CloseParallels, SurpriseLevel::Off));
    session.advance_to(3 * MS_PER_HOUR);
    let stats = session.stats();
    let snapshot = session.snapshot();
    assert_eq!(stats.landed, snapshot.stats.landed);
    assert_eq!(stats.departed, snapshot.stats.departed);
    assert_eq!(
        u64::from(stats.waiting_to_land + stats.holding_short),
        snapshot.queue.len() as u64
    );
    assert!(stats.movements_last_hour > 0);
    assert!(u64::from(stats.movements_last_hour) <= stats.landed + stats.departed);
    let history = session.history();
    assert_eq!(history.time_s.first(), Some(&0));
    assert_eq!(history.time_s.last(), Some(&10_800));
    assert_eq!(history.time_s.len(), 37);
}

const TRIGGERS: [SurpriseKind; 6] = [
    SurpriseKind::Mayday,
    SurpriseKind::PanPan,
    SurpriseKind::Incident,
    SurpriseKind::Thunderstorm,
    SurpriseKind::Fog,
    SurpriseKind::WindShift,
];

/// The alerts of surprises among `session`'s events since the last look.
fn surprise_lines(session: &mut Session) -> Vec<EventLine> {
    session
        .events()
        .into_iter()
        .filter(|e| e.kind == EventKind::Surprise)
        .collect()
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_same_triggers_reach_the_same_fingerprint_however_time_passes() {
    for preset in Preset::ALL {
        let play = |step: Ms| {
            let mut session = Session::new(options(21, preset, SurpriseLevel::Occasional));
            for (i, kind) in TRIGGERS.into_iter().enumerate() {
                step_to(&mut session, (90 + 4 * i as u64) * MS_PER_MINUTE, step);
                let result = session.trigger(kind);
                assert!(result.accepted, "{preset:?} {kind:?}: {}", result.message);
            }
            step_to(&mut session, 5 * MS_PER_HOUR, step);
            assert_eq!(session.surprise_commands().1, 0, "{preset:?}");
            (session.fingerprint(), session.frame().clone())
        };
        assert_eq!(play(10 * MS_PER_MINUTE), play(MS_PER_HOUR), "{preset:?}");
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_trigger_changes_none_of_the_surprises_that_come_later() {
    let surprises = |triggers: &[(u64, SurpriseKind)], seed, traffic| {
        let mut session = Session::new(SessionOptions {
            traffic,
            ..options(seed, Preset::MidfieldTerminal, SurpriseLevel::Frequent)
        });
        let mut skipped = 0;
        for &(minute, kind) in triggers {
            session.advance_to(minute * MS_PER_MINUTE);
            skipped += surprise_lines(&mut session).len();
            let _ = session.trigger(kind);
            let _ = surprise_lines(&mut session);
        }
        let mut lines = BTreeMap::new();
        while session.now_ms() < 12 * MS_PER_HOUR {
            session.skip(30);
            lines.extend(surprise_lines(&mut session).into_iter().map(|e| {
                let name = e.text.split([':', ' ']).next().unwrap().to_owned();
                (e.at_s, name)
            }));
        }
        (session.surprise_counts().0, skipped, lines)
    };
    let pressed = TRIGGERS.map(|kind| (120, kind));
    for seed in 0..12 {
        for (traffic, triggers) in [
            (TrafficLevel::Normal, &pressed[..]),
            (TrafficLevel::Quiet, &[(60, SurpriseKind::Fog)][..]),
        ] {
            let (drawn, _, without) = surprises(&[], seed, traffic);
            let (drawn_with, before, with) = surprises(triggers, seed, traffic);
            assert_eq!(drawn, drawn_with, "seed {seed}");
            let shared = with.iter().filter(|(at, _)| without.contains_key(at));
            let mut same = before;
            for (at, name) in shared {
                assert_eq!(without[at], *name, "seed {seed} at {at}");
                same += 1;
            }
            assert!(
                same + 4 >= without.len(),
                "seed {seed}: {without:?} {with:?}"
            );
        }
    }
}

#[test]
fn an_emergency_can_only_be_made_worse() {
    let mut session = Session::new(options(4, Preset::MidfieldTerminal, SurpriseLevel::Off));
    session.skip(120);
    for runway in session.scene().runways.clone() {
        assert!(session.close_runway(&runway.name, 60).accepted);
    }
    session.skip(8);
    let can = |session: &Session, id| {
        let card = session.card(id).expect("a plane with nowhere to land");
        (card.can_declare, card.can_pan_pan)
    };
    let ids = session.frame().ids.clone();
    let id = ids.into_iter().find(|&id| can(&session, id).0).unwrap();
    assert_eq!(can(&session, id), (true, true));
    assert!(session.declare_emergency(id, Emergency::PanPan).accepted);
    assert_eq!(can(&session, id), (true, false));
    assert!(!session.declare_emergency(id, Emergency::PanPan).accepted);
    assert!(session.declare_emergency(id, Emergency::Mayday).accepted);
    assert_eq!(can(&session, id), (false, false));
    assert!(!session.declare_emergency(id, Emergency::Mayday).accepted);
}

#[test]
fn only_a_closure_the_user_made_can_be_lifted() {
    let mut session = Session::new(options(1, Preset::MidfieldTerminal, SurpriseLevel::Off));
    session.skip(75);
    let shut = |session: &Session| {
        let runways = &session.airfield().runways;
        let closed = runways.iter().find(|r| r.closed_until_s.is_some());
        closed.map(|r| (r.name.clone(), r.can_reopen))
    };
    assert!(session.trigger(SurpriseKind::Incident).accepted);
    let (runway, can_reopen) = shut(&session).expect("a runway closed");
    assert!(!can_reopen);
    let refused = session.open_runway(&runway);
    assert!(!refused.accepted);
    assert!(
        refused
            .message
            .starts_with(&format!("{runway} can't be reopened before ")),
        "{}",
        refused.message
    );
    assert!(session.close_runway(&runway, 60).accepted);
    assert_eq!(shut(&session), Some((runway.clone(), true)));
    assert!(session.open_runway(&runway).accepted);
    assert_eq!(
        shut(&session),
        Some((runway, false)),
        "the incident goes on"
    );
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn busy_traffic_after_long_skips_takes_off_within_the_speed_limit() {
    let mut session = Session::new(SessionOptions {
        traffic: TrafficLevel::Busy,
        ..options(52, Preset::MidfieldTerminal, SurpriseLevel::Occasional)
    });
    session.skip(79);
    session.skip(180);
    assert!(session.stats().departed > 0);
}

#[test]
fn a_trigger_that_cannot_happen_says_why_and_changes_nothing() {
    let mut session = Session::new(options(5, Preset::SingleRunway, SurpriseLevel::Off));
    let refused = |session: &mut Session, kind, message: &str| {
        let before = (session.fingerprint(), session.surprise_commands());
        let result = session.trigger(kind);
        assert!(!result.accepted, "{kind:?}");
        assert_eq!(result.message, message);
        let after = (session.fingerprint(), session.surprise_commands());
        assert_eq!(before, after, "{kind:?}");
    };
    refused(
        &mut session,
        SurpriseKind::Mayday,
        "No arrival is waiting to land",
    );
    refused(&mut session, SurpriseKind::PanPan, "No flight is waiting");
    session.advance_to(MS_PER_HOUR);
    for (kind, message) in [
        (
            SurpriseKind::Thunderstorm,
            "There is already a thunderstorm",
        ),
        (SurpriseKind::Fog, "It is already foggy"),
        (
            SurpriseKind::Incident,
            "Every runway in use is already closed",
        ),
    ] {
        assert!(session.trigger(kind).accepted, "{kind:?}");
        refused(&mut session, kind, message);
    }
}

#[test]
fn a_mayday_names_its_flight_and_an_incident_its_runway() {
    let mut session = Session::new(options(5, Preset::MidfieldTerminal, SurpriseLevel::Off));
    session.advance_to(90 * MS_PER_MINUTE);
    let _ = session.events();
    assert!(session.trigger(SurpriseKind::Mayday).accepted);
    assert!(session.trigger(SurpriseKind::Incident).accepted);
    let lines = surprise_lines(&mut session);
    let [mayday, incident] = &lines[..] else {
        panic!("{lines:?}");
    };
    let flight = mayday.flight.as_deref().expect("a flight");
    assert!(mayday.text.ends_with(flight), "{}", mayday.text);
    assert!(session.planner().id_of(flight).is_some());
    let runway = incident.runway.as_deref().expect("a runway");
    assert!(session.airfield().runways.iter().any(|r| r.name == runway));
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_triggered_mayday_goes_to_a_plane_in_the_scene_if_one_is_waiting_there() {
    let mut in_scene = 0;
    for seed in 0..12 {
        let mut session = Session::new(options(seed, Preset::MidfieldTerminal, SurpriseLevel::Off));
        session.advance_to(75 * MS_PER_MINUTE);
        session.events();
        let frame = session.frame().clone();
        let waiting: Vec<String> = (0..frame.len())
            .filter(|&i| [Phase::Inbound as u8, Phase::Holding as u8].contains(&frame.phase[i]))
            .filter_map(|i| session.card(frame.ids[i]))
            .filter(|card| card.can_declare)
            .map(|card| card.flight)
            .collect();
        assert!(session.trigger(SurpriseKind::Mayday).accepted, "{seed}");
        let flight = session
            .events()
            .into_iter()
            .find_map(|e| e.flight)
            .expect("the mayday names its flight");
        assert_eq!(
            waiting.contains(&flight),
            !waiting.is_empty(),
            "seed {seed}: {flight}, with {waiting:?} in the scene"
        );
        in_scene += usize::from(!waiting.is_empty());
    }
    assert!(in_scene > 6, "only {in_scene} seeds had an arrival in view");
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_second_storm_keeps_the_runways_wet_until_its_own_drying_ends() {
    for seed in 0..20 {
        let mut session = Session::new(options(seed, Preset::SingleRunway, SurpriseLevel::Off));
        let step = |session: &mut Session| session.advance_to(session.now_ms() + MS_PER_MINUTE);
        session.advance_to(MS_PER_HOUR);
        assert!(session.trigger(SurpriseKind::Thunderstorm).accepted);
        while session.airfield().storm_until_s.is_some() {
            step(&mut session);
        }
        session.advance_to(session.now_ms().max(MS_PER_HOUR + 20 * MS_PER_MINUTE));
        assert_eq!(session.airfield().surface, Surface::Wet);
        assert!(session.trigger(SurpriseKind::Thunderstorm).accepted);
        while session.airfield().storm_until_s.is_some() {
            assert_eq!(session.airfield().surface, Surface::Wet, "seed {seed}");
            step(&mut session);
        }
        let lifted = session.now_ms();
        while session.airfield().surface == Surface::Wet {
            step(&mut session);
        }
        let dried_after = session.now_ms() - lifted;
        assert!(
            (29 * MS_PER_MINUTE..=61 * MS_PER_MINUTE).contains(&dried_after),
            "seed {seed}: dried after {dried_after} ms"
        );
        session.advance_to(session.now_ms() + 3 * MS_PER_HOUR);
        assert_eq!(session.airfield().surface, Surface::Dry, "seed {seed}");
    }
}

#[test]
fn fog_ends_when_its_own_time_is_up_even_after_an_earlier_one_was_cleared() {
    let mut session = Session::new(options(8, Preset::SingleRunway, SurpriseLevel::Off));
    session.advance_to(MS_PER_HOUR);
    assert!(session.trigger(SurpriseKind::Fog).accepted);
    assert!(session.airfield().fog_until_s.is_some());
    let cleared = session.set_conditions(Visibility::Good, Surface::Dry);
    assert!(cleared.accepted);
    assert_eq!(session.airfield().fog_until_s, None);
    session.advance_to(100 * MS_PER_MINUTE);
    assert!(session.trigger(SurpriseKind::Fog).accepted);
    let until = session.airfield().fog_until_s.expect("fog");
    session.advance_to(u64::from(until) * 1_000 - 1_000);
    assert_eq!(session.airfield().visibility, Visibility::Low);
    session.advance_to(u64::from(until) * 1_000);
    assert_eq!(session.airfield().visibility, Visibility::Good);
}

#[test]
fn an_old_fog_does_not_clear_low_visibility_the_user_set_since() {
    let mut session = Session::new(options(1, Preset::SingleRunway, SurpriseLevel::Off));
    session.advance_to(MS_PER_HOUR);
    assert!(session.trigger(SurpriseKind::Fog).accepted);
    let until = session.airfield().fog_until_s;
    assert!(until.is_some());
    // Changing only the surface leaves the fog to clear when it was going to.
    assert!(
        session
            .set_conditions(Visibility::Low, Surface::Wet)
            .accepted
    );
    assert_eq!(session.airfield().fog_until_s, until);
    for visibility in [Visibility::Good, Visibility::Low] {
        assert!(session.set_conditions(visibility, Surface::Wet).accepted);
        assert_eq!(session.airfield().fog_until_s, None);
    }
    session.advance_to(5 * MS_PER_HOUR);
    assert_eq!(session.airfield().visibility, Visibility::Low);
    assert_eq!(session.airfield().surface, Surface::Wet);
}

#[test]
fn an_old_storm_does_not_dry_runways_the_user_wetted_since() {
    let mut session = Session::new(options(1, Preset::SingleRunway, SurpriseLevel::Off));
    session.advance_to(MS_PER_HOUR);
    assert!(session.trigger(SurpriseKind::Thunderstorm).accepted);
    assert_eq!(session.airfield().surface, Surface::Wet);
    for surface in [Surface::Dry, Surface::Wet] {
        assert!(session.set_conditions(Visibility::Good, surface).accepted);
    }
    // The storm itself still ends.
    assert!(session.airfield().storm_until_s.is_some());
    session.advance_to(6 * MS_PER_HOUR);
    assert_eq!(session.airfield().storm_until_s, None);
    assert_eq!(session.airfield().surface, Surface::Wet);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_skip_is_the_same_as_letting_the_time_pass_and_goes_a_day_at_most() {
    let start = || {
        Session::new(options(
            3,
            Preset::MidfieldTerminal,
            SurpriseLevel::Occasional,
        ))
    };
    let (mut skipped, mut played) = (start(), start());
    skipped.skip(75);
    while played.now_ms() < 75 * MS_PER_MINUTE {
        played.advance_to(played.now_ms() + 10_000);
    }
    assert_eq!(skipped.clock_text(), "Day 1, 07:15");
    assert_eq!(skipped.fingerprint(), played.fingerprint());
    assert_eq!(skipped.frame(), played.frame());
    skipped.skip(u16::MAX);
    assert_eq!(skipped.now_ms(), (75 + 24 * 60) * MS_PER_MINUTE);
}

#[test]
fn a_card_says_what_an_aircraft_is_doing_until_it_has_gone() {
    let mut session = Session::new(options(4, Preset::MidfieldTerminal, SurpriseLevel::Off));
    session.skip(120);
    assert_eq!(session.card(u32::MAX), None);
    let mut said = std::collections::BTreeSet::new();
    for id in session.frame().ids.clone() {
        let card = session.card(id).expect("a plane in the frame has a card");
        assert_eq!(session.planner().flight_of(id), Some(card.flight.as_str()));
        said.insert(card.doing.trim_end_matches(char::is_numeric).to_owned());
    }
    assert!(said.contains("Parked at gate "), "{said:?}");
    assert!(said.contains("Taxiing to gate "), "{said:?}");

    assert!(session.trigger(SurpriseKind::Thunderstorm).accepted);
    session.skip(8);
    let waiting = session.snapshot().queue;
    let late = waiting
        .iter()
        .filter_map(|f| session.planner().id_of(&f.flight))
        .filter_map(|id| Some((id, session.card(id)?)))
        .find(|(_, card)| card.doing == "Waiting to land" && card.delay.ends_with("min late"));
    let (id, card) = late.expect("a plane kept waiting by the storm");
    assert!(card.can_declare && card.can_pan_pan);
    assert!(session.declare_emergency(id, Emergency::Mayday).accepted);
    assert!(!session.card(id).expect("still there").can_declare);
    session.skip(4 * 60);
    assert_eq!(session.card(id).map(|c| c.can_declare), None);
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_card_gives_the_gate_or_runway_and_the_onward_flight() {
    let mut session = Session::new(options(4, Preset::MidfieldTerminal, SurpriseLevel::Off));
    session.skip(60);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..240 {
        session.advance_to(session.now_ms() + 30_000);
        let airfield = session.airport().snapshot();
        for (row, id) in session.frame().ids.iter().enumerate() {
            let card = session.card(*id).expect("a plane in the frame has a card");
            let phase = Phase::ALL[usize::from(session.frame().phase[row])];
            let ends = ["Runway 09L", "Runway 09R", "Runway 27L", "Runway 27R"];
            match phase {
                Phase::TaxiIn | Phase::AtGate => {
                    let gates = airfield.ground.as_ref().unwrap().terminals[0].gates.iter();
                    let gate = gates
                        .clone()
                        .find(|g| g.flight == card.flight)
                        .expect("the airport has it at a gate");
                    assert_eq!(card.place, format!("Gate {}", gate.gate));
                    let leaves = gate.onward.as_ref().expect("every arrival leaves again");
                    assert!(
                        card.onward
                            .starts_with(&format!("Leaves as {leaves}, due ")),
                        "{}",
                        card.onward
                    );
                }
                Phase::Rollout | Phase::Approach => {
                    assert!(ends.contains(&card.place.as_str()), "{}", card.place);
                    assert!(!card.onward.is_empty());
                }
                Phase::TaxiOut | Phase::HoldingShort | Phase::TakeOffRoll | Phase::Climb => {
                    assert!(ends.contains(&card.place.as_str()), "{}", card.place);
                    assert_eq!(card.onward, "", "it already left as this flight");
                }
                Phase::Holding | Phase::Inbound | Phase::GoAround => assert_eq!(card.place, ""),
                _ => {}
            }
            seen.insert(phase as u8);
        }
    }
    for phase in [Phase::TaxiIn, Phase::Rollout, Phase::TakeOffRoll] {
        assert!(seen.contains(&(phase as u8)), "never saw {phase:?}");
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_airfield_version_changes_exactly_when_the_airfield_does() {
    let mut session = Session::new(options(
        6,
        Preset::MidfieldTerminal,
        SurpriseLevel::Frequent,
    ));
    let mut last = (session.airfield_version(), session.airfield().clone());
    let mut changes = 0;
    while session.now_ms() < 8 * MS_PER_HOUR {
        session.advance_to(session.now_ms() + 5_000);
        let now = (session.airfield_version(), session.airfield().clone());
        assert_eq!(now.0 != last.0, now.1 != last.1, "at {}", session.now_ms());
        changes += u32::from(now.0 != last.0);
        last = now;
    }
    assert!(changes > 100, "{changes} changes");
}

#[test]
fn the_session_lists_its_disruptions_as_they_begin_and_end() {
    let mut session = Session::new(options(2, Preset::MidfieldTerminal, SurpriseLevel::Off));
    session.skip(90);
    let runway = session.scene().runways[0].name.clone();
    assert!(session.close_runway(&runway, 30).accepted);
    let rows = |session: &Session| -> Vec<(u32, Option<u32>, String, String)> {
        session
            .disruptions()
            .into_iter()
            .filter(|d| d.kind != DisruptionKind::PanPan)
            .map(|d| (d.at_s, d.ended_s, d.text, d.detail))
            .collect()
    };
    let closed = |ended, detail: &str| (5_400, ended, "09L/27R closed".into(), detail.into());
    assert_eq!(rows(&session), [closed(None, "Until 08:00")]);
    session.skip(40);
    assert_eq!(rows(&session), [closed(Some(7_200), "Lasted 30 min")]);
    for kind in [
        SurpriseKind::Fog,
        SurpriseKind::WindShift,
        SurpriseKind::Thunderstorm,
    ] {
        assert!(session.trigger(kind).accepted, "{kind:?}");
        session.skip(1);
    }
    let begun: Vec<(u32, bool, String)> = rows(&session)
        .into_iter()
        .map(|(at_s, ended_s, text, _)| (at_s, ended_s.is_some(), text))
        .collect();
    assert_eq!(
        begun,
        [
            (7_920, false, "Thunderstorm".into()),
            (7_800, false, "Fog".into()),
            (7_860, true, "Wind shift".into()),
            (5_400, true, "09L/27R closed".into()),
        ]
    );
    let until = |session: &Session, text: &str| {
        let rows = rows(session);
        rows.into_iter().find(|r| r.2 == text).expect("a row").3
    };
    for text in ["Fog", "Thunderstorm"] {
        assert!(until(&session, text).starts_with("Until "), "{text}");
    }
    session.skip(5 * 60);
    for text in ["Fog", "Thunderstorm"] {
        assert!(until(&session, text).starts_with("Lasted "), "{text}");
    }
}

/// The longest unbroken time from `session`'s now that `flight` is shown
/// standing on a runway, watched every second until it has moved off to its
/// gate, and what its card, its runway and the headline said meanwhile.
fn watch_stop(session: &mut Session, flight: &str) -> Ms {
    let id = session.planner().id_of(flight).expect("a plane");
    let end = session.now_ms() + 2 * MS_PER_HOUR;
    let mut stood = 0;
    while session.now_ms() < end {
        session.advance_to(session.now_ms() + 1_000);
        let track = &session.planner().tracks()[&id];
        let Some(phase) = track.leg_at(session.now_ms()).map(|leg| leg.phase) else {
            continue;
        };
        if phase == Phase::Stopped {
            stood += 1_000;
            let card = session.card(id).expect("a card");
            let end = card.place.strip_prefix("Runway ").expect("a runway");
            let words = format!("{flight} stopped on {end}, emergency services attending");
            assert_eq!(card.doing, words);
            assert_eq!(session.airfield().headline, words);
            assert!(session.airfield().runways.iter().any(|r| r.notice == words));
        } else if stood > 0 || phase == Phase::TaxiIn {
            assert!(session.airfield().headline.contains("being inspected"));
            return stood;
        }
    }
    panic!("{flight} never left its runway");
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_mayday_stops_for_the_same_time_whoever_declares_it() {
    let (mut stopped, mut taxied_off) = (0, 0);
    for seed in 0..6 {
        let start = || {
            let mut session =
                Session::new(options(seed, Preset::MidfieldTerminal, SurpriseLevel::Off));
            session.advance_to(75 * MS_PER_MINUTE);
            session.events();
            session
        };
        let mut button = start();
        assert!(button.trigger(SurpriseKind::Mayday).accepted, "{seed}");
        let flight = button.events().into_iter().find_map(|e| e.flight);
        let flight = flight.expect("the mayday names its flight");
        let stood = watch_stop(&mut button, &flight);
        assert_eq!(stood, stop_ms(seed, &flight), "seed {seed}: {flight}");
        let mut card = start();
        let id = card.planner().id_of(&flight).expect("a plane");
        assert!(card.declare_emergency(id, Emergency::Mayday).accepted);
        assert_eq!(watch_stop(&mut card, &flight), stood, "seed {seed}");
        if stood > 0 {
            stopped += 1;
        } else {
            taxied_off += 1;
        }
    }
    assert!(stopped > 0 && taxied_off > 0, "{stopped}, {taxied_off}");
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_mayday_that_comes_as_a_surprise_stops_for_that_time_too() {
    let mut stopped = 0;
    for seed in 0..4 {
        let mut session = Session::new(options(
            seed,
            Preset::MidfieldTerminal,
            SurpriseLevel::Frequent,
        ));
        let mut seen = std::collections::BTreeSet::new();
        while session.now_ms() < 12 * MS_PER_HOUR {
            session.advance_to(session.now_ms() + MS_PER_MINUTE);
            for track in session.planner().tracks().values() {
                let now = track.leg_at(session.now_ms());
                let Some(leg) = now.filter(|l| l.phase == Phase::Stopped) else {
                    continue;
                };
                let stood = leg.end_ms.expect("a stop ends") - leg.start_ms;
                if seen.insert(track.flight.clone()) {
                    assert_eq!(stood, stop_ms(seed, &track.flight), "{}", track.flight);
                    stopped += 1;
                }
            }
        }
    }
    assert!(stopped > 5, "only {stopped} stops");
}
