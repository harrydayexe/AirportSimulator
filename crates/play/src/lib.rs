//! A live session around one [`airport::Airport`]: endless seeded traffic
//! and surprises, a sim clock with speed and pause, commands from the user
//! at any moment, and where every aircraft is at any time.
//!
//! Like `airport`, it is deterministic: no floats, clocks, hash maps or
//! threads. Positions are integer decimetres (see [`geom`]). It never
//! depends on `host`; the browser reaches it through `play-wasm`.

pub mod airports;
pub mod approach;
pub mod card;
pub mod catalogue;
pub mod demand;
pub mod describe;
pub mod design;
pub mod disruptions;
pub mod events;
pub mod feed;
pub mod field;
pub mod geom;
pub mod looks;
pub mod midfield;
pub mod motion;
pub mod plans;
pub mod preset;
pub mod scene;
pub mod session;
pub mod site;
pub mod stats;
pub mod stops;
pub mod surprise;
pub mod surroundings;
pub mod taxi;
pub mod track;
pub mod view;

pub use design::Design;
pub use preset::Preset;
pub use scene::Scene;
pub use session::{Session, SessionOptions, Speed};
pub use site::Site;
