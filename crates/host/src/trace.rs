//! The [`Trace`]: everything a [`Sim`] did, in order.
//!
//! The trace is the `Sim`'s. Nodes never write to it: the `Sim` records what
//! it hands them, what they send, and what their read-only accessors show
//! after each step (through [`Observe`]), and the faults it applies to them,
//! such as crashes. Every later ticket that makes something new happen in a
//! run (lost messages, blocked links) adds its own variant to [`TraceEvent`].
//!
//! A trace prints as readable lines (its `Display`) or as JSON
//! ([`Trace::to_json`]), one object per record.
//!
//! [`Sim`]: crate::sim::Sim
//! [`Observe`]: crate::observe::Observe

use std::fmt;

use det::{Index, Ms, NodeId};
use serde::{Serialize, Serializer};

/// One thing the `Sim` did or saw. `V` is what the nodes' views look like
/// (`Observe::View`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum TraceEvent<V> {
    /// A node asked for a message to be sent, and the `Sim` put it on the
    /// network.
    Sent {
        /// The sender.
        from: NodeId,
        /// The address it was sent to.
        to: NodeId,
        /// What the message was, in one line.
        message: String,
    },
    /// The `Sim` handed a message to the node it was addressed to.
    Delivered {
        /// The sender.
        from: NodeId,
        /// The node it was handed to.
        to: NodeId,
        /// What the message was, in one line.
        message: String,
    },
    /// A client (the scenario driver) sent a request to a replica, and the
    /// `Sim` put it on the network. Recorded in place of `Sent` for every
    /// message a client sends.
    Requested {
        /// The client.
        from: NodeId,
        /// The replica it was sent to.
        to: NodeId,
        /// What the request was, in one line.
        message: String,
    },
    /// The `Sim` handed a client a replica's reply. Recorded in place of
    /// `Delivered` for every message handed to a client.
    Received {
        /// The replica that replied.
        from: NodeId,
        /// The client.
        to: NodeId,
        /// What the reply was, in one line.
        message: String,
    },
    /// The `Sim` woke a node at a time it had asked for. The node may find it
    /// has nothing to do, if it has since asked for another time.
    Woken {
        /// The node woken.
        node: NodeId,
    },
    /// A node applied the entry at a log position: for a replica, to its
    /// airport. One record per position, in order.
    Applied {
        /// The node that applied it.
        node: NodeId,
        /// The entry's position in the log.
        index: Index,
        /// The node's fingerprint straight after.
        fingerprint: Fingerprint,
    },
    /// A node crashed: its host kept its durable state and threw the rest
    /// away. Nothing reaches it until it is restarted.
    Crashed {
        /// The node that crashed.
        node: NodeId,
    },
    /// A crashed node was built again from the durable state its host kept.
    Restarted {
        /// The node restarted.
        node: NodeId,
        /// Which life it is now in: 1 after its first restart.
        life: u32,
    },
    /// A message was dropped: lost on the way as it was sent, or, when it
    /// fell due, found its link blocked or the node it was addressed to
    /// crashed. With `Delivered` and `Received`, this closes every copy of
    /// a message the network sends: each `Sent` or `Requested` is followed
    /// by one of the three, and by one more if it is `Duplicated`, unless
    /// the run ends first.
    Dropped {
        /// The sender.
        from: NodeId,
        /// The address it was sent to.
        to: NodeId,
        /// What the message was, in one line.
        message: String,
        /// Why it was dropped.
        why: DropReason,
    },
    /// The network will deliver a message a second time, after a delay of
    /// its own. Recorded straight after the message was sent.
    Duplicated {
        /// The sender.
        from: NodeId,
        /// The address it was sent to.
        to: NodeId,
        /// What the message was, in one line.
        message: String,
    },
    /// The link from one node to another was blocked: messages on it are
    /// dropped when they fall due. The other direction is untouched.
    Blocked {
        /// The sending end of the link.
        from: NodeId,
        /// The receiving end.
        to: NodeId,
    },
    /// A blocked link was opened again.
    Unblocked {
        /// The sending end of the link.
        from: NodeId,
        /// The receiving end.
        to: NodeId,
    },
    /// The end of a fault schedule: every crashed node is restarted, every
    /// link opened and the network made calm. Each restart and each link
    /// opened follows as a record of its own.
    Healed,
    /// After a step, a node's view differed from the one before: for a
    /// replica, any of its role, election term, last log position, commit
    /// position, applied position or fingerprint changed.
    Changed {
        /// The node that changed.
        node: NodeId,
        /// Its view after the step.
        view: V,
    },
}

impl<V: fmt::Display> fmt::Display for TraceEvent<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TraceEvent::Sent { from, to, message } => {
                write!(f, "node {from} -> node {to}  sent {message}")
            }
            TraceEvent::Delivered { from, to, message } => {
                write!(f, "node {from} -> node {to}  delivered {message}")
            }
            TraceEvent::Requested { from, to, message } => {
                write!(f, "node {from} -> node {to}  requested {message}")
            }
            TraceEvent::Received { from, to, message } => {
                write!(f, "node {from} -> node {to}  received {message}")
            }
            TraceEvent::Woken { node } => write!(f, "node {node} woken"),
            TraceEvent::Applied {
                node,
                index,
                fingerprint,
            } => write!(
                f,
                "node {node} applied entry {index}, fingerprint {fingerprint}"
            ),
            TraceEvent::Crashed { node } => write!(f, "node {node} crashed"),
            TraceEvent::Restarted { node, life } => {
                write!(f, "node {node} restarted, life {life}")
            }
            TraceEvent::Dropped {
                from,
                to,
                message,
                why,
            } => write!(f, "node {from} -> node {to}  dropped ({why}) {message}"),
            TraceEvent::Duplicated { from, to, message } => {
                write!(f, "node {from} -> node {to}  duplicated {message}")
            }
            TraceEvent::Blocked { from, to } => {
                write!(f, "link node {from} -> node {to} blocked")
            }
            TraceEvent::Unblocked { from, to } => {
                write!(f, "link node {from} -> node {to} unblocked")
            }
            TraceEvent::Healed => {
                f.write_str("healed: every node up, every link open, network calm")
            }
            TraceEvent::Changed { node, view } => write!(f, "node {node} is now {view}"),
        }
    }
}

/// Why the network dropped a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DropReason {
    /// Lost on the way, by chance, as it was sent.
    Lost,
    /// Its link was blocked when it fell due.
    Blocked,
    /// The node it was addressed to was crashed when it fell due, so its
    /// host dropped it.
    Crashed,
}

impl fmt::Display for DropReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DropReason::Lost => "lost",
            DropReason::Blocked => "link blocked",
            DropReason::Crashed => "receiver crashed",
        })
    }
}

/// A node's fingerprint as the trace writes it: 16 hexadecimal digits, in
/// its lines and in JSON alike, like a run's final fingerprint. JSON numbers
/// would not do, since a browser cannot hold every 64-bit number exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fingerprint(pub u64);

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// One line of the trace: an event and the simulated time it happened at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Record<V> {
    /// The simulated time.
    pub at: Ms,
    /// What happened.
    #[serde(flatten)]
    pub event: TraceEvent<V>,
}

impl<V: fmt::Display> fmt::Display for Record<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:>9} ms  {}", self.at, self.event)
    }
}

/// Everything a `Sim` did while tracing was on, oldest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Trace<V> {
    /// The records, in the order they happened.
    records: Vec<Record<V>>,
}

impl<V> Default for Trace<V> {
    fn default() -> Self {
        Self {
            records: Vec::new(),
        }
    }
}

impl<V> Trace<V> {
    /// Add a record at the end. Only the `Sim` calls this.
    pub(crate) fn push(&mut self, at: Ms, event: TraceEvent<V>) {
        if let Some(last) = self.records.last() {
            // H17: the trace is in time order, because the clock never goes back.
            assert!(
                last.at <= at,
                "Trace: record at {at} ms after one at {} ms",
                last.at
            );
        }
        self.records.push(Record { at, event });
    }

    /// The records, oldest first.
    #[must_use]
    pub fn records(&self) -> &[Record<V>] {
        &self.records
    }

    /// Whether nothing has been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

impl<V: Serialize> Trace<V> {
    /// The trace as a JSON array, one object per record, such as
    /// `{"at":150,"event":"woken","node":2}`.
    ///
    /// # Panics
    /// If a view does not serialise to JSON, which none of this crate's do.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a trace serialises to JSON")
    }
}

impl<V: fmt::Display> fmt::Display for Trace<V> {
    /// One record per line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for record in &self.records {
            writeln!(f, "{record}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace() -> Trace<u32> {
        let mut trace = Trace::default();
        trace.push(Ms(0), TraceEvent::Woken { node: NodeId(1) });
        trace.push(
            Ms(0),
            TraceEvent::Sent {
                from: NodeId(1),
                to: NodeId(2),
                message: "hello".into(),
            },
        );
        trace.push(
            Ms(5),
            TraceEvent::Delivered {
                from: NodeId(1),
                to: NodeId(2),
                message: "hello".into(),
            },
        );
        trace.push(
            Ms(5),
            TraceEvent::Changed {
                node: NodeId(2),
                view: 7,
            },
        );
        trace.push(
            Ms(5),
            TraceEvent::Requested {
                from: NodeId(0),
                to: NodeId(1),
                message: "please".into(),
            },
        );
        trace.push(
            Ms(5),
            TraceEvent::Received {
                from: NodeId(2),
                to: NodeId(0),
                message: "done".into(),
            },
        );
        trace.push(
            Ms(5),
            TraceEvent::Applied {
                node: NodeId(2),
                index: Index(1),
                fingerprint: Fingerprint(0xab),
            },
        );
        trace.push(Ms(6), TraceEvent::Crashed { node: NodeId(3) });
        trace.push(
            Ms(9),
            TraceEvent::Restarted {
                node: NodeId(3),
                life: 1,
            },
        );
        trace
    }

    /// A trace of the network's faults.
    fn faults() -> Trace<u32> {
        let (one, two) = (NodeId(1), NodeId(2));
        let mut trace = Trace::default();
        trace.push(
            Ms(1),
            TraceEvent::Dropped {
                from: one,
                to: two,
                message: "hello".into(),
                why: DropReason::Lost,
            },
        );
        trace.push(
            Ms(2),
            TraceEvent::Duplicated {
                from: one,
                to: two,
                message: "hello".into(),
            },
        );
        trace.push(Ms(3), TraceEvent::Blocked { from: two, to: one });
        trace.push(
            Ms(4),
            TraceEvent::Dropped {
                from: two,
                to: one,
                message: "bye".into(),
                why: DropReason::Blocked,
            },
        );
        trace.push(
            Ms(4),
            TraceEvent::Dropped {
                from: one,
                to: two,
                message: "hi".into(),
                why: DropReason::Crashed,
            },
        );
        trace.push(Ms(5), TraceEvent::Healed);
        trace.push(Ms(5), TraceEvent::Unblocked { from: two, to: one });
        trace
    }

    #[test]
    fn network_faults_print_as_lines_and_as_json() {
        let text = faults().to_string();
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            [
                "        1 ms  node 1 -> node 2  dropped (lost) hello",
                "        2 ms  node 1 -> node 2  duplicated hello",
                "        3 ms  link node 2 -> node 1 blocked",
                "        4 ms  node 2 -> node 1  dropped (link blocked) bye",
                "        4 ms  node 1 -> node 2  dropped (receiver crashed) hi",
                "        5 ms  healed: every node up, every link open, network calm",
                "        5 ms  link node 2 -> node 1 unblocked",
            ]
        );
        assert_eq!(
            faults().to_json(),
            concat!(
                r#"[{"at":1,"event":"dropped","from":1,"to":2,"message":"hello","why":"lost"},"#,
                r#"{"at":2,"event":"duplicated","from":1,"to":2,"message":"hello"},"#,
                r#"{"at":3,"event":"blocked","from":2,"to":1},"#,
                r#"{"at":4,"event":"dropped","from":2,"to":1,"message":"bye","why":"blocked"},"#,
                r#"{"at":4,"event":"dropped","from":1,"to":2,"message":"hi","why":"crashed"},"#,
                r#"{"at":5,"event":"healed"},"#,
                r#"{"at":5,"event":"unblocked","from":2,"to":1}]"#,
            )
        );
    }

    #[test]
    fn a_trace_prints_one_readable_line_per_record() {
        let text = trace().to_string();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines,
            [
                "        0 ms  node 1 woken",
                "        0 ms  node 1 -> node 2  sent hello",
                "        5 ms  node 1 -> node 2  delivered hello",
                "        5 ms  node 2 is now 7",
                "        5 ms  node 0 -> node 1  requested please",
                "        5 ms  node 2 -> node 0  received done",
                "        5 ms  node 2 applied entry 1, fingerprint 00000000000000ab",
                "        6 ms  node 3 crashed",
                "        9 ms  node 3 restarted, life 1",
            ]
        );
    }

    #[test]
    fn a_trace_is_a_json_array_of_flat_records() {
        assert_eq!(
            trace().to_json(),
            concat!(
                r#"[{"at":0,"event":"woken","node":1},"#,
                r#"{"at":0,"event":"sent","from":1,"to":2,"message":"hello"},"#,
                r#"{"at":5,"event":"delivered","from":1,"to":2,"message":"hello"},"#,
                r#"{"at":5,"event":"changed","node":2,"view":7},"#,
                r#"{"at":5,"event":"requested","from":0,"to":1,"message":"please"},"#,
                r#"{"at":5,"event":"received","from":2,"to":0,"message":"done"},"#,
                r#"{"at":5,"event":"applied","node":2,"index":1,"fingerprint":"00000000000000ab"},"#,
                r#"{"at":6,"event":"crashed","node":3},"#,
                r#"{"at":9,"event":"restarted","node":3,"life":1}]"#,
            )
        );
    }

    #[test]
    #[should_panic(expected = "after one at")]
    fn records_never_go_back_in_time() {
        let mut trace = trace();
        trace.push(Ms(4), TraceEvent::Woken { node: NodeId(1) });
    }
}
