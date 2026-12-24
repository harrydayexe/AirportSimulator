//! The airports a session can be played at.

use airport::{AirportConfig, GroundConfig, MS_PER_MINUTE, Ms, RunwayConfig};
use serde::{Deserialize, Serialize};

use crate::midfield::GATES;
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
}

impl Preset {
    /// Every preset, in the order of the browser's enum.
    pub const ALL: [Self; 4] = [
        Self::ParallelsAndCrossing,
        Self::SingleRunway,
        Self::CloseParallels,
        Self::MidfieldTerminal,
    ];

    /// The airport's configuration.
    ///
    /// # Panics
    /// Never, unless the preset no longer has gates, which would be a bug
    /// here.
    #[must_use]
    pub fn config(self) -> AirportConfig {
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
        };
        config.max_mayday_stop_ms = LONGEST_STOP_MS;
        config.mayday_inspection_ms = MAYDAY_INSPECTION_MS;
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
