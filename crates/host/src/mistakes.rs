//! The switches of spec ticket E4, by number, for a run made broken on
//! purpose.
//!
//! Each switch turns on one well-known mistake in the Raft member, the
//! replica or the group client (`raft::mistakes`, `node::mistakes`). They
//! exist only in a build with the `mistakes` feature: the host's tests, and
//! a command line or a browser build made on purpose to show what a mistake
//! does (`cargo run -p airport-sim --features mistakes`, `just
//! dev-mistakes`). A normal build has no switches at all: [`SWITCHES`] is
//! empty, and asking for one is refused.
//!
//! A [`Trial`](crate::trial::Trial) carries the [`Switches`] it is played
//! with, so that a failing seed found with a switch on replays, on the
//! command line or in the browser, with the same switch on.
//!
//! Not every switch is caught by a random trial (`just seeds-mistake N`).
//! With three replicas, as the browser plays, the first few seeds at the
//! rough or hostile level catch switches 1, 2, 3, 5 and 9. Switch 7 needs
//! five (`--replicas 5`): in a group of three, one vote besides the
//! candidate's own is already a majority. Switch 10 is stopped by the
//! replica's own assertion (H10) before any checker sees it, which the
//! browser cannot show. Switches 4, 6 and 8 do harm only after a particular
//! history that random faults play out rarely or never: the steered runs of
//! `cargo test -p host --test mistakes switch_N -- --ignored` catch them, and those of
//! every other switch.

use std::fmt;

use serde::{Serialize, Serializer, ser::SerializeSeq};

#[cfg(feature = "mistakes")]
use node::mistakes::{self as node_mistakes, Mistake as NodeMistake};
#[cfg(feature = "mistakes")]
use raft::mistakes::{self as raft_mistakes, Mistake as RaftMistake};

/// One switch of ticket E4. Only some are caught by a random trial of
/// three replicas: see the [module](self) for which, and where the others
/// are caught.
#[derive(Debug, Serialize)]
pub struct Switch {
    /// Its number in the spec's table, from 1.
    pub number: u32,
    /// The mistake, in the spec's words.
    pub mistake: &'static str,
    /// What it turns on in the Raft member.
    #[cfg(feature = "mistakes")]
    #[serde(skip)]
    raft: &'static [RaftMistake],
    /// What it turns on in the replica or the group client.
    #[cfg(feature = "mistakes")]
    #[serde(skip)]
    node: &'static [NodeMistake],
}

/// Every switch this build has, in number order: the ten of ticket E4 in a
/// build with the `mistakes` feature, and none in a normal build.
///
/// Switches 4 and 6 do harm only when the leader sends a follower one entry
/// at a time, so each also turns that on (`SendOneEntryAtATime`, not a
/// mistake on its own).
#[cfg(feature = "mistakes")]
pub const SWITCHES: &[Switch] = &[
    Switch {
        number: 1,
        mistake: "grant a vote without comparing logs",
        raft: &[RaftMistake::VoteWithoutComparingLogs],
        node: &[],
    },
    Switch {
        number: 2,
        mistake: "forget who you voted for when restarting",
        raft: &[RaftMistake::ForgetVoteOnRestart],
        node: &[],
    },
    Switch {
        number: 3,
        mistake: "forget the election term when restarting",
        raft: &[RaftMistake::ForgetTermOnRestart],
        node: &[],
    },
    Switch {
        number: 4,
        mistake: "commit an entry from an earlier term as soon as a majority holds it",
        raft: &[
            RaftMistake::CommitEarlierTermByCounting,
            RaftMistake::SendOneEntryAtATime,
        ],
        node: &[],
    },
    Switch {
        number: 5,
        mistake: "on accepting entries, always cut the log off after the last one sent",
        raft: &[RaftMistake::CutLogAfterEveryAppend],
        node: &[],
    },
    Switch {
        number: 6,
        mistake: "as a follower, set the commit position to whatever the leader says",
        raft: &[
            RaftMistake::CommitWhateverLeaderSays,
            RaftMistake::SendOneEntryAtATime,
        ],
        node: &[],
    },
    Switch {
        number: 7,
        mistake: "count two copies of the same vote reply as two votes",
        raft: &[RaftMistake::CountRepeatedVote],
        node: &[],
    },
    Switch {
        number: 8,
        mistake: "let a reply from an earlier election term update what the leader believes",
        raft: &[RaftMistake::StaleReplyUpdatesFollower],
        node: &[],
    },
    Switch {
        number: 9,
        mistake: "skip the duplicate table and apply every committed request",
        raft: &[],
        node: &[NodeMistake::ApplyEveryRequest],
    },
    Switch {
        number: 10,
        mistake: "in the group client, give a resend a new seq",
        raft: &[],
        node: &[NodeMistake::NewSeqOnResend],
    },
];

/// Every switch this build has: none, since it was built without the
/// `mistakes` feature.
#[cfg(not(feature = "mistakes"))]
pub const SWITCHES: &[Switch] = &[];

/// The switch numbered `number`.
///
/// # Errors
/// Returns a message if this build has no such switch: in a normal build,
/// none at all.
pub fn switch(number: u32) -> Result<&'static Switch, String> {
    if SWITCHES.is_empty() {
        return Err(format!(
            "there is no switch {number}: this build has no mistakes in it; \
             build with the `mistakes` feature (spec ticket E4) to make one"
        ));
    }
    SWITCHES
        .iter()
        .find(|switch| switch.number == number)
        .ok_or_else(|| {
            format!(
                "there is no switch {number}: the switches are 1 to {}",
                SWITCHES.len()
            )
        })
}

/// The switches a trial is played with: a set of switch numbers. Always
/// empty in a normal build.
///
/// It is written, and serialised, as the list of its numbers in order
/// (`2, 9`; `[2, 9]` in JSON).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Switches {
    /// Bit `n - 1` for switch `n`.
    bits: u32,
}

impl Switches {
    /// No switch: the code as it is.
    pub const NONE: Self = Self { bits: 0 };

    /// The switches numbered in `numbers`.
    ///
    /// # Errors
    /// Returns a message, as [`switch`] does, for a number that names no
    /// switch of this build.
    pub fn of(numbers: &[u32]) -> Result<Self, String> {
        numbers.iter().try_fold(Self::NONE, |set, &n| {
            switch(n)?;
            Ok(Self {
                bits: set.bits | 1 << (n - 1),
            })
        })
    }

    /// Whether no switch is on.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.bits == 0
    }

    /// The numbers of the switches, in order.
    pub fn numbers(self) -> impl Iterator<Item = u32> {
        (1..=u32::BITS).filter(move |n| self.bits & 1 << (n - 1) != 0)
    }

    /// The switches themselves, in order.
    pub fn switches(self) -> impl Iterator<Item = &'static Switch> {
        SWITCHES
            .iter()
            .filter(move |switch| self.bits & 1 << (switch.number - 1) != 0)
    }

    /// Turn these switches on for this thread, and every other off, until
    /// the guard returned is dropped. A run stepped on this thread
    /// meanwhile makes their mistakes.
    #[must_use = "the switches are turned off again when the guard is dropped"]
    pub fn make(self) -> Making {
        #[cfg(feature = "mistakes")]
        {
            let raft: Vec<RaftMistake> = self.switches().flat_map(|s| s.raft).copied().collect();
            let node: Vec<NodeMistake> = self.switches().flat_map(|s| s.node).copied().collect();
            Making {
                _raft: raft_mistakes::make(&raft),
                _node: node_mistakes::make(&node),
            }
        }
        #[cfg(not(feature = "mistakes"))]
        Making {}
    }
}

impl fmt::Display for Switches {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, n) in self.numbers().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{n}")?;
        }
        Ok(())
    }
}

impl Serialize for Switches {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(None)?;
        for n in self.numbers() {
            seq.serialize_element(&n)?;
        }
        seq.end()
    }
}

/// Keeps switches on; dropping it turns back on what was on before, and
/// only that. See [`Switches::make`].
#[derive(Debug)]
pub struct Making {
    /// The Raft member's mistakes.
    #[cfg(feature = "mistakes")]
    _raft: raft_mistakes::Making,
    /// The replica's and the group client's mistakes.
    #[cfg(feature = "mistakes")]
    _node: node_mistakes::Making,
}

/// Every switch this build has, as a JSON list of objects with each one's
/// `number` and `mistake`: what the browser offers. `[]` in a normal build.
///
/// # Panics
/// Never: the list always serialises.
#[must_use]
pub fn switches_json() -> String {
    serde_json::to_string(SWITCHES).expect("the switches serialise")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_of_switches_is_its_numbers() {
        assert!(Switches::NONE.is_empty());
        assert_eq!(Switches::of(&[]), Ok(Switches::NONE));
        assert_eq!(Switches::NONE.to_string(), "");
        assert_eq!(serde_json::to_string(&Switches::NONE).unwrap(), "[]");
    }

    #[cfg(feature = "mistakes")]
    #[test]
    fn a_build_with_mistakes_has_the_ten_switches_of_e4() {
        let numbers: Vec<u32> = SWITCHES.iter().map(|s| s.number).collect();
        assert_eq!(numbers, (1..=10).collect::<Vec<_>>());
        let set = Switches::of(&[9, 2, 9]).unwrap();
        assert_eq!(set.numbers().collect::<Vec<_>>(), [2, 9]);
        assert_eq!(set.to_string(), "2, 9");
        assert_eq!(serde_json::to_string(&set).unwrap(), "[2,9]");
        assert_eq!(
            set.switches().map(|s| s.mistake).collect::<Vec<_>>(),
            [
                "forget who you voted for when restarting",
                "skip the duplicate table and apply every committed request"
            ]
        );
        for bad in [0, 11, 99] {
            let error = Switches::of(&[bad]).unwrap_err();
            assert_eq!(
                error,
                format!("there is no switch {bad}: the switches are 1 to 10")
            );
        }
        let json: serde_json::Value = serde_json::from_str(&switches_json()).unwrap();
        assert_eq!(json[0]["number"], 1);
        assert_eq!(json[0]["mistake"], "grant a vote without comparing logs");
        assert_eq!(json.as_array().map(Vec::len), Some(10));
    }

    #[cfg(feature = "mistakes")]
    #[test]
    fn a_set_of_switches_turns_on_exactly_its_mistakes() {
        use node_mistakes::made as node_made;
        use raft_mistakes::made as raft_made;
        {
            let _on = Switches::of(&[6, 9]).unwrap().make();
            assert!(raft_made(RaftMistake::CommitWhateverLeaderSays));
            assert!(raft_made(RaftMistake::SendOneEntryAtATime));
            assert!(!raft_made(RaftMistake::CountRepeatedVote));
            assert!(node_made(NodeMistake::ApplyEveryRequest));
            assert!(!node_made(NodeMistake::NewSeqOnResend));
            let _off = Switches::NONE.make();
            assert!(!raft_made(RaftMistake::CommitWhateverLeaderSays));
            assert!(!node_made(NodeMistake::ApplyEveryRequest));
        }
        assert!(!raft_made(RaftMistake::SendOneEntryAtATime));
        assert!(!node_made(NodeMistake::ApplyEveryRequest));
    }
}
