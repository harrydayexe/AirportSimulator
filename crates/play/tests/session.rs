//! P5 and P6: the live session, its slicing, its records and its
//! surprises.

use airport::command::{Emergency, StopScope};
use airport::{MS_PER_HOUR, MS_PER_MINUTE, Ms};
use det::Rng;
use play::Preset;
use play::events::EventKind;
use play::motion::FrameColumns;
use play::session::{CommandResult, MAX_TICK_MS, Session, SessionOptions, Speed};
use play::surprise::SurpriseLevel;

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
    record.format = 2;
    assert!(Session::from_record(&serde_json::to_string(&record).unwrap()).is_err());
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
