//! The invented airports have the same traffic, surprises and decisions as
//! before the real ones came: the numbers here are from the build before.

use std::hash::{Hash, Hasher};

use det::Fnv1a;
use play::demand::TrafficLevel;
use play::surprise::SurpriseLevel;
use play::{Preset, Session, SessionOptions};

/// Every event line of twelve hours, with a wind shift, an incident and a
/// storm the user starts.
fn digest(preset: Preset, seed: u64) -> u64 {
    use play::surprise::SurpriseKind::{Incident, Thunderstorm, WindShift};
    let mut session = Session::new(SessionOptions {
        seed,
        site: preset.into(),
        traffic: TrafficLevel::Normal,
        surprises: SurpriseLevel::Frequent,
        ..SessionOptions::default()
    });
    let mut digest = Fnv1a::default();
    for half_hour in 0..24 {
        session.skip(30);
        let started = match half_hour {
            5 => Some(session.trigger(WindShift)),
            9 => Some(session.trigger(Incident)),
            13 => Some(session.trigger(Thunderstorm)),
            _ => None,
        };
        started.map(|s| (s.accepted, s.message)).hash(&mut digest);
        for line in session.events() {
            (line.at_s, line.flight, line.runway, line.text).hash(&mut digest);
        }
    }
    digest.finish()
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn the_invented_airports_play_the_same_days_as_before() {
    let days = Preset::INVENTED.map(|preset| [1, 2].map(|seed| digest(preset, seed)));
    assert_eq!(
        days,
        [
            [12_201_341_087_725_676_810, 8_233_834_264_891_294_792],
            [10_557_028_993_915_388_510, 4_370_506_292_127_131_301],
            [12_625_869_660_991_365_946, 14_182_448_356_521_916_626],
            [16_264_553_586_898_085_280, 15_754_939_889_838_077],
        ]
    );
}
