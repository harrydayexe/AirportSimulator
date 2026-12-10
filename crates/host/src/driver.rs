//! The [`Driver`]: the node that plays a scenario at an airport's replicas.
//!
//! The driver stands in for the real-world sources of events (radar, pilots,
//! the weather service), which in production would be clients of their own,
//! each holding the same [`GroupClient`]. It is the only node that is not
//! part of the system, so it lives here, in the simulation, and `node` holds
//! nothing a real deployment would not ship.
//!
//! It sends world events only, as commands through its group client. It
//! never crashes a replica or touches the network: faults belong to the
//! [`Sim`]. It has a host like any other node, and its messages cross the
//! `Sim`'s network like any others.
//!
//! [`Sim`]: crate::sim::Sim

use std::fmt;

use airport::{Command, Output};
use det::{ClientId, Ms, NodeId, seq::Seq};
use node::{
    AirportMessage, ClientConfig, ClientEffect, ClientInput, Effect, GroupClient, Input, Node,
    message::Message,
};
use serde::Serialize;

use crate::observe::{self, Observe};

/// A client node that submits a scenario's commands, in order, to the
/// replicas of one airport through its [`GroupClient`], and collects the
/// outputs.
///
/// It hands every command to its client the first time it is stepped, which
/// its first `next_wake` (time 0) makes happen at the start of the run. The
/// client then sends them one at a time.
#[derive(Clone, Debug)]
pub struct Driver {
    /// The driver's address.
    id: NodeId,
    /// Talks to the replicas for it.
    client: GroupClient<Command, Output>,
    /// The scenario's commands not yet handed to the client: all of them
    /// until the first step, none after.
    unsubmitted: Vec<Command>,
    /// How many commands the scenario has.
    commands: usize,
    /// Whether the commands have been handed to the client.
    started: bool,
    /// Every output collected so far, in the order the commands were
    /// submitted.
    outputs: Vec<Output>,
    /// How many commands have been answered.
    answered: usize,
}

impl Driver {
    /// A driver at `id`, known to the replicas as `client`, that will play
    /// `commands` (a scenario's) at the replicas at `replicas`.
    ///
    /// # Panics
    /// If `replicas` is empty or has a repeat, or `config` is not valid
    /// ([`GroupClient::new`]). Both are bugs in whoever builds the run.
    #[must_use]
    pub fn new(
        id: NodeId,
        client: ClientId,
        replicas: Vec<NodeId>,
        config: ClientConfig,
        commands: Vec<Command>,
    ) -> Self {
        Self {
            id,
            client: GroupClient::new(client, replicas, config),
            commands: commands.len(),
            unsubmitted: commands,
            started: false,
            outputs: Vec::new(),
            answered: 0,
        }
    }

    /// Every output collected so far, in order: once the driver is
    /// finished, those of the whole scenario.
    #[must_use]
    pub fn outputs(&self) -> &[Output] {
        &self.outputs
    }

    /// How many of the scenario's commands have been answered.
    #[must_use]
    pub fn answered(&self) -> usize {
        self.answered
    }

    /// How many commands the scenario has.
    #[must_use]
    pub fn commands(&self) -> usize {
        self.commands
    }

    /// Whether every command of the scenario has been answered.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.answered == self.commands
    }

    /// The group client, read-only: whom it believes is leader, and what is
    /// outstanding.
    #[must_use]
    pub fn client(&self) -> &GroupClient<Command, Output> {
        &self.client
    }

    /// Turn what the client asks for into the driver's own effects: its
    /// requests are sent, and its answers collected.
    fn carry(
        &mut self,
        effects: Vec<ClientEffect<Command, Output>>,
    ) -> Vec<Effect<AirportMessage>> {
        let mut sends = Vec::new();
        for effect in effects {
            match effect {
                ClientEffect::Send { to, request } => sends.push(Effect::Send {
                    to,
                    message: Message::Request(request),
                }),
                ClientEffect::Done { outputs, .. } => {
                    self.answered += 1;
                    // H20: never more answers than commands.
                    assert!(
                        self.answered <= self.commands,
                        "driver {}: H20: answer {} to a scenario of {} commands",
                        self.id,
                        self.answered,
                        self.commands
                    );
                    self.outputs.extend(outputs);
                }
            }
        }
        sends
    }
}

impl Node for Driver {
    type Message = AirportMessage;

    /// Nothing: the driver never crashes in Phase 2. A client that survives
    /// its own crash needs its sequence number on disk, which is a problem
    /// for a later phase.
    type Durable = ();

    fn id(&self) -> NodeId {
        self.id
    }

    /// # Panics
    /// If it is handed anything but a replica's reply (H20): only replies
    /// are ever addressed to a client, so anything else is a bug in the
    /// sender.
    fn step(&mut self, now: Ms, input: Input<AirportMessage>) -> Vec<Effect<AirportMessage>> {
        let mut effects = Vec::new();
        if !self.started {
            self.started = true;
            for command in std::mem::take(&mut self.unsubmitted) {
                let submitted = self.client.submit(now, command);
                effects.extend(self.carry(submitted));
            }
        }
        let input = match input {
            Input::Wake => ClientInput::Wake,
            Input::Message {
                from,
                message: Message::Reply(reply),
            } => ClientInput::Reply { from, reply },
            Input::Message {
                from,
                message: Message::Raft(_) | Message::Request(_),
            } => panic!(
                "driver {}: H20: handed a message from {from} that is not a reply",
                self.id
            ),
        };
        let stepped = self.client.step(now, input);
        effects.extend(self.carry(stepped));
        effects
    }

    /// Time 0 until it has started, then its client's resend time.
    fn next_wake(&self) -> Option<Ms> {
        if self.started {
            self.client.next_wake()
        } else {
            Some(Ms(0))
        }
    }
    fn into_durable(self) {}
}

/// What the trace shows of a driver: how far through its scenario it is,
/// the request it is waiting on, and which replica it believes is leader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct DriverView {
    /// Commands answered.
    pub answered: usize,
    /// Commands in the scenario.
    pub commands: usize,
    /// The sequence number of the request sent and not yet answered, if
    /// any.
    pub outstanding: Option<Seq>,
    /// The replica its group client believes is leader, where its next
    /// request goes.
    pub leader: NodeId,
}

impl fmt::Display for DriverView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "answered {} of {} commands, ",
            self.answered, self.commands
        )?;
        match self.outstanding {
            Some(seq) => write!(f, "waiting on {seq:?}, ")?,
            None => f.write_str("waiting on nothing, ")?,
        }
        write!(f, "believes {} leads", self.leader)
    }
}

impl Observe for Driver {
    type View = DriverView;

    fn view(&self) -> DriverView {
        DriverView {
            answered: self.answered,
            commands: self.commands,
            outstanding: self.client.outstanding(),
            leader: self.client.leader(),
        }
    }

    fn describe(message: &AirportMessage) -> String {
        observe::describe(message)
    }

    fn is_client(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use node::message::{ClientReply, Request};

    use super::*;

    const CLIENT: ClientId = ClientId(5);

    fn driver(commands: Vec<Command>) -> Driver {
        Driver::new(
            NodeId(0),
            CLIENT,
            vec![NodeId(1), NodeId(2)],
            ClientConfig::default(),
            commands,
        )
    }

    fn tick(now_ms: u64) -> Command {
        Command::AdvanceTime { now_ms }
    }

    fn request(n: u64, to: u32) -> Effect<AirportMessage> {
        let seq = (0..n).fold(Seq::default(), |s, _| s.next());
        Effect::Send {
            to: NodeId(to),
            message: Message::Request(Request {
                client: CLIENT,
                seq,
                command: tick(n * 10),
            }),
        }
    }

    fn done(from: u32, n: u64) -> Input<AirportMessage> {
        Input::Message {
            from: NodeId(from),
            message: Message::Reply(ClientReply::Done {
                seq: (0..n).fold(Seq::default(), |s, _| s.next()),
                outputs: Vec::new(),
            }),
        }
    }

    #[test]
    fn it_starts_at_time_0_and_sends_the_first_command() {
        let mut d = driver(vec![tick(10), tick(20)]);
        assert_eq!(d.next_wake(), Some(Ms(0)));
        assert_eq!(d.step(Ms(0), Input::Wake), [request(1, 1)]);
        assert_eq!(d.client().queued(), 1);
        assert_eq!(d.next_wake(), Some(ClientConfig::default().resend_timeout));
        assert_eq!(
            d.view(),
            DriverView {
                answered: 0,
                commands: 2,
                outstanding: Some(Seq::default().next()),
                leader: NodeId(1),
            }
        );
        assert_eq!(
            d.view().to_string(),
            "answered 0 of 2 commands, waiting on Seq(1), believes 1 leads"
        );
        assert!(d.is_client());
    }

    #[test]
    fn it_collects_answers_in_order_and_then_is_finished() {
        let mut d = driver(vec![tick(10), tick(20)]);
        let _ = d.step(Ms(0), Input::Wake);
        assert_eq!(d.step(Ms(9), done(1, 1)), [request(2, 1)]);
        assert_eq!(d.answered(), 1);
        assert!(!d.is_finished());
        assert_eq!(d.step(Ms(19), done(1, 2)), []);
        assert!(d.is_finished());
        assert_eq!(d.next_wake(), None);
        assert_eq!(
            d.view().to_string(),
            "answered 2 of 2 commands, waiting on nothing, believes 1 leads"
        );
    }

    #[test]
    fn an_empty_scenario_is_finished_from_the_start() {
        let mut d = driver(Vec::new());
        assert!(d.is_finished());
        assert_eq!(d.step(Ms(0), Input::Wake), []);
        assert_eq!(d.next_wake(), None);
    }

    #[test]
    #[should_panic(expected = "H20")]
    fn a_request_sent_to_the_driver_fails_loudly() {
        let mut d = driver(vec![tick(10)]);
        let _ = d.step(
            Ms(0),
            Input::Message {
                from: NodeId(1),
                message: Message::Request(Request {
                    client: CLIENT,
                    seq: Seq::default().next(),
                    command: tick(1),
                }),
            },
        );
    }
}
