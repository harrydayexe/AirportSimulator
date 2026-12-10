//! [`Observe`]: what the [`Sim`] may read of a node, for its trace.
//!
//! The `Sim` is generic over its nodes and knows nothing of what they do. To
//! record what happens in a run it still has to say what a message was and
//! what a node looks like after a step. Each kind of node answers that here,
//! through this trait, using nothing but the node's read-only accessors. The
//! node itself never learns it is being watched, and the trait lives in this
//! crate, not in `node`, because watching is the simulation's business.
//!
//! [`Sim`]: crate::sim::Sim

use std::fmt;

use det::{Index, Role, Term};
use node::{
    AirportMessage, Node, Replica,
    message::{ClientReply, Message, Request},
};
use serde::Serialize;

use crate::trace::Fingerprint;

/// A node the [`Sim`] can describe in its trace.
///
/// Both functions only read (H16): they take shared references, so recording
/// a trace cannot change the run.
///
/// Its messages can be cloned, so that the `Sim`'s network can deliver one
/// twice.
///
/// [`Sim`]: crate::sim::Sim
pub trait Observe: Node<Message: Clone> {
    /// A small summary of the node's state, read through its accessors. The
    /// trace records it each time it differs from the one before.
    type View: Clone + PartialEq + fmt::Debug + fmt::Display + Serialize;

    /// The node's state as it is now.
    #[must_use]
    fn view(&self) -> Self::View;

    /// One line saying what `message` is, for the trace.
    #[must_use]
    fn describe(message: &Self::Message) -> String;

    /// The last log position the node has applied: 0 for none, and always 0
    /// for a node that applies no log.
    #[must_use]
    fn applied(&self) -> Index {
        Index(0)
    }

    /// The node's fingerprint straight after it applied position `index`,
    /// or `None` if it has not applied it.
    #[must_use]
    fn fingerprint_at(&self, index: Index) -> Option<u64> {
        let _ = index;
        None
    }

    /// Whether the node is a client of the system, such as the scenario
    /// driver, rather than part of it. The trace records the messages a
    /// client sends as requests and those it is handed as replies received.
    #[must_use]
    fn is_client(&self) -> bool {
        false
    }
}

/// What the trace shows of a replica: its member's role, election term,
/// log and commit position, and how far it has applied the log to its
/// airport, with the fingerprint that left it with. Everything the web view
/// draws in a replica's box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ReplicaView {
    /// The part its member plays in `term`.
    #[serde(with = "RoleName")]
    pub role: Role,
    /// Its member's election term.
    pub term: Term,
    /// The position of the last entry in its member's log; 0 for none.
    pub last_log: Index,
    /// The highest position its member knows to be committed; 0 for none.
    pub commit: Index,
    /// The last position it has applied to its airport; 0 for none.
    pub applied: Index,
    /// Its fingerprint straight after applying `applied`: that of a brand
    /// new airport if it has applied nothing.
    pub fingerprint: Fingerprint,
}

/// How a [`Role`] is written in a JSON trace (`det` has no serde for it).
#[derive(Serialize)]
#[serde(remote = "Role", rename_all = "snake_case")]
enum RoleName {
    /// See [`Role::Follower`].
    Follower,
    /// See [`Role::Candidate`].
    Candidate,
    /// See [`Role::Leader`].
    Leader,
}

impl fmt::Display for ReplicaView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let role = match self.role {
            Role::Follower => "follower",
            Role::Candidate => "candidate",
            Role::Leader => "leader",
        };
        write!(
            f,
            "{role} in term {}, log {}, commit {}, applied {} (fingerprint {})",
            self.term, self.last_log, self.commit, self.applied, self.fingerprint
        )
    }
}

impl Observe for Replica {
    type View = ReplicaView;

    fn view(&self) -> ReplicaView {
        let status = self.status();
        let applied = self.last_applied();
        ReplicaView {
            role: status.role,
            term: status.term,
            last_log: Index(u64::try_from(self.log().len()).expect("a log length fits in u64")),
            commit: status.commit,
            applied: applied.index,
            fingerprint: Fingerprint(applied.fingerprint),
        }
    }

    fn applied(&self) -> Index {
        self.last_applied().index
    }

    fn fingerprint_at(&self, index: Index) -> Option<u64> {
        Replica::fingerprint_at(self, index)
    }

    fn describe(message: &AirportMessage) -> String {
        describe(message)
    }
}

/// One line saying what a message between an airport's replicas and their
/// clients is, for the trace. Shared by every node that sends them.
#[must_use]
pub fn describe(message: &AirportMessage) -> String {
    use det::objects::MessageCommand as Raft;
    match message {
        Message::Raft(raft) => {
            let term = raft.term;
            match &raft.command {
                Raft::RequestVote {
                    last_log_index,
                    last_log_term,
                    ..
                } => format!(
                    "RequestVote term {term}, last entry {last_log_index} (term {last_log_term})"
                ),
                Raft::VoteReply { granted, .. } => {
                    let answer = if *granted { "granted" } else { "refused" };
                    format!("VoteReply term {term}, {answer}")
                }
                Raft::AppendEntries {
                    prev_index,
                    prev_term,
                    entries,
                    leader_commit,
                } => format!(
                    "AppendEntries term {term}, {} entries after {prev_index} (term {prev_term}), commit {leader_commit}",
                    entries.len()
                ),
                Raft::AppendReply {
                    success,
                    last_match_index,
                    ..
                } => {
                    if *success {
                        format!("AppendReply term {term}, matches up to {last_match_index}")
                    } else {
                        format!("AppendReply term {term}, refused")
                    }
                }
            }
        }
        Message::Request(Request {
            client,
            seq,
            command,
        }) => format!("Request from client {client}, {seq:?}: {command:?}"),
        Message::Reply(ClientReply::Done { seq, outputs }) => {
            format!("Reply done, {seq:?}, {} outputs", outputs.len())
        }
        Message::Reply(ClientReply::NotLeader { hint: Some(hint) }) => {
            format!("Reply not leader, try {hint}")
        }
        Message::Reply(ClientReply::NotLeader { hint: None }) => {
            "Reply not leader, no hint".to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use airport::AirportConfig;
    use det::{Config, Durable, Ms, NodeId, Rng, objects::MessageCommand};

    use super::*;

    #[test]
    fn a_replica_view_reads_its_status() {
        let replica = Replica::new(
            NodeId(1),
            vec![NodeId(2)],
            Config::default(),
            AirportConfig::single_runway(),
            Durable::new(Term(0), None, Vec::new()),
            Rng::new(1),
            Ms(0),
        )
        .unwrap();
        let view = replica.view();
        assert_eq!(replica.applied(), Index(0));
        assert_eq!(Observe::fingerprint_at(&replica, Index(1)), None);
        assert_eq!(view.role, Role::Follower);
        assert_eq!(
            (view.last_log, view.commit, view.applied),
            (Index(0), Index(0), Index(0))
        );
        assert_eq!(view.fingerprint, Fingerprint(replica.fingerprint()));
        let fingerprint = view.fingerprint.to_string();
        assert_eq!(
            view.to_string(),
            format!("follower in term 0, log 0, commit 0, applied 0 (fingerprint {fingerprint})")
        );
        assert_eq!(
            serde_json::to_string(&view).unwrap(),
            format!(
                r#"{{"role":"follower","term":0,"last_log":0,"commit":0,"applied":0,"fingerprint":"{fingerprint}"}}"#
            )
        );
    }

    #[test]
    fn raft_messages_are_described_in_one_line() {
        let raft = |command| Message::Raft(det::objects::Message::new(Term(2), command));
        let cases = [
            (
                raft(MessageCommand::RequestVote {
                    last_log_index: Index(3),
                    last_log_term: Term(1),
                }),
                "RequestVote term 2, last entry 3 (term 1)",
            ),
            (
                raft(MessageCommand::VoteReply { granted: false }),
                "VoteReply term 2, refused",
            ),
            (
                raft(MessageCommand::AppendEntries {
                    prev_index: Index(0),
                    prev_term: Term(0),
                    entries: Vec::new(),
                    leader_commit: Index(0),
                }),
                "AppendEntries term 2, 0 entries after 0 (term 0), commit 0",
            ),
            (
                raft(MessageCommand::AppendReply {
                    success: true,
                    last_match_index: Index(4),
                }),
                "AppendReply term 2, matches up to 4",
            ),
            (
                Message::Reply(ClientReply::NotLeader {
                    hint: Some(NodeId(3)),
                }),
                "Reply not leader, try 3",
            ),
        ];
        for (message, line) in cases {
            assert_eq!(Replica::describe(&message), line);
        }
    }
}
