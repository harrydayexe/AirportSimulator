//! [`SimHost`]: the simulated host of one node.

use det::{Ms, NodeId, Rng};
use node::{Effect, Input, Node};

use crate::seeds::{Seeds, Stream};

/// How a host builds a new node after a crash: from the node's address, the
/// durable state the host kept, a fresh generator and the time.
pub type Rebuild<N> = Box<dyn Fn(NodeId, <N as Node>::Durable, Rng, Ms) -> N>;

/// The host of one node in a simulated run.
///
/// Every node has a host, and the host is everything the node knows of the
/// outside world: it hands the node its messages and wakes, tells it the
/// time, and keeps its durable state across a crash. A production host does
/// the same job for one node with a socket, the machine's clock and a file.
/// This one does it with the shared [`Sim`], which stands in for the network
/// and the clock between hosts.
///
/// A host outlives its node. In a crash it takes the node's durable state,
/// keeps it (its fake disk) and throws the rest of the node away; on restart
/// it builds a new node from what it kept. Each new node is one more life,
/// and gets a generator of its own for that life. Only a host given a way to
/// rebuild its node ([`SimHost::restartable`]) lets it crash.
///
/// [`Sim`]: crate::sim::Sim
pub struct SimHost<N: Node> {
    /// The node's address, which stays the host's while the node is down.
    id: NodeId,
    /// The node, while it is running; `None` while it is crashed.
    node: Option<N>,
    /// The node's durable state, kept while it is crashed; `None` while it
    /// is running, when the node itself holds it.
    kept: Option<N::Durable>,
    /// How many times the node has been restarted: 0 for its first life.
    life: u32,
    /// How to build the node again after a crash, if it may crash at all.
    rebuild: Option<Rebuild<N>>,
    /// The `Wake` time last scheduled for the node, so that a new `Wake` is
    /// added only when `next_wake` changes.
    scheduled_wake: Option<Ms>,
}

impl<N: Node> SimHost<N> {
    /// A host running `node`, in its first life, with no `Wake` scheduled
    /// yet. It has no way to rebuild the node, so the node never crashes.
    #[must_use]
    pub fn new(node: N) -> Self {
        Self {
            id: node.id(),
            node: Some(node),
            kept: None,
            life: 0,
            rebuild: None,
            scheduled_wake: None,
        }
    }

    /// A host running `node`, in its first life, that can crash it and build
    /// it again with `rebuild`.
    #[must_use]
    pub fn restartable(node: N, rebuild: Rebuild<N>) -> Self {
        Self {
            rebuild: Some(rebuild),
            ..Self::new(node)
        }
    }

    /// The address of the node this host runs.
    #[must_use]
    pub fn id(&self) -> NodeId {
        self.id
    }

    /// The node, read-only, or `None` while it is crashed. For checkers and
    /// the web view.
    #[must_use]
    pub fn node(&self) -> Option<&N> {
        self.node.as_ref()
    }

    /// Whether the node is running, rather than crashed.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.node.is_some()
    }

    /// Whether this host can crash its node and build it again.
    #[must_use]
    pub fn can_restart(&self) -> bool {
        self.rebuild.is_some()
    }

    /// How many times the node has been restarted: 0 in its first life.
    #[must_use]
    pub fn life(&self) -> u32 {
        self.life
    }

    /// The durable state kept from the crashed node, or `None` while the
    /// node is running.
    #[must_use]
    pub fn kept(&self) -> Option<&N::Durable> {
        self.kept.as_ref()
    }

    /// Hand one input to the node at time `now` and return what it wants
    /// sent. The caller puts those messages on the network.
    ///
    /// The messages may leave only once the node's durable state at the end
    /// of this step is saved. Here that costs nothing: the state stays in
    /// the node, and is read out of it at the moment of a crash, which is
    /// always between two steps. A host with a real disk would write the
    /// state out here, before handing the messages over.
    ///
    /// # Panics
    /// If the node is crashed. The caller drops what arrives for a crashed
    /// node instead.
    pub fn step(&mut self, now: Ms, input: Input<N::Message>) -> Vec<Effect<N::Message>> {
        let id = self.id;
        self.node
            .as_mut()
            .unwrap_or_else(|| panic!("SimHost {id}: stepped while crashed"))
            .step(now, input)
    }

    /// The time of a `Wake` the network should now schedule: `Some` only when
    /// the node is running and its `next_wake` differs from the one last
    /// scheduled. Old `Wake`s stay in the queue, and the node ignores them.
    pub fn wake_to_schedule(&mut self) -> Option<Ms> {
        let next = self.node.as_ref()?.next_wake()?;
        if self.scheduled_wake == Some(next) {
            return None;
        }
        self.scheduled_wake = Some(next);
        Some(next)
    }

    /// Crash the node: keep its durable state and throw the rest away.
    ///
    /// # Panics
    /// If the node is already crashed, or this host has no way to rebuild
    /// it. Both are bugs in whoever asked for the crash.
    pub fn crash(&mut self) {
        assert!(
            self.can_restart(),
            "SimHost {}: its node cannot be restarted, so it may not crash",
            self.id
        );
        let node = self
            .node
            .take()
            .unwrap_or_else(|| panic!("SimHost {}: crashed while already crashed", self.id));
        self.kept = Some(node.into_durable());
        // Whatever `Wake` was pending is dropped when it fires.
        self.scheduled_wake = None;
    }

    /// Restart the node at time `now`: build a new one from the durable
    /// state kept in the crash, with the generator `seeds` give its next
    /// life.
    ///
    /// # Panics
    /// If the node is running, or its life count overflows.
    pub fn restart(&mut self, seeds: &Seeds, now: Ms) {
        let id = self.id;
        let kept = self
            .kept
            .take()
            .unwrap_or_else(|| panic!("SimHost {id}: restarted while running"));
        // H12: one more life, with a generator of its own.
        self.life = self
            .life
            .checked_add(1)
            .expect("SimHost: life count overflow");
        let rng = seeds.rng(Stream::Node {
            id,
            life: self.life,
        });
        let rebuild = self
            .rebuild
            .as_ref()
            .expect("only a restartable host's node crashes");
        let node = rebuild(id, kept, rng, now);
        assert_eq!(
            node.id(),
            id,
            "SimHost {id}: rebuilt a node with another address"
        );
        self.node = Some(node);
    }
}
