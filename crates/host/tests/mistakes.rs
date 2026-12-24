//! Proof that the checkers can catch mistakes (Phase 2 spec, ticket E4).
//!
//! Each switch turns on one well-known mistake in the Raft member, the
//! replica or the group client (`host::mistakes` numbers them as the spec
//! does; they exist only in builds with the `mistakes` feature). Its test plays whole runs, seed after seed,
//! until a checker fails one, and fails itself if none does within a fixed
//! number of seeds. Each switch names the rules that should catch it, and
//! a catch by any other rule fails the test: a mistake that breaks a safety
//! rule must be caught by that rule, not by a symptom of it that shows only
//! at the end of a run (CH11, CH12), or a weakened checker would go
//! unnoticed. It prints which checker caught the mistake, at which seed and
//! in which kind of run: see them with
//! `cargo test -p host --test mistakes -- --ignored --nocapture`, best with
//! `--release`. `MISTAKE_SEEDS=n` sets how many seeds a switch may take, and
//! `CONTROL_SEEDS=n` how many the runs with no mistake made are played with.
//!
//! A run that an assertion in the code stops before any checker fails (a
//! panic, such as the replica's H10 refusing a request that skips a
//! sequence number) does not count: it is noted, and the hunt goes on.
//!
//! The runs are of five kinds ([`Shape`]). Two are the seeded fault
//! schedules of ticket C5, at the rough and hostile levels. Some mistakes
//! only do harm after a particular history, which a random schedule
//! almost never plays out, so two more kinds of run are steered by an
//! adversary that watches who leads (as Jepsen's nemeses do) but knows
//! nothing of the mistakes: one cuts off each new leader in turn, the
//! situation of Figure 8 of the Raft paper, and one strands a follower
//! with the old leader on the minority side of a split. A fifth makes the
//! driver deaf for a while. Every kind passes with no mistake made, which
//! the first test here checks for a few seeds; and before a hunt counts a
//! catch, it plays the same seed and kind of run again with no mistake made
//! and requires that to pass, so a run that fails does so because of the
//! mistake.
//!
//! Two mistakes cannot do harm in this implementation as it is, because
//! every message a leader sends carries the whole rest of its log: switches
//! 4 and 6. Each is turned on with a companion that is not a mistake, a
//! leader that sends one entry at a time (`SendOneEntryAtATime`), and the
//! companion alone is shown to be safe.
use std::{
    cell::Cell,
    collections::BTreeSet,
    fmt,
    panic::{self, AssertUnwindSafe},
    sync::Once,
};

use det::{Ms, NodeId, Rng, Role, Term};
use host::{
    checker::{
        CommitOnlyRises, ExactlyOnce, Failure, LeadersAreComplete, OneLeaderPerTerm,
        OneVotePerTerm, Progress, ReplicasAgree, SameAnswer, SameEntryAtEachPosition,
        TermsOnlyRise,
    },
    event::Event,
    faults::Level,
    mistakes::{self, Switches},
    network::NetworkConfig,
    node::Node,
    raft::mistakes::{self as raft_mistakes, Mistake as RaftMistake},
    run::{RunConfig, RunNode, build_with_faults},
    seeds::Stream,
    sim::Sim,
    trial::{HEAL, short_scenario as short},
};

/// When an adversary stops meddling, leaving the group time to settle
/// before the heal.
const MEDDLE_UNTIL: Ms = Ms(12_000);

/// The seeds a switch may take before its test fails:
/// `MISTAKE_SEEDS=n` if set.
fn budget() -> u64 {
    seeds_from("MISTAKE_SEEDS", 400)
}

/// The seeds each kind of run is played with no mistake made:
/// `CONTROL_SEEDS=n` if set.
fn control_seeds() -> u64 {
    seeds_from("CONTROL_SEEDS", 4)
}

/// The number in the environment variable `name`, or `default`.
#[expect(
    clippy::disallowed_methods,
    reason = "the number of seeds is test configuration, not simulation input"
)]
fn seeds_from(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// What a run goes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// The seeded fault schedule of a level (ticket C5).
    Schedule(Level),
    /// On a calm network, again and again: cut a leader off from the other
    /// replicas the moment it takes a request; cut the next leader off the
    /// moment it takes office, and let the first back; cut the leader after
    /// that off a moment after it takes office, and let the second back;
    /// then let everyone back. The situation of Figure 8 of the Raft paper.
    CutOffLeaders,
    /// On a calm network, once: split the leader, one follower and the
    /// driver from the rest, with a spell of slow messages; crash the
    /// follower; join the sides again; crash whoever leads the majority;
    /// restart both later. The follower is stranded with whatever the old
    /// leader sent it, and its last replies arrive late.
    StrandFollower,
    /// On a calm network: every so often, for longer than the driver's
    /// resend timeout, nothing the replicas send reaches the driver.
    DeafDriver,
}

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Shape::Schedule(level) => write!(f, "{level} schedule"),
            Shape::CutOffLeaders => f.write_str("leaders cut off in turn"),
            Shape::StrandFollower => f.write_str("follower stranded"),
            Shape::DeafDriver => f.write_str("driver deaf"),
        }
    }
}

/// One kind of run: its shape and how many replicas.
#[derive(Clone, Copy, Debug)]
struct Setup {
    /// What the run goes through.
    shape: Shape,
    /// How many replicas.
    replicas: u32,
}

impl fmt::Display for Setup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, {} replicas", self.shape, self.replicas)
    }
}

/// Shorthand for a [`Setup`].
const fn setup(shape: Shape, replicas: u32) -> Setup {
    Setup { shape, replicas }
}

/// How one run ended.
#[derive(Debug)]
enum Outcome {
    /// Every rule held.
    Held,
    /// A checker failed the run: after an event, or at its end.
    Caught(Failure),
    /// An assertion in the code stopped it first, with this message.
    Stopped(String),
}

thread_local! {
    /// Whether panics on this thread are expected, and so not printed.
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

/// Run `f`, turning a panic into its message. The panic is not printed:
/// a mistake may make the code's own assertions fail many times over.
fn quietly<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !QUIET.with(Cell::get) {
                previous(info);
            }
        }));
    });
    QUIET.with(|q| q.set(true));
    let result = panic::catch_unwind(AssertUnwindSafe(f));
    QUIET.with(|q| q.set(false));
    result.map_err(|payload| {
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default()
    })
}

/// Play the run of `seed` in `setup` to its end, and say how it ended.
fn play(seed: u64, setup: Setup) -> Outcome {
    let scenario = short(seed);
    let answer = SameAnswer::new(&scenario).expect("the demo airport is valid");
    let config = RunConfig {
        replicas: setup.replicas,
        ..RunConfig::default()
    };
    let level = match setup.shape {
        Shape::Schedule(level) => level,
        _ => Level::Calm,
    };
    let ended = quietly(|| {
        let (mut sim, schedule) = build_with_faults(seed, &scenario, config, level, HEAL)
            .expect("the demo airport is valid");
        let mut adversary = Adversary::new(&mut sim);
        match setup.shape {
            Shape::Schedule(_) => {}
            Shape::CutOffLeaders => adversary.cut_off_leaders(),
            Shape::StrandFollower => adversary.strand_follower(),
            Shape::DeafDriver => adversary.deafen_driver(),
        }
        sim.finish(&schedule, &answer).first_failure().cloned()
    });
    match ended {
        Ok(None) => Outcome::Held,
        Ok(Some(failure)) => Outcome::Caught(failure),
        Err(message) => Outcome::Stopped(message),
    }
}

/// Steers a run on a calm network into a hard situation for the group, by
/// cutting links and crashing replicas at chosen moments. It watches only
/// who leads and what their logs hold, as a test may, and knows nothing of
/// any mistake. Its choices come from the faults' generator of the run's
/// seed, which a calm schedule leaves unused.
struct Adversary<'a> {
    /// The run.
    sim: &'a mut Sim<RunNode>,
    /// Where its choices come from.
    rng: Rng,
    /// Every replica.
    replicas: Vec<NodeId>,
    /// Replicas cut off from every other replica, both ways. Their links
    /// with the driver stay open.
    cut: BTreeSet<NodeId>,
    /// How far it has waited. The run's clock stands at its last event,
    /// which can be well before this when the run is quiet.
    waited: Ms,
}

impl<'a> Adversary<'a> {
    /// An adversary for `sim`.
    fn new(sim: &'a mut Sim<RunNode>) -> Self {
        let rng = sim.seeds().rng(Stream::Faults);
        let replicas = sim.replicas().map(Node::id).collect();
        Self {
            sim,
            rng,
            replicas,
            cut: BTreeSet::new(),
            waited: Ms(0),
        }
    }

    /// The time now, as the adversary sees it.
    fn now(&self) -> Ms {
        self.waited.max(self.sim.now())
    }

    /// A number in `low..=high`.
    fn between(&mut self, low: u64, high: u64) -> u64 {
        low + self.rng.below(high - low + 1)
    }

    /// Run on for `ms`. False if a checker failed the run, or it is time
    /// to stop meddling.
    fn wait(&mut self, ms: u64) -> bool {
        self.waited = self.now() + Ms(ms);
        self.waited < MEDDLE_UNTIL && self.sim.run_until(self.waited).is_ok()
    }

    /// Step until `done` holds, and return what it found. `None` if a
    /// checker failed the run, or it is time to stop meddling first.
    fn until<T>(&mut self, done: impl Fn(&Sim<RunNode>) -> Option<T>) -> Option<T> {
        loop {
            if let Some(found) = done(self.sim) {
                return Some(found);
            }
            if self.sim.now() >= MEDDLE_UNTIL || self.sim.step() != Ok(true) {
                return None;
            }
        }
    }

    /// A leader in a term later than `after`, with its term.
    fn leader_after(sim: &Sim<RunNode>, after: Term) -> Option<(NodeId, Term)> {
        sim.replicas()
            .map(|r| (r.id(), r.status()))
            .find(|(_, s)| s.role == Role::Leader && s.term > after)
            .map(|(id, s)| (id, s.term))
    }

    /// Cut `node` off from the other replicas, or let it back, and block or
    /// open links at once so that the replicas' links match [`Self::cut`].
    fn set_cut(&mut self, node: NodeId, cut: bool) {
        if cut {
            self.cut.insert(node);
        } else {
            self.cut.remove(&node);
        }
        let now = self.now();
        for &from in &self.replicas {
            for &to in self.replicas.iter().filter(|&&to| to != from) {
                let want = self.cut.contains(&from) || self.cut.contains(&to);
                if want != self.sim.network().is_blocked(from, to) {
                    let event = if want {
                        Event::Block { from, to }
                    } else {
                        Event::Unblock { from, to }
                    };
                    self.sim.inject(now, event);
                }
            }
        }
        // Handled now, before anything sent at this moment falls due.
        let _ = self.sim.run_until(now);
    }

    /// Block or open both ways every link between `side` and every other
    /// node of the run, the driver included.
    fn split(&mut self, side: &[NodeId], blocked: bool) {
        let now = self.now();
        let others: Vec<NodeId> = self
            .replicas
            .iter()
            .copied()
            .chain([host::run::DRIVER])
            .filter(|n| !side.contains(n))
            .collect();
        for &a in side {
            for &b in &others {
                for (from, to) in [(a, b), (b, a)] {
                    let event = if blocked {
                        Event::Block { from, to }
                    } else {
                        Event::Unblock { from, to }
                    };
                    self.sim.inject(now, event);
                }
            }
        }
        let _ = self.sim.run_until(now);
    }

    /// Shape [`Shape::CutOffLeaders`].
    fn cut_off_leaders(&mut self) {
        while self.cut_off_three_leaders() {}
        for node in self.cut.clone() {
            self.set_cut(node, false);
        }
    }

    /// One round of [`Shape::CutOffLeaders`]. False once it is time to stop.
    fn cut_off_three_leaders(&mut self) -> bool {
        let settle = self.between(300, 1_500);
        if !self.wait(settle) {
            return false;
        }
        // A leader takes a request, and is cut off before passing it on.
        let Some((first, term)) = self.until(|sim| Self::leader_after(sim, Term(0))) else {
            return false;
        };
        let held = |sim: &Sim<RunNode>| {
            let replica = sim.replicas().find(|r| r.id() == first)?;
            Some((replica.status(), replica.log().len()))
        };
        let Some((_, len)) = held(self.sim) else {
            return false;
        };
        let took = self.until(|sim| match held(sim) {
            Some((status, now)) if status.role == Role::Leader && status.term == term => {
                (now > len).then_some(true)
            }
            _ => Some(false),
        });
        if took != Some(true) {
            return took.is_some();
        }
        self.set_cut(first, true);
        // The next leader is cut off as it takes office, before its empty
        // entry reaches anyone, and the first comes back.
        let Some((second, term)) = self.until(|sim| Self::leader_after(sim, term)) else {
            return false;
        };
        self.set_cut(second, true);
        self.set_cut(first, false);
        // The one after leads a moment, then is cut off, and the second
        // comes back.
        let Some((third, _)) = self.until(|sim| Self::leader_after(sim, term)) else {
            return false;
        };
        let moment = self.between(0, 60);
        if !self.wait(moment) {
            return false;
        }
        self.set_cut(third, true);
        self.set_cut(second, false);
        let apart = self.between(400, 1_200);
        let going = self.wait(apart);
        self.set_cut(third, false);
        going
    }

    /// Shape [`Shape::StrandFollower`].
    fn strand_follower(&mut self) {
        let settle = self.between(500, 2_500);
        if !self.wait(settle) {
            return;
        }
        let Some((leader, _)) = self.until(|sim| Self::leader_after(sim, Term(0))) else {
            return;
        };
        let peers: Vec<NodeId> = self
            .replicas
            .iter()
            .copied()
            .filter(|&p| p != leader)
            .collect();
        let count = u64::try_from(peers.len()).expect("a short list");
        let pick = self.between(0, count - 1);
        let follower = peers[usize::try_from(pick).expect("a short list")];
        // The leader, one follower and the driver on one side, with a
        // spell of slow messages: the follower's replies take seconds.
        let side = [leader, follower, host::run::DRIVER];
        self.split(&side, true);
        let mut slow = NetworkConfig::calm();
        slow.max_delay = Ms(self.between(1_000, 3_000));
        self.sim.set_network(slow);
        let spell = self.between(100, 500);
        let going = self.wait(spell);
        self.sim.set_network(NetworkConfig::calm());
        if !going {
            return;
        }
        let now = self.now();
        self.sim.inject(now, Event::Crash { node: follower });
        // The majority elects a leader of its own; the sides join again.
        let apart = self.between(400, 1_200);
        if !self.wait(apart) {
            return;
        }
        self.split(&side, false);
        let together = self.between(50, 350);
        if !self.wait(together) {
            return;
        }
        let now = self.now();
        let majority_leader = self
            .sim
            .replicas()
            .filter(|r| r.status().role == Role::Leader && r.id() != leader)
            .max_by_key(|r| r.status().term)
            .map(Node::id);
        if let Some(other) = majority_leader {
            self.sim.inject(now, Event::Crash { node: other });
            let back = self.between(2_000, 4_000);
            self.sim
                .inject(now + Ms(back), Event::Restart { node: other });
        }
        let back = self.between(300, 2_800);
        self.sim
            .inject(now + Ms(back), Event::Restart { node: follower });
    }

    /// Shape [`Shape::DeafDriver`].
    fn deafen_driver(&mut self) {
        let replicas = self.replicas.clone();
        loop {
            let heard = self.between(100, 600);
            if !self.wait(heard) {
                return;
            }
            let now = self.now();
            for &from in &replicas {
                let to = host::run::DRIVER;
                self.sim.inject(now, Event::Block { from, to });
            }
            let deaf = self.between(1_200, 3_000);
            let going = self.wait(deaf);
            let now = self.now();
            for &from in &replicas {
                let to = host::run::DRIVER;
                self.sim.inject(now, Event::Unblock { from, to });
            }
            if !going {
                return;
            }
        }
    }
}

/// One switch of ticket E4 (`host::mistakes`), the kinds of run to hunt
/// it in, and the rules that should catch it.
struct Switch<'a> {
    /// Its number in the spec's table.
    number: u32,
    /// The kinds of run to try, for each seed in turn.
    setups: &'a [Setup],
    /// The rules (`RULE` of a checker) that should catch the mistake. A
    /// catch by any other rule fails the test.
    rules: &'a [&'static str],
}

/// The rules that guard committed entries: whichever of them sees a lost or
/// replaced committed entry first catches it.
const COMMITTED: &[&str] = &[
    LeadersAreComplete::RULE,
    CommitOnlyRises::RULE,
    SameEntryAtEachPosition::RULE,
];

/// Runs of both seeded levels, with three replicas and with five.
const SCHEDULES: &[Setup] = &[
    setup(Shape::Schedule(Level::Hostile), 3),
    setup(Shape::Schedule(Level::Rough), 3),
    setup(Shape::Schedule(Level::Hostile), 5),
    setup(Shape::Schedule(Level::Rough), 5),
];

/// Play seeds, every setup of the switch for each, until a checker fails a
/// run. Prints, and returns, the failure, the seed and the setup.
///
/// # Panics
/// If no checker fails a run within the budget of seeds, if the first rule
/// to fail one is not among the switch's rules, or if that run fails with
/// no mistake made too.
fn hunt(switch: &Switch<'_>) -> (u64, Setup, Failure) {
    let mistake = mistakes::switch(switch.number)
        .expect("the tests are built with every switch")
        .mistake;
    let _on = Switches::of(&[switch.number])
        .expect("the tests are built with every switch")
        .make();
    let mut stopped = Vec::new();
    for seed in 0..budget() {
        for &setup in switch.setups {
            match play(seed, setup) {
                Outcome::Held => {}
                Outcome::Stopped(message) => stopped.push((seed, setup, message)),
                Outcome::Caught(failure) => {
                    println!(
                        "switch {} ({}): caught by the rule \"{}\" at seed {seed}, {setup}: {}",
                        switch.number, mistake, failure.rule, failure.detail
                    );
                    if let Some((seed, setup, message)) = stopped.first() {
                        println!(
                            "  before that, {} runs were stopped by an assertion in the code, \
                             the first at seed {seed}, {setup}: {message}",
                            stopped.len()
                        );
                    }
                    assert!(
                        switch.rules.contains(&failure.rule),
                        "switch {} ({}) was caught by the rule \"{}\", not one of {:?}",
                        switch.number,
                        mistake,
                        failure.rule,
                        switch.rules
                    );
                    let control = {
                        let _off = Switches::of(&[]).expect("no switch").make();
                        play(seed, setup)
                    };
                    assert!(
                        matches!(control, Outcome::Held),
                        "switch {} ({}): seed {seed}, {setup} fails with no mistake made \
                         too, so the catch does not show the mistake: {control:?}",
                        switch.number,
                        mistake
                    );
                    return (seed, setup, failure);
                }
            }
        }
    }
    panic!(
        "switch {} ({}) was never caught in {} seeds; {} runs were stopped by an assertion, \
         the first: {:?}",
        switch.number,
        mistake,
        budget(),
        stopped.len(),
        stopped.first()
    );
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn every_kind_of_run_passes_with_no_mistake_made() {
    let steered = [
        setup(Shape::CutOffLeaders, 3),
        setup(Shape::CutOffLeaders, 5),
        setup(Shape::StrandFollower, 5),
        setup(Shape::DeafDriver, 1),
        setup(Shape::DeafDriver, 3),
    ];
    for seed in 0..control_seeds() {
        for &setup in steered.iter().chain(SCHEDULES) {
            let outcome = play(seed, setup);
            assert!(
                matches!(outcome, Outcome::Held),
                "seed {seed}, {setup}: {outcome:?}"
            );
        }
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_leader_that_sends_one_entry_at_a_time_breaks_no_rule() {
    // The companion of switches 4 and 6 is not a mistake on its own.
    let _one = raft_mistakes::make(&[RaftMistake::SendOneEntryAtATime]);
    let setups = [
        setup(Shape::Schedule(Level::Hostile), 3),
        setup(Shape::CutOffLeaders, 3),
    ];
    for seed in 0..control_seeds() {
        for setup in setups {
            let outcome = play(seed, setup);
            assert!(
                matches!(outcome, Outcome::Held),
                "seed {seed}, {setup}: {outcome:?}"
            );
        }
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn switch_1_vote_without_comparing_logs() {
    hunt(&Switch {
        number: 1,
        setups: SCHEDULES,
        rules: COMMITTED,
    });
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn switch_2_forget_the_vote_on_restart() {
    hunt(&Switch {
        number: 2,
        setups: SCHEDULES,
        rules: &[OneVotePerTerm::RULE, OneLeaderPerTerm::RULE],
    });
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn switch_3_forget_the_term_on_restart() {
    hunt(&Switch {
        number: 3,
        setups: SCHEDULES,
        rules: &[TermsOnlyRise::RULE],
    });
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn switch_4_commit_an_earlier_term_by_counting() {
    hunt(&Switch {
        number: 4,
        setups: &[setup(Shape::CutOffLeaders, 3)],
        rules: COMMITTED,
    });
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn switch_5_cut_the_log_after_every_append() {
    hunt(&Switch {
        number: 5,
        setups: SCHEDULES,
        rules: COMMITTED,
    });
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn switch_6_commit_whatever_the_leader_says() {
    hunt(&Switch {
        number: 6,
        setups: &[
            setup(Shape::CutOffLeaders, 3),
            setup(Shape::Schedule(Level::Hostile), 3),
        ],
        rules: &[
            SameEntryAtEachPosition::RULE,
            CommitOnlyRises::RULE,
            ReplicasAgree::RULE,
        ],
    });
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn switch_7_count_a_repeated_vote_twice() {
    // In a group of three one vote besides the candidate's own is already
    // a majority, so counting it twice changes nothing: five are needed.
    hunt(&Switch {
        number: 7,
        setups: &[
            setup(Shape::Schedule(Level::Hostile), 5),
            setup(Shape::Schedule(Level::Rough), 5),
        ],
        rules: &[OneLeaderPerTerm::RULE],
    });
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn switch_8_let_a_stale_reply_count() {
    // Only a group of five or more can strand a follower with entries the
    // leader no longer has while a majority goes on without both.
    //
    // Only the liveness effect is shown: the leader, misled by the late
    // reply about what the follower holds, never brings it up to date, and
    // only CH12 (progress) sees that. A stale acceptance could also have
    // the leader count the follower towards a majority for entries it does
    // not hold, which a rule on committed entries would catch, so those
    // are accepted too; no run seen so far does that.
    hunt(&Switch {
        number: 8,
        setups: &[setup(Shape::StrandFollower, 5)],
        rules: &[
            Progress::RULE,
            LeadersAreComplete::RULE,
            CommitOnlyRises::RULE,
            SameEntryAtEachPosition::RULE,
        ],
    });
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn switch_9_skip_the_duplicate_table() {
    hunt(&Switch {
        number: 9,
        setups: SCHEDULES,
        rules: &[ExactlyOnce::RULE],
    });
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn switch_10_give_a_resend_a_new_seq() {
    // Wherever a renumbered request is not taken (lost, or sent on to a
    // replica that does not lead), the next one taken skips a number, and
    // the replica's own check (H10) refuses it loudly before any checker
    // can look. A lone replica that cannot be heard for a while takes
    // every resend, so it applies each request again under a new number.
    //
    // Only the end-to-end effect is shown: each copy carries its own
    // number, so CH10 (exactly once) sees nothing wrong, and only CH11
    // (same answer as one airport) sees the extra changes.
    hunt(&Switch {
        number: 10,
        setups: &[setup(Shape::DeafDriver, 1)],
        rules: &[SameAnswer::RULE],
    });
}
