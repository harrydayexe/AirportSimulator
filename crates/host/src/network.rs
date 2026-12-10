//! The fake network of a simulated run: how long each message takes, which
//! are lost or repeated, and which links are blocked.
//!
//! The network belongs to the [`Sim`], not to any host. It decides by
//! address only: it never looks at what kind of node is at either end of a
//! link, nor inside a message.
//!
//! [`Sim`]: crate::sim::Sim

use std::{collections::BTreeSet, fmt};

use det::{Ms, NodeId, Rng};
use serde::Serialize;

/// A chance out of a thousand: `Permille(0)` never happens and
/// `Permille(1_000)` always does. Probabilities are integers so that a run
/// never touches floating point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct Permille(pub u16);

impl Permille {
    /// The most a chance can be: certain.
    pub const CERTAIN: Permille = Permille(1_000);

    /// Whether the event happens this time, drawn from `rng`. Draws nothing
    /// when the chance is 0, so a network that never loses a message takes
    /// no numbers for it.
    ///
    /// # Panics
    /// If the chance is above a thousand (NW1).
    pub fn happens(self, rng: &mut Rng) -> bool {
        assert!(self <= Self::CERTAIN, "NW1: a chance of {self} out of 1000");
        self.0 > 0 && rng.below(1_000) < u64::from(self.0)
    }
}

impl fmt::Display for Permille {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}\u{2030}", self.0)
    }
}

/// How the network behaves for every message: its delay, and how likely it
/// is to be lost or repeated. Which links are blocked is kept apart, in the
/// [`Network`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct NetworkConfig {
    /// The shortest time a message takes from sender to receiver.
    pub min_delay: Ms,
    /// The longest. Each message takes a time drawn evenly from
    /// `min_delay..=max_delay`, so messages on one link can overtake each
    /// other.
    pub max_delay: Ms,
    /// The chance that a message is lost on its way.
    pub loss: Permille,
    /// The chance that a message that is not lost arrives a second time,
    /// after a delay drawn again.
    pub duplication: Permille,
}

impl NetworkConfig {
    /// A perfect network: every message arrives exactly once, `delay` after
    /// it was sent.
    #[must_use]
    pub fn fixed(delay: Ms) -> Self {
        Self {
            min_delay: delay,
            max_delay: delay,
            loss: Permille(0),
            duplication: Permille(0),
        }
    }

    /// A calm network: short delays, between 1 and 10 ms, and nothing lost
    /// or repeated. What every fault schedule's heal returns the network to.
    #[must_use]
    pub fn calm() -> Self {
        Self {
            min_delay: Ms(1),
            max_delay: Ms(10),
            loss: Permille(0),
            duplication: Permille(0),
        }
    }

    /// Checks the settings can work at all. They come from code, not from a
    /// user, so a bad value is a bug.
    ///
    /// # Panics
    /// If `min_delay` is above `max_delay`, or a chance is above a thousand
    /// (NW1). A delay of 0 is allowed: the message is then handled after
    /// everything already due at the same time.
    pub fn assert_valid(&self) {
        assert!(
            self.min_delay <= self.max_delay,
            "NW1: min_delay {} ms is above max_delay {} ms",
            self.min_delay,
            self.max_delay
        );
        assert!(
            self.loss <= Permille::CERTAIN && self.duplication <= Permille::CERTAIN,
            "NW1: a chance above 1000 in {self:?}"
        );
    }
}

/// What the network does with one message as it is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// The message is lost and never arrives.
    Lost,
    /// It arrives once, after this delay.
    Once(Ms),
    /// It arrives twice, after each of these delays.
    Twice(Ms, Ms),
}

/// The network of one run: its settings, the links blocked now, and the
/// generator all its decisions come from.
#[derive(Clone, Debug)]
pub struct Network {
    /// How every message is treated.
    config: NetworkConfig,
    /// Links blocked now, as (sender, receiver). One-directional: blocking
    /// `(a, b)` leaves `(b, a)` open.
    blocked: BTreeSet<(NodeId, NodeId)>,
    /// The source of every delay, loss and repeat (`Stream::Network`).
    rng: Rng,
}

impl Network {
    /// A network with these settings and no link blocked.
    ///
    /// # Panics
    /// If the settings are not valid (NW1).
    #[must_use]
    pub fn new(config: NetworkConfig, rng: Rng) -> Self {
        config.assert_valid();
        Self {
            config,
            blocked: BTreeSet::new(),
            rng,
        }
    }

    /// The settings in force.
    #[must_use]
    pub fn config(&self) -> NetworkConfig {
        self.config
    }

    /// Change the settings from now on. Messages already on their way keep
    /// the delays they were given. Blocked links stay blocked.
    ///
    /// # Panics
    /// If the settings are not valid (NW1).
    pub fn set_config(&mut self, config: NetworkConfig) {
        config.assert_valid();
        self.config = config;
    }

    /// Decide what happens to a message as it is sent: lost, or delivered
    /// once or twice, and after what delay. Whether its link is blocked is
    /// decided later, when it falls due ([`Network::is_blocked`]).
    pub fn send(&mut self) -> Fate {
        if self.config.loss.happens(&mut self.rng) {
            return Fate::Lost;
        }
        let first = self.delay();
        if self.config.duplication.happens(&mut self.rng) {
            let second = self.delay();
            return Fate::Twice(first, second);
        }
        Fate::Once(first)
    }

    /// A delay drawn evenly from the settings' range. Draws nothing when the
    /// range is a single value.
    fn delay(&mut self) -> Ms {
        let NetworkConfig {
            min_delay: Ms(min),
            max_delay: Ms(max),
            ..
        } = self.config;
        let spread = max - min;
        if spread == 0 {
            return Ms(min);
        }
        Ms(min + self.rng.below(spread + 1))
    }

    /// Whether messages from `from` to `to` are dropped now.
    #[must_use]
    pub fn is_blocked(&self, from: NodeId, to: NodeId) -> bool {
        self.blocked.contains(&(from, to))
    }

    /// Every link blocked now, as (sender, receiver), in order.
    pub fn blocked(&self) -> impl Iterator<Item = (NodeId, NodeId)> + '_ {
        self.blocked.iter().copied()
    }

    /// Block the link from `from` to `to`, leaving the other direction as it
    /// is. Returns whether it was open until now.
    ///
    /// # Panics
    /// If `from` and `to` are the same node (NW2): a node never sends to
    /// itself, so there is no such link.
    pub fn block(&mut self, from: NodeId, to: NodeId) -> bool {
        assert_ne!(from, to, "NW2: no link from node {from} to itself");
        self.blocked.insert((from, to))
    }

    /// Open the link from `from` to `to` again. Returns whether it was
    /// blocked until now.
    pub fn unblock(&mut self, from: NodeId, to: NodeId) -> bool {
        self.blocked.remove(&(from, to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(config: NetworkConfig, seed: u64) -> Network {
        Network::new(config, Rng::new(seed))
    }

    fn rough() -> NetworkConfig {
        NetworkConfig {
            min_delay: Ms(10),
            max_delay: Ms(40),
            loss: Permille(100),
            duplication: Permille(200),
        }
    }

    /// Fates of `count` messages sent on `config` from `seed`.
    fn fates(config: NetworkConfig, seed: u64, count: usize) -> Vec<Fate> {
        let mut network = network(config, seed);
        (0..count).map(|_| network.send()).collect()
    }

    #[test]
    fn a_fixed_network_delivers_everything_once_after_its_delay() {
        let all = fates(NetworkConfig::fixed(Ms(5)), 1, 100);
        assert!(all.iter().all(|&fate| fate == Fate::Once(Ms(5))));
    }

    #[test]
    fn a_fixed_network_draws_no_numbers() {
        let mut net = network(NetworkConfig::fixed(Ms(5)), 3);
        let _ = net.send();
        assert_eq!(net.rng, Rng::new(3));
    }

    #[test]
    fn delays_fall_between_the_least_and_the_most_and_reach_both() {
        let config = NetworkConfig {
            min_delay: Ms(3),
            max_delay: Ms(7),
            ..NetworkConfig::fixed(Ms(0))
        };
        let delays: BTreeSet<Ms> = fates(config, 2, 1_000)
            .into_iter()
            .map(|fate| match fate {
                Fate::Once(delay) => delay,
                other => panic!("nothing is lost or repeated: {other:?}"),
            })
            .collect();
        assert_eq!(delays, (3..=7).map(Ms).collect());
    }

    #[test]
    fn loss_and_duplication_happen_about_as_often_as_set() {
        let all = fates(rough(), 4, 10_000);
        let lost = all.iter().filter(|f| **f == Fate::Lost).count();
        let twice = all.iter().filter(|f| matches!(f, Fate::Twice(..))).count();
        // 10% lost; 20% of the other 90% repeated: 1,800.
        assert!((850..1_150).contains(&lost), "{lost} lost");
        assert!((1_600..2_000).contains(&twice), "{twice} repeated");
        for fate in all {
            let in_range = |d: Ms| (Ms(10)..=Ms(40)).contains(&d);
            match fate {
                Fate::Lost => {}
                Fate::Once(d) => assert!(in_range(d)),
                Fate::Twice(a, b) => assert!(in_range(a) && in_range(b)),
            }
        }
    }

    #[test]
    fn a_repeat_draws_its_own_delay() {
        let all = fates(rough(), 5, 2_000);
        assert!(all.iter().any(|f| matches!(f, Fate::Twice(a, b) if a != b)));
    }

    #[test]
    fn certain_loss_loses_everything_and_certain_duplication_repeats_everything() {
        let lossy = NetworkConfig {
            loss: Permille::CERTAIN,
            ..rough()
        };
        assert!(fates(lossy, 6, 500).iter().all(|f| *f == Fate::Lost));
        let doubled = NetworkConfig {
            loss: Permille(0),
            duplication: Permille::CERTAIN,
            ..rough()
        };
        assert!(
            fates(doubled, 6, 500)
                .iter()
                .all(|f| matches!(f, Fate::Twice(..)))
        );
    }

    #[test]
    fn the_same_seed_gives_the_same_fates() {
        assert_eq!(fates(rough(), 7, 500), fates(rough(), 7, 500));
        assert_ne!(fates(rough(), 7, 500), fates(rough(), 8, 500));
    }

    #[test]
    fn links_are_blocked_one_way_at_a_time() {
        let (a, b) = (NodeId(1), NodeId(2));
        let mut net = network(NetworkConfig::calm(), 1);
        assert!(!net.is_blocked(a, b) && !net.is_blocked(b, a));
        assert!(net.block(a, b));
        assert!(!net.block(a, b), "already blocked");
        assert!(net.is_blocked(a, b) && !net.is_blocked(b, a));
        assert_eq!(net.blocked().collect::<Vec<_>>(), [(a, b)]);
        assert!(net.unblock(a, b));
        assert!(!net.unblock(a, b), "already open");
        assert!(!net.is_blocked(a, b));
    }

    #[test]
    fn new_settings_apply_to_the_next_message() {
        let mut net = network(NetworkConfig::fixed(Ms(5)), 1);
        net.block(NodeId(1), NodeId(2));
        net.set_config(NetworkConfig::fixed(Ms(9)));
        assert_eq!(net.send(), Fate::Once(Ms(9)));
        assert_eq!(net.config(), NetworkConfig::fixed(Ms(9)));
        assert!(net.is_blocked(NodeId(1), NodeId(2)));
    }

    #[test]
    #[should_panic(expected = "NW1")]
    fn delays_must_not_be_upside_down() {
        let _ = network(
            NetworkConfig {
                min_delay: Ms(9),
                ..NetworkConfig::fixed(Ms(5))
            },
            1,
        );
    }

    #[test]
    #[should_panic(expected = "NW1")]
    fn a_chance_is_out_of_a_thousand() {
        let _ = network(
            NetworkConfig {
                loss: Permille(1_001),
                ..NetworkConfig::calm()
            },
            1,
        );
    }

    #[test]
    #[should_panic(expected = "NW2")]
    fn a_node_has_no_link_to_itself() {
        network(NetworkConfig::calm(), 1).block(NodeId(1), NodeId(1));
    }
}
