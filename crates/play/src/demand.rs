//! How much traffic an airport has, and which aircraft types and airlines
//! bring it: at a real airport what it has in life, at an invented one as
//! much as its runways and gates can take.

use airport::data::{aircraft, aircraft_index};
use airport::layout::{self, Relation};
use airport::traffic::default_mix;
use airport::{AirportConfig, MS_PER_HOUR, MS_PER_MINUTE, Ms};
use serde::{Deserialize, Serialize};

use crate::airports::Operations;
use crate::feed::{PROFILE, arrivals_in_hour};
use crate::site::Site;

/// The least time to an onward flight at an invented airport.
const ONWARD_AFTER_MS: Ms = 60 * MS_PER_MINUTE;
/// How long a gate is empty between two planes.
const GATE_CHANGE_MS: Ms = 15 * MS_PER_MINUTE;
/// Movements an hour a runway adds that is independent of every earlier
/// one, as the first is.
const INDEPENDENT_PER_HOUR: u64 = 58;
/// Movements an hour a medium parallel of an earlier runway adds.
const MEDIUM_PER_HOUR: u64 = 42;
/// Movements an hour a close parallel of an earlier runway adds.
const CLOSE_PER_HOUR: u64 = 22;
/// Movements an hour a runway adds that crosses one earlier runway. One
/// that crosses more adds nothing.
const CROSSING_PER_HOUR: u64 = 11;

/// How busy the airport is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrafficLevel {
    /// Half of [`TrafficLevel::Normal`].
    Quiet,
    /// A normal day at a real airport, or as much as an invented one can
    /// take in the busiest hour of the day.
    #[default]
    Normal,
    /// More than the airport can take at its peaks: one and a half times
    /// [`TrafficLevel::Normal`] at an invented airport, and a fifth more
    /// than it at a real one.
    Busy,
}

impl TrafficLevel {
    /// Its traffic in halves of [`TrafficLevel::Normal`]'s.
    fn halves(self) -> u64 {
        match self {
            Self::Quiet => 1,
            Self::Normal => 2,
            Self::Busy => 3,
        }
    }

    /// Its traffic as a percentage of [`TrafficLevel::Normal`]'s at a real
    /// airport.
    fn percent(self) -> u32 {
        match self {
            Self::Quiet => 50,
            Self::Normal => 100,
            Self::Busy => 120,
        }
    }

    /// The name of the level, as a sentence starts with it.
    fn name(self) -> &'static str {
        match self {
            Self::Quiet => "Quiet",
            Self::Normal => "Normal",
            Self::Busy => "Busy",
        }
    }
}

/// How many flights ask to land, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrivals {
    /// This many an hour on average, more at the peaks of [`PROFILE`].
    AnHour(u32),
    /// A real airport's day.
    ADay {
        /// How many in a day, in hundredths.
        hundredths: u32,
        /// Each hour's share of them, from 06:00.
        profile: &'static [u32; 24],
    },
}

impl Arrivals {
    /// How many ask to land in sim hour `hour`, with peaks if `rush_hours`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn in_hour(self, rush_hours: bool, hour: u64) -> u32 {
        match self {
            Self::AnHour(rate) => arrivals_in_hour(rate, rush_hours, hour),
            Self::ADay {
                hundredths,
                profile,
            } => {
                let h = usize::try_from(hour % 24).expect("an hour of the day");
                let (share, day) = if rush_hours {
                    (profile[h], profile.iter().sum())
                } else {
                    (1, 24)
                };
                let arrivals = (hundredths * share + day * 50) / (day * 100);
                assert!(
                    arrivals * 100 <= hundredths + 50,
                    "demand: {arrivals} arrivals in hour {hour}"
                );
                arrivals
            }
        }
    }
}

/// The traffic an airport is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Demand {
    /// How many flights ask to land, and when.
    pub arrivals: Arrivals,
    /// Aircraft types and their relative share of the traffic.
    pub mix: Vec<(String, u32)>,
    /// Airlines and their relative share of it; empty for the usual ten.
    pub airlines: Vec<(String, u32)>,
    /// The least time from an arrival asking to land to its onward flight's
    /// time to leave.
    pub onward_after_ms: Ms,
    /// Whether flights without an arriving plane leave in the first hour,
    /// before any that landed can.
    pub early_departures: bool,
}

/// `weights` with the names owned.
fn owned(weights: &[(&str, u32)]) -> Vec<(String, u32)> {
    assert!(
        weights.iter().any(|(_, weight)| *weight > 0),
        "demand: nothing has any weight"
    );
    weights.iter().map(|&(n, w)| (n.to_owned(), w)).collect()
}

impl Demand {
    /// What `site`, whose airport is `config`, is sent at `level`.
    ///
    /// # Panics
    /// If `config` is not a valid airport with gates.
    #[must_use]
    pub fn at(site: Site, config: &AirportConfig, level: TrafficLevel) -> Self {
        match (site, site.operations()) {
            (Site::Design(design), _) => design.demand(level),
            (Site::Preset(_), Some(operations)) => Self::in_life(operations, level),
            (Site::Preset(_), None) => Self::of(config, level),
        }
    }

    /// What the real airport run as `operations` is sent at `level`.
    pub(crate) fn in_life(operations: &'static Operations, level: TrafficLevel) -> Self {
        Self::of_types(operations, operations.types, level)
    }

    /// What an airport run as `operations` is sent at `level` if only
    /// `types` come there.
    pub(crate) fn of_types(
        operations: &'static Operations,
        types: &[(&str, u32)],
        level: TrafficLevel,
    ) -> Self {
        let demand = Self {
            arrivals: Arrivals::ADay {
                hundredths: operations.arrivals_a_day * level.percent(),
                profile: operations.profile,
            },
            mix: owned(types),
            airlines: owned(operations.airlines),
            onward_after_ms: operations.turnaround_min * MS_PER_MINUTE,
            early_departures: false,
        };
        assert!(
            demand.mix.iter().all(|(t, _)| aircraft_index(t).is_some()),
            "demand: {} has a type nobody knows",
            operations.code
        );
        demand
    }

    /// What `config` is sent at `level`: nothing if no type can use it.
    ///
    /// # Panics
    /// If `config` is not a valid airport with gates.
    #[must_use]
    pub fn of(config: &AirportConfig, level: TrafficLevel) -> Self {
        let mix = mix_for(config);
        let demand = Self {
            arrivals: Arrivals::AnHour(if mix.is_empty() {
                0
            } else {
                average_per_hour(config, level)
            }),
            mix,
            airlines: Vec::new(),
            onward_after_ms: ONWARD_AFTER_MS,
            early_departures: true,
        };
        assert!(
            demand.arrivals == Arrivals::AnHour(0)
                || demand.mix.iter().any(|(_, share)| *share > 0),
            "demand: traffic of no type"
        );
        demand
    }

    /// `level` and its rate in words, such as "Normal, 30 arrivals an hour"
    /// or "Normal, 657 arrivals a day".
    #[must_use]
    pub fn words(&self, level: TrafficLevel) -> String {
        let (count, time) = match self.arrivals {
            Arrivals::AnHour(count) => (count, "an hour"),
            Arrivals::ADay { hundredths, .. } => ((hundredths + 50) / 100, "a day"),
        };
        let arrivals = if count == 1 { "arrival" } else { "arrivals" };
        format!("{}, {count} {arrivals} {time}", level.name())
    }
}

/// How busy `site` is at `level`, in words.
#[must_use]
pub fn traffic_words(site: Site, level: TrafficLevel) -> String {
    let demand = match (site, site.operations()) {
        (Site::Design(design), _) => design.demand(level),
        (Site::Preset(_), Some(operations)) => Demand::in_life(operations, level),
        (Site::Preset(preset), None) => Demand::of(&preset.config(), level),
    };
    demand.words(level)
}

/// The types of the usual mix that the longest runway of `config` is long
/// enough for, in their usual shares.
fn mix_for(config: &AirportConfig) -> Vec<(String, u32)> {
    let longest = config.runways.iter().map(|r| r.length_m).max();
    let longest = longest.expect("a valid airport has a runway");
    let mut mix = default_mix();
    let usual = mix.len();
    mix.retain(|(icao, _)| {
        let index = aircraft_index(icao).expect("the mix names known types");
        aircraft(index).runway_m <= longest
    });
    assert!(mix.len() <= usual, "mix_for: types from nowhere");
    mix
}

/// Movements an hour the runways of `config` can take: each adds what its
/// closest tie to an earlier one leaves it.
fn movements_per_hour(config: &AirportConfig) -> u64 {
    let crossings = config.validate().expect("a valid airport");
    let relations = layout::relations(&config.runways, &crossings);
    let count = config.runways.len();
    assert_eq!(relations.len(), count * count, "movements_per_hour: ties");
    let total: u64 = (0..count)
        .map(|r| {
            let earlier = &relations[r * count..r * count + r];
            let tied = |kind| earlier.iter().filter(|&&t| t == kind).count();
            match (
                tied(Relation::Crossing),
                tied(Relation::Close),
                tied(Relation::Medium),
            ) {
                (0, 0, 0) => INDEPENDENT_PER_HOUR,
                (0, 0, _) => MEDIUM_PER_HOUR,
                (0, _, _) => CLOSE_PER_HOUR,
                (1, _, _) => CROSSING_PER_HOUR,
                _ => 0,
            }
        })
        .sum();
    assert!(
        total >= INDEPENDENT_PER_HOUR,
        "movements_per_hour: {total} with {count} runways"
    );
    total
}

/// Average arrivals an hour over a day at `level`. At the normal level the
/// busiest hour of [`PROFILE`] brings as many as the gates or, if that is
/// fewer, the runways of `config` can take. Rounded once, halves up.
fn average_per_hour(config: &AirportConfig, level: TrafficLevel) -> u32 {
    let ground = config.ground.as_ref().expect("an airport with gates");
    let gates: u64 = ground.terminals.iter().map(|t| u64::from(t.gates)).sum();
    let turn_ms = ground.turnaround_ms + GATE_CHANGE_MS;
    let by_gates = 2 * gates * MS_PER_HOUR;
    let by_runways = movements_per_hour(config) * turn_ms;
    let capacity = by_gates.min(by_runways);
    let day: u64 = PROFILE.iter().map(|&share| u64::from(share)).sum();
    let peak = u64::from(*PROFILE.iter().max().expect("24 hours"));
    let hours = u64::try_from(PROFILE.len()).expect("24 hours");
    assert!(
        peak > 0 && day <= peak * hours,
        "average_per_hour: a peak below the average"
    );
    let above = capacity * day * level.halves();
    let below = 2 * turn_ms * peak * hours * 2;
    let average = (2 * above + below) / (2 * below);
    u32::try_from(average).expect("average_per_hour: far too much traffic")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::Preset;
    use airport::{GroundConfig, RunwayConfig};

    const LEVELS: [TrafficLevel; 3] = [
        TrafficLevel::Quiet,
        TrafficLevel::Normal,
        TrafficLevel::Busy,
    ];

    fn hourly(demand: &Demand) -> u32 {
        match demand.arrivals {
            Arrivals::AnHour(rate) => rate,
            Arrivals::ADay { .. } => panic!("an invented airport has no real day"),
        }
    }

    fn rates(config: &AirportConfig) -> [u32; 3] {
        LEVELS.map(|level| hourly(&Demand::of(config, level)))
    }

    #[test]
    fn each_preset_gets_the_traffic_it_can_take() {
        // Single: 29 arrivals by runway, 24 x 60 / 75 = 19.2 by gate, and
        // 19.2 x 118 / 192 = 11.8. Close: 40 by runway, 32 by gate, 19.7.
        // Crossing: 58 and 32, 19.7. Midfield: 58 and 48, exactly 29.5.
        assert_eq!(rates(&Preset::SingleRunway.config()), [6, 12, 18]);
        assert_eq!(rates(&Preset::CloseParallels.config()), [10, 20, 30]);
        assert_eq!(rates(&Preset::ParallelsAndCrossing.config()), [10, 20, 30]);
        assert_eq!(rates(&Preset::MidfieldTerminal.config()), [15, 30, 44]);
    }

    #[test]
    fn every_type_can_use_every_preset() {
        for preset in Preset::INVENTED {
            let demand = Demand::of(&preset.config(), TrafficLevel::Normal);
            assert_eq!(demand.mix, default_mix(), "{preset:?}");
        }
    }

    #[test]
    fn a_small_city_airport_gets_only_what_can_land_there() {
        let mut config = AirportConfig::new(
            "City",
            vec![RunwayConfig::new("09", "27", 90, 1_508).at(0, 0)],
        );
        config.ground = Some(GroundConfig::new(&[(0, -500)], 18));
        let demand = Demand::of(&config, TrafficLevel::Normal);
        // 18 x 60 / 75 = 14.4, and 14.4 x 118 / 192 = 8.85.
        assert_eq!(hourly(&demand), 9);
        let shares: Vec<(&str, u32)> = demand.mix.iter().map(|(t, s)| (t.as_str(), *s)).collect();
        assert_eq!(shares, [("AT76", 5), ("DH8D", 4), ("PC12", 1)]);
        config.runways[0].length_m = 300;
        let none = Demand::of(&config, TrafficLevel::Busy);
        assert_eq!((hourly(&none), none.mix.len()), (0, 0));
    }

    #[test]
    fn a_runway_adds_what_its_closest_tie_leaves_it() {
        let east = |low: &str, high: &str, y| RunwayConfig::new(low, high, 90, 3_000).at(0, y);
        let across = |low: &str, high: &str, x| RunwayConfig::new(low, high, 0, 3_000).at(x, 0);
        let total = |runways: &[RunwayConfig]| {
            movements_per_hour(&AirportConfig::new("Test", runways.to_vec()))
        };
        let first = east("09L", "27R", 0);
        assert_eq!(total(std::slice::from_ref(&first)), 58);
        assert_eq!(total(&[first.clone(), east("09R", "27L", -1_400)]), 58 + 58);
        assert_eq!(total(&[first.clone(), east("09R", "27L", -800)]), 58 + 42);
        assert_eq!(total(&[first.clone(), east("09R", "27L", -230)]), 58 + 22);
        assert_eq!(total(&[first.clone(), across("18", "36", 0)]), 58 + 11);
        // The third is a close parallel of the second and a medium one of
        // the first; then it crosses both.
        let second = east("09R", "27L", -900);
        assert_eq!(
            total(&[first.clone(), second.clone(), east("10", "28", -1_100)]),
            58 + 42 + 22
        );
        assert_eq!(total(&[first, second, across("18", "36", 0)]), 58 + 42);
    }

    #[test]
    fn a_level_says_how_many_arrivals_it_brings() {
        let words = LEVELS.map(|level| traffic_words(Preset::MidfieldTerminal.into(), level));
        assert_eq!(
            words,
            [
                "Quiet, 15 arrivals an hour",
                "Normal, 30 arrivals an hour",
                "Busy, 44 arrivals an hour"
            ]
        );
        // Half of 657 is 328.5, and 120% of it 788.4.
        let words = LEVELS.map(|level| traffic_words(Preset::Heathrow.into(), level));
        assert_eq!(
            words,
            [
                "Quiet, 329 arrivals a day",
                "Normal, 657 arrivals a day",
                "Busy, 788 arrivals a day"
            ]
        );
    }
}
