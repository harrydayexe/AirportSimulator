//! The airport state machine: given the current situation and one command,
//! it produces the new situation and some outputs. It does nothing else.
//!
//! # How slots are handed out
//!
//! Waiting flights sit in one queue, ordered by emergency level, then by the
//! time they asked for, then by the order their requests arrived. An arrival
//! is committed to a landing when it starts its final approach; a departure
//! when it starts its take-off roll. Nothing else is promised in advance.
//!
//! Each time something may be decided, the queue is walked from the front
//! and a plan is built for every runway: the movements already made, the
//! landings already on approach, and then the slot each walked flight would
//! take. A flight takes the earliest moment on any runway that keeps it far
//! enough behind every slot already planned, or far enough ahead of it not
//! to delay it. Flights further forward in the queue are never delayed by
//! those behind them. If a landing's approach should start now, it is
//! committed; if a take-off's moment has come, it is performed. Otherwise the
//! walk notes when it should look again.
//!
//! `AdvanceTime` steps from one such moment to the next, so the same
//! commands at the same times give the same outputs however often the clock
//! ticks. A closure, wind change, ground stop or emergency can arrive at any
//! point: it may make a plane on approach go around, and the next walk of the
//! queue decides again.

mod ground;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

use serde::{Deserialize, Serialize};

use crate::Ms;
use crate::command::{
    Command, DivertReason, Emergency, GoAroundReason, Onward, Output, Reason, RejectReason,
    RunwayMode, RunwayUse, StopScope, Surface, Visibility,
};
use crate::config::MAX_RUNWAYS;
use crate::config::{AirportConfig, ConfigError, RunwayConfig};
use crate::data::{
    AIRCRAFT_TYPES, END_CHANGE_TAILWIND_KT, GO_AROUND_MS, LOW_VISIBILITY_SEPARATION_NM,
    MAX_APPROACH_TAILWIND_KT, MAX_ARRIVAL_HOLD_MS, MAX_CLOSURE_MS, MAX_FILING_AHEAD_MS,
    MAX_TIME_MS, MIN_OCCUPANCY_MS, MIN_RADAR_SEPARATION_NM, TAKE_OFF_AHEAD_OF_LANDING_NM,
    WET_EXTRA_OCCUPANCY_MS, WET_LENGTH_PERCENT, aircraft, aircraft_index, arrival_occupancy_ms,
    departure_occupancy_ms, departure_separation_ms, slowing_ms,
};
use crate::fingerprint::fingerprint;
use crate::layout::{self, Relation, exit_m};
use crate::separation::{approach_gap_ms, gap_ms};
use crate::wind::{Wind, angle_between, components};

/// Whether a flight is landing or taking off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Landing.
    Arrival,
    /// Taking off.
    Departure,
}

const PRIORITY_MAYDAY: u8 = 0;
const PRIORITY_PAN_PAN: u8 = 1;
const PRIORITY_NORMAL: u8 = 2;

// D6: `divert_overdue` relies on normal sorting last, and the "upgrade only"
// rule for emergencies on the derived order of `Emergency`.
const _: () = assert!(PRIORITY_MAYDAY < PRIORITY_PAN_PAN && PRIORITY_PAN_PAN < PRIORITY_NORMAL);
const _: () = assert!((Emergency::PanPan as u8) < (Emergency::Mayday as u8));

/// A position in [`AIRCRAFT_TYPES`] as saved state holds it.
fn index_of(i: usize) -> u16 {
    assert!(i < AIRCRAFT_TYPES.len(), "index_of: {i} is not a type");
    u16::try_from(i).expect("D2: the type table fits a u16")
}

/// The least a landing on `runway` touches down in from an end, which gives
/// it the longest roll.
fn nearest_touchdown_m(runway: &RunwayConfig) -> u32 {
    let metres = runway.displaced_m.0.min(runway.displaced_m.1);
    assert!(
        metres <= runway.length_m / 2,
        "nearest_touchdown_m: {metres} m in on {}",
        runway.name()
    );
    metres
}

/// The `high` or low end of the runway at position `r`.
fn runway_end(r: usize, high_end: bool) -> RunwayEnd {
    assert!(r < MAX_RUNWAYS, "runway_end: runway {r}");
    RunwayEnd {
        runway: u8::try_from(r).expect("A1: a runway position fits a u8"),
        high_end,
    }
}

fn priority(emergency: Option<Emergency>) -> u8 {
    match emergency {
        Some(Emergency::Mayday) => PRIORITY_MAYDAY,
        Some(Emergency::PanPan) => PRIORITY_PAN_PAN,
        None => PRIORITY_NORMAL,
    }
}

/// Position of a flight in the queue. Lower sorts first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct QueueKey {
    priority: u8,
    asked_ms: Ms,
    seq: u64,
}

/// One end of the runway at this position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RunwayEnd {
    runway: u8,
    high_end: bool,
}

/// Which runways a flight may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Route {
    /// Any runway that can take it: every flight at an airport without
    /// gates, and every arrival.
    Any,
    /// Only this runway, from this end: a departure that has pushed back.
    Runway(RunwayEnd),
    /// None until a runway comes into use: a departure whose runway went
    /// out of use with no other to go to, waiting at `at`, the end it was
    /// heading for.
    Waiting { at: RunwayEnd },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Flight {
    id: String,
    kind: Kind,
    /// Position in the aircraft type table.
    aircraft: u16,
    /// The clock when the request arrived.
    filed_ms: Ms,
    /// The time it asked for, or the time it asked if that was later. Orders
    /// the queue and starts the delay and the hold limit. Never changes.
    asked_ms: Ms,
    /// The flight cannot move before this. Starts equal to `asked_ms`.
    ready_ms: Ms,
    /// Its tie-breaker in the queue. Changes only when an emergency is
    /// declared.
    seq: u64,
    emergency: Option<Emergency>,
    /// How long it will stand on the runway once it has landed, after a
    /// mayday.
    stops_ms: Ms,
    route: Route,
    /// When its delay starts: `asked_ms`, except for an onward departure,
    /// whose delay starts when it would have reached the runway had it
    /// pushed back at the time it asked for.
    due_ms: Ms,
    /// The flight this arrival leaves as after its turnaround, if any.
    onward: Option<ground::Turnaround>,
    /// How long past `asked_ms` an arrival can hold before it diverts: its
    /// own fuel, or the airport's limit. `None` for departures.
    hold_ms: Option<Ms>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FlightStatus {
    /// An onward departure whose aircraft has not yet reached its gate.
    Linked,
    /// A departure at its stand, not yet pushed back.
    AtStand,
    Queued(QueueKey),
    /// On final approach to the runway at this position.
    Approach(u8),
    Landed,
    Departed,
    Diverted,
    /// An onward departure whose arrival diverted.
    Cancelled,
}

/// The last movement of one kind on a runway.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Last {
    at_ms: Ms,
    aircraft: u16,
    /// How far in from the end of the runway a landing touched down.
    touchdown_m: u32,
    /// A landing on a wet runway, which kept it for longer.
    wet: bool,
    /// How long a landing stood on the runway.
    stops_ms: Ms,
}

impl Last {
    /// The same movement, of `kind`, as a slot nothing can displace. Its
    /// inspection, if it had one, is kept by the runway.
    fn slot(self, kind: Kind) -> Slot {
        assert!(
            (!self.wet && self.stops_ms == 0) || kind == Kind::Arrival,
            "Last::slot: a take-off kept for longer by a wet runway or a stop"
        );
        Slot {
            at_ms: self.at_ms,
            kind,
            aircraft: self.aircraft,
            touchdown_m: self.touchdown_m,
            inspected: false,
            breakable: false,
            wet: self.wet,
            stops_ms: self.stops_ms,
        }
    }
}

/// A plane that stands on its runway after a mayday landing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Standing {
    flight: String,
    /// The runway direction it landed in.
    end: String,
    from_ms: Ms,
    until_ms: Ms,
}

/// A landing the airport has committed to: the flight is on final approach.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Approach {
    flight: Flight,
    lands_ms: Ms,
    /// Landing on the `high` end rather than the `low` end.
    high_end: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RunwayState {
    /// Each closure in force and when it ends.
    closures: BTreeMap<Reason, Ms>,
    /// Part of the set of runways currently in use.
    active: bool,
    /// Operating from the `high` end rather than the `low` end.
    high_end: bool,
    /// Whether a runway plan gave it that end, so that it turns round for
    /// the wind alone and follows no other runway.
    planned: bool,
    /// No movement before this: end of the inspection after a mayday.
    inspection_until_ms: Ms,
    /// The last plane to stand on it, which may have moved off since.
    standing: Option<Standing>,
    last_arrival: Option<Last>,
    last_departure: Option<Last>,
    /// Landings committed to this runway, in time order.
    approaches: Vec<Approach>,
    /// What ordinary flights may use it for.
    mode: RunwayMode,
}

/// Running totals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Stats {
    /// Flights that joined the queue.
    pub accepted: u64,
    /// Arrivals that landed.
    pub landed: u64,
    /// Departures that took off.
    pub departed: u64,
    /// Arrivals that diverted.
    pub diverted: u64,
    /// Onward departures cancelled because their arrival diverted.
    #[serde(default)]
    pub cancelled: u64,
    /// Commands refused.
    pub rejected: u64,
    /// Sum of the delays of every flight that landed.
    pub arrival_delay_ms: Ms,
    /// Sum of the delays of every flight that departed.
    pub departure_delay_ms: Ms,
}

/// One movement in the plan `schedule` builds for a runway: made,
/// committed, or only proposed for a flight walked earlier.
#[derive(Clone, Copy, Debug)]
struct Slot {
    at_ms: Ms,
    kind: Kind,
    aircraft: u16,
    /// How far in from the end of the runway a landing touches down.
    touchdown_m: u32,
    /// A mayday landing not yet made, so an inspection follows it.
    inspected: bool,
    /// An ordinary landing on approach, which an emergency may displace.
    breakable: bool,
    /// A landing on a wet runway, which keeps it for longer.
    wet: bool,
    /// How long a landing stands on the runway after a mayday.
    stops_ms: Ms,
}

/// What one `apply` is compared against (A11, A13).
#[cfg(any(debug_assertions, feature = "paranoid"))]
struct Before {
    now_ms: Ms,
    next_seq: u64,
    stats: Stats,
    inspection_until_ms: Vec<Ms>,
}

/// One airport. See the module documentation.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Airport {
    config: AirportConfig,
    /// How each pair of runways affects each other, `a * count + b`.
    relations: Vec<Relation>,
    /// The longest final approach of any aircraft type.
    longest_approach_ms: Ms,
    /// The longest gap any movement can need behind another.
    longest_gap_ms: Ms,
    now_ms: Ms,
    wind: Wind,
    visibility: Visibility,
    surface: Surface,
    /// Each ground stop in force and the movements it halts.
    ground_stops: BTreeMap<Reason, StopScope>,
    runways: Vec<RunwayState>,
    queue: BTreeMap<QueueKey, Flight>,
    /// Every flight ever accepted, so an identifier is never used twice.
    flights: BTreeMap<String, FlightStatus>,
    next_seq: u64,
    stats: Stats,
    /// Gates and taxiing, if the configuration has them.
    ground: Option<ground::Ground>,
}

impl Airport {
    /// A new airport at time zero: calm wind, every runway open, no traffic.
    ///
    /// # Errors
    /// Returns the first problem found with the configuration.
    ///
    /// # Panics
    /// Only on a bug in the airport: a configuration that passes validation
    /// always builds.
    pub fn new(config: AirportConfig) -> Result<Self, ConfigError> {
        let crossing = config.validate()?;
        let relations = layout::relations(&config.runways, &crossing);
        let runways = config
            .runways
            .iter()
            .map(|runway| RunwayState {
                closures: BTreeMap::new(),
                active: false,
                high_end: false,
                planned: false,
                inspection_until_ms: 0,
                standing: None,
                last_arrival: None,
                last_departure: None,
                approaches: Vec::new(),
                mode: runway.mode,
            })
            .collect();
        let mut airport = Self {
            config,
            relations,
            longest_approach_ms: 0,
            longest_gap_ms: 0,
            now_ms: 0,
            wind: Wind::default(),
            visibility: Visibility::Good,
            surface: Surface::Dry,
            ground_stops: BTreeMap::new(),
            runways,
            queue: BTreeMap::new(),
            flights: BTreeMap::new(),
            next_seq: 0,
            stats: Stats::default(),
            ground: None,
        };
        airport.ground = airport
            .config
            .ground
            .as_ref()
            .map(|g| ground::Ground::new(g.terminals.iter().map(|t| t.gates)));
        airport.longest_approach_ms = (0..AIRCRAFT_TYPES.len())
            .map(|i| airport.approach_ms(index_of(i)))
            .max()
            .unwrap_or(0);
        airport.longest_gap_ms = airport.longest_gap();
        assert!(
            (1..=MAX_RUNWAYS).contains(&airport.runways.len())
                && airport.runways.len() == airport.config.runways.len(),
            "A1: runway tables disagree"
        );
        assert_eq!(
            airport.relations.len(),
            airport.runways.len() * airport.runways.len(),
            "A1: relations"
        );
        airport.reconfigure(&mut Vec::new());
        assert!(
            airport.longest_gap_ms >= MIN_OCCUPANCY_MS,
            "new: longest gap of {} ms",
            airport.longest_gap_ms
        );
        Ok(airport)
    }

    /// How long aircraft type `index` takes to fly the final approach.
    fn approach_ms(&self, index: u16) -> Ms {
        assert!(
            usize::from(index) < AIRCRAFT_TYPES.len(),
            "approach_ms: type {index}"
        );
        gap_ms(
            self.config.final_approach_nm,
            aircraft(index).approach_speed_kt,
        )
        .expect("D1: every approach speed is above zero")
    }

    /// The longest gap any slot can need behind another, on its own runway
    /// or any other, inspections and landings made on a wet runway
    /// included, for the visibility now.
    fn longest_gap(&self) -> Ms {
        let count = self.runways.len();
        assert!(
            (1..=MAX_RUNWAYS).contains(&count) && self.relations.len() == count * count,
            "longest_gap: {count} runways"
        );
        let mut longest = 0;
        for (r, c) in (0..count).flat_map(|r| (0..count).map(move |c| (r, c))) {
            for lead in 0..AIRCRAFT_TYPES.len() {
                for follow in 0..AIRCRAFT_TYPES.len() {
                    for (kind, wet) in [
                        (Kind::Arrival, false),
                        (Kind::Arrival, true),
                        (Kind::Departure, false),
                    ] {
                        for next in [Kind::Arrival, Kind::Departure] {
                            let slot = Slot {
                                at_ms: 0,
                                kind,
                                aircraft: index_of(lead),
                                touchdown_m: nearest_touchdown_m(&self.config.runways[r]),
                                inspected: kind == Kind::Arrival,
                                breakable: false,
                                wet,
                                stops_ms: if kind == Kind::Arrival {
                                    self.config.max_mayday_stop_ms
                                } else {
                                    0
                                },
                            };
                            let gap = self.pair_gap(r, &slot, c, next, index_of(follow));
                            longest = longest.max(gap);
                        }
                    }
                }
            }
        }
        assert!(longest >= MIN_OCCUPANCY_MS, "longest gap of {longest} ms");
        longest
    }

    /// The configuration the airport was built from.
    #[must_use]
    pub fn config(&self) -> &AirportConfig {
        &self.config
    }

    /// The current simulated time.
    #[must_use]
    pub fn now_ms(&self) -> Ms {
        self.now_ms
    }

    /// Running totals since time zero.
    #[must_use]
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Number of flights waiting for a slot.
    #[must_use]
    pub fn queue_len(&self) -> usize {
        self.queue.len()
    }

    /// Number of planes on final approach.
    #[must_use]
    pub fn approach_count(&self) -> usize {
        self.runways.iter().map(|r| r.approaches.len()).sum()
    }

    /// The runway directions currently in use, e.g. `["27R", "27L"]`.
    #[must_use]
    pub fn active_runways(&self) -> Vec<String> {
        (0..self.runways.len())
            .filter(|r| self.runways[*r].active)
            .map(|r| self.end_name(r).to_owned())
            .collect()
    }

    /// A short hash of the entire state. Two airports given the same
    /// commands always have the same fingerprint.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        fingerprint(self)
    }

    /// Applies one command and returns what the airport decided.
    ///
    /// # Panics
    /// Only on a bug in the airport: every command, whatever its values, is
    /// either applied or rejected. Debug builds (and the `paranoid` feature)
    /// also run [`Airport::check_invariants`] after every command.
    pub fn apply(&mut self, command: &Command) -> Vec<Output> {
        assert!(self.now_ms <= MAX_TIME_MS, "A12: clock past the cap");
        #[cfg(any(debug_assertions, feature = "paranoid"))]
        let before = Before {
            now_ms: self.now_ms,
            next_seq: self.next_seq,
            stats: self.stats,
            inspection_until_ms: self.runways.iter().map(|r| r.inspection_until_ms).collect(),
        };
        let out = self.apply_inner(command);
        assert!(self.now_ms <= MAX_TIME_MS, "A12: clock past the cap");
        #[cfg(any(debug_assertions, feature = "paranoid"))]
        {
            // A tick that decided nothing changed only the clock, so only the
            // rules that depend on the time need checking. Scanning everything
            // after every tick made the random-command tests ten times slower.
            if out.is_empty() && matches!(command, Command::AdvanceTime { .. }) {
                self.check_clock_rules();
            } else {
                self.check_invariants();
            }
            self.check_apply(&before, command, &out);
        }
        out
    }

    fn apply_inner(&mut self, command: &Command) -> Vec<Output> {
        assert_eq!(
            self.stats.accepted,
            self.flights.len() as u64,
            "A4: accepted before a command"
        );
        let mut out = Vec::new();
        match command {
            Command::AdvanceTime { now_ms } => self.advance_time(*now_ms, &mut out),
            Command::RequestLanding {
                flight,
                aircraft,
                earliest_ms,
                onward,
                hold_ms,
            } => self.request(
                flight,
                aircraft,
                *earliest_ms,
                (Kind::Arrival, onward.as_ref(), *hold_ms),
                &mut out,
            ),
            Command::RequestDeparture {
                flight,
                aircraft,
                earliest_ms,
            } => self.request(
                flight,
                aircraft,
                *earliest_ms,
                (Kind::Departure, None, None),
                &mut out,
            ),
            Command::DeclareEmergency {
                flight,
                kind,
                stops_ms,
            } => self.declare_emergency(flight, (*kind, *stops_ms), &mut out),
            Command::CloseRunway {
                runway,
                reason,
                reopens_ms,
            } => self.close_runway(runway, *reason, *reopens_ms, &mut out),
            Command::OpenRunway { runway, reason } => self.open_runway(runway, *reason, &mut out),
            Command::SetWind {
                direction_deg,
                speed_kt,
                gust_kt,
            } => self.set_wind(
                Wind {
                    direction_deg: *direction_deg,
                    speed_kt: *speed_kt,
                    gust_kt: *gust_kt,
                },
                &mut out,
            ),
            Command::GroundStop { reason, scope } => self.ground_stop(*reason, *scope, &mut out),
            Command::LiftGroundStop { reason } => self.lift_ground_stop(*reason, &mut out),
            Command::SetGates { terminal, gates } => self.set_gates(terminal, *gates, &mut out),
            Command::SetRunwayMode { runway, mode } => self.set_mode(runway, *mode, &mut out),
            Command::SetConditions {
                visibility,
                surface,
            } => self.set_conditions(*visibility, *surface, &mut out),
            Command::UseRunways { plan } => self.use_runways(plan, &mut out),
        }
        assert_eq!(
            self.stats.accepted,
            self.flights.len() as u64,
            "A4: accepted after a command"
        );
        out
    }

    /// Whether a ground stop in force halts ordinary landings.
    fn arrivals_stopped(&self) -> bool {
        let stopped = self.ground_stops.values().any(|s| s.stops_arrivals());
        assert!(
            !stopped || !self.ground_stops.is_empty(),
            "arrivals_stopped: stopped with no stop in force"
        );
        stopped
    }

    /// Whether a ground stop in force halts take-offs and pushbacks.
    fn departures_stopped(&self) -> bool {
        let stopped = self.ground_stops.values().any(|s| s.stops_departures());
        assert!(
            !stopped || !self.ground_stops.is_empty(),
            "departures_stopped: stopped with no stop in force"
        );
        stopped
    }

    /// Whether a ground stop in force holds `flight` where it is: an
    /// ordinary arrival while arrivals are stopped, or any departure while
    /// departures are. An emergency may land during any stop.
    fn stopped(&self, flight: &Flight) -> bool {
        let stopped = match flight.kind {
            Kind::Arrival => flight.emergency.is_none() && self.arrivals_stopped(),
            Kind::Departure => self.departures_stopped(),
        };
        assert!(
            !stopped || !self.ground_stops.is_empty(),
            "stopped: {} held with no stop in force",
            flight.id
        );
        stopped
    }

    /// Starts a ground stop for `reason`, or changes its scope. Ordinary
    /// approaches are broken off if arrivals are now stopped.
    fn ground_stop(&mut self, reason: Reason, scope: StopScope, out: &mut Vec<Output>) {
        if self.ground_stops.insert(reason, scope) == Some(scope) {
            return;
        }
        out.push(Output::GroundStopStarted {
            at_ms: self.now_ms,
            reason,
            scope,
        });
        if self.arrivals_stopped() {
            for r in 0..self.runways.len() {
                self.abandon_ordinary_approaches(r, GoAroundReason::Stopped, out);
            }
        }
        self.push_back_due(out);
        // A49
        assert!(
            !self.arrivals_stopped()
                || self
                    .runways
                    .iter()
                    .flat_map(|r| &r.approaches)
                    .all(|a| a.flight.emergency.is_some()),
            "ground_stop: an ordinary approach carries on while arrivals are stopped"
        );
        assert_eq!(self.ground_stops.get(&reason), Some(&scope), "ground_stop");
    }

    /// Lifts the ground stop for `reason`; departures due to push back go.
    fn lift_ground_stop(&mut self, reason: Reason, out: &mut Vec<Output>) {
        if self.ground_stops.remove(&reason).is_none() {
            return;
        }
        let clear = self.ground_stops.is_empty();
        out.push(Output::GroundStopLifted {
            at_ms: self.now_ms,
            reason,
            clear,
        });
        self.push_back_due(out);
        assert!(
            !self.ground_stops.contains_key(&reason),
            "lift_ground_stop: {reason:?} still in force"
        );
    }

    fn reject(&mut self, subject: &str, reason: RejectReason, out: &mut Vec<Output>) {
        let (len, rejected) = (out.len(), self.stats.rejected);
        self.stats.rejected += 1;
        out.push(Output::Rejected {
            subject: subject.to_owned(),
            at_ms: self.now_ms,
            reason,
        });
        // A14
        assert_eq!(out.len(), len + 1, "reject: not exactly one output");
        assert_eq!(self.stats.rejected, rejected + 1, "reject: counter");
    }

    fn advance_time(&mut self, now_ms: Ms, out: &mut Vec<Output>) {
        if now_ms > MAX_TIME_MS {
            return self.reject("clock", RejectReason::InvalidTime, out);
        }
        if now_ms < self.now_ms {
            return;
        }
        let start_ms = self.now_ms;
        loop {
            self.land_due(out);
            self.reopen_due(out);
            self.ground_step(out);
            self.divert_stranded(out);
            let scheduled = self.schedule(out);
            if self.ground.is_some() {
                self.land_due(out);
            }
            let next = [
                scheduled,
                self.next_reopening(),
                self.next_stranded(),
                self.next_ground_event(),
            ]
            .into_iter()
            .flatten()
            .min();
            // A42
            assert!(
                self.next_reopening().is_none_or(|t| t > self.now_ms),
                "advance_time: a closure is overdue"
            );
            self.divert_overdue(out);
            match next {
                Some(next) if next <= now_ms => {
                    // A24: each step moves the clock on.
                    assert!(next > self.now_ms, "advance_time: stepped to {next} ms");
                    self.now_ms = next;
                }
                _ => break,
            }
        }
        // A11
        assert!(self.now_ms >= start_ms, "advance_time: clock went back");
        self.now_ms = now_ms;
        self.land_due(out);
        self.divert_overdue(out);
        assert!(
            self.runways
                .iter()
                .all(|r| r.approaches.first().is_none_or(|a| a.lands_ms > now_ms)),
            "A38: advance_time left a landing due"
        );
    }

    /// Performs every committed landing due by now, in time order.
    fn land_due(&mut self, out: &mut Vec<Output>) {
        loop {
            let due = (0..self.runways.len())
                .filter_map(|r| {
                    let first = self.runways[r].approaches.first()?;
                    (first.lands_ms <= self.now_ms).then_some((first.lands_ms, r))
                })
                .min();
            let Some((_, r)) = due else { break };
            let approach = self.runways[r].approaches.remove(0);
            assert!(
                approach.lands_ms <= self.now_ms && approach.lands_ms >= approach.flight.ready_ms,
                "land_due: {} landing out of turn",
                approach.flight.id
            );
            self.perform(
                &approach.flight,
                r,
                approach.high_end,
                approach.lands_ms,
                out,
            );
        }
    }

    fn request(
        &mut self,
        id: &str,
        aircraft_code: &str,
        earliest_ms: Ms,
        (kind, onward, hold_ms): (Kind, Option<&Onward>, Option<Ms>),
        out: &mut Vec<Output>,
    ) {
        if self.flights.contains_key(id) {
            return self.reject(id, RejectReason::DuplicateFlight, out);
        }
        if earliest_ms > self.now_ms + MAX_FILING_AHEAD_MS
            || hold_ms.is_some_and(|hold| hold > MAX_ARRIVAL_HOLD_MS)
        {
            return self.reject(id, RejectReason::InvalidTime, out);
        }
        let Some(index) = aircraft_index(aircraft_code) else {
            return self.reject(id, RejectReason::UnknownAircraft, out);
        };
        if !self.could_ever_use_a_runway(index, kind) {
            return self.reject(id, RejectReason::NoSuitableRunway, out);
        }
        if let Some(onward) = onward
            && let Some((subject, reason)) = self.refuse_onward(id, onward, index)
        {
            return self.reject(subject, reason, out);
        }
        let asked_ms = earliest_ms.max(self.now_ms);
        assert!(
            asked_ms >= self.now_ms && asked_ms <= self.now_ms + MAX_FILING_AHEAD_MS,
            "request: {id} asks for {asked_ms} ms"
        );
        assert!(
            usize::from(index) < AIRCRAFT_TYPES.len(),
            "request: type {index}"
        );
        let mut flight = Flight {
            id: id.to_owned(),
            kind,
            aircraft: index,
            filed_ms: self.now_ms,
            asked_ms,
            ready_ms: asked_ms,
            seq: 0,
            emergency: None,
            stops_ms: 0,
            route: Route::Any,
            due_ms: asked_ms,
            onward: onward.map(|o| ground::Turnaround {
                flight: o.flight.clone(),
                earliest_ms: o.earliest_ms,
                aircraft: index,
            }),
            hold_ms: match kind {
                Kind::Arrival => hold_ms.or(self.config.max_arrival_hold_ms),
                Kind::Departure => None,
            },
        };
        assert!(
            flight
                .hold_ms
                .is_none_or(|hold| hold <= MAX_ARRIVAL_HOLD_MS),
            "request: {id} holds for too long"
        );
        let added = 1 + u64::from(onward.is_some());
        let sizes = (self.flights.len() as u64, self.stats.accepted);
        if kind == Kind::Departure && self.ground.is_some() {
            flight.seq = self.next_seq;
            self.next_seq += 1;
            self.wait_at_stand(flight, asked_ms);
        } else {
            self.enqueue(flight);
        }
        self.stats.accepted += 1;
        out.push(Output::Accepted {
            flight: id.to_owned(),
            at_ms: self.now_ms,
        });
        if let Some(onward) = onward {
            let previous = self
                .flights
                .insert(onward.flight.clone(), FlightStatus::Linked);
            assert!(previous.is_none(), "request: {} reused", onward.flight);
            self.stats.accepted += 1;
            out.push(Output::Accepted {
                flight: onward.flight.clone(),
                at_ms: self.now_ms,
            });
        }
        // A15
        assert_eq!(
            (self.flights.len() as u64, self.stats.accepted),
            (sizes.0 + added, sizes.1 + added),
            "request: {id} not added exactly once"
        );
        assert!(
            self.queue.len() as u64 <= self.stats.accepted,
            "request: more queued than accepted"
        );
        self.push_back_due(out);
        self.divert_stranded(out);
    }

    /// Why arrival `id` of type `index` can't leave as `onward`, if it
    /// can't, and which of the two flights is to blame.
    fn refuse_onward<'a>(
        &self,
        id: &'a str,
        onward: &'a Onward,
        index: u16,
    ) -> Option<(&'a str, RejectReason)> {
        assert!(
            !self.flights.contains_key(id),
            "refuse_onward: {id} is already here"
        );
        let subject = onward.flight.as_str();
        if self.ground.is_none() {
            Some((id, RejectReason::NoGates))
        } else if subject == id || self.flights.contains_key(subject) {
            Some((subject, RejectReason::DuplicateFlight))
        } else if onward.earliest_ms > self.now_ms + MAX_FILING_AHEAD_MS {
            Some((subject, RejectReason::InvalidTime))
        } else if !self.could_ever_use_a_runway(index, Kind::Departure) {
            Some((subject, RejectReason::NoSuitableRunway))
        } else {
            None
        }
    }

    fn enqueue(&mut self, mut flight: Flight) {
        assert!(
            flight.asked_ms <= flight.ready_ms,
            "enqueue: {} ready before it asked",
            flight.id
        );
        flight.seq = self.next_seq;
        self.next_seq += 1;
        self.requeue(flight);
        assert!(self.queue.len() <= self.flights.len(), "A2: enqueue");
    }

    /// Puts `flight` in the queue under its own `asked_ms` and `seq`.
    fn requeue(&mut self, flight: Flight) {
        // A3
        assert!(
            flight.filed_ms <= flight.asked_ms && flight.asked_ms <= flight.ready_ms,
            "requeue: {} filed, asked and ready out of order",
            flight.id
        );
        assert!(
            flight.seq < self.next_seq,
            "requeue: {} has a future seq",
            flight.id
        );
        let key = QueueKey {
            priority: priority(flight.emergency),
            asked_ms: flight.asked_ms,
            seq: flight.seq,
        };
        self.flights
            .insert(flight.id.clone(), FlightStatus::Queued(key));
        // A16: a key collision would silently drop a flight.
        let id = flight.id.clone();
        assert!(
            self.queue.insert(key, flight).is_none(),
            "enqueue: {id} collided with {key:?}"
        );
    }

    /// Flight `id` declares an emergency of a kind and, for a mayday, how
    /// long it will stand on the runway if it lands.
    fn declare_emergency(
        &mut self,
        id: &str,
        (kind, stops_ms): (Emergency, Ms),
        out: &mut Vec<Output>,
    ) {
        let next_seq = self.next_seq;
        let allowed = match kind {
            Emergency::Mayday => self.config.max_mayday_stop_ms,
            Emergency::PanPan => 0,
        };
        if stops_ms > allowed {
            return self.reject(id, RejectReason::InvalidTime, out);
        }
        assert!(self.queue.len() <= self.flights.len(), "A2: declare");
        match self.flights.get(id).copied() {
            Some(FlightStatus::Queued(key)) => self.declare_queued(id, key, (kind, stops_ms), out),
            Some(FlightStatus::Approach(r)) => {
                self.declare_on_approach(id, usize::from(r), (kind, stops_ms), out);
            }
            _ => self.reject(id, RejectReason::UnknownFlight, out),
        }
        assert!(self.next_seq >= next_seq, "A11: next_seq fell");
    }

    fn declare_queued(
        &mut self,
        id: &str,
        key: QueueKey,
        (kind, stops_ms): (Emergency, Ms),
        out: &mut Vec<Output>,
    ) {
        // A17: `flights` and `queue` always agree (A2).
        let queued = self.queue.len();
        let previous = self
            .queue
            .get(&key)
            .unwrap_or_else(|| panic!("declare_emergency: {id} listed as queued but not in queue"))
            .emergency;
        // A3
        assert_eq!(key.priority, priority(previous), "A3: {id} wrong priority");
        // An emergency can be upgraded but not downgraded. A repeat or a
        // downgrade changes nothing, not even the flight's place among its
        // peers: a command that says nothing leaves no trace.
        if previous.is_some_and(|current| kind <= current) {
            return;
        }
        let mut flight = self
            .queue
            .remove(&key)
            .expect("declare_emergency: key just read is missing");
        flight.emergency = Some(kind);
        flight.stops_ms = stops_ms;
        let route = flight.route;
        // A18
        assert!(
            flight.emergency > previous,
            "declare_emergency: {id} not upgraded"
        );
        self.enqueue(flight);
        assert_eq!(
            self.queue.len(),
            queued,
            "declare_emergency: queue size changed"
        );
        assert!(
            matches!(
                self.flights.get(id),
                Some(FlightStatus::Queued(new)) if new.priority < key.priority && new.seq > key.seq
            ),
            "declare_emergency: {id} did not move up the queue"
        );
        out.push(Output::EmergencyDeclared {
            flight: id.to_owned(),
            at_ms: self.now_ms,
            kind,
        });
        if matches!(route, Route::Waiting { .. }) {
            self.reroute(out);
            self.push_back_due(out);
        }
    }

    /// A flight on approach keeps its slot. A mayday may stand on the runway
    /// and is followed by an inspection, so any landing behind it that these
    /// would cover goes around.
    fn declare_on_approach(
        &mut self,
        id: &str,
        r: usize,
        (kind, stops_ms): (Emergency, Ms),
        out: &mut Vec<Output>,
    ) {
        assert!(r < self.runways.len(), "declare_on_approach: runway {r}");
        let i = self.runways[r]
            .approaches
            .iter()
            .position(|a| a.flight.id == id)
            .unwrap_or_else(|| panic!("declare_emergency: {id} listed on approach but not found"));
        let previous = self.runways[r].approaches[i].flight.emergency;
        if previous.is_some_and(|current| kind <= current) {
            return;
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        let approach = &mut self.runways[r].approaches[i];
        approach.flight.emergency = Some(kind);
        approach.flight.stops_ms = stops_ms;
        approach.flight.seq = seq;
        let leader = self.approach_slot(r, &self.runways[r].approaches[i]);
        // A38
        assert!(
            leader.at_ms > self.now_ms && !leader.breakable,
            "declare_on_approach: {id} lands at {} ms",
            leader.at_ms
        );
        out.push(Output::EmergencyDeclared {
            flight: id.to_owned(),
            at_ms: self.now_ms,
            kind,
        });
        if kind == Emergency::Mayday {
            let covered: Vec<(usize, String)> = (0..self.runways.len())
                .flat_map(|c| self.runways[c].approaches.iter().map(move |a| (c, a)))
                .filter(|(c, a)| {
                    a.lands_ms > leader.at_ms
                        && a.lands_ms
                            < leader.at_ms
                                + self.pair_gap(r, &leader, *c, Kind::Arrival, a.flight.aircraft)
                })
                .map(|(c, a)| (c, a.flight.id.clone()))
                .collect();
            for (c, flight) in covered {
                self.go_around(c, &flight, GoAroundReason::Inspection, out);
            }
        }
    }

    /// Changes what runway `name` is used for. Approaches under way carry
    /// on; departures taxiing to it that may no longer take off there
    /// choose again.
    fn set_mode(&mut self, name: &str, mode: RunwayMode, out: &mut Vec<Output>) {
        let Some(r) = self.config.runway_index(name) else {
            return self.reject(name, RejectReason::UnknownRunway, out);
        };
        if self.runways[r].mode == mode {
            return;
        }
        assert!(r < self.runways.len(), "set_mode: runway {r}");
        let approaches = self.runways[r].approaches.len();
        self.change_mode(r, mode, out);
        self.divert_stranded(out);
        self.reroute(out);
        self.push_back_due(out);
        // A46: no approach is broken by a change of mode.
        assert_eq!(
            self.runways[r].approaches.len(),
            approaches,
            "set_mode: an approach to {name} was broken"
        );
    }

    /// Runway `r` is used for `mode` from now on.
    fn change_mode(&mut self, r: usize, mode: RunwayMode, out: &mut Vec<Output>) {
        assert!(r < self.runways.len(), "change_mode: runway {r}");
        let before = std::mem::replace(&mut self.runways[r].mode, mode);
        if before != mode {
            out.push(Output::RunwayModeChanged {
                runway: self.config.runways[r].name(),
                at_ms: self.now_ms,
                mode,
            });
        }
    }

    /// Uses the runway ends in `plan` for the jobs it gives them, and puts
    /// every other runway on standby; with nothing in the plan, puts every
    /// runway back to landings and take-offs at whichever end the airport
    /// chooses. Approaches under way carry on where they can.
    fn use_runways(&mut self, plan: &[RunwayUse], out: &mut Vec<Output>) {
        let count = self.runways.len();
        let mut jobs: Vec<Option<(bool, RunwayMode)>> = vec![None; count];
        for RunwayUse { end, mode } in plan {
            let Some(r) = self
                .config
                .runways
                .iter()
                .position(|r| r.low == *end || r.high == *end)
            else {
                return self.reject(end, RejectReason::UnknownRunway, out);
            };
            let high_end = self.config.runways[r].high == *end;
            if jobs[r].replace((high_end, *mode)).is_some() {
                return self.reject(end, RejectReason::RunwayUsedTwice, out);
            }
        }
        assert!(
            jobs.iter().flatten().count() == plan.len() && plan.len() <= count,
            "use_runways: {} jobs for {count} runways",
            plan.len()
        );
        let unplanned = if plan.is_empty() {
            RunwayMode::Mixed
        } else {
            RunwayMode::Standby
        };
        let before = self.active_runways();
        for (r, job) in jobs.into_iter().enumerate() {
            self.change_mode(r, job.map_or(unplanned, |(_, mode)| mode), out);
            self.runways[r].planned = job.is_some();
            if let Some((high_end, _)) = job {
                self.runways[r].high_end = high_end;
            }
        }
        self.choose_ends(&before, out);
        self.push_back_due(out);
        assert!(
            self.runways
                .iter()
                .all(|r| r.planned || r.mode == unplanned),
            "A54: a runway outside the plan is not {unplanned:?}"
        );
    }

    fn close_runway(&mut self, name: &str, reason: Reason, reopens_ms: Ms, out: &mut Vec<Output>) {
        let Some(r) = self.config.runway_index(name) else {
            return self.reject(name, RejectReason::UnknownRunway, out);
        };
        if reopens_ms <= self.now_ms || reopens_ms > self.now_ms + MAX_CLOSURE_MS {
            return self.reject(name, RejectReason::InvalidTime, out);
        }
        assert!(r < self.runways.len(), "close_runway: runway {r}");
        if self.runways[r].closures.insert(reason, reopens_ms) == Some(reopens_ms) {
            return;
        }
        out.push(Output::RunwayClosed {
            runway: self.config.runways[r].name(),
            at_ms: self.now_ms,
            reason,
            reopens_ms,
        });
        self.reconfigure(out);
        // A19
        assert!(
            !self.runways[r].active,
            "close_runway: closed runway {name} still in use"
        );
    }

    fn open_runway(&mut self, name: &str, reason: Reason, out: &mut Vec<Output>) {
        let Some(r) = self.config.runway_index(name) else {
            return self.reject(name, RejectReason::UnknownRunway, out);
        };
        assert!(r < self.runways.len(), "open_runway: runway {r}");
        if self.runways[r].closures.contains_key(&reason) {
            self.end_closure(r, reason, out);
            self.reconfigure(out);
        }
    }

    fn end_closure(&mut self, r: usize, reason: Reason, out: &mut Vec<Output>) {
        assert!(r < self.runways.len(), "end_closure: runway {r}");
        let closures = &mut self.runways[r].closures;
        let until_ms = closures
            .remove(&reason)
            .expect("end_closure: no closure for that reason");
        // A19a
        assert!(
            until_ms <= self.now_ms + MAX_CLOSURE_MS,
            "end_closure: closure of runway {r} reaches {until_ms} ms"
        );
        out.push(Output::RunwayOpened {
            runway: self.config.runways[r].name(),
            at_ms: self.now_ms,
            reason,
            open: closures.is_empty(),
        });
    }

    /// Ends every closure due by now.
    fn reopen_due(&mut self, out: &mut Vec<Output>) {
        let mut changed = false;
        for r in 0..self.runways.len() {
            let due: Vec<Reason> = self.runways[r]
                .closures
                .iter()
                .filter(|(_, until)| **until <= self.now_ms)
                .map(|(reason, _)| *reason)
                .collect();
            for reason in due {
                // A42
                assert_eq!(
                    self.runways[r].closures[&reason], self.now_ms,
                    "reopen_due: closure on runway {r} overran"
                );
                self.end_closure(r, reason, out);
                changed = true;
            }
        }
        if changed {
            self.choose_runways(out);
        }
        // A42
        assert!(
            self.next_reopening().is_none_or(|t| t > self.now_ms),
            "reopen_due: a closure is still due"
        );
    }

    /// The next time a closure ends.
    fn next_reopening(&self) -> Option<Ms> {
        let next = self
            .runways
            .iter()
            .flat_map(|r| r.closures.values().copied())
            .min();
        assert!(
            next.is_none_or(|t| t <= self.now_ms + MAX_CLOSURE_MS),
            "next_reopening: closure beyond the cap"
        );
        next
    }

    /// Whether aircraft type `index` could make a `kind` movement on some
    /// runway here in dry weather.
    fn could_ever_use_a_runway(&self, index: u16, kind: Kind) -> bool {
        assert!(
            usize::from(index) < AIRCRAFT_TYPES.len(),
            "could_ever_use_a_runway: type {index}"
        );
        let landing = kind == Kind::Arrival;
        let needs_m = self.dry_needs_m(index, kind);
        self.short_field(index)
            || self.config.runways.iter().any(|r| {
                r.available_m(false, landing)
                    .max(r.available_m(true, landing))
                    >= needs_m
            })
    }

    /// Whether runway `r` is open and within its wind limits. An inspection
    /// does not make it unusable.
    fn open_to_wind(&self, r: usize) -> bool {
        assert!(r < self.runways.len(), "open_to_wind: runway {r}");
        let config = &self.config.runways[r];
        self.runways[r].closures.is_empty()
            && components(self.wind.gusting(), config.heading_deg).crosswind_e4
                <= u64::from(config.crosswind_limit_kt) * 10_000
    }

    /// Whether aircraft type `index` may use any runway here however short.
    fn short_field(&self, index: u16) -> bool {
        let icao = aircraft(index).icao;
        self.config.short_field.iter().any(|t| t == icao)
    }

    /// Whether the `high` or low end of runway `r` is long enough for a
    /// `kind` movement of aircraft type `index` on the surface now.
    fn long_enough(&self, (r, high_end): (usize, bool), index: u16, kind: Kind) -> bool {
        assert!(
            r < self.runways.len() && usize::from(index) < AIRCRAFT_TYPES.len(),
            "long_enough: runway {r}, type {index}"
        );
        let available = self.config.runways[r].available_m(high_end, kind == Kind::Arrival);
        available >= self.needs_m(index, kind) || self.short_field(index)
    }

    /// Whether an arrival of type `index` has a runway it could land on,
    /// whatever the runway is used for now: one on standby may come into use.
    fn has_runway(&self, index: u16) -> bool {
        assert!(
            usize::from(index) < AIRCRAFT_TYPES.len(),
            "has_runway: type {index}"
        );
        (0..self.runways.len()).any(|r| {
            self.open_to_wind(r)
                && self.long_enough((r, self.runways[r].high_end), index, Kind::Arrival)
        })
    }

    /// Whether a plane on approach to runway `r` has somewhere to land: the
    /// end it is heading for, even if the runway has since turned round, or
    /// any other runway.
    fn can_land(&self, r: usize, approach: &Approach) -> bool {
        assert!(r < self.runways.len(), "can_land: runway {r}");
        let index = approach.flight.aircraft;
        (self.open_to_wind(r) && self.long_enough((r, approach.high_end), index, Kind::Arrival))
            || self.has_runway(index)
    }

    /// Diverts every arrival holding past the time it asked for, or on
    /// approach, that has no runway it could use. Emergencies too.
    fn divert_stranded(&mut self, out: &mut Vec<Output>) {
        assert!(self.now_ms <= MAX_TIME_MS, "A12: divert_stranded clock");
        let holding: Vec<QueueKey> = self
            .queue
            .iter()
            .filter(|(key, f)| {
                f.kind == Kind::Arrival
                    && key.asked_ms <= self.now_ms
                    && !self.has_runway(f.aircraft)
            })
            .map(|(key, _)| *key)
            .collect();
        let approaching: Vec<(usize, String)> = self
            .runways
            .iter()
            .enumerate()
            .flat_map(|(r, runway)| runway.approaches.iter().map(move |a| (r, a)))
            .filter(|(r, a)| !self.can_land(*r, a))
            .map(|(r, a)| (r, a.flight.id.clone()))
            .collect();
        for key in holding {
            let flight = self
                .queue
                .remove(&key)
                .expect("divert_stranded: key just read is missing");
            // A34
            assert!(
                flight.kind == Kind::Arrival && key.asked_ms <= self.now_ms,
                "divert_stranded: {} is not a holding arrival",
                flight.id
            );
            self.divert(flight, self.now_ms, DivertReason::NoRunway, out);
        }
        for (r, id) in approaching {
            let flight = self.leave_approach(r, &id);
            assert!(
                flight.kind == Kind::Arrival,
                "divert_stranded: {id} on approach is not an arrival"
            );
            self.divert(flight, self.now_ms, DivertReason::NoRunway, out);
        }
    }

    /// The earliest time a holding arrival that has no runway now will be
    /// checked: when the clock reaches the time it asked for.
    fn next_stranded(&self) -> Option<Ms> {
        let next = self
            .queue
            .iter()
            .filter(|(key, f)| {
                f.kind == Kind::Arrival
                    && key.asked_ms > self.now_ms
                    && !self.has_runway(f.aircraft)
            })
            .map(|(key, _)| key.asked_ms)
            .min();
        assert!(
            next.is_none_or(|t| t > self.now_ms),
            "next_stranded: {next:?} is not after the clock"
        );
        next
    }

    fn divert(&mut self, flight: Flight, at_ms: Ms, reason: DivertReason, out: &mut Vec<Output>) {
        // A9, A34
        assert!(
            flight.kind == Kind::Arrival && at_ms <= self.now_ms,
            "divert: {} is not an arrival due to divert",
            flight.id
        );
        assert!(
            reason == DivertReason::NoRunway || flight.emergency.is_none(),
            "divert: {} is an emergency diverted for {reason:?}",
            flight.id
        );
        self.stats.diverted += 1;
        out.push(Output::Diverted {
            flight: flight.id.clone(),
            at_ms,
            delay_ms: at_ms.saturating_sub(flight.due_ms),
            reason,
        });
        let previous = self.flights.insert(flight.id, FlightStatus::Diverted);
        assert!(
            matches!(
                previous,
                Some(FlightStatus::Queued(_) | FlightStatus::Approach(_))
            ),
            "divert: from {previous:?}"
        );
        if let Some(onward) = flight.onward {
            let previous = self
                .flights
                .insert(onward.flight.clone(), FlightStatus::Cancelled);
            // A44
            assert_eq!(previous, Some(FlightStatus::Linked), "divert: onward");
            self.stats.cancelled += 1;
            out.push(Output::Cancelled {
                flight: onward.flight,
                at_ms,
            });
        }
        assert!(
            self.stats.diverted + self.stats.cancelled <= self.stats.accepted,
            "divert: more diversions than flights"
        );
    }

    /// The least distance between two landings now, in nautical miles.
    fn min_landing_nm(&self) -> u32 {
        let nm = match self.visibility {
            Visibility::Good => MIN_RADAR_SEPARATION_NM,
            Visibility::Low => LOW_VISIBILITY_SEPARATION_NM,
        };
        assert!(
            nm >= MIN_RADAR_SEPARATION_NM,
            "min_landing_nm: {nm} nm is below the radar minimum"
        );
        nm
    }

    /// The runway length aircraft type `index` needs for a `kind` movement
    /// on a dry runway.
    fn dry_needs_m(&self, index: u16, kind: Kind) -> u32 {
        let ty = aircraft(index);
        let needs = if kind == Kind::Arrival && self.config.separate_landing_lengths {
            ty.landing_m
        } else {
            ty.runway_m
        };
        assert!(
            needs > 0 && needs <= ty.runway_m,
            "dry_needs_m: type {index} needs {needs} m"
        );
        needs
    }

    /// The runway length aircraft type `index` needs for a `kind` movement
    /// on the surface now.
    fn needs_m(&self, index: u16, kind: Kind) -> u32 {
        let dry = self.dry_needs_m(index, kind);
        let needs = match self.surface {
            Surface::Dry => dry,
            Surface::Wet => (dry * WET_LENGTH_PERCENT).div_ceil(100),
        };
        assert!(needs >= dry, "needs_m: type {index} needs less than dry");
        assert!(
            u64::from(needs) * 100 < u64::from(dry) * u64::from(WET_LENGTH_PERCENT) + 100,
            "needs_m: type {index} needs {needs} m"
        );
        needs
    }

    /// How long the landing `lead` occupies runway `r`: what its wake class
    /// takes or, if it is a jet that rolls on to a jet exit, the time to
    /// slow down from where it touches down to there if that is longer, and
    /// then the time it stands there after a mayday.
    fn landing_occupancy_ms(&self, r: usize, lead: &Slot) -> Ms {
        assert!(
            r < self.config.runways.len(),
            "landing_occupancy_ms: runway {r}"
        );
        assert!(
            lead.kind == Kind::Arrival,
            "landing_occupancy_ms: a take-off on runway {r}"
        );
        let runway = &self.config.runways[r];
        let ty = aircraft(lead.aircraft);
        let usual = arrival_occupancy_ms(ty.wake);
        let rolling = if ty.jet && runway.jet_exit_percent.is_some() {
            let roll_m = exit_m(runway, true) - lead.touchdown_m;
            usual.max(slowing_ms(lead.aircraft, roll_m))
        } else {
            usual
        };
        let wet = if lead.wet { WET_EXTRA_OCCUPANCY_MS } else { 0 };
        let ms = rolling + runway.exit_extra_ms + wet + lead.stops_ms;
        // A52
        assert!(
            ms >= usual + wet + lead.stops_ms,
            "landing_occupancy_ms: {ms} ms on runway {r}"
        );
        ms
    }

    /// The time from one landing to the next across the threshold, for the
    /// visibility now.
    fn landing_gap_ms(&self, leader: u16, follower: u16) -> Ms {
        let gap = approach_gap_ms(
            aircraft(leader),
            aircraft(follower),
            self.config.final_approach_nm,
            (self.config.wake, self.min_landing_nm()),
        );
        assert!(gap > 0, "landing_gap_ms: no gap behind type {leader}");
        gap
    }

    /// Changes the visibility and the runways' surface. Approaches planned
    /// under better conditions that are now too close, or to a runway now
    /// too short, go around; arrivals with no runway long enough left
    /// divert (A41).
    fn set_conditions(&mut self, visibility: Visibility, surface: Surface, out: &mut Vec<Output>) {
        if (visibility, surface) == (self.visibility, self.surface) {
            return;
        }
        self.visibility = visibility;
        self.surface = surface;
        out.push(Output::ConditionsChanged {
            at_ms: self.now_ms,
            visibility,
            surface,
        });
        self.longest_gap_ms = self.longest_gap();
        self.divert_stranded(out);
        for (r, id) in self.broken_by_conditions() {
            self.go_around(r, &id, GoAroundReason::Conditions, out);
        }
        self.reroute(out);
        self.push_back_due(out);
        // A37, A51
        assert!(
            self.longest_gap_ms >= MIN_OCCUPANCY_MS,
            "set_conditions: longest gap of {} ms",
            self.longest_gap_ms
        );
        assert!(
            (0..self.runways.len())
                .all(|r| self.runways[r].approaches.iter().all(|a| {
                    self.long_enough((r, a.high_end), a.flight.aircraft, Kind::Arrival)
                })),
            "A51: an approach to a runway too short for it"
        );
    }

    /// The approaches that the conditions now break, in landing order: each
    /// one to a runway too short for it, or too close to a movement that
    /// stays ahead of it.
    fn broken_by_conditions(&self) -> Vec<(usize, String)> {
        let count = self.runways.len();
        let mut ahead: Vec<(usize, Slot)> = (0..count)
            .flat_map(|r| {
                let runway = &self.runways[r];
                [
                    (Kind::Arrival, runway.last_arrival),
                    (Kind::Departure, runway.last_departure),
                ]
                .into_iter()
                .filter_map(move |(kind, last)| last.map(|l| (r, l.slot(kind))))
            })
            .collect();
        let mut approaches: Vec<(Ms, usize, &Approach)> = (0..count)
            .flat_map(|r| {
                self.runways[r]
                    .approaches
                    .iter()
                    .map(move |a| (a.lands_ms, r, a))
            })
            .collect();
        approaches.sort_by_key(|(lands_ms, r, _)| (*lands_ms, *r));
        let mut broken = Vec::new();
        for (_, r, approach) in approaches {
            let own = self.approach_slot(r, approach);
            let too_short = !self.long_enough(
                (r, approach.high_end),
                approach.flight.aircraft,
                Kind::Arrival,
            );
            let too_close = ahead.iter().any(|(c, slot)| self.clash(*c, slot, r, &own));
            if too_short || too_close {
                broken.push((r, approach.flight.id.clone()));
            } else {
                ahead.push((r, own));
            }
        }
        assert!(
            broken.len() <= self.approach_count(),
            "broken_by_conditions: more broken than on approach"
        );
        assert!(
            broken.iter().all(|(r, id)| self.runways[*r]
                .approaches
                .iter()
                .any(|a| a.flight.id == *id)),
            "broken_by_conditions: broke a plane not on approach"
        );
        broken
    }

    fn set_wind(&mut self, wind: Wind, out: &mut Vec<Output>) {
        if wind.direction_deg > 360 || wind.gust_kt.is_some_and(|gust| gust < wind.speed_kt) {
            return self.reject("wind", RejectReason::InvalidWind, out);
        }
        // North is reported as either 0 or 360.
        let wind = Wind {
            direction_deg: wind.direction_deg % 360,
            ..wind
        };
        if wind == self.wind {
            return;
        }
        assert!(
            wind.direction_deg < 360 && wind.gust_kt.is_none_or(|g| g >= wind.speed_kt),
            "set_wind: wind {wind:?} slipped past validation"
        );
        self.wind = wind;
        // A6
        assert!(self.wind.direction_deg < 360 && self.wind.gusting().speed_kt >= wind.speed_kt);
        out.push(Output::WindChanged {
            at_ms: self.now_ms,
            direction_deg: wind.direction_deg,
            speed_kt: wind.speed_kt,
            gust_kt: wind.gust_kt,
        });
        self.reconfigure(out);
    }

    fn end_name(&self, r: usize) -> &str {
        assert!(r < self.runways.len(), "end_name: runway {r}");
        self.end_name_of(r, self.runways[r].high_end)
    }

    fn end_name_of(&self, r: usize, high_end: bool) -> &str {
        assert!(
            r < self.config.runways.len() && self.runways.len() == self.config.runways.len(),
            "A1: end_name_of: runway {r}"
        );
        let config = &self.config.runways[r];
        if high_end { &config.high } else { &config.low }
    }

    /// Chooses which runways are in use, and in which direction, for the
    /// current wind and closures.
    ///
    /// Every runway that is open and has a crosswind within its limit is in
    /// use; runways that affect each other are kept apart by the gaps
    /// between their movements. A runway keeps its end until the tailwind
    /// there is above [`END_CHANGE_TAILWIND_KT`], and runways within
    /// [`NEAR_PARALLEL_DEG`](crate::data::NEAR_PARALLEL_DEG) of an earlier
    /// listed one face the way it does, unless a plan gave them an end.
    fn reconfigure(&mut self, out: &mut Vec<Output>) {
        self.choose_runways(out);
        self.push_back_due(out);
    }

    /// As [`reconfigure`](Self::reconfigure), leaving pushbacks to the
    /// ground step that follows in `advance_time`, so that at one instant
    /// planes park and leave their gates before any departure pushes back.
    fn choose_runways(&mut self, out: &mut Vec<Output>) {
        let before = self.active_runways();
        self.choose_ends(&before, out);
    }

    /// [`choose_runways`](Self::choose_runways), where `before` were in use
    /// until now.
    fn choose_ends(&mut self, before: &[String], out: &mut Vec<Output>) {
        let count = self.runways.len();
        assert_eq!(count, self.config.runways.len(), "A1: reconfigure");
        // A20: so `1u16 << count` cannot overflow.
        assert!(count <= MAX_RUNWAYS, "reconfigure: {count} runways");
        let mut candidates: u16 = 0;
        let mut high_end = vec![false; count];
        for r in 0..count {
            high_end[r] = self.end_for(r, &high_end[..r]);
            if self.open_to_wind(r) {
                candidates |= 1 << r;
            }
        }

        // A21: every usable runway is in use (A7).
        for (r, runway) in self.runways.iter_mut().enumerate() {
            runway.active = candidates & (1 << r) != 0;
            runway.high_end = high_end[r];
        }
        assert!(
            (0..count).all(|r| self.runways[r].active == (candidates >> r & 1 == 1)),
            "reconfigure: active set is not the usable runways"
        );
        let after = self.active_runways();
        if after != before {
            out.push(Output::ActiveRunways {
                at_ms: self.now_ms,
                runways: after,
            });
        }
        self.divert_stranded(out);
        for r in 0..count {
            if self.runways[r].active {
                for id in self.broken_by_turning(r) {
                    self.go_around(r, &id, GoAroundReason::RunwayChanged, out);
                }
            } else {
                let reason = if self.runways[r].closures.is_empty() {
                    GoAroundReason::RunwayChanged
                } else {
                    GoAroundReason::RunwayClosed
                };
                self.abandon_approaches(r, reason, out);
            }
        }
        // A19, A38
        assert!(
            self.runways
                .iter()
                .all(|r| r.active || r.approaches.is_empty()),
            "reconfigure: an approach to a runway not in use"
        );
        assert!(
            self.runways
                .iter()
                .all(|r| r.closures.is_empty() || !r.active),
            "A19: reconfigure left a closed runway in use"
        );
        self.reroute(out);
    }

    /// Whether runway `r` should use its high end, given the ends already
    /// chosen for the runways listed before it.
    fn end_for(&self, r: usize, chosen: &[bool]) -> bool {
        assert_eq!(chosen.len(), r, "end_for: runways before {r}");
        assert!(r < self.runways.len(), "end_for: runway {r}");
        let config = &self.config.runways[r];
        let leader = (0..r).find(|&l| {
            !self.runways[r].planned && layout::near_parallel(&self.config.runways[l], config)
        });
        // The first listed decides; the others take the end nearest it. A
        // runway in a plan decides for itself.
        let high_end = if let Some(l) = leader {
            let leader_deg = self.config.runways[l].heading_deg + if chosen[l] { 180 } else { 0 };
            angle_between(config.heading_deg, leader_deg) > 90
        } else {
            let current = self.runways[r].high_end;
            let tailwind = self.wind.tailwind_e4(config.heading_deg, current);
            current != (tailwind > END_CHANGE_TAILWIND_KT * 10_000)
        };
        // A47: the end chosen has at most the tailwind that turns a runway
        // round, unless it follows an earlier one.
        assert!(
            leader.is_some()
                || self.wind.tailwind_e4(config.heading_deg, high_end)
                    <= END_CHANGE_TAILWIND_KT * 10_000,
            "A47: runway {r} faces a tailwind"
        );
        high_end
    }

    /// The approaches to runway `r` that must go around now that it may
    /// have turned round: those to the old end if the tailwind there is
    /// above [`MAX_APPROACH_TAILWIND_KT`], and any to the old end behind
    /// one to the new.
    fn broken_by_turning(&self, r: usize) -> Vec<String> {
        assert!(r < self.runways.len(), "broken_by_turning: runway {r}");
        let runway = &self.runways[r];
        let heading = self.config.runways[r].heading_deg;
        let old_end_holds =
            self.wind.tailwind_e4(heading, !runway.high_end) <= MAX_APPROACH_TAILWIND_KT * 10_000;
        let mut new_end_ahead = false;
        let broken: Vec<String> = runway
            .approaches
            .iter()
            .filter(|a| {
                if a.high_end == runway.high_end {
                    new_end_ahead = true;
                    false
                } else {
                    new_end_ahead || !old_end_holds
                }
            })
            .map(|a| a.flight.id.clone())
            .collect();
        assert!(
            broken.len() <= runway.approaches.len(),
            "broken_by_turning: more broken than on approach"
        );
        broken
    }

    /// Every plane on approach to runway `r` goes around.
    fn abandon_approaches(&mut self, r: usize, reason: GoAroundReason, out: &mut Vec<Output>) {
        assert!(r < self.runways.len(), "abandon_approaches: runway {r}");
        let ids: Vec<String> = self.runways[r]
            .approaches
            .iter()
            .map(|a| a.flight.id.clone())
            .collect();
        for id in ids {
            self.go_around(r, &id, reason, out);
        }
        assert!(
            self.runways[r].approaches.is_empty(),
            "abandon_approaches: runway {r} still has approaches"
        );
    }

    /// Every plane on an ordinary approach to runway `r` goes around.
    /// Emergencies carry on.
    fn abandon_ordinary_approaches(
        &mut self,
        r: usize,
        reason: GoAroundReason,
        out: &mut Vec<Output>,
    ) {
        assert!(
            r < self.runways.len(),
            "abandon_ordinary_approaches: runway {r}"
        );
        let ids: Vec<String> = self.runways[r]
            .approaches
            .iter()
            .filter(|a| a.flight.emergency.is_none())
            .map(|a| a.flight.id.clone())
            .collect();
        for id in ids {
            self.go_around(r, &id, reason, out);
        }
        assert!(
            self.runways[r]
                .approaches
                .iter()
                .all(|a| a.flight.emergency.is_some()),
            "abandon_ordinary_approaches: runway {r} still has ordinary approaches"
        );
    }

    /// Takes the plane `id` off its approach to runway `r`.
    fn leave_approach(&mut self, r: usize, id: &str) -> Flight {
        assert!(r < self.runways.len(), "leave_approach: runway {r}");
        // A2
        assert!(
            matches!(self.flights.get(id), Some(FlightStatus::Approach(a)) if usize::from(*a) == r),
            "leave_approach: {id} is not listed on approach to runway {r}"
        );
        let runway = &mut self.runways[r];
        let i = runway
            .approaches
            .iter()
            .position(|a| a.flight.id == id)
            .unwrap_or_else(|| panic!("leave_approach: {id} is not on approach to runway {r}"));
        runway.approaches.remove(i).flight
    }

    /// The plane on approach to runway `r` as `id` goes around. It rejoins
    /// the queue in the place it had, and can land again once it has flown
    /// round. Flying round takes [`GO_AROUND_MS`], or the whole final
    /// approach again if that is longer. If that brings it back past its
    /// hold limit, it has burnt the fuel it would need to go elsewhere, so
    /// it declares a pan-pan and rejoins ahead of ordinary traffic.
    ///
    /// It diverts instead if the end it leaves was the last it could land
    /// on, because its runway has turned round and is too short that way.
    fn go_around(&mut self, r: usize, id: &str, reason: GoAroundReason, out: &mut Vec<Output>) {
        assert!(r < self.runways.len(), "go_around: runway {r}");
        let end = self.runways[r]
            .approaches
            .iter()
            .find(|a| a.flight.id == id)
            .map_or_else(
                || panic!("go_around: {id} is not on approach to runway {r}"),
                |a| self.end_name_of(r, a.high_end).to_owned(),
            );
        let mut flight = self.leave_approach(r, id);
        if !self.has_runway(flight.aircraft) {
            return self.divert(flight, self.now_ms, DivertReason::NoRunway, out);
        }
        out.push(Output::WentAround {
            flight: id.to_owned(),
            runway: end,
            at_ms: self.now_ms,
            reason,
        });
        flight.ready_ms = self.now_ms + GO_AROUND_MS.max(self.approach_ms(flight.aircraft));
        // A3: an approach starts no earlier than one approach before the
        // time asked, so flying round never lands it before then.
        assert!(
            flight.asked_ms <= flight.ready_ms,
            "go_around: {id} ready before it asked"
        );
        if Self::hold_deadline(&flight).is_some_and(|deadline| flight.ready_ms > deadline) {
            flight.emergency = Some(Emergency::PanPan);
            out.push(Output::EmergencyDeclared {
                flight: id.to_owned(),
                at_ms: self.now_ms,
                kind: Emergency::PanPan,
            });
            self.enqueue(flight);
        } else {
            self.requeue(flight);
        }
        // A19c, A50
        assert!(
            matches!(self.flights.get(id), Some(FlightStatus::Queued(_))),
            "go_around: {id} not back in the queue"
        );
        assert!(
            self.queue
                .values()
                .find(|f| f.id == id)
                .is_some_and(|f| Self::hold_deadline(f).is_none_or(|d| f.ready_ms <= d)),
            "A50: {id} queued and due back after its hold limit"
        );
    }

    /// Minimum time from `lead` on runway `r` to the next movement: runway
    /// occupancy, or the separation between the pair, whichever is greater.
    fn gap(&self, r: usize, lead: &Slot, next_kind: Kind, next_index: u16) -> Ms {
        let (kind, index) = (lead.kind, lead.aircraft);
        assert!(
            r < self.config.runways.len()
                && usize::from(index) < AIRCRAFT_TYPES.len()
                && usize::from(next_index) < AIRCRAFT_TYPES.len(),
            "gap: runway {r}, types {index} and {next_index}"
        );
        let leader = aircraft(index);
        let follower = aircraft(next_index);
        let gap = match kind {
            Kind::Arrival => {
                let occupancy = self.landing_occupancy_ms(r, lead);
                if next_kind == Kind::Arrival {
                    occupancy.max(self.landing_gap_ms(index, next_index))
                } else {
                    occupancy
                }
            }
            Kind::Departure => {
                let occupancy = departure_occupancy_ms(leader.wake);
                if next_kind == Kind::Departure {
                    occupancy.max(departure_separation_ms(leader.wake, follower.wake))
                } else {
                    occupancy
                }
            }
        };
        // A22
        assert!(gap >= MIN_OCCUPANCY_MS, "gap of {gap} ms on runway {r}");
        gap
    }

    /// When runway `r` is next clear of aircraft and inspections.
    fn busy_until(&self, r: usize) -> Ms {
        // A35
        assert!(r < self.runways.len(), "busy_until: runway {r}");
        let runway = &self.runways[r];
        let mut t = runway.inspection_until_ms;
        if let Some(a) = runway.last_arrival {
            t = t.max(a.at_ms + self.landing_occupancy_ms(r, &a.slot(Kind::Arrival)));
        }
        if let Some(d) = runway.last_departure {
            t = t.max(d.at_ms + departure_occupancy_ms(aircraft(d.aircraft).wake));
        }
        assert!(
            t >= runway.inspection_until_ms,
            "busy_until: runway {r} free during an inspection"
        );
        t
    }

    /// The minimum time from `lead` on runway `r` to a `kind` movement of
    /// type `index`. A mayday landing still to be made also needs the
    /// inspection behind it.
    fn gap_after(&self, r: usize, lead: &Slot, kind: Kind, index: u16) -> Ms {
        let gap = self.gap(r, lead, kind, index);
        let after = if lead.inspected {
            let occupancy = self.landing_occupancy_ms(r, lead);
            gap.max(occupancy + self.config.mayday_inspection_ms)
        } else {
            gap
        };
        // A32
        assert!(after >= gap, "gap_after: {after} ms is under the gap {gap}");
        assert!(
            !lead.inspected || lead.kind == Kind::Arrival,
            "gap_after: an inspection behind a take-off"
        );
        after
    }

    /// How runways `a` and `b` affect each other.
    fn relation(&self, a: usize, b: usize) -> Relation {
        let count = self.runways.len();
        assert!(a < count && b < count, "relation: runway {a} or {b}");
        self.relations[a * count + b]
    }

    /// The minimum time from `lead` on runway `r` to a `kind` movement of
    /// type `index` on runway `c`: [`Airport::gap_after`] on one runway, and
    /// by their relation between two.
    fn pair_gap(&self, r: usize, lead: &Slot, c: usize, kind: Kind, index: u16) -> Ms {
        assert!(
            r < self.runways.len() && c < self.runways.len(),
            "pair_gap: runways {r} and {c}"
        );
        if r == c {
            return self.gap_after(r, lead, kind, index);
        }
        let leader = aircraft(lead.aircraft);
        let follower = aircraft(index);
        let approach_gap = || self.landing_gap_ms(lead.aircraft, index);
        let gap = match (self.relation(r, c), lead.kind, kind) {
            (Relation::Crossing, Kind::Arrival, _) => {
                let occupancy = self.landing_occupancy_ms(r, lead);
                if lead.inspected {
                    occupancy + self.config.mayday_inspection_ms
                } else {
                    occupancy
                }
            }
            (Relation::Crossing, Kind::Departure, _) => departure_occupancy_ms(leader.wake),
            (Relation::Close | Relation::Medium, Kind::Arrival, Kind::Arrival) => {
                if self.config.staggered_approaches && self.visibility == Visibility::Good {
                    approach_gap().div_ceil(2)
                } else {
                    approach_gap()
                }
            }
            (Relation::Close, Kind::Departure, Kind::Departure) => {
                departure_separation_ms(leader.wake, follower.wake)
            }
            (Relation::Close, Kind::Departure, Kind::Arrival) => {
                gap_ms(TAKE_OFF_AHEAD_OF_LANDING_NM, follower.approach_speed_kt)
                    .expect("D1: every approach speed is above zero")
            }
            _ => 0,
        };
        // A22: only a take-off ahead of a landing on a close parallel needs
        // more than the same pair would on one runway.
        let close_take_off = lead.kind == Kind::Departure && kind == Kind::Arrival;
        assert!(
            gap <= self.gap_after(r, lead, kind, index) || close_take_off,
            "pair_gap: {gap} ms from runway {r} to {c}"
        );
        assert!(
            r != c || gap >= MIN_OCCUPANCY_MS,
            "pair_gap: {gap} ms on one runway"
        );
        gap
    }

    /// The slot `flight` would take at `at_ms` on the `high` or low end of
    /// runway `r`, on the surface now.
    fn slot_of(&self, flight: &Flight, (r, high_end): (usize, bool), at_ms: Ms) -> Slot {
        assert!(
            at_ms >= flight.ready_ms && usize::from(flight.aircraft) < AIRCRAFT_TYPES.len(),
            "slot_of: {} at {at_ms} ms",
            flight.id
        );
        Slot {
            at_ms,
            kind: flight.kind,
            aircraft: flight.aircraft,
            touchdown_m: if flight.kind == Kind::Arrival {
                self.config.runways[r].touchdown_m(high_end)
            } else {
                0
            },
            inspected: flight.kind == Kind::Arrival && flight.emergency == Some(Emergency::Mayday),
            breakable: false,
            wet: flight.kind == Kind::Arrival && self.surface == Surface::Wet,
            stops_ms: if flight.kind == Kind::Arrival {
                flight.stops_ms
            } else {
                0
            },
        }
    }

    /// The slot of `approach` on runway `r`.
    fn approach_slot(&self, r: usize, approach: &Approach) -> Slot {
        assert!(
            approach.flight.kind == Kind::Arrival,
            "A38: {} on approach is not an arrival",
            approach.flight.id
        );
        Slot {
            breakable: approach.flight.emergency.is_none(),
            ..self.slot_of(&approach.flight, (r, approach.high_end), approach.lands_ms)
        }
    }

    /// What runway `r` has done and is committed to: its last arrival and
    /// departure and the landings on approach to it. A landing on the end
    /// the runway has turned away from cannot be displaced.
    fn committed_plan(&self, r: usize) -> Vec<Slot> {
        assert!(r < self.runways.len(), "committed_plan: runway {r}");
        let runway = &self.runways[r];
        let last = |kind, last: Option<Last>| last.map(|l| l.slot(kind));
        let plan: Vec<Slot> = last(Kind::Arrival, runway.last_arrival)
            .into_iter()
            .chain(last(Kind::Departure, runway.last_departure))
            .chain(runway.approaches.iter().map(|a| Slot {
                breakable: a.high_end == runway.high_end && self.approach_slot(r, a).breakable,
                ..self.approach_slot(r, a)
            }))
            .collect();
        assert!(
            plan.len() >= runway.approaches.len() && plan.len() <= runway.approaches.len() + 2,
            "committed_plan: {} slots for runway {r}",
            plan.len()
        );
        plan
    }

    /// [`committed_plan`](Self::committed_plan) for every runway.
    fn committed_plans(&self) -> Vec<Vec<Slot>> {
        let plans: Vec<Vec<Slot>> = (0..self.runways.len())
            .map(|r| self.committed_plan(r))
            .collect();
        assert_eq!(
            plans.len(),
            self.config.runways.len(),
            "A1: committed_plans"
        );
        plans
    }

    /// When the last approach to the end runway `r` has turned away from
    /// lands, if one remains: nothing may use the runway before then.
    fn old_end_lands_ms(&self, r: usize) -> Option<Ms> {
        assert!(r < self.runways.len(), "old_end_lands_ms: runway {r}");
        let runway = &self.runways[r];
        let last = runway
            .approaches
            .iter()
            .filter(|a| a.high_end != runway.high_end)
            .map(|a| a.lands_ms)
            .max();
        // A48: approaches to the old end land before any to the new.
        assert!(
            last.is_none_or(|t| runway
                .approaches
                .iter()
                .all(|a| a.high_end != runway.high_end || a.lands_ms > t)),
            "A48: runway {r} has an approach to its new end ahead of its old"
        );
        last
    }

    /// Whether `slot` on runway `c` and `own` on runway `r` are too close in
    /// either order.
    fn clash(&self, c: usize, slot: &Slot, r: usize, own: &Slot) -> bool {
        assert!(
            c < self.runways.len() && r < self.runways.len(),
            "clash: runways {c} and {r}"
        );
        let behind = slot.at_ms + self.pair_gap(c, slot, r, own.kind, own.aircraft);
        let ahead = own.at_ms + self.pair_gap(r, own, c, slot.kind, slot.aircraft);
        own.at_ms < behind && ahead > slot.at_ms
    }

    /// Whether `flight` may use runway `r`, from the end in use: it is open,
    /// long enough, and its mode admits the flight (A46).
    fn may_use(&self, r: usize, flight: &Flight) -> bool {
        assert!(r < self.runways.len(), "may_use: runway {r}");
        let runway = &self.runways[r];
        let landing = flight.kind == Kind::Arrival;
        runway.active
            && self.long_enough((r, runway.high_end), flight.aircraft, flight.kind)
            && runway.mode.admits(landing, flight.emergency.is_some())
    }

    /// The earliest time `flight` could use runway `r` given every runway's
    /// plan, or `None` if it cannot use that runway at all.
    fn earliest(&self, r: usize, flight: &Flight, plans: &[Vec<Slot>]) -> Option<Ms> {
        assert!(
            r < self.runways.len() && plans.len() == self.runways.len(),
            "earliest: runway {r} of {} plans",
            plans.len()
        );
        let runway = &self.runways[r];
        if !self.may_use(r, flight) {
            return None;
        }
        match flight.route {
            Route::Any => {}
            Route::Runway(end) if usize::from(end.runway) == r => {}
            Route::Runway(_) | Route::Waiting { .. } => return None,
        }
        let floor_ms = self.now_ms;
        let mut t = flight
            .ready_ms
            .max(floor_ms)
            .max(runway.inspection_until_ms)
            .max(self.old_end_lands_ms(r).unwrap_or(0));
        let related: Vec<usize> = (0..self.runways.len())
            .filter(|&c| c == r || self.relation(r, c) != Relation::Independent)
            .collect();
        for &c in &related {
            if self.relation(r, c) == Relation::Crossing {
                t = t.max(self.runways[c].inspection_until_ms);
            }
        }
        let approach_ms = match flight.kind {
            Kind::Arrival => self.approach_ms(flight.aircraft),
            Kind::Departure => 0,
        };
        if flight.kind == Kind::Arrival && floor_ms != flight.filed_ms {
            t = t.max(floor_ms + approach_ms);
        }
        let emergency_landing = flight.kind == Kind::Arrival && flight.emergency.is_some();
        loop {
            let mut moved = false;
            for (&c, slot) in related
                .iter()
                .flat_map(|c| plans[*c].iter().map(move |s| (c, s)))
            {
                let landed_first = slot.at_ms <= t.saturating_sub(approach_ms);
                if emergency_landing && slot.breakable && !landed_first {
                    continue;
                }
                if self.clash(c, slot, r, &self.slot_of(flight, (r, runway.high_end), t)) {
                    t = slot.at_ms + self.pair_gap(c, slot, r, flight.kind, flight.aircraft);
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        // A23: one at a time, and the layout respected, at the point of
        // decision.
        assert!(t >= flight.ready_ms && t >= floor_ms && t >= self.busy_until(r));
        assert!(
            related
                .iter()
                .all(|&c| self.relation(r, c) != Relation::Crossing
                    || t >= self.runways[c].inspection_until_ms),
            "A23: {} planned into an inspection of a crossing runway",
            flight.id
        );
        Some(t)
    }

    /// Walks the queue at the current time, commits every landing whose
    /// approach starts now and performs every take-off due now. Returns the
    /// next moment anything could be decided.
    fn schedule(&mut self, out: &mut Vec<Output>) -> Option<Ms> {
        let floor_ms = self.now_ms;
        assert!(
            floor_ms <= MAX_TIME_MS && self.longest_gap_ms >= MIN_OCCUPANCY_MS,
            "schedule: clock {floor_ms} ms, longest gap {} ms",
            self.longest_gap_ms
        );
        let limit_ms = floor_ms + self.longest_approach_ms + self.longest_gap_ms;
        let later_ms = floor_ms + self.longest_gap_ms;
        let count = self.runways.len();
        let mut plan = self.committed_plans();
        let mut closed: BTreeSet<(Kind, u16, Option<u8>)> = BTreeSet::new();
        let mut next: Option<Ms> = None;
        let mut note = |at_ms: Ms| next = Some(next.map_or(at_ms, |n: Ms| n.min(at_ms)));
        let mut cursor: Option<QueueKey> = None;
        loop {
            let entry = match cursor {
                None => self.queue.iter().next(),
                Some(key) => self
                    .queue
                    .range((Bound::Excluded(key), Bound::Unbounded))
                    .next(),
            };
            let Some((&key, flight)) = entry else { break };
            cursor = Some(key);
            let ordinary = flight.emergency.is_none();
            if ordinary && key.asked_ms > limit_ms {
                note(later_ms);
                break;
            }
            if self.stopped(flight) {
                continue;
            }
            let only = match flight.route {
                Route::Runway(end) => Some(end.runway),
                Route::Any | Route::Waiting { .. } => None,
            };
            let class = (flight.kind, flight.aircraft, only);
            if ordinary && floor_ms != flight.filed_ms && closed.contains(&class) {
                note(later_ms);
                continue;
            }
            let best = (0..count)
                .filter_map(|r| Some((self.earliest(r, flight, &plan)?, r)))
                .min();
            let Some((t, r)) = best else { continue };
            if Self::hold_deadline(flight).is_some_and(|d| t > d) {
                continue;
            }
            if ordinary && t > limit_ms {
                if flight.ready_ms == flight.asked_ms {
                    closed.insert(class);
                }
                note(later_ms);
                continue;
            }
            let start_ms = match flight.kind {
                Kind::Arrival => t.saturating_sub(self.approach_ms(flight.aircraft)),
                Kind::Departure => t,
            };
            let slot = self.slot_of(flight, (r, self.runways[r].high_end), t);
            if start_ms > floor_ms {
                note(start_ms);
                plan[r].push(slot);
                continue;
            }
            // A25, A27: nobody moves on a runway that cannot take them, or
            // into a slot that delays a flight ahead of them.
            assert!(floor_ms <= t && !self.stopped(flight));
            assert!(self.may_use(r, flight), "A25: {} on runway {r}", flight.id);
            // A28: the key was just read from the queue.
            let flight = self
                .queue
                .remove(&key)
                .expect("schedule: key just read is missing");
            match flight.kind {
                Kind::Arrival => {
                    self.commit(flight, r, t, start_ms.max(floor_ms), out);
                    if !ordinary && self.make_way(key, r, &slot, &mut plan, out) {
                        (cursor, plan) = (None, self.committed_plans());
                        closed.clear();
                        continue;
                    }
                    plan[r].push(Slot {
                        breakable: ordinary,
                        ..slot
                    });
                }
                Kind::Departure => {
                    assert_eq!(t, floor_ms, "schedule: take-off decided for later");
                    let high_end = self.runways[r].high_end;
                    self.perform(&flight, r, high_end, t, out);
                    plan[r].push(slot);
                }
            }
        }
        // A26
        assert!(
            next.is_none_or(|n| n > floor_ms),
            "schedule: next decision not later"
        );
        next
    }

    /// Puts `flight` on approach to runway `r`, landing at `lands_ms`.
    fn commit(&mut self, flight: Flight, r: usize, lands_ms: Ms, at_ms: Ms, out: &mut Vec<Output>) {
        assert!(
            r < self.runways.len() && lands_ms >= at_ms && at_ms <= self.now_ms,
            "commit: {} to runway {r} lands {lands_ms} ms, starts {at_ms} ms",
            flight.id
        );
        let runway = &mut self.runways[r];
        let high_end = runway.high_end;
        let i = runway.approaches.partition_point(|a| a.lands_ms < lands_ms);
        let id = flight.id.clone();
        runway.approaches.insert(
            i,
            Approach {
                flight,
                lands_ms,
                high_end,
            },
        );
        // A38
        assert!(
            (i == 0 || runway.approaches[i - 1].lands_ms < lands_ms)
                && runway
                    .approaches
                    .get(i + 1)
                    .is_none_or(|n| n.lands_ms >= lands_ms),
            "commit: {id} out of time order on runway {r}"
        );
        let index = u8::try_from(r).expect("A1: a runway position fits a u8");
        let previous = self
            .flights
            .insert(id.clone(), FlightStatus::Approach(index));
        assert!(
            matches!(previous, Some(FlightStatus::Queued(_))),
            "commit: {id} started an approach from {previous:?}"
        );
        out.push(Output::ApproachStarted {
            flight: id,
            runway: self.end_name(r).to_owned(),
            at_ms,
            lands_ms,
        });
    }

    /// Every ordinary landing, on runway `r` or one related to it, too close
    /// to the emergency landing `slot` on `r` goes around and leaves the
    /// plan. Returns whether one of them declared a pan-pan that sorts ahead
    /// of `key`, the emergency's place in the queue: the walk in `schedule`
    /// has passed that place, so it must start again from the front. Each
    /// plane declares only once, so that ends.
    fn make_way(
        &mut self,
        key: QueueKey,
        r: usize,
        slot: &Slot,
        plans: &mut [Vec<Slot>],
        out: &mut Vec<Output>,
    ) -> bool {
        let seq_before = self.next_seq;
        assert!(
            r < self.runways.len() && plans.len() == self.runways.len(),
            "make_way: runway {r} of {} plans",
            plans.len()
        );
        assert!(
            !slot.breakable && slot.kind == Kind::Arrival,
            "make_way: {slot:?}"
        );
        let displaced: Vec<(usize, String, Ms)> = (0..self.runways.len())
            .flat_map(|c| self.runways[c].approaches.iter().map(move |a| (c, a)))
            .filter(|(c, a)| {
                a.flight.emergency.is_none() && self.clash(r, slot, *c, &self.approach_slot(*c, a))
            })
            .map(|(c, a)| (c, a.flight.id.clone(), a.lands_ms))
            .collect();
        for (c, id, lands_ms) in displaced {
            let before = plans[c].len();
            plans[c].retain(|s| !(s.breakable && s.at_ms == lands_ms));
            assert_eq!(plans[c].len() + 1, before, "make_way: {id} not in the plan");
            self.go_around(c, &id, GoAroundReason::Emergency, out);
        }
        assert!(
            self.queue.keys().all(|k| k.seq < self.next_seq),
            "make_way: a queued seq not yet handed out"
        );
        self.queue.range(..key).any(|(k, _)| k.seq >= seq_before)
    }

    /// The moment an ordinary arrival gives up waiting, if there is one
    /// (A33: only ordinary arrivals have one).
    fn hold_deadline(flight: &Flight) -> Option<Ms> {
        let deadline = if flight.kind == Kind::Arrival && flight.emergency.is_none() {
            flight.hold_ms.map(|hold| {
                flight
                    .asked_ms
                    .checked_add(hold)
                    .expect("hold deadline overflow")
            })
        } else {
            None
        };
        // A33
        assert!(
            deadline.is_none() || (flight.kind == Kind::Arrival && flight.emergency.is_none()),
            "hold_deadline: {} cannot hold",
            flight.id
        );
        assert!(
            deadline.is_none_or(|d| d >= flight.asked_ms),
            "hold_deadline: {} deadline before it asked",
            flight.id
        );
        deadline
    }

    /// A30: `flight` may use runway `r` at `at_ms`: no inspection is under
    /// way there or on a runway crossing it, and it is far enough from the
    /// last movements on every runway.
    fn check_spacing(&self, flight: &Flight, (r, high_end): (usize, bool), at_ms: Ms) {
        let id = &flight.id;
        assert!(r < self.runways.len(), "check_spacing: runway {r}");
        let state = &self.runways[r];
        assert!(
            at_ms >= state.inspection_until_ms,
            "perform: {id} during an inspection"
        );
        for c in 0..self.runways.len() {
            let other = &self.runways[c];
            if c != r && self.relation(r, c) == Relation::Crossing {
                assert!(
                    at_ms >= other.inspection_until_ms,
                    "perform: {id} during an inspection of a crossing runway"
                );
            }
            for (kind, last) in [
                (Kind::Arrival, other.last_arrival),
                (Kind::Departure, other.last_departure),
            ] {
                let Some(last) = last.filter(|l| l.at_ms <= at_ms) else {
                    continue;
                };
                let lead = last.slot(kind);
                let gap = self.pair_gap(c, &lead, r, flight.kind, flight.aircraft);
                // Two movements at one instant may go in either order, so
                // one that needs no gap ahead of the other may share it.
                let own = self.slot_of(flight, (r, high_end), at_ms);
                let together = at_ms == last.at_ms
                    && c != r
                    && self.pair_gap(r, &own, c, kind, last.aircraft) == 0;
                assert!(
                    at_ms >= last.at_ms + gap || together,
                    "perform: {id} too close behind"
                );
            }
        }
    }

    /// `flight` has just landed on runway `r` with a mayday, and leaves it
    /// at `vacated_ms`: it stands there until then for as long as it is to,
    /// and the inspection follows.
    fn shut_after_mayday(
        &mut self,
        flight: &Flight,
        (r, high_end): (usize, bool),
        vacated_ms: Ms,
        out: &mut Vec<Output>,
    ) {
        let id = &flight.id;
        assert!(r < self.runways.len(), "shut_after_mayday: runway {r}");
        if flight.stops_ms > 0 {
            // A53
            assert!(
                flight.stops_ms <= self.config.max_mayday_stop_ms && flight.stops_ms < vacated_ms,
                "shut_after_mayday: {id} stands on the runway for {} ms",
                flight.stops_ms
            );
            self.runways[r].standing = Some(Standing {
                flight: id.clone(),
                end: self.end_name_of(r, high_end).to_owned(),
                from_ms: vacated_ms - flight.stops_ms,
                until_ms: vacated_ms,
            });
        }
        let inspection = self.config.mayday_inspection_ms;
        if inspection > 0 {
            let until_ms = vacated_ms + inspection;
            // A31
            assert!(
                until_ms > self.runways[r].inspection_until_ms && until_ms > vacated_ms,
                "shut_after_mayday: inspection after {id} does not extend the last one"
            );
            self.runways[r].inspection_until_ms = until_ms;
            out.push(Output::RunwayInspection {
                runway: self.config.runways[r].name(),
                from_ms: vacated_ms,
                until_ms,
            });
        }
    }

    /// Records the movement of `flight` on runway `r` at `at_ms`.
    fn perform(
        &mut self,
        flight: &Flight,
        r: usize,
        high_end: bool,
        at_ms: Ms,
        out: &mut Vec<Output>,
    ) {
        assert!(
            r < self.runways.len() && at_ms <= self.now_ms,
            "perform: {} on runway {r} at {at_ms} ms, clock {} ms",
            flight.id,
            self.now_ms
        );
        let ty = aircraft(flight.aircraft);
        let runway = self.end_name_of(r, high_end).to_owned();
        // A29, A30: never before the flight is ready, during an inspection,
        // too close behind the last movements, or after it would have
        // diverted.
        let id = &flight.id;
        assert!(at_ms >= flight.ready_ms, "perform: {id} before it is ready");
        self.check_spacing(flight, (r, high_end), at_ms);
        if let Some(deadline) = Self::hold_deadline(flight) {
            assert!(at_ms <= deadline, "perform: {id} after its hold limit");
        }
        assert!(
            flight.due_ms <= flight.asked_ms && flight.asked_ms <= flight.ready_ms,
            "perform: {id} due after it asked"
        );
        let delay_ms = at_ms - flight.due_ms;
        // A8
        assert!(
            self.runways[r]
                .last_arrival
                .into_iter()
                .chain(self.runways[r].last_departure)
                .all(|l| l.at_ms <= at_ms),
            "perform: {id} before an earlier movement on runway {r}"
        );
        let slot = self.slot_of(flight, (r, high_end), at_ms);
        let last = Last {
            at_ms,
            aircraft: flight.aircraft,
            touchdown_m: slot.touchdown_m,
            wet: slot.wet,
            stops_ms: slot.stops_ms,
        };
        match flight.kind {
            Kind::Arrival => {
                let vacated_ms = at_ms + self.landing_occupancy_ms(r, &slot);
                assert!(vacated_ms > at_ms, "perform: {id} vacates before it lands");
                self.runways[r].last_arrival = Some(last);
                let previous = self.flights.insert(flight.id.clone(), FlightStatus::Landed);
                // A31
                assert!(
                    matches!(previous, Some(FlightStatus::Approach(_))),
                    "perform: {id} landed from {previous:?}"
                );
                self.stats.landed += 1;
                self.stats.arrival_delay_ms += delay_ms;
                if self.ground.is_some() {
                    let exit = ground::Place::Exit(runway_end(r, high_end), ty.jet);
                    self.roll_out(&flight.id, exit, vacated_ms, flight.onward.clone());
                }
                out.push(Output::Landed {
                    flight: flight.id.clone(),
                    aircraft: ty.icao.to_owned(),
                    runway,
                    at_ms,
                    vacated_ms,
                    stopped_ms: slot.stops_ms,
                    delay_ms,
                    emergency: flight.emergency,
                });
                if flight.emergency == Some(Emergency::Mayday) {
                    self.shut_after_mayday(flight, (r, high_end), vacated_ms, out);
                }
            }
            Kind::Departure => {
                self.runways[r].last_departure = Some(last);
                let previous = self
                    .flights
                    .insert(flight.id.clone(), FlightStatus::Departed);
                // A31
                assert!(
                    matches!(previous, Some(FlightStatus::Queued(_))),
                    "perform: {id} departed from {previous:?}"
                );
                self.stats.departed += 1;
                self.stats.departure_delay_ms += delay_ms;
                out.push(Output::Departed {
                    flight: flight.id.clone(),
                    aircraft: ty.icao.to_owned(),
                    runway,
                    at_ms,
                    vacated_ms: at_ms + departure_occupancy_ms(ty.wake),
                    delay_ms,
                    emergency: flight.emergency,
                });
            }
        }
    }

    /// Diverts every ordinary arrival that has run out of holding time.
    fn divert_overdue(&mut self, out: &mut Vec<Output>) {
        let first_normal = QueueKey {
            priority: PRIORITY_NORMAL,
            asked_ms: 0,
            seq: 0,
        };
        let overdue: Vec<QueueKey> = self
            .queue
            .range(first_normal..)
            .take_while(|(key, _)| key.asked_ms <= self.now_ms)
            .filter(|(_, flight)| {
                Self::hold_deadline(flight).is_some_and(|deadline| deadline <= self.now_ms)
            })
            .map(|(key, _)| *key)
            .collect();
        for key in overdue {
            // A34
            let flight = self
                .queue
                .remove(&key)
                .expect("divert_overdue: key just read is missing");
            assert!(
                flight.emergency.is_none(),
                "divert_overdue: {} is an emergency",
                flight.id
            );
            let at_ms = Self::hold_deadline(&flight)
                .expect("divert_overdue: an overdue flight has a deadline");
            assert!(
                key.priority == PRIORITY_NORMAL && at_ms <= self.now_ms,
                "divert_overdue: {} is not due at {at_ms} ms",
                flight.id
            );
            self.divert(flight, at_ms, DivertReason::HoldLimit, out);
        }
    }

    /// A description of the current state for display.
    ///
    /// # Panics
    /// Never: a `u64` always prints as 16 hexadecimal digits (A36).
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let snapshot = Snapshot {
            now_ms: self.now_ms,
            wind: self.wind,
            visibility: self.visibility,
            surface: self.surface,
            ground_stops: self
                .ground_stops
                .iter()
                .map(|(reason, scope)| GroundStopSnapshot {
                    reason: *reason,
                    scope: *scope,
                })
                .collect(),
            runways: (0..self.runways.len())
                .map(|r| {
                    let runway = &self.runways[r];
                    RunwaySnapshot {
                        name: self.config.runways[r].name(),
                        active_end: runway.active.then(|| self.end_name(r).to_owned()),
                        closures: runway.closures.keys().copied().collect(),
                        reopens_ms: runway.closures.values().copied().max(),
                        inspection_until_ms: (runway.inspection_until_ms > self.now_ms)
                            .then_some(runway.inspection_until_ms),
                        inspection_waits: runway.inspection_until_ms > self.now_ms
                            && runway.last_arrival.is_some_and(|l| {
                                let slot = l.slot(Kind::Arrival);
                                self.now_ms < l.at_ms + self.landing_occupancy_ms(r, &slot)
                            }),
                        standing: runway
                            .standing
                            .as_ref()
                            .filter(|s| s.from_ms <= self.now_ms && self.now_ms < s.until_ms)
                            .map(|s| StandingSnapshot {
                                flight: s.flight.clone(),
                                runway: s.end.clone(),
                            }),
                        mode: runway.mode,
                        approaches: runway
                            .approaches
                            .iter()
                            .map(|a| ApproachSnapshot {
                                flight: a.flight.id.clone(),
                                aircraft: aircraft(a.flight.aircraft).icao.to_owned(),
                                runway: self.end_name_of(r, a.high_end).to_owned(),
                                lands_ms: a.lands_ms,
                                emergency: a.flight.emergency,
                            })
                            .collect(),
                    }
                })
                .collect(),
            queue: self
                .queue
                .values()
                .map(|flight| QueuedFlight {
                    flight: flight.id.clone(),
                    kind: flight.kind,
                    aircraft: aircraft(flight.aircraft).icao.to_owned(),
                    ready_ms: flight.asked_ms,
                    emergency: flight.emergency,
                    diverts_ms: Self::hold_deadline(flight),
                })
                .collect(),
            ground: self.ground_snapshot(),
            stats: self.stats,
            fingerprint: format!("{:016x}", self.fingerprint()),
        };
        assert_eq!(snapshot.fingerprint.len(), 16);
        assert_eq!(snapshot.runways.len(), self.runways.len(), "snapshot");
        assert_eq!(snapshot.queue.len(), self.queue.len(), "snapshot");
        snapshot
    }

    /// A2, A4: every status is counted where it should be.
    fn check_counts(&self, on_approach: u64) {
        // A2, A4
        let mut counts = [0u64; 8];
        for status in self.flights.values() {
            let i = match status {
                FlightStatus::Queued(_) => 0,
                FlightStatus::Approach(_) => 1,
                FlightStatus::Landed => 2,
                FlightStatus::Departed => 3,
                FlightStatus::Diverted => 4,
                FlightStatus::AtStand => 5,
                FlightStatus::Linked => 6,
                FlightStatus::Cancelled => 7,
            };
            counts[i] += 1;
        }
        assert_eq!(
            on_approach,
            self.approach_count() as u64,
            "A2: approach count"
        );
        let stats = self.stats;
        let at_stands = self.ground.as_ref().map_or(0, |g| g.stands.len() as u64);
        let linked = self.queue.values().filter(|f| f.onward.is_some()).count()
            + self
                .runways
                .iter()
                .flat_map(|r| &r.approaches)
                .filter(|a| a.flight.onward.is_some())
                .count()
            + self.linked_on_ground();
        assert_eq!(counts[0], self.queue.len() as u64, "A2: queued count");
        assert_eq!(
            counts,
            [
                self.queue.len() as u64,
                on_approach,
                stats.landed,
                stats.departed,
                stats.diverted,
                at_stands,
                linked as u64,
                stats.cancelled,
            ],
            "A4: statuses do not match the stats"
        );
        // A44
        assert_eq!(
            stats.accepted,
            counts.iter().sum::<u64>(),
            "A44: accepted flights unaccounted for"
        );
        self.check_ground();
    }

    /// A41: no arrival holds, or flies an approach, with no runway it could
    /// use.
    fn check_stranded(&self) {
        assert!(self.now_ms <= MAX_TIME_MS, "A12: check_stranded clock");
        for flight in self.queue.values() {
            assert!(
                flight.kind == Kind::Departure
                    || flight.asked_ms > self.now_ms
                    || self.has_runway(flight.aircraft),
                "A41: {} holding with no runway it could use",
                flight.id
            );
        }
        for (r, runway) in self.runways.iter().enumerate() {
            for approach in &runway.approaches {
                assert!(
                    self.can_land(r, approach),
                    "A41: {} on approach with no runway it could use",
                    approach.flight.id
                );
            }
        }
    }

    /// Checks every rule that holds whenever the airport is at rest (A1 to
    /// A12 in `design/invariants.md`). Scans the whole state, so it runs
    /// after every [`Airport::apply`] only in debug builds or with the
    /// `paranoid` feature; tests may call it at any time.
    ///
    /// # Panics
    /// On the first rule found broken. Every one of them is a bug.
    pub fn check_invariants(&self) {
        let count = self.runways.len();
        // A1
        assert!((1..=MAX_RUNWAYS).contains(&count), "A1: {count} runways");
        assert_eq!(count, self.config.runways.len(), "A1");
        assert_eq!(count * count, self.relations.len(), "A1");
        assert!(
            self.queue.len() as u64 <= self.next_seq,
            "A3: fewer seqs than queued flights"
        );
        assert!(
            self.longest_gap_ms >= MIN_OCCUPANCY_MS,
            "A22: longest gap of {} ms",
            self.longest_gap_ms
        );

        // A2, A3, A5
        let mut seqs = Vec::with_capacity(self.queue.len());
        for (key, flight) in &self.queue {
            let id = &flight.id;
            assert_eq!(
                self.flights.get(id),
                Some(&FlightStatus::Queued(*key)),
                "A2: {id} queued at {key:?} but listed otherwise"
            );
            assert_eq!(key.priority, priority(flight.emergency), "A3: {id}");
            assert_eq!(key.asked_ms, flight.asked_ms, "A3: {id}");
            assert_eq!(key.seq, flight.seq, "A3: {id}");
            assert!(key.seq < self.next_seq, "A3: {id} has a future seq");
            assert!(
                flight.filed_ms <= flight.asked_ms && flight.asked_ms <= flight.ready_ms,
                "A3: {id} filed, asked and ready out of order"
            );
            seqs.push(key.seq);
            assert!(
                usize::from(flight.aircraft) < AIRCRAFT_TYPES.len(),
                "A5: {id} has no aircraft type"
            );
            assert!(
                self.could_ever_use_a_runway(flight.aircraft, flight.kind),
                "A5: {id} can never move"
            );
        }
        seqs.sort_unstable();
        assert!(
            seqs.windows(2).all(|w| w[0] < w[1]),
            "A3: a seq is used twice"
        );

        let on_approach = self.check_approaches();
        self.check_stranded();

        self.check_counts(on_approach);
        assert_eq!(
            self.stats.accepted,
            self.flights.len() as u64,
            "A4: accepted"
        );

        // A6
        assert!(self.wind.direction_deg < 360, "A6: wind {:?}", self.wind);

        // A7: every usable runway is in use, and no other.
        for r in 0..count {
            assert_eq!(
                self.runways[r].active,
                self.open_to_wind(r),
                "A7: runway {r} in use wrongly"
            );
        }

        self.check_clock_rules();
    }

    /// A2, A37, A38 for the planes on approach; returns how many there are.
    fn check_approaches(&self) -> u64 {
        let mut on_approach = 0u64;
        assert_eq!(self.runways.len(), self.config.runways.len(), "A1");
        for (r, runway) in self.runways.iter().enumerate() {
            for (i, approach) in runway.approaches.iter().enumerate() {
                let id = &approach.flight.id;
                on_approach += 1;
                assert_eq!(
                    self.flights.get(id),
                    Some(&FlightStatus::Approach(u8::try_from(r).expect("A1"))),
                    "A2: {id} on approach to runway {r} but listed otherwise"
                );
                assert_eq!(approach.flight.kind, Kind::Arrival, "A38: {id}");
                assert!(
                    runway.active,
                    "A38: {id} on approach to a runway not in use"
                );
                // A48: an approach to the end the runway has turned away
                // from has a tailwind it can land with, and lands before
                // every approach to the new end.
                assert!(
                    approach.high_end == runway.high_end
                        || (self
                            .wind
                            .tailwind_e4(self.config.runways[r].heading_deg, approach.high_end)
                            <= MAX_APPROACH_TAILWIND_KT * 10_000
                            && runway.approaches[..i]
                                .iter()
                                .all(|a| a.high_end == approach.high_end)),
                    "A48: {id} on approach to the old end of runway {r}"
                );
                // A49
                assert!(
                    approach.flight.emergency.is_some() || !self.arrivals_stopped(),
                    "A49: {id} on an ordinary approach while arrivals are stopped"
                );
                assert!(
                    approach.lands_ms >= approach.flight.ready_ms,
                    "A38: {id} lands before it is ready"
                );
                // A51
                assert!(
                    self.long_enough(
                        (r, approach.high_end),
                        approach.flight.aircraft,
                        Kind::Arrival
                    ),
                    "A51: {id} on approach to runway {r}, too short for it now"
                );
                let lead = self.approach_slot(r, approach);
                for later in &runway.approaches[i + 1..] {
                    assert!(
                        later.lands_ms
                            >= lead.at_ms
                                + self.gap_after(r, &lead, Kind::Arrival, later.flight.aircraft),
                        "A37: {} too close behind {id} on runway {r}",
                        later.flight.id
                    );
                }
            }
        }
        self.check_related_approaches();
        assert!(
            on_approach <= self.flights.len() as u64,
            "A2: more approaches than flights"
        );
        on_approach
    }

    /// A37 across runways: approaches to two related runways are as far
    /// apart as their relation needs.
    fn check_related_approaches(&self) {
        let count = self.runways.len();
        assert_eq!(count * count, self.relations.len(), "A1");
        for (r, c) in (0..count).flat_map(|r| (0..count).map(move |c| (r, c))) {
            if r == c || self.relation(r, c) == Relation::Independent {
                continue;
            }
            for lead in &self.runways[r].approaches {
                let slot = self.approach_slot(r, lead);
                for later in &self.runways[c].approaches {
                    assert!(
                        later.lands_ms < lead.lands_ms
                            || later.lands_ms
                                >= lead.lands_ms
                                    + self.pair_gap(
                                        r,
                                        &slot,
                                        c,
                                        Kind::Arrival,
                                        later.flight.aircraft
                                    ),
                        "A37: {} too close behind {} on runway {r}",
                        later.flight.id,
                        lead.flight.id
                    );
                }
            }
        }
    }

    /// The part of [`Airport::check_invariants`] that the passing of time
    /// alone could break (A8, A10, A12).
    fn check_clock_rules(&self) {
        // A49
        assert!(
            !self.arrivals_stopped()
                || self
                    .runways
                    .iter()
                    .flat_map(|r| &r.approaches)
                    .all(|a| a.flight.emergency.is_some()),
            "A49: an ordinary approach while arrivals are stopped"
        );
        // A8, A38, A42
        for (r, runway) in self.runways.iter().enumerate() {
            assert!(
                runway.closures.values().all(|until| *until > self.now_ms),
                "A42: a closure of runway {r} has not ended on time"
            );
            if let Some(first) = runway.approaches.first() {
                assert!(
                    first.lands_ms > self.now_ms,
                    "A38: {} due on runway {r} but not landed",
                    first.flight.id
                );
            }
            for last in [runway.last_arrival, runway.last_departure]
                .into_iter()
                .flatten()
            {
                assert!(
                    last.at_ms <= self.now_ms,
                    "A8: runway {r} used in the future"
                );
            }
        }

        // A10: nobody still waiting who should have diverted. Ordinary
        // flights sort last. One filed just now with no time to hold is
        // decided at the next tick.
        let first_normal = QueueKey {
            priority: PRIORITY_NORMAL,
            asked_ms: 0,
            seq: 0,
        };
        for flight in self.queue.range(first_normal..).map(|(_, f)| f) {
            assert!(
                Self::hold_deadline(flight).is_none_or(
                    |d| d > self.now_ms || (d == self.now_ms && flight.filed_ms == self.now_ms)
                ),
                "A10: {} overdue but still queued",
                flight.id
            );
        }

        // A12
        assert!(self.now_ms <= MAX_TIME_MS, "A12: clock past the cap");
    }

    /// Checks what one `apply` may change (A11, A13).
    #[cfg(any(debug_assertions, feature = "paranoid"))]
    fn check_apply(&self, before: &Before, command: &Command, out: &[Output]) {
        // A11
        assert!(self.now_ms >= before.now_ms, "A11: clock went back");
        if !matches!(command, Command::AdvanceTime { .. }) {
            assert_eq!(
                self.now_ms, before.now_ms,
                "A11: clock moved without AdvanceTime"
            );
        }
        assert!(self.next_seq >= before.next_seq, "A11: next_seq fell");
        let (a, b) = (self.stats, before.stats);
        assert!(
            a.accepted >= b.accepted
                && a.landed >= b.landed
                && a.departed >= b.departed
                && a.diverted >= b.diverted
                && a.cancelled >= b.cancelled
                && a.rejected >= b.rejected
                && a.arrival_delay_ms >= b.arrival_delay_ms
                && a.departure_delay_ms >= b.departure_delay_ms,
            "A11: a counter fell"
        );
        for (r, until) in before.inspection_until_ms.iter().enumerate() {
            assert!(
                self.runways[r].inspection_until_ms >= *until,
                "A11: inspection on runway {r} cut short"
            );
        }
        // A13
        for output in out {
            let at_ms = match output {
                Output::Landed {
                    at_ms, vacated_ms, ..
                }
                | Output::Departed {
                    at_ms, vacated_ms, ..
                } => {
                    assert!(vacated_ms > at_ms, "A13: {output:?}");
                    assert!(
                        *at_ms >= before.now_ms,
                        "A13: decided in the past: {output:?}"
                    );
                    *at_ms
                }
                Output::Accepted { at_ms, .. }
                | Output::Rejected { at_ms, .. }
                | Output::Diverted { at_ms, .. }
                | Output::WentAround { at_ms, .. }
                | Output::EmergencyDeclared { at_ms, .. }
                | Output::RunwayClosed { at_ms, .. }
                | Output::RunwayOpened { at_ms, .. }
                | Output::ActiveRunways { at_ms, .. }
                | Output::WindChanged { at_ms, .. }
                | Output::ConditionsChanged { at_ms, .. }
                | Output::GroundStopStarted { at_ms, .. }
                | Output::GroundStopLifted { at_ms, .. }
                | Output::Parked { at_ms, .. }
                | Output::WaitingForGate { at_ms, .. }
                | Output::LeftGate { at_ms, .. }
                | Output::Cancelled { at_ms, .. }
                | Output::RunwayModeChanged { at_ms, .. }
                | Output::GatesChanged { at_ms, .. } => *at_ms,
                Output::GateAssigned {
                    at_ms,
                    parks_ms: ready_ms,
                    ..
                }
                | Output::PushedBack {
                    at_ms, ready_ms, ..
                }
                | Output::Rerouted {
                    at_ms, ready_ms, ..
                } => {
                    assert!(
                        ready_ms >= at_ms && *at_ms >= before.now_ms,
                        "A13: {output:?}"
                    );
                    *at_ms
                }
                Output::RunwayInspection { from_ms, .. } => *from_ms,
                Output::ApproachStarted {
                    at_ms, lands_ms, ..
                } => {
                    assert!(
                        lands_ms >= at_ms && *at_ms >= before.now_ms,
                        "A13: {output:?}"
                    );
                    *at_ms
                }
            };
            if !matches!(output, Output::RunwayInspection { .. }) {
                assert!(
                    at_ms <= self.now_ms,
                    "A13: output in the future: {output:?}"
                );
            }
        }
    }
}

/// See [`Airport::snapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The current simulated time.
    pub now_ms: Ms,
    /// The current wind.
    pub wind: Wind,
    /// How far pilots can see.
    #[serde(default)]
    pub visibility: Visibility,
    /// Whether the runways are wet.
    #[serde(default)]
    pub surface: Surface,
    /// The ground stops in force; empty when movements may run.
    pub ground_stops: Vec<GroundStopSnapshot>,
    /// Every runway, in configuration order.
    pub runways: Vec<RunwaySnapshot>,
    /// Waiting flights, front of the queue first.
    pub queue: Vec<QueuedFlight>,
    /// Gates and the planes on the ground, at an airport that has them.
    #[serde(default)]
    pub ground: Option<GroundSnapshot>,
    /// Running totals since time zero.
    pub stats: Stats,
    /// The state fingerprint as 16 hexadecimal digits.
    pub fingerprint: String,
}

/// One ground stop in a [`Snapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundStopSnapshot {
    /// Why movements are stopped.
    pub reason: Reason,
    /// Which movements are stopped.
    pub scope: StopScope,
}

/// One runway in a [`Snapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunwaySnapshot {
    /// The full name, e.g. `09L/27R`.
    pub name: String,
    /// The direction in use, or `None` if the runway is not in use.
    pub active_end: Option<String>,
    /// Reasons the runway is closed; empty when it is open.
    pub closures: Vec<Reason>,
    /// When the last of its closures ends, if it is closed.
    pub reopens_ms: Option<Ms>,
    /// End of a mayday inspection still under way, if any.
    pub inspection_until_ms: Option<Ms>,
    /// Whether the plane that is to be followed by that inspection is still
    /// on the runway.
    #[serde(default)]
    pub inspection_waits: bool,
    /// The flight standing on it now after a mayday landing, if any.
    #[serde(default)]
    pub standing: Option<StandingSnapshot>,
    /// What it is used for.
    pub mode: RunwayMode,
    /// Planes on final approach to this runway, first to land first.
    pub approaches: Vec<ApproachSnapshot>,
}

/// A plane standing on a runway after a mayday landing in a [`Snapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingSnapshot {
    /// The flight identifier.
    pub flight: String,
    /// The runway direction it landed in, e.g. `27L`.
    pub runway: String,
}

/// One plane on final approach in a [`Snapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApproachSnapshot {
    /// The flight identifier.
    pub flight: String,
    /// ICAO type designator, e.g. `A320`.
    pub aircraft: String,
    /// The runway direction it is landing on, e.g. `27L`.
    pub runway: String,
    /// When it will cross the threshold.
    pub lands_ms: Ms,
    /// The emergency it has declared, if any.
    pub emergency: Option<Emergency>,
}

/// The ground in a [`Snapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundSnapshot {
    /// Every terminal, in configuration order.
    pub terminals: Vec<TerminalSnapshot>,
    /// Planes clear of the runway waiting for a gate, first in line first.
    pub waiting: Vec<String>,
    /// Departures not yet pushed back, first to leave first.
    pub stands: Vec<StandSnapshot>,
}

/// One terminal in a [`Snapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalSnapshot {
    /// The terminal's name.
    pub name: String,
    /// Gates 1 to this are open.
    pub open: u16,
    /// Every gate holding a plane, lowest number first.
    pub gates: Vec<GateSnapshot>,
}

/// One gate holding a plane in a [`Snapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateSnapshot {
    /// The gate number, from 1.
    pub gate: u16,
    /// The flight that landed.
    pub flight: String,
    /// When it reaches, or reached, the gate.
    pub parks_ms: Ms,
    /// When it leaves: when its onward flight is due to push back, if it
    /// has one.
    pub leaves_ms: Ms,
    /// The flight it leaves as, if any.
    pub onward: Option<String>,
}

/// One departure at its stand in a [`Snapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandSnapshot {
    /// The flight identifier.
    pub flight: String,
    /// ICAO type designator, e.g. `A320`.
    pub aircraft: String,
    /// When it asked to push back.
    pub leaves_ms: Ms,
}

/// One waiting flight in a [`Snapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedFlight {
    /// The flight identifier.
    pub flight: String,
    /// Landing or taking off.
    pub kind: Kind,
    /// ICAO type designator, e.g. `A320`.
    pub aircraft: String,
    /// The time the flight asked for, or the time it asked if that was
    /// later. It cannot move before this, nor, after a go-around, before
    /// it has flown round.
    pub ready_ms: Ms,
    /// The emergency it has declared, if any.
    pub emergency: Option<Emergency>,
    /// When it diverts if it has not started its approach by then: the end
    /// of its holding time, for an ordinary arrival that has one.
    #[serde(default)]
    pub diverts_ms: Option<Ms>,
}
