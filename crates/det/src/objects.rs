//! The values that pass between a Raft member and the node that runs it: log
//! entries, the state that survives a crash, and a member's inputs and effects (Phase 2
//! spec, ticket B1). `C` is the command type stored in the log.

use crate::{Index, NodeId, Term};

/// What a log entry carries.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Payload<C> {
    /// An empty entry a new leader adds in its own term so that entries left
    /// from earlier terms can be committed. Skipped when applying.
    Noop,
    /// A client command to apply once committed.
    Command(C),
}

/// One position in the log.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Entry<C> {
    /// The election term of the leader that added the entry.
    pub term: Term,
    /// What the entry carries.
    pub payload: Payload<C>,
}

/// Everything that survives a crash. Nothing else does.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct Durable<C> {
    /// The latest election term the member has seen; 0 for a brand new member.
    pub term: Term,
    /// The member this one voted for in `term`, if any.
    pub voted_for: Option<NodeId>,
    /// The whole log, committed or not.
    pub log: Vec<Entry<C>>,
}
impl<C> Durable<C> {
    /// What a member keeps across a crash.
    #[must_use]
    pub fn new(term: Term, voted_for: Option<NodeId>, log: Vec<Entry<C>>) -> Self {
        Self {
            term,
            voted_for,
            log,
        }
    }

    /// Checks the shape a member's durable state always has (O1, O2). Which
    /// member `voted_for` may name is the member's own check (O3).
    ///
    /// # Panics
    /// If the log breaks [`assert_log_shape`], or a member that has never seen
    /// an election (term 0) has a vote or a log.
    pub fn assert_valid(&self) {
        assert_log_shape(&self.log, self.term);
        if self.term == Term(0) {
            assert!(
                self.voted_for.is_none(),
                "Durable: term 0 with a vote for {:?}",
                self.voted_for
            );
            assert!(
                self.log.is_empty(),
                "Durable: term 0 with {} log entries",
                self.log.len()
            );
        }
    }
}

/// Checks a log is one a member could have built by `term` (O1, N8): every
/// entry is from term 1 or later, terms never fall along the log, and none is
/// later than `term`.
///
/// # Panics
/// If any of those fails, naming the first position that breaks it.
pub fn assert_log_shape<C>(log: &[Entry<C>], term: Term) {
    let mut previous = Term(1);
    for (i, entry) in log.iter().enumerate() {
        let position = i + 1;
        assert!(
            entry.term >= previous,
            "log: entry {position} has term {} after term {previous}",
            entry.term
        );
        previous = entry.term;
    }
    if let Some(last) = log.last() {
        assert!(
            last.term <= term,
            "log: last entry has term {} beyond the node's term {term}",
            last.term
        );
    }
}

/// Something a node hands to its Raft member.
#[derive(Debug, PartialEq, Eq, Hash)]
pub enum Input<C> {
    /// A time you asked to be woken at has passed. May arrive early or late,
    /// so the member checks the time itself.
    Wake,
    /// A message from another member of the group.
    Message {
        /// Where the message came from.
        from: NodeId,
        /// What it sent.
        message: Message<C>,
    },
    /// A client wants this command stored.
    Propose(C),
}

/// Something a Raft member asks the node that runs it to do.
/// TODO: Add `EffectBuilder` which can build the effect by doing `.to`, `.from` etc
#[derive(Debug, PartialEq, Eq, Hash)]
pub enum Effect<C> {
    /// Deliver a message to another member of the group.
    Send {
        /// The member to deliver it to.
        to: NodeId,
        /// What to deliver.
        message: Message<C>,
    },
    /// An entry is now committed. Emitted in order, each position once per
    /// life of the member.
    Committed {
        /// The entry's position in the log.
        index: Index,
        /// The committed entry.
        entry: Entry<C>,
    },
    /// Answer to a `Propose` this member cannot accept.
    NotLeader {
        /// The leader this member last heard from, if it knows one.
        hint: Option<NodeId>,
    },
}

/// The part a member plays in its current election term.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Copy)]
pub enum Role {
    /// Accepts entries from a leader. Every member starts here.
    Follower,
    /// Asking the other nodes for votes.
    Candidate,
    /// Accepts proposals and copies its log to the followers.
    Leader,
}

/// A message between Raft members: the sender's term and what it says.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Message<C> {
    /// The term number of the sender.
    pub term: Term,
    /// The acctual message sent.
    pub command: MessageCommand<C>,
}

impl<C> Message<C> {
    /// Create a new [`Message`].
    #[must_use]
    pub fn new(term: Term, command: MessageCommand<C>) -> Self {
        Self { term, command }
    }

    /// Checks the shape every message has, whoever sent it (O4, O5, O10). Every
    /// member runs this code, so a malformed message is a bug in the sender.
    ///
    /// # Panics
    /// If the term is 0, a `RequestVote` has `last_log_index` and
    /// `last_log_term` disagreeing about whether the log is empty or a last
    /// term not below its own, or an `AppendEntries` has `prev_index` and
    /// `prev_term` disagreeing about the start of the log, or entries whose
    /// terms fall, start before `prev_term` or end after the message's term.
    pub fn assert_valid(&self) {
        assert!(self.term >= Term(1), "message carries term 0");
        if let MessageCommand::RequestVote {
            last_log_index,
            last_log_term,
        } = &self.command
        {
            // O10
            assert_eq!(
                *last_log_index == Index(0),
                *last_log_term == Term(0),
                "RequestVote: last_log_index {last_log_index} with last_log_term {last_log_term}"
            );
            assert!(
                *last_log_term < self.term,
                "RequestVote: last_log_term {last_log_term} not below the election's term {}",
                self.term
            );
        }
        if let MessageCommand::AppendEntries {
            prev_index,
            prev_term,
            entries,
            ..
        } = &self.command
        {
            assert_eq!(
                *prev_index == Index(0),
                *prev_term == Term(0),
                "AppendEntries: prev_index {prev_index} with prev_term {prev_term}"
            );
            if let Some(first) = entries.first() {
                assert!(
                    first.term >= *prev_term,
                    "AppendEntries: first entry term {} before prev_term {prev_term}",
                    first.term
                );
            }
            assert_log_shape(entries, self.term);
        }
    }
}

/// The type of message sent between two Raft members.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MessageCommand<C> {
    /// A candidate asks for a vote in the message's term. Granted only if the
    /// receiver has not voted for anyone else in that term and the
    /// candidate's log is at least as up to date as its own.
    RequestVote {
        /// The position of the last entry in the candidate's log; 0 when its
        /// log is empty.
        last_log_index: Index,
        /// The term of the last entry in the candidate's log; 0 when its log
        /// is empty.
        last_log_term: Term,
    },
    /// The answer to a [`MessageCommand::RequestVote`]. A candidate counts
    /// the sender towards a majority only if it is still a candidate in the
    /// reply's term and the vote was granted.
    VoteReply {
        /// Whether the vote was given to the candidate.
        granted: bool,
    },
    /// From a leader: append the new entries, if checks match. With no
    /// entries it is the heartbeat that tells followers the leader exists.
    AppendEntries {
        /// The index of the entry just before these new ones; 0 when they
        /// start the log.
        prev_index: Index,
        /// The term of the entry at `prev_index`; 0 when they start the log.
        prev_term: Term,
        /// The list of entries from the leader.
        entries: Vec<Entry<C>>,
        /// The leader's commit position. A follower that accepts the message
        /// commits up to this position, but never past the last entry the
        /// message vouches for (`prev_index` plus the number of entries).
        leader_commit: Index,
    },
    /// The answer to a [`MessageCommand::AppendEntries`]. A follower sends
    /// one whether it accepted the entries or not.
    AppendReply {
        /// Whether the follower held the entry just before the ones sent, and
        /// so took them. False also when the request came from an earlier
        /// term; the reply's term then tells the sender it is out of date.
        success: bool,
        /// On success, how far its log is known to match the leader's, i.e. the position of the
        /// last entry the message covered. 0 on a refusal.
        last_match_index: Index,
    },
}

impl<C> MessageCommand<C> {
    /// Returns whether the message command is a request or not.
    #[must_use]
    pub fn is_request(&self) -> bool {
        match self {
            MessageCommand::RequestVote { .. } | MessageCommand::AppendEntries { .. } => true,
            MessageCommand::VoteReply { .. } | MessageCommand::AppendReply { .. } => false,
        }
    }
}

/// A read-only summary of a member, for checkers and the web view: its role,
/// election term and commit position.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Copy)]
pub struct Status {
    /// The part the member plays in `term`.
    pub role: Role,
    /// The latest election term the member has seen.
    pub term: Term,
    /// The highest position this member knows to be committed; 0 for none.
    /// It never falls within one life of the member, and starts again from 0
    /// after a crash.
    pub commit: Index,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_replies_are_told_apart() {
        let append = MessageCommand::<u8>::AppendEntries {
            prev_index: Index(0),
            prev_term: Term(0),
            entries: Vec::new(),
            leader_commit: Index(0),
        };
        let reply = MessageCommand::<u8>::AppendReply {
            success: true,
            last_match_index: Index(0),
        };
        let vote = MessageCommand::<u8>::RequestVote {
            last_log_index: Index(0),
            last_log_term: Term(0),
        };
        assert!(vote.is_request());
        assert!(!MessageCommand::<u8>::VoteReply { granted: true }.is_request());
        assert!(append.is_request());
        assert!(!reply.is_request());
    }

    #[test]
    fn durable_and_message_keep_what_they_are_given() {
        let log = vec![Entry {
            term: Term(2),
            payload: Payload::Command(7u8),
        }];
        let durable = Durable::new(Term(3), Some(NodeId(2)), log);
        assert_eq!(durable.term, Term(3));
        assert_eq!(durable.voted_for, Some(NodeId(2)));
        assert_eq!(
            durable.log,
            [Entry {
                term: Term(2),
                payload: Payload::Command(7)
            }]
        );
        durable.assert_valid();

        let message = Message::new(Term(4), MessageCommand::<u8>::VoteReply { granted: false });
        assert_eq!(message.term, Term(4));
        assert_eq!(
            message.command,
            MessageCommand::VoteReply { granted: false }
        );
        message.assert_valid();
    }

    #[test]
    fn a_vote_request_states_a_log_that_could_exist() {
        let request = |index, term| {
            Message::new(
                Term(3),
                MessageCommand::<u8>::RequestVote {
                    last_log_index: Index(index),
                    last_log_term: Term(term),
                },
            )
        };
        request(0, 0).assert_valid();
        request(4, 2).assert_valid();
    }

    #[test]
    #[should_panic(expected = "last_log_index 0 with last_log_term 2")]
    fn a_vote_request_for_an_empty_log_has_no_last_term() {
        Message::new(
            Term(3),
            MessageCommand::<u8>::RequestVote {
                last_log_index: Index(0),
                last_log_term: Term(2),
            },
        )
        .assert_valid();
    }

    #[test]
    #[should_panic(expected = "not below the election's term")]
    fn a_candidates_last_entry_is_older_than_its_election() {
        Message::new(
            Term(3),
            MessageCommand::<u8>::RequestVote {
                last_log_index: Index(5),
                last_log_term: Term(3),
            },
        )
        .assert_valid();
    }
}
