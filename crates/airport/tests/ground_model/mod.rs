//! The checker's own model of gates, taxiing and turnarounds (design
//! tickets AL5 and AL6), worked
//! out from the outputs alone. It shares the tables in `data.rs` with the
//! airport but none of its logic: taxi times, thresholds and every choice
//! are worked out again here.

use std::collections::{BTreeMap, BTreeSet};

use airport::data::{
    AircraftType, METRES_PER_NM, RUNWAY_QUEUE_PENALTY_MS, SIN_E4, START_UP_MS, TAXI_KT,
    WET_LENGTH_PERCENT,
};
use airport::{AirportConfig, Command, GroundConfig, Ms, Output, RunwayMode};

type Point = (i64, i64);

fn sin(deg: u16) -> i64 {
    let d = usize::from(deg % 360);
    let s = |i: usize| i64::from(SIN_E4[i]);
    match d {
        0..=90 => s(d),
        91..=180 => s(180 - d),
        181..=270 => -s(d - 180),
        _ => -s(360 - d),
    }
}

struct Gate {
    flight: String,
    parks_ms: Ms,
    parked: bool,
    /// The flight it leaves as, and the earliest that may push back.
    onward: Option<(String, Ms)>,
}

/// An arrival that has landed and has not yet been given a gate.
struct Landed {
    flight: String,
    /// Where it leaves the runway.
    exit: Point,
    vacated_ms: Ms,
    told: bool,
}

#[derive(Clone, Copy, Debug)]
enum Departure {
    Stand {
        leaves_ms: Ms,
        /// The terminal and gate of the arrival it leaves as, if any.
        gate: Option<(usize, u16)>,
    },
    Runway {
        runway: usize,
        to: Point,
        ready_ms: Ms,
    },
    Waiting {
        at: Point,
        ready_ms: Ms,
    },
}

pub struct GroundModel {
    config: AirportConfig,
    ground: GroundConfig,
    open: Vec<u16>,
    gates: BTreeMap<(usize, u16), Gate>,
    /// Landed arrivals without a gate, in the order they landed.
    landed: Vec<Landed>,
    departures: BTreeMap<String, (Departure, &'static AircraftType)>,
    /// Onward flights whose aircraft has not yet parked, by arrival: the
    /// onward flight and the earliest it may push back.
    onwards: BTreeMap<String, (String, Ms, &'static AircraftType)>,
    /// The onward flight that must push back next, its arrival having just
    /// left its gate.
    leaving: Option<String>,
    /// What each runway is used for.
    modes: Vec<RunwayMode>,
    /// Flights that have declared an emergency, which may use any runway.
    emergencies: BTreeSet<String>,
    /// Whether a ground stop halts departures, so none pushes back (AL10).
    pub departures_stopped: bool,
    /// Whether the runways are wet, so each aircraft needs more of one
    /// (AL12).
    pub wet: bool,
}

impl GroundModel {
    pub fn new(config: &AirportConfig) -> Option<Self> {
        let ground = config.ground.clone()?;
        Some(Self {
            config: config.clone(),
            open: ground.terminals.iter().map(|t| t.gates).collect(),
            ground,
            gates: BTreeMap::new(),
            landed: Vec::new(),
            departures: BTreeMap::new(),
            onwards: BTreeMap::new(),
            leaving: None,
            modes: config.runways.iter().map(|r| r.mode).collect(),
            emergencies: BTreeSet::new(),
            departures_stopped: false,
            wet: false,
        })
    }

    fn terminal(&self, name: &str) -> usize {
        self.ground
            .terminals
            .iter()
            .position(|t| t.name == name)
            .expect("an output named an unknown terminal")
    }

    fn terminal_point(&self, t: usize) -> Point {
        let (x, y) = self.ground.terminals[t].position_m;
        (i64::from(x), i64::from(y))
    }

    fn taxi(&self, from: Point, to: Point) -> Ms {
        let metres = (from.0 - to.0).unsigned_abs() + (from.1 - to.1).unsigned_abs();
        let metres = metres + u64::from(self.ground.detour_m);
        (metres * 3_600_000).div_ceil(TAXI_KT * METRES_PER_NM)
    }

    fn centre(&self, r: usize) -> Point {
        let (x, y) = self.config.runways[r]
            .centre_m
            .expect("ground without positions");
        (i64::from(x), i64::from(y))
    }

    /// Where a landing on `end` turns off: the centre, or for a jet the
    /// jet exit, that much further from the end it landed on.
    fn exit_of(&self, end: &str, ty: &AircraftType) -> Point {
        let (r, start) = self.start_of(end);
        let centre = self.centre(r);
        let percent = match self.config.runways[r].jet_exit_percent {
            Some(percent) if ty.jet => i64::from(percent),
            _ => 50,
        };
        let further = |c: i64, s: i64| c + (c - s) * (percent - 50) / 50;
        (further(centre.0, start.0), further(centre.1, start.1))
    }

    /// Where a take-off from `end` starts: half the runway back from the
    /// centre for the `low` end, half forward for the `high` end.
    fn start_of(&self, end: &str) -> (usize, Point) {
        let r = self.config.runway_index(end).expect("unknown runway end");
        let runway = &self.config.runways[r];
        let length = i64::from(runway.length_m);
        let half = (
            sin(runway.heading_deg) * length / 20_000,
            sin(runway.heading_deg + 90) * length / 20_000,
        );
        let (cx, cy) = self.centre(r);
        if runway.low == end {
            (r, (cx - half.0, cy - half.1))
        } else {
            (r, (cx + half.0, cy + half.1))
        }
    }

    /// The runway length `ty` needs: 15% more, rounded up, when wet.
    fn length_needed(&self, ty: &AircraftType) -> u32 {
        if self.wet {
            (ty.runway_m * WET_LENGTH_PERCENT).div_ceil(100)
        } else {
            ty.runway_m
        }
    }

    /// Whether a departure `id` of type `ty` heading for `to` on runway `r`
    /// may carry on there: the runway is in use from the end at `to`, long
    /// enough, and takes off ordinary flights unless `id` is an emergency.
    /// One that may not is about to be rerouted, and counts for no runway.
    fn takes(&self, r: usize, to: Point, id: &str, ty: &AircraftType, active: &[String]) -> bool {
        active
            .iter()
            .any(|end| self.config.runway_index(end) == Some(r))
            && !self.turned_from(r, to, active)
            && self.config.runways[r].length_m >= self.length_needed(ty)
            && (self.emergencies.contains(id) || self.modes[r].allows(false))
    }

    fn free(&self, t: usize) -> Option<u16> {
        (1..=self.open[t]).find(|g| !self.gates.contains_key(&(t, *g)))
    }

    fn any_free(&self) -> bool {
        (0..self.open.len()).any(|t| self.free(t).is_some())
    }

    /// The runway a departure of type `ty` at `from` should go to, and the
    /// taxi time, given the runway ends in use.
    fn best_runway(
        &self,
        ty: &AircraftType,
        from: Point,
        active: &[String],
        except: &str,
    ) -> Option<(String, usize, Point, Ms)> {
        active
            .iter()
            .filter_map(|end| {
                let (r, start) = self.start_of(end);
                if self.config.runways[r].length_m < self.length_needed(ty)
                    || (!self.emergencies.contains(except) && !self.modes[r].allows(false))
                {
                    return None;
                }
                let heading = self
                    .departures
                    .iter()
                    .filter(|(id, (d, ty))| {
                        id.as_str() != except
                            && matches!(d, Departure::Runway { runway, to, .. }
                                if *runway == r && self.takes(r, *to, id, ty, active))
                    })
                    .count() as u64;
                let time = self.taxi(from, start);
                Some((
                    time + heading * RUNWAY_QUEUE_PENALTY_MS,
                    r,
                    end.clone(),
                    start,
                    time,
                ))
            })
            .min_by_key(|c| (c.0, c.1))
            .map(|(_, r, end, start, time)| (end, r, start, time))
    }

    pub fn accepted_departure(&mut self, flight: &str, ty: &'static AircraftType, leaves_ms: Ms) {
        self.departures.insert(
            flight.to_owned(),
            (
                Departure::Stand {
                    leaves_ms,
                    gate: None,
                },
                ty,
            ),
        );
    }

    /// Runway `r` is now used for `mode`.
    pub fn set_mode(&mut self, r: usize, mode: RunwayMode) {
        self.modes[r] = mode;
    }

    /// `flight` has declared an emergency.
    pub fn declared(&mut self, flight: &str) {
        self.emergencies.insert(flight.to_owned());
    }

    /// Arrival `flight` will leave as `onward`, no earlier than
    /// `earliest_ms`.
    pub fn accepted_onward(
        &mut self,
        flight: &str,
        onward: &str,
        earliest_ms: Ms,
        ty: &'static AircraftType,
    ) {
        self.onwards
            .insert(flight.to_owned(), (onward.to_owned(), earliest_ms, ty));
    }

    /// The onward flight of arrival `flight` is cancelled.
    pub fn cancelled(&mut self, flight: &str, onward: &str) -> Result<(), String> {
        match self.onwards.remove(flight) {
            Some((id, ..)) if id == onward => Ok(()),
            other => Err(format!("{onward} cancelled when {flight} had {other:?}")),
        }
    }

    pub fn landed(&mut self, flight: &str, ty: &AircraftType, end: &str, vacated_ms: Ms) {
        self.landed.push(Landed {
            flight: flight.to_owned(),
            exit: self.exit_of(end, ty),
            vacated_ms,
            told: false,
        });
    }

    /// Checks a departure leaving `runway` at `at_ms`.
    pub fn departed(&mut self, flight: &str, runway: &str, at_ms: Ms) -> Result<(), String> {
        let r = self.config.runway_index(runway).expect("unknown runway");
        match self.departures.remove(flight) {
            Some((
                Departure::Runway {
                    runway, ready_ms, ..
                },
                _,
            )) if runway == r && at_ms >= ready_ms => Ok(()),
            other => Err(format!("departed from {runway} at {at_ms} when {other:?}")),
        }
    }

    /// When a departure that has pushed back can reach its runway.
    pub fn ready(&self, flight: &str) -> Option<Ms> {
        match self.departures.get(flight)?.0 {
            Departure::Runway { ready_ms, .. } | Departure::Waiting { ready_ms, .. } => {
                Some(ready_ms)
            }
            Departure::Stand { .. } => None,
        }
    }

    /// Whether `flight` is a departure that has not pushed back.
    pub fn at_stand(&self, flight: &str) -> bool {
        matches!(
            self.departures.get(flight),
            Some((Departure::Stand { .. }, _))
        ) || self.onwards.values().any(|(id, ..)| id == flight)
    }

    /// Checks one ground output against the model and updates it. Returns
    /// an error saying what was wrong.
    pub fn output(
        &mut self,
        output: &Output,
        command: &Command,
        active: &[String],
    ) -> Result<(), String> {
        match output {
            Output::GateAssigned {
                flight,
                terminal,
                gate,
                at_ms,
                parks_ms,
            } => {
                let t = self.terminal(terminal);
                let first = self
                    .landed
                    .iter()
                    .filter(|l| l.vacated_ms <= *at_ms)
                    .min_by_key(|l| l.vacated_ms);
                let Some(first) = first else {
                    return Err("a gate for nobody clear of a runway".into());
                };
                if first.flight != *flight {
                    return Err(format!("{flight} took a gate ahead of {}", first.flight));
                }
                let from = first.exit;
                if !first.told && first.vacated_ms != *at_ms {
                    return Err("given a gate later than it was clear, without waiting".into());
                }
                let best = (0..self.open.len())
                    .filter_map(|t| {
                        Some((self.taxi(from, self.terminal_point(t)), t, self.free(t)?))
                    })
                    .min();
                if best != Some((parks_ms - at_ms, t, *gate)) {
                    return Err(format!("not the nearest free gate: best {best:?}"));
                }
                let i = self
                    .landed
                    .iter()
                    .position(|l| l.flight == *flight)
                    .unwrap();
                self.landed.remove(i);
                let onward = self
                    .onwards
                    .get(flight)
                    .map(|(id, earliest_ms, _)| (id.clone(), *earliest_ms));
                self.gates.insert(
                    (t, *gate),
                    Gate {
                        flight: flight.clone(),
                        parks_ms: *parks_ms,
                        parked: false,
                        onward,
                    },
                );
            }
            Output::WaitingForGate { flight, at_ms } => {
                if self.any_free() {
                    return Err("waits while a gate is free".into());
                }
                let Some(plane) = self.landed.iter_mut().find(|l| l.flight == *flight) else {
                    return Err("waits without having landed".into());
                };
                if plane.told || plane.vacated_ms != *at_ms {
                    return Err("told to wait twice, or not as it was clear".into());
                }
                plane.told = true;
            }
            Output::Parked { .. } | Output::LeftGate { .. } => return self.at_gate(output),
            Output::GatesChanged {
                terminal, gates, ..
            } => {
                let t = self.terminal(terminal);
                if !matches!(command, Command::SetGates { terminal: asked, gates: n } if asked == terminal && n == gates)
                {
                    return Err("gates changed without being asked".into());
                }
                self.open[t] = *gates;
            }
            _ => return self.departure_output(output, active),
        }
        Ok(())
    }

    /// The gates' part of [`GroundModel::output`]: parking and leaving.
    fn at_gate(&mut self, output: &Output) -> Result<(), String> {
        match output {
            Output::Parked {
                flight,
                terminal,
                gate,
                at_ms,
            } => {
                let t = self.terminal(terminal);
                let turnaround_ms = self.ground.turnaround_ms;
                let onward = match self.gates.get_mut(&(t, *gate)) {
                    Some(g) if g.flight == *flight && !g.parked && g.parks_ms == *at_ms => {
                        g.parked = true;
                        g.onward.clone()
                    }
                    _ => return Err("parked where it was not going".into()),
                };
                if let Some((id, earliest_ms)) = onward {
                    let Some((.., ty)) = self.onwards.remove(flight) else {
                        return Err("parked with an onward flight not on record".into());
                    };
                    let leaves_ms = earliest_ms.max(at_ms + turnaround_ms);
                    self.departures.insert(
                        id,
                        (
                            Departure::Stand {
                                leaves_ms,
                                gate: Some((t, *gate)),
                            },
                            ty,
                        ),
                    );
                }
            }
            Output::LeftGate {
                flight,
                terminal,
                gate,
                at_ms,
            } => {
                let t = self.terminal(terminal);
                let turnaround_ms = self.ground.turnaround_ms;
                match self.gates.remove(&(t, *gate)) {
                    Some(Gate {
                        flight: f,
                        parked: true,
                        parks_ms,
                        onward: None,
                    }) if f == *flight && parks_ms + turnaround_ms == *at_ms => {}
                    Some(Gate {
                        flight: f,
                        parked: true,
                        parks_ms,
                        onward: Some((id, earliest_ms)),
                    }) if f == *flight
                        && *at_ms >= parks_ms + turnaround_ms
                        && *at_ms >= earliest_ms
                        && self.leaving.is_none() =>
                    {
                        self.leaving = Some(id);
                    }
                    _ => return Err("left a gate at the wrong time".into()),
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The departures' part of [`GroundModel::output`].
    fn departure_output(&mut self, output: &Output, active: &[String]) -> Result<(), String> {
        match output {
            Output::PushedBack {
                flight,
                runway,
                at_ms,
                ready_ms,
            } => {
                let Some((Departure::Stand { leaves_ms, gate }, ty)) =
                    self.departures.get(flight).copied()
                else {
                    return Err("pushed back from no stand".into());
                };
                if *at_ms < leaves_ms || self.departures_stopped {
                    return Err("pushed back early, or while departures are stopped".into());
                }
                let left = self.leaving.take();
                if gate.is_some() != (left.as_deref() == Some(flight.as_str())) {
                    return Err(format!(
                        "pushed back from gate {gate:?} after {left:?} left"
                    ));
                }
                let from = self.terminal_point(gate.map_or(0, |(t, _)| t));
                let Some((end, r, start, time)) = self.best_runway(ty, from, active, flight) else {
                    return Err("pushed back with no runway".into());
                };
                if end != *runway || *ready_ms != at_ms + START_UP_MS + time {
                    return Err(format!(
                        "expected {end} ready at {}",
                        at_ms + START_UP_MS + time
                    ));
                }
                self.departures.insert(
                    flight.clone(),
                    (
                        Departure::Runway {
                            runway: r,
                            to: start,
                            ready_ms: *ready_ms,
                        },
                        ty,
                    ),
                );
            }
            Output::Rerouted {
                flight,
                runway,
                at_ms,
                ready_ms,
            } => {
                let (from, before) = match self.departures.get(flight) {
                    Some((
                        Departure::Runway {
                            runway,
                            to,
                            ready_ms,
                        },
                        ty,
                    )) if !active
                        .iter()
                        .any(|end| self.config.runway_index(end) == Some(*runway))
                        || self.config.runways[*runway].length_m < self.length_needed(ty)
                        || (!self.emergencies.contains(flight)
                            && !self.modes[*runway].allows(false))
                        || self.turned_from(*runway, *to, active) =>
                    {
                        (*to, *ready_ms)
                    }
                    Some((Departure::Waiting { at, ready_ms }, _)) => (*at, *ready_ms),
                    other => return Err(format!("rerouted from {other:?}")),
                };
                let ty = self.departures[flight].1;
                let Some((end, r, start, time)) = self.best_runway(ty, from, active, flight) else {
                    return Err("rerouted with no runway".into());
                };
                if end != *runway || *ready_ms != before.max(*at_ms) + time {
                    return Err(format!(
                        "expected {end} ready at {}",
                        before.max(*at_ms) + time
                    ));
                }
                self.departures.insert(
                    flight.clone(),
                    (
                        Departure::Runway {
                            runway: r,
                            to: start,
                            ready_ms: *ready_ms,
                        },
                        ty,
                    ),
                );
            }
            _ => {}
        }
        Ok(())
    }

    /// Checks what must be true once a command's outputs are all in.
    pub fn end_of_step(&mut self, clock: Ms, active: &[String]) -> Result<(), String> {
        if let Some(id) = &self.leaving {
            return Err(format!("{id} left its gate without pushing back"));
        }
        for plane in &self.landed {
            if plane.vacated_ms <= clock && !plane.told {
                return Err(format!("{} clear with neither gate nor wait", plane.flight));
            }
        }
        if self.landed.iter().any(|l| l.told) && self.any_free() {
            return Err("a plane waits while a gate is free".into());
        }
        for ((t, gate), g) in &self.gates {
            let leaves = g.parks_ms + self.ground.turnaround_ms;
            let boarding = g.parked && g.onward.is_some();
            if (g.parks_ms <= clock) != g.parked || (leaves <= clock && !boarding) {
                return Err(format!(
                    "{} at gate {gate} of terminal {t} out of time",
                    g.flight
                ));
            }
        }
        let in_use = |model: &Self, r: usize, id: &str, ty: &AircraftType| {
            active
                .iter()
                .any(|end| model.config.runway_index(end) == Some(r))
                && model.config.runways[r].length_m >= model.length_needed(ty)
                && (model.emergencies.contains(id) || model.modes[r].allows(false))
        };
        let ids: Vec<String> = self.departures.keys().cloned().collect();
        for id in ids {
            let (departure, ty) = self.departures[&id];
            let can_go = self.best_runway(ty, (0, 0), active, &id).is_some();
            match departure {
                Departure::Stand { leaves_ms, .. }
                    if leaves_ms <= clock && can_go && !self.departures_stopped =>
                {
                    return Err(format!("{id} still at its stand with a runway to go to"));
                }
                Departure::Runway {
                    runway,
                    to,
                    ready_ms,
                } if !in_use(self, runway, &id, ty) => {
                    if can_go {
                        return Err(format!("{id} heads for a runway out of use"));
                    }
                    self.departures
                        .insert(id, (Departure::Waiting { at: to, ready_ms }, ty));
                }
                Departure::Waiting { .. } if can_go => {
                    return Err(format!("{id} waits with a runway to go to"));
                }
                Departure::Runway { runway, to, .. } if self.turned_from(runway, to, active) => {
                    return Err(format!("{id} heads for the end its runway turned from"));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Whether runway `r` is in use from an end that does not start at `to`.
    fn turned_from(&self, r: usize, to: Point, active: &[String]) -> bool {
        active
            .iter()
            .any(|end| self.config.runway_index(end) == Some(r) && self.start_of(end).1 != to)
    }

    /// Whether every plane has left: no stands, gates or waiting planes.
    pub fn is_empty(&self) -> bool {
        self.gates.is_empty()
            && self.landed.is_empty()
            && self.departures.is_empty()
            && self.onwards.is_empty()
    }
}
