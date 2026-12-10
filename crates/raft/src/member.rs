//! One member of a Raft group: inputs in, effects out (Phase 2 spec, ticket B1).
//!
//! This is the only implementation. The same code runs under the simulated
//! host (natively and as WebAssembly) and would run under a real runtime: it
//! never touches a clock, a network or a disk itself.
use std::collections::{BTreeMap, BTreeSet};

use det::{
    Config, Durable, Effect, Entry, Index, Input, Ms, NodeId, Payload, Rng, Role, Status, Term,
    objects::{Message, MessageCommand},
};

/// The number of entries up to and including `index`, as a position in a
/// `Vec`: entry `index` lives at `log[to_len(index) - 1]`.
fn to_len(index: Index) -> usize {
    usize::try_from(index.0).expect("log position fits in usize")
}

/// The position of the last of `len` entries; 0 for none.
fn to_index(len: usize) -> Index {
    Index(u64::try_from(len).expect("log length fits in u64"))
}

/// One member of a Raft group, storing commands of type `C`. A member is the
/// agreement logic inside a node (a replica); it is named by that node's
/// [`NodeId`]. Its first three fields are what [`Durable`] keeps across a
/// crash; the rest is lost.
pub struct Member<C: Clone + Eq> {
    // Durable
    term: Term,
    voted_for: Option<NodeId>,
    log: Vec<Entry<C>>,

    // Inherent
    id: NodeId,
    peers: Vec<NodeId>,
    config: Config,
    rng: Rng,
    now: Ms,
    role: Role,

    // Variable
    leader_hint: Option<NodeId>,
    heartbeat_deadline: Option<Ms>,
    election_deadline: Option<Ms>,
    votes: BTreeSet<NodeId>,
    /// Leader only: for each peer, the next log position to send it. Empty
    /// in any other role (N10).
    next: BTreeMap<NodeId, Index>,
    /// Leader only: for each peer, the highest position it is known to hold
    /// in agreement with this leader's log. Only rises (N27). Empty in any
    /// other role (N10).
    matched: BTreeMap<NodeId, Index>,
}

/// The parts of a member one `step` is compared against (N13 to N15).
#[cfg(any(test, debug_assertions, feature = "paranoid"))]
struct Before {
    term: Term,
    voted_for: Option<NodeId>,
    role: Role,
    log_len: usize,
    last_term: Option<Term>,
    matched: BTreeMap<NodeId, Index>,
}

impl<C: Clone + Eq> Member<C> {
    /// Returns the number of members in the cluster.
    fn cluster_size(&self) -> usize {
        self.peers.len() + 1
    }

    /// Returns the number of votes needed for a majority.
    fn majority(&self) -> usize {
        self.cluster_size() / 2 + 1
    }

    /// Whether `node` is one of the other members of the cluster.
    fn is_peer(&self, node: NodeId) -> bool {
        self.peers.contains(&node)
    }

    /// Reset the heartbeat deadline to now + `config.heartbeat_interval`.
    fn reset_heartbeat_deadline(&mut self, now: Ms) {
        assert_eq!(
            self.role,
            Role::Leader,
            "member {}: heartbeat deadline set while not leader",
            self.id
        );
        self.heartbeat_deadline = Some(now + self.config.heartbeat_interval);
    }

    /// Sets the election deadline to a fresh random time in
    /// `now + base ..= now + 2 * base` (spec 10.5).
    fn reset_election_deadline(&mut self, now: Ms) {
        let Ms(base) = self.config.base_election_timeout;
        self.election_deadline = Some(now + Ms(base + self.rng.below(base + 1)));
    }

    /// A message to `to` carrying this member's term (O7).
    fn send(&self, to: NodeId, command: MessageCommand<C>) -> Effect<C> {
        assert_ne!(to, self.id, "member {}: sending to itself", self.id);
        assert!(
            self.is_peer(to),
            "member {}: sending to stranger {to}",
            self.id
        );
        Effect::Send {
            to,
            message: Message::new(self.term, command),
        }
    }

    /// Adopts a higher term seen in a message: no vote yet in it, and no
    /// known leader, since the sender may only be a candidate (N21).
    fn adopt_term(&mut self, term: Term, now: Ms) {
        assert!(
            term > self.term,
            "member {}: adopting a lower term",
            self.id
        );
        let was_leader = self.role == Role::Leader;
        self.term = term;
        self.voted_for = None;
        self.role = Role::Follower;
        self.leader_hint = None;
        self.votes.clear();
        self.next.clear();
        self.matched.clear();
        self.heartbeat_deadline = None;
        if was_leader || self.election_deadline.is_none() {
            self.reset_election_deadline(now);
        }
    }

    /// The term and position of the last entry in the log, or `(0, 0)` when
    /// the log is empty. Compared as a pair, term first, this is what "at
    /// least as up to date" means when granting a vote.
    fn last_log_position(&self) -> (Term, Index) {
        let index = to_index(self.log.len());
        (self.log.last().map_or(Term(0), |e| e.term), index)
    }

    /// The term of the entry at `index`: `Term(0)` for position 0, which
    /// every log holds, and `None` past the end of the log.
    fn term_at(&self, index: Index) -> Option<Term> {
        match to_len(index) {
            0 => Some(Term(0)),
            len => self.log.get(len - 1).map(|e| e.term),
        }
    }

    /// An `AppendEntries` to `peer` carrying everything from `next[peer]` to
    /// the end of the log, after the entry just before it. When the peer
    /// already holds the whole log, it carries no entries: a heartbeat.
    fn send_append(&self, peer: NodeId) -> Effect<C> {
        assert_eq!(self.role, Role::Leader, "member {}: N33", self.id);
        let next = self.next[&peer];
        let prev_index = Index(next.0 - 1);
        let prev_term = self
            .term_at(prev_index)
            .expect("N10: next is at most one past the end of the log");
        let entries = self.log[to_len(prev_index)..].to_vec();
        self.send(
            peer,
            MessageCommand::AppendEntries {
                prev_index,
                prev_term,
                entries,
            },
        )
    }

    /// An `AppendEntries` to every peer, each starting where that peer
    /// needs it (see [`Self::send_append`]).
    fn send_append_to_all(&self) -> Vec<Effect<C>> {
        assert_eq!(self.role, Role::Leader, "member {}: N33", self.id);
        self.peers
            .iter()
            .map(|&peer| self.send_append(peer))
            .collect()
    }

    /// Stands for election in the next term: votes for itself and asks every
    /// peer for its vote. A member with no peers already has a majority and
    /// becomes leader at once.
    fn start_election(&mut self, now: Ms) -> Vec<Effect<C>> {
        assert_ne!(self.role, Role::Leader, "member {}: N28", self.id);
        let old_term = self.term;
        self.term = Term(old_term.0 + 1);
        self.voted_for = Some(self.id);
        self.role = Role::Candidate;
        self.leader_hint = None;
        self.votes.clear();
        self.votes.insert(self.id);
        self.reset_election_deadline(now);

        // N28 POST
        let Ms(base) = self.config.base_election_timeout;
        let deadline = self.election_deadline.expect("set just above");
        assert!(
            self.term == Term(old_term.0 + 1)
                && self.votes.len() == 1
                && now + Ms(base) <= deadline
                && deadline <= now + Ms(2 * base),
            "member {}: N28",
            self.id
        );

        let (last_log_term, last_log_index) = self.last_log_position();
        let mut effects: Vec<Effect<C>> = self
            .peers
            .iter()
            .map(|&peer| {
                self.send(
                    peer,
                    MessageCommand::RequestVote {
                        last_log_index,
                        last_log_term,
                    },
                )
            })
            .collect();
        if self.votes.len() >= self.majority() {
            effects.extend(self.become_leader(now));
        }
        effects
    }

    /// Adds `payload` to the end of a leader's own log, stamped with its
    /// term. A leader only ever adds to its log this way (N15, N31).
    fn append_entry(&mut self, payload: Payload<C>) {
        assert_eq!(self.role, Role::Leader, "member {}: N31", self.id);
        let old_len = self.log.len();
        self.log.push(Entry {
            term: self.term,
            payload,
        });
        // N31 POST
        assert!(
            self.log.len() == old_len + 1 && self.log[old_len].term == self.term,
            "member {}: N31",
            self.id
        );
    }

    /// The answer to a request from an earlier term, carrying this member's
    /// term so the sender learns it is out of date (N34).
    fn send_refusal(&self, to: NodeId, term: Term, request: &MessageCommand<C>) -> Effect<C> {
        assert_eq!(term, self.term, "member {}: N34", self.id);
        match request {
            MessageCommand::RequestVote { .. } => {
                self.send(to, MessageCommand::VoteReply { granted: false })
            }
            MessageCommand::AppendEntries { .. } => self.send(
                to,
                MessageCommand::AppendReply {
                    success: false,
                    last_match_index: Index(0),
                },
            ),
            MessageCommand::VoteReply { .. } | MessageCommand::AppendReply { .. } => {
                panic!("member {}: N34: refusing a reply", self.id)
            }
        }
    }

    /// Takes office for the current term after winning a majority, and tells
    /// every peer at once with a heartbeat. It assumes nothing about what
    /// any peer holds: it offers each one the position after its own last
    /// entry, and steps back from there if refused (B4).
    ///
    /// N29 also asks for a `Noop` entry from the new term (ticket B5), which
    /// does not exist yet, so `next` is checked against the end of the log.
    fn become_leader(&mut self, now: Ms) -> Vec<Effect<C>> {
        assert_eq!(self.role, Role::Candidate, "member {}: N29", self.id);
        assert!(
            self.votes.len() >= self.majority(),
            "member {}: becoming leader without a majority",
            self.id
        );
        self.role = Role::Leader;
        self.election_deadline = None;
        self.votes.clear();
        let after_last = Index(to_index(self.log.len()).0 + 1);
        for &peer in &self.peers {
            self.next.insert(peer, after_last);
            self.matched.insert(peer, Index(0));
        }
        // A leader answers proposals itself; it never names itself (O8).
        self.leader_hint = None;
        // Spec 10.6: a leader with no peers has nothing to send, so no
        // reason to wake.
        if !self.peers.is_empty() {
            self.reset_heartbeat_deadline(now);
        }
        // N29 POST (the parts that exist before B5).
        assert!(
            self.election_deadline.is_none()
                && self.voted_for == Some(self.id)
                && self.matched.values().all(|&m| m == Index(0))
                && self.next.values().all(|&n| n == after_last),
            "member {}: N29",
            self.id
        );
        self.send_append_to_all()
    }

    /// The follower's side of an `AppendEntries` from the leader of its own
    /// term: the consistency check, then the entries, then the reply to send
    /// back (spec B3, B4).
    ///
    /// The entries are taken only if this log holds an entry at `prev_index`
    /// with `prev_term` (position 0 always matches). Entries this log already
    /// holds with the same term are left alone, so a message delivered twice,
    /// or late, behind a longer one, never shortens the log (RF-17, RF-18).
    /// The first held entry whose term differs from the leader's, and
    /// everything after it, was never agreed: it is deleted, and the
    /// leader's entries take its place.
    fn accept_entries(
        &mut self,
        leader: NodeId,
        prev_index: Index,
        prev_term: Term,
        entries: Vec<Entry<C>>,
    ) -> Effect<C> {
        if self.term_at(prev_index) != Some(prev_term) {
            return self.send(
                leader,
                MessageCommand::AppendReply {
                    success: false,
                    last_match_index: Index(0),
                },
            );
        }
        let last_match_index = Index(prev_index.0 + to_index(entries.len()).0);
        let last_term = entries.last().map_or(prev_term, |e| e.term);
        let start = to_len(prev_index);
        for (at, entry) in (start..).zip(entries) {
            match self.log.get(at) {
                // The same position and term: by Raft's log matching
                // property, the same entry, and the same log before it.
                Some(held) if held.term == entry.term => {}
                Some(_) => {
                    // TODO(N25) once `commit` exists (B5): assert that
                    // position `at + 1` is past it.
                    self.log.truncate(at);
                    self.log.push(entry);
                }
                None => self.log.push(entry),
            }
        }
        // N38 POST: the log now agrees with the leader's up to the last
        // entry the message carried, and what came before is untouched.
        assert!(
            self.term_at(last_match_index) == Some(last_term)
                && self.term_at(prev_index) == Some(prev_term),
            "member {}: N38",
            self.id
        );
        self.send(
            leader,
            MessageCommand::AppendReply {
                success: true,
                last_match_index,
            },
        )
    }

    /// The leader's side of a successful `AppendReply`: `from` holds this
    /// leader's log up to `last_match_index`. Replies may come late, twice
    /// or out of order, so `matched` only ever rises (N27).
    fn record_match(&mut self, from: NodeId, last_match_index: Index) {
        assert_eq!(self.role, Role::Leader, "member {}: N27", self.id);
        // O6: a follower cannot hold more of this term's log than the leader.
        assert!(
            last_match_index <= to_index(self.log.len()),
            "member {}: O6: {from} matched {last_match_index} of {} entries",
            self.id,
            self.log.len()
        );
        let old = self.matched[&from];
        let matched = old.max(last_match_index);
        self.matched.insert(from, matched);
        self.next.insert(from, Index(matched.0 + 1));
        // N27 POST
        assert!(
            self.matched[&from] >= old && self.next[&from] == Index(self.matched[&from].0 + 1),
            "member {}: N27",
            self.id
        );
    }

    /// The leader's side of a refused `AppendReply`: `from` does not hold
    /// the entry just before `next[from]`, so step back one position and
    /// send again from there. A refusal when `next[from]` is already just
    /// after `matched[from]` is stale (`from` is known to hold that entry)
    /// and changes nothing (N39).
    fn step_back(&mut self, from: NodeId) -> Option<Effect<C>> {
        assert_eq!(self.role, Role::Leader, "member {}: N39", self.id);
        let (next, matched) = (self.next[&from], self.matched[&from]);
        if next.0 <= matched.0 + 1 {
            return None;
        }
        self.next.insert(from, Index(next.0 - 1));
        // N39 POST
        assert!(
            self.next[&from] > self.matched[&from],
            "member {}: N39",
            self.id
        );
        Some(self.send_append(from))
    }

    fn handle_message(&mut self, now: Ms, from: NodeId, message: Message<C>) -> Vec<Effect<C>> {
        // N19: a message from a stranger or from itself is a routing bug in the
        // node that runs this member.
        assert_ne!(from, self.id, "member {}: message from itself", self.id);
        assert!(
            self.is_peer(from),
            "member {}: message from stranger {from}",
            self.id
        );
        message.assert_valid();

        if message.term > self.term {
            self.adopt_term(message.term, now);
        } else if message.term < self.term {
            // The message is stale. A request gets a refusal carrying our
            // term; a reply is dropped.
            return if message.command.is_request() {
                vec![self.send_refusal(from, self.term, &message.command)]
            } else {
                vec![]
            };
        }
        // N20: higher terms were adopted and lower ones answered or dropped.
        assert_eq!(message.term, self.term);

        let mut effects = vec![];
        match message.command {
            MessageCommand::RequestVote {
                last_log_index,
                last_log_term,
            } => {
                let free = self.voted_for.is_none_or(|v| v == from);
                let up_to_date = (last_log_term, last_log_index) >= self.last_log_position();
                let deadline = self.election_deadline;
                if free && up_to_date {
                    self.voted_for = Some(from);
                    self.reset_election_deadline(now);
                    effects.push(self.send(from, MessageCommand::VoteReply { granted: true }));
                } else {
                    // N22: a refused vote leaves the timer alone, or a member
                    // being ignored could stay quiet forever. A refusal in
                    // the candidate's own term needs no answer: the candidate
                    // can do nothing with it.
                    assert_eq!(self.election_deadline, deadline, "member {}: N22", self.id);
                }
            }
            MessageCommand::VoteReply { granted } => {
                // N23: only a candidate counts votes, and only granted ones
                // (a refusal from an earlier request may arrive in this term).
                if self.role == Role::Candidate && granted {
                    self.votes.insert(from);
                    if self.votes.len() >= self.majority() {
                        effects.extend(self.become_leader(now));
                    }
                }
            }
            MessageCommand::AppendEntries {
                prev_index,
                prev_term,
                entries,
            } => {
                // N24: two leaders in one term is a safety violation.
                assert_ne!(
                    self.role,
                    Role::Leader,
                    "two leaders in term {}: {} and {from}",
                    self.term,
                    self.id
                );
                // A leader exists in our term: a candidate has lost.
                if self.role == Role::Candidate {
                    self.role = Role::Follower;
                    self.votes.clear();
                }
                self.leader_hint = Some(from);
                self.reset_election_deadline(now);
                effects.push(self.accept_entries(from, prev_index, prev_term, entries));
            }
            MessageCommand::AppendReply {
                success,
                last_match_index,
            } => {
                // Only a leader tracks its followers. By N20 the reply is to
                // a message this leader sent in this term.
                if self.role == Role::Leader {
                    if success {
                        self.record_match(from, last_match_index);
                    } else {
                        effects.extend(self.step_back(from));
                    }
                }
            }
        }

        effects
    }

    /// Checks everything that holds whenever the member is at rest (spec
    /// section 10; N1 to N11 in `design/invariants.md`).
    #[cfg(any(test, debug_assertions, feature = "paranoid"))]
    fn check_invariants(&self) {
        let id = self.id;
        // N1: `cluster_size` and `majority` rely on this.
        assert!(!self.is_peer(id), "member {id}: listed among its own peers");
        let distinct: BTreeSet<_> = self.peers.iter().collect();
        assert_eq!(
            distinct.len(),
            self.peers.len(),
            "member {id}: repeated peer"
        );
        // N2
        let (majority, size) = (self.majority(), self.cluster_size());
        assert!(2 * majority > size && 2 * (majority - 1) <= size);
        // N3, N4
        match self.role {
            Role::Leader => {
                assert!(
                    self.heartbeat_deadline.is_some() || self.peers.is_empty(),
                    "member {id}: leader without a heartbeat deadline"
                );
                assert!(self.election_deadline.is_none());
                assert_eq!(self.next_wake(), self.heartbeat_deadline);
            }
            Role::Follower | Role::Candidate => {
                assert!(
                    self.election_deadline.is_some(),
                    "member {id}: {:?} without an election deadline",
                    self.role
                );
                assert!(self.heartbeat_deadline.is_none());
                assert_eq!(self.next_wake(), self.election_deadline);
            }
        }
        // N5, N6, N7
        match self.role {
            Role::Candidate => {
                assert_eq!(self.voted_for, Some(id), "member {id}: candidate N5");
                assert!(self.votes.contains(&id), "member {id}: candidate N5");
                assert!(
                    self.votes.iter().all(|v| *v == id || self.is_peer(*v)),
                    "member {id}: vote from a stranger in {:?}",
                    self.votes
                );
            }
            Role::Leader => {
                assert_eq!(self.voted_for, Some(id), "member {id}: leader N6");
            }
            Role::Follower => {}
        }
        if self.role != Role::Candidate {
            assert!(
                self.votes.is_empty(),
                "member {id}: votes kept after election"
            );
        }
        // N8
        det::objects::assert_log_shape(&self.log, self.term);
        // N11
        if self.role != Role::Leader {
            assert_ne!(
                self.leader_hint,
                Some(id),
                "member {id}: names itself leader"
            );
        }
        if let Some(hint) = self.leader_hint {
            assert!(
                self.is_peer(hint) || hint == id,
                "member {id}: leader hint names stranger {hint}"
            );
        }
        // N10
        if self.role == Role::Leader {
            let len = to_index(self.log.len());
            assert!(
                self.next.keys().eq(self.peers_sorted())
                    && self.matched.keys().eq(self.peers_sorted()),
                "member {id}: N10: tracks {:?} for peers {:?}",
                self.next.keys(),
                self.peers
            );
            for (peer, &next) in &self.next {
                let matched = self.matched[peer];
                assert!(
                    Index(1) <= next && next.0 <= len.0 + 1 && matched <= len && matched < next,
                    "member {id}: N10: peer {peer} next {next} matched {matched} of {len}"
                );
            }
        } else {
            assert!(
                self.next.is_empty() && self.matched.is_empty(),
                "member {id}: N10: follower state kept by a {:?}",
                self.role
            );
        }
        // TODO(N9) once `commit` exists.
    }

    /// The peers in order, to compare with the keys of a `BTreeMap`.
    #[cfg(any(test, debug_assertions, feature = "paranoid"))]
    fn peers_sorted(&self) -> impl Iterator<Item = &NodeId> {
        self.peers.iter().collect::<BTreeSet<_>>().into_iter()
    }

    #[cfg(any(test, debug_assertions, feature = "paranoid"))]
    fn before(&self) -> Before {
        Before {
            term: self.term,
            voted_for: self.voted_for,
            role: self.role,
            log_len: self.log.len(),
            last_term: self.log.last().map(|e| e.term),
            matched: self.matched.clone(),
        }
    }

    /// Checks what one `step` may change (N13 to N15).
    #[cfg(any(test, debug_assertions, feature = "paranoid"))]
    fn check_step(&self, before: &Before) {
        let id = self.id;
        // N13
        assert!(self.term >= before.term, "member {id}: term went down");
        // N14
        if self.term == before.term && before.voted_for.is_some() {
            assert_eq!(
                self.voted_for, before.voted_for,
                "member {id}: second vote in term {}",
                self.term
            );
        }
        // N15
        if before.role == Role::Leader && self.role == Role::Leader && self.term == before.term {
            assert!(
                self.log.len() >= before.log_len,
                "member {id}: leader log shrank"
            );
            if let Some(last_term) = before.last_term {
                assert_eq!(
                    self.log[before.log_len - 1].term,
                    last_term,
                    "member {id}: leader rewrote its log"
                );
            }
        }
        // N27: what a leader knows its followers hold only rises.
        if before.role == Role::Leader && self.role == Role::Leader && self.term == before.term {
            for (peer, old) in &before.matched {
                assert!(
                    self.matched[peer] >= *old,
                    "member {id}: N27: matched for {peer} fell from {old}"
                );
            }
        }
        // TODO(N16) once `commit` exists: it never decreases.
    }
}

impl<C: Clone + Eq> Member<C> {
    /// A follower in the term `durable` records, with its vote and log. `peers`
    /// are the other members; `rng` drives its random election timeouts.
    ///
    /// # Panics
    /// If `config` or `durable` is not valid, or `durable` records a vote for
    /// a node outside the group. All three are bugs in the caller.
    #[must_use]
    pub fn new(
        id: NodeId,
        peers: Vec<NodeId>,
        config: Config,
        durable: Durable<C>,
        rng: Rng,
        now: Ms,
    ) -> Self {
        // C1, C2, O1, O2
        config.assert_valid();
        durable.assert_valid();
        // O3
        if let Some(v) = durable.voted_for {
            assert!(
                v == id || peers.contains(&v),
                "member {id}: durable vote for stranger {v}"
            );
        }
        let mut member = Self {
            term: durable.term,
            voted_for: durable.voted_for,
            log: durable.log,
            id,
            peers,
            config,
            rng,
            now,
            leader_hint: None,
            heartbeat_deadline: None,
            election_deadline: None,
            role: Role::Follower,
            votes: BTreeSet::new(),
            next: BTreeMap::new(),
            matched: BTreeMap::new(),
        };
        // Spec 10.7: wait a full timeout before standing for election.
        member.reset_election_deadline(now);
        #[cfg(any(test, debug_assertions, feature = "paranoid"))]
        member.check_invariants();
        member
    }

    /// Handle one input at simulated time `now` and return what the node
    /// that runs this member should do as a result.
    ///
    /// # Panics
    /// If `now` is earlier than the last call, a message comes from outside
    /// the group, or the step breaks one of the invariants in
    /// `design/invariants.md`. Each is a bug, not bad input.
    pub fn step(&mut self, now: Ms, input: Input<C>) -> Vec<Effect<C>> {
        // N12: time never goes backwards for a member.
        assert!(
            now >= self.now,
            "member {}: time went back from {} to {now}",
            self.id,
            self.now
        );
        self.now = now;
        #[cfg(any(test, debug_assertions, feature = "paranoid"))]
        let before = self.before();

        let mut effects: Vec<Effect<C>> = vec![];

        // Handle time first: a wake that is early or late is harmless as we only compare against
        // our own deadlines. Checking on every input, not just [`Input::Wake`], means a late wake can
        // never hide an expired timer.
        if self.role == Role::Leader && self.heartbeat_deadline.is_some_and(|d| now >= d) {
            effects.extend(self.send_append_to_all());
            self.reset_heartbeat_deadline(now);
        } else if self.role != Role::Leader && self.election_deadline.is_some_and(|d| now >= d) {
            effects.extend(self.start_election(now));
        }

        match input {
            // N35: the deadline check above is all a wake is for.
            Input::Wake => {}
            Input::Message { from, message } => {
                effects.extend(self.handle_message(now, from, message));
            }
            // A leader stores the command and sends it on at once; any
            // other member points at the leader it last heard from.
            Input::Propose(command) => {
                if self.role == Role::Leader {
                    self.append_entry(Payload::Command(command));
                    effects.extend(self.send_append_to_all());
                } else {
                    // O8
                    assert_ne!(self.leader_hint, Some(self.id));
                    effects.push(Effect::NotLeader {
                        hint: self.leader_hint,
                    });
                }
            }
        }

        #[cfg(any(test, debug_assertions, feature = "paranoid"))]
        {
            self.check_invariants();
            self.check_step(&before);
        }
        effects
    }

    /// When the member next needs an `Input::Wake`: a pure read of the
    /// deadline for the current role (spec 10.6).
    #[must_use]
    pub fn next_wake(&self) -> Option<Ms> {
        match self.role {
            Role::Leader => self.heartbeat_deadline,
            Role::Follower | Role::Candidate => self.election_deadline,
        }
    }

    /// What is left after a crash.
    #[must_use]
    pub fn into_durable(self) -> Durable<C> {
        Durable::new(self.term, self.voted_for, self.log)
    }

    /// Role and term, for checkers and the web view. Log positions join it
    /// in later tickets.
    #[must_use]
    pub fn status(&self) -> Status {
        Status {
            role: self.role,
            term: self.term,
        }
    }

    /// The whole log, read-only, for checkers.
    #[must_use]
    pub fn log(&self) -> &[Entry<C>] {
        &self.log
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, VecDeque};

    use det::Payload;

    use super::*;

    fn member(term: u64, voted_for: Option<u32>) -> Member<u32> {
        member_with_log(term, voted_for, &[])
    }

    /// Member 1 of a group of three, with a log of entries from `terms`.
    fn member_with_log(term: u64, voted_for: Option<u32>, terms: &[u64]) -> Member<u32> {
        Member::new(
            NodeId(1),
            vec![NodeId(2), NodeId(3)],
            Config::default(),
            Durable::new(Term(term), voted_for.map(NodeId), log(terms)),
            Rng::new(7),
            Ms(1_000),
        )
    }

    /// A log with one command entry per term given, numbered from 1.
    fn log(terms: &[u64]) -> Vec<Entry<u32>> {
        (1..)
            .zip(terms)
            .map(|(n, &term)| Entry {
                term: Term(term),
                payload: Payload::Command(n),
            })
            .collect()
    }

    fn message(from: u32, term: u64, command: MessageCommand<u32>) -> Input<u32> {
        Input::Message {
            from: NodeId(from),
            message: Message::new(Term(term), command),
        }
    }

    fn vote_request(index: u64, term: u64) -> MessageCommand<u32> {
        MessageCommand::RequestVote {
            last_log_index: Index(index),
            last_log_term: Term(term),
        }
    }

    fn heartbeat() -> MessageCommand<u32> {
        append(0, 0, vec![])
    }

    fn append(prev_index: u64, prev_term: u64, entries: Vec<Entry<u32>>) -> MessageCommand<u32> {
        MessageCommand::AppendEntries {
            prev_index: Index(prev_index),
            prev_term: Term(prev_term),
            entries,
        }
    }

    fn accepted(last_match_index: u64) -> MessageCommand<u32> {
        MessageCommand::AppendReply {
            success: true,
            last_match_index: Index(last_match_index),
        }
    }

    fn refused() -> MessageCommand<u32> {
        MessageCommand::AppendReply {
            success: false,
            last_match_index: Index(0),
        }
    }

    /// A command entry carrying `command`, from `term`.
    fn entry(term: u64, command: u32) -> Entry<u32> {
        Entry {
            term: Term(term),
            payload: Payload::Command(command),
        }
    }

    fn send(to: u32, term: u64, command: MessageCommand<u32>) -> Effect<u32> {
        Effect::Send {
            to: NodeId(to),
            message: Message::new(Term(term), command),
        }
    }

    const GRANTED: MessageCommand<u32> = MessageCommand::VoteReply { granted: true };

    /// Members of one group and the messages in flight between them, handed
    /// over by hand: no simulation, no delays, nothing lost unless a test
    /// throws it away.
    struct Group {
        members: BTreeMap<NodeId, Member<u32>>,
        /// `(from, to, message)`, oldest first.
        in_flight: VecDeque<(NodeId, NodeId, Message<u32>)>,
        now: Ms,
    }

    impl Group {
        /// Brand new members 1 to `size`, created at time 0.
        fn new(size: u32, seed: u64) -> Self {
            Self::with_logs(&vec![(0, vec![]); size as usize], seed)
        }

        /// Members 1, 2, ... with these durable terms and log entry terms.
        fn with_logs(durables: &[(u64, Vec<u64>)], seed: u64) -> Self {
            let ids: Vec<NodeId> = (1..).take(durables.len()).map(NodeId).collect();
            let members = ids
                .iter()
                .zip(durables)
                .map(|(&id, (term, terms))| {
                    let peers = ids.iter().copied().filter(|&p| p != id).collect();
                    let durable = Durable::new(Term(*term), None, log(terms));
                    let rng = Rng::new(seed * 100 + u64::from(id.0));
                    let member = Member::new(id, peers, Config::default(), durable, rng, Ms(0));
                    (id, member)
                })
                .collect();
            Self {
                members,
                in_flight: VecDeque::new(),
                now: Ms(0),
            }
        }

        fn get(&self, id: u32) -> &Member<u32> {
            &self.members[&NodeId(id)]
        }

        /// Stands in for a member whose random timeout happened to be drawn
        /// later than the others'.
        fn hold_off(&mut self, id: u32, until: Ms) {
            let member = self.members.get_mut(&NodeId(id)).unwrap();
            assert_ne!(member.role, Role::Leader);
            member.election_deadline = Some(until);
        }

        /// Steps one member at the group's time and puts what it sends in
        /// flight. Returns any other effects.
        fn step(&mut self, id: NodeId, input: Input<u32>) -> Vec<Effect<u32>> {
            let member = self.members.get_mut(&id).unwrap();
            let mut others = vec![];
            for effect in member.step(self.now, input) {
                match effect {
                    Effect::Send { to, message } => self.in_flight.push_back((id, to, message)),
                    other => others.push(other),
                }
            }
            others
        }

        /// Moves time on to `id`'s own deadline (if it is later than now)
        /// and wakes it.
        fn time_out(&mut self, id: u32) {
            let id = NodeId(id);
            let at = self.members[&id].next_wake().expect("has a deadline");
            self.now = self.now.max(at);
            assert!(self.step(id, Input::Wake).is_empty());
        }

        /// The member whose deadline comes first, if no other shares it.
        fn sole_earliest(&self) -> Option<u32> {
            let mut wakes: Vec<(Ms, NodeId)> = self
                .members
                .iter()
                .map(|(&id, m)| (m.next_wake().unwrap(), id))
                .collect();
            wakes.sort();
            match wakes.as_slice() {
                [(_, only)] => Some(only.0),
                [(first, id), (second, _), ..] if first < second => Some(id.0),
                _ => None,
            }
        }

        /// Delivers the oldest message from `from` to `to`.
        fn deliver(&mut self, from: u32, to: u32) {
            let (from, to) = (NodeId(from), NodeId(to));
            let at = self
                .in_flight
                .iter()
                .position(|(f, t, _)| (*f, *t) == (from, to))
                .expect("a message in flight");
            let (_, _, message) = self.in_flight.remove(at).unwrap();
            assert!(self.step(to, Input::Message { from, message }).is_empty());
        }

        /// Delivers everything in flight, and whatever that sends, oldest
        /// first.
        fn deliver_all(&mut self) {
            while let Some((from, to, message)) = self.in_flight.pop_front() {
                assert!(self.step(to, Input::Message { from, message }).is_empty());
            }
        }

        /// Delivers everything in flight in an order drawn from `rng`.
        fn deliver_all_shuffled(&mut self, rng: &mut Rng) {
            while !self.in_flight.is_empty() {
                let len = u64::try_from(self.in_flight.len()).unwrap();
                let at = usize::try_from(rng.below(len)).unwrap();
                let (from, to, message) = self.in_flight.remove(at).unwrap();
                assert!(self.step(to, Input::Message { from, message }).is_empty());
            }
        }

        /// Takes every message in flight from `from` to `to` out of flight,
        /// oldest first.
        fn take(&mut self, from: u32, to: u32) -> Vec<Message<u32>> {
            let (from, to) = (NodeId(from), NodeId(to));
            let (taken, kept) = std::mem::take(&mut self.in_flight)
                .into_iter()
                .partition(|(f, t, _)| (*f, *t) == (from, to));
            self.in_flight = kept;
            taken.into_iter().map(|(_, _, m)| m).collect()
        }

        /// Members with these durable terms and logs, in which member 1 times
        /// out first and wins the election, with nothing yet delivered
        /// beyond its first vote request to each member.
        fn standing(durables: &[(u64, Vec<u64>)]) -> Self {
            let mut g = Self::with_logs(durables, 1);
            for id in 2..=u32::try_from(durables.len()).unwrap() {
                g.hold_off(id, Ms(10_000));
            }
            g.time_out(1);
            g
        }

        /// Like [`Self::standing`], with everything delivered: member 1 has
        /// won and repaired every log it can.
        fn led_by_1(durables: &[(u64, Vec<u64>)]) -> Self {
            let mut g = Self::standing(durables);
            g.deliver_all();
            assert_eq!(g.leaders().first().map(|l| l.0), Some(NodeId(1)));
            g
        }

        /// Delivers everything in flight in an order drawn from `rng`, and
        /// delivers up to `repeats` messages a second time.
        fn deliver_all_with_repeats(&mut self, rng: &mut Rng, mut repeats: u32) {
            while !self.in_flight.is_empty() {
                let len = u64::try_from(self.in_flight.len()).unwrap();
                let at = usize::try_from(rng.below(len)).unwrap();
                let (from, to, message) = if repeats > 0 && rng.below(3) == 0 {
                    repeats -= 1;
                    self.in_flight[at].clone()
                } else {
                    self.in_flight.remove(at).unwrap()
                };
                assert!(self.step(to, Input::Message { from, message }).is_empty());
            }
        }

        /// Every member's log, in id order.
        fn logs(&self) -> Vec<&[Entry<u32>]> {
            self.members.values().map(Member::log).collect()
        }

        fn leaders(&self) -> Vec<(NodeId, Term)> {
            self.members
                .iter()
                .filter(|(_, m)| m.role == Role::Leader)
                .map(|(&id, m)| (id, m.term))
                .collect()
        }

        /// Elects whichever member times out first, for the first seed from
        /// `seed` on whose timeouts are not tied.
        fn elected(size: u32, seed: u64) -> (Self, u32) {
            (seed..)
                .find_map(|seed| {
                    let mut group = Self::new(size, seed);
                    let first = group.sole_earliest()?;
                    group.time_out(first);
                    group.deliver_all();
                    Some((group, first))
                })
                .unwrap()
        }
    }

    // B1

    #[test]
    fn a_new_member_has_an_election_deadline_to_wake_for() {
        let n = member(0, None);
        let wake = n.next_wake().expect("N3/N4: a new member must wake");
        assert!(wake >= Ms(1_150) && wake <= Ms(1_300), "{wake:?}");
        assert_eq!(n.next_wake(), n.next_wake());
    }

    #[test]
    fn a_member_starts_as_a_follower_whatever_it_was_before() {
        let n = member_with_log(7, Some(1), &[1, 3, 7]);
        assert_eq!(
            n.status(),
            Status {
                role: Role::Follower,
                term: Term(7)
            }
        );
        assert_eq!(n.log(), log(&[1, 3, 7]));
        assert_eq!(
            n.into_durable(),
            Durable::new(Term(7), Some(NodeId(1)), log(&[1, 3, 7]))
        );
    }

    #[test]
    fn wake_before_the_deadline_does_nothing() {
        let mut n = member(0, None);
        assert!(n.step(Ms(1_001), Input::Wake).is_empty());
        assert_eq!(n.role, Role::Follower);
    }

    #[test]
    fn a_new_member_takes_any_input_without_panicking() {
        let inputs = [
            Input::Wake,
            Input::Propose(7),
            message(2, 1, vote_request(0, 0)),
            message(2, 1, GRANTED),
            message(2, 1, MessageCommand::VoteReply { granted: false }),
            message(3, 1, heartbeat()),
            message(
                3,
                1,
                MessageCommand::AppendReply {
                    success: true,
                    last_match_index: Index(0),
                },
            ),
        ];
        for input in inputs {
            let mut n = member(0, None);
            let _ = n.step(Ms(1_001), input);
            let _ = n.into_durable();
        }
    }

    // B2: elections, stepped by hand.

    #[test]
    fn three_members_elect_the_one_that_times_out() {
        let mut g = Group::new(3, 1);
        g.hold_off(2, Ms(10_000));
        g.hold_off(3, Ms(10_000));

        g.time_out(1);
        let requests: Vec<_> = g.in_flight.iter().map(|(_, to, m)| (*to, m)).collect();
        let ask = Message::new(Term(1), vote_request(0, 0));
        assert_eq!(requests, [(NodeId(2), &ask), (NodeId(3), &ask)]);
        assert_eq!(g.get(1).votes, BTreeSet::from([NodeId(1)]));

        g.deliver(1, 2);
        g.deliver(1, 3);
        assert_eq!(g.get(2).voted_for, Some(NodeId(1)));
        assert_eq!(g.get(3).voted_for, Some(NodeId(1)));
        assert_eq!(g.in_flight.len(), 2, "two vote replies");

        // The first vote is a majority of three: leader at once, and a
        // heartbeat to every other member straight away.
        g.deliver(2, 1);
        assert_eq!(g.get(1).status().role, Role::Leader);
        let beats: Vec<_> = g
            .in_flight
            .iter()
            .skip(1)
            .map(|(_, to, m)| (*to, m))
            .collect();
        let beat = Message::new(Term(1), heartbeat());
        assert_eq!(beats, [(NodeId(2), &beat), (NodeId(3), &beat)]);

        // The late vote changes nothing; the heartbeats name the leader.
        g.deliver_all();
        for (id, m) in &g.members {
            let role = if id.0 == 1 {
                Role::Leader
            } else {
                Role::Follower
            };
            assert_eq!(
                m.status(),
                Status {
                    role,
                    term: Term(1)
                }
            );
            if id.0 != 1 {
                assert_eq!(m.leader_hint, Some(NodeId(1)));
            }
        }
        assert_eq!(g.get(1).next_wake(), Some(g.now + Ms(50)));
    }

    #[test]
    fn groups_of_one_three_and_five_elect_the_first_to_time_out() {
        for size in [1, 3, 5] {
            for seed in 0..20 {
                let mut g = Group::new(size, seed);
                let Some(first) = g.sole_earliest() else {
                    continue;
                };
                g.time_out(first);
                g.deliver_all();
                assert_eq!(g.leaders(), [(NodeId(first), Term(1))], "{size} {seed}");
                for (id, m) in g.members.iter().filter(|(id, _)| id.0 != first) {
                    assert_eq!(m.role, Role::Follower, "{id}");
                    assert_eq!(m.voted_for, Some(NodeId(first)));
                    assert_eq!(m.leader_hint, Some(NodeId(first)));
                }
            }
        }
    }

    #[test]
    fn two_candidates_in_the_same_term_elect_at_most_one() {
        let mut won = 0;
        for size in [3, 4, 5] {
            for seed in 0..100 {
                let mut g = Group::new(size, seed);
                for id in 3..=size {
                    g.hold_off(id, Ms(10_000));
                }
                g.time_out(1);
                g.time_out(2);
                assert_eq!(g.get(1).status().role, Role::Candidate);
                assert_eq!(g.get(2).status().term, Term(1));
                g.deliver_all_shuffled(&mut Rng::new(seed));
                let leaders = g.leaders();
                assert!(leaders.len() <= 1, "{size} {seed}: {leaders:?}");
                won += leaders.len();
            }
        }
        assert!(won > 0, "no election was ever won");
    }

    #[test]
    fn a_split_vote_is_retried_in_a_new_term() {
        let mut g = Group::new(4, 1);
        g.hold_off(2, Ms(10_000));
        g.hold_off(3, Ms(10_000));
        g.hold_off(4, Ms(10_000));
        g.time_out(1);
        g.hold_off(2, g.now);
        g.time_out(2);
        // 3 votes for 1 and 4 for 2: two votes each, three needed.
        g.deliver(1, 3);
        g.deliver(2, 4);
        g.deliver_all();
        assert!(g.leaders().is_empty());
        assert_eq!(g.get(1).votes.len(), 2);
        assert_eq!(g.get(2).votes.len(), 2);

        g.time_out(1);
        assert_eq!(g.get(1).status().term, Term(2));
        g.deliver_all();
        assert_eq!(g.leaders(), [(NodeId(1), Term(2))]);
        assert_eq!(g.get(2).status().role, Role::Follower);
    }

    #[test]
    fn a_vote_is_granted_again_to_the_same_candidate_but_not_to_another() {
        let mut n = member(0, None);
        assert_eq!(
            n.step(Ms(1_001), message(2, 1, vote_request(0, 0))),
            [send(2, 1, GRANTED)]
        );
        assert!(
            n.step(Ms(1_002), message(3, 1, vote_request(0, 0)))
                .is_empty()
        );
        assert_eq!(
            n.step(Ms(1_003), message(2, 1, vote_request(0, 0))),
            [send(2, 1, GRANTED)]
        );
        assert_eq!(n.voted_for, Some(NodeId(2)));
    }

    #[test]
    fn one_vote_per_term() {
        let mut n = member(4, Some(2));
        assert!(
            n.step(Ms(1_001), message(3, 4, vote_request(0, 0)))
                .is_empty()
        );
        assert_eq!(n.voted_for, Some(NodeId(2)));
    }

    #[test]
    fn a_candidate_with_a_shorter_log_is_refused() {
        let mut n = member_with_log(1, None, &[1, 1]);
        let deadline = n.next_wake();
        assert!(
            n.step(Ms(1_001), message(2, 2, vote_request(1, 1)))
                .is_empty()
        );
        assert_eq!(n.status().term, Term(2), "the term is adopted all the same");
        assert_eq!(n.voted_for, None);
        assert_eq!(n.next_wake(), deadline, "N22: a refusal resets nothing");
        // A log as long as ours is enough.
        assert_eq!(
            n.step(Ms(1_002), message(3, 2, vote_request(2, 1))),
            [send(3, 2, GRANTED)]
        );
    }

    #[test]
    fn the_last_term_counts_before_the_length() {
        let mut n = member_with_log(2, None, &[1, 1, 2]);
        assert!(
            n.step(Ms(1_001), message(2, 3, vote_request(5, 1)))
                .is_empty(),
            "longer, but its last entry is older"
        );
        assert!(
            n.step(Ms(1_002), message(3, 3, vote_request(2, 2)))
                .is_empty(),
            "as recent, but shorter"
        );
        assert_eq!(
            n.step(Ms(1_003), message(3, 4, vote_request(1, 3))),
            [send(3, 4, GRANTED)],
            "shorter, but more recent"
        );
    }

    #[test]
    fn the_member_with_the_longer_log_wins() {
        let mut g = Group::with_logs(&[(1, vec![]), (1, vec![1]), (1, vec![1])], 3);
        g.hold_off(2, Ms(10_000));
        g.hold_off(3, Ms(20_000));
        g.time_out(1);
        g.deliver_all();
        assert_eq!(g.get(1).status().role, Role::Candidate, "both refused");
        assert_eq!(g.get(2).voted_for, None);

        g.time_out(2);
        g.deliver_all();
        assert_eq!(g.leaders(), [(NodeId(2), Term(3))]);
    }

    #[test]
    fn a_cluster_of_one_elects_itself() {
        let mut n = Member::new(
            NodeId(1),
            vec![],
            Config::default(),
            Durable::<u32>::new(Term(0), None, vec![]),
            Rng::new(1),
            Ms(0),
        );
        let deadline = n.next_wake().unwrap();
        assert!(n.step(deadline, Input::Wake).is_empty());
        assert_eq!(
            n.status(),
            Status {
                role: Role::Leader,
                term: Term(1)
            }
        );
        assert_eq!(n.next_wake(), None, "spec 10.6: nothing to send");
        assert!(n.step(Ms(1_000_000), Input::Wake).is_empty());
        assert_eq!(n.status().term, Term(1));
    }

    #[test]
    fn a_vote_reply_from_an_earlier_term_changes_nothing() {
        let mut n = member(0, None);
        let first = n.next_wake().unwrap();
        let _ = n.step(first, Input::Wake);
        let second = n.next_wake().unwrap();
        let _ = n.step(second, Input::Wake);
        assert_eq!(
            n.status().term,
            Term(2),
            "a candidate that times out stands again"
        );
        assert!(n.step(second, message(2, 1, GRANTED)).is_empty());
        assert_eq!(
            n.votes.len(),
            1,
            "N20: a vote from term 1 counted in term 2"
        );
        assert_eq!(n.role, Role::Candidate);
    }

    #[test]
    fn a_refusal_that_arrives_in_a_later_election_is_not_counted() {
        // Member 1 is behind, in term 1; the others are in term 2.
        let mut g = Group::with_logs(&[(1, vec![]), (2, vec![]), (2, vec![])], 1);
        g.hold_off(2, Ms(10_000));
        g.hold_off(3, Ms(10_000));
        // A vote request member 1 sent in term 1 reaches 3, which refuses it
        // with its own term, 2.
        assert!(
            g.step(NodeId(3), message(1, 1, vote_request(0, 0)))
                .is_empty()
        );
        // Before the refusal arrives, 1 times out and stands in term 2. The
        // refusal now carries 1's own term, but is still not a vote.
        g.time_out(1);
        assert_eq!(g.get(1).status().term, Term(2));
        g.deliver(3, 1);
        assert_eq!(g.get(1).votes.len(), 1, "a refusal is not a vote");
        assert_eq!(g.get(1).role, Role::Candidate);
    }

    #[test]
    fn the_same_vote_twice_counts_once_and_four_need_three() {
        let mut n = Member::new(
            NodeId(1),
            vec![NodeId(2), NodeId(3), NodeId(4)],
            Config::default(),
            Durable::<u32>::new(Term(0), None, vec![]),
            Rng::new(1),
            Ms(0),
        );
        let at = n.next_wake().unwrap();
        assert_eq!(n.step(at, Input::Wake).len(), 3);
        let _ = n.step(at, message(2, 1, GRANTED));
        let _ = n.step(at, message(2, 1, GRANTED));
        assert_eq!(n.votes.len(), 2);
        assert_eq!(n.role, Role::Candidate, "two of four is not a majority");
        assert_eq!(n.step(at, message(3, 1, GRANTED)).len(), 3, "heartbeats");
        assert_eq!(n.role, Role::Leader);
        assert!(n.step(at, message(4, 1, GRANTED)).is_empty());
    }

    #[test]
    fn a_follower_ignores_vote_replies() {
        let mut n = member(1, None);
        assert!(n.step(Ms(1_001), message(2, 1, GRANTED)).is_empty());
        assert_eq!(n.role, Role::Follower);
        assert!(n.votes.is_empty());
    }

    #[test]
    fn only_a_granted_vote_resets_the_election_deadline() {
        let mut n = member(1, Some(3));
        let deadline = n.next_wake();
        assert!(
            n.step(Ms(1_100), message(2, 1, vote_request(0, 0)))
                .is_empty()
        );
        assert_eq!(n.next_wake(), deadline);
        let _ = n.step(Ms(1_100), message(3, 1, vote_request(0, 0)));
        let reset = n.next_wake().unwrap();
        assert!(reset >= Ms(1_250) && reset <= Ms(1_400), "{reset:?}");
    }

    #[test]
    fn a_stale_vote_request_is_refused_with_our_term() {
        let mut n = member(5, None);
        assert_eq!(
            n.step(Ms(1_001), message(2, 3, vote_request(0, 0))),
            [send(2, 5, MessageCommand::VoteReply { granted: false })]
        );
        assert_eq!(n.status().term, Term(5));
        assert_eq!(n.voted_for, None);
    }

    #[test]
    fn a_stale_heartbeat_is_refused_with_our_term() {
        let mut n = member(5, None);
        let deadline = n.next_wake();
        assert_eq!(
            n.step(Ms(1_001), message(2, 3, heartbeat())),
            [send(2, 5, refused())],
            "B3: refused, where B2 dropped it"
        );
        assert_eq!(n.leader_hint, None);
        assert_eq!(n.next_wake(), deadline, "a stale leader resets nothing");
    }

    #[test]
    fn a_higher_term_names_no_leader() {
        let mut n = member(1, None);
        let effects = n.step(Ms(1_001), message(2, 4, vote_request(0, 0)));
        assert_eq!(n.term, Term(4));
        assert_eq!(n.leader_hint, None, "N21: the sender is only a candidate");
        assert_eq!(n.voted_for, Some(NodeId(2)));
        assert_eq!(effects, [send(2, 4, GRANTED)]);
    }

    #[test]
    fn a_candidate_steps_down_for_a_leader_of_its_term() {
        let mut n = member(0, None);
        let at = n.next_wake().unwrap();
        let _ = n.step(at, Input::Wake);
        assert_eq!(
            n.step(at, message(2, 1, heartbeat())),
            [send(2, 1, accepted(0))]
        );
        assert_eq!(n.role, Role::Follower);
        assert_eq!(n.leader_hint, Some(NodeId(2)));
        assert_eq!(n.voted_for, Some(NodeId(1)), "the vote stays cast");
        assert!(n.votes.is_empty());
    }

    #[test]
    fn a_leader_steps_down_on_seeing_a_higher_term() {
        let (mut g, leader) = Group::elected(3, 0);
        let other = if leader == 1 { 2 } else { 1 };
        let effects = g.step(NodeId(leader), message(other, 2, vote_request(0, 0)));
        assert!(effects.is_empty());
        let n = g.get(leader);
        assert_eq!(
            n.status(),
            Status {
                role: Role::Follower,
                term: Term(2)
            }
        );
        assert_eq!(n.voted_for, Some(NodeId(other)));
        assert!(n.heartbeat_deadline.is_none() && n.election_deadline.is_some());
    }

    #[test]
    #[should_panic(expected = "two leaders in term 1")]
    fn a_heartbeat_to_a_leader_of_the_same_term_is_a_safety_violation() {
        let (mut g, leader) = Group::elected(3, 0);
        let other = if leader == 1 { 2 } else { 1 };
        let _ = g.step(NodeId(leader), message(other, 1, heartbeat()));
    }

    #[test]
    fn while_heartbeats_are_delivered_followers_never_time_out() {
        for size in [3, 5] {
            let (mut g, leader) = Group::elected(size, 0);
            let mut beats = 0;
            while g.now < Ms(60_000) {
                let (at, id) = g
                    .members
                    .iter()
                    .map(|(&id, m)| (m.next_wake().unwrap(), id))
                    .min()
                    .unwrap();
                assert_eq!(id, NodeId(leader), "a follower's timer came first");
                g.now = at;
                assert!(g.step(id, Input::Wake).is_empty());
                beats += g.in_flight.len();
                g.deliver_all();
            }
            assert_eq!(g.leaders(), [(NodeId(leader), Term(1))]);
            assert!(beats > 1_000, "{beats}");
        }
    }

    #[test]
    fn without_heartbeats_a_follower_times_out() {
        let (mut g, leader) = Group::elected(3, 0);
        let follower = if leader == 1 { 2 } else { 1 };
        g.time_out(follower);
        assert_eq!(
            g.get(follower).status(),
            Status {
                role: Role::Candidate,
                term: Term(2)
            }
        );
    }

    #[test]
    #[should_panic(expected = "stranger")]
    fn a_message_from_a_stranger_is_a_routing_bug() {
        let mut n = member(1, None);
        let _ = n.step(Ms(1_001), message(99, 1, GRANTED));
    }

    #[test]
    fn a_proposal_to_a_follower_is_answered_with_the_leader_it_last_heard_from() {
        for size in [3, 5] {
            let (mut g, leader) = Group::elected(size, 0);
            for id in (1..=size).filter(|&id| id != leader) {
                assert_eq!(
                    g.step(NodeId(id), Input::Propose(7)),
                    [Effect::NotLeader {
                        hint: Some(NodeId(leader))
                    }]
                );
                assert!(g.get(id).log().is_empty());
            }
            assert!(g.in_flight.is_empty(), "a follower sends nothing on");
        }
        let mut fresh = member(0, None);
        assert_eq!(
            fresh.step(Ms(1_001), Input::Propose(7)),
            [Effect::NotLeader { hint: None }]
        );
    }

    #[test]
    #[should_panic(expected = "time went back")]
    fn time_never_goes_backwards() {
        let mut n = member(0, None);
        let _ = n.step(Ms(999), Input::Wake);
    }

    #[test]
    #[should_panic(expected = "stranger")]
    fn a_durable_vote_names_a_cluster_member() {
        let _ = member(2, Some(9));
    }

    // B3: copying the log.

    #[test]
    fn a_proposal_to_the_leader_reaches_every_log() {
        for size in [1, 3, 5] {
            let (mut g, leader) = Group::elected(size, 0);
            assert!(g.step(NodeId(leader), Input::Propose(7)).is_empty());
            assert!(g.step(NodeId(leader), Input::Propose(8)).is_empty());
            assert_eq!(
                g.in_flight.len(),
                2 * (size as usize - 1),
                "{size}: each proposal is sent on at once"
            );
            g.deliver_all();
            let expected = [entry(1, 7), entry(1, 8)];
            for (id, m) in &g.members {
                assert_eq!(m.log(), expected, "{size}: member {id}");
            }
            let l = g.get(leader);
            for peer in &l.peers {
                assert_eq!((l.matched[peer], l.next[peer]), (Index(2), Index(3)));
            }
        }
    }

    #[test]
    fn entries_sent_to_an_empty_log_are_taken_from_position_1() {
        let mut n = member(1, None);
        let effects = n.step(Ms(1_001), message(2, 1, append(0, 0, log(&[1, 1]))));
        assert_eq!(effects, [send(2, 1, accepted(2))]);
        assert_eq!(n.log(), log(&[1, 1]));
        assert_eq!(n.leader_hint, Some(NodeId(2)));
    }

    #[test]
    fn the_same_append_twice_changes_the_log_once_and_gets_the_same_reply() {
        let mut n = member_with_log(2, None, &[1]);
        let again = || message(3, 2, append(1, 1, vec![entry(2, 2), entry(2, 3)]));
        let first = n.step(Ms(1_001), again());
        let expected = [entry(1, 1), entry(2, 2), entry(2, 3)];
        assert_eq!(n.log(), expected);
        assert_eq!(n.step(Ms(1_002), again()), first);
        assert_eq!(first, [send(3, 2, accepted(3))]);
        assert_eq!(n.log(), expected);
    }

    #[test]
    fn a_follower_without_the_entry_before_refuses() {
        let mut n = member_with_log(2, None, &[1, 1]);
        let deadline = n.next_wake();
        // Missing position 3 altogether.
        assert_eq!(
            n.step(Ms(1_001), message(3, 3, append(3, 2, vec![entry(3, 4)]))),
            [send(3, 3, refused())]
        );
        // Holds position 2, from another term.
        assert_eq!(
            n.step(Ms(1_002), message(3, 3, append(2, 2, vec![entry(3, 3)]))),
            [send(3, 3, refused())]
        );
        assert_eq!(n.log(), log(&[1, 1]), "a refusal changes no entry");
        assert_eq!(n.leader_hint, Some(NodeId(3)), "but the leader is real");
        assert_ne!(n.next_wake(), deadline, "and resets the election timer");
    }

    #[test]
    fn a_reply_delivered_twice_or_late_does_not_move_the_leader_back() {
        let (mut g, leader) = Group::elected(3, 0);
        let f = if leader == 1 { 2 } else { 1 };
        let _ = g.step(NodeId(leader), Input::Propose(7));
        g.deliver(leader, f);
        let _ = g.step(NodeId(leader), Input::Propose(8));
        g.deliver(leader, f);
        let replies = g.take(f, leader);
        assert_eq!(
            replies.iter().map(|m| &m.command).collect::<Vec<_>>(),
            [&accepted(1), &accepted(2)]
        );
        let leader_id = NodeId(leader);
        let tracked = |g: &Group| {
            let l = g.get(leader);
            (l.matched[&NodeId(f)], l.next[&NodeId(f)])
        };
        let deliver = |g: &mut Group, m: &Message<u32>| {
            let input = Input::Message {
                from: NodeId(f),
                message: m.clone(),
            };
            assert!(g.step(leader_id, input).is_empty());
            tracked(g)
        };
        // The later reply first, then the earlier one, then the later again.
        assert_eq!(deliver(&mut g, &replies[1]), (Index(2), Index(3)));
        assert_eq!(deliver(&mut g, &replies[0]), (Index(2), Index(3)));
        assert_eq!(deliver(&mut g, &replies[1]), (Index(2), Index(3)));
        assert!(g.in_flight.iter().all(|(from, _, _)| *from == leader_id));
    }

    #[test]
    fn a_lost_append_is_sent_again_with_the_next_heartbeat() {
        let (mut g, leader) = Group::elected(3, 0);
        let f = if leader == 1 { 2 } else { 1 };
        let _ = g.step(NodeId(leader), Input::Propose(7));
        assert_eq!(g.take(leader, f).len(), 1, "lost");
        g.deliver_all();
        g.time_out(leader);
        let beats = g.take(leader, f);
        assert_eq!(
            beats,
            [Message::new(Term(1), append(0, 0, vec![entry(1, 7)]))],
            "the heartbeat carries what the follower lacks"
        );
        let others = g.take(leader, 6 - leader - f);
        assert_eq!(others, [Message::new(Term(1), append(1, 1, vec![]))]);
        g.in_flight
            .push_back((NodeId(leader), NodeId(f), beats.into_iter().next().unwrap()));
        g.deliver_all();
        assert!(g.logs().iter().all(|l| *l == [entry(1, 7)]));
    }

    #[test]
    fn a_leader_with_entries_starts_each_follower_after_its_own_last_entry() {
        let mut g = Group::with_logs(&[(2, vec![1, 2]), (2, vec![1, 2]), (2, vec![1])], 4);
        g.hold_off(2, Ms(10_000));
        g.hold_off(3, Ms(10_000));
        g.time_out(1);
        g.deliver(1, 2);
        g.deliver(2, 1);
        assert_eq!(g.get(1).status().role, Role::Leader);
        let l = g.get(1);
        assert_eq!(l.next.values().collect::<Vec<_>>(), [&Index(3), &Index(3)]);
        assert_eq!(
            l.matched.values().collect::<Vec<_>>(),
            [&Index(0), &Index(0)]
        );
        let beat = Message::new(Term(3), append(2, 2, vec![]));
        assert_eq!(g.take(1, 2), std::slice::from_ref(&beat));
        assert_eq!(
            g.take(1, 3),
            [Message::new(Term(3), vote_request(2, 2)), beat]
        );
    }

    // B4: repairing a log that has diverged.

    /// Figure 7 of the Raft paper: the leader's log, for term 8.
    const FIGURE_7_LEADER: [u64; 10] = [1, 1, 1, 4, 4, 5, 5, 6, 6, 6];

    /// Figure 7's followers (a) to (f).
    fn figure_7_followers() -> [Vec<u64>; 6] {
        [
            vec![1, 1, 1, 4, 4, 5, 5, 6, 6],
            vec![1, 1, 1, 4],
            vec![1, 1, 1, 4, 4, 5, 5, 6, 6, 6, 6],
            vec![1, 1, 1, 4, 4, 5, 5, 6, 6, 6, 7, 7],
            vec![1, 1, 1, 4, 4, 4, 4],
            vec![1, 1, 1, 2, 2, 2, 3, 3, 3, 3, 3],
        ]
    }

    fn figure_7() -> Vec<(u64, Vec<u64>)> {
        let mut durables = vec![(7, FIGURE_7_LEADER.to_vec())];
        durables.extend(figure_7_followers().into_iter().map(|terms| (7, terms)));
        durables
    }

    #[test]
    fn a_follower_missing_the_last_few_entries_catches_up() {
        let full = vec![1, 1, 2, 2, 2];
        let g = Group::led_by_1(&[
            (2, full.clone()),
            (2, vec![1, 1]),
            (2, full.clone()),
            (2, vec![1, 1, 2]),
            (2, vec![]),
        ]);
        let expected = log(&full);
        assert!(g.logs().iter().all(|l| *l == expected), "{:?}", g.logs());
        let l = g.get(1);
        assert!(l.matched.values().all(|&m| m == Index(5)));
        assert!(l.next.values().all(|&n| n == Index(6)));
    }

    #[test]
    fn extra_entries_from_an_old_leader_are_replaced() {
        let mut g = Group::led_by_1(&[(3, vec![1, 1, 3]), (2, vec![1, 1, 2, 2, 2]), (3, vec![])]);
        assert_eq!(g.get(2).log(), log(&[1, 1, 3]));
        let _ = g.step(NodeId(1), Input::Propose(9));
        g.deliver_all();
        let expected = [log(&[1, 1, 3]), vec![entry(4, 9)]].concat();
        assert!(g.logs().iter().all(|l| *l == expected), "{:?}", g.logs());
    }

    #[test]
    fn a_log_that_differs_after_position_3_is_repaired_from_position_4() {
        let mut g = Group::standing(&[
            (3, vec![1, 1, 1, 3, 3]),
            (2, vec![1, 1, 1, 2, 2, 2, 2]),
            (2, vec![1, 1, 1]),
        ]);
        // What the leader sends to member 2, and what member 2 answers.
        let mut sent = vec![];
        let mut answers = vec![];
        while let Some((from, to, message)) = g.in_flight.pop_front() {
            match (from.0, to.0, &message.command) {
                (1, 2, MessageCommand::AppendEntries { prev_index, .. }) => sent.push(*prev_index),
                (2, 1, MessageCommand::AppendReply { .. }) => answers.push(message.command.clone()),
                _ => {}
            }
            assert!(g.step(to, Input::Message { from, message }).is_empty());
        }
        assert_eq!(sent, [Index(5), Index(4), Index(3)]);
        assert_eq!(answers, [refused(), refused(), accepted(5)]);
        assert_eq!(g.get(2).log(), log(&[1, 1, 1, 3, 3]));
        assert_eq!(
            g.get(1).log(),
            log(&[1, 1, 1, 3, 3]),
            "the leader kept its own"
        );
    }

    #[test]
    fn the_six_followers_of_figure_7_end_up_with_the_leaders_log() {
        let mut g = Group::led_by_1(&figure_7());
        assert_eq!(g.leaders(), [(NodeId(1), Term(8))]);
        assert_eq!(g.get(1).log(), log(&FIGURE_7_LEADER), "N15");
        // (c) and (d) hold extra entries after a point where they agree,
        // which nothing has contradicted yet. The leader's next entry does.
        let _ = g.step(NodeId(1), Input::Propose(99));
        g.deliver_all();
        let expected = [log(&FIGURE_7_LEADER), vec![entry(8, 99)]].concat();
        for (id, m) in &g.members {
            assert_eq!(m.log(), expected, "member {id}");
        }
        assert!(g.get(1).matched.values().all(|&m| m == Index(11)));
    }

    #[test]
    fn figure_7_is_repaired_whatever_the_order_and_repeats() {
        for seed in 0..50 {
            let mut rng = Rng::new(seed);
            let mut g = Group::standing(&figure_7());
            g.deliver_all_with_repeats(&mut rng, 40);
            assert_eq!(g.leaders(), [(NodeId(1), Term(8))], "seed {seed}");
            let _ = g.step(NodeId(1), Input::Propose(99));
            g.deliver_all_with_repeats(&mut rng, 40);
            let expected = [log(&FIGURE_7_LEADER), vec![entry(8, 99)]].concat();
            for (id, m) in &g.members {
                assert_eq!(m.log(), expected, "seed {seed}: member {id}");
            }
        }
    }

    #[test]
    fn an_older_shorter_append_after_a_newer_longer_one_does_not_shorten_the_log() {
        let mut n = member(1, None);
        let longer = n.step(Ms(1_001), message(2, 1, append(0, 0, log(&[1, 1, 1]))));
        assert_eq!(longer, [send(2, 1, accepted(3))]);
        let shorter = n.step(Ms(1_002), message(2, 1, append(0, 0, log(&[1]))));
        assert_eq!(shorter, [send(2, 1, accepted(1))]);
        assert_eq!(n.log(), log(&[1, 1, 1]));
    }

    #[test]
    fn only_a_conflicting_entry_and_those_after_it_are_deleted() {
        let mut n = member_with_log(2, None, &[1, 1, 2, 2]);
        let effects = n.step(
            Ms(1_001),
            message(3, 3, append(1, 1, vec![entry(1, 2), entry(3, 7)])),
        );
        assert_eq!(effects, [send(3, 3, accepted(3))]);
        assert_eq!(n.log(), [entry(1, 1), entry(1, 2), entry(3, 7)]);
    }

    #[test]
    fn a_stale_refusal_does_not_move_the_leader_back() {
        let (mut g, leader) = Group::elected(3, 0);
        let f = if leader == 1 { 2 } else { 1 };
        let _ = g.step(NodeId(leader), Input::Propose(7));
        g.deliver_all();
        let l = g.get(leader);
        assert_eq!(
            (l.matched[&NodeId(f)], l.next[&NodeId(f)]),
            (Index(1), Index(2))
        );
        // f holds entry 1, so a refusal of anything sent after it is old.
        assert!(g.step(NodeId(leader), message(f, 1, refused())).is_empty());
        let l = g.get(leader);
        assert_eq!(
            (l.matched[&NodeId(f)], l.next[&NodeId(f)]),
            (Index(1), Index(2))
        );
    }

    #[test]
    fn a_refusal_steps_back_one_position_and_sends_again() {
        let mut g = Group::standing(&[(2, vec![1, 2, 2]), (2, vec![1, 2]), (2, vec![1, 2, 2])]);
        g.deliver(1, 2);
        g.deliver(2, 1);
        assert_eq!(g.get(1).status().role, Role::Leader);
        g.deliver(1, 2);
        let refusal = g.take(2, 1);
        assert_eq!(refusal, [Message::new(Term(3), refused())]);
        assert_eq!(g.get(1).next[&NodeId(2)], Index(4));

        let leader = g.members.get_mut(&NodeId(1)).unwrap();
        let effects = leader.step(
            g.now,
            Input::Message {
                from: NodeId(2),
                message: refusal.into_iter().next().unwrap(),
            },
        );
        assert_eq!(effects, [send(2, 3, append(2, 2, vec![entry(2, 3)]))]);
        assert_eq!(leader.next[&NodeId(2)], Index(3));
        assert_eq!(
            leader.log(),
            log(&[1, 2, 2]),
            "a leader never changes its own log"
        );
    }
}
