//! [`Sim`]: the simulated network and clock that every [`SimHost`] shares.

use std::collections::BTreeMap;

use det::{Index, Ms, NodeId};
use node::{Effect, Input};

use crate::{
    checker::{Checker, Failure, Violation},
    clock::Clock,
    event::Event,
    faults::Schedule,
    host::SimHost,
    network::{Fate, Network, NetworkConfig},
    observe::Observe,
    queue::EventQueue,
    seeds::{Seeds, Stream},
    trace::{DropReason, Fingerprint, Trace, TraceEvent},
};

/// What sits between the hosts of a simulated run: one clock, one queue of
/// everything that is going to happen, and the fake network.
///
/// In production nothing like this exists as code. Its place is taken by the
/// real network and each machine's own clock. Here it is one object, because
/// a run can only be replayed from its seed if a single place decides the
/// order of events.
///
/// The hosts sit side by side, the way a real network sees separate machines.
/// Any node can address any other; which ones it does address is the nodes'
/// business.
///
/// The `Sim` can keep a [`Trace`] of everything it does. It reads its nodes
/// for the trace only through [`Observe`], which cannot change them, so a run
/// ends the same with the trace on or off (H16).
///
/// After every event it runs its [`Checker`]s, which see the whole run
/// read-only, and they look once more when the run's owner says it has
/// ended ([`Sim::check_at_end`]). The first rule broken stops the run with a
/// [`Failure`] naming the seed, the simulated time and the rule.
///
/// Nodes crash and restart through [`Event::Crash`] and [`Event::Restart`],
/// which the `Sim` hands to the node's host, never to the node. While a node
/// is crashed, every message and wake for it is dropped when it falls due,
/// and it is missing from [`Sim::node`] and [`Sim::nodes`].
///
/// Every message goes through the [`Network`], which delays it by a seeded
/// amount, may lose it or deliver it twice, and drops it if its link is
/// blocked ([`Event::Block`]) when it falls due. The network decides by
/// address alone, and treats every link alike, the driver's included.
pub struct Sim<N: Observe> {
    /// The one simulated time.
    clock: Clock,
    /// The host of every node the run was built with, running or crashed,
    /// by the node's address.
    hosts: BTreeMap<NodeId, SimHost<N>>,
    /// Everything that is going to happen, in order.
    queue: EventQueue<Event<N::Message>>,
    /// The source of randomness for this run.
    seeds: Seeds,
    /// The fake network: delays, losses, repeats and blocked links.
    network: Network,
    /// Each node's view as last recorded, while tracing is on; `None` while
    /// it is off.
    views: Option<BTreeMap<NodeId, N::View>>,
    /// What the run has done while tracing was on.
    trace: Trace<N::View>,
    /// The rules checked after every event.
    checkers: Vec<Box<dyn Checker<N>>>,
    /// Set when a checker fails; the run does nothing more after that.
    failure: Option<Failure>,
}

impl<N: Observe> Sim<N> {
    /// A run at time 0 with one host per node, each of which gets a first
    /// `Wake` at its node's `next_wake`, on a network with these settings.
    /// The caller builds the nodes, giving each its own generator from
    /// `seeds.rng(Stream::Node { id, life: 0 })`. No node of this run can
    /// crash: see [`Sim::with_hosts`] for that.
    ///
    /// # Panics
    /// If two nodes share an id (H1), or the network's settings are not
    /// valid (NW1).
    #[must_use]
    pub fn new(seeds: Seeds, network: NetworkConfig, nodes: Vec<N>) -> Self {
        Self::with_hosts(
            seeds,
            network,
            nodes.into_iter().map(SimHost::new).collect(),
        )
    }

    /// A run at time 0 of the nodes these hosts run, each of which gets a
    /// first `Wake` at its node's `next_wake`, on a network with these
    /// settings. Those whose hosts were made [`SimHost::restartable`] can
    /// crash and restart.
    ///
    /// # Panics
    /// If two hosts share an id (H1), or the network's settings are not
    /// valid (NW1).
    #[must_use]
    pub fn with_hosts(seeds: Seeds, network: NetworkConfig, hosts: Vec<SimHost<N>>) -> Self {
        let mut sim = Self {
            clock: Clock::default(),
            hosts: BTreeMap::new(),
            queue: EventQueue::new(),
            seeds,
            network: Network::new(network, seeds.rng(Stream::Network)),
            views: None,
            trace: Trace::default(),
            checkers: Vec::new(),
            failure: None,
        };
        for host in hosts {
            let id = host.id();
            assert!(
                sim.hosts.insert(id, host).is_none(),
                "Sim: two nodes share id {id}"
            );
        }
        let ids: Vec<NodeId> = sim.hosts.keys().copied().collect();
        for id in ids {
            sim.reschedule_wake(id);
        }
        sim
    }

    /// The seeds of this run, for building a node's generator on restart.
    #[must_use]
    pub fn seeds(&self) -> Seeds {
        self.seeds
    }

    /// The current simulated time.
    #[must_use]
    pub fn now(&self) -> Ms {
        self.clock.now()
    }

    /// The network: its settings and the links blocked now.
    #[must_use]
    pub fn network(&self) -> &Network {
        &self.network
    }

    /// Change the network's settings from now on. Messages already on their
    /// way keep the delays they were given, and blocked links stay blocked.
    ///
    /// # Panics
    /// If the settings are not valid (NW1).
    pub fn set_network(&mut self, config: NetworkConfig) {
        self.network.set_config(config);
    }

    /// Start or stop recording the trace. Records made so far are kept. On
    /// starting, each node's present view is taken as the one later views
    /// are compared with.
    pub fn set_tracing(&mut self, on: bool) {
        self.views = on.then(|| {
            self.hosts
                .iter()
                .filter_map(|(&id, host)| Some((id, host.node()?.view())))
                .collect()
        });
    }

    /// Whether the trace is being recorded.
    #[must_use]
    pub fn is_tracing(&self) -> bool {
        self.views.is_some()
    }

    /// Everything recorded while tracing was on.
    #[must_use]
    pub fn trace(&self) -> &Trace<N::View> {
        &self.trace
    }

    /// The time of the earliest pending event, if there is one.
    #[must_use]
    pub fn next_event_at(&self) -> Option<Ms> {
        self.queue.peek().map(|(at, _)| at)
    }

    /// Add a checker, to be run after every event from now on.
    pub fn add_checker(&mut self, checker: Box<dyn Checker<N>>) {
        self.checkers.push(checker);
    }

    /// Why the run stopped, if a checker failed it.
    #[must_use]
    pub fn failure(&self) -> Option<&Failure> {
        self.failure.as_ref()
    }

    /// Move the clock to the earliest event, hand it to its host, then run
    /// every checker. Returns `Ok(false)` when nothing is pending.
    ///
    /// # Errors
    /// The [`Failure`] if a checker finds its rule broken. The run stops
    /// there: every later call returns the same failure and does nothing
    /// (H18).
    pub fn step(&mut self) -> Result<bool, Failure> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        if !self.handle_next_event() {
            return Ok(false);
        }
        self.run_checkers()?;
        Ok(true)
    }

    /// Step through every event due at or before `end`.
    ///
    /// # Errors
    /// The [`Failure`] if a checker fails the run on the way.
    pub fn run_until(&mut self, end: Ms) -> Result<(), Failure> {
        while self.next_event_at().is_some_and(|at| at <= end) {
            self.step()?;
        }
        Ok(())
    }

    /// Give every checker its last look at the run, once it has ended
    /// ([`Checker::at_end`]), for whatever they only sample after each
    /// event. Call it once no more events will be stepped.
    ///
    /// # Errors
    /// The [`Failure`] if a checker finds its rule broken, at the time the
    /// run ended, or the one that has already stopped the run, in which
    /// case the checkers do not look again.
    pub fn check_at_end(&mut self) -> Result<(), Failure> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        self.run_checkers_with(|checker, sim| checker.at_end(sim))
    }

    /// Run every checker on the run as it is now, stopping the run at the
    /// first that fails.
    fn run_checkers(&mut self) -> Result<(), Failure> {
        self.run_checkers_with(|checker, sim| checker.check(sim))
    }

    /// Have every checker take `look` at the run as it is now, stopping the
    /// run at the first that fails.
    fn run_checkers_with(
        &mut self,
        look: impl Fn(&mut dyn Checker<N>, &Self) -> Result<(), Violation>,
    ) -> Result<(), Failure> {
        // Taken out so that each can be handed the whole `Sim` read-only.
        let mut checkers = std::mem::take(&mut self.checkers);
        let result = checkers
            .iter_mut()
            .try_for_each(|checker| look(checker.as_mut(), self));
        self.checkers = checkers;
        result.map_err(|Violation { rule, detail }| {
            let failure = Failure {
                seed: self.seeds.root(),
                at: self.clock.now(),
                rule,
                detail,
            };
            self.failure = Some(failure.clone());
            failure
        })
    }

    /// Take the earliest event off the queue, move the clock to it and hand
    /// it to its host. Returns `false` when nothing is pending.
    fn handle_next_event(&mut self) -> bool {
        let Some((at, event)) = self.queue.pop() else {
            return false;
        };
        self.clock.advance_to(at);
        match event {
            Event::Wake { node } => {
                if self.is_running(node) {
                    self.record(TraceEvent::Woken { node });
                }
                self.step_host(node, Input::Wake);
            }
            Event::Deliver { from, to, message } => {
                if self.network.is_blocked(from, to) {
                    if self.is_tracing() {
                        let message = N::describe(&message);
                        self.record(TraceEvent::Dropped {
                            from,
                            to,
                            message,
                            why: DropReason::Blocked,
                        });
                    }
                    return true;
                }
                if self.is_tracing() {
                    let message = N::describe(&message);
                    self.record(match self.node(to) {
                        // Its host drops it (H2).
                        None => TraceEvent::Dropped {
                            from,
                            to,
                            message,
                            why: DropReason::Crashed,
                        },
                        Some(node) if node.is_client() => {
                            TraceEvent::Received { from, to, message }
                        }
                        Some(_) => TraceEvent::Delivered { from, to, message },
                    });
                }
                self.step_host(to, Input::Message { from, message });
            }
            Event::Crash { node } => self.crash(node),
            Event::Restart { node } => self.restart(node),
            Event::Block { from, to } => {
                if self.network.block(from, to) {
                    self.record(TraceEvent::Blocked { from, to });
                }
            }
            Event::Unblock { from, to } => {
                if self.network.unblock(from, to) {
                    self.record(TraceEvent::Unblocked { from, to });
                }
            }
            Event::Heal => self.heal(),
        }
        true
    }

    /// End every fault: restart every crashed node, open every blocked link,
    /// and make the network calm.
    fn heal(&mut self) {
        self.record(TraceEvent::Healed);
        let crashed: Vec<NodeId> = self
            .hosts
            .iter()
            .filter(|(_, host)| !host.is_running())
            .map(|(&id, _)| id)
            .collect();
        for id in crashed {
            self.restart(id);
        }
        let blocked: Vec<(NodeId, NodeId)> = self.network.blocked().collect();
        for (from, to) in blocked {
            self.network.unblock(from, to);
            self.record(TraceEvent::Unblocked { from, to });
        }
        self.network.set_config(NetworkConfig::calm());
    }

    /// Start a fault schedule: set the network to the schedule's settings
    /// now, and add every one of its faults to the queue.
    ///
    /// # Panics
    /// If a fault is earlier than now, or names a node that is not one of
    /// this run's (H3).
    pub fn add_schedule(&mut self, schedule: &Schedule) {
        self.set_network(schedule.network);
        for &(at, fault) in &schedule.faults {
            self.inject(at, fault.into());
        }
    }

    /// Crash a node: its host keeps its durable state and throws the rest
    /// away.
    ///
    /// # Panics
    /// If the node is already crashed, or its host cannot restart it (such
    /// as the scenario driver's, which runs for the whole run).
    fn crash(&mut self, id: NodeId) {
        let host = self.hosts.get_mut(&id).expect("H3: a node of this run");
        host.crash();
        self.record(TraceEvent::Crashed { node: id });
    }

    /// Restart a crashed node from the durable state its host kept, with
    /// the generator for its next life, and schedule its first `Wake`.
    ///
    /// # Panics
    /// If the node is running.
    fn restart(&mut self, id: NodeId) {
        let now = self.clock.now();
        let seeds = self.seeds;
        let host = self.hosts.get_mut(&id).expect("H3: a node of this run");
        host.restart(&seeds, now);
        let life = host.life();
        self.record(TraceEvent::Restarted { node: id, life });
        self.record_view(id);
        self.reschedule_wake(id);
    }

    /// Add an event to the queue.
    ///
    /// # Panics
    /// If `at` is earlier than `now`, a node the event names is not a node
    /// of this run (H3), or it blocks a link from a node to itself (NW2).
    pub fn inject(&mut self, at: Ms, event: Event<N::Message>) {
        let now = self.clock.now();
        assert!(at >= now, "Sim: event injected at {at} ms, before {now} ms");
        for node in event.nodes() {
            assert!(
                self.hosts.contains_key(&node),
                "Sim: event injected for unknown node {node}"
            );
        }
        if let Event::Block { from, to } | Event::Unblock { from, to } = event {
            assert_ne!(from, to, "NW2: no link from node {from} to itself");
        }
        self.queue.push(at, event);
    }

    /// One node, if it is running. For checkers and the web view.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&N> {
        self.hosts.get(&id)?.node()
    }

    /// Every running node, in `NodeId` order. For checkers and the web view.
    pub fn nodes(&self) -> impl Iterator<Item = &N> {
        self.hosts.values().filter_map(SimHost::node)
    }

    /// Whether `id` is a node of this run that is running, not crashed.
    #[must_use]
    pub fn is_running(&self, id: NodeId) -> bool {
        self.hosts.get(&id).is_some_and(SimHost::is_running)
    }

    /// The host of a node of this run, running or crashed: how many lives
    /// its node has had, and what it kept from a crash.
    #[must_use]
    pub fn host(&self, id: NodeId) -> Option<&SimHost<N>> {
        self.hosts.get(&id)
    }

    /// Hand one input to a node's host and put what it sends on the network.
    /// An input for a crashed node is dropped (H2).
    fn step_host(&mut self, id: NodeId, input: Input<N::Message>) {
        let now = self.clock.now();
        let Some(node) = self.node(id) else {
            return;
        };
        let applied = node.applied();
        let from_client = node.is_client();
        let host = self.hosts.get_mut(&id).expect("running, so it has a host");
        let effects = host.step(now, input);
        self.record_applied(id, applied);
        self.record_view(id);
        for effect in effects {
            match effect {
                Effect::Send { to, message } => {
                    // H4: a node this run was built with, running or not.
                    assert!(
                        to != id && self.hosts.contains_key(&to),
                        "Sim: node {id} sent to {to}, which is itself or unknown"
                    );
                    self.send(id, to, from_client, message);
                }
            }
        }
        self.reschedule_wake(id);
    }

    /// Put one message from `from` to `to` on the network, which decides
    /// whether it is lost and when it arrives, once or twice (H4).
    fn send(&mut self, from: NodeId, to: NodeId, from_client: bool, message: N::Message) {
        let now = self.clock.now();
        let fate = self.network.send();
        if self.is_tracing() {
            let message = N::describe(&message);
            self.record(if from_client {
                TraceEvent::Requested {
                    from,
                    to,
                    message: message.clone(),
                }
            } else {
                TraceEvent::Sent {
                    from,
                    to,
                    message: message.clone(),
                }
            });
            match fate {
                Fate::Lost => self.record(TraceEvent::Dropped {
                    from,
                    to,
                    message,
                    why: DropReason::Lost,
                }),
                Fate::Twice(..) => self.record(TraceEvent::Duplicated { from, to, message }),
                Fate::Once(_) => {}
            }
        }
        let deliver = |message| Event::Deliver { from, to, message };
        match fate {
            Fate::Lost => {}
            Fate::Once(delay) => {
                self.queue.push(now + delay, deliver(message));
            }
            Fate::Twice(first, second) => {
                self.queue.push(now + first, deliver(message.clone()));
                self.queue.push(now + second, deliver(message));
            }
        }
    }

    /// Add an event to the trace at the current time, if tracing is on.
    fn record(&mut self, event: TraceEvent<N::View>) {
        if self.is_tracing() {
            self.trace.push(self.clock.now(), event);
        }
    }

    /// If tracing is on, record each position the node has applied since
    /// it had applied up to `before`, with its fingerprint after each.
    fn record_applied(&mut self, id: NodeId, before: Index) {
        if !self.is_tracing() {
            return;
        }
        let Some(node) = self.node(id) else {
            return;
        };
        let records: Vec<TraceEvent<N::View>> = (before.0 + 1..=node.applied().0)
            .map(|i| {
                let index = Index(i);
                let fingerprint = node.fingerprint_at(index).unwrap_or_else(|| {
                    panic!("Sim: node {id} applied {index} with no fingerprint")
                });
                TraceEvent::Applied {
                    node: id,
                    index,
                    fingerprint: Fingerprint(fingerprint),
                }
            })
            .collect();
        for record in records {
            self.record(record);
        }
    }

    /// If tracing is on and the node's view differs from the one last
    /// recorded, record the new one.
    fn record_view(&mut self, id: NodeId) {
        let (Some(views), Some(node)) =
            (&mut self.views, self.hosts.get(&id).and_then(SimHost::node))
        else {
            return;
        };
        let view = node.view();
        if views.get(&id) == Some(&view) {
            return;
        }
        views.insert(id, view.clone());
        self.trace
            .push(self.clock.now(), TraceEvent::Changed { node: id, view });
    }

    /// Schedule a `Wake` for the node if its host asks for a new one.
    fn reschedule_wake(&mut self, id: NodeId) {
        let Some(host) = self.hosts.get_mut(&id) else {
            return;
        };
        if let Some(at) = host.wake_to_schedule() {
            self.queue.push(at, Event::Wake { node: id });
        }
    }
}

#[cfg(test)]
mod tests {
    use node::Node;

    use super::*;
    use crate::network::Permille;

    /// Wakes once at `wake_at` to send a 0 to `peer`, and answers every
    /// number below `limit` with the next one.
    struct Counter {
        id: NodeId,
        peer: NodeId,
        wake_at: Option<Ms>,
        limit: u32,
        seen: Vec<(Ms, u32)>,
        /// For a counter rebuilt after a crash: when, and the first number
        /// its generator gave.
        born: Option<(Ms, u64)>,
    }

    impl Node for Counter {
        type Message = u32;

        /// The numbers seen survive a crash; a pending wake does not.
        type Durable = Vec<(Ms, u32)>;

        fn id(&self) -> NodeId {
            self.id
        }

        fn step(&mut self, now: Ms, input: Input<u32>) -> Vec<Effect<u32>> {
            let next = match input {
                Input::Wake if self.wake_at.is_some_and(|at| now >= at) => {
                    self.wake_at = None;
                    0
                }
                Input::Wake => return Vec::new(),
                Input::Message { from, message } => {
                    assert_eq!(from, self.peer);
                    self.seen.push((now, message));
                    message + 1
                }
            };
            if next >= self.limit {
                return Vec::new();
            }
            vec![Effect::Send {
                to: self.peer,
                message: next,
            }]
        }

        fn next_wake(&self) -> Option<Ms> {
            self.wake_at
        }

        fn into_durable(self) -> Vec<(Ms, u32)> {
            self.seen
        }
    }

    /// The trace shows how many numbers a counter has seen.
    impl Observe for Counter {
        type View = u32;

        fn view(&self) -> u32 {
            u32::try_from(self.seen.len()).unwrap()
        }

        fn describe(message: &u32) -> String {
            format!("number {message}")
        }
    }

    fn counter(id: u32, peer: u32, wake_at: Option<u64>) -> Counter {
        Counter {
            id: NodeId(id),
            peer: NodeId(peer),
            wake_at: wake_at.map(Ms),
            limit: 4,
            seen: Vec::new(),
            born: None,
        }
    }

    /// A host for `counter(id, peer, wake_at)` that can crash it and build
    /// it again, with what it had seen and no wake.
    fn restartable(id: u32, peer: u32, wake_at: Option<u64>) -> SimHost<Counter> {
        let rebuild = Box::new(move |id: NodeId, seen, mut rng: det::Rng, now| Counter {
            seen,
            born: Some((now, rng.next_u64())),
            ..counter(id.0, peer, None)
        });
        SimHost::restartable(counter(id, peer, wake_at), rebuild)
    }

    /// Counters 1 and 2 of the first test, both restartable, with `events`
    /// injected and the trace on, run to the end.
    fn crashing(events: Vec<(u64, Event<u32>)>) -> Sim<Counter> {
        let hosts = vec![restartable(1, 2, Some(10)), restartable(2, 1, None)];
        let mut sim = Sim::with_hosts(Seeds::new(1), NetworkConfig::fixed(Ms(5)), hosts);
        sim.set_tracing(true);
        for (at, event) in events {
            sim.inject(Ms(at), event);
        }
        while sim.step().unwrap() {}
        sim
    }

    fn lines(sim: &Sim<Counter>) -> Vec<String> {
        sim.trace()
            .records()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn two_nodes_pass_a_message_back_and_forth() {
        let nodes = vec![counter(1, 2, Some(10)), counter(2, 1, None)];
        let mut sim = Sim::new(Seeds::new(1), NetworkConfig::fixed(Ms(5)), nodes);
        assert_eq!(sim.next_event_at(), Some(Ms(10)));
        while sim.step().unwrap() {}
        // Woken at 10; each hop takes the fixed 5 ms.
        assert_eq!(sim.now(), Ms(30));
        let seen = |id| sim.node(NodeId(id)).unwrap().seen.clone();
        assert_eq!(seen(2), [(Ms(15), 0), (Ms(25), 2)]);
        assert_eq!(seen(1), [(Ms(20), 1), (Ms(30), 3)]);
    }

    #[test]
    fn the_trace_records_wakes_sends_deliveries_and_changes_in_order() {
        let nodes = vec![counter(1, 2, Some(10)), counter(2, 1, None)];
        let mut sim = Sim::new(Seeds::new(1), NetworkConfig::fixed(Ms(5)), nodes);
        assert!(!sim.is_tracing());
        sim.set_tracing(true);
        while sim.step().unwrap() {}
        let lines: Vec<String> = sim
            .trace()
            .records()
            .iter()
            .take(7)
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            lines,
            [
                "       10 ms  node 1 woken",
                "       10 ms  node 1 -> node 2  sent number 0",
                "       15 ms  node 1 -> node 2  delivered number 0",
                "       15 ms  node 2 is now 1",
                "       15 ms  node 2 -> node 1  sent number 1",
                "       20 ms  node 2 -> node 1  delivered number 1",
                "       20 ms  node 1 is now 1",
            ]
        );
        // Four deliveries, each with a change; three sends answer them, and
        // the wake sent the first.
        assert_eq!(sim.trace().records().len(), 1 + 4 + 4 + 4);
    }

    #[test]
    fn with_tracing_off_nothing_is_recorded_and_the_run_is_the_same() {
        let run = |trace: bool| {
            let nodes = vec![counter(1, 2, Some(10)), counter(2, 1, None)];
            let mut sim = Sim::new(Seeds::new(1), NetworkConfig::fixed(Ms(5)), nodes);
            sim.set_tracing(trace);
            while sim.step().unwrap() {}
            let seen: Vec<_> = sim.nodes().map(|n| n.seen.clone()).collect();
            (sim.now(), seen, sim.trace().is_empty())
        };
        let (on, off) = (run(true), run(false));
        assert_eq!((on.0, &on.1), (off.0, &off.1));
        assert!(!on.2 && off.2);
    }

    #[test]
    fn tracing_can_start_part_way_and_compares_with_the_state_then() {
        let nodes = vec![counter(1, 2, Some(10)), counter(2, 1, None)];
        let mut sim = Sim::new(Seeds::new(1), NetworkConfig::fixed(Ms(5)), nodes);
        // The wake at 10 and the delivery at 15, untraced.
        assert!(sim.step().unwrap() && sim.step().unwrap());
        sim.set_tracing(true);
        while sim.step().unwrap() {}
        let first = &sim.trace().records()[0..2];
        assert_eq!(first[0].at, Ms(20));
        assert_eq!(
            first[1].event,
            TraceEvent::Changed {
                node: NodeId(1),
                view: 1
            }
        );
        sim.set_tracing(false);
        assert!(!sim.is_tracing());
        assert!(!sim.trace().is_empty());
    }

    /// Fails once any counter has seen `most` numbers, and counts its calls.
    struct AtMost {
        most: usize,
        calls: std::rc::Rc<std::cell::Cell<u32>>,
    }

    impl Checker<Counter> for AtMost {
        fn check(&mut self, sim: &Sim<Counter>) -> Result<(), Violation> {
            self.calls.set(self.calls.get() + 1);
            match sim.nodes().find(|n| n.seen.len() >= self.most) {
                Some(n) => Err(Violation {
                    rule: "at most",
                    detail: format!("node {} saw {} numbers", n.id, n.seen.len()),
                }),
                None => Ok(()),
            }
        }
    }

    /// The two counters of the first test, with an `AtMost` checker.
    fn checked(most: usize) -> (Sim<Counter>, std::rc::Rc<std::cell::Cell<u32>>) {
        let nodes = vec![counter(1, 2, Some(10)), counter(2, 1, None)];
        let mut sim = Sim::new(Seeds::new(77), NetworkConfig::fixed(Ms(5)), nodes);
        let calls = std::rc::Rc::default();
        sim.add_checker(Box::new(AtMost {
            most,
            calls: std::rc::Rc::clone(&calls),
        }));
        (sim, calls)
    }

    #[test]
    fn checkers_run_after_every_event() {
        let (mut sim, calls) = checked(9);
        assert_eq!(sim.run_until(Ms(1_000)), Ok(()));
        // One wake and four deliveries.
        assert_eq!(calls.get(), 5);
        assert_eq!(sim.failure(), None);
    }

    #[test]
    fn a_broken_rule_stops_the_run_with_its_seed_time_and_rule() {
        let (mut sim, calls) = checked(2);
        let failure = sim.run_until(Ms(1_000)).unwrap_err();
        // Node 2 sees its second number, 2, at 25 ms: the fourth event.
        let expected = Failure {
            seed: 77,
            at: Ms(25),
            rule: "at most",
            detail: "node 2 saw 2 numbers".into(),
        };
        assert_eq!(failure, expected);
        assert_eq!(sim.failure(), Some(&expected));
        assert_eq!(calls.get(), 4);
        // H18: stopped for good, with the 3 it answered still in flight.
        assert_eq!(sim.step(), Err(expected.clone()));
        assert_eq!((sim.now(), sim.next_event_at()), (Ms(25), Some(Ms(30))));
        assert_eq!(calls.get(), 4);
        // Nor do the checkers look again at the end.
        assert_eq!(sim.check_at_end(), Err(expected));
    }

    /// Passes after every event, and fails at the end of the run once its
    /// counters have seen `most` numbers in all.
    struct AtTheEnd {
        most: usize,
        ends: std::rc::Rc<std::cell::Cell<u32>>,
    }

    impl Checker<Counter> for AtTheEnd {
        fn check(&mut self, _: &Sim<Counter>) -> Result<(), Violation> {
            Ok(())
        }

        fn at_end(&mut self, sim: &Sim<Counter>) -> Result<(), Violation> {
            self.ends.set(self.ends.get() + 1);
            let seen: usize = sim.nodes().map(|n| n.seen.len()).sum();
            if seen < self.most {
                return Ok(());
            }
            Err(Violation {
                rule: "at the end",
                detail: format!("{seen} numbers seen"),
            })
        }
    }

    #[test]
    fn checkers_look_once_more_at_the_end_of_the_run() {
        let (mut sim, calls) = checked(9);
        let ends = std::rc::Rc::default();
        sim.add_checker(Box::new(AtTheEnd {
            most: 4,
            ends: std::rc::Rc::clone(&ends),
        }));
        sim.run_until(Ms(20)).unwrap();
        // Two numbers seen by 20 ms: fine.
        assert_eq!(sim.check_at_end(), Ok(()));
        sim.run_until(Ms(1_000)).unwrap();
        // The at-end look is the checkers' only one at the end.
        assert_eq!(calls.get(), 5);
        let expected = Failure {
            seed: 77,
            at: Ms(30),
            rule: "at the end",
            detail: "4 numbers seen".into(),
        };
        assert_eq!(sim.check_at_end(), Err(expected.clone()));
        assert_eq!(sim.failure(), Some(&expected));
        assert_eq!(sim.check_at_end(), Err(expected));
        assert_eq!(ends.get(), 2);
    }

    #[test]
    fn a_crashed_node_misses_its_messages_and_comes_back_with_what_it_kept() {
        let (one, two) = (NodeId(1), NodeId(2));
        let sim = crashing(vec![
            (16, Event::Crash { node: two }),
            (30, Event::Restart { node: two }),
        ]);
        assert_eq!(
            lines(&sim)[4..],
            [
                "       15 ms  node 2 -> node 1  sent number 1",
                "       16 ms  node 2 crashed",
                "       20 ms  node 2 -> node 1  delivered number 1",
                "       20 ms  node 1 is now 1",
                "       20 ms  node 1 -> node 2  sent number 2",
                // The 2 falls due at 25 ms, and 2's host drops it.
                "       25 ms  node 1 -> node 2  dropped (receiver crashed) number 2",
                "       30 ms  node 2 restarted, life 1",
            ]
        );
        let host = sim.host(two).unwrap();
        // H12: one more life, with the numbers seen before the crash.
        assert_eq!(host.life(), 1);
        assert!(host.is_running() && host.kept().is_none());
        let two = sim.node(two).unwrap();
        assert_eq!(two.seen, [(Ms(15), 0)]);
        let first = Seeds::new(1)
            .rng(Stream::Node {
                id: two.id,
                life: 1,
            })
            .next_u64();
        assert_eq!(two.born, Some((Ms(30), first)));
        assert_eq!(sim.node(one).unwrap().seen, [(Ms(20), 1)]);
        assert_eq!(sim.host(one).unwrap().life(), 0);
    }

    #[test]
    fn while_crashed_a_node_is_out_of_sight_and_its_host_keeps_its_state() {
        let hosts = vec![restartable(1, 2, Some(10)), restartable(2, 1, None)];
        let mut sim = Sim::with_hosts(Seeds::new(1), NetworkConfig::fixed(Ms(5)), hosts);
        sim.inject(Ms(16), Event::Crash { node: NodeId(2) });
        sim.run_until(Ms(16)).unwrap();
        assert!(!sim.is_running(NodeId(2)) && sim.is_running(NodeId(1)));
        assert!(sim.node(NodeId(2)).is_none());
        let running: Vec<NodeId> = sim.nodes().map(|n| n.id).collect();
        assert_eq!(running, [NodeId(1)]);
        let host = sim.host(NodeId(2)).unwrap();
        assert_eq!(host.kept(), Some(&vec![(Ms(15), 0)]));
        assert_eq!(host.life(), 0);
        // Messages may still be addressed to it (H4).
        while sim.step().unwrap() {}
        assert_eq!(sim.now(), Ms(25));
    }

    #[test]
    fn a_wake_for_a_crashed_node_is_dropped() {
        let sim = crashing(vec![(5, Event::Crash { node: NodeId(1) })]);
        // Its wake at 10 ms finds it crashed, so nothing is ever sent.
        assert_eq!(lines(&sim), ["        5 ms  node 1 crashed"]);
        assert_eq!(sim.now(), Ms(10));
    }

    #[test]
    fn a_restarted_node_gets_a_wake_at_its_new_next_wake() {
        let hosts = vec![restartable(1, 2, Some(10)), restartable(2, 1, None)];
        let mut sim = Sim::with_hosts(Seeds::new(1), NetworkConfig::fixed(Ms(5)), hosts);
        sim.inject(Ms(5), Event::Crash { node: NodeId(1) });
        sim.inject(Ms(6), Event::Restart { node: NodeId(1) });
        while sim.step().unwrap() {}
        // The old wake at 10 ms fires and is ignored: the rebuilt counter
        // wants none, so nothing is sent.
        assert_eq!(sim.now(), Ms(10));
        assert!(sim.node(NodeId(2)).unwrap().seen.is_empty());
    }

    #[test]
    #[should_panic(expected = "may not crash")]
    fn a_node_its_host_cannot_rebuild_may_not_crash() {
        let mut sim = Sim::new(
            Seeds::new(1),
            NetworkConfig::fixed(Ms(5)),
            vec![counter(1, 2, None)],
        );
        sim.inject(Ms(0), Event::Crash { node: NodeId(1) });
        let _ = sim.step();
    }

    #[test]
    #[should_panic(expected = "already crashed")]
    fn a_crashed_node_cannot_crash_again() {
        let _ = crashing(vec![
            (1, Event::Crash { node: NodeId(2) }),
            (2, Event::Crash { node: NodeId(2) }),
        ]);
    }

    #[test]
    #[should_panic(expected = "restarted while running")]
    fn a_running_node_cannot_be_restarted() {
        let _ = crashing(vec![(1, Event::Restart { node: NodeId(2) })]);
    }

    /// Counters 1 and 2 of the first test on a network with `config`,
    /// with `events` injected and the trace on, run to the end.
    fn on_network(
        config: NetworkConfig,
        seed: u64,
        events: Vec<(u64, Event<u32>)>,
    ) -> Sim<Counter> {
        let nodes = vec![counter(1, 2, Some(10)), counter(2, 1, None)];
        let mut sim = Sim::new(Seeds::new(seed), config, nodes);
        sim.set_tracing(true);
        for (at, event) in events {
            sim.inject(Ms(at), event);
        }
        while sim.step().unwrap() {}
        sim
    }

    fn block(from: u32, to: u32) -> Event<u32> {
        Event::Block {
            from: NodeId(from),
            to: NodeId(to),
        }
    }

    fn unblock(from: u32, to: u32) -> Event<u32> {
        Event::Unblock {
            from: NodeId(from),
            to: NodeId(to),
        }
    }

    #[test]
    fn a_message_whose_link_is_blocked_when_it_falls_due_is_dropped() {
        // Blocked after the 0 is sent at 10 ms and before it is due at 15.
        let sim = on_network(NetworkConfig::fixed(Ms(5)), 1, vec![(12, block(1, 2))]);
        assert_eq!(
            lines(&sim),
            [
                "       10 ms  node 1 woken",
                "       10 ms  node 1 -> node 2  sent number 0",
                "       12 ms  link node 1 -> node 2 blocked",
                "       15 ms  node 1 -> node 2  dropped (link blocked) number 0",
            ]
        );
        assert!(sim.node(NodeId(2)).unwrap().seen.is_empty());
        assert!(sim.network().is_blocked(NodeId(1), NodeId(2)));
    }

    #[test]
    fn a_blocked_link_is_one_way() {
        let sim = on_network(NetworkConfig::fixed(Ms(5)), 1, vec![(0, block(2, 1))]);
        // 1 reaches 2, but 2's answer never reaches 1.
        assert_eq!(sim.node(NodeId(2)).unwrap().seen, [(Ms(15), 0)]);
        assert!(sim.node(NodeId(1)).unwrap().seen.is_empty());
        assert_eq!(
            lines(&sim)[0],
            "        0 ms  link node 2 -> node 1 blocked"
        );
        assert_eq!(
            lines(&sim).last().unwrap(),
            "       20 ms  node 2 -> node 1  dropped (link blocked) number 1"
        );
    }

    #[test]
    fn a_link_opened_before_a_message_falls_due_delivers_it() {
        let sim = on_network(
            NetworkConfig::fixed(Ms(5)),
            1,
            vec![(11, block(1, 2)), (14, unblock(1, 2)), (14, unblock(1, 2))],
        );
        assert_eq!(
            sim.node(NodeId(2)).unwrap().seen,
            [(Ms(15), 0), (Ms(25), 2)]
        );
        let lines = lines(&sim);
        assert_eq!(
            lines[2..4],
            [
                "       11 ms  link node 1 -> node 2 blocked",
                "       14 ms  link node 1 -> node 2 unblocked",
            ]
        );
        // Opening an open link changes nothing, and records nothing.
        assert_eq!(lines.iter().filter(|l| l.contains("unblocked")).count(), 1);
    }

    #[test]
    fn a_lost_message_is_traced_and_never_arrives() {
        let config = NetworkConfig {
            loss: Permille::CERTAIN,
            ..NetworkConfig::fixed(Ms(5))
        };
        let sim = on_network(config, 1, Vec::new());
        assert_eq!(
            lines(&sim),
            [
                "       10 ms  node 1 woken",
                "       10 ms  node 1 -> node 2  sent number 0",
                "       10 ms  node 1 -> node 2  dropped (lost) number 0",
            ]
        );
        assert_eq!(sim.now(), Ms(10));
    }

    #[test]
    fn a_duplicated_message_arrives_twice_after_different_delays() {
        let config = NetworkConfig {
            min_delay: Ms(1),
            max_delay: Ms(100),
            duplication: Permille::CERTAIN,
            ..NetworkConfig::calm()
        };
        let sim = on_network(config, 3, Vec::new());
        let two = &sim.node(NodeId(2)).unwrap().seen;
        let zeros: Vec<Ms> = two
            .iter()
            .filter(|(_, n)| *n == 0)
            .map(|(at, _)| *at)
            .collect();
        assert_eq!(zeros.len(), 2, "{two:?}");
        assert_ne!(zeros[0], zeros[1]);
        assert!(zeros.iter().all(|at| (Ms(11)..=Ms(110)).contains(at)));
        assert_eq!(
            lines(&sim)[2],
            "       10 ms  node 1 -> node 2  duplicated number 0"
        );
        // Every number is answered twice, so each one after is seen twice as often.
        assert_eq!(two.iter().filter(|(_, n)| *n == 2).count(), 8);
    }

    #[test]
    fn messages_overtake_each_other_on_a_network_with_spread_delays() {
        // Node 1 is woken at 10 and sends a 0; with duplication, the copies
        // and their answers race, and some arrive out of the order sent.
        let config = NetworkConfig {
            min_delay: Ms(1),
            max_delay: Ms(100),
            duplication: Permille::CERTAIN,
            ..NetworkConfig::calm()
        };
        let overtaken = (0..20).any(|seed| {
            let sim = on_network(config, seed, Vec::new());
            let two = &sim.node(NodeId(2)).unwrap().seen;
            two.windows(2).any(|w| w[0].1 > w[1].1)
        });
        assert!(overtaken);
    }

    #[test]
    fn the_same_seed_gives_the_same_faults() {
        let config = NetworkConfig {
            min_delay: Ms(1),
            max_delay: Ms(50),
            loss: Permille(300),
            duplication: Permille(300),
        };
        let trace = |seed| on_network(config, seed, Vec::new()).trace().to_json();
        assert_eq!(trace(5), trace(5));
        let distinct: std::collections::BTreeSet<String> = (0..10).map(trace).collect();
        assert!(distinct.len() > 5);
    }

    #[test]
    fn the_settings_can_change_part_way() {
        let nodes = vec![counter(1, 2, Some(10)), counter(2, 1, None)];
        let mut sim = Sim::new(Seeds::new(1), NetworkConfig::fixed(Ms(5)), nodes);
        sim.run_until(Ms(15)).unwrap();
        sim.set_network(NetworkConfig::fixed(Ms(50)));
        while sim.step().unwrap() {}
        // The 1, sent at 15 ms, keeps its 5 ms delay; the 2 and 3 take 50.
        assert_eq!(
            sim.node(NodeId(1)).unwrap().seen,
            [(Ms(20), 1), (Ms(120), 3)]
        );
        assert_eq!(sim.network().config(), NetworkConfig::fixed(Ms(50)));
    }

    #[test]
    fn a_heal_restarts_every_crashed_node_opens_every_link_and_calms_the_network() {
        let hosts = vec![restartable(1, 2, Some(10)), restartable(2, 1, None)];
        let lossy = NetworkConfig {
            loss: Permille::CERTAIN,
            ..NetworkConfig::fixed(Ms(5))
        };
        let mut sim = Sim::with_hosts(Seeds::new(1), lossy, hosts);
        sim.set_tracing(true);
        sim.inject(Ms(1), Event::Crash { node: NodeId(2) });
        sim.inject(Ms(2), block(1, 2));
        sim.inject(Ms(3), block(2, 1));
        sim.inject(Ms(20), Event::Heal);
        sim.run_until(Ms(20)).unwrap();
        assert_eq!(
            lines(&sim)[3..],
            [
                "       10 ms  node 1 woken",
                "       10 ms  node 1 -> node 2  sent number 0",
                "       10 ms  node 1 -> node 2  dropped (lost) number 0",
                "       20 ms  healed: every node up, every link open, network calm",
                "       20 ms  node 2 restarted, life 1",
                "       20 ms  link node 1 -> node 2 unblocked",
                "       20 ms  link node 2 -> node 1 unblocked",
            ]
        );
        assert!(sim.is_running(NodeId(2)));
        assert_eq!(sim.network().blocked().count(), 0);
        assert_eq!(sim.network().config(), NetworkConfig::calm());
    }

    #[test]
    fn a_heal_with_nothing_to_mend_only_calms_the_network() {
        let sim = on_network(NetworkConfig::fixed(Ms(5)), 1, vec![(0, Event::Heal)]);
        assert_eq!(
            lines(&sim)[0],
            "        0 ms  healed: every node up, every link open, network calm"
        );
        assert!(
            !lines(&sim)
                .iter()
                .any(|l| l.contains("restarted") || l.contains("unblocked"))
        );
        assert_eq!(sim.network().config(), NetworkConfig::calm());
    }

    #[test]
    fn a_schedule_sets_the_network_and_queues_its_faults() {
        use crate::faults::{Level, Schedule};
        let hosts = vec![restartable(1, 2, Some(10)), restartable(2, 1, None)];
        let mut sim = Sim::with_hosts(Seeds::new(4), NetworkConfig::fixed(Ms(5)), hosts);
        let schedule = Schedule::generate(
            &sim.seeds(),
            Level::Hostile,
            &[NodeId(1), NodeId(2)],
            &[],
            Ms(10_000),
        );
        sim.add_schedule(&schedule);
        assert_eq!(sim.network().config(), Level::Hostile.network());
        assert!(schedule.faults.len() > 3);
        sim.set_tracing(true);
        sim.run_until(Ms(10_000)).unwrap();
        let healed = sim
            .trace()
            .records()
            .iter()
            .position(|r| r.event == TraceEvent::Healed)
            .unwrap();
        assert_eq!(sim.trace().records()[healed].at, Ms(10_000));
        assert!(sim.is_running(NodeId(1)) && sim.is_running(NodeId(2)));
        assert_eq!(sim.network().config(), NetworkConfig::calm());
    }

    #[test]
    #[should_panic(expected = "NW2")]
    fn a_node_has_no_link_to_itself() {
        let mut sim = Sim::new(
            Seeds::new(1),
            NetworkConfig::calm(),
            vec![counter(1, 2, None)],
        );
        sim.inject(Ms(0), block(1, 1));
    }

    #[test]
    #[should_panic(expected = "unknown node")]
    fn a_link_to_a_stranger_cannot_be_blocked() {
        let mut sim = Sim::new(
            Seeds::new(1),
            NetworkConfig::calm(),
            vec![counter(1, 2, None)],
        );
        sim.inject(Ms(0), block(1, 9));
    }

    #[test]
    #[should_panic(expected = "share id")]
    fn two_nodes_cannot_share_an_address() {
        let _ = Sim::new(
            Seeds::new(1),
            NetworkConfig::fixed(Ms(5)),
            vec![counter(1, 2, None), counter(1, 2, None)],
        );
    }

    #[test]
    #[should_panic(expected = "unknown node")]
    fn an_event_for_a_stranger_is_refused() {
        let mut sim = Sim::new(
            Seeds::new(1),
            NetworkConfig::fixed(Ms(5)),
            vec![counter(1, 2, None)],
        );
        sim.inject(Ms(0), Event::Wake { node: NodeId(9) });
    }
}
