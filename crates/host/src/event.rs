//! Events represent something waiting in the simulation's queue.
use det::NodeId;

/// Something waiting in the simulation's queue. `M` is what nodes send one another.
#[derive(Debug)]
pub enum Event<M> {
    /// Step `node` with `Input::Wake`.
    Wake {
        /// The ID of the node to send the wake to.
        node: NodeId,
    },
    /// Give `message` to `to` as `Input::Message`.
    Deliver {
        /// The ID of the node which sent the message.
        from: NodeId,
        /// The ID of the node to send the message to.
        to: NodeId,
        /// The message that was sent.
        message: M,
    },
    /// Crash `node`: its host keeps its durable state and throws the rest
    /// away. A fault, so it never reaches a node as an input.
    Crash {
        /// The node to crash.
        node: NodeId,
    },
    /// Restart the crashed `node` from the durable state its host kept.
    Restart {
        /// The node to restart.
        node: NodeId,
    },
}

impl<M> Event<M> {
    /// The node this event is for.
    #[must_use]
    pub fn target(&self) -> NodeId {
        match self {
            Event::Wake { node } | Event::Crash { node } | Event::Restart { node } => *node,
            Event::Deliver { to, .. } => *to,
        }
    }
}
