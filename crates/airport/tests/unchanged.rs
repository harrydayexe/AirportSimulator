//! With every setting at its default the airport decides exactly what it did
//! before landing lengths, taxi tables, newer wake gaps, staggered
//! approaches and runway plans came in. The digests below were taken from
//! the build before them, over the same commands.

use airport::scenario::{Timed, script};
use airport::traffic::{TrafficParams, generate};
use airport::{
    AirportConfig, Command, Emergency, MS_PER_HOUR, MS_PER_MINUTE, Ms, Output, Reason, RunwayMode,
    StopScope, Surface, Visibility,
};

fn digest(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn at(minute: u64, command: Command) -> Timed {
    Timed {
        at_ms: minute * MS_PER_MINUTE,
        command,
    }
}

fn wind(minute: u64, direction_deg: u16, speed_kt: u16, gust_kt: Option<u16>) -> Timed {
    at(
        minute,
        Command::SetWind {
            direction_deg,
            speed_kt,
            gust_kt,
        },
    )
}

/// Six disrupted hours: every kind of disruption, each ended by the airport
/// or by a later command.
fn disrupted(seed: u64, linked: bool) -> Vec<Timed> {
    let traffic = generate(&TrafficParams {
        linked,
        hold_ms: Some((20 * MS_PER_MINUTE, 60 * MS_PER_MINUTE)),
        ..TrafficParams::new(seed, 6 * MS_PER_HOUR, 30, 25)
    });
    let ids: Vec<String> = traffic
        .iter()
        .filter_map(|t| match &t.command {
            Command::RequestLanding { flight, .. } => Some(flight.clone()),
            _ => None,
        })
        .collect();
    let declare = |minute: usize, kind| {
        at(
            minute as u64,
            Command::DeclareEmergency {
                flight: ids[minute / 2].clone(),
                kind,
                stops_ms: 0,
            },
        )
    };
    let mode = |minute, runway: &str, mode| {
        at(
            minute,
            Command::SetRunwayMode {
                runway: runway.to_owned(),
                mode,
            },
        )
    };
    let mut timed = traffic;
    timed.extend([
        wind(5, 90, 8, None),
        wind(60, 260, 9, Some(14)),
        wind(200, 10, 22, Some(31)),
        wind(230, 250, 6, None),
        at(
            70,
            Command::CloseRunway {
                runway: "09L".to_owned(),
                reason: Reason::Incident,
                reopens_ms: 95 * MS_PER_MINUTE,
            },
        ),
        at(
            120,
            Command::SetConditions {
                visibility: Visibility::Low,
                surface: Surface::Wet,
            },
        ),
        at(
            170,
            Command::SetConditions {
                visibility: Visibility::Good,
                surface: Surface::Dry,
            },
        ),
        at(
            185,
            Command::GroundStop {
                reason: Reason::Storm,
                scope: StopScope::All,
            },
        ),
        at(
            195,
            Command::LiftGroundStop {
                reason: Reason::Storm,
            },
        ),
        mode(250, "09L", RunwayMode::Landings),
        mode(251, "09R", RunwayMode::TakeOffs),
        mode(300, "09L", RunwayMode::Mixed),
        mode(301, "09R", RunwayMode::Mixed),
        declare(40, Emergency::PanPan),
        declare(80, Emergency::Mayday),
        declare(150, Emergency::Mayday),
        declare(240, Emergency::PanPan),
    ]);
    timed
}

fn outputs(config: &AirportConfig, timed: Vec<Timed>, end_ms: Ms) -> Vec<Output> {
    let mut airport = airport::Airport::new(config.clone()).unwrap();
    script(timed, 20_000, end_ms)
        .iter()
        .flat_map(|command| airport.apply(command))
        .collect()
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn an_airport_with_the_default_settings_decides_what_it_always_did() {
    let digests: Vec<u64> = [
        (AirportConfig::demo(), false),
        (AirportConfig::demo_with_ground(), false),
        (AirportConfig::demo_with_ground(), true),
    ]
    .iter()
    .map(|(config, linked)| {
        let text: String = (0..6)
            .flat_map(|seed| outputs(config, disrupted(seed, *linked), 8 * MS_PER_HOUR))
            .map(|output| serde_json::to_string(&output).unwrap())
            .collect();
        digest(&text)
    })
    .collect();
    assert_eq!(
        digests,
        [
            13_777_159_978_621_470_700,
            16_987_907_183_329_067_666,
            2_405_352_082_544_442_789
        ]
    );
}
