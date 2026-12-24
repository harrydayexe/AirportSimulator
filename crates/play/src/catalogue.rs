//! A card for each real airport, for choosing one: all of it in words.

use serde::{Deserialize, Serialize};

use crate::airports::{Operations, Strip};
use crate::preset::Preset;

/// A real airport to choose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AirportCard {
    /// The airport.
    pub preset: Preset,
    /// Its three-letter code.
    pub code: String,
    /// What people call it.
    pub name: String,
    /// Where it is.
    pub place: String,
    /// How many flights a day it has, such as "About 1,300 flights a day".
    pub flights: String,
    /// Its flights as a percentage of the busiest airport's.
    pub share_percent: u8,
    /// How many runways it has, such as "2 runways".
    pub runways: String,
    /// One line on what makes it different.
    pub note: String,
}

/// Below this many flights a day they are rounded more finely.
const FEW_FLIGHTS: u32 = 200;

/// Flights on a normal day, in and out, rounded as people say them.
fn about(arrivals_a_day: u32) -> u32 {
    let flights = 2 * arrivals_a_day;
    let nearest = if flights < FEW_FLIGHTS { 10 } else { 50 };
    let rounded = (flights + nearest / 2) / nearest * nearest;
    assert!(
        rounded.abs_diff(flights) <= nearest / 2,
        "about: {flights} rounded to {rounded}"
    );
    rounded
}

fn card(preset: Preset, operations: &Operations, runways: &[Strip], most: u32) -> AirportCard {
    assert!(
        operations.arrivals_a_day <= most && !runways.is_empty(),
        "card: {} is busier than the busiest",
        operations.code
    );
    let share = (operations.arrivals_a_day * 100 + most / 2) / most;
    AirportCard {
        preset,
        code: operations.code.to_owned(),
        name: operations.name.to_owned(),
        place: operations.place.to_owned(),
        flights: format!(
            "About {} flights a day",
            thousands(about(operations.arrivals_a_day))
        ),
        share_percent: u8::try_from(share).expect("a percentage"),
        runways: match runways.len() {
            1 => "1 runway".to_owned(),
            several => format!("{several} runways"),
        },
        note: operations.note.to_owned(),
    }
}

/// `n`, up to a million, with a comma after its thousands.
fn thousands(n: u32) -> String {
    assert!(n < 1_000_000, "thousands: {n}");
    if n < 1_000 {
        n.to_string()
    } else {
        format!("{},{:03}", n / 1_000, n % 1_000)
    }
}

/// A card for each real airport, in the order of [`Preset::REAL`].
///
/// # Panics
/// Never, unless a check on its own state fails, which would be a bug here.
#[must_use]
pub fn catalogue() -> Vec<AirportCard> {
    let real = Preset::REAL.map(|preset| {
        let operations = preset.operations().expect("a real airport is run");
        let layout = preset.layout().expect("a real airport is laid out");
        (preset, operations, layout)
    });
    let most = real.iter().map(|(_, o, _)| o.arrivals_a_day).max();
    let most = most.expect("there are real airports");
    real.into_iter()
        .map(|(preset, operations, layout)| card(preset, operations, layout.runways, most))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::Layout;
    use crate::{Scene, Session, SessionOptions};

    #[test]
    fn flights_are_rounded_as_people_say_them() {
        // Twice 657 is 1 314, twice 85 is 170 and twice 355 is 710.
        assert_eq!(about(657), 1_300);
        assert_eq!(about(85), 170);
        assert_eq!(about(355), 700);
        // Below 200 to the nearest 10, from there to the nearest 50.
        assert_eq!(about(97), 190);
        assert_eq!(about(99), 200);
        assert_eq!(about(113), 250);
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(12_050), "12,050");
    }

    #[test]
    fn every_card_s_words_fit_two_lines_at_240_px() {
        // A browser breaks a note this long once, and a name before its code.
        const LONGEST_NOTE: usize = 66;
        const LONGEST_LINE: usize = 28;
        for card in catalogue() {
            assert!(card.note.len() <= LONGEST_NOTE, "{}", card.code);
            for words in [card.name, card.place, card.flights] {
                assert!(words.len() <= LONGEST_LINE, "{words}");
            }
        }
    }

    #[test]
    fn a_layout_without_a_session_is_the_session_s() {
        for preset in Preset::ALL {
            let options = SessionOptions {
                site: preset.into(),
                ..SessionOptions::default()
            };
            assert_eq!(
                Layout::of(&Scene::of(preset)),
                Session::new(options).layout()
            );
        }
    }

    #[test]
    fn heathrow_s_card_says_what_it_is() {
        let cards = catalogue();
        assert_eq!(cards.len(), 10);
        // Its 657 arrivals are 56.0% of O'Hare's 1 174.
        assert_eq!(
            cards[0],
            AirportCard {
                preset: Preset::Heathrow,
                code: "LHR".into(),
                name: "Heathrow".into(),
                place: "London, United Kingdom".into(),
                flights: "About 1,300 flights a day".into(),
                share_percent: 56,
                runways: "2 runways".into(),
                note: "Two runways, always full: one lands, the other takes off".into(),
            }
        );
        assert_eq!(cards[2].runways, "1 runway");
        assert_eq!(cards.iter().map(|c| c.share_percent).max(), Some(100));
    }
}
