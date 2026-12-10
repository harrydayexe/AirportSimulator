//! [`Sim`]: the simulated network and clock that every [`SimHost`] shares.

use std::collections::BTreeMap;

use det::{Index, Ms, NodeId};
use node::{Effect, Input};

use crate::{
    checker::{Checker, Failure, Violation},
    clock::Clock,
    event::Event,
    host::SimHost,
    observe::Observe,
    queue::EventQueue,
    seeds::Seeds,
    trace::{Fingerprint, Trace, TraceEvent},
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
/// read-only. The first rule broken stops the run with a [`Failure`] naming
/// the seed, the simulated time and the rule.
pub struct Sim<N: Observe> {
    /// The one simulated time.
    clock: Clock,
    /// The host of every running node, by the node's address.
    hosts: BTreeMap<NodeId, SimHost<N>>,
    /// Everything that is going to happen, in order.
    queue: EventQueue<Event<N::Message>>,
    /// The source of randomness for this run.
    seeds: Seeds,
    /// The perfect network's fixed delay.
    delay: Ms,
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
    /// `Wake` at its node's `next_wake`. The caller builds the nodes, giving
    /// each its own generator from `seeds.rng(Stream::Node { id, life: 0 })`.
    ///
    /// # Panics
    /// If two nodes share an id (H1).
    #[must_use]
    pub fn new(seeds: Seeds, delay: Ms, nodes: Vec<N>) -> Self {
        let mut sim = Self {
            clock: Clock::default(),
            hosts: BTreeMap::new(),
            queue: EventQueue::new(),
            seeds,
            delay,
            views: None,
            trace: Trace::default(),
            checkers: Vec::new(),
            failure: None,
        };
        for node in nodes {
            let host = SimHost::new(node);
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

    /// Start or stop recording the trace. Records made so far are kept. On
    /// starting, each node's present view is taken as the one later views
    /// are compared with.
    pub fn set_tracing(&mut self, on: bool) {
        self.views = on.then(|| {
            self.hosts
                .iter()
                .map(|(&id, host)| (id, host.node().view()))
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

    /// Run every checker on the run as it is now, stopping the run at the
    /// first that fails.
    fn run_checkers(&mut self) -> Result<(), Failure> {
        // Taken out so that each can be handed the whole `Sim` read-only.
        let mut checkers = std::mem::take(&mut self.checkers);
        let result = checkers
            .iter_mut()
            .try_for_each(|checker| checker.check(self));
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
                self.record(TraceEvent::Woken { node });
                self.step_host(node, Input::Wake);
            }
            Event::Deliver { from, to, message } => {
                if self.is_tracing() {
                    let message = N::describe(&message);
                    let to_client = self.node(to).is_some_and(Observe::is_client);
                    self.record(if to_client {
                        TraceEvent::Received { from, to, message }
                    } else {
                        TraceEvent::Delivered { from, to, message }
                    });
                }
                self.step_host(to, Input::Message { from, message });
            }
        }
        true
    }

    /// Add an event to the queue.
    ///
    /// # Panics
    /// If `at` is earlier than `now`, or the event's target is not a node of
    /// this run (H3).
    pub fn inject(&mut self, at: Ms, event: Event<N::Message>) {
        let now = self.clock.now();
        assert!(at >= now, "Sim: event injected at {at} ms, before {now} ms");
        let target = event.target();
        assert!(
            self.hosts.contains_key(&target),
            "Sim: event injected for unknown node {target}"
        );
        self.queue.push(at, event);
    }

    /// One node, if it is running. For checkers and the web view.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&N> {
        self.hosts.get(&id).map(SimHost::node)
    }

    /// Every running node, in `NodeId` order. For checkers and the web view.
    pub fn nodes(&self) -> impl Iterator<Item = &N> {
        self.hosts.values().map(SimHost::node)
    }

    /// Hand one input to a node's host and put what it sends on the network.
    fn step_host(&mut self, id: NodeId, input: Input<N::Message>) {
        let now = self.clock.now();
        // Crashed (from C3 on): drop the input.
        let Some(host) = self.hosts.get_mut(&id) else {
            return;
        };
        let applied = host.node().applied();
        let from_client = host.node().is_client();
        let effects = host.step(now, input);
        self.record_applied(id, applied);
        self.record_view(id);
        for effect in effects {
            match effect {
                Effect::Send { to, message } => {
                    // H4. Once nodes can crash (C3) this must become "a node
                    // this run was built with", running or not.
                    assert!(
                        to != id && self.hosts.contains_key(&to),
                        "Sim: node {id} sent to {to}, which is itself or unknown"
                    );
                    if self.is_tracing() {
                        let description = N::describe(&message);
                        self.record(if from_client {
                            TraceEvent::Requested {
                                from: id,
                                to,
                                message: description,
                            }
                        } else {
                            TraceEvent::Sent {
                                from: id,
                                to,
                                message: description,
                            }
                        });
                    }
                    self.queue.push(
                        now + self.delay,
                        Event::Deliver {
                            from: id,
                            to,
                            message,
                        },
                    );
                }
            }
        }
        self.reschedule_wake(id);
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
        let Some(host) = self.hosts.get(&id) else {
            return;
        };
        let node = host.node();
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
        let (Some(views), Some(host)) = (&mut self.views, self.hosts.get(&id)) else {
            return;
        };
        let view = host.node().view();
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

    /// Wakes once at `wake_at` to send a 0 to `peer`, and answers every
    /// number below `limit` with the next one.
    struct Counter {
        id: NodeId,
        peer: NodeId,
        wake_at: Option<Ms>,
        limit: u32,
        seen: Vec<(Ms, u32)>,
    }

    impl Node for Counter {
        type Message = u32;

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
        }
    }

    #[test]
    fn two_nodes_pass_a_message_back_and_forth() {
        let nodes = vec![counter(1, 2, Some(10)), counter(2, 1, None)];
        let mut sim = Sim::new(Seeds::new(1), Ms(5), nodes);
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
        let mut sim = Sim::new(Seeds::new(1), Ms(5), nodes);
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
            let mut sim = Sim::new(Seeds::new(1), Ms(5), nodes);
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
        let mut sim = Sim::new(Seeds::new(1), Ms(5), nodes);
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
        let mut sim = Sim::new(Seeds::new(77), Ms(5), nodes);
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
        assert_eq!(sim.step(), Err(expected));
        assert_eq!((sim.now(), sim.next_event_at()), (Ms(25), Some(Ms(30))));
        assert_eq!(calls.get(), 4);
    }

    #[test]
    #[should_panic(expected = "share id")]
    fn two_nodes_cannot_share_an_address() {
        let _ = Sim::new(
            Seeds::new(1),
            Ms(5),
            vec![counter(1, 2, None), counter(1, 2, None)],
        );
    }

    #[test]
    #[should_panic(expected = "unknown node")]
    fn an_event_for_a_stranger_is_refused() {
        let mut sim = Sim::new(Seeds::new(1), Ms(5), vec![counter(1, 2, None)]);
        sim.inject(Ms(0), Event::Wake { node: NodeId(9) });
    }
}
