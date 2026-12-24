//! What happens between landing and take-off: taxiing in, gates, the line
//! for a gate, turnarounds, pushback and the taxi out to a runway. All of it
//! is off unless the configuration has `ground`.
//!
//! An arrival takes a gate when it is clear of the runway, or joins one line
//! for the whole airport if none is free. The gate is at the nearest terminal
//! or, where the airport has a table of taxi distances, the emptiest. It parks after taxiing there,
//! stays for the turnaround and then leaves, freeing the gate. A departure
//! waits at its stand until the time it asked for, then pushes back and is
//! given the runway that costs least: its taxi time plus a minute for each
//! departure already heading there. It may use only that runway; if the
//! runway goes out of use it taxis on to another.
//!
//! An arrival with an onward flight turns round at its gate instead: once
//! parked, the onward departure waits at that gate until the later of the
//! time it asked for and the end of the turnaround, and holds the gate until
//! it pushes back.

use std::collections::BTreeMap;

use super::{
    Airport, Flight, FlightStatus, GateSnapshot, GroundSnapshot, Kind, Route, RunwayEnd,
    StandSnapshot, TerminalSnapshot, runway_end,
};
use crate::Ms;
use crate::command::Output;
use crate::config::MAX_RUNWAYS;
use crate::data::{
    MAX_GATES, MAX_POSITION_M, MAX_REACH_M, MAX_TAXI_MS, MAX_TERMINALS, MIN_TURNAROUND_MS,
    RUNWAY_QUEUE_PENALTY_MS, START_UP_MS, aircraft,
};

/// The flight an arrival leaves as.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Turnaround {
    /// The onward departure's identifier.
    pub(super) flight: String,
    /// The earliest it may push back.
    pub(super) earliest_ms: Ms,
    /// The aircraft type, the arrival's.
    pub(super) aircraft: u16,
}
use crate::layout::{Point, exit_point, taxi_ms, taxi_time_ms, thresholds};

/// Somewhere a taxi starts or ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Place {
    /// Where a landing on this end leaves the runway, and whether it is a
    /// jet.
    Exit(RunwayEnd, bool),
    /// The terminal at this position.
    Terminal(usize),
    /// Where a take-off from this end starts.
    Start(RunwayEnd),
}

/// The position of `end` in a table of taxi distances.
fn row(end: RunwayEnd) -> usize {
    let row = 2 * usize::from(end.runway) + usize::from(end.high_end);
    assert!(row < 2 * MAX_RUNWAYS, "row: {end:?}");
    row
}

/// A plane at, or taxiing to, a gate.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Occupant {
    pub(super) flight: String,
    /// When it reaches the gate.
    pub(super) parks_ms: Ms,
    /// Whether it has reached it.
    pub(super) parked: bool,
    /// When it leaves, freeing the gate. With an onward flight, when that
    /// flight is due to push back; the gate is freed when it does.
    pub(super) leaves_ms: Ms,
    /// The flight it leaves as, if any.
    pub(super) onward: Option<Turnaround>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct TerminalState {
    /// Gates 1 to `open` are open.
    pub(super) open: u16,
    /// The plane holding each gate, by gate number. A closed gate can still
    /// hold the plane that was there when it closed.
    pub(super) gates: BTreeMap<u16, Occupant>,
}

/// An arrival still on the runway it landed on, or waiting for a gate.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Taxiing {
    pub(super) flight: String,
    /// Where it leaves the runway it landed on.
    pub(super) exit: Place,
    /// When it is clear of the runway.
    pub(super) vacated_ms: Ms,
    /// Whether it has been told to wait for a gate.
    pub(super) told: bool,
    /// The flight it leaves as, if any.
    pub(super) onward: Option<Turnaround>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Ground {
    pub(super) terminals: Vec<TerminalState>,
    /// Arrivals still rolling out, in the order they are clear.
    pub(super) rolling: Vec<Taxiing>,
    /// Arrivals waiting for a gate, first come first.
    pub(super) line: Vec<Taxiing>,
    /// Departures not yet pushed back, by the time they asked to leave and
    /// their `seq`.
    pub(super) stands: BTreeMap<(Ms, u64), Flight>,
}

impl Ground {
    pub(super) fn new(open: impl Iterator<Item = u16>) -> Self {
        let terminals: Vec<TerminalState> = open
            .map(|open| TerminalState {
                open,
                gates: BTreeMap::new(),
            })
            .collect();
        // G1: `validate` allowed this many terminals with this many gates.
        assert!(
            !terminals.is_empty() && terminals.len() <= MAX_TERMINALS,
            "Ground::new: {} terminals",
            terminals.len()
        );
        assert!(
            terminals.iter().all(|t| t.open >= 1 && t.open <= MAX_GATES),
            "Ground::new: a terminal opens with no gates or too many"
        );
        Self {
            terminals,
            rolling: Vec::new(),
            line: Vec::new(),
            stands: BTreeMap::new(),
        }
    }

    /// The lowest open gate of terminal `t` that holds no plane.
    fn free_gate(&self, t: usize) -> Option<u16> {
        assert!(
            t < self.terminals.len(),
            "free_gate: terminal {t} of {}",
            self.terminals.len()
        );
        let terminal = &self.terminals[t];
        let gate = (1..=terminal.open).find(|n| !terminal.gates.contains_key(n));
        // G2
        assert!(
            gate.is_none_or(|n| n >= 1 && n <= terminal.open && terminal.open <= MAX_GATES),
            "free_gate: gate {gate:?} of {}",
            terminal.open
        );
        gate
    }

    /// How many of the open gates of terminal `t` hold a plane, and how many
    /// are open.
    fn gates_in_use(&self, t: usize) -> (u64, u64) {
        assert!(t < self.terminals.len(), "gates_in_use: terminal {t}");
        let terminal = &self.terminals[t];
        let held = terminal.gates.range(..=terminal.open).count() as u64;
        assert!(
            held <= u64::from(terminal.open),
            "gates_in_use: {held} of {} gates",
            terminal.open
        );
        (held, u64::from(terminal.open))
    }

    pub(super) fn has_free_gate(&self) -> bool {
        assert!(
            self.terminals.len() <= MAX_TERMINALS,
            "has_free_gate: {} terminals",
            self.terminals.len()
        );
        let free = (0..self.terminals.len()).any(|t| self.free_gate(t).is_some());
        assert!(
            !free || self.terminals.iter().any(|t| t.open > 0),
            "has_free_gate: a gate is free at terminals with none open"
        );
        free
    }
}

impl Airport {
    fn ground(&self) -> &Ground {
        self.ground
            .as_ref()
            .expect("ground: called at an airport without gates")
    }

    fn ground_mut(&mut self) -> &mut Ground {
        self.ground
            .as_mut()
            .expect("ground: called at an airport without gates")
    }

    fn terminal_point(&self, t: usize) -> Point {
        let terminals = &self
            .config
            .ground
            .as_ref()
            .expect("terminal_point: no ground")
            .terminals;
        assert!(
            t < terminals.len(),
            "terminal_point: terminal {t} of {}",
            terminals.len()
        );
        let (x, y) = terminals[t].position_m;
        let point = (i64::from(x), i64::from(y));
        assert!(
            point.0.abs() <= i64::from(MAX_POSITION_M)
                && point.1.abs() <= i64::from(MAX_POSITION_M),
            "terminal_point: {point:?} is outside the airport"
        );
        point
    }

    /// Where `place` is on the ground.
    fn point_of(&self, place: Place) -> Point {
        let runway = |end: RunwayEnd| &self.config.runways[usize::from(end.runway)];
        let point = match place {
            Place::Exit(end, jet) => exit_point(runway(end), end.high_end, jet),
            Place::Terminal(t) => Some(self.terminal_point(t)),
            Place::Start(end) => {
                thresholds(runway(end)).map(|(low, high)| if end.high_end { high } else { low })
            }
        };
        let point = point.expect("G0: an airport with gates has runway positions");
        assert!(
            point.0.unsigned_abs().max(point.1.unsigned_abs()) <= MAX_REACH_M,
            "point_of: {place:?} at {point:?}, outside the airport"
        );
        point
    }

    /// How long a taxi from `from` to `to` takes at this airport.
    fn taxi_time(&self, from: Place, to: Place) -> Ms {
        let ground = self.config.ground.as_ref();
        let ground = ground.expect("taxi_time: no ground");
        let ms = if let Some(table) = &ground.taxi {
            taxi_time_ms(u64::from(match (from, to) {
                (Place::Exit(end, _), Place::Terminal(t)) => table.to_terminals_m[row(end)][t],
                (Place::Terminal(t), Place::Start(end)) => table.to_ends_m[t][row(end)],
                (Place::Start(from), Place::Start(to)) => table.between_ends_m[row(from)][row(to)],
                _ => panic!("taxi_time: nothing taxis from {from:?} to {to:?}"),
            }))
        } else {
            let (start, end) = (self.point_of(from), self.point_of(to));
            let ms = taxi_ms(start, end, ground.detour_m);
            assert!(
                ms > 0 || (start == end && ground.detour_m == 0),
                "taxi_time: no time from {from:?} to {to:?}"
            );
            ms
        };
        assert!(
            ms <= MAX_TAXI_MS,
            "taxi_time: {ms} ms from {from:?} to {to:?}"
        );
        ms
    }

    /// Where a take-off on runway `r` starts: the end in use.
    fn start_of(&self, r: usize) -> RunwayEnd {
        assert!(
            r < self.runways.len(),
            "start_of: runway {r} of {}",
            self.runways.len()
        );
        runway_end(r, self.runways[r].high_end)
    }

    /// An arrival that has just landed rolls out until `vacated_ms`, when it
    /// leaves the runway at `exit`.
    pub(super) fn roll_out(
        &mut self,
        id: &str,
        exit: Place,
        vacated_ms: Ms,
        onward: Option<Turnaround>,
    ) {
        assert!(
            vacated_ms > self.now_ms,
            "roll_out: {id} is clear at {vacated_ms} ms, now {} ms",
            self.now_ms
        );
        assert!(
            matches!(exit, Place::Exit(..)),
            "roll_out: {id} leaves the runway at {exit:?}"
        );
        assert!(
            self.flights.get(id) == Some(&FlightStatus::Landed),
            "roll_out: {id} rolls out but is not landed"
        );
        let ground = self.ground_mut();
        let i = ground
            .rolling
            .partition_point(|t| t.vacated_ms <= vacated_ms);
        ground.rolling.insert(
            i,
            Taxiing {
                flight: id.to_owned(),
                exit,
                vacated_ms,
                told: false,
                onward,
            },
        );
        assert!(
            ground
                .rolling
                .windows(2)
                .all(|w| w[0].vacated_ms <= w[1].vacated_ms),
            "roll_out: rolling out of order"
        );
    }

    /// A departure asks to leave its stand at `leaves_ms`.
    pub(super) fn wait_at_stand(&mut self, flight: Flight, leaves_ms: Ms) {
        let key = (leaves_ms, flight.seq);
        let id = flight.id.clone();
        assert!(
            flight.kind == Kind::Departure && flight.seq < self.next_seq,
            "wait_at_stand: {id} is not a numbered departure"
        );
        assert!(
            flight.asked_ms == leaves_ms && flight.due_ms <= leaves_ms,
            "wait_at_stand: {id} leaves at {leaves_ms} but asked {} ms",
            flight.asked_ms
        );
        let previous = self.flights.insert(id.clone(), FlightStatus::AtStand);
        assert!(previous.is_none(), "wait_at_stand: {id} was {previous:?}");
        assert!(
            self.ground_mut().stands.insert(key, flight).is_none(),
            "wait_at_stand: {id} collided at {key:?}"
        );
    }

    /// Everything on the ground due now, in order: planes park, planes
    /// leave gates, planes clear of the runway join the line, the line takes
    /// free gates, and departures push back.
    pub(super) fn ground_step(&mut self, out: &mut Vec<Output>) {
        if self.ground.is_none() {
            return;
        }
        self.park_due(out);
        self.leave_due(out);
        self.clear_runways();
        self.seat_line(out);
        self.push_back_due(out);
        // A40
        assert!(
            self.ground().line.is_empty() || !self.ground().has_free_gate(),
            "ground_step: a plane waits while a gate is free"
        );
        assert!(
            self.ground()
                .rolling
                .first()
                .is_none_or(|t| t.vacated_ms > self.now_ms),
            "ground_step: an arrival is still on a runway it has cleared"
        );
    }

    fn park_due(&mut self, out: &mut Vec<Output>) {
        let now_ms = self.now_ms;
        let names: Vec<String> = self
            .config
            .ground
            .iter()
            .flat_map(|g| g.terminals.iter().map(|t| t.name.clone()))
            .collect();
        assert!(
            names.len() == self.ground().terminals.len(),
            "park_due: {} names for {} terminals",
            names.len(),
            self.ground().terminals.len()
        );
        let mut onwards = Vec::new();
        for (t, terminal) in self.ground_mut().terminals.iter_mut().enumerate() {
            for (gate, occupant) in &mut terminal.gates {
                if !occupant.parked && occupant.parks_ms <= now_ms {
                    // G3: the loop stops at every parking time.
                    assert_eq!(
                        occupant.parks_ms, now_ms,
                        "park_due: {} late",
                        occupant.flight
                    );
                    occupant.parked = true;
                    out.push(Output::Parked {
                        flight: occupant.flight.clone(),
                        terminal: names[t].clone(),
                        gate: *gate,
                        at_ms: now_ms,
                    });
                    if let Some(onward) = &occupant.onward {
                        occupant.leaves_ms = occupant.leaves_ms.max(onward.earliest_ms);
                        onwards.push((onward.clone(), occupant.leaves_ms));
                    }
                }
            }
        }
        assert!(
            onwards.len() <= self.flights.len(),
            "park_due: {} onward flights boarding, {} flights known",
            onwards.len(),
            self.flights.len()
        );
        for (onward, leaves_ms) in onwards {
            self.board(onward, leaves_ms);
        }
    }

    /// The onward flight of a plane that has just parked waits at its gate
    /// to push back at `leaves_ms`.
    fn board(&mut self, onward: Turnaround, leaves_ms: Ms) {
        // A43
        assert!(
            leaves_ms >= onward.earliest_ms && leaves_ms > self.now_ms,
            "board: {} leaves at {leaves_ms}",
            onward.flight
        );
        let seq = self.next_seq;
        self.next_seq += 1;
        let flight = Flight {
            id: onward.flight,
            kind: Kind::Departure,
            aircraft: onward.aircraft,
            filed_ms: self.now_ms,
            asked_ms: leaves_ms,
            ready_ms: leaves_ms,
            seq,
            emergency: None,
            stops_ms: 0,
            route: Route::Any,
            due_ms: onward.earliest_ms,
            onward: None,
            hold_ms: None,
        };
        let key = (leaves_ms, seq);
        let id = flight.id.clone();
        assert!(
            seq < self.next_seq && flight.due_ms <= flight.ready_ms,
            "board: {id} numbered {seq} of {}",
            self.next_seq
        );
        let previous = self.flights.insert(id.clone(), FlightStatus::AtStand);
        assert_eq!(previous, Some(FlightStatus::Linked), "board: {id}");
        assert!(
            self.ground_mut().stands.insert(key, flight).is_none(),
            "board: {id} collided at {key:?}"
        );
    }

    /// The terminal and gate where onward flight `id` waits, if it does.
    fn gate_of(&self, id: &str) -> Option<(usize, u16)> {
        let found = self
            .ground()
            .terminals
            .iter()
            .enumerate()
            .find_map(|(t, terminal)| {
                terminal.gates.iter().find_map(|(gate, o)| {
                    let held = o.onward.as_ref().is_some_and(|n| n.flight == id);
                    held.then_some((t, *gate))
                })
            });
        assert!(
            found.is_none_or(|(t, gate)| t < self.ground().terminals.len()
                && self.ground().terminals[t].gates.contains_key(&gate)),
            "gate_of: {id} found at a gate that does not exist"
        );
        // A43
        assert!(
            found.is_none_or(|(t, gate)| self.ground().terminals[t].gates[&gate].parked),
            "gate_of: {id} boards a plane not yet parked"
        );
        found
    }

    /// Arrivals on the ground or at a gate whose onward flight has not yet
    /// been boarded (part of A4).
    pub(super) fn linked_on_ground(&self) -> usize {
        let Some(ground) = &self.ground else { return 0 };
        let taxiing = ground
            .rolling
            .iter()
            .chain(&ground.line)
            .filter(|t| t.onward.is_some())
            .count();
        let gated = ground
            .terminals
            .iter()
            .flat_map(|t| t.gates.values())
            .filter(|o| o.onward.is_some() && !o.parked)
            .count();
        assert!(taxiing + gated <= self.flights.len(), "linked_on_ground");
        taxiing + gated
    }

    fn leave_due(&mut self, out: &mut Vec<Output>) {
        let now_ms = self.now_ms;
        let names: Vec<String> = self
            .config
            .ground
            .iter()
            .flat_map(|g| g.terminals.iter().map(|t| t.name.clone()))
            .collect();
        assert!(
            names.len() == self.ground().terminals.len(),
            "leave_due: {} names for {} terminals",
            names.len(),
            self.ground().terminals.len()
        );
        for (t, terminal) in self.ground_mut().terminals.iter_mut().enumerate() {
            let due: Vec<u16> = terminal
                .gates
                .iter()
                .filter(|(_, o)| o.onward.is_none() && o.leaves_ms <= now_ms)
                .map(|(gate, _)| *gate)
                .collect();
            for gate in due {
                let occupant = terminal
                    .gates
                    .remove(&gate)
                    .expect("leave_due: gate just read");
                // G3
                assert!(
                    occupant.parked && occupant.leaves_ms == now_ms,
                    "leave_due: {} leaves unparked or late",
                    occupant.flight
                );
                out.push(Output::LeftGate {
                    flight: occupant.flight,
                    terminal: names[t].clone(),
                    gate,
                    at_ms: now_ms,
                });
            }
        }
    }

    /// Arrivals now clear of the runway join the back of the line.
    fn clear_runways(&mut self) {
        let now_ms = self.now_ms;
        let ground = self.ground_mut();
        let clear = ground.rolling.partition_point(|t| t.vacated_ms <= now_ms);
        let cleared: Vec<Taxiing> = ground.rolling.drain(..clear).collect();
        // G3
        assert!(
            cleared.iter().all(|t| t.vacated_ms == now_ms),
            "clear_runways: an arrival cleared late"
        );
        assert!(
            ground.rolling.first().is_none_or(|t| t.vacated_ms > now_ms),
            "clear_runways: an arrival is left rolling out after its time"
        );
        ground.line.extend(cleared);
    }

    /// The terminal and gate a plane leaving a runway at `from` should go to,
    /// and how long the taxi takes, if a gate is free: at the terminal with
    /// the shortest taxi or, where the airport has a table of taxi
    /// distances, the one with the smallest share of its open gates in use,
    /// then the shortest taxi.
    fn choose_gate(&self, from: Place) -> Option<(Ms, usize, u16)> {
        let ground = self.ground();
        let by_share = self
            .config
            .ground
            .as_ref()
            .is_some_and(|g| g.taxi.is_some());
        let free = (0..ground.terminals.len()).filter_map(|t| {
            let gate = ground.free_gate(t)?;
            Some((self.taxi_time(from, Place::Terminal(t)), t, gate))
        });
        let best = if by_share {
            free.min_by(|a, b| {
                let (held, open) = ground.gates_in_use(a.1);
                let (other_held, other_open) = ground.gates_in_use(b.1);
                (held * other_open).cmp(&(other_held * open)).then(a.cmp(b))
            })
        } else {
            free.min()
        };
        // A40
        assert_eq!(
            best.is_some(),
            ground.has_free_gate(),
            "choose_gate: {best:?}"
        );
        assert!(
            best.is_none_or(|(taxi, t, gate)| taxi <= MAX_TAXI_MS
                && gate >= 1
                && gate <= ground.terminals[t].open),
            "choose_gate: {best:?} is too far or not open"
        );
        best
    }

    /// The front of the line takes free gates, each the best for it. Those
    /// still waiting that have not been told so are told.
    pub(super) fn seat_line(&mut self, out: &mut Vec<Output>) {
        let turnaround_ms = self
            .config
            .ground
            .as_ref()
            .expect("seat_line: no ground")
            .turnaround_ms;
        // G1
        assert!(
            turnaround_ms >= MIN_TURNAROUND_MS,
            "seat_line: turnaround of {turnaround_ms} ms"
        );
        while !self.ground().line.is_empty() {
            let from = self.ground().line[0].exit;
            let Some((taxi, t, gate)) = self.choose_gate(from) else {
                break;
            };
            let now_ms = self.now_ms;
            let name = self
                .config
                .ground
                .as_ref()
                .map(|g| g.terminals[t].name.clone());
            let ground = self.ground_mut();
            let plane = ground.line.remove(0);
            let parks_ms = now_ms + taxi;
            assert!(
                parks_ms >= now_ms && plane.vacated_ms <= now_ms,
                "seat_line: {} parks at {parks_ms} ms, now {now_ms} ms",
                plane.flight
            );
            out.push(Output::GateAssigned {
                flight: plane.flight.clone(),
                terminal: name.expect("seat_line: no ground"),
                gate,
                at_ms: now_ms,
                parks_ms,
            });
            let occupant = Occupant {
                flight: plane.flight,
                parks_ms,
                parked: false,
                leaves_ms: parks_ms + turnaround_ms,
                onward: plane.onward,
            };
            assert!(
                ground.terminals[t].gates.insert(gate, occupant).is_none(),
                "seat_line: gate {gate} of terminal {t} already held"
            );
        }
        let now_ms = self.now_ms;
        for plane in &mut self.ground_mut().line {
            if !plane.told {
                plane.told = true;
                out.push(Output::WaitingForGate {
                    flight: plane.flight.clone(),
                    at_ms: now_ms,
                });
            }
        }
        // A40
        assert!(
            self.ground().line.is_empty() || !self.ground().has_free_gate(),
            "seat_line: a plane waits while a gate is free"
        );
        self.park_due(out);
    }

    /// Whether a departure of type `index` may take off from runway `r` now.
    fn takes_off(&self, r: usize, index: u16, emergency: bool) -> bool {
        assert!(r < self.runways.len(), "takes_off: runway {r}");
        let runway = &self.runways[r];
        runway.active
            && self.long_enough((r, runway.high_end), index, Kind::Departure)
            && runway.mode.admits(false, emergency)
    }

    /// Whether a departure of type `index` may take off from any runway now.
    fn has_take_off_runway(&self, index: u16, emergency: bool) -> bool {
        (0..self.runways.len()).any(|r| self.takes_off(r, index, emergency))
    }

    /// The runway a departure of type `index` at `from` should taxi to, and
    /// how long the taxi takes: the active, long-enough runway with the
    /// least taxi time plus [`RUNWAY_QUEUE_PENALTY_MS`] for each departure
    /// already given it. Ties go to the runway listed first.
    fn choose_runway(&self, index: u16, from: Place, emergency: bool) -> Option<(usize, Ms)> {
        assert!(
            self.runways.len() == self.config.runways.len(),
            "choose_runway: {} runway states for {} configured",
            self.runways.len(),
            self.config.runways.len()
        );
        let mut given = vec![0u64; self.runways.len()];
        for flight in self.queue.values() {
            if let Route::Runway(end) = flight.route {
                given[usize::from(end.runway)] += 1;
            }
        }
        let can_use = |r: usize| self.takes_off(r, index, emergency);
        let best = (0..self.runways.len())
            .filter(|&r| can_use(r))
            .map(|r| {
                let taxi = self.taxi_time(from, Place::Start(self.start_of(r)));
                (taxi + given[r] * RUNWAY_QUEUE_PENALTY_MS, r, taxi)
            })
            .min()?;
        let (_, r, taxi) = best;
        assert!(
            r < self.runways.len() && taxi <= MAX_TAXI_MS,
            "choose_runway: runway {r} at {taxi} ms"
        );
        // A45 at the point of decision.
        assert!(can_use(r), "choose_runway: chose runway {r}");
        assert!(
            given.iter().sum::<u64>() <= self.queue.len() as u64,
            "choose_runway: more departures given runways than queued"
        );
        Some((r, taxi))
    }

    /// Departures whose time to leave has come push back, if some runway can
    /// take them and departures are not stopped; the rest stay at their
    /// stands.
    pub(super) fn push_back_due(&mut self, out: &mut Vec<Output>) {
        if self.ground.is_none() || self.departures_stopped() {
            return;
        }
        let now_ms = self.now_ms;
        let due: Vec<(Ms, u64)> = self
            .ground()
            .stands
            .range(..=(now_ms, u64::MAX))
            .map(|(key, _)| *key)
            .collect();
        let mut freed = false;
        for key in due {
            assert!(
                key.0 <= now_ms,
                "push_back_due: {key:?} is not due at {now_ms} ms"
            );
            let stand = &self.ground().stands[&key];
            let index = stand.aircraft;
            let gate = self.gate_of(&stand.id);
            let from = Place::Terminal(gate.map_or(0, |(t, _)| t));
            let Some((r, taxi)) = self.choose_runway(index, from, false) else {
                continue;
            };
            let mut flight = self
                .ground_mut()
                .stands
                .remove(&key)
                .expect("push_back_due: key just read");
            assert!(
                taxi <= MAX_TAXI_MS && r < self.runways.len(),
                "push_back_due: {} taxis {taxi} ms to runway {r}",
                flight.id
            );
            let ready_ms = now_ms + START_UP_MS + taxi;
            flight.filed_ms = now_ms;
            flight.asked_ms = ready_ms;
            flight.ready_ms = ready_ms;
            flight.due_ms = if gate.is_some() {
                flight.due_ms + START_UP_MS + taxi
            } else {
                ready_ms
            };
            flight.route = Route::Runway(self.start_of(r));
            assert!(flight.kind == Kind::Departure && ready_ms > now_ms);
            assert!(flight.due_ms <= ready_ms, "push_back_due: due after ready");
            if let Some((t, gate)) = gate {
                self.leave_gate(t, gate, &flight.id, out);
                freed = true;
            }
            out.push(Output::PushedBack {
                flight: flight.id.clone(),
                runway: self.end_name(r).to_owned(),
                at_ms: now_ms,
                ready_ms,
            });
            self.requeue(flight);
        }
        if freed {
            self.seat_line(out);
        }
    }

    /// The arrival at gate `gate` of terminal `t` leaves as onward flight
    /// `id`, freeing the gate.
    fn leave_gate(&mut self, t: usize, gate: u16, id: &str, out: &mut Vec<Output>) {
        let turnaround_ms = self
            .config
            .ground
            .as_ref()
            .expect("leave_gate: no ground")
            .turnaround_ms;
        let name = self
            .config
            .ground
            .as_ref()
            .map(|g| g.terminals[t].name.clone())
            .expect("leave_gate: no ground");
        let now_ms = self.now_ms;
        assert!(
            t < self.ground().terminals.len() && (1..=MAX_GATES).contains(&gate),
            "leave_gate: gate {gate} of terminal {t}"
        );
        let occupant = self.ground_mut().terminals[t]
            .gates
            .remove(&gate)
            .expect("leave_gate: gate just found");
        // A43: no onward flight leaves before its turnaround ends.
        assert!(
            occupant.parked
                && occupant.parks_ms + turnaround_ms <= now_ms
                && occupant.leaves_ms <= now_ms
                && occupant.onward.as_ref().is_some_and(|o| o.flight == id),
            "leave_gate: {} leaves early as {id}",
            occupant.flight
        );
        out.push(Output::LeftGate {
            flight: occupant.flight,
            terminal: name,
            gate,
            at_ms: now_ms,
        });
    }

    /// Every queued departure whose runway is out of use taxis on to
    /// another, from where it was going. With none to go to, it waits where
    /// it is.
    pub(super) fn reroute(&mut self, out: &mut Vec<Output>) {
        if self.ground.is_none() {
            return;
        }
        let stranded: Vec<_> = self
            .queue
            .iter()
            .filter(|(_, f)| match f.route {
                Route::Runway(end) => {
                    let r = usize::from(end.runway);
                    end != self.start_of(r) || !self.takes_off(r, f.aircraft, f.emergency.is_some())
                }
                Route::Waiting { .. } => true,
                Route::Any => false,
            })
            .map(|(key, _)| *key)
            .collect();
        // None is counted among the departures heading for a runway while
        // the others choose, whatever their order in the queue.
        for key in &stranded {
            let flight = self.queue.get_mut(key).expect("reroute: key just read");
            let at = match flight.route {
                Route::Runway(end) => end,
                Route::Waiting { at } => at,
                Route::Any => unreachable!("reroute: a flight with any runway"),
            };
            flight.route = Route::Waiting { at };
        }
        let now_ms = self.now_ms;
        for key in stranded {
            let flight = &self.queue[&key];
            let Route::Waiting { at } = flight.route else {
                unreachable!("reroute: {} stranded but not waiting", flight.id);
            };
            let (aircraft, emergency) = (flight.aircraft, flight.emergency.is_some());
            let choice = self.choose_runway(aircraft, Place::Start(at), emergency);
            let flight = &self.queue[&key];
            assert!(
                choice.is_none_or(|(r, taxi)| r < self.runways.len() && taxi <= MAX_TAXI_MS),
                "reroute: {} sent to a runway that does not exist",
                flight.id
            );
            let route = match choice {
                Some((r, _)) => Route::Runway(self.start_of(r)),
                None => Route::Waiting { at },
            };
            let end = choice.map(|(r, _)| self.end_name(r).to_owned());
            let flight = self.queue.get_mut(&key).expect("reroute: key just read");
            flight.route = route;
            if let (Some((_, taxi)), Some(runway)) = (choice, end) {
                flight.ready_ms = flight.ready_ms.max(now_ms) + taxi;
                assert!(
                    flight.ready_ms >= flight.asked_ms,
                    "reroute: ready before asked"
                );
                out.push(Output::Rerouted {
                    flight: flight.id.clone(),
                    runway,
                    at_ms: now_ms,
                    ready_ms: flight.ready_ms,
                });
            }
        }
    }

    /// Changes how many gates terminal `name` has open.
    pub(super) fn set_gates(&mut self, name: &str, gates: u16, out: &mut Vec<Output>) {
        let Some(t) = self
            .config
            .ground
            .as_ref()
            .and_then(|g| g.terminal_index(name))
        else {
            return self.reject(name, crate::command::RejectReason::UnknownTerminal, out);
        };
        if gates > MAX_GATES {
            return self.reject(name, crate::command::RejectReason::TooManyGates, out);
        }
        assert!(
            t < self.ground().terminals.len(),
            "set_gates: terminal {t} of {}",
            self.ground().terminals.len()
        );
        let terminal = &mut self.ground_mut().terminals[t];
        if terminal.open == gates {
            return;
        }
        terminal.open = gates;
        assert!(
            terminal.open != 0 || terminal.gates.values().all(|o| o.parks_ms <= o.leaves_ms),
            "set_gates: {name} closed with a plane arriving after it leaves"
        );
        out.push(Output::GatesChanged {
            terminal: name.to_owned(),
            at_ms: self.now_ms,
            gates,
        });
        self.seat_line(out);
    }

    /// The next time anything on the ground is due: a plane parks or leaves
    /// a gate, is clear of the runway, or may push back, or, so that the
    /// ground sees each landing in time, a committed landing.
    pub(super) fn next_ground_event(&self) -> Option<Ms> {
        let ground = self.ground.as_ref()?;
        let now_ms = self.now_ms;
        let gates = ground
            .terminals
            .iter()
            .flat_map(|t| t.gates.values())
            .filter(|o| !o.parked || o.onward.is_none())
            .map(|o| if o.parked { o.leaves_ms } else { o.parks_ms });
        let rolling = ground.rolling.first().map(|t| t.vacated_ms);
        let stands = ground
            .stands
            .range((now_ms + 1, 0)..)
            .next()
            .map(|(key, _)| key.0);
        let landing = self
            .runways
            .iter()
            .filter_map(|r| r.approaches.first().map(|a| a.lands_ms))
            .min();
        let next = gates.chain(rolling).chain(stands).chain(landing).min();
        // G3
        assert!(
            next.is_none_or(|n| n > now_ms),
            "next_ground_event: {next:?} is not ahead"
        );
        next
    }

    pub(super) fn ground_snapshot(&self) -> Option<GroundSnapshot> {
        let ground = self.ground.as_ref()?;
        let config = self.config.ground.as_ref()?;
        let snapshot = GroundSnapshot {
            terminals: ground
                .terminals
                .iter()
                .zip(&config.terminals)
                .map(|(state, terminal)| TerminalSnapshot {
                    name: terminal.name.clone(),
                    open: state.open,
                    gates: state
                        .gates
                        .iter()
                        .map(|(gate, o)| GateSnapshot {
                            gate: *gate,
                            flight: o.flight.clone(),
                            parks_ms: o.parks_ms,
                            leaves_ms: o.leaves_ms,
                            onward: o.onward.as_ref().map(|n| n.flight.clone()),
                        })
                        .collect(),
                })
                .collect(),
            waiting: ground.line.iter().map(|t| t.flight.clone()).collect(),
            stands: ground
                .stands
                .iter()
                .map(|((leaves_ms, _), f)| StandSnapshot {
                    flight: f.id.clone(),
                    aircraft: aircraft(f.aircraft).icao.to_owned(),
                    leaves_ms: *leaves_ms,
                })
                .collect(),
        };
        assert_eq!(snapshot.terminals.len(), config.terminals.len());
        assert!(
            snapshot.waiting.len() == ground.line.len()
                && snapshot.stands.len() == ground.stands.len(),
            "ground_snapshot: the snapshot lost a plane"
        );
        Some(snapshot)
    }

    /// A43: an onward flight waits at its arrival's gate, from when the
    /// arrival parks until it pushes back, no earlier than it asked or the
    /// turnaround ends.
    fn check_turnaround(&self, occupant: &Occupant) {
        let Some(onward) = &occupant.onward else {
            return;
        };
        let turnaround_ms = self.config.ground.as_ref().map_or(0, |g| g.turnaround_ms);
        assert!(
            occupant.parks_ms < occupant.leaves_ms,
            "A43: {} leaves at {} ms before parking at {} ms",
            onward.flight,
            occupant.leaves_ms,
            occupant.parks_ms
        );
        let status = self.flights.get(&onward.flight);
        if occupant.parked {
            assert_eq!(
                status,
                Some(&FlightStatus::AtStand),
                "A43: {}",
                onward.flight
            );
            let waiting = self
                .ground()
                .stands
                .iter()
                .find(|(_, f)| f.id == onward.flight);
            let Some(((leaves_ms, _), flight)) = waiting else {
                panic!("A43: {} boards nowhere", onward.flight);
            };
            assert!(
                *leaves_ms == occupant.leaves_ms
                    && *leaves_ms >= occupant.parks_ms + turnaround_ms
                    && *leaves_ms >= onward.earliest_ms
                    && flight.due_ms == onward.earliest_ms,
                "A43: {} leaves at {leaves_ms}",
                onward.flight
            );
        } else {
            assert_eq!(
                status,
                Some(&FlightStatus::Linked),
                "A43: {}",
                onward.flight
            );
        }
    }

    /// A39, A40, A45 and the ground's part of A2 (run by `check_invariants`).
    pub(super) fn check_ground(&self) {
        let Some(ground) = &self.ground else {
            for flight in self.queue.values() {
                assert_eq!(
                    flight.route,
                    Route::Any,
                    "A45: {} routed without gates",
                    flight.id
                );
            }
            return;
        };
        // A39: each plane in one stage, each gate holding at most one.
        let mut seen = std::collections::BTreeSet::new();
        let on_ground = ground
            .rolling
            .iter()
            .chain(&ground.line)
            .map(|t| &t.flight)
            .chain(
                ground
                    .terminals
                    .iter()
                    .flat_map(|t| t.gates.values().map(|o| &o.flight)),
            );
        for id in on_ground {
            assert!(seen.insert(id), "A39: {id} is in two places on the ground");
            assert_eq!(
                self.flights.get(id),
                Some(&FlightStatus::Landed),
                "A39: {id} on the ground but not landed"
            );
        }
        for terminal in &ground.terminals {
            assert!(terminal.open <= MAX_GATES, "A39: {} gates", terminal.open);
            for (gate, occupant) in &terminal.gates {
                assert!(*gate >= 1 && *gate <= MAX_GATES, "A39: gate {gate}");
                assert!(
                    occupant.parks_ms < occupant.leaves_ms
                        && occupant.parked == (occupant.parks_ms <= self.now_ms)
                        && (occupant.leaves_ms > self.now_ms || occupant.onward.is_some()),
                    "A39: {occupant:?} at {}",
                    self.now_ms
                );
                self.check_turnaround(occupant);
            }
        }
        for plane in &ground.rolling {
            assert!(
                plane.vacated_ms > self.now_ms,
                "A39: {} rolled out late",
                plane.flight
            );
        }
        for plane in &ground.line {
            assert!(plane.told, "A39: {} waits untold", plane.flight);
        }
        // A40
        assert!(
            ground.line.is_empty() || !ground.has_free_gate(),
            "A40: a plane waits for a gate while one is free"
        );
        // A45: a departure taxis only to a runway it can use, and waits at
        // its stand or on the way only while there is none.
        for ((leaves_ms, seq), flight) in &ground.stands {
            assert_eq!(
                self.flights.get(&flight.id),
                Some(&FlightStatus::AtStand),
                "A45"
            );
            assert!(
                *seq == flight.seq && *seq < self.next_seq,
                "A45: {} seq",
                flight.id
            );
            assert!(
                *leaves_ms > self.now_ms
                    || self.departures_stopped()
                    || !self.has_take_off_runway(flight.aircraft, false),
                "A45: {} at its stand with a runway to go to",
                flight.id
            );
        }
        self.check_routes();
    }

    /// A45: every queued departure is routed to a runway that can take it,
    /// starting from the end in use, or waits only while there is none.
    fn check_routes(&self) {
        for flight in self.queue.values() {
            match flight.route {
                Route::Any => assert_eq!(flight.kind, Kind::Arrival, "A45: {}", flight.id),
                Route::Runway(end) => {
                    let r = usize::from(end.runway);
                    assert_eq!(
                        end,
                        self.start_of(r),
                        "A45: {} taxis to the end runway {r} turned from",
                        flight.id
                    );
                    assert!(
                        self.takes_off(r, flight.aircraft, flight.emergency.is_some()),
                        "A45: {} taxis to runway {r}, which cannot take it",
                        flight.id
                    );
                }
                Route::Waiting { .. } => assert!(
                    !self.has_take_off_runway(flight.aircraft, flight.emergency.is_some()),
                    "A45: {} waits with a runway to go to",
                    flight.id
                ),
            }
        }
    }
}
