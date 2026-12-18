//! A group client and three replicas, with the test carrying every message
//! between them by hand: no host and no simulation (Phase 2 spec, ticket
//! D3). The client gets commands agreed and their outputs back, and
//! survives being refused by a follower and losing a reply.
//!
//! Messages are delivered in the order they were sent, at the moment they
//! were sent. Time moves only when nothing is in flight: to the next time a
//! replica or the client asked to be woken.
use std::collections::{BTreeMap, VecDeque};

use airport::{Airport, AirportConfig, Command, Output};
use det::{ClientId, Config, Durable, Ms, NodeId, Rng, Role, Term, seq::Seq};
use node::{
    AirportMessage, ClientConfig, ClientEffect, ClientInput, Effect, GroupClient, Input, Node,
    Replica,
    message::{ClientReply, Message},
};

/// The address the client's holder sends from.
const HOLDER: NodeId = NodeId(10);

/// How long the client waits for an answer before resending.
const RESEND: Ms = Ms(400);

type Client = GroupClient<Command, Output>;

/// Three replicas and the messages in flight between them and the client's
/// holder.
struct Hand {
    /// The time now.
    now: Ms,
    /// The replicas, by address.
    replicas: BTreeMap<NodeId, Replica>,
    /// Messages sent and not yet delivered, oldest first: sender, address,
    /// message.
    in_flight: VecDeque<(NodeId, NodeId, AirportMessage)>,
    /// Every `Done` the client has emitted, in order.
    done: Vec<(Seq, Vec<Output>)>,
}

/// The `n`th sequence number, counting from 1.
fn seq(n: u32) -> Seq {
    (0..n).fold(Seq::default(), |s, _| s.next())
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

impl Hand {
    /// Three brand new replicas at time 0, their generators from `seed`.
    fn new(seed: u64) -> Self {
        let ids = [1, 2, 3].map(NodeId);
        let replicas = ids
            .iter()
            .map(|&id| {
                let peers = ids.iter().copied().filter(|&p| p != id).collect();
                let replica = Replica::new(
                    id,
                    peers,
                    Config::default(),
                    AirportConfig::single_runway(),
                    Durable::new(Term(0), None, Vec::new()),
                    Rng::new(seed * 10 + u64::from(id.0)),
                    Ms(0),
                )
                .unwrap();
                (id, replica)
            })
            .collect();
        Self {
            now: Ms(0),
            replicas,
            in_flight: VecDeque::new(),
            done: Vec::new(),
        }
    }

    /// The one leader, if there is exactly one.
    fn leader(&self) -> Option<NodeId> {
        let mut leaders = self
            .replicas
            .values()
            .filter(|r| r.status().role == Role::Leader);
        let leader = leaders.next()?.id();
        leaders.next().is_none().then_some(leader)
    }

    /// Put what replica `from` wants sent in flight.
    fn sent_by(&mut self, from: NodeId, effects: Vec<Effect<AirportMessage>>) {
        for Effect::Send { to, message } in effects {
            self.in_flight.push_back((from, to, message));
        }
    }

    /// Carry out what the client asks of its holder: put its requests in
    /// flight from the holder, and keep its `Done`s.
    fn client_did(&mut self, effects: Vec<ClientEffect<Command, Output>>) {
        for effect in effects {
            match effect {
                ClientEffect::Send { to, request } => {
                    self.in_flight
                        .push_back((HOLDER, to, Message::Request(request)));
                }
                ClientEffect::Done { seq, outputs } => self.done.push((seq, outputs)),
            }
        }
    }

    /// Deliver everything in flight, including what the deliveries send.
    /// A reply to the holder goes to `client`, unless `throw_away` says to
    /// drop it.
    fn deliver_all(
        &mut self,
        mut client: Option<&mut Client>,
        throw_away: &mut dyn FnMut(NodeId, &ClientReply<Output>) -> bool,
    ) {
        while let Some((from, to, message)) = self.in_flight.pop_front() {
            if to == HOLDER {
                let Message::Reply(reply) = message else {
                    panic!("only replies are sent to the client's holder");
                };
                if throw_away(from, &reply) {
                    continue;
                }
                let client = client.as_deref_mut().expect("a reply needs a client");
                let effects = client.step(self.now, ClientInput::Reply { from, reply });
                self.client_did(effects);
            } else {
                let replica = self.replicas.get_mut(&to).unwrap();
                let effects = replica.step(self.now, Input::Message { from, message });
                self.sent_by(to, effects);
            }
        }
    }

    /// Move time on to the earliest wake anyone asked for, and wake
    /// everyone due then.
    fn wake_next(&mut self, client: &mut Option<&mut Client>) {
        let replica_wakes = self.replicas.values().filter_map(Node::next_wake);
        let client_wake = client.as_ref().and_then(|c| c.next_wake());
        let next = replica_wakes
            .chain(client_wake)
            .min()
            .expect("someone waits");
        assert!(next >= self.now);
        self.now = next;
        let due: Vec<NodeId> = self
            .replicas
            .values()
            .filter(|r| r.next_wake() == Some(next))
            .map(Node::id)
            .collect();
        for id in due {
            let effects = self.replicas.get_mut(&id).unwrap().step(next, Input::Wake);
            self.sent_by(id, effects);
        }
        if let Some(client) = client
            && client.next_wake() == Some(next)
        {
            let effects = client.step(next, ClientInput::Wake);
            self.client_did(effects);
        }
    }

    /// Run with no client until the replicas have one leader.
    fn elect(&mut self) -> NodeId {
        while self.now < Ms(5_000) {
            self.deliver_all(None, &mut |_, _| false);
            if let Some(leader) = self.leader() {
                return leader;
            }
            self.wake_next(&mut None);
        }
        panic!("no leader by 5 s");
    }

    /// Run until the client has emitted `count` `Done`s in all, dropping
    /// the replies `throw_away` picks.
    fn run_until_done(
        &mut self,
        client: &mut Client,
        count: usize,
        throw_away: &mut dyn FnMut(NodeId, &ClientReply<Output>) -> bool,
    ) {
        let deadline = self.now + Ms(10_000);
        loop {
            self.deliver_all(Some(&mut *client), throw_away);
            if self.done.len() >= count {
                return;
            }
            assert!(self.now < deadline, "no answer by {deadline}");
            self.wake_next(&mut Some(&mut *client));
        }
    }

    /// The fingerprint of every replica's airport, once all have applied
    /// the same positions and agree on their own fingerprint after them.
    fn agreed_fingerprint(&self) -> u64 {
        let applied: Vec<_> = self.replicas.values().map(Replica::last_applied).collect();
        assert!(
            applied.windows(2).all(|w| w[0] == w[1]),
            "the replicas differ: {applied:?}"
        );
        let airports: Vec<u64> = self
            .replicas
            .values()
            .map(|r| r.airport().fingerprint())
            .collect();
        assert!(airports.windows(2).all(|w| w[0] == w[1]));
        airports[0]
    }
}

/// The client, talking to the replicas with `first` listed first, so that
/// it sends its first request there.
fn client_starting_at(first: NodeId) -> Client {
    let mut replicas = vec![first];
    replicas.extend([1, 2, 3].map(NodeId).into_iter().filter(|&r| r != first));
    let config = ClientConfig {
        resend_timeout: RESEND,
    };
    GroupClient::new(ClientId(1), replicas, config)
}

/// Run for one heartbeat, so the followers learn the leader's commit
/// position and apply up to it.
fn heartbeat(hand: &mut Hand, client: &mut Client) {
    let until = hand.now + Config::default().heartbeat_interval;
    while hand.now < until {
        hand.wake_next(&mut Some(&mut *client));
        hand.deliver_all(Some(&mut *client), &mut |_, _| false);
    }
}

#[test]
fn a_command_is_agreed_after_a_follower_refuses_it() {
    for seed in 0..5 {
        let mut hand = Hand::new(seed);
        let leader = hand.elect();
        let follower = [1, 2, 3]
            .map(NodeId)
            .into_iter()
            .find(|&r| r != leader)
            .unwrap();
        let mut client = client_starting_at(follower);

        let mut refusals = Vec::new();
        let effects = client.submit(hand.now, landing("BA1"));
        assert_eq!(effects.len(), 1, "seed {seed}");
        hand.client_did(effects);
        hand.run_until_done(&mut client, 1, &mut |from, reply| {
            if let ClientReply::NotLeader { hint } = reply {
                refusals.push((from, *hint));
            }
            false
        });
        // Refused by the follower, which knew the leader from its heartbeats.
        assert_eq!(refusals, [(follower, Some(leader))], "seed {seed}");
        assert_eq!(client.leader(), leader);

        let mut expected = Airport::new(AirportConfig::single_runway()).unwrap();
        let outputs = expected.apply(&landing("BA1"));
        assert!(!outputs.is_empty());
        assert_eq!(hand.done, [(seq(1), outputs)], "seed {seed}");
        assert!(client.is_idle());

        heartbeat(&mut hand, &mut client);
        assert_eq!(
            hand.agreed_fingerprint(),
            expected.fingerprint(),
            "seed {seed}"
        );
        assert_eq!(hand.done.len(), 1, "seed {seed}: one Done per command");
    }
}

#[test]
fn several_commands_come_back_in_order() {
    let mut hand = Hand::new(1);
    let leader = hand.elect();
    let mut client = client_starting_at(leader);
    let commands = [
        landing("BA1"),
        landing("AF2"),
        Command::AdvanceTime { now_ms: 600_000 },
        landing("BA1"),
    ];
    let mut expected = Airport::new(AirportConfig::single_runway()).unwrap();
    let mut answers = Vec::new();
    for (n, command) in commands.iter().enumerate() {
        answers.push((seq(u32::try_from(n).unwrap() + 1), expected.apply(command)));
        let effects = client.submit(hand.now, command.clone());
        // Only the first goes at once; the rest wait their turn.
        assert_eq!(effects.len(), usize::from(n == 0));
        hand.client_did(effects);
    }
    hand.run_until_done(&mut client, commands.len(), &mut |_, _| false);
    assert_eq!(hand.done, answers);
    heartbeat(&mut hand, &mut client);
    assert_eq!(hand.agreed_fingerprint(), expected.fingerprint());
}

#[test]
fn a_lost_refusal_is_made_up_for_by_the_resend_timeout() {
    for seed in 0..5 {
        let mut hand = Hand::new(seed);
        let leader = hand.elect();
        // The leader is the client's last choice, so the first two replicas
        // it tries are followers.
        let order: Vec<NodeId> = [1, 2, 3]
            .map(NodeId)
            .into_iter()
            .filter(|&r| r != leader)
            .chain([leader])
            .collect();
        let config = ClientConfig {
            resend_timeout: RESEND,
        };
        let mut client = GroupClient::new(ClientId(1), order.clone(), config);
        let sent_at = hand.now;
        hand.client_did(client.submit(sent_at, landing("BA1")));

        // The first follower's refusal is thrown away.
        let mut thrown = 0;
        hand.run_until_done(&mut client, 1, &mut |from, reply| {
            let drop = thrown == 0 && from == order[0];
            assert!(matches!(reply, ClientReply::NotLeader { .. }) || !drop);
            thrown += u32::from(drop);
            drop
        });
        assert_eq!(thrown, 1, "seed {seed}");
        // Resent to the next replica after the timeout; it pointed at the
        // leader, which answered.
        assert!(hand.now >= sent_at + RESEND, "seed {seed}");
        let mut expected = Airport::new(AirportConfig::single_runway()).unwrap();
        let outputs = expected.apply(&landing("BA1"));
        assert_eq!(hand.done, [(seq(1), outputs)], "seed {seed}");
        heartbeat(&mut hand, &mut client);
        assert_eq!(
            hand.agreed_fingerprint(),
            expected.fingerprint(),
            "seed {seed}"
        );
    }
}

#[test]
fn a_lost_answer_is_resent_and_answered_once() {
    // The first command is the one whose answer is lost. It sets the clock
    // of an empty airport to where it already is, so it says nothing. The
    // resent copy is agreed too, and the replicas apply it only once (ticket
    // D2).
    let commands = [
        Command::AdvanceTime { now_ms: 0 },
        landing("BA1"),
        landing("AF2"),
    ];
    for seed in 0..5 {
        let mut hand = Hand::new(seed);
        let leader = hand.elect();
        let mut client = client_starting_at(leader);
        for command in &commands {
            hand.client_did(client.submit(hand.now, command.clone()));
        }

        // The leader's first answer to request 1 is thrown away.
        let mut thrown = Vec::new();
        hand.run_until_done(&mut client, commands.len(), &mut |from, reply| {
            let drop = thrown.is_empty()
                && matches!(reply, ClientReply::Done { seq: s, .. } if *s == seq(1));
            if drop {
                thrown.push(from);
            }
            drop
        });
        assert_eq!(thrown, [leader], "seed {seed}");

        // Every command answered once, in order.
        let mut expected = Airport::new(AirportConfig::single_runway()).unwrap();
        let answers: Vec<_> = commands
            .iter()
            .zip(1..)
            .map(|(command, n)| (seq(n), expected.apply(command)))
            .collect();
        assert_eq!(hand.done, answers, "seed {seed}");
        assert!(client.is_idle());

        // Request 1 was agreed twice: as first sent, and as resent after the
        // timeout, by way of a follower's refusal.
        heartbeat(&mut hand, &mut client);
        let firsts = hand.replicas[&leader]
            .log()
            .iter()
            .filter(|e| matches!(&e.payload, det::Payload::Command(r) if r.seq == seq(1)))
            .count();
        assert_eq!(firsts, 2, "seed {seed}");
        assert_eq!(
            hand.agreed_fingerprint(),
            expected.fingerprint(),
            "seed {seed}"
        );
    }
}
