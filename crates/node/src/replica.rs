//! The [`Replica`]: a node that holds one copy of an airport.
//!
//! A replica owns a Raft member whose commands are client [`Request`]s, and
//! carries that member's messages: a [`Message::Raft`] from another replica
//! of its airport goes in as a Raft message, a wake goes in as a wake, and
//! every message the member wants sent comes out as a [`Effect::Send`]
//! carrying [`Message::Raft`]. Ticket D1b adds the airport and answers
//! client requests; until then a replica only takes part in elections.
//!
//! There is one implementation of the replica. The simulated host runs it in
//! the same program as the other replicas; a production host would run it
//! alone on its own machine. It cannot tell which.
use airport::{Command, Output};
use det::{Config, Durable, Entry, Ms, NodeId, Rng, Status};
use raft::Member;

use crate::{
    effect::Effect,
    input::Input,
    message::{Message, Request},
    node::Node,
};

/// What replicas of an airport and their clients send one another.
pub type AirportMessage = Message<Command, Output>;

/// One copy of an airport, as a node: a Raft member agreeing on client
/// requests with the other replicas of the same airport.
pub struct Replica {
    /// This replica's address, which is also its member's name.
    id: NodeId,
    /// The other replicas of the same airport, the only nodes this one
    /// accepts Raft messages from (H7).
    peers: Vec<NodeId>,
    /// The agreement logic, with its log of requests.
    member: Member<Request<Command>>,
}

impl Replica {
    /// A replica at time `now`, whose member starts from `durable` (all
    /// zeros and empty for a brand new replica). `peers` are the other
    /// replicas of its airport, `config` its member's timings, and `rng` the
    /// generator its host derived for it.
    ///
    /// # Panics
    /// If `peers` contains `id`, or `config` or `durable` is not valid. All
    /// are bugs in whoever builds the replica.
    #[must_use]
    pub fn new(
        id: NodeId,
        peers: Vec<NodeId>,
        config: Config,
        durable: Durable<Request<Command>>,
        rng: Rng,
        now: Ms,
    ) -> Self {
        // N1, checked again by the member: a replica is not its own peer.
        assert!(
            !peers.contains(&id),
            "replica {id}: listed among its own peers"
        );
        let member = Member::new(id, peers.clone(), config, durable, rng, now);
        Self { id, peers, member }
    }

    /// The other replicas of this airport.
    #[must_use]
    pub fn peers(&self) -> &[NodeId] {
        &self.peers
    }

    /// The member's role and election term, for checkers and the web view.
    #[must_use]
    pub fn status(&self) -> Status {
        self.member.status()
    }

    /// The member's whole log, read-only, for checkers and the web view.
    #[must_use]
    pub fn log(&self) -> &[Entry<Request<Command>>] {
        self.member.log()
    }

    /// Step the member and turn what it wants sent into the replica's own
    /// effects.
    fn step_member(
        &mut self,
        now: Ms,
        input: det::Input<Request<Command>>,
    ) -> Vec<Effect<AirportMessage>> {
        let mut effects = Vec::new();
        for effect in self.member.step(now, input) {
            match effect {
                det::Effect::Send { to, message } => effects.push(Effect::Send {
                    to,
                    message: Message::Raft(message),
                }),
                // D1b applies committed entries to the airport. Until then
                // the only ones a member can commit are its own empty
                // entries, and there is nothing to apply.
                det::Effect::Committed { .. } => {}
                // O8: a member says this only in answer to a `Propose`, and
                // a replica proposes nothing before D1b.
                det::Effect::NotLeader { .. } => {
                    unreachable!("replica {}: NotLeader with no proposal", self.id)
                }
            }
        }
        effects
    }
}

impl Node for Replica {
    type Message = AirportMessage;

    fn id(&self) -> NodeId {
        self.id
    }

    /// # Panics
    /// If a [`Message::Raft`] comes from a node that is not another replica
    /// of this airport (H7), or the member's own checks fail. Both are bugs.
    fn step(&mut self, now: Ms, input: Input<AirportMessage>) -> Vec<Effect<AirportMessage>> {
        match input {
            Input::Wake => self.step_member(now, det::Input::Wake),
            Input::Message {
                from,
                message: Message::Raft(message),
            } => {
                // H7
                assert!(
                    self.peers.contains(&from),
                    "replica {}: Raft message from {from}, not a replica of its airport",
                    self.id
                );
                self.step_member(now, det::Input::Message { from, message })
            }
            // D1b answers requests. Until then a replica ignores clients.
            Input::Message {
                message: Message::Request(_) | Message::Reply(_),
                ..
            } => Vec::new(),
        }
    }

    /// H8: always the member's own.
    fn next_wake(&self) -> Option<Ms> {
        self.member.next_wake()
    }
}

#[cfg(test)]
mod tests {
    use airport::Command;
    use det::{
        ClientId, Index, Role, Term,
        objects::{Message as RaftMessage, MessageCommand},
        seq::Seq,
    };

    use super::*;
    use crate::message::ClientReply;

    /// Replica 1 of three, brand new at time 0.
    fn replica() -> Replica {
        Replica::new(
            NodeId(1),
            vec![NodeId(2), NodeId(3)],
            Config::default(),
            Durable::new(Term(0), None, Vec::new()),
            Rng::new(7),
            Ms(0),
        )
    }

    fn vote_request(term: u64) -> AirportMessage {
        Message::Raft(RaftMessage::new(
            Term(term),
            MessageCommand::RequestVote {
                last_log_index: Index(0),
                last_log_term: Term(0),
            },
        ))
    }

    /// Wake the replica at its own `next_wake`, which for a new one is its
    /// election deadline.
    fn time_out(r: &mut Replica) -> (Ms, Vec<Effect<AirportMessage>>) {
        let at = r.next_wake().expect("a follower always has a deadline");
        (at, r.step(at, Input::Wake))
    }

    #[test]
    fn a_timed_out_replica_asks_its_peers_for_votes_as_raft_messages() {
        let mut r = replica();
        let (_, effects) = time_out(&mut r);
        assert_eq!(r.status().role, Role::Candidate);
        assert_eq!(r.status().term, Term(1));
        assert_eq!(
            effects,
            [NodeId(2), NodeId(3)].map(|to| Effect::Send {
                to,
                message: vote_request(1),
            })
        );
    }

    #[test]
    fn an_early_wake_does_nothing() {
        let mut r = replica();
        let due = r.next_wake().unwrap();
        assert_eq!(r.step(Ms(due.0 - 1), Input::Wake), []);
        assert_eq!(r.status().role, Role::Follower);
        assert_eq!(r.next_wake(), Some(due));
    }

    #[test]
    fn raft_messages_reach_the_member_and_its_answers_go_back() {
        let mut r = replica();
        let effects = r.step(
            Ms(10),
            Input::Message {
                from: NodeId(2),
                message: vote_request(1),
            },
        );
        assert_eq!(r.status().term, Term(1));
        assert_eq!(
            effects,
            [Effect::Send {
                to: NodeId(2),
                message: Message::Raft(RaftMessage::new(
                    Term(1),
                    MessageCommand::VoteReply { granted: true }
                )),
            }]
        );
    }

    #[test]
    fn votes_from_a_majority_make_it_leader_and_it_sends_heartbeats() {
        let mut r = replica();
        let (at, _) = time_out(&mut r);
        let effects = r.step(
            at,
            Input::Message {
                from: NodeId(3),
                message: Message::Raft(RaftMessage::new(
                    Term(1),
                    MessageCommand::VoteReply { granted: true },
                )),
            },
        );
        assert_eq!(r.status().role, Role::Leader);
        assert!(!effects.is_empty());
        for effect in &effects {
            let Effect::Send { to, message } = effect;
            assert!(r.peers().contains(to));
            assert!(matches!(
                message,
                Message::Raft(RaftMessage {
                    command: MessageCommand::AppendEntries { .. },
                    ..
                })
            ));
        }
        assert_eq!(
            r.next_wake(),
            Some(at + Config::default().heartbeat_interval)
        );
    }

    #[test]
    fn requests_and_replies_are_ignored_for_now() {
        let mut r = replica();
        let wake = r.next_wake();
        let request = Message::Request(Request {
            client: ClientId(1),
            seq: Seq::default().next(),
            command: Command::AdvanceTime { now_ms: 0 },
        });
        let reply = Message::Reply(ClientReply::NotLeader { hint: None });
        for message in [request, reply] {
            let input = Input::Message {
                from: NodeId(9),
                message,
            };
            assert_eq!(r.step(Ms(5), input), []);
        }
        assert_eq!(r.status().role, Role::Follower);
        assert_eq!(r.next_wake(), wake);
        assert!(r.log().is_empty());
    }

    #[test]
    #[should_panic(expected = "not a replica of its airport")]
    fn a_raft_message_from_a_stranger_fails_loudly() {
        let mut r = replica();
        let _ = r.step(
            Ms(5),
            Input::Message {
                from: NodeId(9),
                message: vote_request(1),
            },
        );
    }

    #[test]
    #[should_panic(expected = "not a replica of its airport")]
    fn a_raft_message_from_itself_fails_loudly() {
        let mut r = replica();
        let _ = r.step(
            Ms(5),
            Input::Message {
                from: NodeId(1),
                message: vote_request(1),
            },
        );
    }

    #[test]
    #[should_panic(expected = "among its own peers")]
    fn a_replica_is_not_its_own_peer() {
        let _ = Replica::new(
            NodeId(1),
            vec![NodeId(1), NodeId(2)],
            Config::default(),
            Durable::new(Term(0), None, Vec::new()),
            Rng::new(7),
            Ms(0),
        );
    }

    #[test]
    fn a_replica_alone_elects_itself() {
        let mut r = Replica::new(
            NodeId(1),
            Vec::new(),
            Config::default(),
            Durable::new(Term(0), None, Vec::new()),
            Rng::new(7),
            Ms(0),
        );
        let (_, effects) = time_out(&mut r);
        assert_eq!(effects, []);
        assert_eq!(r.status().role, Role::Leader);
    }
}
