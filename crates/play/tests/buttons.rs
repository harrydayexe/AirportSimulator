//! Anyone at the page can press its buttons in any order at any time, and
//! whatever they do the session carries on: debug builds and the `paranoid`
//! feature check every rule of the planner after each step.
//! `PLAY_BUTTON_SEEDS` (a range such as `0..500`) and `PLAY_BUTTON_HOURS`
//! run more, best with `--release`; `PLAY_BUTTON_PRESET` keeps to one
//! preset, by its serde name.

mod designs;

use airport::MS_PER_HOUR;
use airport::command::{Emergency, StopScope};
use det::Rng;
use play::demand::TrafficLevel;
use play::session::{Session, SessionOptions};
use play::surprise::{SurpriseKind, SurpriseLevel};
use play::{Preset, Site};

const KINDS: [SurpriseKind; 6] = [
    SurpriseKind::Mayday,
    SurpriseKind::PanPan,
    SurpriseKind::Incident,
    SurpriseKind::Thunderstorm,
    SurpriseKind::Fog,
    SurpriseKind::WindShift,
];

/// A test setting from the environment, if set.
#[expect(
    clippy::disallowed_methods,
    reason = "seed counts and hours are test configuration, not simulation input"
)]
fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn seeds() -> std::ops::Range<u64> {
    setting("PLAY_BUTTON_SEEDS").map_or(0..6, |text| {
        let (from, to) = text.split_once("..").expect("a range such as 0..500");
        from.parse().expect("a first seed")..to.parse().expect("a last seed")
    })
}

fn presets() -> Vec<Preset> {
    let only = setting("PLAY_BUTTON_PRESET");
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

fn hours() -> u64 {
    setting("PLAY_BUTTON_HOURS").map_or(6, |text| text.parse().expect("whole hours"))
}

fn pick<T: Copy>(rng: &mut Rng, from: &[T]) -> T {
    from[usize::try_from(rng.below(from.len() as u64)).unwrap()]
}

/// Presses one button of the airport page.
fn press(session: &mut Session, rng: &mut Rng) {
    let names: Vec<String> = session
        .scene()
        .runways
        .iter()
        .map(|r| r.name.clone())
        .collect();
    let runway = names[usize::try_from(rng.below(names.len() as u64)).unwrap()].clone();
    let result = match rng.below(10) {
        0..=2 => session.close_runway(&runway, pick(rng, &[15, 30, 60])),
        3 => session.open_runway(&runway),
        4 => session.ground_stop(StopScope::All),
        5 => session.lift_ground_stop(),
        6 => {
            let terminal = session.scene().terminals[0].name.clone();
            let gates = pick(rng, &[1, 5, 20, 40, 60]);
            session.set_gates(&terminal, gates)
        }
        7 => {
            let ids = session.frame().ids.clone();
            if ids.is_empty() {
                return;
            }
            let kind = pick(rng, &[Emergency::PanPan, Emergency::Mayday]);
            session.declare_emergency(pick(rng, &ids), kind)
        }
        _ => session.trigger(pick(rng, &KINDS)),
    };
    assert_eq!(
        result.accepted,
        result.message.is_empty(),
        "a refusal says why, and nothing else does: {result:?}"
    );
}

/// Presses buttons at `site` for [`hours`], all of them drawn from `seed`.
fn press_for_hours(seed: u64, site: Site) {
    let mut rng = Rng::new(det::mix(seed, 77));
    let traffic = pick(&mut rng, &[TrafficLevel::Normal, TrafficLevel::Busy]);
    let mut session = Session::new(SessionOptions {
        seed,
        site,
        traffic,
        surprises: SurpriseLevel::Occasional,
        ..SessionOptions::default()
    });
    session.skip(75);
    while session.now_ms() < hours() * MS_PER_HOUR {
        press(&mut session, &mut rng);
        session.skip(u16::try_from(rng.below(25)).unwrap());
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_session_survives_any_buttons_in_any_order() {
    for seed in seeds() {
        for preset in presets() {
            press_for_hours(seed, preset.into());
        }
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_session_survives_any_buttons_at_any_design() {
    const DESIGNS_A_SEED: u64 = 10;
    for seed in seeds().start * DESIGNS_A_SEED..seeds().end * DESIGNS_A_SEED {
        press_for_hours(seed, designs::random(seed).into());
    }
}
