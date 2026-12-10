//! The [`Node`] trait: the whole interface between a node and its host.
//!
//! A node is one participant in the system's message exchange, written as if
//! it ran alone on its own machine. It has an address ([`NodeId`]), is handed
//! messages and wakes by its host, and returns the messages it wants sent.
//! It never reads a clock, opens a connection or touches a disk: the time
//! arrives with every input, and everything it wants done leaves as an
//! [`Effect`].
//!
//! The trait says nothing about Raft or airports. A replica is a node that
//! holds a Raft member and an airport; other nodes hold other things. A Raft
//! member and a group client are not nodes: they have no address of their
//! own and live inside a node.
//!
//! The host always calls the node, never the other way round, so a node
//! cannot tell what kind of host is running it. That is what lets the same
//! node run under a simulated host with a fake network and clock, or under a
//! production host with real ones.
use det::{Ms, NodeId};

use crate::{effect::Effect, input::Input};

/// One participant in the protocol, as its host sees it.
///
/// A node owns its state and nothing else. It never holds a reference to
/// another node: it knows the others only by their [`NodeId`]s and reaches
/// them only by [`Effect::Send`].
///
/// Everything a node must not lose in a crash is in one value of its
/// [`Durable`](Node::Durable) type, which its host keeps: in a file on a real
/// machine, in memory in the simulation. The rest of the node is thrown away
/// in a crash, and its host builds a new node from the durable state when
/// the machine comes back. The messages a node returns from one `step` may
/// leave only once its durable state as it stands at the end of that step is
/// saved, so that, say, a vote is on disk before the reply that grants it is
/// sent.
pub trait Node {
    /// What nodes send one another.
    type Message;

    /// Everything the node keeps across a crash. Nothing else survives one.
    type Durable;

    /// This node's address.
    #[must_use]
    fn id(&self) -> NodeId;

    /// Handle one input at time `now` and return what the host should do
    /// as a result. `now` never goes backwards between calls.
    fn step(&mut self, now: Ms, input: Input<Self::Message>) -> Vec<Effect<Self::Message>>;

    /// When the host should next send [`Input::Wake`], if ever. A pure
    /// read: two calls in a row give the same answer.
    #[must_use]
    fn next_wake(&self) -> Option<Ms>;

    /// The node's durable state, as its host saves it in a crash. The node
    /// is consumed: whatever else it held is lost.
    #[must_use]
    fn into_durable(self) -> Self::Durable
    where
        Self: Sized;
}
