//! The airports a session can be played at.

use airport::config::Terminal;
use airport::data::WakeScheme;
use airport::{AirportConfig, GroundConfig, MS_PER_MINUTE, Ms, RunwayConfig};
use serde::{Deserialize, Serialize};

use crate::airports::{
    AirportData, At, LAYOUTS, OPERATIONS, Operations, SURROUNDINGS, Surroundings,
};
use crate::geom::{DM_PER_M, Point};
use crate::midfield::GATES;
use crate::scene::Scene;
use crate::stops::LONGEST_STOP_MS;

/// How long a runway is inspected for after a mayday landing.
const MAYDAY_INSPECTION_MS: Ms = 5 * MS_PER_MINUTE;

/// How far down its runways the midfield airport's jets turn off, as a
/// percentage of the runway's length.
const MIDFIELD_JET_EXIT_PERCENT: u8 = 75;
/// How much further the midfield airport's taxiways lead than the straight
/// measure from a runway to the terminal, which goes through the piers.
/// **Check.**
const MIDFIELD_DETOUR_M: u32 = 600;

/// How far down its runways a real airport's jets turn off, as a percentage
/// of the runway's length: where the taxiways of [`crate::airports`] meet
/// it, a quarter of the way from its far end.
const REAL_JET_EXIT_PERCENT: u8 = 75;

/// `point` to the nearest whole metre, as the airport's settings give it.
fn in_metres(point: Point) -> At {
    let nearest = |dm: i64| {
        let metres = (dm + DM_PER_M / 2).div_euclid(DM_PER_M);
        assert!(metres.abs_diff(dm / DM_PER_M) <= 1, "in_metres: {dm} dm");
        i32::try_from(metres).expect("an airport fits an i32 of metres")
    };
    (nearest(point.0), nearest(point.1))
}

/// The settings of the real airport laid out as `layout` and run as
/// `operations`, but for its taxi table, which needs the scene. Each terminal
/// is at the middle of its stands.
pub(crate) fn real_config(layout: &AirportData<'_>, operations: &Operations) -> AirportConfig {
    assert_eq!(layout.code, operations.code, "real_config: two airports");
    let runways = layout
        .runways
        .iter()
        .map(|strip| {
            let (x, y) = in_metres(layout.point(strip.centre));
            let mut runway =
                RunwayConfig::new(strip.low, strip.high, strip.heading_deg, strip.length_m)
                    .at(x, y);
            runway.jet_exit_percent = Some(REAL_JET_EXIT_PERCENT);
            runway.displaced_m = (strip.displaced_m.0.into(), strip.displaced_m.1.into());
            runway
        })
        .collect();
    let mut config = AirportConfig::new(operations.name, runways);
    config.separate_landing_lengths = true;
    config.wake = WakeScheme::Recat;
    config.staggered_approaches = operations.staggered;
    config.short_field = operations
        .short_field
        .iter()
        .map(|&icao| icao.to_owned())
        .collect();
    let mut ground = GroundConfig::new(&[], 0);
    ground.terminals = layout
        .terminals
        .iter()
        .enumerate()
        .map(|(t, &name)| {
            let berths = layout.berths(t);
            let count = i64::try_from(berths.len()).expect("few gates");
            let sum = |of: fn(&Point) -> i64| berths.iter().map(|b| of(&b.point)).sum::<i64>();
            Terminal {
                name: name.to_owned(),
                position_m: in_metres((sum(|p| p.0) / count, sum(|p| p.1) / count)),
                gates: u16::try_from(count).expect("few gates"),
            }
        })
        .collect();
    ground.turnaround_ms = operations.turnaround_min * MS_PER_MINUTE;
    assert!(!ground.terminals.is_empty(), "real_config: no terminals");
    config.ground = Some(ground);
    config
}

/// Lets a plane that lands after a mayday stop on the runway, which is then
/// inspected.
pub(crate) fn set_mayday_stops(config: &mut AirportConfig) {
    config.max_mayday_stop_ms = LONGEST_STOP_MS;
    config.mayday_inspection_ms = MAYDAY_INSPECTION_MS;
}

/// `config` with how far planes taxi in `scene`, if its taxiways say, and
/// the scene.
pub(crate) fn measured(mut config: AirportConfig, scene: Scene) -> (AirportConfig, Scene) {
    let ground = config
        .ground
        .as_mut()
        .expect("an airport to play has gates");
    ground.taxi = scene.field().map(|field| field.distances(&scene.ends));
    let checked = config.validate();
    assert!(checked.is_ok(), "measured: no airport: {checked:?}");
    (config, scene)
}

/// An airport laid out on the ground, with gates, ready to play.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// Two parallels 1 400 m apart and a shorter runway crossing both:
    /// [`AirportConfig::demo_with_ground`].
    #[default]
    ParallelsAndCrossing,
    /// One 3 200 m runway and one terminal.
    SingleRunway,
    /// Two parallels 230 m apart, close enough that their landings are tied
    /// by wake.
    CloseParallels,
    /// Two parallels 1 400 m apart with one terminal of 60 gates between
    /// them: the airport of the front page.
    MidfieldTerminal,
    /// London Heathrow, and so on in the order of [`crate::airports`].
    Heathrow,
    /// London Gatwick.
    Gatwick,
    /// London City.
    LondonCity,
    /// Paris Charles de Gaulle.
    CharlesDeGaulle,
    /// Dubai International.
    Dubai,
    /// Hong Kong International.
    HongKong,
    /// New York John F. Kennedy.
    Kennedy,
    /// Chicago O'Hare.
    OHare,
    /// Hartsfield-Jackson Atlanta.
    Atlanta,
    /// San Francisco International.
    SanFrancisco,
}

impl Preset {
    /// Every preset, in the order of the browser's enum.
    pub const ALL: [Self; 14] = [
        Self::ParallelsAndCrossing,
        Self::SingleRunway,
        Self::CloseParallels,
        Self::MidfieldTerminal,
        Self::Heathrow,
        Self::Gatwick,
        Self::LondonCity,
        Self::CharlesDeGaulle,
        Self::Dubai,
        Self::HongKong,
        Self::Kennedy,
        Self::OHare,
        Self::Atlanta,
        Self::SanFrancisco,
    ];

    /// The airports made up for tests and the debug page.
    pub const INVENTED: [Self; 4] = [
        Self::ParallelsAndCrossing,
        Self::SingleRunway,
        Self::CloseParallels,
        Self::MidfieldTerminal,
    ];

    /// The real airports, in the order of [`crate::airports`].
    pub const REAL: [Self; 10] = [
        Self::Heathrow,
        Self::Gatwick,
        Self::LondonCity,
        Self::CharlesDeGaulle,
        Self::Dubai,
        Self::HongKong,
        Self::Kennedy,
        Self::OHare,
        Self::Atlanta,
        Self::SanFrancisco,
    ];

    /// Its place in the tables of [`crate::airports`], if it is real.
    fn row(self) -> Option<usize> {
        Self::REAL.iter().position(|&real| real == self)
    }

    /// Sim minutes from the start of a session until its page opens: the
    /// first planes to land at a real airport take longer to fill its gates.
    #[must_use]
    pub fn opening_minutes(self) -> u16 {
        if self.operations().is_some() { 150 } else { 75 }
    }

    /// Where everything stands, at a real airport.
    #[must_use]
    pub fn layout(self) -> Option<&'static AirportData<'static>> {
        self.row().map(|row| LAYOUTS[row])
    }

    /// How it is run, at a real airport.
    #[must_use]
    pub fn operations(self) -> Option<&'static Operations> {
        self.row().map(|row| &OPERATIONS[row])
    }

    /// What is round it, at a real airport.
    #[must_use]
    pub fn surroundings(self) -> Option<&'static Surroundings> {
        self.row().map(|row| SURROUNDINGS[row])
    }

    /// The airport's configuration.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn config(self) -> AirportConfig {
        self.open().0
    }

    /// The airport's configuration and the scene of it, each worked out once.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn open(self) -> (AirportConfig, Scene) {
        let config = self.settings();
        let scene = Scene::laid_out(self, &config);
        let (config, scene) = measured(config, scene);
        assert!(
            config.ground.as_ref().is_some_and(|g| g.taxi.is_some()) == self.row().is_some(),
            "open: {self:?} measured by the wrong rule"
        );
        (config, scene)
    }

    /// The airport's configuration without its taxi table.
    pub(crate) fn settings(self) -> AirportConfig {
        let mut config = match self {
            Self::ParallelsAndCrossing => AirportConfig::demo_with_ground(),
            Self::SingleRunway => {
                let mut config = AirportConfig::new(
                    "Single Runway",
                    vec![RunwayConfig::new("09", "27", 90, 3_200).at(0, 0)],
                );
                config.ground = Some(GroundConfig::new(&[(0, -900)], 24));
                config
            }
            Self::CloseParallels => {
                let mut config = AirportConfig::new(
                    "Close Parallels",
                    vec![
                        RunwayConfig::new("09L", "27R", 90, 3_400).at(0, 115),
                        RunwayConfig::new("09R", "27L", 90, 3_400).at(0, -115),
                    ],
                );
                config.ground = Some(GroundConfig::new(&[(0, -1_000)], 40));
                config
            }
            Self::MidfieldTerminal => {
                let mut config = AirportConfig::new(
                    "Midfield",
                    vec![
                        RunwayConfig::new("09L", "27R", 90, 3_900).at(0, 700),
                        RunwayConfig::new("09R", "27L", 90, 3_660).at(0, -700),
                    ],
                );
                for runway in &mut config.runways {
                    runway.jet_exit_percent = Some(MIDFIELD_JET_EXIT_PERCENT);
                }
                let mut ground = GroundConfig::new(&[(0, 0)], GATES);
                ground.detour_m = MIDFIELD_DETOUR_M;
                config.ground = Some(ground);
                config
            }
            _ => {
                let row = self.row().expect("a preset is invented or real");
                real_config(LAYOUTS[row], &OPERATIONS[row])
            }
        };
        set_mayday_stops(&mut config);
        assert!(
            config.ground.is_some() && config.runways.iter().all(|r| r.centre_m.is_some()),
            "preset {self:?} has no gates or an unplaced runway"
        );
        assert!(
            config.crossings.is_empty(),
            "preset {self:?} lists crossings by hand"
        );
        config
    }

    /// How many gate stands the scene draws at each terminal, at least: the
    /// most gates `SetGates` may open there. **Check.**
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn stand_cap(self) -> u16 {
        let cap = match self {
            Self::ParallelsAndCrossing => 30,
            Self::SingleRunway => 36,
            Self::CloseParallels => 60,
            Self::MidfieldTerminal => GATES,
            _ => {
                let airport = self.layout().expect("a preset is invented or real");
                let most = (0..airport.terminals.len())
                    .map(|t| airport.berths(t).len())
                    .max();
                u16::try_from(most.unwrap_or(0)).expect("few gates")
            }
        };
        assert!(cap > 0, "stand_cap: no stands");
        assert!(
            cap <= airport::data::MAX_GATES,
            "stand_cap: {cap} above the airport's limit"
        );
        cap
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airport::layout::Relation;

    #[test]
    fn every_preset_builds_an_airport_with_gates() {
        for preset in Preset::ALL {
            let config = preset.config();
            let ground = config.ground.clone().unwrap();
            assert!(airport::Airport::new(config).is_ok(), "{preset:?}");
            for terminal in &ground.terminals {
                assert!(terminal.gates <= preset.stand_cap(), "{preset:?}");
            }
        }
    }

    #[test]
    fn the_close_parallels_are_tied_by_wake() {
        let config = Preset::CloseParallels.config();
        let masks = config.validate().unwrap();
        let relations = airport::layout::relations(&config.runways, &masks);
        assert_eq!(relations[1], Relation::Close);
    }
}
