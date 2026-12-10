//! The trace of three replicas electing a leader (Phase 2 spec, ticket C6).
//! Run with `--nocapture` to see it.
mod common;

use common::{DELAY, group};
use det::{Ms, NodeId, Role, Status};
use host::{
    node::{Node, Replica},
    observe::ReplicaView,
    sim::Sim,
    trace::TraceEvent,
};

/// Long enough for a first election and some heartbeats.
const RUN: Ms = Ms(1_000);

/// Runs three replicas from `seed` to [`RUN`] with the trace on or off.
fn run(seed: u64, tracing: bool) -> Sim<Replica> {
    let mut sim = group(seed, 3);
    sim.set_tracing(tracing);
    sim.run_until(RUN).unwrap();
    sim
}

/// Everything about the end of a run that the trace could have disturbed:
/// the time, the next event, and each replica's status and log (written
/// out, since log entries cannot be cloned).
type End = (Ms, Option<Ms>, Vec<(NodeId, Status, String)>);

fn end(sim: &Sim<Replica>) -> End {
    let nodes = sim
        .nodes()
        .map(|r| (r.id(), r.status(), format!("{:?}", r.log())))
        .collect();
    (sim.now(), sim.next_event_at(), nodes)
}

#[test]
fn an_election_prints_as_readable_lines_and_as_json() {
    let sim = run(1, true);
    let trace = sim.trace();
    let text = trace.to_string();
    println!("{text}");
    assert_eq!(text.lines().count(), trace.records().len());

    // Exactly one replica became leader, and the trace says so in words.
    // Its view changes again while it leads, as its log and commit grow.
    let mut leaders: Vec<_> = trace
        .records()
        .iter()
        .filter_map(|record| match &record.event {
            TraceEvent::Changed { node, view } if view.role == Role::Leader => {
                Some((*node, view.term))
            }
            _ => None,
        })
        .collect();
    leaders.dedup();
    assert_eq!(leaders.len(), 1, "{leaders:?}");
    let (leader, term) = leaders[0];
    assert!(text.contains(&format!("node {leader} is now leader in term {term}")));
    assert!(text.contains("sent RequestVote term"));
    assert!(text.contains("delivered VoteReply term"));
    assert!(text.contains("woken"));
    // The leader's status agrees with the last thing the trace said about it.
    let status = sim.node(leader).unwrap().status();
    assert_eq!((status.role, status.term), (Role::Leader, term));

    let json: serde_json::Value = serde_json::from_str(&trace.to_json()).unwrap();
    let records = json.as_array().unwrap();
    assert_eq!(records.len(), trace.records().len());
    let changed = |record: &&serde_json::Value| record["event"] == "changed";
    let became_leader = records
        .iter()
        .filter(changed)
        .find(|record| record["view"]["role"] == "leader")
        .unwrap();
    assert_eq!(became_leader["node"], leader.0);
    assert_eq!(became_leader["view"]["term"], term.0);
}

#[test]
fn every_message_sent_is_delivered_one_delay_later() {
    let sim = run(2, true);
    let mut sent = Vec::new();
    let mut delivered = Vec::new();
    for record in sim.trace().records() {
        match &record.event {
            TraceEvent::Sent { from, to, message } => {
                sent.push((record.at + DELAY, *from, *to, message.clone()));
            }
            TraceEvent::Delivered { from, to, message } => {
                delivered.push((record.at, *from, *to, message.clone()));
            }
            _ => {}
        }
    }
    assert!(!delivered.is_empty());
    // Those still in flight at the end are the only ones not delivered.
    assert_eq!(sent[..delivered.len()], delivered[..]);
    assert!(sent[delivered.len()..].iter().all(|(at, ..)| *at > RUN));
}

#[test]
fn each_change_is_a_real_change() {
    let sim = run(3, true);
    let mut last: Vec<(NodeId, ReplicaView)> = Vec::new();
    for record in sim.trace().records() {
        if let TraceEvent::Changed { node, view } = &record.event {
            if let Some((_, before)) = last.iter_mut().find(|(id, _)| id == node) {
                assert_ne!(before, view);
                *before = *view;
            } else {
                // The first change of each node is from a follower in term 0.
                assert_ne!(view.term.0, 0);
                last.push((*node, *view));
            }
        }
    }
    assert_eq!(last.len(), 3);
}

#[test]
fn the_trace_does_not_change_the_run() {
    for seed in 0..20 {
        let traced = run(seed, true);
        let untraced = run(seed, false);
        assert_eq!(end(&traced), end(&untraced), "seed {seed}");
        assert!(untraced.trace().is_empty());
    }
}

#[test]
fn the_same_seed_gives_the_same_trace() {
    assert_eq!(run(4, true).trace(), run(4, true).trace());
    assert_ne!(run(4, true).trace(), run(5, true).trace());
}
