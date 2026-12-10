//! The participants of the system
//!
//! A [`Node`] is one participant in the protocol. The replica is the first;
//! a region's air traffic control (Phase 4) will be another. Each node is
//! written as if it ran alone on its own machine. It never reads a clock,
//! opens a connection or touches a disk; it is handed inputs and returns
//! effects, and its host does the rest.
//!
//! [`Node`] is the whole interface between a node and its host, and there
//! are two kinds of host for the same nodes. The simulated one (the `host`
//! crate) puts every node in one program on a fake network and clock, for
//! seeded test runs and for the browser demo. A production one runs a single
//! node on its own machine with real sockets, the system clock and a file.
//! Nothing in this crate may depend on `host`, so the code a real deployment
//! would ship is exactly the code the simulation tests.
//!
//! The [`Replica`] is the first node: it carries its Raft member's messages
//! (ticket D1a), applies what the member commits to its airport and answers
//! clients' requests (D1b), applying each request only once however often it
//! is committed (D2). The [`GroupClient`] is not a node but the code
//! any node holds to command an airport: it gets each command agreed by the
//! replicas and hands back the outputs (D3).

pub mod client;
pub mod effect;
pub mod input;
pub mod message;
#[cfg(feature = "mistakes")]
pub mod mistakes;
pub mod node;
pub mod replica;

pub use client::{ClientConfig, ClientEffect, ClientInput, GroupClient};
pub use effect::Effect;
pub use input::Input;
pub use node::Node;
pub use replica::{AirportMessage, Applied, ClientRow, ClientTable, Replica};
