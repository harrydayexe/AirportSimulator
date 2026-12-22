//! How each aircraft type is drawn and named, and what its airline paints
//! on the tail.

use serde::{Deserialize, Serialize};

/// The size of model an aircraft is drawn with. The numbers are part of the
/// browser's API: add shapes at the end and never reorder them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Shape {
    /// A small single-engined plane.
    Light = 0,
    /// A regional plane with propellers.
    Turboprop = 1,
    /// A jet with one aisle.
    Narrow = 2,
    /// A jet with two aisles.
    Wide = 3,
    /// A jet with two decks.
    Jumbo = 4,
}

/// How one ICAO type looks and reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// ICAO type designator.
    pub icao: &'static str,
    /// The model it is drawn with.
    pub shape: Shape,
    /// Its name in words.
    pub name: &'static str,
}

const fn look(icao: &'static str, shape: Shape, name: &'static str) -> Look {
    Look { icao, shape, name }
}

/// Every type the airport knows, in the order of its own table.
pub const LOOKS: [Look; 14] = [
    look("C172", Shape::Light, "Cessna 172"),
    look("PC12", Shape::Light, "Pilatus PC-12"),
    look("AT76", Shape::Turboprop, "ATR 72"),
    look("DH8D", Shape::Turboprop, "Dash 8"),
    look("E190", Shape::Narrow, "Embraer 190"),
    look("A320", Shape::Narrow, "Airbus A320"),
    look("B738", Shape::Narrow, "Boeing 737-800"),
    look("A321", Shape::Narrow, "Airbus A321"),
    look("B763", Shape::Wide, "Boeing 767-300"),
    look("A333", Shape::Wide, "Airbus A330-300"),
    look("B788", Shape::Wide, "Boeing 787-8"),
    look("A359", Shape::Wide, "Airbus A350-900"),
    look("B77W", Shape::Wide, "Boeing 777-300ER"),
    look("A388", Shape::Jumbo, "Airbus A380-800"),
];

/// How many tail colours there are.
pub const LIVERIES: u8 = 8;

/// How the type `icao` looks.
///
/// # Panics
/// If `icao` is not one of the airport's types.
#[must_use]
pub fn look_of(icao: &str) -> &'static Look {
    let found = LOOKS.iter().find(|l| l.icao == icao);
    let look = found.unwrap_or_else(|| panic!("look_of: no look for type {icao:?}"));
    assert!(!look.name.is_empty(), "look_of: {icao} has no name");
    look
}

/// The tail colour of `flight`, from the letters its airline puts first.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn livery_of(flight: &str) -> u8 {
    let sum: u32 = flight
        .bytes()
        .take_while(u8::is_ascii_alphabetic)
        .zip([2, 5, 1])
        .map(|(letter, weight)| u32::from(letter.to_ascii_uppercase() - b'A') * weight)
        .sum();
    let livery = u8::try_from(sum % u32::from(LIVERIES)).expect("below the number of liveries");
    assert!(sum <= 25 * 8, "livery_of: {flight:?} adds up to {sum}");
    livery
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use airport::data::AIRCRAFT_TYPES;

    use super::*;

    #[test]
    fn every_aircraft_type_has_a_look() {
        let ours: Vec<&str> = LOOKS.iter().map(|l| l.icao).collect();
        let airports: Vec<&str> = AIRCRAFT_TYPES.iter().map(|t| t.icao).collect();
        assert_eq!(ours, airports);
        assert_eq!(look_of("A388").shape, Shape::Jumbo);
    }

    #[test]
    fn a_livery_goes_with_the_airline_and_the_airlines_share_them_out() {
        assert_eq!(livery_of("BAW1"), livery_of("BAW978"));
        assert_eq!(livery_of(""), 0);
        let mut wearing = BTreeMap::new();
        for airline in [
            "BAW", "DLH", "AFR", "KLM", "EZY", "RYR", "UAE", "SAS", "IBE", "TAP",
        ] {
            *wearing.entry(livery_of(airline)).or_insert(0) += 1;
        }
        assert_eq!(wearing.len(), usize::from(LIVERIES), "{wearing:?}");
    }
}
