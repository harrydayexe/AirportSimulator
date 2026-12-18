//! What happens between landing and take-off: taxiing in, gates, the line
//! for a gate, turnarounds, pushback and the taxi out to a runway. All of it
//! is off unless the configuration has `ground`.
//!
//! An arrival takes a gate when it is clear of the runway, or joins one line
//! for the whole airport if none is free. It parks after taxiing there,
//! stays for the turnaround and then leaves, freeing the gate. A departure
//! waits at its stand until the time it asked for, then pushes back and is
//! given the runway that costs least: its taxi time plus a minute for each
//! departure already heading there. It may use only that runway; if the
//! runway goes out of use it taxis on to another.

use std::collections::BTreeMap;

use super::{
    Airport, Flight, FlightStatus, GateSnapshot, GroundSnapshot, Kind, Route, StandSnapshot,
    TerminalSnapshot,
};
use crate::Ms;
use crate::command::Output;
use crate::data::{MAX_GATES, RUNWAY_QUEUE_PENALTY_MS, START_UP_MS, aircraft};
use crate::layout::{Point, taxi_ms, thresholds};

/// A plane at, or taxiing to, a gate.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Occupant {
    pub(super) flight: String,
    /// When it reaches the gate.
    pub(super) parks_ms: Ms,
    /// Whether it has reached it.
    pub(super) parked: bool,
    /// When it leaves, freeing the gate.
    pub(super) leaves_ms: Ms,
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
    /// The runway it landed on.
    pub(super) runway: u8,
    /// When it is clear of the runway.
    pub(super) vacated_ms: Ms,
    /// Whether it has been told to wait for a gate.
    pub(super) told: bool,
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
        Self {
            terminals: open
                .map(|open| TerminalState {
                    open,
                    gates: BTreeMap::new(),
                })
                .collect(),
            rolling: Vec::new(),
            line: Vec::new(),
            stands: BTreeMap::new(),
        }
    }

    /// The lowest open gate of terminal `t` that holds no plane.
    fn free_gate(&self, t: usize) -> Option<u16> {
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

    pub(super) fn has_free_gate(&self) -> bool {
        (0..self.terminals.len()).any(|t| self.free_gate(t).is_some())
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
        let (x, y) = terminals[t].position_m;
        (i64::from(x), i64::from(y))
    }

    fn centre_point(&self, r: usize) -> Point {
        let (x, y) = self.config.runways[r]
            .centre_m
            .expect("G0: an airport with gates has runway positions");
        (i64::from(x), i64::from(y))
    }

    /// Where a take-off on runway `r` starts: the threshold of the end in
    /// use.
    fn take_off_point(&self, r: usize) -> Point {
        let (low, high) = thresholds(&self.config.runways[r])
            .expect("G0: an airport with gates has runway positions");
        if self.runways[r].high_end { high } else { low }
    }

    /// An arrival that has just landed on runway `r` rolls out until
    /// `vacated_ms`.
    pub(super) fn roll_out(&mut self, id: &str, r: usize, vacated_ms: Ms) {
        let runway = u8::try_from(r).expect("A1: a runway position fits a u8");
        let ground = self.ground_mut();
        let i = ground
            .rolling
            .partition_point(|t| t.vacated_ms <= vacated_ms);
        ground.rolling.insert(
            i,
            Taxiing {
                flight: id.to_owned(),
                runway,
                vacated_ms,
                told: false,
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
    }

    fn park_due(&mut self, out: &mut Vec<Output>) {
        let now_ms = self.now_ms;
        let names: Vec<String> = self
            .config
            .ground
            .iter()
            .flat_map(|g| g.terminals.iter().map(|t| t.name.clone()))
            .collect();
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
                }
            }
        }
    }

    fn leave_due(&mut self, out: &mut Vec<Output>) {
        let now_ms = self.now_ms;
        let names: Vec<String> = self
            .config
            .ground
            .iter()
            .flat_map(|g| g.terminals.iter().map(|t| t.name.clone()))
            .collect();
        for (t, terminal) in self.ground_mut().terminals.iter_mut().enumerate() {
            let due: Vec<u16> = terminal
                .gates
                .iter()
                .filter(|(_, o)| o.leaves_ms <= now_ms)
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
        ground.line.extend(cleared);
    }

    /// The front of the line takes free gates, each the one with the
    /// shortest taxi from the runway it landed on. Those still waiting that
    /// have not been told so are told.
    pub(super) fn seat_line(&mut self, out: &mut Vec<Output>) {
        let turnaround_ms = self
            .config
            .ground
            .as_ref()
            .expect("seat_line: no ground")
            .turnaround_ms;
        while !self.ground().line.is_empty() {
            let r = usize::from(self.ground().line[0].runway);
            let from = self.centre_point(r);
            let best = (0..self.ground().terminals.len())
                .filter_map(|t| {
                    let gate = self.ground().free_gate(t)?;
                    Some((taxi_ms(from, self.terminal_point(t)), t, gate))
                })
                .min();
            let Some((taxi, t, gate)) = best else { break };
            let now_ms = self.now_ms;
            let name = self
                .config
                .ground
                .as_ref()
                .map(|g| g.terminals[t].name.clone());
            let ground = self.ground_mut();
            let plane = ground.line.remove(0);
            let parks_ms = now_ms + taxi;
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

    /// The runway a departure of type `index` at `from` should taxi to, and
    /// how long the taxi takes: the active, long-enough runway with the
    /// least taxi time plus [`RUNWAY_QUEUE_PENALTY_MS`] for each departure
    /// already given it. Ties go to the runway listed first.
    fn choose_runway(&self, index: u16, from: Point) -> Option<(usize, Ms)> {
        let needs_m = aircraft(index).runway_m;
        let mut given = vec![0u64; self.runways.len()];
        for flight in self.queue.values() {
            if let Route::Runway { runway, .. } = flight.route {
                given[usize::from(runway)] += 1;
            }
        }
        let best = (0..self.runways.len())
            .filter(|&r| self.runways[r].active && self.config.runways[r].length_m >= needs_m)
            .map(|r| {
                let taxi = taxi_ms(from, self.take_off_point(r));
                (taxi + given[r] * RUNWAY_QUEUE_PENALTY_MS, r, taxi)
            })
            .min()?;
        let (_, r, taxi) = best;
        // A45 at the point of decision.
        assert!(
            self.runways[r].active && self.config.runways[r].length_m >= needs_m,
            "choose_runway: chose runway {r}"
        );
        Some((r, taxi))
    }

    /// Departures whose time to leave has come push back, if some runway can
    /// take them; the rest stay at their stands.
    pub(super) fn push_back_due(&mut self, out: &mut Vec<Output>) {
        if self.ground.is_none() {
            return;
        }
        let now_ms = self.now_ms;
        let due: Vec<(Ms, u64)> = self
            .ground()
            .stands
            .range(..=(now_ms, u64::MAX))
            .map(|(key, _)| *key)
            .collect();
        let from = self.terminal_point(0);
        for key in due {
            let index = self.ground().stands[&key].aircraft;
            let Some((r, taxi)) = self.choose_runway(index, from) else {
                continue;
            };
            let mut flight = self
                .ground_mut()
                .stands
                .remove(&key)
                .expect("push_back_due: key just read");
            let ready_ms = now_ms + START_UP_MS + taxi;
            flight.filed_ms = now_ms;
            flight.asked_ms = ready_ms;
            flight.ready_ms = ready_ms;
            flight.route = Route::Runway {
                runway: u8::try_from(r).expect("A1: a runway position fits a u8"),
                to_m: self.take_off_point(r),
            };
            assert!(flight.kind == Kind::Departure && ready_ms > now_ms);
            out.push(Output::PushedBack {
                flight: flight.id.clone(),
                runway: self.end_name(r).to_owned(),
                at_ms: now_ms,
                ready_ms,
            });
            self.requeue(flight);
        }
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
                Route::Runway { runway, .. } => !self.runways[usize::from(runway)].active,
                Route::Waiting { .. } => true,
                Route::Any => false,
            })
            .map(|(key, _)| *key)
            .collect();
        let now_ms = self.now_ms;
        for key in stranded {
            let flight = &self.queue[&key];
            let from = match flight.route {
                Route::Runway { to_m, .. } => to_m,
                Route::Waiting { at_m } => at_m,
                Route::Any => unreachable!("reroute: a flight with any runway"),
            };
            let choice = self.choose_runway(flight.aircraft, from);
            let route = match choice {
                Some((r, _)) => Route::Runway {
                    runway: u8::try_from(r).expect("A1: a runway position fits a u8"),
                    to_m: self.take_off_point(r),
                },
                None => Route::Waiting { at_m: from },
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
        let terminal = &mut self.ground_mut().terminals[t];
        if terminal.open == gates {
            return;
        }
        terminal.open = gates;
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
        Some(snapshot)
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
                        && occupant.leaves_ms > self.now_ms,
                    "A39: {occupant:?} at {}",
                    self.now_ms
                );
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
                *leaves_ms > self.now_ms || self.choose_runway(flight.aircraft, (0, 0)).is_none(),
                "A45: {} at its stand with a runway to go to",
                flight.id
            );
        }
        for flight in self.queue.values() {
            match flight.route {
                Route::Any => assert_eq!(flight.kind, Kind::Arrival, "A45: {}", flight.id),
                Route::Runway { runway, .. } => {
                    let r = usize::from(runway);
                    assert!(
                        self.runways[r].active
                            && self.config.runways[r].length_m
                                >= aircraft(flight.aircraft).runway_m,
                        "A45: {} taxis to runway {r}, which cannot take it",
                        flight.id
                    );
                }
                Route::Waiting { .. } => assert!(
                    self.choose_runway(flight.aircraft, (0, 0)).is_none(),
                    "A45: {} waits with a runway to go to",
                    flight.id
                ),
            }
        }
    }
}
