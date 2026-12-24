# Airport Simulator: invariants to assert

Reviewed at commit `dead33d` plus the uncommitted `host/src/{hash,seeds}.rs`, against the design proposal (Phases 0 and 1) and the Phase 2 spec in the vault (the 1,210-line version, which is newer than `design/phase-2-spec.md` in the repo).

I built a scratch copy with Rust 1.97.0 and ran it. All 78 existing Rust tests pass. Where this document says **fires today**, I confirmed the behaviour with a throwaway probe test on that copy; nothing in your repo was touched.

> **Vocabulary, since the Phase 2 spec was revised.** A *node* is now any participant in the protocol (in Phase 2, a replica), and the Raft participant inside a replica is a *member* (`raft::Member`, formerly `BrowserNode`). The N-numbered invariants below are the member's; their IDs are unchanged. Where older text in this document says "node" about Raft, read "member". Every node now has its own host (`SimHost`), and the hosts share one `Sim`, so the entries for `ChildHost` and `BrowserHost` in section 6 have been replaced.

## 1. Ground rules

**What is an invariant and what is input.** The airport receives its commands from a replicated log. If `Airport::apply` panics on a command, all three replicas panic at the same log position and the group can never recover. So:

- A state the code itself should have made impossible gets an **assertion**.
- Anything a `Command`, a scenario JSON file or a CLI argument can cause gets a **rejection** (`Output::Rejected`, `ConfigError`, `Err(String)`), never an assertion. Section 2 lists the inputs that reach a panic today and need a rejection first.
- Messages between Raft members sit in between. Every member runs your code, so a malformed message is a bug in the sender, and asserting on receipt is right for the simulator. If Rule 3 is ever used to put this on a real network, those become validation.

**Which macro.**

| Form | Use for | Why |
|---|---|---|
| `const _: () = assert!(..)` | Facts about the data tables and constants | Fails the build, not the run. |
| `assert!` | Any O(1) check | Always on, so the native build and the release WebAssembly build stop at the same step. `debug_assert!` would make a debug run and a browser run disagree. |
| `fn check_invariants(&self)` behind `#[cfg(any(test, debug_assertions, feature = "paranoid"))]` | Whole-state scans (O(n)) | Called at the end of `Airport::apply` and `Member::step`, and from `tests/invariants.rs` after every command. The bulk seeded runs of Phase 2 turn the feature on: the seed sweeps (`just seeds`, `seeds-overnight`, `seeds-mistake` and CI's) build the CLI with its `paranoid` feature. |
| `expect("…")` / `unreachable!("…")` | Replacing a silent `else { return }` on an impossible branch | Several of these exist today and hide broken state. Listed per function below. |

**Two workspace-level changes that do most of the work.**

- **G1.** Add `overflow-checks = true` to `[profile.release]`. Today an integer overflow panics in debug and silently wraps in release, and the browser runs release. That is a determinism break between the two builds the project promises are identical. With this one line every `+` on `Ms`, `Seq`, `Term`, `Index` and the stats counters becomes an assertion in both.
- **G2.** Remove `#[non_exhaustive]` from the types in `det::objects` and `host::seeds::Stream`. They are only matched inside this workspace, and the attribute forces a `_ => todo!()` arm in `raft` (there are two today). Without it the compiler proves exhaustiveness and no runtime check is needed.

**Assertions must not change the run.** No assertion may draw from an `Rng`, allocate into saved state, or reorder anything.

Column **Kind**: PRE = precondition, POST = postcondition, INV = holds whenever the struct is at rest, CONST = compile time, LOOP = inside a loop.

## 2. Inputs that reach a panic today (reject these, do not assert)

| ID | Input | What happens now | Suggested fix |
|---|---|---|---|
| X1 | `RequestLanding { earliest_ms: u64::MAX }` then any `AdvanceTime`, on an airport with a hold limit | **Fires today:** `attempt to add with overflow` in `divert_overdue` (`key.ready_ms + hold`). In release it wraps and the flight is diverted at a nonsense time. | A `MAX_TIME_MS` constant (say 100 simulated years). `request` and `advance_time` reject anything above it with a new `RejectReason::InvalidTime`. Then INV A12 below can assert `now_ms <= MAX_TIME_MS`. |
| X2 | `AdvanceTime { now_ms: u64::MAX }` with a flight ready | **Fires today:** overflow in `perform` (`at_ms + occupancy`). | Same cap as X1. |
| X3 | Scenario JSON with huge `exit_extra_ms`, `mayday_inspection_ms`, `max_arrival_hold_ms` or `final_approach_nm` | Unbounded, so the same overflows are reachable from a config file. | Bound each in `AirportConfig::validate` with a new `ConfigError::OutOfRange(field)`. |
| X4 | Runway end name that is empty or contains `/` | `is_named` and `runway_index` become ambiguous (`"09/27"` could be an end or a full name). | Reject in `validate`. |
| X5 | `policy::curfew` with `start_of_day_ms` more than a day after `end_of_day_ms` | **Fires today:** `attempt to subtract with overflow` (start 31 h, end 6 h). Start 30 h gives a zero-length curfew. | These arguments come from code, not from a user, so here an assertion is right: see P1. |

## 3. Phase 0: the build

These are invariants of the repository, enforced by tooling, not by `assert!`.

| ID | Invariant | Enforced by |
|---|---|---|
| Z1 | No real clock, `HashMap`/`HashSet`, threads, locks or float arithmetic in simulation crates. | `clippy.toml`, `[workspace.lints]`. Already in place. |
| Z2 | Debug and release agree on overflow. | G1 above. **Not in place.** |
| Z3 | `wasm-bindgen` version is the same in `Cargo.toml`, `justfile` and `ci.yml`. | Nothing today. See test case P0-2. |
| Z4 | `size_of::<usize>() <= 8`, so `Fnv1a::write_usize` loses nothing. | `const _: () = assert!(size_of::<usize>() <= 8);` in `fingerprint.rs`. |
| Z5 | Gaps in the ban list worth closing: `std::env::var`, `std::sync::atomic`, `std::sync::mpsc`, `std::collections::hash_map::RandomState`, `std::thread::current`. | Extend `clippy.toml`. |

## 4. `det` crate

### `rng.rs`

| ID | Function | Kind | Invariant |
|---|---|---|---|
| R1 | `Rng::new` | POST | `s != [0; 4]`. The all-zero state is the one state xoshiro can never leave. SplitMix64 cannot produce it, so this is truly impossible. |
| R2 | `Rng::below(n)` | POST | `n == 0 \|\| result < n`. |
| R3 | `Rng::below(0)` | — | Decide: it returns 0 today and a test pins that. Every current caller that passes 0 does so by accident (`traffic::generate` with an empty mix or zero duration). I would keep the behaviour and assert at the callers instead (T1, T2). |

### `ids.rs`

| ID | Function | Kind | Invariant |
|---|---|---|---|
| I1 | `Ms + Ms` | POST | No overflow: `Ms(self.0.checked_add(rhs.0).expect("simulated time overflow"))`. G1 covers it too, but this gives a message. |
| I2 | `Index` | INV | Positions start at 1. Any helper that turns an `Index` into a slot in `log` asserts `1 <= index.0 && index.0 <= log.len()`. `Index(0)` is only legal as "before the first entry" (`prev_index`, `matched`, `commit`). |
| I3 | `Term` | INV | `Term(0)` is only the term of a node that has never seen an election. No entry and no message carries term 0. |

### `config.rs` (`det::Config`)

| ID | Function | Kind | Invariant |
|---|---|---|---|
| C1 | `Node::new` (or a new `Config::validate`) | PRE | `heartbeat_interval > 0`, `base_election_timeout > 0`, and `heartbeat_interval < base_election_timeout`. Otherwise followers time out between heartbeats and no leader survives. |
| C2 | same | PRE | `2 * base_election_timeout` does not overflow. |

### `objects.rs`

Written for the field types the spec's section 11.11 asks for (`prev_term: Term`, `entries: Vec<Entry<C>>`, `Index` not `usize`).

| ID | Type / function | Kind | Invariant |
|---|---|---|---|
| O1 | `Durable` (checked in `Member::new`) | PRE | Every `entry.term >= 1`, entry terms never decrease along the log, and the last entry's term `<= durable.term`. |
| O2 | `Durable` | PRE | `term == 0` implies `voted_for == None` and an empty log. |
| O3 | `Durable` | PRE | `voted_for`, if set, is this node or one of its peers. |
| O4 | `Message` (checked on receipt) | PRE | `term >= 1`. |
| O5 | `AppendEntries` | PRE | `prev_index == 0` exactly when `prev_term == 0`. Entry terms never decrease, the first is `>= prev_term`, the last is `<= message.term`. `leader_commit <= prev_index + entries.len()` is **not** required (the leader may be further ahead), which is why N26 exists. |
| O6 | `AppendReply` (leader side) | PRE | For a same-term successful reply, `last_match_index <= log.len()`. A follower cannot hold more of this term's log than the leader has. |
| O7 | `Effect::Send` (checked where effects are built) | POST | `to != self.id`, `to` is a peer, and `message.term == self.term` at the moment of sending. |
| O8 | `Effect::NotLeader` | POST | `hint != Some(self.id)`, and it is only emitted in answer to `Propose`. |
| O9 | `Effect::Committed` | POST | Within one `step`, indices are consecutive, start at the old commit position plus one and end at the new one, and each carries the entry the log holds there (`check_committed`). |
| O10 | `RequestVote` (checked on receipt) | PRE | `last_log_index == 0` exactly when `last_log_term == 0`, and `last_log_term < message.term`: a candidate raised its term before asking, and no entry in its log is from a term later than the one it left. |

## 5. `raft` crate: `Member`

### Struct invariants (`check_invariants`, run at the end of `new` and of every `step`)

| ID | Invariant | Note |
|---|---|---|
| N1 | `id` is not in `peers`, and `peers` has no repeats. | `cluster_size` is wrong otherwise. The existing `assert_ne!(cs, 0)` in `majority` can never fire, since `cs` is `len + 1`; N1 is the check that actually protects it. |
| N2 | `2 * majority() > cluster_size()` and `2 * (majority() - 1) <= cluster_size()`. | True for the formula today (verified for 1 to 6 nodes: 1, 2, 2, 3, 3, 4). |
| N3 | Leader: `heartbeat_deadline.is_some()` (unless it has no peers) and `election_deadline.is_none()`. Follower or candidate: `election_deadline.is_some()` and `heartbeat_deadline.is_none()`. | **Fires today:** `new` leaves both `None`, so a new node can never start an election. Spec 10.7 sets the election deadline in `new`. |
| N4 | `next_wake()` equals the deadline for the current role. | **Fires today:** the `next_wake` field is set to `None` in `new` and never written again, so the host would never schedule a `Wake`. Spec 10.6 makes it a pure read of the deadlines; deleting the field removes the invariant. |
| N5 | Candidate: `voted_for == Some(id)`, `votes` contains `id`, and `votes` is a subset of `{id} ∪ peers`. | **Fires today** on the subset part: a `VoteReply` from `NodeId(99)` is counted. |
| N6 | Leader: `voted_for == Some(id)`. | A leader won this term having voted for itself, and any term change demotes it first. |
| N7 | Not a candidate: `votes` is empty. | Clear it on every role change. |
| N8 | Log shape: O1 holds for `log` and `term` at all times. | |
| N9 | `commit <= log.len()`. | Also checked each time the commit position moves (`commit_up_to`). |
| N10 | Leader: `next` and `matched` have exactly one entry per peer, and for each peer `1 <= next[p] <= log.len() + 1`, `matched[p] <= log.len()`, `matched[p] < next[p]`. Not a leader: both are empty. | Only a leader tracks its followers, and a new term starts them afresh. |
| N11 | `leader_hint != Some(id)` unless this node is the leader. | |

### Step-level invariants (compare the state at the start and end of one `step`)

| ID | Invariant | Raft rule it protects |
|---|---|---|
| N12 | `now >= self.now`, then store it. | Time never goes backwards for a node. Today `self.now` is set in `new` and never updated. |
| N13 | `term` never decreases. | Terms only rise. |
| N14 | If `term` did not change and `voted_for` was `Some(x)`, it is still `Some(x)`. | One vote per term. |
| N15 | If the node was leader at the start and is leader at the end in the same term, its old log is a prefix of its new log. Cheap form: `log.len()` did not shrink and the old last entry's term is unchanged. | Leaders only append. |
| N16 | `commit` never decreases. | Commit only rises, within one life of the member. A member rebuilt from `Durable` starts again from 0 (B6). |
| N17 | A role change to leader happens only from candidate; to candidate only from follower or candidate. | The state diagram in spec 10.1. |

### Per function

| ID | Function | Kind | Invariant |
|---|---|---|---|
| N18 | `new` | POST | `role == Follower` whatever `durable` says, `votes` empty, `leader_hint == None`, `commit == 0`, plus C1, O1 to O3, N1. |
| N19 | `handle_message` | PRE | `from != self.id` and `from` is a peer. A message from a stranger or from itself is a routing bug in the replica that runs the member. |
| N20 | `handle_message`, at the dispatch `match` | INV | `message.term == self.term`. Higher terms were adopted and lower ones answered or dropped above it. **Fires today:** a stale *reply* is not returned early (the `return` is inside the `is_request` branch), so it falls through. Probe: a candidate in term 5 with one vote receives `VoteReply` from term 3, counts it, and reaches `become_leader`. |
| N21 | `handle_message`, higher term seen | POST | `voted_for == None`, `role == Follower`, `leader_hint == None`. **Fires today** on the hint: it is set to `Some(from)`, but the sender may be a candidate, so a later `NotLeader` points clients at a node that is not the leader. |
| N22 | `RequestVote`, on grant | POST | `voted_for == Some(from)`, exactly one `VoteReply` is sent to `from` carrying `self.term`, and the election deadline was reset. On refusal the deadline is unchanged. |
| N23 | `VoteReply` | PRE | Counted only if `role == Candidate` (and, by N20, the reply is from this term). |
| N24 | `AppendEntries`, same term | PRE | `role != Leader`. Two leaders in one term is a safety violation: panic with both ids and the term. |
| N25 | `AppendEntries`, on deleting a conflicting suffix starting at position `i` | PRE | `i > commit`. A committed entry is never removed. This is the single most valuable assertion in the crate. |
| N26 | `AppendEntries`, follower commit | POST | `commit == max(old_commit, min(leader_commit, prev_index + entries.len()))`, and N9. |
| N27 | `AppendReply`, on success | POST | `matched[from]` did not decrease, and `next[from] == matched[from] + 1`. |
| N28 | `start_election` | PRE / POST | PRE: `role != Leader`. POST: `term == old + 1`, `role == Candidate`, `voted_for == Some(id)`, `votes == {id}`, and `now + base <= election_deadline <= now + 2 * base`. |
| N29 | `become_leader` | PRE / POST | PRE: `role == Candidate` and `votes.len() >= majority()`. POST: the last log entry is `Noop` with `term == self.term`, `election_deadline == None`, every `matched[p] == 0`, and every `next[p]` is the position of that new `Noop`. |
| N30 | `advance_commit` | POST | For the new commit position `N`: `log[N].term == self.term`, and the number of nodes holding `N` (leader included) is `>= majority()`. |
| N31 | `append_entry` (leader `Propose`) | PRE / POST | PRE: `role == Leader`. POST: `log.len() == old + 1` and the new entry's term is `self.term`. |
| N32 | `reset_heartbeat_deadline` | PRE | `role == Leader`. |
| N33 | `send_append_to_all` | PRE | `role == Leader`. |
| N34 | `send_refusal` | PRE | `term == self.term` and the message being refused was a request. |
| N35 | `step`, `Input::Wake` | — | Must be harmless at any time. **Fires today:** the arm is `todo!()`. |
| N36 | `next_wake` | POST | Calling it twice gives the same answer and leaves `rng` untouched (it takes `&self`, so the compiler already guarantees this as long as `rng` is not put behind a `Cell`). |
| N37 | `into_durable` | POST | Returns exactly `term`, `voted_for`, `log`. Nothing volatile leaks in. |
| N38 | `AppendEntries`, on acceptance (`accept_entries`) | POST | The entry at `prev_index` still has `prev_term`, and the entry at `prev_index + entries.len()` has the term of the last entry sent. By Raft's log matching property the follower's log now equals the leader's up to that position, which is what the reply reports. Entries already held with the same term are left alone, so a repeated or late message never shortens the log (RF-17, RF-18). |
| N39 | `AppendReply`, on refusal (`step_back`) | PRE / POST | PRE: `role == Leader`. POST: if `next[from] > matched[from] + 1` before, it is one lower and the `AppendEntries` is sent again from there; otherwise the refusal is stale or repeated (`from` is known to hold the entry before `next[from]`) and nothing changes. Either way `next[from] > matched[from]`, and the leader's own log is untouched (N15). |

## 6. `host` crate

### `clock.rs`

| ID | Function | Kind | Invariant |
|---|---|---|---|
| K1 | `Clock::advance_to` | PRE | `to >= self.now`. Present. Add a message with both times. |

### `queue.rs`

| ID | Function | Kind | Invariant |
|---|---|---|---|
| Q1 | `push` | PRE | The new key is not already present: `assert!(self.events.insert((at, s), event).is_none())`. This replaces the `max_seq` check. **Fires today:** the current assertion `s > self.max_seq()` panics on the very first `push`, because an empty queue reports a maximum of `Seq(0)` and the first `Seq` is also 0. Nothing can be queued at all. |
| Q2 | `push` | PRE | `at >= floor`, where `floor` is the time of the last `pop`. Nothing may be scheduled in the past. The `floor` field exists but is never written. |
| Q3 | `pop` | POST | The popped time is `>= floor`, then `floor` becomes that time. Popped keys are strictly increasing over the life of the queue. |
| Q4 | `pop` | POST | The popped key equals what `peek` returned. Present. |
| Q5 | `Seq::next` | POST | No overflow. |
| Q6 | struct | INV | `seqs.len() == events.len()`. Or delete `seqs`: it is never pruned on `pop`, so it grows for ever, and `next_seq` alone already guarantees uniqueness. |

### `seeds.rs`, `hash.rs`, `lib.rs`

| ID | Function | Kind | Invariant |
|---|---|---|---|
| S1 | `Seeds::rng` | CONST | The three stream tags (1, 2, 3) are distinct. Make them named constants and `const`-assert it. Independence of streams cannot be asserted cheaply; it is a test (H-S cases). |
| S2 | `Seeds::child` | POST | `child(i).root != self.root`. A child sharing its parent's root would replay the parent's network stream. |
| S3 | `mix` | — | Pure, no invariant. Note that the doc comment says "SplitMix64 finaliser" but all three multiplications use `GOLDEN`; SplitMix64 uses `0xbf58476d1ce4e5b9` and `0x94d049bb133111eb`. Either is deterministic. Pin whichever you keep (test H-M1). |
| L1 | `demo_scenario_json` | POST | Serialising a `Scenario` cannot fail, so `unwrap_or_default()` turning a failure into `""` hides an impossible state. Use `expect`. |

### `seeds.rs` after the revision

S2 is retired: `Seeds::child` was removed with the nested hosts. Every generator in a run now comes straight from the one root, by `Stream`.

### `sim.rs`, `host.rs` and the nodes (spec tickets A3, C2, C3, D1 to D4)

H1, H3 to H5, H7 to H9, H11, H13 and H16 to H20 are asserted or held by construction today, and the group client asserts H6 for its own calls. The rest are for when the code lands.

| ID | Function | Kind | Invariant |
|---|---|---|---|
| H1 | `Sim::new` | PRE | No two nodes share a `NodeId`. Every node has exactly one host. |
| H2 | `Sim::step` | POST | The popped time is `>= clock.now()` (K1), and exactly one host is stepped per `Wake` or `Deliver`, or none if its node is crashed. |
| H3 | `Sim::inject(at, ..)` | PRE | `at >= clock.now()`, and every node in `event.nodes()` is a node this run was built with. |
| H4 | `Sim::step_host` | POST | Every `Send` has `to != id` and `to` a node this run was built with, and becomes zero, one or two `Deliver` events as the network decides (C4). On the perfect network, exactly one. |
| H5 | `SimHost::wake_to_schedule` | POST | Returns `Some(t)` only when `t == node.next_wake()` and `t` differs from the last time returned. Any `Wake` the `Sim` then pushes is at `>= now`. |
| H6 | `Node::step` (any node) | PRE | `now` is not earlier than the previous call's. |
| H7 | Replica (D1) | PRE | A `Message::Raft` comes from a replica of its own group. Otherwise it is a routing bug in the sender. |
| H8 | Replica (D1) | INV | `next_wake()` equals its member's `next_wake()`. |
| H9 | Replica (D1) | PRE | On `Committed { index }`: `index == last_applied + 1`. The airport is only ever changed here. |
| H10 | Replica (D2) | PRE | `seq <= row + 1` for the client's row. A gap is a bug in the group client: the spec says fail loudly. |
| H11 | Group client (D3) | INV | At most one request outstanding, `seq` never decreases, and `Done` is emitted in submission order, each once. |
| H12 | Crash and restart (C3) | POST | The restarted node's durable state equals what its host kept from the crashed one, and `life` went up by exactly one. |
| H13 | Group client (D3) | PRE | A reply comes from one of the replicas it was created with. |
| H14 | Workspace | CONST | `det`, `airport`, `raft` and `node` do not depend on `host`. Checked by `just check` (A3). |
| H15 | `SimHost` | INV | A host holds no clock, no queue and no reference to another host. Anything involving order or more than one node is the `Sim`'s. |
| H16 | `Sim` trace (C6) | INV | Recording the trace does not change the run. The `Sim` reads a node for the trace only through `Observe::view` and `Observe::describe`, which take shared references, and draws no random numbers for it. A run with the trace on ends in the same state as one with it off (test `the_trace_does_not_change_the_run`). |
| H17 | `Trace::push` (C6) | PRE | Records are added in time order: `at` is not earlier than the last record's. |
| H18 | `Sim::step` (E1a) | POST | Once a checker has failed the run, the `Sim` does nothing more: every later `step` returns the same `Failure` without popping an event or moving the clock. |
| H19 | Replica (D1b) | POST | After every `step`, the last position applied equals its member's commit position: every committed entry has been applied, and nothing else. |
| H20 | Driver (D4) | PRE / INV | The driver is handed only replicas' replies: a `Message::Raft` or `Message::Request` addressed to it is a routing bug in the sender. It never collects more answers than its scenario has commands. |

### `network.rs` (spec ticket C4)

| ID | Function | Kind | Invariant |
|---|---|---|---|
| NW1 | `NetworkConfig::assert_valid`, `Permille::happens` | PRE | `min_delay <= max_delay`, and every chance is at most 1000 out of 1000. Settings come from code, so a bad one is a bug. |
| NW2 | `Network::block`, `Sim::inject` | PRE | A link joins two different nodes: a node never sends to itself (H4), so there is no link from a node to itself to block. |
| NW3 | `Sim` | INV | The network decides by address alone, never by the kind of node at either end or by what a message holds: `Network` is given no message and no node. Whether a link is blocked is decided when a message falls due, not when it is sent. Held by construction. |

### `faults.rs` (spec ticket C5)

| ID | Function | Kind | Invariant |
|---|---|---|---|
| FS1 | `Schedule::generate` | POST | Every fault makes sense at its time: a schedule never crashes a crashed replica, restarts a running one, blocks a blocked link or opens an open one, and its faults are in time order. Only replicas crash. The last fault is the one `Heal`, at `heal_at`, and every other is earlier. At the rough level, never more than one replica is crashed or cut off at once. Asserted as each fault is added, before the heal is added, and as each rough episode starts; the `Sim` itself still treats a crash of a crashed node or a restart of a running one as a bug (C3). |

### Checkers (spec piece E)

These are not assertions in the code they check. They run in the `Sim` after every event, see each replica only through its read-only accessors, and stop the run with a `Failure` (seed, simulated time, rule) when broken. Each has a unit test that feeds it a broken state.

| ID | Checker | Rule |
|---|---|---|
| CH1 | `OneLeaderPerTerm` (E1a) | No two members of one Raft group are ever leader in the same election term, across the whole run. A group is told apart by its members (a replica and its peers), so separate groups in one run keep separate terms. |
| CH2 | `LeadersOnlyAppend` (E1b) | While a member leads one term in one life, every entry its log held when last seen is still there, unchanged. |
| CH3 | `LogsMatch` (E1b) | If two members of a group have entries of the same term at the same position, their logs are identical from position 1 up to it. |
| CH4 | `LeadersAreComplete` (E1b) | An entry first seen committed while the member reporting it was in term `t` is in the log of every member seen leading a term after `t`. |
| CH5 | `SameEntryAtEachPosition` (E1b) | No two replicas of a group, and no two lives of one replica, apply different entries at the same position. The entry applied is read from the log straight after the step that committed it. |
| CH6 | `TermsOnlyRise` (E1b) | A member's election term never falls, across crashes too. |
| CH7 | `OneVotePerTerm` (E1b) | Once a member is seen holding a vote in a term, it holds that vote whenever it is seen in that term again, across crashes too. |
| CH8 | `CommitOnlyRises` (E1b) | Within one life a member's commit position never falls, its log reaches its commit position, and the number of committed entries its log holds from position 1 never falls, across crashes too. |
| CH9 | `ReplicasAgree` (E2) | Two replicas of a group (or two lives of one) that applied the same position report the same fingerprint after it. |
| CH10 | `ExactlyOnce` (E2) | In one life of a replica, no `(client, seq)` changes its fingerprint (airport and table of clients) at more than one applied position. |
| CH11 | `SameAnswer` (E2) | At the end of a run the driver's outputs, in order, and every running replica's airport fingerprint equal `scenario::run`'s for the same scenario. Judged once, as the last line of the run's `Report`, unless a checker stopped the run first: it is then not judged. |
| CH12 | `Progress` (E3) | At the end of a run, `Schedule::AFTER_HEAL` after the heal of its fault schedule: every replica is running, one of them leads the latest term any of them is in, the driver has the answers to every command of the scenario, and every replica has applied the same last position. Judged once, as the line of the run's `Report` before the last, unless a checker stopped the run first: it is then not judged. The run itself always ends at the end of its schedule, so a group that never elects a leader is reported, not left to hang. |

CH2, CH3 and CH8 compare logs with the checker's copy of each as last seen (`Shadow`): a log whose last shared entry is unchanged, and that was not cut, is taken to have only grown, and the whole log is compared when that is not so and at every 128th look. A change further back than the end of a log is still found, but up to 127 looks after it is made, so the `Failure`'s time is when it was found, not when it was made. So that the end of a run loses nothing, the `Sim` gives every checker a last look then (`Checker::at_end`, through `Sim::check_at_end`, which `Sim::report` calls before it judges anything), and these three compare every running member's whole log. CH2 also compares a leader's whole copy with its log when it is next seen no longer leading that term in that life. The step that ends a stretch of leadership may rightly replace the member's entries with a later leader's, from the first position where their terms differ, so only an entry replaced by another of the same term is reported then; one replaced by an entry of another term in a stretch's last 127 looks can still go unseen.

## 7. `airport` crate

### `data.rs` (all compile time)

| ID | Kind | Invariant |
|---|---|---|
| D1 | CONST | Every `AIRCRAFT_TYPES[i].approach_speed_kt > 0`. `approach_gap_ms` divides by it. |
| D2 | CONST | Every `runway_m > 0`, and `AIRCRAFT_TYPES.len() <= u16::MAX`. |
| D3 | CONST | `MIN_OCCUPANCY_MS` is the smallest entry of both occupancy tables. A22 relies on it: no gap on one runway is zero, so the scheduler always moves the clock on. |
| D4 | CONST | `SIN_E4[0] == 0`, `SIN_E4[90] == 10_000`, and the table never decreases. |
| D5 | CONST | In both wake tables each row never increases from left to right: a heavier follower never needs more room than a lighter one behind the same leader. |
| D6 | CONST | `PRIORITY_MAYDAY < PRIORITY_PAN_PAN < PRIORITY_NORMAL` (in `state.rs`). `divert_overdue` relies on normal being the largest. Also `(Emergency::PanPan as u8) < (Emergency::Mayday as u8)`: the "upgrade only" rule uses the derived order. |
| D7 | `aircraft(index)` PRE | `index < AIRCRAFT_TYPES.len()`, with a message. It already panics by indexing, but anonymously. |

Unique ICAO codes cannot be checked in a `const` without string comparison helpers; the existing `aircraft_table_is_consistent` test covers it.

### `separation.rs`, `wind.rs`

| ID | Function | Kind | Invariant |
|---|---|---|---|
| P-S1 | `approach_gap_ms` | PRE | Both approach speeds `> 0`. |
| P-S2 | `approach_gap_ms` | POST | `result >= ceil(sep * MS_PER_HOUR / vf)`: the slow-follower gap is never shorter than the plain gap. And `result > 0`. |
| W1 | `sin_e4(deg)` | PRE | `deg <= 90`. Today it clamps with `.min(90)`, which would turn a geometry bug into a wrong-but-plausible crosswind. |
| W2 | `components`, `Wind::tailwind_e4` | POST | `crosswind_e4 <= speed * 10_000` and `headwind_e4.unsigned_abs() <= speed * 10_000`; a tailwind is no more than the wind at its strongest. |
| W3 | `Wind::gusting` | PRE | (AL9) A gust is never below the wind speed: `SetWind` refuses one with `InvalidWind`. |

### `config.rs`

| ID | Function | Kind | Invariant |
|---|---|---|---|
| V1 | `validate` | POST | `masks.len() == runways.len()`. No mask has its own bit set, or any bit at or above `runways.len()`. The masks are symmetric: bit `b` of `masks[a]` equals bit `a` of `masks[b]`. It holds for the masks worked out from positions as well as for the hand-written list. |
| V2 | `validate` | REJECT (AL4) | Either every runway has `centre_m` or none does (`MixedPositions`). Each centre has `x² + y² <= MAX_POSITION_M²` in `i64` (`OutOfRange("centre_m")`). With positions, `crossings` must be empty (`CrossingsWithPositions`); the masks come from `layout::crossing_masks`. Without positions the hand-written list is used as before. None of these is an assertion: a scenario file can cause them. |
| V3 | `validate` | REJECT | A `jet_exit_percent` is from `MIN_JET_EXIT_PERCENT` (50) to 100, `detour_m` is at most `MAX_DETOUR_M`, and `max_mayday_stop_ms` at most `MAX_MAYDAY_STOP_MS` (`OutOfRange`). |

### `layout.rs` (AL4)

| ID | Function | Kind | Invariant |
|---|---|---|---|
| Y3 | `relations` | POST | (AL7) One relation per ordered pair, symmetric. Crossing wins over near-parallel; near-parallel pairs under `CLOSE_PARALLEL_M` apart are close and under `MEDIUM_PARALLEL_M` medium; without positions only crossings count. |
| Y4 | `exit_m`, `exit_point` | PRE/POST | A landing turns off from half-way down the runway to its far end, never beyond it: at `jet_exit_percent` for a jet where the runway has one, and at the centre otherwise. The airport and the scene both take the point from here. |
| Y1 | `crossing_masks` | PRE | At most 16 runways, so every runway has a bit in a `u16` mask. `validate` already limits an airport to `MAX_RUNWAYS` (12). |

### `state.rs`: whole-state invariants (`Airport::check_invariants`)

| ID | Invariant |
|---|---|
| A1 | `runways.len() == config.runways.len() == crossing.len()`, between 1 and `MAX_RUNWAYS`. |
| A2 | Queue, approaches and index agree: for every `(key, flight)` in `queue`, `flights[flight.id] == Queued(key)`; for every approach on runway `r`, `flights[id] == Approach(r)`; and the number of `Queued` entries in `flights` equals `queue.len()`. A flight is in the queue or in one approach list, never both. |
| A3 | For every queued flight: `key.priority == priority(flight.emergency)`, `key.asked_ms == flight.asked_ms`, `key.seq == flight.seq < next_seq`, no two keys share a `seq`, and `filed_ms <= asked_ms <= ready_ms`. |
| A4 | `stats.accepted == flights.len()`, and the counts of `Landed`, `Departed`, `Diverted`, `Cancelled`, `Queued`, `Approach`, `AtStand` and `Linked` statuses equal `stats.landed`, `stats.departed`, `stats.diverted`, `stats.cancelled`, `queue.len()`, the number of approaches, the number of departures at their stands, and the number of arrivals (queued, on approach, rolling out, waiting for a gate or taxiing to one) still carrying an onward flight. |
| A5 | Every queued flight's `aircraft` index is in the table, and some runway is long enough for it when dry. Otherwise it would wait for ever. (AL12) A wet runway may leave none long enough for a while: arrivals then divert (A41) and departures wait. (4-1) Long enough means `long_enough`: by the landing length where `separate_landing_lengths` is on, less what lies before a displaced threshold, and any runway at all for a type in `short_field`. An arrival with an onward flight must be able to take off here again too (`refuse_onward`). |
| A6 | `wind.direction_deg < 360`, and a gust, if any, is at least the wind speed (AL9). |
| A7 | (AL7) The active set is exactly the usable runways: every runway with no closures and a crosswind within its limit (at the gust speed, AL9) is active, and no other. Runways that cross or run close together are kept apart by `pair_gap`, not by leaving one out. (4-1) A runway on standby is still active: its mode, not A7, keeps traffic off it. |
| A8 | `last_arrival.at_ms <= now_ms` and `last_departure.at_ms <= now_ms` on every runway. Movements are never performed in the future. Landings are performed in time order, so these are always the latest. |
| A9 | Every flight with status `Diverted` was an arrival. Departures never divert. An ordinary arrival diverts at its hold limit (`HoldLimit`), never straight after a go-around (A50); any arrival, emergencies included, diverts when no runway is usable for it (`NoRunway`). |
| A10 | After `advance_time` returns: no ordinary arrival is still queued with `asked_ms + hold <= now_ms`, where `hold` is its own `hold_ms` if it gave one and the airport's `max_arrival_hold_ms` otherwise (AL11). At any time, only a flight filed at this very instant may be queued with `asked_ms + hold == now_ms`; the next tick decides it. |
| A11 | Across one `apply`: `now_ms` never decreases, and changes only for `AdvanceTime`. `next_seq`, every stats counter (`cancelled` included) and every `inspection_until_ms` never decrease. |
| A12 | `now_ms <= MAX_TIME_MS` (after X1). |
| A37 | Committed landings on a runway are in time order and far enough apart: each is at least `gap_after` (the gap, plus the inspection behind a mayday) behind every earlier one. (AL7) Across two related runways, each landing is at least `pair_gap` behind every earlier one on the other (`check_related_approaches`). (AL12) The gaps are those of the conditions now: when they get worse, every approach now too close behind a movement that stays ahead of it goes around with `Conditions` (`broken_by_conditions`). (4-1) Where `staggered_approaches` is on, close and medium parallels need only half the gap between two landings, rounded up, while visibility is good. |
| A38 | Every approach is by an arrival, to an active runway, no earlier than the flight's `ready_ms`, and due after the clock. (AL9) It is to the end in use, or to the end the runway has turned away from as A48 allows. |
| A47 | (AL9) A runway with no runway within 15 degrees listed before it uses an end with at most `END_CHANGE_TAILWIND_KT` (5 kt) behind it, gusts included, and turns round only when the end it was using has more (`end_for`). A runway within 15 degrees of an earlier listed one uses the end nearest the way the first of those faces, whatever the wind. (4-1) A runway in the current plan (`UseRunways`) starts from the end it was given and turns round by its own tailwind alone, whatever runs beside it. |
| A48 | (AL9) When a runway turns round, an approach to the old end carries on only while the tailwind there, gusts included, is at most `MAX_APPROACH_TAILWIND_KT` (10 kt), and only if no approach to the new end is ahead of it; otherwise it goes around with `RunwayChanged` (`broken_by_turning`). Approaches to the old end land before every approach to the new end, nothing is planned on the runway before the last of them lands (`old_end_lands_ms`), and an emergency cannot displace them. |
| A41 | No arrival holds past the time it asked for, or flies an approach, without a usable runway: one with no closures, a crosswind within its limit and long enough for it on the surface now (AL12). An inspection does not make a runway unusable. (4-1) A runway on standby counts as usable, because it may come into use: an arrival with only such a runway holds. An approach under way when its runway is put there carries on. |
| A39 | (AL5) Each plane is in one stage: a departure at its stand has status `AtStand` and is nowhere else; an arrival rolling out, waiting for a gate or at a gate has status `Landed` and is in exactly one of those places. Each gate holds at most one plane, numbered 1 to `MAX_GATES`. A plane at a gate has `parks_ms < leaves_ms`, has parked exactly when `parks_ms <= now_ms`, and leaves after the clock unless it is held there by its onward flight (AL6). Every plane in the line has been told it is waiting. |
| A43 | (AL6) An onward flight is `Linked` until its arrival parks, then `AtStand` at that gate, with `leaves_ms` the later of its `earliest_ms` and the end of the turnaround, and `due_ms` its `earliest_ms`. The arrival leaves the gate only as its onward flight pushes back (`LeftGate` then `PushedBack`), never before the turnaround has ended. Checked in `check_turnaround`, `board`, `gate_of` and `leave_gate`. |
| A44 | (AL6) Every accepted flight is accounted for: `stats.accepted` equals landed plus departed plus diverted plus cancelled plus those still in progress. A diverted arrival's onward flight is `Cancelled` with it, from `Linked`, never otherwise. |
| A46 | (AL8) An ordinary flight uses a runway only if its mode allows the movement: `earliest` gives `None` otherwise, a departure is never routed to a runway that does not take off (A45), and `reroute` sends one on when its runway stops taking off. Emergencies may use any usable runway. A change of mode never breaks an approach (`set_mode`), and a runway's mode never makes it unusable: arrivals with nowhere to land by mode hold and divert at their hold limit, not at once (A41). `SetRunwayMode` for an unknown runway is rejected with `UnknownRunway`; the same mode again is a no-op. (4-1) `Standby` admits nothing, emergencies included (`RunwayMode::admits`). |
| A40 | (AL5) No plane waits for a gate while an open gate is free. |
| A45 | (AL5) Without gates every queued flight may use any runway. With them, every queued arrival may use any runway, and every queued departure is routed to one runway that is active and long enough for it on the surface now (AL12), towards the end in use (AL9: a departure heading for the end its runway turned from is rerouted), or waits only while there is none. When several must be rerouted at once, all of them leave their old runways before any chooses, so the choice does not depend on their order in the queue. A departure stays at its stand past the time it asked to leave only while no runway can take it, or (AL10) while a ground stop halts departures. (4-1) With a taxi table, every distance on the ground comes from it. |
| A49 | (AL10) Ground stops are kept by reason, each with a scope: `All`, `Arrivals` or `Departures`. While a stop covers arrivals, every approach is an emergency's: ordinary approaches go around with `Stopped` when it starts and none starts while it lasts; emergencies land during any stop and keep their approaches. While a stop covers departures, nothing takes off and nothing pushes back (`push_back_due`). `schedule` skips only the flights a stop covers. The same reason with the same scope again is a no-op; a new scope replaces the old. |
| A50 | (AL11) No plane runs out of fuel. A plane that goes around and cannot be back before its hold limit declares a pan-pan (`EmergencyDeclared`, straight after its `WentAround`) and rejoins ahead of ordinary traffic instead of diverting; it still diverts with `NoRunway` if no runway is usable. No queued ordinary arrival is due back after its own hold limit. A plane that an emergency sends round in `schedule` (`make_way`) and that declares a pan-pan sorting ahead of that emergency makes the walk start again from the front, so it is planned at that instant, whatever the tick. |
| A51 | (AL12) Conditions are one visibility and one surface for the whole airport, `Good` and `Dry` at first. Low visibility spaces landings at least `LOW_VISIBILITY_SEPARATION_NM` apart, a larger wake minimum still applying. A landing on a wet runway occupies it for `WET_EXTRA_OCCUPANCY_MS` longer, and keeps it that long even if the runway dries before it turns off (`Last::wet`, `Slot::wet`). On a wet runway every aircraft needs `WET_LENGTH_PERCENT` of its dry length, rounded up: no approach is to a runway too short for it now, and a departure routed to one is rerouted (A45). When conditions change, `longest_gap_ms` is worked out again, covering landings made wet. The same conditions again are a no-op. |
| A52 | A landing keeps the runway for at least the time of its wake class, plus the runway's `exit_extra_ms` and what a wet surface adds. A jet that rolls on to a jet exit keeps it for the time to slow evenly to `JET_EXIT_SPEED_M_S` over that distance, if that is longer (`landing_occupancy_ms`, the one place that works it out). (4-1) The distance is from where landings touch down, past a displaced threshold. |
| A53 | Only a landing with a mayday stands on its runway, from some time after it touches down until it leaves (`shut_after_mayday`). A `DeclareEmergency` that asks for a stop longer than `max_mayday_stop_ms`, or for any with a pan-pan, is REJECTED (`InvalidTime`), and the stop counts as time on the runway wherever A52 does. |
| A54 | (4-1) `UseRunways` is REJECTED, changing nothing, if it names an end that does not exist (`UnknownRunway`) or one runway twice (`RunwayUsedTwice`). Otherwise each runway it names has the mode it gives, and every other is on `Standby`, or `Mixed` if the plan is empty (`use_runways`). |
| A42 | Every closure ends after the clock: `reopens_ms > now_ms` for every entry of every runway's `closures`. A closure due now has already ended. |

### `state.rs`: per function

| ID | Function | Kind | Invariant |
|---|---|---|---|
| A13 | `apply` | POST | Every output's `at_ms <= now_ms`. For `Landed` and `Departed`: `vacated_ms > at_ms`, and `at_ms >=` the clock time before this command. For `ApproachStarted`: `at_ms >=` the clock before the command and `lands_ms >= at_ms`. |
| A14 | `reject` | POST | Exactly one output is pushed and only `stats.rejected` changed. (Whole-state comparison is a test, AP-R1, not an assertion.) |
| A15 | `request`, accept path | POST | `flights.len()` and `stats.accepted` each rose by one, or by two for a landing with an onward flight; `flight.ready_ms >= now_ms`. A landing with an onward flight is refused whole, changing nothing, if there are no gates (`NoGates`), if the onward identifier is used or equals the landing's (`DuplicateFlight`), or if its time is too far ahead (`InvalidTime`). (AL11) A landing that says it can hold for more than `MAX_ARRIVAL_HOLD_MS` is refused with `InvalidTime`. |
| A16 | `enqueue` | POST | `queue.insert(key, flight)` returned `None`. A key collision would silently drop a flight. |
| A17 | `declare_emergency` | — | `queue.remove(&key)` returning `None` contradicts A2. Replace `else { return; }` with `expect`. |
| A18 | `declare_emergency` | POST | `queue.len()` unchanged, and the flight's emergency did not go down. |
| A19 | `close_runway` | POST | After `reconfigure`: a runway with any closure is not active, and so has no approaches (A38). |
| A19a | `close_runway` | PRE | A reopening time at or before the clock, or more than `MAX_CLOSURE_MS` after it, is rejected with `InvalidTime`. The same reason with the same time again is a no-op; a new time replaces the old. |
| A19b | `reopen_due` | PRE | Every closure it ends is due exactly now: the clock never steps past a reopening time (A42). |
| A19c | `go_around` | POST | The flight has left its approach and is back in the queue with `ready_ms = now_ms + max(GO_AROUND_MS, approach_ms)`, so never before `asked_ms` (A3), and its old `seq`, or (AL11), if that is past its hold limit, has declared a pan-pan and rejoined with a new `seq` (A50). |
| A20 | `reconfigure` | PRE | `count <= MAX_RUNWAYS`, so `1u16 << count` cannot overflow. |
| A21 | `reconfigure` | POST | A7: (AL7) the active runways are exactly the candidates, every open runway within its crosswind limit. |
| A22 | `gap`, `pair_gap` | POST | `gap`: `result >= MIN_OCCUPANCY_MS`, so the longest gap is never zero and the scheduler's next decision is always after the clock. `pair_gap` between two runways (AL7) is never more than the same pair needs on one runway, except a take-off ahead of a landing on a close parallel (two nautical miles at the landing's approach speed). |
| A23 | `earliest` | POST | `Some(t)` implies `t >= flight.ready_ms`, `t >= now_ms` and `t >= busy_until(r)`, and (AL7) `t` is past every crossing runway's inspection and clashes with no slot in the plan of any related runway, in either order. This is "one at a time" and "layout respected", checked at the point of decision. |
| A24 | `advance_time` | LOOP | Each step of the clock is to a moment after the current one, so the loop ends. |
| A25 | `schedule`, before a commit or a take-off | PRE | `now_ms <= t`; no ground stop in force covers the flight (A49); runway `r` active and long enough. A take-off is performed only at `t == now_ms`. |
| A26 | `schedule` | POST | The next moment it returns is after the clock. |
| A27 | `schedule` | — | Nobody is committed or performed into a slot that clashes with a slot of a flight walked before them (`earliest` checks every slot in the plan, not just the neighbours). This is "emergencies first". |
| A28 | `schedule` | — | `queue.remove(&key)` returning `None` is impossible (the key was just read from the queue). |
| A29 | `perform` | PRE | `at_ms >= flight.ready_ms`. The subtraction for `delay_ms` underflows otherwise (panic in debug, wrap in release). |
| A30 | `perform` | PRE | `at_ms >= inspection_until_ms` on `r` and on every runway crossing it; `at_ms >= last.at_ms + pair_gap(..)` for both last movements on every runway (AL7), or, at the same instant on another runway, no gap needed the other way round; and for an ordinary arrival with a hold limit, `at_ms <= asked_ms + hold`. Nobody lands after the moment they would have diverted. |
| A31 | `perform`, `shut_after_mayday`, `commit` | POST | A landing's status went from `Approach` to `Landed`, a take-off's from `Queued` to `Departed`, and a commit's from `Queued` to `Approach`. For a mayday arrival the new `inspection_until_ms` is greater than the old one and greater than `vacated_ms`. |
| A32 | `gap_after` | POST | `result >= gap(..)` for the same pair. |
| A33 | `hold_deadline` | POST | `Some` only for an ordinary arrival with a holding time, its own or the airport's, and the addition does not overflow. |
| A34 | `divert_overdue`, `divert_stranded` | LOOP | `divert_overdue` removes only ordinary arrivals whose `hold_deadline` is at or before the clock; `divert_stranded` only arrivals with no usable runway (A41). `queue.remove` returning `None` is impossible; the `Diverted.at_ms` is `<= now_ms`. |
| A35 | `end_name`, `busy_until` | PRE | `r < runways.len()`. Already enforced by indexing; no change needed. |
| A36 | `snapshot` | POST | `fingerprint.len() == 16`. |

### `state/ground.rs` (AL5, AL6)

| ID | Function | Kind | Invariant |
|---|---|---|---|
| G0 | `perform`, `start_of`, `point_of` | PRE | An airport with gates has runway positions (`validate` refuses one without, `GroundWithoutPositions`). |
| G1 | `GroundConfig::validate` | REJECT | 1 to `MAX_TERMINALS` terminals with unique, non-empty names (`BadTerminalName`), 1 to `MAX_GATES` gates each, positions within `MAX_POSITION_M`, and a turnaround from `MIN_TURNAROUND_MS` to `MAX_TURNAROUND_MS` (`OutOfRange`). (4-1) A taxi table has a distance of at most `MAX_TAXI_M` for every end and terminal (`BadTaxiTable`). |
| G2 | `free_gate` | POST | The gate found is open and holds no plane. (4-1) `choose_gate`: with a taxi table, no open terminal with a free gate has a smaller share of its open gates in use, nor the same share and a shorter taxi. |
| G3 | `park_due`, `leave_due`, `clear_runways`, `next_ground_event` | LOOP | Every parking, leaving and clearing time is reached exactly: `advance_time` stops at each one, so none is handled late. With gates, committed landings are stops too, and a landing committed for now is performed in the same step. |
| G4 | `set_gates` | REJECT | An unknown terminal (or any terminal at an airport without gates) is rejected with `UnknownTerminal`, more than `MAX_GATES` with `TooManyGates`. The same number again is a no-op. |
| G5 | `push_back_due` | POST | (AL6) A departure's `due_ms` is at most its `ready_ms`: for an onward flight, its `earliest_ms` plus start-up and taxi; for any other, its `ready_ms`. `perform` asserts `due_ms <= asked_ms <= ready_ms` and counts the delay from `due_ms`. A gate freed by a pushback is offered to the line at once (A40). |
| Y2 | `layout::taxi_ms` | PRE/POST | The two points are no more than `4 * MAX_REACH_M` apart by `x` plus `y` (a centre within `MAX_POSITION_M`, plus half of a runway no longer than `MAX_RUNWAY_LENGTH_M`, which `validate` enforces), and the airport's `detour_m`, at most `MAX_DETOUR_M`, comes on top, so the time is at most `MAX_TAXI_MS`. (4-1) Or the distance comes from the taxi table, which `validate` keeps within `MAX_TAXI_M`. |

### `scenario.rs`, `traffic.rs`, `policy.rs`

These are built by code, not by users, so assertions on their arguments are appropriate.

| ID | Function | Kind | Invariant |
|---|---|---|---|
| SC1 | `script` | POST | The `AdvanceTime` values are strictly increasing; the number of other commands equals `timed.len()`; and each of them comes after an `AdvanceTime` equal to its own `at_ms` (unless that is 0). |
| T1 | `traffic::generate` | PRE | If any flights are to be generated: `mix` is non-empty, `total_weight > 0` and `duration_ms > 0`. **Today** an empty mix silently generates A320s through the fallback at the end of `pick`. (4-1) So must `airlines` have weight, unless it is empty and the ten built-in airlines share the traffic evenly. |
| T2 | `pick` | PRE | `roll < total weight`. The final line becomes `unreachable!`. |
| T3 | `traffic::generate` | POST | The result is sorted by `at_ms`, every `at_ms <= earliest_ms`, and flight identifiers, onward ones included, are unique. With `linked` (AL6) every onward flight is due at least `onward_after_ms` after its arrival asks to land; without it there are none. |
| T4 | `traffic::generate`, `ask_time` | PRE | (AL13) `hourly_weights` is empty, or covers every hour of the window (the last even if partial) and gives at least one of them a weight; anything else is a bug in the caller. An empty list draws exactly the times it did before rush hours. A weighted time falls in its hour and inside the window, and the number of flights never depends on the weights. |
| P1 | `policy::curfew` | PRE | `start_of_day_ms < MS_PER_DAY` and `end_of_day_ms <= MS_PER_DAY`. POST: `0 < length <= MS_PER_DAY`. |
| P2 | `policy::maintenance` | PRE | `0 < duration_ms <= MAX_CLOSURE_MS`, and `every_ms == 0 \|\| every_ms >= duration_ms`. Each closure carries its own reopening time, so no `OpenRunway` is sent. |
| P3 | `policy::wind_schedule` | PRE | Every direction `<= 360`. Otherwise the schedule is rejected at run time, one command at a time. |

## 8. `cli`, `wasm`, `web`

No assertions belong in `cli` or `wasm`: everything they handle is user input and already returns an error. Two notes:

- **`wasm::demo_scenario` takes the seed as `u32`** while the CLI takes `u64`. A seed above 4,294,967,295 printed by an overnight run cannot be typed into the browser, which is Phase 2's fifth finish-line item. Accept it as a string or a `BigInt`.
- In `web/src/timeline.ts`: `buildTimeline` should throw if a `diverted` output arrives while `airport.max_arrival_hold_ms` is `null` (today it quietly uses 0), and the running `count` of waiting flights should never be negative once all changes at one instant are applied.

## 9. What the assertions would catch on day one

Collected from above, most serious first. All confirmed on the scratch build.

1. **`EventQueue::push` panics on its first call** (Q1). The host cannot queue anything.
2. **A single well-formed command crashes the airport** in debug and corrupts it in release (X1, X2). In Phase 2 that would take down all three replicas at the same log position.
3. **A stale `VoteReply` is counted** by a candidate (N20), and so is one from a node outside the cluster (N5).
4. **A new node has no election deadline and no wake time** (N3, N4), so a cluster would sit silent for ever.
5. **`leader_hint` is set from any higher-term message**, including a candidate's `RequestVote` (N21).
6. **Overlapping maintenance closures reopen early** (P2), and **a curfew that starts after 24:00 is zero-length or panics** (P1, X5).
7. **`Input::Wake` is `todo!()`** (N35); `send_refusal`, `start_election`, `become_leader`, `append_entry` and `send_append_to_all` are stubs, and the last two take `&self` and return nothing, so they have no way to produce effects yet.

Three behaviours that are not assertion material but that you should decide on are in the test case document: a repeated `DeclareEmergency` silently reorders the queue, the result does depend on how often the clock ticks, and an inspection also blocks the crossing runway.
