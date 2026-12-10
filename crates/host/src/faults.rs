//! Seeded schedules of faults: what goes wrong in a run, and when.
//!
//! A [`Schedule`] is made from a seed and a difficulty [`Level`]: how the
//! network behaves until the heal, and a list of timed [`Fault`]s (crash
//! this replica, restart it, block these links, open them), ending in a
//! [`Fault::Heal`]. The `Sim` adds the whole list to its queue at the start
//! of a run ([`Sim::add_schedule`]). Faults change what the `Sim` and the
//! hosts do, and never reach a node as a message. The web page's fault
//! buttons will inject the same events by hand.
//!
//! After the heal every replica is running, every link is open and the
//! network is calm, and the run goes on for [`Schedule::AFTER_HEAL`]: a known
//! point after which the group ought to make progress, which
//! [`Progress`](crate::checker::Progress) checks at the end of the run
//! ([`Sim::finish`](crate::sim::Sim::finish)). Before it, at the
//! hostile level, the group may make none for long periods. Only safety is
//! tested there, by the checkers, which run throughout.
//!
//! [`Sim::add_schedule`]: crate::sim::Sim::add_schedule

use std::{collections::BTreeSet, fmt, str::FromStr};

use det::{Ms, NodeId, Rng};
use serde::Serialize;

use crate::{
    event::Event,
    network::{NetworkConfig, Permille},
    seeds::{Seeds, Stream},
};

/// How hard a schedule is on the system, in the spirit of the `TigerBeetle`
/// demo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Short delays, nothing lost, and no faults.
    Calm,
    /// Longer delays, some loss and duplication. One replica at a time is
    /// crashed or cut off, so that a majority can always talk to each other
    /// and to the driver.
    Rough,
    /// Delays longer than the election timeout, heavy loss and duplication.
    /// Anything goes: a majority down at once, one-directional partitions,
    /// and faults in quick succession.
    Hostile,
}

impl Level {
    /// Every level, mildest first.
    pub const ALL: [Level; 3] = [Level::Calm, Level::Rough, Level::Hostile];

    /// How the network behaves at this level until the heal.
    #[must_use]
    pub fn network(self) -> NetworkConfig {
        match self {
            Level::Calm => NetworkConfig::calm(),
            Level::Rough => NetworkConfig {
                min_delay: Ms(1),
                max_delay: Ms(50),
                loss: Permille(50),
                duplication: Permille(50),
            },
            // The default election timeout is 150 to 300 ms: a message can
            // take as long as the longest. Any slower and the group hardly
            // ever elects a leader, so that safety is seldom put to the test.
            Level::Hostile => NetworkConfig {
                min_delay: Ms(1),
                max_delay: Ms(300),
                loss: Permille(150),
                duplication: Permille(150),
            },
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Level::Calm => "calm",
            Level::Rough => "rough",
            Level::Hostile => "hostile",
        })
    }
}

impl FromStr for Level {
    type Err = String;

    /// A level by the name it prints as: `calm`, `rough` or `hostile`.
    fn from_str(name: &str) -> Result<Self, String> {
        Level::ALL
            .into_iter()
            .find(|level| level.to_string() == name)
            .ok_or_else(|| format!("{name} is not a level: calm, rough or hostile"))
    }
}

/// One thing that goes wrong, or stops going wrong. Each becomes the
/// [`Event`] of the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "fault", rename_all = "snake_case")]
pub enum Fault {
    /// Crash a running replica.
    Crash {
        /// The replica to crash.
        node: NodeId,
    },
    /// Restart a crashed replica.
    Restart {
        /// The replica to restart.
        node: NodeId,
    },
    /// Block the link from one node to another.
    Block {
        /// The sending end.
        from: NodeId,
        /// The receiving end.
        to: NodeId,
    },
    /// Open a blocked link again.
    Unblock {
        /// The sending end.
        from: NodeId,
        /// The receiving end.
        to: NodeId,
    },
    /// End every fault: restart every crashed replica, open every link and
    /// make the network calm.
    Heal,
}

impl<M> From<Fault> for Event<M> {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::Crash { node } => Event::Crash { node },
            Fault::Restart { node } => Event::Restart { node },
            Fault::Block { from, to } => Event::Block { from, to },
            Fault::Unblock { from, to } => Event::Unblock { from, to },
            Fault::Heal => Event::Heal,
        }
    }
}

/// The faults of one run: how the network behaves until the heal, and what
/// goes wrong when, ending in a [`Fault::Heal`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Schedule {
    /// The level it was made for.
    pub level: Level,
    /// How the network behaves from the start of the run until the heal.
    pub network: NetworkConfig,
    /// Every fault, in time order. The last is the heal, at `heal_at`, and
    /// every other is earlier.
    pub faults: Vec<(Ms, Fault)>,
    /// When the heal happens.
    pub heal_at: Ms,
}

impl Schedule {
    /// How long a run goes on after the heal: time enough, on a calm
    /// network with every replica up, to elect a leader and finish a short
    /// scenario.
    pub const AFTER_HEAL: Ms = Ms(30_000);

    /// The schedule for a run of `replicas` and `clients` (such as the
    /// scenario driver) from `seeds`, at `level`, healing at `heal_at`. Its
    /// numbers come from the faults' own generator, so the same seeds, level,
    /// nodes and heal time always give the same schedule, and asking for one
    /// changes nothing else in the run.
    ///
    /// Only replicas crash. Every link can be blocked at the hostile level,
    /// clients' included. A schedule never crashes a crashed replica or
    /// restarts a running one (FS1).
    ///
    /// # Panics
    /// If `replicas` is empty, or a node is named twice.
    #[must_use]
    pub fn generate(
        seeds: &Seeds,
        level: Level,
        replicas: &[NodeId],
        clients: &[NodeId],
        heal_at: Ms,
    ) -> Self {
        assert!(!replicas.is_empty(), "Schedule: no replicas");
        let mut nodes: Vec<NodeId> = replicas.iter().chain(clients).copied().collect();
        nodes.sort_unstable();
        nodes.dedup();
        assert_eq!(
            nodes.len(),
            replicas.len() + clients.len(),
            "Schedule: a node named twice"
        );
        let mut maker = Maker {
            rng: seeds.rng(Stream::Faults),
            replicas: replicas.to_vec(),
            nodes,
            crashed: BTreeSet::new(),
            blocked: BTreeSet::new(),
            faults: Vec::new(),
        };
        match level {
            Level::Calm => {}
            Level::Rough => maker.rough(heal_at),
            Level::Hostile => maker.hostile(heal_at),
        }
        let mut faults = maker.faults;
        if let Some(&(last, fault)) = faults.last() {
            assert!(
                last < heal_at,
                "FS1: {fault:?} at {last} ms, not before the heal at {heal_at} ms"
            );
        }
        faults.push((heal_at, Fault::Heal));
        Self {
            level,
            network: level.network(),
            faults,
            heal_at,
        }
    }

    /// When a run of this schedule ends: [`Schedule::AFTER_HEAL`] after the
    /// heal.
    #[must_use]
    pub fn end(&self) -> Ms {
        self.heal_at + Self::AFTER_HEAL
    }
}

/// Builds the faults of one schedule, keeping track of which replicas are
/// crashed and which links blocked, so that every fault it adds makes sense
/// at its time.
struct Maker {
    /// The faults' generator.
    rng: Rng,
    /// The replicas, which may crash, in the order given.
    replicas: Vec<NodeId>,
    /// Every node, replicas and clients, in `NodeId` order.
    nodes: Vec<NodeId>,
    /// Replicas crashed at the time of the last fault added.
    crashed: BTreeSet<NodeId>,
    /// Links blocked at the time of the last fault added.
    blocked: BTreeSet<(NodeId, NodeId)>,
    /// The faults so far, in time order.
    faults: Vec<(Ms, Fault)>,
}

/// What a replica suffers in one episode of the rough level.
#[derive(Clone, Copy)]
enum Episode {
    /// It is crashed.
    Crashed,
    /// Its links are blocked: what it sends, what it hears, or both.
    CutOff {
        /// Whether what it sends is blocked.
        sending: bool,
        /// Whether what it hears is blocked.
        hearing: bool,
    },
}

impl Maker {
    /// A number in `low..=high`.
    fn between(&mut self, low: u64, high: u64) -> u64 {
        low + self.rng.below(high - low + 1)
    }

    /// One of `items`, chosen evenly.
    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        let len = u64::try_from(items.len()).expect("a short list");
        let i = usize::try_from(self.rng.below(len)).expect("below the length");
        items[i]
    }

    /// Add `fault` at `at`, keeping track of what it changes.
    ///
    /// # Panics
    /// If it crashes a crashed replica, restarts a running one, blocks a
    /// blocked link or opens an open one (FS1), or goes back in time.
    fn add(&mut self, at: Ms, fault: Fault) {
        if let Some(&(last, _)) = self.faults.last() {
            assert!(at >= last, "FS1: a fault at {at} ms after one at {last} ms");
        }
        let changed = match fault {
            Fault::Crash { node } => self.crashed.insert(node),
            Fault::Restart { node } => self.crashed.remove(&node),
            Fault::Block { from, to } => self.blocked.insert((from, to)),
            Fault::Unblock { from, to } => self.blocked.remove(&(from, to)),
            Fault::Heal => unreachable!("the heal is added last, by generate"),
        };
        assert!(changed, "FS1: {fault:?} at {at} ms changes nothing");
        self.faults.push((at, fault));
    }

    /// The links between `node` and every other node: what it sends, what
    /// it hears, or both.
    fn links_of(&self, node: NodeId, sending: bool, hearing: bool) -> Vec<(NodeId, NodeId)> {
        let mut links = Vec::new();
        for &other in self.nodes.iter().filter(|&&n| n != node) {
            if sending {
                links.push((node, other));
            }
            if hearing {
                links.push((other, node));
            }
        }
        links
    }

    /// The rough level: quiet spells, each followed by an episode in which
    /// one replica is crashed or cut off for a while, then restored. Never
    /// more than one at a time, and none at all in a group of fewer than
    /// three, where one replica down would leave no majority.
    fn rough(&mut self, heal_at: Ms) {
        if self.replicas.len() < 3 {
            return;
        }
        let mut t = 0;
        loop {
            t += self.between(200, 2_000);
            if t >= heal_at.0 {
                return;
            }
            assert!(
                self.crashed.is_empty() && self.blocked.is_empty(),
                "FS1: a rough episode starts at {t} ms while {:?} are crashed and {:?} blocked",
                self.crashed,
                self.blocked
            );
            let replica = self.pick(&self.replicas.clone());
            let episode = self.pick(&[
                Episode::Crashed,
                Episode::CutOff {
                    sending: true,
                    hearing: true,
                },
                Episode::CutOff {
                    sending: true,
                    hearing: false,
                },
                Episode::CutOff {
                    sending: false,
                    hearing: true,
                },
            ]);
            let lasts = self.between(300, 4_000);
            let start = Ms(t);
            match episode {
                Episode::Crashed => self.add(start, Fault::Crash { node: replica }),
                Episode::CutOff { sending, hearing } => {
                    for (from, to) in self.links_of(replica, sending, hearing) {
                        self.add(start, Fault::Block { from, to });
                    }
                }
            }
            t += lasts;
            if t >= heal_at.0 {
                // The heal ends it.
                return;
            }
            let end = Ms(t);
            match episode {
                Episode::Crashed => self.add(end, Fault::Restart { node: replica }),
                Episode::CutOff { sending, hearing } => {
                    for (from, to) in self.links_of(replica, sending, hearing) {
                        self.add(end, Fault::Unblock { from, to });
                    }
                }
            }
        }
    }

    /// The hostile level: one fault after another, chosen at random from
    /// whatever makes sense at the time, often in quick succession.
    fn hostile(&mut self, heal_at: Ms) {
        let mut t = 0;
        loop {
            // A third of faults follow the one before within 50 ms, and one
            // in six after a lull of seconds, in which whatever the faults
            // so far left standing may make progress.
            t += match self.rng.below(6) {
                0 | 1 => self.between(0, 50),
                2 => self.between(2_000, 6_000),
                _ => self.between(50, 1_500),
            };
            if t >= heal_at.0 {
                return;
            }
            self.one_hostile_fault(Ms(t));
        }
    }

    /// Add one fault of the hostile level at `at`: crash or restart a
    /// replica, block or open one link, split the nodes in two one way or
    /// both, or open every link.
    fn one_hostile_fault(&mut self, at: Ms) {
        let running: Vec<NodeId> = self
            .replicas
            .iter()
            .copied()
            .filter(|n| !self.crashed.contains(n))
            .collect();
        let crashed: Vec<NodeId> = self.crashed.iter().copied().collect();
        let blocked: Vec<(NodeId, NodeId)> = self.blocked.iter().copied().collect();
        let open: Vec<(NodeId, NodeId)> = self
            .nodes
            .iter()
            .flat_map(|&from| self.nodes.iter().map(move |&to| (from, to)))
            .filter(|&(from, to)| from != to && !self.blocked.contains(&(from, to)))
            .collect();
        let mut choices = vec![Choice::Partition];
        for (choice, possible) in [
            (Choice::Crash, !running.is_empty()),
            (Choice::Restart, !crashed.is_empty()),
            (Choice::Block, !open.is_empty()),
            (Choice::Unblock, !blocked.is_empty()),
            (Choice::OpenAll, !blocked.is_empty()),
        ] {
            if possible {
                choices.push(choice);
            }
        }
        match self.pick(&choices) {
            Choice::Crash => {
                let node = self.pick(&running);
                self.add(at, Fault::Crash { node });
            }
            Choice::Restart => {
                let node = self.pick(&crashed);
                self.add(at, Fault::Restart { node });
            }
            Choice::Block => {
                let (from, to) = self.pick(&open);
                self.add(at, Fault::Block { from, to });
            }
            Choice::Unblock => {
                let (from, to) = self.pick(&blocked);
                self.add(at, Fault::Unblock { from, to });
            }
            Choice::OpenAll => {
                for (from, to) in blocked {
                    self.add(at, Fault::Unblock { from, to });
                }
            }
            Choice::Partition => self.partition(at),
        }
    }

    /// Split the nodes at random into two sides, each with at least one,
    /// and block every open link from one side to the other, and with an
    /// even chance the other way too.
    fn partition(&mut self, at: Ms) {
        let count = self.nodes.len();
        assert!(count < 64, "Schedule: too many nodes to split");
        if count < 2 {
            return;
        }
        // A side is a set of bits over the nodes, neither none nor all.
        let all = (1_u64 << count) - 1;
        let side = self.between(1, all - 1);
        let both_ways = self.rng.below(2) == 0;
        let nodes = self.nodes.clone();
        let in_side = |i: usize| side & (1 << i) != 0;
        for (i, &from) in nodes.iter().enumerate() {
            for (j, &to) in nodes.iter().enumerate() {
                let across = in_side(i) && !in_side(j);
                let back = both_ways && !in_side(i) && in_side(j);
                if (across || back) && !self.blocked.contains(&(from, to)) {
                    self.add(at, Fault::Block { from, to });
                }
            }
        }
    }
}

/// The kinds of fault the hostile level chooses between.
#[derive(Clone, Copy)]
enum Choice {
    /// Crash a running replica.
    Crash,
    /// Restart a crashed replica.
    Restart,
    /// Block one open link.
    Block,
    /// Open one blocked link.
    Unblock,
    /// Split the nodes in two.
    Partition,
    /// Open every blocked link.
    OpenAll,
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRIVER: NodeId = NodeId(0);
    const HEAL: Ms = Ms(60_000);

    fn replicas(count: u32) -> Vec<NodeId> {
        (1..=count).map(NodeId).collect()
    }

    fn schedule(seed: u64, level: Level, count: u32) -> Schedule {
        Schedule::generate(&Seeds::new(seed), level, &replicas(count), &[DRIVER], HEAL)
    }

    #[test]
    fn a_level_is_read_by_the_name_it_prints_as() {
        for level in Level::ALL {
            assert_eq!(level.to_string().parse(), Ok(level));
        }
        assert_eq!(
            "Hostile".parse::<Level>(),
            Err("Hostile is not a level: calm, rough or hostile".to_owned())
        );
    }

    /// What is down at each moment of a schedule, worked out again from
    /// its faults alone.
    #[derive(Default)]
    struct Replay {
        crashed: BTreeSet<NodeId>,
        blocked: BTreeSet<(NodeId, NodeId)>,
    }

    impl Replay {
        /// Apply one fault, failing if it makes no sense at its time.
        fn apply(&mut self, fault: Fault) {
            let changed = match fault {
                Fault::Crash { node } => node != DRIVER && self.crashed.insert(node),
                Fault::Restart { node } => self.crashed.remove(&node),
                Fault::Block { from, to } => from != to && self.blocked.insert((from, to)),
                Fault::Unblock { from, to } => self.blocked.remove(&(from, to)),
                Fault::Heal => {
                    self.crashed.clear();
                    self.blocked.clear();
                    true
                }
            };
            assert!(changed, "{fault:?} makes no sense here");
        }

        /// How many replicas are crashed or cut off, if every blocked link
        /// has one replica at one end or the other (the one cut off), or
        /// `None` if the blocked links cut off more than one.
        fn troubled(&self) -> Option<usize> {
            let mut links = self.blocked.iter();
            let Some(&(from, to)) = links.next() else {
                return Some(self.crashed.len());
            };
            [from, to]
                .into_iter()
                .filter(|&n| n != DRIVER)
                .find(|&n| self.blocked.iter().all(|&(a, b)| a == n || b == n))?;
            Some(self.crashed.len() + 1)
        }
    }

    /// Play `schedule`, calling `look` after the last fault at each time.
    fn replay(schedule: &Schedule, mut look: impl FnMut(Ms, &Replay)) {
        let mut state = Replay::default();
        let faults = &schedule.faults;
        for (i, &(at, fault)) in faults.iter().enumerate() {
            state.apply(fault);
            if faults.get(i + 1).is_none_or(|&(next, _)| next > at) {
                look(at, &state);
            }
        }
    }

    #[test]
    fn a_seed_and_a_level_always_give_the_same_schedule() {
        for level in Level::ALL {
            assert_eq!(schedule(3, level, 3), schedule(3, level, 3), "{level}");
        }
        assert_ne!(schedule(3, Level::Rough, 3), schedule(4, Level::Rough, 3));
        assert_ne!(
            schedule(3, Level::Hostile, 3),
            schedule(4, Level::Hostile, 3)
        );
        assert_ne!(schedule(3, Level::Rough, 3), schedule(3, Level::Hostile, 3));
    }

    #[test]
    fn a_calm_schedule_only_heals() {
        let calm = schedule(1, Level::Calm, 3);
        assert_eq!(calm.faults, [(HEAL, Fault::Heal)]);
        assert_eq!(calm.network, NetworkConfig::calm());
        assert_eq!(calm.end(), HEAL + Schedule::AFTER_HEAL);
    }

    #[test]
    fn every_schedule_makes_sense_and_ends_in_its_heal() {
        for seed in 0..50 {
            for level in Level::ALL {
                for count in [1, 3, 5] {
                    let schedule = schedule(seed, level, count);
                    assert_eq!(schedule.network, level.network());
                    let (&(last, heal), rest) = schedule.faults.split_last().unwrap();
                    assert_eq!((last, heal), (HEAL, Fault::Heal));
                    assert!(rest.iter().all(|&(at, _)| at < HEAL));
                    assert!(schedule.faults.windows(2).all(|w| w[0].0 <= w[1].0));
                    replay(&schedule, |_, _| {});
                }
            }
        }
    }

    #[test]
    fn a_rough_schedule_troubles_one_replica_at_a_time() {
        let mut crashes = 0;
        let mut one_way = 0;
        for seed in 0..50 {
            for count in [3, 5] {
                let schedule = schedule(seed, Level::Rough, count);
                assert!(schedule.faults.len() > 10, "seed {seed}");
                replay(&schedule, |at, state| {
                    let troubled = state.troubled();
                    assert!(troubled <= Some(1), "seed {seed}, {at} ms: {troubled:?}");
                    assert!(troubled.is_some(), "seed {seed}, {at} ms");
                    let one_way_now = state
                        .blocked
                        .iter()
                        .any(|&(from, to)| !state.blocked.contains(&(to, from)));
                    one_way += usize::from(one_way_now);
                });
                crashes += schedule
                    .faults
                    .iter()
                    .filter(|(_, f)| matches!(f, Fault::Crash { .. }))
                    .count();
            }
        }
        assert!(crashes > 50 && one_way > 50, "{crashes} crashes, {one_way}");
    }

    #[test]
    fn a_rough_schedule_leaves_a_group_too_small_for_a_majority_alone() {
        for count in [1, 2] {
            let rough = schedule(1, Level::Rough, count);
            assert_eq!(rough.faults, [(HEAL, Fault::Heal)]);
        }
    }

    #[test]
    fn a_hostile_schedule_does_anything() {
        let (mut majority_down, mut one_way, mut quick, mut driver_cut) = (0, 0, 0, 0);
        for seed in 0..20 {
            let schedule = schedule(seed, Level::Hostile, 3);
            replay(&schedule, |_, state| {
                majority_down += usize::from(state.crashed.len() >= 2);
                one_way += usize::from(
                    state
                        .blocked
                        .iter()
                        .any(|&(from, to)| !state.blocked.contains(&(to, from))),
                );
                driver_cut += usize::from(
                    state
                        .blocked
                        .iter()
                        .any(|&(from, to)| from == DRIVER || to == DRIVER),
                );
            });
            quick += schedule
                .faults
                .windows(2)
                .filter(|w| w[1].0.0 - w[0].0.0 <= 50 && w[1].0 != w[0].0)
                .count();
        }
        assert!(majority_down > 10, "{majority_down}");
        assert!(one_way > 10, "{one_way}");
        assert!(quick > 10, "{quick}");
        assert!(driver_cut > 10, "{driver_cut}");
    }

    #[test]
    fn the_hostile_network_is_slower_than_an_election() {
        let timeout = det::Config::default().base_election_timeout;
        // As long as the longest election timeout a member can draw.
        assert!(Level::Hostile.network().max_delay >= timeout + timeout);
        assert!(Level::Rough.network().loss > Permille(0));
        assert_eq!(Level::Calm.network().loss, Permille(0));
    }

    #[test]
    fn faults_become_the_events_of_the_same_name() {
        let (one, two) = (NodeId(1), NodeId(2));
        let event = |fault: Fault| format!("{:?}", Event::<()>::from(fault));
        assert_eq!(
            event(Fault::Crash { node: one }),
            "Crash { node: NodeId(1) }"
        );
        assert_eq!(
            event(Fault::Restart { node: one }),
            "Restart { node: NodeId(1) }"
        );
        assert_eq!(
            event(Fault::Block { from: one, to: two }),
            "Block { from: NodeId(1), to: NodeId(2) }"
        );
        assert_eq!(
            event(Fault::Unblock { from: one, to: two }),
            "Unblock { from: NodeId(1), to: NodeId(2) }"
        );
        assert_eq!(event(Fault::Heal), "Heal");
    }
}
