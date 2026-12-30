//! A normal day's traffic at each real airport: as much as in life, and no
//! more than it can cope with.

use std::collections::BTreeMap;

use airport::command::Command;
use airport::{MS_PER_HOUR, MS_PER_MINUTE};
use play::demand::{Demand, TrafficLevel};
use play::feed::Feed;
use play::surprise::SurpriseLevel;
use play::{Preset, Session, SessionOptions};

/// The requests that `preset` gets in its first day at `level`.
fn first_day(preset: Preset, level: TrafficLevel, rush_hours: bool) -> Vec<Command> {
    let demand = Demand::at(preset, &preset.config(), level);
    let mut feed = Feed::new(3, demand, rush_hours);
    feed.fill_to(22 * MS_PER_HOUR);
    assert_eq!(feed.hours(), 24);
    std::iter::from_fn(|| feed.pop().map(|(_, command)| command)).collect()
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_normal_day_has_as_many_arrivals_as_in_life() {
    for preset in Preset::REAL {
        let asked = preset.operations().unwrap().arrivals_a_day;
        for (level, percent) in [
            (TrafficLevel::Quiet, 50),
            (TrafficLevel::Normal, 100),
            (TrafficLevel::Busy, 120),
        ] {
            for rush_hours in [true, false] {
                let day = first_day(preset, level, rush_hours);
                let count = u32::try_from(day.len()).unwrap();
                let asked = asked * percent / 100;
                // Every hour is rounded to whole flights by half of one at most.
                assert!(
                    count.abs_diff(asked) <= 12,
                    "{preset:?} {level:?}: {count} of {asked}"
                );
            }
        }
        let normal = first_day(preset, TrafficLevel::Normal, true);
        let count = u32::try_from(normal.len()).unwrap();
        assert!(
            count.abs_diff(asked) * 50 <= asked,
            "{preset:?}: {count} of {asked}"
        );
    }
}

#[test]
fn every_flight_is_of_the_airport_s_own_types_and_airlines_and_turns_round_in_its_time() {
    for preset in Preset::REAL {
        let operations = preset.operations().unwrap();
        let mut airlines: BTreeMap<String, u32> = BTreeMap::new();
        for command in first_day(preset, TrafficLevel::Normal, true) {
            let Command::RequestLanding {
                flight,
                aircraft,
                earliest_ms,
                onward: Some(onward),
                ..
            } = command
            else {
                panic!("{preset:?}: {command:?} brings no onward flight");
            };
            assert!(operations.types.iter().any(|(t, _)| *t == aircraft));
            *airlines.entry(flight[..3].to_owned()).or_default() += 1;
            let wait = onward.earliest_ms - earliest_ms;
            let least = operations.turnaround_min;
            assert!(
                (least * MS_PER_MINUTE..(least + 30) * MS_PER_MINUTE).contains(&wait),
                "{preset:?}: {flight} leaves after {wait} ms"
            );
        }
        let known = |code: &String| operations.airlines.iter().any(|(a, _)| a == code);
        assert!(airlines.keys().all(known), "{preset:?}: {airlines:?}");
        let (most, _) = airlines.iter().max_by_key(|(_, count)| **count).unwrap();
        assert_eq!(most, operations.airlines[0].0, "{preset:?}: {airlines:?}");
    }
}

/// Plays a normal day without surprises at `preset` on three seeds.
fn calm_days(preset: Preset) {
    for seed in 1..=3 {
        let mut session = Session::new(SessionOptions {
            seed,
            preset,
            surprises: SurpriseLevel::Off,
            ..SessionOptions::default()
        });
        session.advance_to(24 * MS_PER_HOUR);
        let stats = session.airport().stats();
        assert_eq!(stats.diverted, 0, "{preset:?}, seed {seed}: {stats:?}");
        assert_eq!(stats.rejected, 0, "{preset:?}, seed {seed}: {stats:?}");
        let history = session.history();
        let worst = history.average_delay_s.iter().max().unwrap();
        eprintln!("{preset:?} seed {seed}: worst average delay {worst} s, {stats:?}");
        assert!(
            *worst <= 15 * 60,
            "{preset:?}, seed {seed}: an average delay of {worst} s"
        );
    }
}

macro_rules! copes_with_a_normal_day {
    ($($name:ident: $preset:ident),* $(,)?) => {
        $(#[test]
        #[ignore = "simulation: run by `just sims`"]
        fn $name() {
            calm_days(Preset::$preset);
        })*
    };
}

copes_with_a_normal_day! {
    heathrow_copes_with_a_normal_day: Heathrow,
    gatwick_copes_with_a_normal_day: Gatwick,
    london_city_copes_with_a_normal_day: LondonCity,
    charles_de_gaulle_copes_with_a_normal_day: CharlesDeGaulle,
    dubai_copes_with_a_normal_day: Dubai,
    hong_kong_copes_with_a_normal_day: HongKong,
    kennedy_copes_with_a_normal_day: Kennedy,
    o_hare_copes_with_a_normal_day: OHare,
    atlanta_copes_with_a_normal_day: Atlanta,
    san_francisco_copes_with_a_normal_day: SanFrancisco,
}

/// Days on end in the airport's usual wind, with nothing to change its runways:
/// planes that can't leave would fill the gates one by one.
#[test]
#[ignore = "simulation: run by `just sims`"]
fn no_real_airport_fills_up_in_five_calm_days() {
    for preset in Preset::REAL {
        let mut session = Session::new(SessionOptions {
            seed: 11,
            preset,
            surprises: SurpriseLevel::Off,
            ..SessionOptions::default()
        });
        session.advance_to(5 * 24 * MS_PER_HOUR);
        let stats = session.airport().stats();
        let stayed = stats.landed - stats.departed;
        let stands: usize = session
            .scene()
            .terminals
            .iter()
            .map(|t| t.stands.len())
            .sum();
        eprintln!("{preset:?}: {stayed} of {stands} stands, {stats:?}");
        assert_eq!(session.stats().waiting_for_gate, 0, "{preset:?}: {stats:?}");
        assert!(
            stayed < u64::try_from(stands).unwrap(),
            "{preset:?}: {stayed} planes on {stands} stands: {stats:?}"
        );
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_real_airport_opens_at_half_past_eight_with_planes_at_its_gates() {
    for preset in Preset::REAL {
        let mut session = Session::new(SessionOptions {
            preset,
            ..SessionOptions::default()
        });
        session.skip_to_opening();
        assert_eq!(session.clock_text(), "Day 1, 08:30");
        let gates = session.stats().at_gates;
        assert!(gates >= 8, "{preset:?}: {gates} planes at the gates");
        session.skip_to_opening();
        assert_eq!(session.now_ms(), 150 * MS_PER_MINUTE);
    }
}
