//! The [`Replica`]: a node that holds one copy of an airport.
//!
//! A replica owns a Raft member whose commands are client [`Request`]s, and
//! an [`Airport`] built from what that member commits. It carries the
//! member's messages: a [`Message::Raft`] from another replica of its airport
//! goes in as a Raft message, a wake goes in as a wake, and every message the
//! member wants sent comes out as a [`Effect::Send`] carrying
//! [`Message::Raft`].
//!
//! A client's [`Message::Request`] is proposed to the member. A member that
//! is not leader refuses it, and the replica tells the client which replica
//! to try instead. Every entry the member commits is applied to the airport,
//! in order, and the leader that took the request answers the client with
//! the airport's outputs.
//!
//! A client that hears nothing sends its request again, so the same request
//! can be committed at more than one position. The replica filters these
//! when it applies them (ticket D2): a table of the last request applied
//! for each client says whether an entry is new, a repeat of the last one,
//! or older still. Only a new one reaches the airport; a repeat of the last
//! is answered with the outputs stored when it was first applied. The table
//! is built only from committed entries, so every replica holds the same
//! one at the same position, and it is part of the replica's fingerprint.
//!
//! There is one implementation of the replica. The simulated host runs it in
//! the same program as the other replicas; a production host would run it
//! alone on its own machine. It cannot tell which.
use std::collections::BTreeMap;

use airport::{Airport, AirportConfig, Command, ConfigError, Output};
use det::{
    ClientId, Config, Durable, Entry, Index, Ms, NodeId, Payload, Rng, Role, Status, Term, seq::Seq,
};
use raft::Member;

use crate::{
    effect::Effect,
    input::Input,
    message::{ClientReply, Message, Request},
    node::Node,
};

/// What replicas of an airport and their clients send one another.
pub type AirportMessage = Message<Command, Output>;

/// The last log position a replica has applied, and its fingerprint
/// straight after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Applied {
    /// The position; 0 when nothing has been applied.
    pub index: Index,
    /// The replica's fingerprint after applying `index`: of its airport and
    /// its table of clients together ([`Replica::fingerprint`]). That of a
    /// brand new replica when `index` is 0.
    pub fingerprint: u64,
}

/// One row of a replica's table of clients: the last request it applied for
/// one client, and what the airport said.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClientRow {
    /// The highest sequence number applied for the client.
    pub seq: Seq,
    /// The outputs applying that request produced, sent again to a client
    /// that repeats it.
    pub outputs: Vec<Output>,
}

/// Every client a replica has applied a request for, with its row. Built
/// only from committed entries, so it is part of the replicated state.
pub type ClientTable = BTreeMap<ClientId, ClientRow>;

/// What became of one committed request.
enum Outcome {
    /// It was new, and applied to the airport.
    Applied(Vec<Output>),
    /// It repeated the client's last request, which had produced these
    /// outputs. The airport was left alone.
    Repeated(Vec<Output>),
    /// It was older than the client's last request, and ignored.
    Stale,
}

/// A client waiting for the answer to a request this replica took as leader.
#[derive(Clone, Copy, Debug)]
struct Waiting {
    /// The address the request came from.
    client: NodeId,
    /// The election term in which this replica's member stored it. The entry
    /// applied at its position is the request only if it has this term.
    term: Term,
}

/// One copy of an airport, as a node: a Raft member agreeing on client
/// requests with the other replicas of the same airport, and the airport
/// built from what they agree.
///
/// Only the member's [`Durable`] survives a crash. The airport, the table of
/// clients and everything else here start again from nothing and are rebuilt
/// from the log as the member commits it again.
pub struct Replica {
    /// This replica's address, which is also its member's name.
    id: NodeId,
    /// The other replicas of the same airport, the only nodes this one
    /// accepts Raft messages from (H7).
    peers: Vec<NodeId>,
    /// The agreement logic, with its log of requests.
    member: Member<Request<Command>>,
    /// The airport, changed only by applying committed entries in order,
    /// starting from a brand new one (H9).
    airport: Airport,
    /// The last request applied for each client, to recognise one committed
    /// again. Changed only alongside the airport, and like it not durable.
    clients: ClientTable,
    /// The replica's fingerprint after each position applied: element `i`
    /// is the one after position `i + 1`. Its length is the last position
    /// applied.
    fingerprints: Vec<u64>,
    /// For each log position at which this replica, as leader, stored a
    /// request: who to answer once it is applied. Kept in memory only, and
    /// emptied as positions are applied.
    waiting: BTreeMap<Index, Waiting>,
}

/// The position of the last of `len` entries; 0 for none.
fn to_index(len: usize) -> Index {
    Index(u64::try_from(len).expect("log length fits in u64"))
}

impl Replica {
    /// A replica at time `now`, whose member starts from `durable` (all
    /// zeros and empty for a brand new replica) and whose airport starts
    /// brand new from `airport`, whatever `durable` holds. `peers` are the
    /// other replicas of its airport, `config` its member's timings, and
    /// `rng` the generator its host derived for it.
    ///
    /// # Errors
    /// If `airport` is not a valid airport ([`Airport::new`]).
    ///
    /// # Panics
    /// If `peers` contains `id`, or `config` or `durable` is not valid. All
    /// are bugs in whoever builds the replica.
    pub fn new(
        id: NodeId,
        peers: Vec<NodeId>,
        config: Config,
        airport: AirportConfig,
        durable: Durable<Request<Command>>,
        rng: Rng,
        now: Ms,
    ) -> Result<Self, ConfigError> {
        // N1, checked again by the member: a replica is not its own peer.
        assert!(
            !peers.contains(&id),
            "replica {id}: listed among its own peers"
        );
        let airport = Airport::new(airport)?;
        let member = Member::new(id, peers.clone(), config, durable, rng, now);
        Ok(Self {
            id,
            peers,
            member,
            airport,
            clients: ClientTable::new(),
            fingerprints: Vec::new(),
            waiting: BTreeMap::new(),
        })
    }

    /// The other replicas of this airport.
    #[must_use]
    pub fn peers(&self) -> &[NodeId] {
        &self.peers
    }

    /// The member's role, election term and commit position, for checkers
    /// and the web view.
    #[must_use]
    pub fn status(&self) -> Status {
        self.member.status()
    }

    /// The member's whole log, read-only, for checkers and the web view.
    #[must_use]
    pub fn log(&self) -> &[Entry<Request<Command>>] {
        self.member.log()
    }

    /// The replica its member voted for in its current election term, if
    /// any, for checkers.
    #[must_use]
    pub fn voted_for(&self) -> Option<NodeId> {
        self.member.voted_for()
    }

    /// The airport as the entries applied so far have made it, read-only.
    #[must_use]
    pub fn airport(&self) -> &Airport {
        &self.airport
    }

    /// The last request applied for each client, read-only.
    #[must_use]
    pub fn clients(&self) -> &ClientTable {
        &self.clients
    }

    /// The fingerprint of everything the replica builds from the log: its
    /// airport and its table of clients. Two replicas that have applied the
    /// same entries have the same one.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        det::fingerprint(&(&self.airport, &self.clients))
    }

    /// The last position applied and the replica's fingerprint after it.
    #[must_use]
    pub fn last_applied(&self) -> Applied {
        Applied {
            index: to_index(self.fingerprints.len()),
            fingerprint: self
                .fingerprints
                .last()
                .copied()
                .unwrap_or_else(|| self.fingerprint()),
        }
    }

    /// The replica's fingerprint straight after position `index` was
    /// applied, or `None` if it has not been (or `index` is 0).
    #[must_use]
    pub fn fingerprint_at(&self, index: Index) -> Option<u64> {
        let i = usize::try_from(index.0.checked_sub(1)?).ok()?;
        self.fingerprints.get(i).copied()
    }

    /// Hand a client's request to the member. A leader stores it, and this
    /// replica remembers who to answer once it is applied; any other member
    /// refuses it, and the client is told where to go instead.
    fn propose(
        &mut self,
        now: Ms,
        client: NodeId,
        request: Request<Command>,
    ) -> Vec<Effect<AirportMessage>> {
        let effects = self.member.step(now, det::Input::Propose(request));
        let refused = effects
            .iter()
            .any(|e| matches!(e, det::Effect::NotLeader { .. }));
        if !refused {
            // A member that takes a proposal is leader, and has stored it as
            // the last entry of its log, in its own term.
            let status = self.member.status();
            let log = self.member.log();
            let stored = log.last().map(|e| e.term);
            assert!(
                status.role == Role::Leader && stored == Some(status.term),
                "replica {}: proposal taken by a {:?} whose last entry has term {stored:?}, not {}",
                self.id,
                status.role,
                status.term
            );
            let waiting = Waiting {
                client,
                term: status.term,
            };
            self.waiting.insert(to_index(log.len()), waiting);
        }
        self.carry(effects, Some(client))
    }

    /// Step the member with anything but a proposal, and turn what it asks
    /// for into the replica's own effects.
    fn step_member(
        &mut self,
        now: Ms,
        input: det::Input<Request<Command>>,
    ) -> Vec<Effect<AirportMessage>> {
        let effects = self.member.step(now, input);
        self.carry(effects, None)
    }

    /// Turn what the member asks for, in order, into the replica's own
    /// effects: its messages are sent on, its committed entries applied, and
    /// a refusal goes back to `proposer`, the client whose request the
    /// member was just given, if any.
    fn carry(
        &mut self,
        effects: Vec<det::Effect<Request<Command>>>,
        proposer: Option<NodeId>,
    ) -> Vec<Effect<AirportMessage>> {
        let mut carried = Vec::new();
        for effect in effects {
            match effect {
                det::Effect::Send { to, message } => carried.push(Effect::Send {
                    to,
                    message: Message::Raft(message),
                }),
                det::Effect::Committed { index, entry } => {
                    carried.extend(self.apply(index, entry));
                }
                det::Effect::NotLeader { hint } => {
                    // O8: a member says this only in answer to a proposal.
                    let Some(client) = proposer else {
                        unreachable!("replica {}: NotLeader with no proposal", self.id)
                    };
                    carried.push(Effect::Send {
                        to: client,
                        message: Message::Reply(ClientReply::NotLeader { hint }),
                    });
                }
            }
        }
        carried
    }

    /// Apply one committed entry and record the fingerprint after it.
    /// Returns the answer to the client waiting for it, if this replica took
    /// the request and is leader now.
    ///
    /// # Panics
    /// If `index` is not the position after the last one applied (H9), or
    /// the entry skips a client's sequence number (H10).
    fn apply(
        &mut self,
        index: Index,
        entry: Entry<Request<Command>>,
    ) -> Option<Effect<AirportMessage>> {
        // H9: committed entries arrive in order, each once, from position 1.
        let expected = self.last_applied().index.0 + 1;
        assert_eq!(
            index,
            Index(expected),
            "replica {}: H9: entry {index} committed after {}",
            self.id,
            expected - 1
        );
        let waiting = self.waiting.remove(&index);
        let outcome = match entry.payload {
            // A new leader's empty entry changes nothing.
            Payload::Noop => None,
            Payload::Command(request) => Some((request.seq, self.filter(index, &request))),
        };
        self.fingerprints.push(self.fingerprint());
        let (seq, outputs) = match outcome? {
            (seq, Outcome::Applied(outputs) | Outcome::Repeated(outputs)) => (seq, outputs),
            // The client has had its answer and moved on.
            (_, Outcome::Stale) => return None,
        };
        // Only the leader answers, and only a client whose request it saw
        // arrive. The entry at this position may since have been replaced
        // by another leader's, in which case it is not that client's.
        let waiting = waiting.filter(|w| w.term == entry.term)?;
        (self.member.status().role == Role::Leader).then_some(Effect::Send {
            to: waiting.client,
            message: Message::Reply(ClientReply::Done { seq, outputs }),
        })
    }

    /// Apply a committed request to the airport if it is the next one from
    /// its client, and say what became of it.
    ///
    /// # Panics
    /// If its sequence number is more than one past the last applied for
    /// its client (H10): a correct client never sends a request before its
    /// previous one is answered.
    fn filter(&mut self, index: Index, request: &Request<Command>) -> Outcome {
        // Switch 9 (spec ticket E4): no table, every request applied.
        #[cfg(feature = "mistakes")]
        if crate::mistakes::made(crate::mistakes::Mistake::ApplyEveryRequest) {
            return Outcome::Applied(self.airport.apply(&request.command));
        }
        let last = self
            .clients
            .get(&request.client)
            .map_or(Seq::default(), |row| row.seq);
        if request.seq == last.next() {
            let outputs = self.airport.apply(&request.command);
            let row = ClientRow {
                seq: request.seq,
                outputs: outputs.clone(),
            };
            self.clients.insert(request.client, row);
            return Outcome::Applied(outputs);
        }
        // H10
        assert!(
            request.seq <= last,
            "replica {}: H10: entry {index} has client {}'s {:?}, but the last applied is {last:?}",
            self.id,
            request.client,
            request.seq
        );
        match self.clients.get(&request.client) {
            Some(row) if row.seq == request.seq => Outcome::Repeated(row.outputs.clone()),
            // Older than the last, or a sequence number no client uses (0).
            _ => Outcome::Stale,
        }
    }
}

impl Node for Replica {
    type Message = AirportMessage;

    /// Its member's durable state, and nothing else: the airport and the
    /// table of clients are rebuilt from the log.
    type Durable = Durable<Request<Command>>;

    fn id(&self) -> NodeId {
        self.id
    }

    /// # Panics
    /// If a [`Message::Raft`] comes from a node that is not another replica
    /// of this airport (H7), or the member's own checks fail. Both are bugs.
    fn step(&mut self, now: Ms, input: Input<AirportMessage>) -> Vec<Effect<AirportMessage>> {
        let effects = match input {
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
            Input::Message {
                from,
                message: Message::Request(request),
            } => self.propose(now, from, request),
            // A replica sends no requests, so it has no replies to wait for.
            Input::Message {
                message: Message::Reply(_),
                ..
            } => Vec::new(),
        };
        // H19: every entry the member has committed has been applied.
        assert_eq!(
            self.last_applied().index,
            self.member.status().commit,
            "replica {}: H19: applied up to a position other than the commit position",
            self.id
        );
        effects
    }

    /// H8: always the member's own.
    fn next_wake(&self) -> Option<Ms> {
        self.member.next_wake()
    }

    fn into_durable(self) -> Durable<Request<Command>> {
        self.member.into_durable()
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

    /// The address the tests' client sends from.
    const CLIENT: NodeId = NodeId(9);

    fn new_airport() -> Airport {
        Airport::new(AirportConfig::single_runway()).unwrap()
    }

    /// The fingerprint of a replica holding `airport` and `clients`.
    fn state(airport: &Airport, clients: &ClientTable) -> u64 {
        det::fingerprint(&(airport, clients))
    }

    /// A table of clients with one row per `(client, seq, outputs)`.
    fn table(rows: &[(u32, u32, &[Output])]) -> ClientTable {
        rows.iter()
            .map(|&(client, n, outputs)| {
                let row = ClientRow {
                    seq: seq(n),
                    outputs: outputs.to_vec(),
                };
                (ClientId(client), row)
            })
            .collect()
    }

    /// Replica `id` of a group with `peers`, at the single-runway airport,
    /// starting from `durable` at time 0.
    fn replica_with(id: u32, peers: &[u32], durable: Durable<Request<Command>>) -> Replica {
        Replica::new(
            NodeId(id),
            peers.iter().copied().map(NodeId).collect(),
            Config::default(),
            AirportConfig::single_runway(),
            durable,
            Rng::new(7),
            Ms(0),
        )
        .unwrap()
    }

    fn empty() -> Durable<Request<Command>> {
        Durable::new(Term(0), None, Vec::new())
    }

    /// Replica 1 of three, brand new at time 0.
    fn replica() -> Replica {
        replica_with(1, &[2, 3], empty())
    }

    /// The `n`th sequence number of a client, counting from 1.
    fn seq(n: u32) -> Seq {
        (0..n).fold(Seq::default(), |s, _| s.next())
    }

    /// Request number `n` of client `client`.
    fn request(client: u32, n: u32, command: Command) -> Request<Command> {
        Request {
            client: ClientId(client),
            seq: seq(n),
            command,
        }
    }

    fn landing(flight: &str) -> Command {
        Command::RequestLanding {
            flight: flight.into(),
            aircraft: "A320".into(),
            earliest_ms: 0,
            onward: None,
            hold_ms: None,
        }
    }

    /// `request` arriving from the tests' client.
    fn from_client(request: Request<Command>) -> Input<AirportMessage> {
        Input::Message {
            from: CLIENT,
            message: Message::Request(request),
        }
    }

    /// A Raft message from `from`.
    fn raft(
        from: u32,
        term: u64,
        command: MessageCommand<Request<Command>>,
    ) -> Input<AirportMessage> {
        Input::Message {
            from: NodeId(from),
            message: Message::Raft(RaftMessage::new(Term(term), command)),
        }
    }

    fn entry(term: u64, payload: Payload<Request<Command>>) -> Entry<Request<Command>> {
        Entry {
            term: Term(term),
            payload,
        }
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

    /// Replica 1 of three, made leader by replica 3's vote, and the time.
    fn leader() -> (Replica, Ms) {
        let mut r = replica();
        let (at, _) = time_out(&mut r);
        let term = r.status().term.0;
        let _ = r.step(
            at,
            raft(3, term, MessageCommand::VoteReply { granted: true }),
        );
        assert_eq!(r.status().role, Role::Leader);
        (r, at)
    }

    /// Every reply among `effects`, with its address.
    fn replies(effects: &[Effect<AirportMessage>]) -> Vec<(NodeId, &ClientReply<Output>)> {
        effects
            .iter()
            .filter_map(|Effect::Send { to, message }| match message {
                Message::Reply(reply) => Some((*to, reply)),
                Message::Raft(_) | Message::Request(_) => None,
            })
            .collect()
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
        let effects = r.step(at, raft(3, 1, MessageCommand::VoteReply { granted: true }));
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
    fn a_new_replica_has_a_new_airport_and_has_applied_nothing() {
        let r = replica();
        assert_eq!(r.airport(), &new_airport());
        assert!(r.clients().is_empty());
        let fresh = state(&new_airport(), &ClientTable::new());
        assert_eq!(r.fingerprint(), fresh);
        assert_ne!(fresh, new_airport().fingerprint());
        assert_eq!(
            r.last_applied(),
            Applied {
                index: Index(0),
                fingerprint: fresh,
            }
        );
        assert_eq!(r.fingerprint_at(Index(0)), None);
        assert_eq!(r.fingerprint_at(Index(1)), None);
    }

    #[test]
    fn an_invalid_airport_is_refused() {
        let no_runways = AirportConfig::new("Nowhere", Vec::new());
        let result = Replica::new(
            NodeId(1),
            vec![NodeId(2)],
            Config::default(),
            no_runways,
            empty(),
            Rng::new(7),
            Ms(0),
        );
        assert!(result.is_err());
    }

    #[test]
    fn replies_are_ignored() {
        let mut r = replica();
        let wake = r.next_wake();
        let reply = Message::Reply(ClientReply::NotLeader { hint: None });
        let input = Input::Message {
            from: CLIENT,
            message: reply,
        };
        assert_eq!(r.step(Ms(5), input), []);
        assert_eq!(r.status().role, Role::Follower);
        assert_eq!(r.next_wake(), wake);
        assert!(r.log().is_empty());
    }

    #[test]
    fn a_follower_that_knows_no_leader_refuses_a_request_with_no_hint() {
        let mut r = replica();
        let effects = r.step(Ms(5), from_client(request(1, 1, landing("BA1"))));
        assert_eq!(
            effects,
            [Effect::Send {
                to: CLIENT,
                message: Message::Reply(ClientReply::NotLeader { hint: None }),
            }]
        );
        assert!(r.log().is_empty());
        assert_eq!(r.last_applied().index, Index(0));
    }

    #[test]
    fn a_follower_points_the_client_at_the_leader_it_last_heard_from() {
        let mut r = replica();
        let heartbeat = MessageCommand::AppendEntries {
            prev_index: Index(0),
            prev_term: Term(0),
            entries: Vec::new(),
            leader_commit: Index(0),
        };
        let _ = r.step(Ms(5), raft(2, 1, heartbeat));
        let effects = r.step(Ms(6), from_client(request(1, 1, landing("BA1"))));
        assert_eq!(
            replies(&effects),
            [(
                CLIENT,
                &ClientReply::NotLeader {
                    hint: Some(NodeId(2))
                }
            )]
        );
        assert!(r.log().is_empty());
    }

    #[test]
    fn a_lone_leader_applies_a_request_and_answers_at_once() {
        let mut r = replica_with(1, &[], empty());
        let (at, effects) = time_out(&mut r);
        assert_eq!(effects, []);
        // Its empty entry is committed and applied, and changes nothing.
        let fresh = state(&new_airport(), &ClientTable::new());
        assert_eq!(
            r.last_applied(),
            Applied {
                index: Index(1),
                fingerprint: fresh,
            }
        );

        let mut expected = new_airport();
        for (n, command) in [landing("BA1"), Command::AdvanceTime { now_ms: 600_000 }]
            .into_iter()
            .enumerate()
        {
            let n = u32::try_from(n).unwrap() + 1;
            let outputs = expected.apply(&command);
            let effects = r.step(at, from_client(request(4, n, command)));
            assert_eq!(
                effects,
                [Effect::Send {
                    to: CLIENT,
                    message: Message::Reply(ClientReply::Done {
                        seq: seq(n),
                        outputs
                    }),
                }]
            );
            assert_eq!(r.airport(), &expected);
            assert_eq!(r.clients()[&ClientId(4)].seq, seq(n));
            assert_eq!(
                r.fingerprint_at(Index(u64::from(n) + 1)),
                Some(state(&expected, r.clients()))
            );
        }
        assert_eq!(r.last_applied().index, Index(3));
        assert_eq!(r.last_applied().fingerprint, state(&expected, r.clients()));
        assert_eq!(r.fingerprint_at(Index(1)), Some(fresh));
        assert_eq!(r.fingerprint_at(Index(4)), None);
    }

    #[test]
    fn a_leader_answers_once_a_majority_holds_the_request() {
        let (mut r, at) = leader();
        let effects = r.step(at, from_client(request(1, 1, landing("BA1"))));
        // Sent on to both followers, and not yet answered.
        assert_eq!(effects.len(), 2);
        assert_eq!(replies(&effects), []);
        assert_eq!(r.log().len(), 2);
        assert_eq!(r.last_applied().index, Index(0));

        let ack = MessageCommand::AppendReply {
            success: true,
            last_match_index: Index(2),
        };
        let effects = r.step(at, raft(2, 1, ack));
        let mut expected = new_airport();
        let outputs = expected.apply(&landing("BA1"));
        assert_eq!(
            replies(&effects),
            [(
                CLIENT,
                &ClientReply::Done {
                    seq: seq(1),
                    outputs
                }
            )]
        );
        assert_eq!(r.last_applied().index, Index(2));
        assert_eq!(r.airport(), &expected);
    }

    #[test]
    fn a_follower_applies_what_the_leader_commits_and_answers_no_one() {
        let mut r = replica();
        let append = MessageCommand::AppendEntries {
            prev_index: Index(0),
            prev_term: Term(0),
            entries: vec![
                entry(1, Payload::Noop),
                entry(1, Payload::Command(request(1, 1, landing("BA1")))),
            ],
            leader_commit: Index(2),
        };
        let effects = r.step(Ms(5), raft(2, 1, append));
        assert_eq!(
            effects,
            [Effect::Send {
                to: NodeId(2),
                message: Message::Raft(RaftMessage::new(
                    Term(1),
                    MessageCommand::AppendReply {
                        success: true,
                        last_match_index: Index(2),
                    }
                )),
            }]
        );
        let mut expected = new_airport();
        let outputs = expected.apply(&landing("BA1"));
        assert_eq!(r.airport(), &expected);
        assert_eq!(r.clients(), &table(&[(1, 1, &outputs)]));
        assert_eq!(
            r.fingerprint_at(Index(1)),
            Some(state(&new_airport(), &ClientTable::new()))
        );
        assert_eq!(
            r.fingerprint_at(Index(2)),
            Some(state(&expected, r.clients()))
        );
    }

    #[test]
    fn a_leader_that_never_saw_the_request_arrive_stays_silent() {
        // A lone replica restarted with a request in its log from term 1.
        let log = vec![entry(1, Payload::Command(request(1, 1, landing("BA1"))))];
        let mut r = replica_with(1, &[], Durable::new(Term(1), None, log));
        let (_, effects) = time_out(&mut r);
        assert_eq!(r.status().role, Role::Leader);
        assert_eq!(effects, []);
        // Applied all the same: the request, then the new leader's empty entry.
        let mut expected = new_airport();
        let _ = expected.apply(&landing("BA1"));
        assert_eq!(r.last_applied().index, Index(2));
        assert_eq!(r.airport(), &expected);
    }

    #[test]
    fn a_leader_that_lost_its_leadership_before_applying_stays_silent() {
        let (mut r, at) = leader();
        let _ = r.step(at, from_client(request(1, 1, landing("BA1"))));
        // Replica 2 leads term 2 with the request in its log, and commits it.
        let append = MessageCommand::AppendEntries {
            prev_index: Index(2),
            prev_term: Term(1),
            entries: vec![entry(2, Payload::Noop)],
            leader_commit: Index(3),
        };
        let effects = r.step(at, raft(2, 2, append));
        assert_eq!(r.status().role, Role::Follower);
        assert_eq!(r.last_applied().index, Index(3));
        assert_eq!(replies(&effects), []);
        let mut expected = new_airport();
        let _ = expected.apply(&landing("BA1"));
        assert_eq!(r.airport(), &expected);
    }

    #[test]
    fn a_request_replaced_by_another_leaders_is_not_answered_for() {
        let (mut r, at) = leader();
        // Client 9's two requests, stored at positions 2 and 3 in term 1.
        let _ = r.step(at, from_client(request(1, 1, landing("BA1"))));
        let _ = r.step(at, from_client(request(1, 2, landing("BA2"))));
        // Replica 2, leader of term 2, replaces them with its empty entry and
        // a request of client 2's at position 3.
        let other = request(2, 1, landing("AF7"));
        let append = MessageCommand::AppendEntries {
            prev_index: Index(1),
            prev_term: Term(1),
            entries: vec![entry(2, Payload::Noop), entry(2, Payload::Command(other))],
            leader_commit: Index(0),
        };
        let _ = r.step(at, raft(2, 2, append));
        assert_eq!(r.log().len(), 3);
        // Replica 1 leads again in term 3 and commits everything.
        let (at, _) = time_out(&mut r);
        let _ = r.step(at, raft(3, 3, MessageCommand::VoteReply { granted: true }));
        assert_eq!(r.status().role, Role::Leader);
        let ack = MessageCommand::AppendReply {
            success: true,
            last_match_index: Index(4),
        };
        let effects = r.step(at, raft(3, 3, ack));
        assert_eq!(r.last_applied().index, Index(4));
        // Position 3 holds client 2's request, not the one client 9 sent.
        assert_eq!(replies(&effects), []);
        let mut expected = new_airport();
        let _ = expected.apply(&landing("AF7"));
        assert_eq!(r.airport(), &expected);
    }

    /// A follower (replica `id` of three, led by replica 2) to which the
    /// leader has sent `log` after its empty entry, and committed it all.
    fn follower_with(id: u32, log: &[Request<Command>]) -> Replica {
        let peers: Vec<u32> = [1, 2, 3].into_iter().filter(|&p| p != id).collect();
        let mut r = replica_with(id, &peers, empty());
        let mut entries = vec![entry(1, Payload::Noop)];
        entries.extend(log.iter().map(|q| entry(1, Payload::Command(q.clone()))));
        let commit = Index(u64::try_from(entries.len()).unwrap());
        let append = MessageCommand::AppendEntries {
            prev_index: Index(0),
            prev_term: Term(0),
            entries,
            leader_commit: commit,
        };
        let _ = r.step(Ms(5), raft(2, 1, append));
        assert_eq!(r.last_applied().index, commit);
        r
    }

    /// The fingerprint after every position `r` has applied, in order.
    fn fingerprints(r: &Replica) -> Vec<u64> {
        (1..=r.last_applied().index.0)
            .map(|i| r.fingerprint_at(Index(i)).unwrap())
            .collect()
    }

    #[test]
    fn a_retried_landing_changes_the_airport_once_and_is_not_rejected() {
        let twice = [request(1, 1, landing("BA1")), request(1, 1, landing("BA1"))];
        let r = follower_with(1, &twice);
        let mut expected = new_airport();
        let outputs = expected.apply(&landing("BA1"));
        assert_eq!(r.airport(), &expected);
        assert_eq!(r.airport().stats().rejected, 0);
        assert_eq!(r.clients(), &table(&[(1, 1, &outputs)]));
        // The repeat changed nothing at all.
        assert_eq!(r.fingerprint_at(Index(2)), r.fingerprint_at(Index(3)));
    }

    #[test]
    fn the_same_request_committed_twice_is_answered_twice_with_the_same_outputs() {
        let (mut r, at) = leader();
        // The client sends its request, hears nothing, and sends it again.
        let ba1 = request(1, 1, landing("BA1"));
        let _ = r.step(at, from_client(ba1.clone()));
        let _ = r.step(at, from_client(ba1));
        assert_eq!(r.log().len(), 3);
        let ack = MessageCommand::AppendReply {
            success: true,
            last_match_index: Index(3),
        };
        let effects = r.step(at, raft(2, 1, ack));
        let mut expected = new_airport();
        let outputs = expected.apply(&landing("BA1"));
        let done = ClientReply::Done {
            seq: seq(1),
            outputs,
        };
        assert_eq!(replies(&effects), [(CLIENT, &done), (CLIENT, &done)]);
        assert_eq!(r.last_applied().index, Index(3));
        assert_eq!(r.airport(), &expected);
    }

    #[test]
    fn a_request_older_than_the_last_applied_is_ignored_and_not_answered() {
        let (mut r, at) = leader();
        let _ = r.step(at, from_client(request(1, 1, landing("BA1"))));
        let _ = r.step(at, from_client(request(1, 2, landing("BA2"))));
        // A copy of the first, delayed on the network, arrives last.
        let _ = r.step(at, from_client(request(1, 1, landing("BA1"))));
        let ack = MessageCommand::AppendReply {
            success: true,
            last_match_index: Index(4),
        };
        let effects = r.step(at, raft(2, 1, ack));
        let seqs: Vec<Seq> = replies(&effects)
            .into_iter()
            .map(|(_, reply)| match reply {
                ClientReply::Done { seq, .. } => *seq,
                ClientReply::NotLeader { .. } => unreachable!("a leader"),
            })
            .collect();
        assert_eq!(seqs, [seq(1), seq(2)]);
        let mut expected = new_airport();
        let _ = expected.apply(&landing("BA1"));
        let outputs = expected.apply(&landing("BA2"));
        assert_eq!(r.airport(), &expected);
        assert_eq!(r.clients(), &table(&[(1, 2, &outputs)]));
        assert_eq!(r.fingerprint_at(Index(3)), r.fingerprint_at(Index(4)));
    }

    #[test]
    fn each_client_has_its_own_row() {
        let log = [
            request(1, 1, landing("BA1")),
            request(2, 1, landing("AF7")),
            request(2, 1, landing("AF7")),
            request(1, 2, landing("BA2")),
        ];
        let r = follower_with(1, &log);
        let mut expected = new_airport();
        let _ = expected.apply(&landing("BA1"));
        let af7 = expected.apply(&landing("AF7"));
        let ba2 = expected.apply(&landing("BA2"));
        assert_eq!(r.airport(), &expected);
        assert_eq!(r.clients(), &table(&[(1, 2, &ba2), (2, 1, &af7)]));
    }

    #[test]
    fn the_table_of_clients_is_part_of_the_fingerprint() {
        // The same command from two different clients: the same airport,
        // but a different table.
        let one = follower_with(1, &[request(1, 1, landing("BA1"))]);
        let two = follower_with(1, &[request(2, 1, landing("BA1"))]);
        assert_eq!(one.airport(), two.airport());
        assert_ne!(one.clients(), two.clients());
        assert_ne!(
            one.last_applied().fingerprint,
            two.last_applied().fingerprint
        );
    }

    /// A log with every kind of repeat: of the last request, of an older
    /// one, and from two clients.
    fn log_with_repeats() -> Vec<Request<Command>> {
        vec![
            request(1, 1, landing("BA1")),
            request(1, 1, landing("BA1")),
            request(2, 1, landing("AF7")),
            request(1, 2, Command::AdvanceTime { now_ms: 60_000 }),
            request(1, 1, landing("BA1")),
            request(2, 1, landing("AF7")),
            request(2, 2, landing("BA1")),
            request(1, 2, Command::AdvanceTime { now_ms: 60_000 }),
        ]
    }

    #[test]
    fn replicas_given_the_same_log_with_repeats_have_the_same_table_and_fingerprints() {
        let log = log_with_repeats();
        let a = follower_with(1, &log);
        let b = follower_with(3, &log);
        assert_eq!(a.clients(), b.clients());
        assert_eq!(a.airport(), b.airport());
        assert_eq!(fingerprints(&a), fingerprints(&b));
        assert_eq!(a.last_applied(), b.last_applied());
        // The second BA1, from client 2, is a new flight with the same
        // name: rejected once, and that rejection is remembered.
        assert_eq!(a.airport().stats().rejected, 1);
        let row = &a.clients()[&ClientId(2)];
        assert_eq!(row.seq, seq(2));
        assert!(matches!(row.outputs[..], [Output::Rejected { .. }]));
    }

    #[test]
    fn a_replica_built_again_from_the_same_log_ends_with_the_same_table() {
        let first = follower_with(1, &log_with_repeats());
        // A new replica whose member starts from the first one's log, as
        // after a crash, learns from the leader that all of it is committed.
        let log = first.log().to_vec();
        let last = Index(u64::try_from(log.len()).unwrap());
        let mut again = replica_with(1, &[2, 3], Durable::new(Term(1), None, log));
        assert!(again.clients().is_empty());
        assert_eq!(again.last_applied().index, Index(0));
        let heartbeat = MessageCommand::AppendEntries {
            prev_index: last,
            prev_term: Term(1),
            entries: Vec::new(),
            leader_commit: last,
        };
        let _ = again.step(Ms(5), raft(2, 1, heartbeat));
        assert_eq!(again.clients(), first.clients());
        assert_eq!(again.airport(), first.airport());
        assert_eq!(fingerprints(&again), fingerprints(&first));
    }

    #[test]
    fn a_replicas_durable_state_is_its_members_and_nothing_else() {
        let first = follower_with(1, &log_with_repeats());
        let log = first.log().to_vec();
        let term = first.status().term;
        let durable = first.into_durable();
        // It voted for no one: it learned of term 1 from its leader.
        assert_eq!(durable, Durable::new(term, None, log));
        // Built again from it, it has the log but has applied nothing.
        let again = replica_with(1, &[2, 3], durable);
        assert_eq!(again.status().role, Role::Follower);
        assert_eq!(again.status().commit, Index(0));
        assert_eq!(again.airport(), &new_airport());
        assert!(again.clients().is_empty());
        assert_eq!(again.last_applied().index, Index(0));
    }

    #[test]
    #[should_panic(expected = "H10")]
    fn a_request_that_skips_a_sequence_number_fails_loudly() {
        let _ = follower_with(
            1,
            &[request(1, 1, landing("BA1")), request(1, 3, landing("BA3"))],
        );
    }

    #[test]
    #[should_panic(expected = "H10")]
    fn a_first_request_numbered_above_1_fails_loudly() {
        let _ = follower_with(1, &[request(1, 2, landing("BA1"))]);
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
        let _ = replica_with(1, &[1, 2], empty());
    }

    #[test]
    fn a_replica_alone_elects_itself() {
        let mut r = replica_with(1, &[], empty());
        let (_, effects) = time_out(&mut r);
        assert_eq!(effects, []);
        assert_eq!(r.status().role, Role::Leader);
    }
}
