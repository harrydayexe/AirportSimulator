//! Where a session is played: an airport from the tables, or one the user
//! designed.

use airport::AirportConfig;
use serde::Serialize;

use crate::airports::Operations;
use crate::design::Design;
use crate::preset::{Preset, measured};
use crate::scene::Scene;

/// An airport to play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Site {
    /// One made for the simulator.
    Preset(Preset),
    /// One the user designed.
    Design(Design),
}

impl From<Preset> for Site {
    fn from(preset: Preset) -> Self {
        Self::Preset(preset)
    }
}

impl From<Design> for Site {
    fn from(design: Design) -> Self {
        Self::Design(design)
    }
}

impl Site {
    /// The airport's configuration and the scene of it, each worked out once.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn open(self) -> (AirportConfig, Scene) {
        match self {
            Self::Preset(preset) => preset.open(),
            Self::Design(design) => {
                let (config, scene) = design.laid_out();
                let opened = measured(config, scene);
                assert!(
                    opened.1.field().is_some(),
                    "open: {design:?} has no taxiways"
                );
                opened
            }
        }
    }

    /// The scene alone, without measuring how far planes taxi.
    #[must_use]
    pub fn scene(self) -> Scene {
        match self {
            Self::Preset(preset) => Scene::of(preset),
            Self::Design(design) => design.laid_out().1,
        }
    }

    /// How it is run, unless it is an invented preset.
    #[must_use]
    pub fn operations(self) -> Option<&'static Operations> {
        match self {
            Self::Preset(preset) => preset.operations(),
            Self::Design(design) => Some(design.operations()),
        }
    }

    /// Sim minutes from the start of a session until its page opens: the
    /// first planes to land at a real airport or a designed one take longer
    /// to fill its gates.
    #[must_use]
    pub fn opening_minutes(self) -> u16 {
        if self.operations().is_some() { 150 } else { 75 }
    }
}
