//! Deterministic tools shared by every crate ("det" for deterministic).
//!
//! The seeded random number generator, the seed mixer, the state fingerprint, the
//! identifier types, and the values a Raft member exchanges with the node that
//! runs it. Nothing here knows about airports, nodes or the host, so any crate can depend on it.

pub mod config;
pub mod fingerprint;
pub mod ids;
pub mod mix;
pub mod objects;
pub mod rng;
pub mod seq;

pub use config::Config;
pub use fingerprint::{Fnv1a, fingerprint};
pub use ids::{ClientId, Index, Ms, NodeId, Term};
pub use mix::mix;
pub use objects::{Durable, Effect, Entry, Input, Payload, Role, Status};
pub use rng::Rng;
