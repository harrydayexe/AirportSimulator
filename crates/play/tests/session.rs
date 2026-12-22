//! P5 and P6: the live session, its slicing, its records and its
//! surprises.

use std::collections::BTreeMap;

use airport::command::{Emergency, StopScope, Surface, Visibility};
use airport::{MS_PER_HOUR, MS_PER_MINUTE, Ms};
use det::Rng;
use play::Preset;
use play::events::{EventKind, EventLine};
use play::feed::TrafficLevel;
use play::motion::FrameColumns;
use play::session::{
    CommandResult, FIRST_RECORD_FORMAT, MAX_TICK_MS, RECORD_FORMAT, Record, Session,
    SessionOptions, Speed,
};
use play::surprise::{SurpriseKind, SurpriseLevel};
use play::track::Phase;

fn options(seed: u64, preset: Preset, surprises: SurpriseLevel) -> SessionOptions {
    SessionOptions {
        seed,
        preset,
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
        assert_eq!(whole.log(), sliced.log());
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
fn a_record_saved_halfway_replays_to_the_same_fingerprint() {
    let half = 110 * MS_PER_MINUTE;
    for (seed, preset) in [
        (5, Preset::ParallelsAndCrossing),
        (6, Preset::CloseParallels),
    ] {
        let mut live = Session::new(options(seed, preset, SurpriseLevel::Frequent));
        let _ = run(&mut live, half, |_, stop| stop);
        let json = live.record_json();
        assert!(!live.log().is_empty());
        let mut replay = Session::from_record(&json).expect("a record");
        assert!(replay.replay_pending());
        for k in 1..=11 {
            replay.advance_to(k * 10 * MS_PER_MINUTE);
        }
        assert!(!replay.replay_pending());
        assert_eq!(replay.fingerprint(), live.fingerprint(), "seed {seed}");
        assert_eq!(replay.frame(), live.frame());
        assert_eq!(replay.log(), live.log());
        assert!(
            !replay
                .events()
                .iter()
                .any(|e| e.kind == EventKind::RecordMismatch)
        );
        assert_eq!(replay.surprise_counts(), live.surprise_counts());
        assert_eq!(replay.record_json(), json);
        replay.advance_to(half + MS_PER_HOUR);
        live.advance_to(half + MS_PER_HOUR);
        assert_eq!(replay.fingerprint(), live.fingerprint());
    }
}

#[test]
fn a_record_from_another_version_raises_an_alert_and_carries_on() {
    let mut live = Session::new(options(8, Preset::SingleRunway, SurpriseLevel::Off));
    live.advance_to(30 * MS_PER_MINUTE);
    let mut record = live.record();
    record.fingerprint = "0000000000000000".to_owned();
    let json = serde_json::to_string(&record).unwrap();
    let mut replay = Session::from_record(&json).unwrap();
    replay.advance_to(31 * MS_PER_MINUTE);
    let alerts: Vec<_> = replay
        .events()
        .into_iter()
        .filter(|e| e.kind == EventKind::RecordMismatch)
        .collect();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].at_s, 1_800);
    assert!(Session::from_record("{}").is_err());
    for format in [0, RECORD_FORMAT + 1] {
        record.format = format;
        assert!(Session::from_record(&serde_json::to_string(&record).unwrap()).is_err());
    }
}

#[test]
fn a_command_at_the_time_of_a_request_applies_after_it_live_and_replayed() {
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
    assert!(result.logged.contains(&flight));
    assert!(result.logged.contains(&format!("\"at_ms\":{due}")));
    live.advance_to(due + MS_PER_MINUTE);

    let mut replay = Session::from_record(&live.record_json()).unwrap();
    replay.advance_to(due + MS_PER_MINUTE);
    assert_eq!(replay.fingerprint(), live.fingerprint());
    let declared = replay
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
    assert!(!refused.accepted && refused.logged.is_empty());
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
    assert!(!unknown.accepted && !unknown.logged.is_empty());
    assert!(session.close_runway("27", 24 * 60).accepted);
    assert_eq!(session.log().len(), 3);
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
fn two_days_of_traffic_are_never_refused_and_the_queue_stays_bounded() {
    let hours = long_hours();
    for preset in Preset::ALL {
        let mut session = Session::new(options(13, preset, SurpriseLevel::Occasional));
        let mut longest = 0;
        for h in 1..=hours {
            session.advance_to(h * MS_PER_HOUR);
            longest = longest.max(session.airport().queue_len());
        }
        let stats = session.airport().stats();
        assert_eq!(stats.rejected, 0, "{preset:?}");
        assert_eq!(session.surprise_commands().1, 0, "{preset:?}");
        assert!(stats.landed > 30 * hours / 2, "{preset:?}: {stats:?}");
        assert!(longest < 80, "{preset:?}: queue reached {longest}");
        let history = session.history();
        assert_eq!(
            history.time_s.len(),
            288.min(usize::try_from(hours * 12 + 1).unwrap())
        );
    }
}

#[test]
fn surprises_come_at_the_same_times_live_and_replayed_and_are_never_refused() {
    let end = 8 * MS_PER_HOUR;
    let mut live = Session::new(options(
        31,
        Preset::ParallelsAndCrossing,
        SurpriseLevel::Frequent,
    ));
    let mut live_alerts = Vec::new();
    for k in 1..=end / MS_PER_MINUTE {
        live.advance_to(k * MS_PER_MINUTE);
        if k == 200 {
            let _ = live.set_surprises(SurpriseLevel::Occasional);
        }
        if k == 300 {
            let _ = live.set_surprises(SurpriseLevel::Frequent);
        }
        live_alerts.extend(
            live.events()
                .into_iter()
                .filter(|e| e.kind == EventKind::Surprise),
        );
    }
    assert!(live_alerts.len() >= 8, "{}", live_alerts.len());
    assert_eq!(live.surprise_commands().1, 0);
    let mut replay = Session::from_record(&live.record_json()).unwrap();
    let mut replay_alerts = Vec::new();
    for k in 1..=end / MS_PER_HOUR {
        replay.advance_to(k * MS_PER_HOUR);
        replay_alerts.extend(
            replay
                .events()
                .into_iter()
                .filter(|e| e.kind == EventKind::Surprise),
        );
    }
    assert_eq!(live_alerts, replay_alerts);
    assert_eq!(replay.fingerprint(), live.fingerprint());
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

#[test]
fn a_record_holds_only_what_a_user_can_do_and_replays_before_the_user_acts() {
    use airport::command::{Command, Reason};
    use play::session::{Logged, UserCommand};
    let mut live = Session::new(options(12, Preset::SingleRunway, SurpriseLevel::Off));
    live.advance_to(20 * MS_PER_MINUTE);
    let good = live.record();
    let at = |command| Logged {
        at_ms: 10 * MS_PER_MINUTE,
        command: UserCommand::Airport(command),
    };
    for bad in [
        Command::AdvanceTime { now_ms: 0 },
        Command::RequestLanding {
            flight: String::new(),
            aircraft: "A320".to_owned(),
            earliest_ms: 0,
            onward: None,
            hold_ms: None,
        },
        Command::CloseRunway {
            runway: "09/27".to_owned(),
            reason: Reason::Storm,
            reopens_ms: 20 * MS_PER_MINUTE,
        },
        Command::SetGates {
            terminal: "T1".to_owned(),
            gates: 999,
        },
    ] {
        let mut record = good.clone();
        record.commands.push(at(bad.clone()));
        let json = serde_json::to_string(&record).unwrap();
        assert!(Session::from_record(&json).is_err(), "{bad:?}");
    }

    // An emergency for a flight that is not waiting is skipped, as the
    // live session would have refused it.
    let mut record = good.clone();
    record.commands.push(at(Command::DeclareEmergency {
        flight: "NOBODY".to_owned(),
        kind: Emergency::Mayday,
    }));
    let mut replay = Session::from_record(&serde_json::to_string(&record).unwrap()).unwrap();
    assert!(!replay.close_runway("09/27", 10).accepted);
    assert!(!replay.set_surprises(SurpriseLevel::Frequent).accepted);
    replay.advance_to(20 * MS_PER_MINUTE);
    assert!(!replay.replay_pending());
    assert_eq!(replay.fingerprint(), live.fingerprint());
    assert!(replay.close_runway("09/27", 10).accepted);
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
fn a_trigger_and_its_replay_reach_the_same_fingerprint() {
    for preset in Preset::ALL {
        let mut live = Session::new(options(21, preset, SurpriseLevel::Occasional));
        for (i, kind) in TRIGGERS.into_iter().enumerate() {
            live.advance_to((90 + 4 * i as u64) * MS_PER_MINUTE);
            let result = live.trigger(kind);
            assert!(result.accepted, "{preset:?} {kind:?}: {}", result.message);
            assert!(result.logged.contains("trigger"), "{}", result.logged);
        }
        assert_eq!(live.log().len(), TRIGGERS.len(), "only the triggers");
        live.advance_to(5 * MS_PER_HOUR);
        assert_eq!(live.surprise_commands().1, 0, "{preset:?}");
        let mut replay = Session::from_record(&live.record_json()).unwrap();
        replay.advance_to(5 * MS_PER_HOUR);
        assert!(!replay.replay_pending());
        assert_eq!(replay.fingerprint(), live.fingerprint(), "{preset:?}");
        assert_eq!(replay.log(), live.log(), "{preset:?}");
        assert_eq!(replay.frame(), live.frame(), "{preset:?}");
    }
}

#[test]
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

/// A record saved by the first version of the record format.
fn first_format(seed: u64, preset: Preset, level: SurpriseLevel, fingerprint: &str) -> Record {
    Record {
        format: FIRST_RECORD_FORMAT,
        seed,
        options: options(seed, preset, level),
        commands: Vec::new(),
        end_ms: 12 * MS_PER_HOUR,
        fingerprint: fingerprint.to_owned(),
    }
}

#[test]
fn records_of_the_first_format_still_reach_their_fingerprints() {
    use Preset::{CloseParallels, ParallelsAndCrossing, SingleRunway};
    use SurpriseLevel::{Frequent, Occasional};
    for (seed, preset, level, fingerprint) in [
        (3, SingleRunway, Frequent, "cc7cf5dd513f5a2a"),
        (11, ParallelsAndCrossing, Frequent, "6e6c2bec5ba3589f"),
        (5, CloseParallels, Occasional, "82606e62dbbe3dac"),
    ] {
        let record = first_format(seed, preset, level, fingerprint);
        let mut replay = Session::replaying(record.clone()).unwrap();
        replay.advance_to(record.end_ms);
        assert_eq!(replay.fingerprint(), fingerprint, "{preset:?}");
        assert_eq!(replay.record(), record, "saved again as it was");
        assert_eq!(Session::new(record.options).record().format, RECORD_FORMAT);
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
fn a_trigger_that_cannot_happen_says_why_and_is_not_logged() {
    let mut session = Session::new(options(5, Preset::SingleRunway, SurpriseLevel::Off));
    let refused = |session: &mut Session, kind, message: &str| {
        let logged = session.log().len();
        let result = session.trigger(kind);
        assert!(!result.accepted, "{kind:?}");
        assert_eq!(result.message, message);
        assert_eq!(result.logged, "");
        assert_eq!(session.log().len(), logged);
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
        (SurpriseKind::Incident, "Every runway is already closed"),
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
fn an_impossible_trigger_in_a_record_is_skipped() {
    use play::session::{Logged, UserCommand};
    let mut live = Session::new(options(12, Preset::SingleRunway, SurpriseLevel::Off));
    live.advance_to(10 * MS_PER_MINUTE);
    assert!(live.trigger(SurpriseKind::Fog).accepted);
    live.advance_to(20 * MS_PER_MINUTE);
    let mut record = live.record();
    record.commands.push(Logged {
        at_ms: 15 * MS_PER_MINUTE,
        command: UserCommand::Trigger {
            trigger: SurpriseKind::Fog,
        },
    });
    let json = serde_json::to_string(&record).unwrap();
    assert!(json.contains(r#"{"trigger":"fog"}"#), "{json}");
    let mut replay = Session::from_record(&json).unwrap();
    replay.advance_to(20 * MS_PER_MINUTE);
    assert_eq!(replay.fingerprint(), live.fingerprint());
    assert_eq!(replay.log(), live.log());
}

#[test]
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
    assert!(skipped.log().is_empty());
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
fn the_chart_marks_when_each_disruption_began() {
    let mut session = Session::new(options(2, Preset::MidfieldTerminal, SurpriseLevel::Off));
    session.skip(90);
    let runway = session.scene().runways[0].name.clone();
    assert!(session.close_runway(&runway, 30).accepted);
    session.skip(40);
    for kind in [
        SurpriseKind::Fog,
        SurpriseKind::WindShift,
        SurpriseKind::Thunderstorm,
    ] {
        assert!(session.trigger(kind).accepted, "{kind:?}");
        session.skip(1);
    }
    let history = session.history();
    let marks: Vec<(u32, &str)> = history
        .mark_s
        .iter()
        .copied()
        .zip(history.mark_text.iter().map(String::as_str))
        .filter(|(_, text)| !text.starts_with("Pan-pan"))
        .collect();
    assert_eq!(
        marks,
        [
            (5_400, "09L/27R closed"),
            (7_800, "Fog"),
            (7_860, "Wind shift"),
            (7_920, "Thunderstorm")
        ]
    );
}
