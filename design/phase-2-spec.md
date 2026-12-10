# Phase 2 spec: three replicas that agree, each behind a host

This is the working document for Phase 2 of Airport Simulator. It has two parts: a short review of the repository, and a list of tickets for building Phase 2.

The tickets on GitHub (milestone "Phase 2") carry the same text as section 7.

The project has two aims, and every decision here serves both.

1. **A resilient distributed system that does the job of air traffic control.** It is built as a production system would be: every participant could run on its own machine or in its own container, and talks to the others only by messages. Each airport is a cluster of redundant machines that agree on everything that happens to it.
2. **A deterministic core that is tested end to end by simulation.** The whole system runs in one program on a fake network and a fake clock, driven by one seed, far faster than real time, so that days or months of traffic can be checked in minutes and any failure replayed exactly. Compiled to WebAssembly, the same simulation is the browser demo, in the spirit of TigerBeetle's.

The same code for every participant serves both aims. Only the host around each participant differs.

## 1. How to use this document

- **Each ticket stands on its own.** It says what to build, the rules it must obey, and how you know it is finished. You should not need to scroll back to understand one.
- **The tickets are done in one fixed order**, given in section 6 and repeated as the step number on each ticket. A ticket uses only what earlier steps built, and can be finished completely at its step. If you find a ticket asking for something that does not exist yet, that is a mistake in this document.
- **Each ticket is marked "by hand" or "fine to delegate".** By hand means it is distributed-systems logic and the point of the project. Fine to delegate means plumbing that Claude Code can do without taking any of the learning away.
- **The tickets give rules and tests, not solutions.** Where a ticket lists rules, they are the published rules of Raft, restated in this project's words. How to structure the code that obeys them is left to you.
- **One section is marked as a spoiler.** Ticket E4 names the classic mistakes people make when writing Raft. Skip that list until your implementation passes everything else, if you would rather find them yourself.

## 2. Review of the repository so far

The first two parts of this section review the repository as Phase 1 left it (commit `0190ecf`). The third says where Phase 2 stands.

### What is in good shape

- **The airport is already the right shape for replication.** `Airport::apply(&Command) -> Vec<Output>` is the whole interface, and time only moves through `Command::AdvanceTime`. That is exactly what a replicated log needs to feed: one command in, a new state and some outputs out.
- **Determinism is enforced, not just intended.** The Clippy ban list, the hand-written random number generator in `rng.rs`, the fixed-width fingerprint in `fingerprint.rs`, and the web test that runs the same scenario natively and as WebAssembly and demands identical output are all in place.
- **The tests are the right kind.** `tests/rules.rs` shows its arithmetic, and `tests/invariants.rs` uses a checker that shares the data tables with the airport but none of its logic. Phase 2 uses that same idea for Raft.
- **Time is just another command.** `AdvanceTime` goes through the log like everything else, so a delay in replicating a command cannot change what the airport decides, only when the replicas hear about it. Note that the result *does* depend on how often the clock ticks (see `the_tick_is_part_of_the_run` in `tests/rules.rs`): a coarse step can let a flight whose slot has already passed go before a later flight that a finer tick would have slipped in ahead of it. So the tick is part of what defines a run, and whatever sends the time must choose it deliberately.
- **Phase 1's finish line in the design proposal is met**, as far as reading can tell: same fingerprint in both builds, hand-worked rates for a flooded runway, and tests for all four modelled aspects of aviation.

### Five things Phase 2 has to deal with

These are not faults in Phase 1. They are the places where the existing code meets the new work.

1. **The random number generator and the fingerprint live in the `airport` crate.** The Raft crate needs random numbers (for election timing) and the host needs both, but Raft should not have to depend on airports. Ticket A1 moves them to a small shared crate.
2. **Commands carry no sender and no sequence number.** A resent command would be applied twice. The airport half-defends itself today: a second `RequestLanding` for the same flight is answered with `Rejected: DuplicateFlight`. But that still changes the state (the rejected count goes up, so the fingerprint changes) and gives the sender the wrong answer. Ticket D2 fixes this outside the airport, as the design proposal says.
3. **`Airport` can be cloned but not saved.** Only the display `Snapshot` can be turned into JSON. That rules out one Raft feature, throwing away old log entries once a saved copy of the state exists. Phase 2 does without it: a restarted replica rebuilds its airport by re-applying its log from the start. Section 5 lists this as out of scope.
4. **The existing scenario format is a gift.** `Scenario.commands` is a flat, ordered list that already includes every `AdvanceTime`. It can be used unchanged as the script a client sends to the replicas, and `scenario::run` gives the exact outputs and final fingerprint a correct replicated run must also produce. Ticket E2 builds on this.
5. **`run_scenario` runs one airport with no replicas.** Keep it exactly as it is: it is the reference answer that a replicated run must reproduce.

### Where the code stands

| Ticket | State |
|---|---|
| A1 to A3 | Done. `det` holds `Rng`, the fingerprint, the identifier types and the values a Raft member exchanges with its replica; `node` holds `Node`, `Input`, `Effect` and the messages; `just check-layers` keeps `det`, `airport`, `raft` and `node` free of `host`. |
| B1 to B6 | Done. `raft::Member` elects, copies, repairs and commits its log, adds a `Noop` on taking office, and is rebuilt from `Durable` after a crash. `Status` reports role, term and commit position. |
| C1 to C6 | Done. `Sim` and a `SimHost` per node, crashes and restarts from durable state, an unreliable network with one-way blocked links, a seeded fault schedule at three levels ending in a heal, and a readable trace (text and JSON). |
| D1 to D4 | Done. `node::Replica` joins a member to an `Airport` and filters duplicates; `node::GroupClient` numbers, routes and resends; the driver in `host` plays a scenario through it. |
| E1 to E4 | Done. Checkers CH1 to CH12 run after every event or at the end of a run; every E4 switch is caught (`crates/host/tests/mistakes.rs`). The switches exist only with the `mistakes` feature, which no normal build turns on (`just check-no-mistakes`). |
| F1 to F3 | Done. `airport-sim seeds` and `replay`, `just seeds` and `just seeds-overnight`; the web tests compare traces natively twice and as WebAssembly; CI sweeps 300 seeds per level and runs the E4 hunts. |
| G1, G2 | Done. `runTrial` in the `wasm` crate, and the replica view page. `just dev-mistakes` serves a build with the E4 switches so a failing seed can be typed in and watched. |
| H | Not started (optional). |

## 3. Phase 2 on one page

**The goal.** Three copies of one airport that stay identical while the network loses messages and copies crash. Each copy is a node behind a host, and could run on its own machine. In Phase 2 all three run inside one simulation.

**The words used in this document.**

| Word | Meaning |
|---|---|
| **Node** | One participant in the system's protocol: a replica, or a client node such as the driver. It has an address (`NodeId`), receives messages and wakes, and sends messages. It knows nothing of networks, clocks or disks, nor of what kind of host runs it. |
| **Replica** | A node that holds one copy of an airport: the airport, a Raft member with its log, and the bookkeeping that joins them. |
| **Airport group** | The replicas of one airport: a cluster of at least three, more for a busy airport, three in Phase 2. In production each replica is a separate machine. Their Raft members form one Raft group. |
| **Airport controller** | Not a component. What controls an airport is its group's agreement: every command goes to the Raft leader, which copies it to the followers, and the group elects a new leader when that one fails. There is no separate controller process. |
| **Raft member** | The agreement logic inside one replica. It holds a log and takes part in elections. It knows nothing about airports. |
| **Host** | What runs one node. It delivers the node's messages, wakes it, tells it the time and keeps its durable state. Every node has exactly one, and the same host runs any kind of node. |
| **Simulated host** | A host whose network and clock are fake and shared with every other simulated host (`SimHost`). Used for seeded tests and for the browser demo. |
| **Production host** | A host for one node on its own machine: real sockets, the system clock, a file. Optional ticket H6. |
| **Simulation** | What sits between the simulated hosts (`Sim`): the one clock, the one queue of events, the fake network and its faults. It stands where the real network stands in production. |
| **Group client** | The piece of code that talks to an airport group: it numbers each command, finds the leader, and resends until answered. Not a node. Whatever node needs to command an airport holds one. |
| **Client** | A node that holds a group client. In production, whatever brings real-world events to an airport. In Phase 2, the driver. |
| **Driver** | A client node, in the simulation only. It plays a scenario's commands at the airport group and collects the answers, standing in for the real-world sources of events. |
| **World event** | Something that happens in the world and changes what an airport must do: a landing request, a closed runway, a mayday, a ground stop. Always a command, sent by a client and agreed through the log. |
| **Fault** | Something that happens to the machinery rather than the world: a replica crashes, a link is cut, messages are lost, late or repeated. The simulation applies it directly. It never passes through a node. |
| **Area controller** | A later phase. The air traffic control for an area such as London: it coordinates several airports, diverting flights and handling disasters. It is a cluster of its own, with its own replicas, each behind the same kind of host as an airport replica. Named here only so that nothing in Phase 2 rules it out. |
| **Log** | A member's numbered list of entries. Positions start at 1. |
| **Entry** | One item in a log: a command, plus the election term in which a leader first stored it. |
| **Election term** | A counter that goes up every time any member starts an election. Raft calls this a "term". Every Raft message carries one. |
| **Leader, follower, candidate** | The three roles a member can be in. At most one leader per election term. |
| **Majority** | More than half of the members of a group. With three, two. |
| **Committed** | An entry is committed once it is guaranteed never to be lost or replaced. Only committed entries are applied to the airport. |
| **Checker** | Code in the simulation that inspects everything after every step and fails the run if a rule is broken. |
| **Seed** | The one number that all randomness in a run comes from. Same seed, same run. |

**The picture.** A replica is the same in both setups. Only the host around it changes, and what the hosts are plugged into.

```mermaid
flowchart TD
    subgraph Prod["Production: one machine each"]
        subgraph PH1["Production host"]
            PR1["Replica 1: Raft member + Airport"]
        end
        subgraph PH2["Production host"]
            PR2["Replica 2: Raft member + Airport"]
        end
        subgraph PH3["Production host"]
            PR3["Replica 3: Raft member + Airport"]
        end
        Net(("Real network"))
        PH1 <--> Net
        PH2 <--> Net
        PH3 <--> Net
    end
    subgraph Demo["Simulation: one program"]
        subgraph SH0["Simulated host"]
            D["Driver: group client + scenario"]
        end
        subgraph SH1["Simulated host"]
            SR1["Replica 1: Raft member + Airport"]
        end
        subgraph SH2["Simulated host"]
            SR2["Replica 2: Raft member + Airport"]
        end
        subgraph SH3["Simulated host"]
            SR3["Replica 3: Raft member + Airport"]
        end
        Sim(("Sim: fake network, one clock, faults, checkers"))
        SH0 <--> Sim
        SH1 <--> Sim
        SH2 <--> Sim
        SH3 <--> Sim
    end
```

**What a host does for its node, in each setup.**

| | Simulated host (built in Phase 2) | Production host (optional ticket H6) |
|---|---|---|
| Where the node lives | In one program with all the others | Alone in a process, on its own machine or in its own container |
| Messages | Handed to the `Sim`, which delays, drops or repeats them | Sockets |
| Time | The `Sim`'s one clock, a number that jumps to the next event | The machine's clock |
| Durable state | A struct the host keeps while the node is "crashed" | A file |
| Who decides what happens next | The `Sim`, from a seed | The operating system and the network |
| Used for | Seeded tests, and the browser demo | Running for real |

The rule that keeps both possible: the crates that hold the nodes (`det`, `airport`, `raft`, `node`) never depend on `host`.

**What gets built, in five pieces.**

| Piece | Lives in | What it is |
|---|---|---|
| A. Groundwork | `crates/det`, `crates/node` | Shared tools, identifier types, and the `Node` trait. |
| B. Raft | `crates/raft` | Elections, log copying, commitment. Pure logic. |
| C. The simulated host | `crates/host` | A host per node, and the simulation they share: event loop, fake network, fake disk, fault injection, trace. |
| D. Replica and client | `crates/node` (the driver in `crates/host`) | The replica, which joins Raft to the airport and filters duplicates, and the group client that talks to three of them. |
| E. Checkers | `crates/host` | The rules that must never break, and proof that the checkers work. |

Pieces F (bulk runs and tooling) and G (the web view) are plumbing. Piece H is optional extras.

Each crate depends only on those before it: `det`, `airport`, `raft`, `node`, `host`, then `cli` and `wasm`.

## 4. Decisions already made in this spec

Each of these could have gone another way. They are fixed here so the tickets fit together. Change any of them if you disagree, but change it before starting.

| Decision | Choice | Why |
|---|---|---|
| What a node may touch | Only its own state. Inputs come in through `step`, and everything it wants done goes out as effects. No clock, network, disk, threads or references to other nodes. | This is what lets one node sit behind a simulated host or a production host without a line changed. |
| The interface between node and host | The `Node` trait and nothing else. The host calls the node; the node never calls the host. | A node that returns what it wants done, without doing it, can be tested by handing it values, and cannot do input or output by accident. |
| One implementation of each node | There is no browser version and production version of anything in `raft` or `node`. Only the host differs. | If the demo ran different logic from production, it would show nothing about production. |
| One host per node | Each node has its own host, in both setups. In the simulation the hosts share one `Sim`, which owns the clock, the queue and the network. | The two setups then have the same shape, and only the piece between the hosts differs. The `Sim` has to be one object because a run is only replayable if one place decides the order of events. |
| Where agreement lives | Inside each replica, in its Raft member. There is no airport controller process: the group's leader is the airport's controller for as long as it leads. | A separate controller would be a single point of failure, or would need an agreement of its own, which is the problem it was meant to solve. |
| Who talks to whom | Any node may send to any address. Replicas of a group send Raft messages straight to each other. A client sends requests straight to the replica it believes is leader. | There is nothing between a client and the replicas that could become a bottleneck or a single point of failure. |
| Addresses and clusters | A `NodeId` is unique across the whole run, not just within one airport. Which nodes form a cluster is part of each node's own configuration. Hosts and the `Sim` know nothing of clusters or of what kind of node they run. | An area controller's cluster can later be added beside the airports with no change to the hosts. |
| World events and faults | A world event is a command: a client sends it through the group client and the group agrees on it. A fault is applied by the simulation to its network, clocks or hosts, and never passes through a node. | Anything a demo button does to the world must be something a real client could do in production. Faults are what reality does to production, so in the simulation they belong to the `Sim`. |
| How a node learns the time | Every input to a node carries the current time. The node says when it next needs waking. The same goes for a Raft member inside a replica. | The simulation is an event loop, so "wake me at time T" costs one event. A regular tick would cost events when nothing is happening. |
| How Raft gets randomness | Each replica is given its own seeded generator when it is created, and passes it to its member. | Keeps the node pure, and the host stays in charge of the seed. |
| How the fake disk works | A node keeps everything that must survive a crash in one struct. On a crash its host keeps that struct and throws the rest of the node away. | It makes "what survives a crash" impossible to get wrong by accident, and costs nothing at run time. Disks that fail come in Phase 5. |
| When durable state is saved | The messages a node sends in one `step` leave only after its durable state at the end of that step is saved. In a simulated host saving is instant, so this is free. | It is the promise Raft relies on (a vote is on disk before the reply is sent), stated so that a production host knows what it must do. |
| What Raft stores | Raft is generic over the command type. It never looks inside a command. | Keeps `raft` free of airports and of nodes, and lets the same code agree on an area controller's commands later. |
| Where duplicates are filtered | In the replica, when an entry is applied. Not in Raft, not in the airport. | As the design proposal says. It is the only point where all three replicas are guaranteed to make the same decision. |
| Airport time and host time | Separate in Phase 2. Airport time is just a number inside `AdvanceTime` commands, which the driver sends as part of the scenario. Host time drives message delays and election timers. | A six-hour scenario can be replicated in a few simulated minutes, and the agreed log stays equal to the scenario. Where airport time comes from once the demo works is section 5's last item. |
| How many clients | One: the driver, sending the scenario's commands in order with one request outstanding at a time. | With one client, the agreed log must equal the scenario, which gives an exact reference answer. |
| Which nodes can fail | Replicas crash and restart. Every link can lose, delay or repeat messages, including the driver's. The driver itself does not crash. | Phase 2 is about the replicas agreeing. A client that survives its own crash needs somewhere durable to keep its sequence number, which is a problem for a later phase. |
| Group size | Three, but nothing in `raft` may assume three. | Tests should also run with one member and five. |

## 5. Out of scope for Phase 2

- **Discarding old log entries.** Logs grow for the whole run. (Raft calls the feature that fixes this "log compaction" or "snapshots".)
- **A production host.** Phase 2 builds only the simulated host. The nodes are written so that a host with real sockets, the system clock and real files could run them unchanged, and ticket H6 is there for anyone who wants to prove it, but nothing in Phase 2 depends on it.
- **More than one airport, and area controllers.** Phase 2 has one airport group. The driver is its only client.
- **A client that crashes.** A later phase.
- **Changing which replicas are in the group** while it runs.
- **Disks that lose or corrupt data.** The fake disk is perfect. Phase 5.
- **Reading the airport's state through Raft.** A client only sends commands. The web view looks at replicas directly through the simulation.
- **The speed dial, and world events and faults injected by a person** through the web page. Phase 3.
- **Performance work** such as sending several entries per message as a tuned batch, or sending the next message before the previous one is acknowledged. Do the simplest correct thing.
- **Where airport time comes from in production.** Decided once the demo works. The likely shape: the leader proposes `AdvanceTime` from the time its host gives it, every replica applies the value in the log rather than its own clock, and in the simulation each host gets its own clock with a seeded offset and drift, so that clock skew becomes one more fault.

## 6. The order to build in

The tickets are grouped by subject in section 7, but they are built in the order below. Every ticket uses only what the steps before it built, and nothing is left half done to come back to. That is why D1 and E1 each come in two parts (D1a and D1b, E1a and E1b), built at different steps.

| Step | Ticket | What you have afterwards |
|---|---|---|
| 1 to 3 | A1, A2, A3 | Shared tools, identifiers, the `Node` trait and every message type. |
| 4 | B1 | A Raft member that can be created and stepped, and does nothing. |
| 5, 6 | C1, C2 | The simulation's clock and queue, and a host per node on a perfect network, shown working with toy nodes. |
| 7 | B2 | Elections, tested by hand without the simulation. |
| 8 | D1a | A replica that carries its member's messages. Three of them elect a leader in the simulation. |
| 9, 10 | C6, E1a | A trace you can read, and a checker that confirms there is never more than one leader in a term. |
| 11 to 14 | B3, B4, B5, B6 | Logs are copied, repaired and committed, and a member survives being rebuilt. |
| 15 | D1b | An airport behind each member. Requests are answered. |
| 16, 17 | D3, D4 | The group client, and a driver that uses it to play a scenario. On the perfect network the final fingerprint matches Phase 1. |
| 18 | D2 | Duplicate filtering, before anything can cause a request to be sent twice. |
| 19 | C3 | Crashes and restarts. |
| 20, 21 | E1b, E2 | The full set of checkers, all passing on the perfect network. |
| 22, 23 | C4, C5 | Lost, late and repeated messages, split networks, and a seeded schedule of faults. This is where the bugs appear. |
| 24, 25 | E3, E4 | Progress after faults clear, and proof that the checkers can catch real mistakes. |
| 26 to 30 | F1, F2, F3, G1, G2 | Bulk runs, automation and the web view. |

## 7. Tickets

### A. Groundwork

#### A1. Move the shared tools into their own crate
*Fine to delegate · Step 1 · Needs: nothing · Small*

**Build.** A new crate (suggested name `det`, for "deterministic") holding `Rng` and the fingerprint code, both moved unchanged from `airport`. `airport` re-exports them so nothing else has to change.

**Done when.** All existing tests pass untouched, including the web test that compares the native and WebAssembly builds, and `raft` can use `Rng` without depending on `airport`.

#### A2. Identifier types
*Fine to delegate · Step 2 · Needs: nothing · Small*

**Build.** Small wrapper types so that different kinds of number cannot be mixed up: a node identifier, a client identifier, an election term, and a log position. A node identifier is the address of any node. A Raft member has no identifier of its own: it goes by the identifier of the replica it is in. All fixed-width, none `usize`, all deriving `Hash`, `Ord` and the serde traits.

**Done when.** They exist and it is a compile error to pass a log position where an election term is expected.

#### A3. The `Node` trait and the messages nodes exchange
*By hand · Step 3 · Needs: A2 · Small*

**Build.** A new crate, `node`, that holds the participants of the system. In this ticket it holds only types: the interface between a node and its host, and everything nodes say to each other. No behaviour. A suggested shape, signatures only:

```rust
// The interface between a node and its host.
pub enum Input<M> {
    Wake,                                   // a time you asked to be woken at has passed
    Message { from: NodeId, message: M },
}
pub enum Effect<M> {
    Send { to: NodeId, message: M },
}
pub trait Node {
    type Message;
    fn id(&self) -> NodeId;
    fn step(&mut self, now: Ms, input: Input<Self::Message>) -> Vec<Effect<Self::Message>>;
    fn next_wake(&self) -> Option<Ms>;      // when the host should send the next Wake
}

// What a client asks of a group, and the answer.
pub struct Request<C> { pub client: ClientId, pub seq: Seq, pub command: C }
pub enum ClientReply<O> {
    Done { seq: Seq, outputs: Vec<O> },
    NotLeader { hint: Option<NodeId> },
}

// Everything one node can say to another.
pub enum Message<C, O> {
    Raft(det::objects::Message<Request<C>>),   // one replica to another in the same group
    Request(Request<C>),                       // a client to a replica
    Reply(ClientReply<O>),                     // a replica to the client that asked
}
```

**What the types mean.** `C` and `O` are the command and output types of the state machine the replicas hold. For an airport group they are the airport's own `Command` and `Output`, from Phase 1. Keeping them generic keeps `node`'s types free of airports, so the same messages will serve an area controller's cluster. A `Request` is a command together with who is asking (`client`) and that asker's own count of its requests (`seq`). It is the thing the replicas will agree on, which is why `Message::Raft` carries Raft messages whose command type is `Request`. `ClientReply` answers one request, naming its `seq`: either the airport's outputs, or "I am not the leader", with a guess at who is.

**Rules.**
- A node is written as if it ran alone on its own machine. It never reads a clock, opens a connection, touches a disk, starts a thread, or holds a reference to another node. Everything comes in through `step` and goes out as effects.
- `Node` is the whole interface between a node and its host. The host calls the node. The node never calls the host and cannot tell what kind of host it has.
- `step` must be harmless for a `Wake` that arrives early or late, and `next_wake` is a pure read.
- `node` may depend on `det`, `airport` and `raft`. Neither it nor anything it depends on may depend on `host`.
- Nothing in `node` or `raft` is compiled differently for the browser.

**Done when.** The types exist and derive what `det`'s types derive. A toy node written in a test (for example one that answers every message with the same message) implements the trait. A check in `just check` fails if `det`, `airport`, `raft` or `node` gains a dependency on `host`.

### B. Raft

Everything in this piece lives in `crates/raft`, is pure logic, and is tested without the host by a few lines of test code that hand messages from one member to another.

A **member** is the agreement logic on its own. It is not a node: it does not implement `Node`, and it is stepped directly by whatever holds it. In this piece that is test code. `raft` knows nothing of nodes, hosts or airports, only of the other members of its group, which it names by `NodeId`.

One principle applies to every ticket here. **The network may deliver any message late, twice, out of order, or not at all.** Every handler must do the right thing in all four cases. A reply is just another message: there is no guarantee it arrives, and no guarantee it is the reply to the thing you sent most recently.

#### B1. The member's skeleton
*By hand · Step 4 · Needs: A1, A2 · Small*

**Build.** The member type and its interface, with no behaviour yet. It is one concrete type, `raft::Member<C>`, not a trait: there is only ever one implementation of it. A suggested shape, signatures only:

```rust
pub enum Payload<C> { Noop, Command(C) }
pub struct Entry<C> { pub term: Term, pub payload: Payload<C> }

/// Everything that survives a crash. Nothing else does.
pub struct Durable<C> {
    pub term: Term,
    pub voted_for: Option<NodeId>,
    pub log: Vec<Entry<C>>,
}

pub enum Input<C> {
    Wake,                                        // a time you asked to be woken at has passed
    Message { from: NodeId, message: Message<C> },
    Propose(C),                                  // whoever holds the member wants this command stored
}

pub enum Effect<C> {
    Send { to: NodeId, message: Message<C> },
    Committed { index: Index, entry: Entry<C> }, // in order, each position once per life of the member
    NotLeader { hint: Option<NodeId> },          // answer to a Propose this member cannot accept
}

impl<C: Clone + Eq> Member<C> {
    pub fn new(id: NodeId, peers: Vec<NodeId>, config: Config, durable: Durable<C>, rng: Rng, now: Ms) -> Self;
    pub fn step(&mut self, now: Ms, input: Input<C>) -> Vec<Effect<C>>;
    pub fn next_wake(&self) -> Option<Ms>;       // when the member next needs a Wake
    pub fn into_durable(self) -> Durable<C>;     // what is left after a crash
    pub fn status(&self) -> Status;              // a read-only summary: for now, role and term
    pub fn log(&self) -> &[Entry<C>];            // read-only
}
```

**Rules.**
- A member starts as a follower in whatever election term its `Durable` says, which is 0 for a brand new member.
- Inside the member, split state clearly into what is in `Durable` and what is not. Only `Durable` survives a crash. The role does not. Every later ticket that adds state to the member must put it on one side or the other.
- `Message<C>` needs nothing in it yet beyond the sender's election term.
- A `Wake` that arrives early or late must be harmless. The member checks the time itself.

**Done when.** A member can be created, stepped with any input without panicking, and turned back into its `Durable`.

#### B2. Elections
*By hand · Step 7 · Needs: B1 · Medium*

**Build.** Three messages and the role changes between follower, candidate and leader. The messages are a request for a vote, the reply to it, and the heartbeat a leader sends to say it exists. (In the code the heartbeat is `AppendEntries` with no entries. In this ticket a follower looks only at its term.)

**Rules.**
- **Timing.** A follower or candidate that goes a full election timeout without receiving a heartbeat or granting a vote starts an election. The timeout is chosen at random each time it is reset, between one and two times a base value from `Config`.
- **Starting an election.** Add one to the election term, vote for yourself, and ask every other member for its vote. The request states your term and the term and position of the last entry in your log.
- **Higher term seen.** Any message, of any kind, carrying a higher election term than your own makes you adopt that term, forget who you voted for, and become a follower, before you handle the message.
- **Lower term seen.** A vote request carrying a lower election term than your own is refused, and the refusal states your term. A heartbeat or a vote reply carrying a lower term is dropped.
- **Granting a vote.** Grant it only if you have not already voted for someone else in this election term, and the candidate's log is at least as up to date as yours. "Up to date" compares the term of the last entry first, and the length of the log second.
- **Winning.** A candidate that holds votes from a majority, counting its own, becomes leader for that election term and sends a heartbeat to every other member at once.
- **Heartbeat.** A leader sends every other member a heartbeat at a regular interval from `Config`. This is what stops followers starting elections.
- **Losing.** A candidate that receives a heartbeat whose term is at least its own becomes a follower.
- **Remembering the leader.** A member remembers who sent the last heartbeat it accepted, and forgets it when its term changes.
- **Proposals.** No member accepts a `Propose` yet. It is answered with `NotLeader`, naming the remembered leader if there is one.
- `status()` reports the role and the election term.

**Tests.** No log can be built by proposing yet, so where a test needs entries in a log, put them in the member's `Durable` when you create it.
- Three members, messages handed over by hand: one times out, the other two vote, it becomes leader.
- Two candidates in the same term: at most one wins.
- A member that has voted refuses a second candidate in the same term, and grants the same candidate again if asked twice.
- A candidate with a shorter log is refused by a member with a longer one.
- A cluster of one elects itself.
- A vote reply from an earlier election term changes nothing.
- While heartbeats are delivered, followers never time out.
- A `Propose` to a follower returns `NotLeader` naming the leader.

#### B3. Copying the log
*By hand · Step 11 · Needs: B2 · Medium*

**Build.** Entries in the heartbeat, a reply to it, and `Propose` on a leader.

**Rules.**
- **Proposing.** A leader given a `Propose` adds the command to the end of its own log, stamped with its election term, and sends it on. Any other member still answers `NotLeader`.
- **What the message says.** The leader's term; the position and term of the entry just before the ones being sent; and the entries, which may be none. A message with no entries is the heartbeat of B2.
- **The consistency check.** A follower accepts the message only if its own log has an entry at that "just before" position with that same term, or the position is 0. Otherwise it refuses. Either way it replies, and an acceptance says how far its log now matches the leader's. A message with a lower term than the follower's is now refused too, with a reply that states the follower's term, where B2 dropped it.
- **Accepting.** In this ticket, test only followers whose logs agree with the leader's as far as they go, so accepted entries are simply added at the end.
- **What the leader tracks.** For each follower: the next position to send, and the highest position it knows that follower holds. The second only ever goes up. In this ticket the leader does nothing with a refusal.

**Tests.**
- A proposal to the leader appears in all three logs after the messages are handed over.
- A proposal to a follower returns `NotLeader` with the right hint.
- Entries sent to a follower with an empty log are accepted from position 1.
- A reply delivered twice, or after a later reply, does not move what the leader believes backwards.

#### B4. Repairing a log that has diverged
*By hand · Step 12 · Needs: B3 · Medium*

**Build.** What happens when a follower's log does not match the leader's.

**Rules.**
- **On refusal**, the leader steps back and tries again from an earlier position, until it finds a point where the two logs agree.
- **On acceptance**, if the follower already has an entry at a position being sent but with a different term, that entry and everything after it in the follower's log is deleted, and the leader's entries take their place.
- **A leader never deletes or overwrites anything in its own log.**

**Tests.** Build these situations by hand by constructing each member's `Durable` directly.
- A follower missing the last few entries catches up.
- A follower with extra entries from an old leader has them removed and replaced.
- A follower whose log is entirely different after position 3 is repaired from position 4.
- The six follower logs in Figure 7 of the Raft paper all end up identical to the leader's.

#### B5. Commitment, and handing entries over to be applied
*By hand · Step 13 · Needs: B4 · Medium*

**Build.** The rule for when an entry is safe forever, a commit position on every member, and the `Committed` effect. The leader's message gains one field, its commit position, and `status()` gains the member's commit position.

**Rules.**
- **Leader.** A position is committed once a majority of members, counting the leader, hold the entry at that position, **and** that entry is from the leader's own current election term. Everything before a committed position is committed too.
- **A new leader's first act** is to add an empty entry (`Payload::Noop`) from its own term to its log. Without this, entries left over from earlier terms could sit uncommitted forever when no new commands are arriving.
- **Follower.** A follower learns the commit position from the leader's messages. It never moves its own commit position past the last entry that the message it just accepted vouches for.
- **Handing over.** Each time the commit position moves forward, the member emits one `Committed` effect per newly committed position, in order, with no gaps and no repeats.
- **The commit position never moves backwards.**

**Tests.**
- An entry held by two of three members is committed; an entry held only by the leader is not.
- A leader isolated from both followers accepts proposals but commits none of them.
- The situation in Figure 8 of the Raft paper: an entry from an old term that is on a majority of members is not committed until an entry from the current term is.
- After a new leader is elected with no new proposals, leftover entries become committed because of the empty entry.

#### B6. Surviving a crash
*By hand · Step 14 · Needs: B5 · Small*

**Build.** Nothing new, if B1's split was done properly. This ticket is the check that it was. A "crash" here is just `into_durable` followed by `Member::new`, in a test.

**Rules.**
- A member rebuilt from its `Durable` is a follower, with a commit position of 0, that remembers its election term, who it voted for in that term, and its whole log.
- Because the commit position restarts at 0, a restarted member emits `Committed` for every position again, from 1, as it relearns the commit position from the leader.

**Tests.**
- A member that voted, crashed and restarted refuses to vote for a different candidate in the same term.
- A leader that crashes and restarts does not believe it is still leader.
- A restarted follower re-emits `Committed` for positions 1 onwards, in order.

### C. The simulated host

Everything in this piece lives in `crates/host`. It has two parts, and it matters which is which.

- **`SimHost`**, one per node. It does for its node what a production host would: hands it messages and wakes, tells it the time, and keeps its durable state across a crash. It knows its node only through the `Node` trait.
- **`Sim`**, one per run. It is what the hosts are plugged into: the one clock, the one queue of events, the fake network and its faults, the checkers and the trace. In production its place is taken by the real network and each machine's own clock.

Anything that concerns one node belongs in `SimHost`. Anything that concerns the order of events, or more than one node at once, belongs in `Sim`. The hosts sit side by side in the `Sim`. There are no hosts inside hosts.

This piece is generic plumbing in one sense, but its fault injection is half of what makes the project "like TigerBeetle", so most of it is marked by hand.

#### C1. The event loop and the clock
*By hand · Step 5 · Needs: A1 · Small*

**Build.** The to-do list at the centre of the `Sim`: events ordered by simulated time, a clock, and the seeds. The loop that takes the earliest event and moves the clock to it. The queue is generic over what an event is.

**Rules.**
- Two events at the same simulated time are handled in the order they were added. This must be explicit, not an accident of the data structure.
- Simulated time never goes backwards.
- All randomness comes from generators derived from one seed. Each purpose gets its own generator, derived from the seed and a name for the purpose, so that asking for a new one never changes the numbers an existing one gives.
- There is one clock and one queue for the whole run, and only the loop moves the clock.

**Done when.** A test schedules events out of order and sees them handled in time order, with ties in insertion order, and the same seed gives the same sequence twice.

#### C2. A host per node, on a perfect network
*By hand · Step 6 · Needs: C1, A3 · Small*

**Build.** `SimHost`, which runs one node, and the `Sim`'s perfect network. The `Sim` is handed a set of nodes and gives each a host. When a node emits `Send`, its host passes the message to the `Sim`, which schedules a delivery a fixed short time later. When a node's `next_wake` changes, its host asks the `Sim` for a `Wake`.

**Rules.**
- `SimHost` and `Sim` are generic over `Node`. They know nothing about what their nodes do, and are tested with toy nodes.
- Nodes never hold references to each other, to their host or to the `Sim`. Messages are values that move through the event list.
- Any node may send to any other node of the run. A `Send` to an address the `Sim` was never given is a bug in the sender, and fails loudly.
- A `Wake` scheduled for a time the node no longer cares about is delivered anyway and ignored by the node.

**Done when.** Two toy nodes pass a message back and forth in a test, at the times the fixed delay predicts.

#### C3. The fake disk, crashes and restarts
*By hand · Step 19 · Needs: D2, D4, B6 · Small*

**Build.** Two operations on a `SimHost`. Crash: take the node's durable state, keep it, and discard the node. Restart: build a new node from the kept state, with a new generator derived from the seed. `Node` gains whatever a host needs to do this for any node (suggested: an associated `Durable` type, `into_durable(self)`, and a function given to the host that builds a node from an id, its durable state, a generator and the time).

**Rules.**
- The kept state and the count of lives belong to the node's host: this is its fake disk. A host outlives its node.
- Messages addressed to a crashed node are dropped when they would have been delivered.
- A `Wake` for a crashed node is dropped. One left over from before the crash that fires after a restart is harmless.
- A replica's durable state is its member's `Durable` and nothing else. Everything else it holds, the airport and the duplicate table, is discarded on a crash and rebuilt from the log. D1b and D2 already built it that way.
- The messages a node emits in a `step` are released only after its durable state at the end of that step is saved. In a simulated host this is automatic, because the state is read out of the node at the moment of the crash. The rule is written down because a host with a real disk would have to do it on purpose.
- Only replicas are crashed. The driver runs for the whole run.
- The trace gains two events: node crashed, and node restarted.

**Done when.** Crashing the leader on the perfect network produces a new leader within a few election timeouts, the driver's scenario still finishes with the right outputs, and restarting the old leader brings it back as a follower with a matching log and the same fingerprint.

#### C4. An unreliable network
*By hand · Step 22 · Needs: E2 · Medium*

**Build.** Replace the `Sim`'s fixed delay with seeded misbehaviour, controlled by settings:

| Fault | Behaviour |
|---|---|
| Delay | Each message is delivered after a random time between a minimum and a maximum. Messages overtaking each other falls out of this for free. |
| Loss | Each message is dropped with a given probability. |
| Duplication | Each message is delivered a second time, after a different delay, with a given probability. |
| Partition | A set of blocked links. A message whose link is blocked at the moment of delivery is dropped. Links are one-directional, so "A can reach B but B cannot reach A" is possible. |

**Rules.**
- Faults apply to every link: replica to replica, and between the driver and each replica in both directions.
- The network belongs to the `Sim`, not to any host. It decides by address only, and never looks at what kind of node is at either end, or inside a message.
- The trace gains four events: message dropped, message duplicated, link blocked, link unblocked.

**Done when.** Unit tests show each fault doing what the table says, and the same seed produces the same pattern of faults twice.

#### C5. A seeded schedule of faults
*By hand · Step 23 · Needs: C4 · Medium*

**Build.** A generator that turns a seed and a difficulty level into a list of timed fault events: crash this replica, restart it, block these links, unblock them. The `Sim` adds them to its event list at the start of a run. Fault events change what the `Sim` does and never reach a node as a message. The same events are what the web page's fault buttons will inject by hand in Phase 3.

**Rules.**
- Three levels, in the spirit of the TigerBeetle demo:

| Level | Network | Faults |
|---|---|---|
| Calm | Short delays, nothing lost. | None. |
| Rough | Longer delays, some loss and duplication. | One replica at a time crashed or cut off, so a majority can always talk to each other and to the driver. |
| Hostile | Delays longer than the election timeout, heavy loss and duplication. | Anything, including a majority down at once, one-directional partitions, and faults in quick succession. |

- Every schedule ends with a **heal**: all replicas restarted, all links unblocked, network set to calm. The run then continues for a fixed stretch of simulated time, so that there is a known point after which the group ought to make progress.
- At the hostile level the group will often make no progress for long periods. That is expected. Only safety is being tested there until the heal.
- The checkers of E1a, E1b and E2 run throughout, at every level.

**Done when.** A seed and a level always produce the same schedule, and a run at each level reaches its heal with no checker failing.

#### C6. The trace
*Fine to delegate · Step 9 · Needs: D1a · Small*

**Build.** A list of everything the `Sim` did, in order, as a serde-serialisable enum. In this ticket it has the events that can happen so far: message sent, message delivered, node woken, and a replica's role or election term changed.

**Rules.**
- Recording the trace must not change the run. A run with the trace switched off ends in the same state as one with it on.
- The trace is the `Sim`'s. Nodes do not write to it: the `Sim` records what it sees them do (the messages they send, and what their read-only accessors show after each step).
- Every later ticket that makes something new happen in a run adds its own events to the trace. Each such ticket says which.

**Done when.** A run of three replicas electing a leader can print its trace as readable lines, and as JSON.

### D. Replica and client

The replica and the group client live in `crates/node`, because they are the system itself and must not depend on the simulation. The driver (D4) is the exception: it exists only to feed the simulation, so it lives in `crates/host`.

#### D1a. The replica: carrying Raft messages
*By hand · Step 8 · Needs: A3, B2, C2 · Small*

**Build.** A node, `Replica`, that owns one Raft member whose command type is `Request`. It hands `Message::Raft` messages and wakes to its member, and turns each message the member wants sent into a `Send` effect carrying `Message::Raft`.

**Rules.**
- A replica is created with its own `NodeId`, the ids of the other replicas of its airport, a `Config`, a `Durable` and a generator. Its member's peers are those other replicas.
- A `Message::Raft` is accepted only from a replica of its own airport. From anyone else it is a bug in the sender, and fails loudly.
- A `Message::Request` or `Message::Reply` is ignored in this ticket.
- The replica never delivers anything itself. It returns effects, and its host does the sending.
- The replica's `next_wake` is its member's.
- It offers its member's `status()` and `log()` through read-only accessors.

**Done when.** Three replicas, each behind a `SimHost` on the perfect network, elect exactly one leader and keep it.

#### D1b. The replica: applying entries and answering requests
*By hand · Step 15 · Needs: D1a, B5 · Medium*

**Build.** The replica gains an `Airport`. For every `Committed` effect from its member it applies the entry's command to the airport. It also starts handling `Message::Request`.

**Rules.**
- The airport is only ever changed by applying committed entries, in order.
- An empty entry (`Payload::Noop`) is skipped.
- A replica always starts with `Airport::new` and builds its airport only from `Committed` effects, from position 1. It keeps nothing about the airport anywhere else.
- After applying each entry the replica records the position and the airport's fingerprint, and offers both through a read-only accessor.
- **A request arrives.** The replica gives it to its member as a `Propose`. If the member answers `NotLeader`, the replica sends `ClientReply::NotLeader` with the same hint back to the sender.
- **A request is applied.** If the replica's member is the leader at that moment, the replica sends `ClientReply::Done`, with the request's `seq` and the airport's outputs, to the address the request came from. It remembers that address in memory only, from when the request arrived. A leader that never saw the request arrive stays silent.
- In this ticket every committed request is applied, even one that appears in the log twice.
- The trace gains one event: entry applied, with its position and the fingerprint afterwards.

**Done when.** On the perfect network, a test that sends requests straight to the leader gets a `Done` for each, and all three replicas report the same fingerprint at every position.

#### D2. Filtering duplicate commands
*By hand · Step 18 · Needs: D1b, D3 · Medium*

**Build.** A table in the replica that recognises a request it has already applied. From here on, the same request can appear in the log more than once and still change the airport once.

**Rules.**
- Each replica keeps a table with one row per `ClientId`: the highest `seq` applied for that client, and the outputs that application produced.
- When a committed `Request` is about to be applied:
  - If its `seq` is one more than the client's row, apply it, and store the outputs in the row.
  - If its `seq` equals the client's row, do **not** apply it. If this replica is the leader, send the stored outputs again.
  - If its `seq` is lower than the client's row, ignore it.
  - A `seq` more than one above the row cannot happen with a correct client. Treat it as a bug and fail loudly.
- The table is changed only by applying committed entries, so it is identical on all replicas at the same position. Include it in the fingerprint the replica reports.
- The table is not durable. Like the airport, it starts empty and is rebuilt from the log.

**Tests.**
- The same `Request` committed at two positions changes the airport once, and the second produces the same reply as the first.
- A retried `RequestLanding` does not produce `Rejected: DuplicateFlight` and does not change the rejected count.
- Two replicas given the same log, including repeats, have the same table and the same fingerprint.
- A replica built again from the same log ends with the same table.

#### D3. The group client
*By hand · Step 16 · Needs: D1b · Medium*

**Build.** The code that talks to one airport. It is given commands, gets each one agreed by the replicas, and hands back the outputs. It is not a node and has no address of its own. It is a plain value that a node holds and steps, the way a replica holds a Raft member, so that any node that needs to command an airport can use the same code. It lives in `crates/node`.

A suggested shape, signatures only:

```rust
impl GroupClient {
    pub fn new(client: ClientId, replicas: Vec<NodeId>, config: ClientConfig) -> Self;
    pub fn submit(&mut self, command: Command);          // queued behind anything outstanding
    pub fn step(&mut self, now: Ms, input: ClientInput) -> Vec<ClientEffect>;
    pub fn next_wake(&self) -> Option<Ms>;               // the resend timeout
}

pub enum ClientInput  { Wake, Reply { from: NodeId, reply: ClientReply } }
pub enum ClientEffect { Send { to: NodeId, request: Request }, Done { outputs: Vec<Output> } }
```

**Rules.**
- The client knows the replicas only by their `NodeId`s. It never constructs, holds or calls a replica.
- Submitted commands are queued and handled in the order they were submitted.
- The client has at most one request outstanding. It does not send request *n+1* until it has a `Done` reply for request *n*.
- Each new command gets the next `seq`, starting at 1. A resend uses the same `seq`.
- The client sends to the replica it believes is leader. On `NotLeader` it follows the hint if there is one, and otherwise tries another replica.
- If no reply arrives within a timeout, it resends, to a different replica.
- A reply whose `seq` is not the one outstanding is ignored.
- `Done` is emitted once per command, in the order the commands were submitted.
- Like a Raft member, it is told the time and never reads a clock, and it sends nothing itself: whatever holds it turns its `Send` effects into its own.

**Done when.** A test that hands messages between one group client and three replicas by hand, with no host, gets a command agreed and its outputs returned, and survives a `NotLeader` and a reply that the test throws away.

#### D4. The scenario driver
*Fine to delegate · Step 17 · Needs: D3, C6 · Small*

**Build.** A node, in `crates/host`, that holds one group client. It is given a `Scenario`, submits its commands in order, and collects the outputs. Together with it, the function that builds a whole run: one driver and three replicas, each with its generator from the seed, handed to the `Sim`.

**Rules.**
- The driver is the only node that is not part of the system. It stands in for the real-world sources of events, which in production would be clients of their own holding the same group client. It lives in `host` so that `node` holds nothing a real deployment would not ship.
- The driver sends world events only, as commands. It never crashes a replica or touches the network: faults belong to the `Sim`.
- The driver has a host like any other node, and its messages cross the `Sim`'s network like any others.
- The `Sim` now holds nodes of two kinds. How it does so (an enum, or trait objects) is up to you, but a replica's read-only accessors must still be reachable through it.
- The trace gains two events: the driver sent a request, and the driver received a reply.

**Done when.** On the perfect network, the driver plays a whole demo scenario and the outputs it collected, in order, equal `scenario::run`'s outputs for the same scenario, and every replica's fingerprint equals `scenario::run`'s final fingerprint.

### E. Checkers

The checkers run inside the `Sim` after every event. They see each replica only through its read-only accessors. A failure stops the run and reports the seed, the simulated time, and which rule broke.

Checkers belong to the simulation, not to the system: no node and no host knows they exist, and they are the one place allowed to look at several nodes at once.

Write the checkers with the same discipline as `tests/invariants.rs` in the airport crate: they may share types with the code they check, but none of its logic.

#### E1a. One leader per term
*By hand · Step 10 · Needs: C6 · Small*

**Build.** The place in the `Sim` where checkers run, the way a failure is reported, and the first checker.

| Rule | What must hold |
|---|---|
| One leader per term | No two members are ever leader in the same election term. This holds across the whole run, not just at one instant. |

**How.** The checker has to remember, for the whole run, who has been leader in each term.

**Done when.** A long run of three replicas on the perfect network passes, and a unit test feeds the checker a deliberately broken state and sees it fail.

#### E1b. The rest of Raft's safety rules
*By hand · Step 20 · Needs: E1a, C3 · Medium*

**Build.** One more checker per rule. With E1a's rule, the first four here make up the five guarantees stated in the Raft paper.

| Rule | What must hold |
|---|---|
| Leaders only append | While a member is leader, it never removes or changes an entry in its own log. |
| Logs match | If two members' logs have an entry with the same term at the same position, their logs are identical from position 1 up to that position. |
| Leaders are complete | Once an entry is committed, every member that becomes leader in a later term has it in its log. |
| Same entry at each position | No two replicas ever apply different entries at the same position. |
| Terms only rise | A member's election term never decreases, including across a crash and restart. |
| One vote per term | A member's recorded vote never changes within an election term, including across a crash and restart. |
| Commit only rises | Within one life of a member, its commit position never decreases, and a committed entry is never removed from any log. |

**How.** Several of these need the checker to remember things for the whole run, such as what has been committed at each position. To see a member's vote, `status()` may need to report it.

**Done when.** A long run on the perfect network that crashes and restarts each replica in turn passes all seven, and each has a unit test that feeds the checker a deliberately broken state and sees it fail.

#### E2. The airport's rules, end to end
*By hand · Step 21 · Needs: E1b · Medium*

**Build.** Three checkers above the Raft level.

| Rule | What must hold |
|---|---|
| Replicas agree | Any two replicas that have applied the same position report the same fingerprint at it. |
| Exactly once | For each client and `seq`, each replica changes its airport at most once per life, however many times the request appears in the log. |
| Same answer as one airport | At the end of the run, every live replica's airport fingerprint, and the driver's collected outputs in order, equal what `scenario::run` gives for the same scenario with no replication at all. |

**Why the third rule is so strong.** With one client sending one request at a time, the agreed log has to contain the scenario's commands in the scenario's order. So a correct replicated run, however badly the network behaved, must end in exactly the state Phase 1 computes. And since Phase 1's own tests show that state obeys the aviation rules, there is no need to re-check separation or closures here.

**Done when.** All three pass on the perfect network, with and without a replica crashed and restarted part way through, and the third is the final line of every run's report.

#### E3. Progress once the faults stop
*By hand · Step 24 · Needs: C5 · Small*

**Build.** A check at the end of every run, after the heal at the end of the fault schedule.

**Rules.** Within a fixed stretch of simulated time after the heal:
- there is a leader;
- the driver has received the outputs of every command in the scenario;
- all three replicas have applied the same last position.

**Done when.** A run that would otherwise sit forever with no leader is reported as a failure with its seed, not left to hang.

#### E4. Proof that the checkers can catch mistakes
*By hand · Step 25 · Needs: E3 · Medium*

**Build.** A set of switches, compiled only for tests, each of which breaks the implementation in one specific way. The switches sit in `raft` and `node`, where the mistakes would be made. They are the one permitted exception to "nothing is compiled differently", and they must not exist in a normal build. For each switch, a test runs seeds until a checker fails, and fails itself if none does within a fixed number of seeds.

**Why.** A simulator that has never caught a bug has not been shown to work. This is the only way to know that "ten thousand seeds passed" means something.

> **Spoiler.** The list below names well-known mistakes in Raft implementations. If you want to find them yourself, do not read it until your own implementation passes every checker at the hostile level.

| Switch | The mistake |
|---|---|
| 1 | Grant a vote without comparing logs. |
| 2 | Forget who you voted for when restarting. |
| 3 | Forget the election term when restarting. |
| 4 | Commit an entry from an earlier term as soon as a majority holds it. |
| 5 | On accepting entries, always cut the log off after the last one sent, even when nothing conflicted. |
| 6 | As a follower, set the commit position to whatever the leader says, even beyond what the accepted message covered. |
| 7 | Count two copies of the same vote reply as two votes. |
| 8 | Let a reply from an earlier election term update what the leader believes a follower holds. |
| 9 | Skip the duplicate table and apply every committed request. |
| 10 | In the group client, give a resend a new `seq`. |

**Done when.** Every switch is caught, and the test output names which checker caught it and at which seed. Any switch that is never caught means a checker or the fault schedule is too weak, and that is the thing to fix.

### F. Bulk runs and tooling

#### F1. Running many seeds from the command line
*Fine to delegate · Step 26 · Needs: E4 · Small*

**Build.** A new `airport-sim` subcommand that runs a range of seeds at a chosen fault level against a short scenario, stops at the first failure, and prints the seed, the rule that broke, and the exact command to replay it with the trace on.

**Done when.** `just` has a recipe for a quick run (a few hundred seeds) and an overnight run (as many as fit), and a deliberately broken build is reported with a seed that replays to the same failure.

#### F2. Run it twice
*Fine to delegate · Step 27 · Needs: F1 · Small*

**Build.** A test that runs the same seed twice natively and once as WebAssembly, and compares the three traces entry by entry. This extends the existing comparison in `web/src/sim.test.ts`.

**Done when.** It passes for several seeds at each fault level.

#### F3. Automation
*Fine to delegate · Step 28 · Needs: F2 · Small*

**Build.** The automatic checks on every commit run a few hundred seeds at each level, plus the E4 tests.

**Done when.** A commit that breaks agreement fails the automatic checks with a seed in the output.

### G. The web view

#### G1. Expose a replicated run to the browser
*Fine to delegate · Step 29 · Needs: F1 · Small*

**Build.** A function in the `wasm` crate that takes a seed and a fault level and returns the trace as JSON, alongside the existing `runScenario`. The `wasm` crate stays a thin wrapper around `host`: the nodes it runs are the ordinary ones from `node`.

#### G2. The replica view
*Fine to delegate · Step 30 · Needs: G1 · Medium*

**Build.** A second page beside the runway timeline. Three boxes, one per replica, showing role, election term, last log position, commit position and state fingerprint. Beside them one box for the driver, showing its outstanding request and which replica it believes is leader. Messages drawn moving between all four. Crashed replicas greyed out, blocked links shown cut. A seed box, a fault level selector, and play, pause and step controls that walk through the trace.

**Done when.** Typing in a seed printed by an overnight failure shows that failure happening.

### H. Optional extras

All by hand. None is needed to finish Phase 2. Each is a self-contained thing to learn.

| Ticket | What | Why it is interesting |
|---|---|---|
| H1 | Faster log repair: on a refusal, the follower says enough for the leader to skip back a whole term at once. | Section 5.3 of the Raft paper sketches it. Matters when logs are long. |
| H2 | A trial election before the real one, so a member that was cut off cannot disrupt a healthy leader when it returns. | Known as "pre-vote". The hostile level will show you the problem it solves. |
| H3 | A leader that steps down if it cannot reach a majority for a while. | Stops a cut-off leader accepting proposals it can never commit. |
| H4 | Discarding old log entries, with a saved copy of the airport and the duplicate table. | Needs `Airport` to be saveable, and a new message for followers that are too far behind. The largest of these. |
| H5 | A second client (a second driver with its own `ClientId`) sending its own commands at the same time. | Exercises one table row per client. The "same answer as one airport" rule has to be restated: replay the agreed log through a fresh airport and compare. |
| H6 | A production host: a second binary that runs one node per process, with messages over TCP, the machine's clock, and `Durable` in a file. The binary is the same for every kind of node; which node it runs, and the addresses of its peers, come from configuration. Three processes make one airport, and a fourth plays the client, sending a scenario's commands as the driver does. | It is the proof that the nodes are what they claim to be. It needs a way to turn `Message` into bytes, and a crate of its own that is exempt from the determinism ban, since it must read a real clock. Nothing in `node` or `raft` should need to change, and if something does, that is the finding. Where airport time comes from in production is out of scope (section 5), so the client sends the scenario's own `AdvanceTime` commands. |

## 8. Finished when

Phase 2 is finished when all of these are true.

1. Every ticket in pieces A to F is done.
2. `det`, `airport`, `raft` and `node` build with no dependency on `host`, and nothing in them is compiled differently for the browser.
3. An overnight run at the hostile level completes with no checker failing.
4. Every switch in ticket E4 is caught.
5. The same seed gives the same trace natively, twice, and as WebAssembly.
6. A failing seed, produced on purpose with an E4 switch, can be typed into the web view and watched.

## 9. Reading

- [In Search of an Understandable Consensus Algorithm (the Raft paper, extended version)](https://raft.github.io/raft.pdf). Figure 2 is the one-page summary that tickets B2 to B5 restate. Figures 7 and 8 are used as tests in B4 and B5.
- [Diego Ongaro's dissertation](https://github.com/ongardie/dissertation). Chapter 6 covers clients and duplicate filtering, which is ticket D2.
- [Students' Guide to Raft](https://thesquareplanet.com/blog/students-guide-to-raft/). A catalogue of the mistakes students make. It is a spoiler in the same way as ticket E4.
- [tikv/raft-rs](https://github.com/tikv/raft-rs). Not used in this project, but written in the same "pure logic, no clock or network" shape, so useful to read when stuck on structure.
- [We Put a Distributed Database In the Browser (TigerBeetle)](https://tigerbeetle.com/blog/2023-07-11-we-put-a-distributed-database-in-the-browser/). The fault levels in ticket C5 follow its three levels.

## 10. Appendix: shape of `step` and `next_wake` (B1 to B6)

This is an overview of how the pieces in tickets B1 to B6 fit together inside one Raft member. It adds no new requirements. Where it picks between options, the choice is marked as a suggestion.

### 10.1 Roles

```mermaid
stateDiagram-v2
    [*] --> Follower: new / restart (from Durable)
    Follower --> Candidate: Wake past election deadline
    Candidate --> Candidate: Wake past election deadline (new term, new election)
    Candidate --> Leader: majority of votes in this term
    Candidate --> Follower: AppendEntries with term >= mine
    Leader --> Follower: any message with a higher term
    Candidate --> Follower: any message with a higher term
```

A crash is not a transition. The host throws the whole replica away and builds a new one, member included, from `Durable`, which always starts as a follower (B6).

### 10.2 State, split by what survives a crash

| `Durable` (kept) | Volatile (lost) |
|---|---|
| `term`, `voted_for`, `log` | `role`, `commit`, `leader_hint` |
| | `election_deadline: Option<Ms>` (follower, candidate) |
| | `votes: set of NodeId` (candidate) |
| | `heartbeat_deadline: Option<Ms>`, `next[peer]`, `matched[peer]` (leader) |

### 10.3 Shape of `step`

```text
step(now, input):
    effects = []

    # 1. Time first. A Wake that is early or late is harmless because we only
    #    compare against our own deadlines. Checking on every input, not just
    #    Wake, means a late Wake can never hide an expired timer.
    if role is Leader and now >= heartbeat_deadline:
        send_append_to_all(); heartbeat_deadline = now + cfg.heartbeat
    if role is not Leader and now >= election_deadline:
        start_election(now)

    # 2. Then the input.
    match input:
        Wake                  => nothing more to do
        Propose(cmd)          => if Leader: append Entry{term, Command(cmd)}; send_append_to_all(); advance_commit()
                                 else:      effects.push(NotLeader{hint: leader_hint})
        Message{from, msg}    => handle_message(from, msg)

    return effects
```

`advance_commit()` after a `Propose` matters for a cluster of one: the leader alone is a majority, so no reply will ever arrive to trigger it.

### 10.4 `handle_message`

Every message first goes through the term rule (B2), whatever its type:

```text
handle_message(from, msg):
    if msg.term > term:
        term = msg.term; voted_for = None; become Follower; leader_hint = None
    if msg.term < term:
        # stale. Requests get a refusal that carries our term; replies are dropped.
        if msg is a request: send refusal(term) to from
        return
    dispatch on msg type...
```

| Message | Handling |
|---|---|
| **RequestVote** | Grant if `voted_for` is `None` or `from`, **and** the candidate's last (term, index) is at least ours. On grant, set `voted_for = from` and reset the election deadline. On refusal, do **not** reset it. |
| **VoteReply** | Ignore unless we are a candidate in this term. Add the voter to `votes` (a set, so duplicates do nothing). On a majority, `become_leader`. |
| **AppendEntries** | Same term as ours, so there is a leader: become Follower if candidate, set `leader_hint = from`, reset the election deadline. Run the consistency check (B3). Refuse on mismatch. Otherwise delete any conflicting suffix, append the new entries (B4), set `commit = min(leader_commit, index of last entry this message vouches for)`, and emit `Committed` for each newly covered position (B5). The reply states how far the logs are known to match. |
| **AppendReply** | Ignore unless we are Leader in this term. On success: `matched[from] = max(matched[from], reply.matched)`, `next[from] = matched[from] + 1`, then `advance_commit()`. On refusal: `next[from] = max(1, next[from] - 1)` and resend to that peer. |

Reasons for the choices above:
- Replies carry what they matched rather than "the last thing I sent", and `matched` only moves up, so duplicated, late or reordered replies cannot move it backwards.
- Only a valid message from a current-term leader, or a granted vote, resets the election deadline. A refused vote or a stale-term message must not, or a member that is being ignored could stay quiet forever.

### 10.5 Transitions

```text
start_election(now):
    term += 1; voted_for = self; role = Candidate; votes = {self}
    election_deadline = now + random(base, 2*base)       # fresh random draw every time
    send RequestVote(term, last_index, last_term) to each peer
    if votes is already a majority: become_leader(now)    # cluster of one

become_leader(now):
    role = Leader; election_deadline = None
    for each peer: next[peer] = log.len() + 1; matched[peer] = 0
    append Entry{term, Noop}                              # B5: lets older entries commit
    send_append_to_all(); heartbeat_deadline = now + cfg.heartbeat
    advance_commit()                                      # cluster of one

advance_commit():
    # highest N above commit where a majority hold N (leader counts itself)
    # AND log[N].term == current term; never move backwards
    for each newly committed position i: effects.push(Committed{i, log[i]})
```

### 10.6 `next_wake`

It is a pure read of the stored deadlines. It must not draw from the `Rng`, so two calls in a row give the same answer.

```text
next_wake():
    match role:
        Leader                 => heartbeat_deadline     # a leader has no election timer
        Follower | Candidate   => election_deadline
```

In practice this is always `Some`. `None` is only needed for a leader with no peers, which has nothing to send. A replica reports its member's `next_wake` as its own, and its host re-reads it after every `step` and asks for a new `Wake` if it changed (C2). Older `Wake`s still fire and are ignored by the check at the top of `step`.

### 10.7 Setting deadlines in `new`

`Member::new(.., now)` takes a time so it can set `election_deadline = now + random(base, 2*base)` straight away. After a restart this makes the member wait a full timeout before it may stand for election, which gives a surviving leader time to reach it first (suggestion, not required by B6).

## 11. Appendix: how the nodes, the hosts and the simulation fit together (A3, C2, D1a to D4)

Like section 10, this adds no requirements.

### 11.1 Layers

```text
host        Sim       one per run: clock, queue, fake network, faults, checkers, trace
            SimHost   one per node: delivers, wakes, tells the time, keeps Durable
            Driver    a node for the simulation only: a GroupClient and a scenario
  |  a host drives its node through the Node trait only
node        Replica       a Node; could be a process of its own
            GroupClient   not a node; held by any client that commands an airport
  |  a replica contains
raft        Member<Request>   inputs in, effects out; no address of its own
airport     Airport           apply a command, get outputs
det         Rng, fingerprint, NodeId, Term, Index, Ms
```

Dependencies only point downwards. `cli` and `wasm` sit on top of `host`. A production host (H6) would sit beside `host`, on top of `node`.

### 11.2 One command, start to finish

```text
Driver:     client.submit(cmd)                   -> Send Request to replica 2 (believed leader)
Driver      --Request{client, seq, cmd}-->       Replica 2
Replica 2:  member.step(Propose(request))        -> Send AppendEntries to replicas 1 and 3
Replica 2   --Raft(AppendEntries)-->             Replicas 1, 3
Replicas 1, 3 --Raft(AppendReply)-->             Replica 2
Replica 2:  member emits Committed               -> duplicate table, then Airport::apply
Replica 2   --Reply(Done{seq, outputs})-->       Driver
Driver:     client.step(Reply)                   -> Done{outputs}
```

Each arrow is one `Effect::Send`. The sender's host hands it to the `Sim`, and the `Sim` later hands it to the receiver's host as a delivery. Replicas 1 and 3 apply the same entry when they learn it is committed, and stay silent because they are not the leader.

### 11.3 Inside `Sim::step`

```text
step():
    pop the earliest event, or return false
    clock.advance_to(its time)
    Wake { node }                 => step_host(node, Input::Wake)
    Deliver { from, to, message } => step_host(to, Input::Message { from, message })
    (C3, C5 add: Crash, Restart, Block, Unblock, Heal)
    run the checkers

step_host(id, input):
    if the host's node is crashed: drop the input
    effects = host.step(clock.now(), input)
    for each Send { to, message }:
        let the network decide: drop, or push Deliver at now + delay (and perhaps a second copy)
    if host.wake_to_schedule() is Some(at): push a Wake at `at`
```

### 11.4 What a production host does instead

The same job as `SimHost`, for one node, with nothing shared: read a message from the socket or wait until `next_wake`, call `step` with the machine's time, save the node's durable state to its file, then write each `Send` to the socket for its address. There is no `Sim`, because the real network and the operating system already do what it does. Nothing in the node changes, and the host does not change with the kind of node: a replica of an airport, a client, and later a replica of an area controller all run under the same production host. That is the whole point of the split, and ticket H6 is the test of it.
