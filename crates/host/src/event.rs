//! Events represent something waiting in the simulation's queue.
use det::NodeId;

/// Something waiting in the simulation's queue. `M` is what nodes send one another.
///
/// `Wake` and `Deliver` reach a node through its host. The rest are faults:
/// they change what the `Sim` or a host does, and never reach a node as an
/// input.
#[derive(Debug)]
pub enum Event<M> {
    /// Step `node` with `Input::Wake`.
    Wake {
        /// The ID of the node to send the wake to.
        node: NodeId,
    },
    /// Give `message` to `to` as `Input::Message`, unless the link from
    /// `from` to `to` is blocked by then.
    Deliver {
        /// The ID of the node which sent the message.
        from: NodeId,
        /// The ID of the node to send the message to.
        to: NodeId,
        /// The message that was sent.
        message: M,
    },
    /// Crash `node`: its host keeps its durable state and throws the rest
    /// away.
    Crash {
        /// The node to crash.
        node: NodeId,
    },
    /// Restart the crashed `node` from the durable state its host kept.
    Restart {
        /// The node to restart.
        node: NodeId,
    },
    /// Block the link from `from` to `to`: every message on it that falls
    /// due while it is blocked is dropped. The other direction is untouched.
    Block {
        /// The sending end of the link.
        from: NodeId,
        /// The receiving end.
        to: NodeId,
    },
    /// Open the link from `from` to `to` again.
    Unblock {
        /// The sending end of the link.
        from: NodeId,
        /// The receiving end.
        to: NodeId,
    },
    /// End every fault: restart every crashed node, open every link and
    /// make the network calm (`NetworkConfig::calm`).
    Heal,
}

impl<M> Event<M> {
    /// The nodes this event names, each of which must be a node of the run:
    /// the one it is for, both ends of a link, or none for `Heal`.
    #[must_use]
    pub fn nodes(&self) -> Vec<NodeId> {
        match self {
            Event::Wake { node } | Event::Crash { node } | Event::Restart { node } => vec![*node],
            Event::Deliver { from, to, .. }
            | Event::Block { from, to }
            | Event::Unblock { from, to } => vec![*from, *to],
            Event::Heal => Vec::new(),
        }
    }
}
