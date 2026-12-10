//! The [`GroupClient`]: the code that gets commands agreed by the replicas
//! of one airport.
//!
//! A group client is not a node. It has no address of its own, and it sends
//! nothing itself: it is a plain value that a node holds and steps, the way
//! a replica holds its Raft member. Whatever node needs to command an airport
//! holds one, turns the requests it asks to send into its own messages, and
//! hands it the replies that come back. In Phase 2 that node is the
//! simulation's scenario driver; in production it would be whatever brings
//! real-world events to an airport.
//!
//! The client numbers each command, sends it to the replica it believes is
//! leader, follows the hints of replicas that are not, tries the others in
//! turn when they give none, and resends when no answer comes in time. It has at most one request outstanding, so the
//! group agrees on its commands in the order they were submitted, and it
//! hands back each command's outputs once, in that order.
//!
//! A resend after a timeout may reach the group twice. Telling the copies
//! apart is the replicas' job (their table of applied requests), not the
//! client's.
use std::collections::VecDeque;

use det::{ClientId, Ms, NodeId, seq::Seq};

use crate::message::{ClientReply, Request};

/// How a group client behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClientConfig {
    /// How long to wait for an answer to a request before sending it again,
    /// to another replica.
    pub resend_timeout: Ms,
}

impl ClientConfig {
    /// Checks the settings can work at all. They come from code, not from a
    /// user, so a bad value is a bug.
    ///
    /// # Panics
    /// If `resend_timeout` is zero: the client would resend without waiting.
    pub fn assert_valid(&self) {
        assert!(
            self.resend_timeout > Ms(0),
            "ClientConfig: resend_timeout is zero"
        );
    }
}

impl Default for ClientConfig {
    /// Long enough for the group to elect a leader and commit a request on
    /// a calm network, so that a request is resent only when something went
    /// wrong with it.
    fn default() -> Self {
        Self {
            resend_timeout: Ms(1_000),
        }
    }
}

/// Something handed to a group client by the node that holds it.
#[derive(Debug, PartialEq, Eq, Hash)]
pub enum ClientInput<O> {
    /// A time the client asked to be woken at (its `next_wake`) has passed.
    /// May arrive early or late; the client checks the time itself.
    Wake,
    /// A replica answered a request.
    Reply {
        /// The replica that answered.
        from: NodeId,
        /// Its answer.
        reply: ClientReply<O>,
    },
}

/// Something a group client asks of the node that holds it.
#[derive(Debug, PartialEq, Eq, Hash)]
pub enum ClientEffect<C, O> {
    /// Send `request` to the replica `to`.
    Send {
        /// The replica to send it to.
        to: NodeId,
        /// The request.
        request: Request<C>,
    },
    /// A command submitted earlier has been agreed and applied: these are
    /// the airport's outputs for it. One per command, in the order the
    /// commands were submitted.
    Done {
        /// The sequence number the command was sent with.
        seq: Seq,
        /// What applying the command produced.
        outputs: Vec<O>,
    },
}

/// The request waiting for an answer.
#[derive(Clone, Debug)]
struct Outstanding<C> {
    /// The request, sent again unchanged if it has to be resent.
    request: Request<C>,
    /// The replica it was last sent to.
    sent_to: NodeId,
    /// When to send it again if no answer has come.
    resend_at: Ms,
    /// The replicas that have refused it since it was first sent or last
    /// resent after a timeout, each once. When all of them have, and the
    /// last gave no hint, it waits for `resend_at` instead of resending.
    refused: Vec<NodeId>,
    /// Whether it is waiting so: the replica it was last sent to refused it,
    /// so it was never taken.
    waiting: bool,
}

/// Talks to the replicas of one airport for one client: gets each command
/// it is given agreed by them, in order, and hands back the outputs.
///
/// `C` and `O` are the commands and outputs of the state machine the
/// replicas hold: for an airport, its `Command` and `Output`.
#[derive(Clone, Debug)]
pub struct GroupClient<C, O> {
    /// Who the replicas know this client as, in every request it sends.
    client: ClientId,
    /// The replicas of the airport, by address only. Never empty, no repeats.
    replicas: Vec<NodeId>,
    /// How long to wait before resending.
    config: ClientConfig,
    /// The replica believed to be leader: where the next request goes.
    leader: NodeId,
    /// Commands submitted and not yet sent, oldest first.
    queue: VecDeque<C>,
    /// The request sent and not yet answered, if any (H11: at most one).
    outstanding: Option<Outstanding<C>>,
    /// The sequence number of the last request sent; 0 before the first.
    /// Goes up by one per command, never on a resend (H11).
    seq: Seq,
    /// The time of the last call, which no later call may be before (H6).
    now: Ms,
    /// The outputs this client hands back are of type `O`.
    outputs: std::marker::PhantomData<O>,
}

impl<C: Clone, O> GroupClient<C, O> {
    /// A client known to the replicas as `client`, talking to the replicas
    /// at `replicas`. It first believes the first of them is leader.
    ///
    /// # Panics
    /// If `replicas` is empty or has a repeat, or `config` is not valid.
    /// Both are bugs in whoever builds the client.
    #[must_use]
    pub fn new(client: ClientId, replicas: Vec<NodeId>, config: ClientConfig) -> Self {
        config.assert_valid();
        let Some(&first) = replicas.first() else {
            panic!("GroupClient {client}: no replicas to talk to");
        };
        for (i, replica) in replicas.iter().enumerate() {
            assert!(
                !replicas[..i].contains(replica),
                "GroupClient {client}: replica {replica} listed twice"
            );
        }
        Self {
            client,
            replicas,
            config,
            leader: first,
            queue: VecDeque::new(),
            outstanding: None,
            seq: Seq::default(),
            now: Ms(0),
            outputs: std::marker::PhantomData,
        }
    }

    /// Who the replicas know this client as.
    #[must_use]
    pub fn client(&self) -> ClientId {
        self.client
    }

    /// The replicas this client talks to.
    #[must_use]
    pub fn replicas(&self) -> &[NodeId] {
        &self.replicas
    }

    /// The replica it believes is leader, where its next request goes.
    #[must_use]
    pub fn leader(&self) -> NodeId {
        self.leader
    }

    /// The sequence number of the request waiting for an answer, if any.
    #[must_use]
    pub fn outstanding(&self) -> Option<Seq> {
        self.outstanding.as_ref().map(|o| o.request.seq)
    }

    /// How many commands are submitted and not yet sent.
    #[must_use]
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// Whether every command submitted has been answered.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.outstanding.is_none() && self.queue.is_empty()
    }

    /// Add `command` at time `now` behind anything already submitted. If
    /// nothing is outstanding it is sent at once, and the send is returned.
    pub fn submit(&mut self, now: Ms, command: C) -> Vec<ClientEffect<C, O>> {
        self.advance_to(now);
        self.queue.push_back(command);
        self.send_next()
    }

    /// Handle one input at time `now` and return what the holder should do.
    ///
    /// # Panics
    /// If `now` is before the time of an earlier call (H6), or a reply comes
    /// from a node that is not one of its replicas (H13). Both are bugs in
    /// the holder or the sender.
    pub fn step(&mut self, now: Ms, input: ClientInput<O>) -> Vec<ClientEffect<C, O>> {
        self.advance_to(now);
        match input {
            ClientInput::Wake => self.time_out(),
            ClientInput::Reply { from, reply } => {
                // H13
                assert!(
                    self.replicas.contains(&from),
                    "GroupClient {}: H13: reply from {from}, not one of its replicas",
                    self.client
                );
                match reply {
                    ClientReply::Done { seq, outputs } => self.done(from, seq, outputs),
                    ClientReply::NotLeader { hint } => self.not_leader(from, hint),
                }
            }
        }
    }

    /// When the holder should next hand it [`ClientInput::Wake`]: the time
    /// to resend the outstanding request, if there is one. A pure read.
    #[must_use]
    pub fn next_wake(&self) -> Option<Ms> {
        self.outstanding.as_ref().map(|o| o.resend_at)
    }

    /// Move the client's time on to `now`.
    fn advance_to(&mut self, now: Ms) {
        // H6
        assert!(
            now >= self.now,
            "GroupClient {}: H6: called at {now} ms after a call at {} ms",
            self.client,
            self.now
        );
        self.now = now;
    }

    /// If nothing is outstanding, send the oldest queued command as the next
    /// request.
    fn send_next(&mut self) -> Vec<ClientEffect<C, O>> {
        if self.outstanding.is_some() {
            return Vec::new();
        }
        let Some(command) = self.queue.pop_front() else {
            return Vec::new();
        };
        self.seq = self.seq.next();
        let request = Request {
            client: self.client,
            seq: self.seq,
            command,
        };
        self.send(request, Vec::new())
    }

    /// Send `request` to the replica believed to be leader, and wait for an
    /// answer until the resend timeout. `refused` are the replicas that
    /// have refused it in this round (see [`Outstanding::refused`]).
    fn send(&mut self, request: Request<C>, refused: Vec<NodeId>) -> Vec<ClientEffect<C, O>> {
        // H11: at most one request outstanding, and it carries the last
        // sequence number given out.
        assert!(
            self.outstanding.is_none() && request.seq == self.seq,
            "GroupClient {}: H11: sending {:?} with {:?} outstanding",
            self.client,
            request.seq,
            self.outstanding()
        );
        let to = self.leader;
        let effect = ClientEffect::Send {
            to,
            request: request.clone(),
        };
        self.outstanding = Some(Outstanding {
            request,
            sent_to: to,
            resend_at: self.now + self.config.resend_timeout,
            refused,
            waiting: false,
        });
        vec![effect]
    }

    /// Send the outstanding request again, unchanged, to the replica now
    /// believed to be leader. If `keep_refused`, the round of refusals goes
    /// on; otherwise a new one starts.
    fn resend(&mut self, keep_refused: bool) -> Vec<ClientEffect<C, O>> {
        let Some(outstanding) = self.outstanding.take() else {
            return Vec::new();
        };
        let refused = if keep_refused {
            outstanding.refused
        } else {
            Vec::new()
        };
        self.send(outstanding.request, refused)
    }

    /// The replica after `replica` in the list, wrapping round.
    fn after(&self, replica: NodeId) -> NodeId {
        let i = self
            .replicas
            .iter()
            .position(|&r| r == replica)
            .expect("the client only ever targets its own replicas");
        self.replicas[(i + 1) % self.replicas.len()]
    }

    /// A wake: if the outstanding request has waited its full timeout, send
    /// it again to a different replica, and start a new round of refusals.
    /// An early wake does nothing.
    fn time_out(&mut self) -> Vec<ClientEffect<C, O>> {
        let Some(outstanding) = &self.outstanding else {
            return Vec::new();
        };
        if self.now < outstanding.resend_at {
            return Vec::new();
        }
        self.leader = self.after(outstanding.sent_to);
        // Switch 10 (spec ticket E4): send it again as if it were new,
        // unless the replica it was last sent to refused it (then it waited
        // because every replica had), so that it was never taken.
        #[cfg(feature = "mistakes")]
        if crate::mistakes::made(crate::mistakes::Mistake::NewSeqOnResend)
            && let Some(outstanding) = &mut self.outstanding
            && !outstanding.waiting
        {
            self.seq = self.seq.next();
            outstanding.request.seq = self.seq;
        }
        self.resend(false)
    }

    /// `from` answered request `seq` with `outputs`. If that is the request
    /// outstanding, hand the outputs back and send the next command; `from`
    /// is evidently leader. Any other `seq` is an answer to a copy of an
    /// earlier request, and is ignored.
    fn done(&mut self, from: NodeId, seq: Seq, outputs: Vec<O>) -> Vec<ClientEffect<C, O>> {
        if self.outstanding() != Some(seq) {
            return Vec::new();
        }
        self.outstanding = None;
        self.leader = from;
        let mut effects = vec![ClientEffect::Done { seq, outputs }];
        effects.extend(self.send_next());
        effects
    }

    /// `from` refused the outstanding request because it is not leader.
    /// Follow its hint if it gave one, and send the request there at once.
    /// With no hint, send it at once to the next replica, unless every
    /// replica has refused it since it was last sent on a timeout: then
    /// there is most likely no leader yet, and it waits for its resend
    /// timeout (already set) rather than go round them again as fast as
    /// the network carries messages.
    ///
    /// A refusal names no request, so only one from the replica the request
    /// was last sent to counts. Any other is a late answer to an earlier
    /// send, and resending on it could put a second copy in flight.
    fn not_leader(&mut self, from: NodeId, hint: Option<NodeId>) -> Vec<ClientEffect<C, O>> {
        let Some(outstanding) = &mut self.outstanding else {
            return Vec::new();
        };
        if outstanding.sent_to != from {
            return Vec::new();
        }
        if !outstanding.refused.contains(&from) {
            outstanding.refused.push(from);
        }
        // A replica never names itself (O8), and names only replicas of its
        // own group; a hint that does not help is treated as none.
        match hint {
            Some(hint) if hint != from && self.replicas.contains(&hint) => self.leader = hint,
            _ if outstanding.refused.len() == self.replicas.len() => {
                outstanding.waiting = true;
                return Vec::new();
            }
            _ => self.leader = self.after(from),
        }
        self.resend(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Client = GroupClient<&'static str, u32>;

    const CONFIG: ClientConfig = ClientConfig {
        resend_timeout: Ms(100),
    };

    fn client() -> Client {
        GroupClient::new(ClientId(7), [1, 2, 3].map(NodeId).to_vec(), CONFIG)
    }

    /// The `n`th sequence number, counting from 1.
    fn seq(n: u32) -> Seq {
        (0..n).fold(Seq::default(), |s, _| s.next())
    }

    fn send(to: u32, n: u32, command: &'static str) -> ClientEffect<&'static str, u32> {
        ClientEffect::Send {
            to: NodeId(to),
            request: Request {
                client: ClientId(7),
                seq: seq(n),
                command,
            },
        }
    }

    fn done(from: u32, n: u32, outputs: Vec<u32>) -> ClientInput<u32> {
        ClientInput::Reply {
            from: NodeId(from),
            reply: ClientReply::Done {
                seq: seq(n),
                outputs,
            },
        }
    }

    fn not_leader(from: u32, hint: Option<u32>) -> ClientInput<u32> {
        ClientInput::Reply {
            from: NodeId(from),
            reply: ClientReply::NotLeader {
                hint: hint.map(NodeId),
            },
        }
    }

    #[test]
    fn a_new_client_is_idle_and_needs_no_wake() {
        let c = client();
        assert!(c.is_idle());
        assert_eq!(c.next_wake(), None);
        assert_eq!(c.outstanding(), None);
        assert_eq!(c.leader(), NodeId(1));
        assert_eq!(c.client(), ClientId(7));
        assert_eq!(c.replicas(), [1, 2, 3].map(NodeId));
    }

    #[test]
    fn the_first_command_goes_at_once_to_the_first_replica_as_seq_1() {
        let mut c = client();
        assert_eq!(c.submit(Ms(10), "a"), [send(1, 1, "a")]);
        assert_eq!(c.outstanding(), Some(seq(1)));
        assert_eq!(c.next_wake(), Some(Ms(110)));
        assert!(!c.is_idle());
    }

    #[test]
    fn one_request_at_a_time_and_answers_in_order() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        // Queued behind "a", not sent.
        assert_eq!(c.submit(Ms(1), "b"), []);
        assert_eq!(c.submit(Ms(2), "c"), []);
        assert_eq!(c.queued(), 2);
        assert_eq!(
            c.step(Ms(5), done(1, 1, vec![10])),
            [
                ClientEffect::Done {
                    seq: seq(1),
                    outputs: vec![10]
                },
                send(1, 2, "b")
            ]
        );
        assert_eq!(c.next_wake(), Some(Ms(105)));
        assert_eq!(
            c.step(Ms(9), done(1, 2, vec![])),
            [
                ClientEffect::Done {
                    seq: seq(2),
                    outputs: vec![]
                },
                send(1, 3, "c")
            ]
        );
        let _ = c.step(Ms(12), done(1, 3, vec![30, 31]));
        assert!(c.is_idle());
        assert_eq!(c.next_wake(), None);
    }

    #[test]
    fn a_refusal_with_a_hint_is_followed_at_once() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        assert_eq!(c.step(Ms(5), not_leader(1, Some(3))), [send(3, 1, "a")]);
        assert_eq!(c.leader(), NodeId(3));
        assert_eq!(c.next_wake(), Some(Ms(105)));
    }

    #[test]
    fn a_refusal_with_no_hint_moves_on_to_the_next_replica() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        assert_eq!(c.step(Ms(5), not_leader(1, None)), [send(2, 1, "a")]);
        assert_eq!(c.step(Ms(6), not_leader(2, None)), [send(3, 1, "a")]);
        assert_eq!(c.next_wake(), Some(Ms(106)));
    }

    #[test]
    fn once_every_replica_has_refused_with_no_hint_it_waits_for_the_timeout() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        let _ = c.step(Ms(5), not_leader(1, None));
        let _ = c.step(Ms(6), not_leader(2, None));
        // The last of them refuses too: no going round again at once.
        assert_eq!(c.step(Ms(7), not_leader(3, None)), []);
        assert_eq!(c.outstanding(), Some(seq(1)));
        assert_eq!(c.next_wake(), Some(Ms(106)), "the timer set when sent to 3");
        // A repeat of that refusal changes nothing either.
        assert_eq!(c.step(Ms(8), not_leader(3, None)), []);
        assert_eq!(c.step(Ms(105), ClientInput::Wake), []);
        // On the timeout it wraps round, and a new round of refusals starts.
        assert_eq!(c.step(Ms(106), ClientInput::Wake), [send(1, 1, "a")]);
        assert_eq!(c.step(Ms(110), not_leader(1, None)), [send(2, 1, "a")]);
    }

    #[test]
    fn a_hint_is_followed_at_once_even_after_every_replica_has_refused() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        let _ = c.step(Ms(5), not_leader(1, None));
        let _ = c.step(Ms(6), not_leader(2, Some(3)));
        // All three have refused, but 3 named 2, so 2 is tried again.
        assert_eq!(c.step(Ms(7), not_leader(3, Some(2))), [send(2, 1, "a")]);
        // Without a hint this time, it waits.
        assert_eq!(c.step(Ms(8), not_leader(2, None)), []);
        assert_eq!(c.next_wake(), Some(Ms(107)));
    }

    #[test]
    fn a_useless_hint_counts_as_none() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        // Names itself, then a stranger.
        assert_eq!(c.step(Ms(5), not_leader(1, Some(1))), [send(2, 1, "a")]);
        assert_eq!(c.step(Ms(6), not_leader(2, Some(9))), [send(3, 1, "a")]);
    }

    #[test]
    fn a_refusal_from_a_replica_it_did_not_last_send_to_is_ignored() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        let _ = c.step(Ms(5), not_leader(1, Some(2)));
        // A late or repeated refusal from replica 1.
        assert_eq!(c.step(Ms(6), not_leader(1, None)), []);
        assert_eq!(c.leader(), NodeId(2));
        assert_eq!(c.next_wake(), Some(Ms(105)));
    }

    #[test]
    fn with_no_answer_it_resends_the_same_request_to_another_replica() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        // Early: nothing.
        assert_eq!(c.step(Ms(99), ClientInput::Wake), []);
        assert_eq!(c.step(Ms(100), ClientInput::Wake), [send(2, 1, "a")]);
        assert_eq!(c.next_wake(), Some(Ms(200)));
        // A late wake is as good as one on time.
        assert_eq!(c.step(Ms(250), ClientInput::Wake), [send(3, 1, "a")]);
        assert_eq!(c.next_wake(), Some(Ms(350)));
    }

    #[test]
    fn a_wake_with_nothing_outstanding_does_nothing() {
        let mut c = client();
        assert_eq!(c.step(Ms(500), ClientInput::Wake), []);
        assert!(c.is_idle());
    }

    #[test]
    fn an_answer_from_any_replica_counts_and_makes_it_the_leader() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        let _ = c.submit(Ms(0), "b");
        let _ = c.step(Ms(100), ClientInput::Wake);
        // Replica 1 answers the first send after all.
        let effects = c.step(Ms(101), done(1, 1, vec![1]));
        assert_eq!(effects[1], send(1, 2, "b"));
        assert_eq!(c.leader(), NodeId(1));
    }

    #[test]
    fn answers_to_other_requests_are_ignored() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        let _ = c.submit(Ms(0), "b");
        let _ = c.step(Ms(5), done(1, 1, vec![1]));
        // A second answer to request 1, from a copy of it, and one from the
        // future.
        assert_eq!(c.step(Ms(6), done(2, 1, vec![1])), []);
        assert_eq!(c.step(Ms(7), done(1, 3, vec![3])), []);
        assert_eq!(c.outstanding(), Some(seq(2)));
        // Nothing outstanding at all.
        let _ = c.step(Ms(8), done(1, 2, vec![2]));
        assert_eq!(c.step(Ms(9), done(1, 2, vec![2])), []);
        assert_eq!(c.step(Ms(9), not_leader(1, None)), []);
        assert!(c.is_idle());
    }

    #[test]
    fn a_single_replica_is_always_tried_again() {
        let mut c: Client = GroupClient::new(ClientId(1), vec![NodeId(4)], CONFIG);
        let _ = c.submit(Ms(0), "a");
        let send4 = ClientEffect::Send {
            to: NodeId(4),
            request: Request {
                client: ClientId(1),
                seq: seq(1),
                command: "a",
            },
        };
        // It refuses with no hint: every replica has, so it waits for the
        // timeout, and then tries the same one again.
        assert_eq!(c.step(Ms(1), not_leader(4, None)), []);
        assert_eq!(c.next_wake(), Some(Ms(100)));
        assert_eq!(c.step(Ms(100), ClientInput::Wake), [send4]);
    }

    #[test]
    #[should_panic(expected = "H13")]
    fn a_reply_from_a_stranger_fails_loudly() {
        let mut c = client();
        let _ = c.submit(Ms(0), "a");
        let _ = c.step(Ms(5), done(9, 1, vec![]));
    }

    #[test]
    #[should_panic(expected = "H6")]
    fn time_never_goes_back() {
        let mut c = client();
        let _ = c.submit(Ms(10), "a");
        let _ = c.step(Ms(9), ClientInput::Wake);
    }

    #[test]
    #[should_panic(expected = "no replicas")]
    fn a_client_needs_a_replica() {
        let _: Client = GroupClient::new(ClientId(1), Vec::new(), CONFIG);
    }

    #[test]
    #[should_panic(expected = "listed twice")]
    fn a_replica_is_listed_once() {
        let _: Client = GroupClient::new(ClientId(1), [1, 2, 1].map(NodeId).to_vec(), CONFIG);
    }

    #[test]
    #[should_panic(expected = "resend_timeout is zero")]
    fn a_zero_timeout_is_refused() {
        let config = ClientConfig {
            resend_timeout: Ms(0),
        };
        let _: Client = GroupClient::new(ClientId(1), vec![NodeId(1)], config);
    }
}
