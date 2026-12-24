//! The facts the data of the real airports must keep to.

mod shapes;

use std::collections::BTreeSet;

use airport::data::aircraft_index;
use airport::layout::{self, Relation};
use play::Preset;
use play::airports::{AirportData, LAYOUTS, OPERATIONS, SURROUNDINGS};
use play::geom::{DM_PER_M, Point, step, turn};
use shapes::{inside, line_inside, sides};

const CODES: [&str; 10] = [
    "LHR", "LGW", "LCY", "CDG", "DXB", "HKG", "JFK", "ORD", "ATL", "SFO",
];

/// Runways by their names, such as `09L/27R`.
type Pairs = &'static [(&'static str, &'static str)];

/// Which runways of each airport cross, are close and are medium parallels.
/// Every other pair is independent.
const TIES: [(&str, Pairs, Pairs, Pairs); 10] = [
    ("LHR", &[], &[], &[]),
    ("LGW", &[], &[("08R/26L", "08L/26R")], &[]),
    ("LCY", &[], &[], &[]),
    (
        "CDG",
        &[],
        &[("08L/26R", "08R/26L"), ("09L/27R", "09R/27L")],
        &[],
    ),
    ("DXB", &[], &[("12L/30R", "12R/30L")], &[]),
    ("HKG", &[], &[], &[]),
    (
        "JFK",
        &[("04L/22R", "13L/31R"), ("04L/22R", "13R/31L")],
        &[],
        &[("04L/22R", "04R/22L")],
    ),
    (
        "ORD",
        &[("04L/22R", "09C/27C"), ("04L/22R", "09R/27L")],
        &[("09C/27C", "09R/27L"), ("10L/28R", "10C/28C")],
        &[("10C/28C", "10R/28L")],
    ),
    (
        "ATL",
        &[],
        &[("08L/26R", "08R/26L"), ("09L/27R", "09R/27L")],
        &[],
    ),
    (
        "SFO",
        &[
            ("10L/28R", "01L/19R"),
            ("10L/28R", "01R/19L"),
            ("10R/28L", "01L/19R"),
            ("10R/28L", "01R/19L"),
        ],
        &[("10L/28R", "10R/28L"), ("01L/19R", "01R/19L")],
        &[],
    ),
];

#[test]
fn the_tables_list_the_same_airports_in_the_same_order() {
    assert_eq!(LAYOUTS.map(|a| a.code), CODES);
    assert_eq!(OPERATIONS.each_ref().map(|a| a.code), CODES);
    for (i, preset) in Preset::REAL.into_iter().enumerate() {
        assert_eq!(preset.layout().unwrap().code, CODES[i]);
        assert_eq!(preset.operations().unwrap().code, CODES[i]);
        assert_eq!(preset.surroundings(), Some(SURROUNDINGS[i]));
    }
}

#[test]
fn presets_are_the_invented_airports_then_the_real_ones() {
    let both: Vec<Preset> = Preset::INVENTED.into_iter().chain(Preset::REAL).collect();
    assert_eq!(both, Preset::ALL);
    for preset in Preset::INVENTED {
        assert!(preset.layout().is_none(), "{preset:?}");
        assert!(preset.operations().is_none(), "{preset:?}");
        assert!(preset.surroundings().is_none(), "{preset:?}");
    }
}

#[test]
fn every_plan_uses_ends_the_airport_has_and_each_runway_once() {
    for (airport, operations) in LAYOUTS.iter().zip(&OPERATIONS) {
        assert!(!operations.plans.is_empty(), "{}", airport.code);
        for plan in operations.plans {
            let mut used = BTreeSet::new();
            for (end, _) in *plan {
                let runway = airport
                    .runways
                    .iter()
                    .position(|r| r.low == *end || r.high == *end)
                    .unwrap_or_else(|| panic!("{}: no end {end}", airport.code));
                assert!(used.insert(runway), "{}: {plan:?}", airport.code);
            }
        }
    }
}

#[test]
fn every_aircraft_type_is_known() {
    for operations in &OPERATIONS {
        let types = operations.types.iter().map(|(icao, _)| icao);
        for icao in types.chain(operations.short_field) {
            assert!(
                aircraft_index(icao).is_some(),
                "{}: {icao}",
                operations.code
            );
        }
    }
}

#[test]
fn runways_are_tied_as_in_life() {
    for (preset, (code, crossing, close, medium)) in Preset::REAL.into_iter().zip(TIES) {
        let config = preset.config();
        let masks = config.validate().unwrap();
        let relations = layout::relations(&config.runways, &masks);
        let names: Vec<String> = config
            .runways
            .iter()
            .map(airport::RunwayConfig::name)
            .collect();
        let listed = |pairs: Pairs, a: &String, b: &String| {
            pairs
                .iter()
                .any(|&(x, y)| (a == x && b == y) || (a == y && b == x))
        };
        for pair in crossing.iter().chain(close).chain(medium) {
            for name in [pair.0, pair.1] {
                assert!(names.iter().any(|n| n == name), "{code}: no runway {name}");
            }
        }
        for (a, one) in names.iter().enumerate() {
            for (b, other) in names.iter().enumerate().skip(a + 1) {
                let expected = if listed(crossing, one, other) {
                    Relation::Crossing
                } else if listed(close, one, other) {
                    Relation::Close
                } else if listed(medium, one, other) {
                    Relation::Medium
                } else {
                    Relation::Independent
                };
                assert_eq!(
                    relations[a * names.len() + b],
                    expected,
                    "{code}: {one} with {other}"
                );
            }
        }
    }
}

/// The corners of each runway's tarmac.
fn runway_corners(airport: &AirportData<'_>) -> Vec<Point> {
    airport
        .runways
        .iter()
        .flat_map(|strip| {
            let along = strip.heading_deg * 10;
            let half = i64::from(strip.length_m) * DM_PER_M / 2;
            let side = i64::from(strip.width_m) * DM_PER_M / 2;
            let centre = airport.point(strip.centre);
            [(half, side), (half, -side), (-half, side), (-half, -side)].map(|(ahead, right)| {
                let end = step(centre, u32::from(along), ahead);
                step(end, u32::from(turn(along, 900)), right)
            })
        })
        .collect()
}

#[test]
fn everything_is_inside_the_fence() {
    for (airport, surroundings) in LAYOUTS.iter().zip(SURROUNDINGS) {
        let code = airport.code;
        let fence: Vec<Point> = surroundings
            .fence
            .iter()
            .map(|&at| airport.point(at))
            .collect();
        for corner in runway_corners(airport) {
            assert!(inside(&fence, corner), "{code}: a runway at {corner:?}");
        }
        for terminal in 0..airport.terminals.len() {
            for berth in airport.berths(terminal) {
                assert!(inside(&fence, berth.point), "{code}: {berth:?}");
            }
        }
        for block in airport.buildings() {
            assert!(
                sides(&block.corners).all(|side| line_inside(&fence, side)),
                "{code}: {block:?}"
            );
        }
        for taxiway in airport.taxiways {
            for ends in taxiway.windows(2) {
                let line = (airport.point(ends[0]), airport.point(ends[1]));
                assert!(line_inside(&fence, line), "{code}: a taxiway at {ends:?}");
            }
        }
    }
}
