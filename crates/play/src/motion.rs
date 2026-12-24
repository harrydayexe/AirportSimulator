//! The motion planner: turns the airport's commands and outputs into one
//! track per physical aircraft, and says where each one is at any time up
//! to the session clock.
//!
//! The times are the engine's; the geometry is the scene's. An aircraft is
//! exactly at the point the engine fixes at the time it fixes it (an
//! anchor: the threshold at touchdown, the runway centre when clear, its
//! stand when parked, its line place when ready, the take-off point when
//! it starts to roll). Between anchors a leg's speed is its length over its
//! time, so a cosmetic detour never makes a plane late. A new plan always
//! starts where the old one had got to, so position is continuous.
//!
//! The track is fixed by what has already happened: a plan changes only
//! from the time of the output that changed it, never before.

use std::collections::{BTreeMap, BTreeSet};

use airport::command::{Command, Emergency, Output, RunwayMode, Surface};
use airport::data::{START_UP_MS, WET_LENGTH_PERCENT, WakeClass, aircraft, aircraft_index};
use airport::{MS_PER_MINUTE, Ms, Snapshot};
use det::{Fnv1a, Rng, mix};

use crate::describe::emergency_name;
use crate::geom::{
    self, DM_PER_M, Point, Point3, distance, distance3, heading_dd, step, turn_between,
};
use crate::looks::{Shape, livery_of, look_of};
use crate::scene::{EndGeom, HOLD_LEVEL_DM, HOLD_PERIOD_MS, HOLD_RADIUS_DM, Scene, Stand};
use crate::track::{Blend, Leg, MAX_SPEED_DM_S, Motion, Phase, Profile, Slot, hurried_turn_time};

/// How long before the time it asked to land an arrival appears at the
/// scene's edge. **Check.**
pub const INBOUND_MS: Ms = 8 * MS_PER_MINUTE;
/// The height an arrival appears at: 3 000 m.
pub const INBOUND_HEIGHT_DM: i64 = 30_000;
/// How long a climb is drawn after lift-off before the aircraft is
/// removed. **Check.**
pub const CLIMB_MS: Ms = 3 * MS_PER_MINUTE;
/// How long a diversion is drawn before the aircraft is removed. **Check.**
pub const DIVERT_MS: Ms = 3 * MS_PER_MINUTE;
/// The longest blend onto a new plan. **Check.**
pub const BLEND_MS: Ms = 60_000;
/// The shortest blend of a forced take-off roll.
pub const FORCED_BLEND_MS: Ms = 10_000;
/// The straight-ahead climb of a go-around.
const GO_AROUND_MS: Ms = 120_000;
/// How far the straight-ahead climb of a go-around goes: 9 km.
const GO_AROUND_DM: i64 = 90_000;
/// How high a go-around climbs, at least: 600 m.
const GO_AROUND_HEIGHT_DM: i64 = 6_000;
/// Speed back to a hold, or to a new holding fix: 80 m/s.
const RETURN_DM_S: i64 = 800;
/// The fastest an approach that has to join its final from afar is
/// planned: 150 m/s.
const APPROACH_JOIN_DM_S: i64 = 1_500;
/// Speed of moving up the line or to a remote spot: 10 m/s.
const SHUFFLE_DM_S: i64 = 100;
/// Speed of backing out of a spot on an apron: 6 m/s.
const BACK_OUT_DM_S: i64 = 60;
/// How long being pushed back takes; the rest of start-up is spent still.
const PUSHBACK_MOVE_MS: Ms = 60_000;
/// Speed of the climb out: 90 m/s across the ground.
const CLIMB_DM_S: i64 = 900;
/// The height reached at the end of a climb or diversion drawing.
const CLIMB_HEIGHT_DM: i64 = 15_000;
/// Half the speed at lift-off, 40 m/s, which with the roll's time sets
/// where on the runway it lifts off.
const LIFT_OFF_HALF_DM_S: i64 = 400;
/// The shortest roll of a plane that joins the runway part-way.
const LEAST_ROLL_DM: i64 = 2_000;
/// How finely the place it joins at is chosen.
const JOIN_STEP_DM: i64 = 500;
/// The delay past which an aircraft is flagged as delayed: 15 minutes.
pub const DELAYED_MS: Ms = 15 * MS_PER_MINUTE;

/// The fastest a departure taxis to its line place before the airport's
/// time is given up as unreachable and the taxi counted as forced.
const MAX_TAXI_DM_S: i64 = 400;

/// Taxi speed for a reroute the airport gives no time for.
const FORCED_TAXI_DM_S: i64 = 150;

/// How much faster than its old course a taxiing departure may go to reach
/// a new line place before it keeps to the old one instead.
const RETARGET_SLACK_DM_S: i64 = 50;

/// Flag bit: a pan-pan.
pub const FLAG_PAN_PAN: u8 = 1;
/// Flag bit: a mayday.
pub const FLAG_MAYDAY: u8 = 2;
/// Flag bit: more than [`DELAYED_MS`] late.
pub const FLAG_DELAYED: u8 = 4;
/// Flag bit: diverting.
pub const FLAG_DIVERTING: u8 = 8;

/// One row per live aircraft, the same order in every column. Reused from
/// frame to frame, so a warm frame allocates nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameColumns {
    /// Aircraft identifiers, lowest first.
    pub ids: Vec<u32>,
    /// Decimetres east of the origin.
    pub x: Vec<i32>,
    /// Decimetres north of the origin.
    pub y: Vec<i32>,
    /// Decimetres above the ground.
    pub z: Vec<i32>,
    /// Tenths of a degree true.
    pub heading: Vec<u16>,
    /// [`Phase`] numbers.
    pub phase: Vec<u8>,
    /// Flag bits: [`FLAG_PAN_PAN`], [`FLAG_MAYDAY`], [`FLAG_DELAYED`],
    /// [`FLAG_DIVERTING`].
    pub flags: Vec<u8>,
}

impl FrameColumns {
    fn clear(&mut self) {
        self.ids.clear();
        self.x.clear();
        self.y.clear();
        self.z.clear();
        self.heading.clear();
        self.phase.clear();
        self.flags.clear();
    }

    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether there are no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// A change to what is known about one aircraft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterEntry {
    /// The aircraft's identifier, which stays with it.
    pub id: u32,
    /// The flight it is now.
    pub flight: String,
    /// ICAO type designator.
    pub aircraft: &'static str,
    /// Wake class.
    pub wake: WakeClass,
    /// Whether it is an arrival.
    pub arriving: bool,
    /// The emergency it has declared, if any.
    pub emergency: Option<Emergency>,
    /// What its label says while it has an emergency, such as
    /// "Mayday BAW12"; otherwise empty.
    pub notice: String,
    /// The model it is drawn with.
    pub shape: Shape,
    /// Its tail colour, below [`crate::looks::LIVERIES`].
    pub livery: u8,
    /// Whether it has left the scene.
    pub removed: bool,
}

/// A flight request seen but not yet accepted or refused.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Request {
    aircraft: u16,
    earliest_ms: Ms,
    landing: bool,
    onward: Option<(String, Ms)>,
}

/// Where a departing aircraft stands before pushback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StandRef {
    Gate(usize, u16),
    Remote(usize),
}

/// Where in the airport's queue order a departure is: emergency, time
/// asked, then the order events gave it.
type LineKey = (u8, Ms, u64);

/// One physical aircraft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    /// Its identifier.
    pub id: u32,
    /// The flight it is now.
    pub flight: String,
    /// The flight it leaves as, while it is still the arrival.
    pub onward: Option<String>,
    /// Position in the aircraft type table.
    pub aircraft: u16,
    /// Whether it is an arrival.
    pub arriving: bool,
    /// The emergency it has declared, if any.
    pub emergency: Option<Emergency>,
    /// The legs from now on, in time order.
    pub legs: Vec<Leg>,
    /// When it is removed, once climbing away or diverting.
    pub removes_ms: Option<Ms>,
    asked_ms: Ms,
    onward_due_ms: Option<Ms>,
    landing_delay_ms: Option<Ms>,
    hold: Option<(usize, u32)>,
    /// The runway end it is on or last used.
    used_end: Option<usize>,
    /// The runway end it is bound for.
    end: Option<usize>,
    stand: Option<StandRef>,
    spot: Option<usize>,
    line_key: Option<LineKey>,
    line_place: Option<usize>,
    taxi_via: Vec<Point>,
    taxi_start_ms: Ms,
    ready_ms: Ms,
    /// When the airport has it ready at the runway, which orders its line.
    queue_ready_ms: Ms,
    diverting: bool,
    climbing_until_ms: Ms,
    last_seen: (Point3, u16),
}

impl Track {
    /// Where it is at `t`, and its heading.
    ///
    /// # Panics
    /// If it has no legs, which would be a bug in the planner.
    #[must_use]
    pub fn at(&self, t: Ms) -> (Point3, u16) {
        let Some(first) = self.legs.first() else {
            return self.last_seen;
        };
        if t < first.start_ms {
            return first.at(first.start_ms);
        }
        let leg = self
            .legs
            .iter()
            .rev()
            .find(|l| l.start_ms <= t)
            .expect("a leg starts before t");
        assert!(
            leg.covers(t) || leg.end_ms.is_some_and(|e| e <= t),
            "Track::at: {} has no leg at {t}",
            self.flight
        );
        leg.at(t)
    }

    /// The leg in use at `t`: the last to start by then.
    #[must_use]
    pub fn leg_at(&self, t: Ms) -> Option<&Leg> {
        self.legs.iter().rev().find(|l| l.start_ms <= t)
    }

    /// When it first appears.
    #[must_use]
    pub fn appears_ms(&self) -> Ms {
        self.legs.first().map_or(Ms::MAX, |l| l.start_ms)
    }

    /// Whether it was in the scene before `t`.
    #[must_use]
    pub fn seen_before(&self, t: Ms) -> bool {
        self.appears_ms() < t
    }

    /// How late it is at `t`: an arrival past the time it asked to land,
    /// or once down, its landing or its next departure, whichever is
    /// later; a departure past the earliest it could have been at the
    /// runway, up to its take-off.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn late_ms(&self, t: Ms) -> Ms {
        let late = if self.arriving {
            let leaving = self
                .onward_due_ms
                .map_or(0, |due| t.saturating_sub(due + START_UP_MS));
            match self.landing_delay_ms {
                Some(delay) => delay.max(leaving),
                None => t.saturating_sub(self.asked_ms),
            }
        } else {
            let taxi = self.ready_ms.saturating_sub(self.taxi_start_ms);
            let rolling = self
                .legs
                .iter()
                .find(|l| l.phase == Phase::TakeOffRoll)
                .map_or(t, |l| l.start_ms.min(t));
            rolling.saturating_sub(self.asked_ms + START_UP_MS + taxi)
        };
        assert!(
            late <= t.max(self.landing_delay_ms.unwrap_or(0)),
            "late_ms: {} late by {late} at {t}",
            self.flight
        );
        late
    }

    /// The runway it is on or last used, if any.
    fn used_runway(&self, scene: &Scene) -> Option<usize> {
        let runway = scene.ends[self.used_end?].runway;
        assert!(
            runway < scene.runways.len(),
            "used_runway: {} on runway {runway}",
            self.flight
        );
        Some(runway)
    }

    /// The runway end it is bound for, or else the one it is on or last
    /// used, if any.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn end_name<'a>(&self, scene: &'a Scene) -> Option<&'a str> {
        let end = &scene.ends[self.end.or(self.used_end)?];
        assert!(!end.name.is_empty(), "end_name: a runway end with no name");
        Some(&end.name)
    }

    /// Its gate in words, if it has one: "gate 14", with the terminal's
    /// name before it where there are several.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn gate(&self, scene: &Scene) -> Option<String> {
        let Some(StandRef::Gate(t, gate)) = self.stand else {
            return None;
        };
        assert!(gate > 0, "gate: {} at gate 0", self.flight);
        Some(match &scene.terminals[..] {
            [_] => format!("gate {gate}"),
            terminals => format!("{} gate {gate}", terminals[t].name),
        })
    }

    /// The flight it leaves as and the earliest it may push back, while it
    /// is still the arrival.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn leaves_as(&self) -> Option<(&str, Ms)> {
        let onward = self.onward.as_deref()?;
        assert!(
            self.arriving && onward != self.flight,
            "leaves_as: {} leaves as {onward}",
            self.flight
        );
        Some((onward, self.onward_due_ms?))
    }

    /// Drops every plan from `t` on: legs that start then or later go, and
    /// the leg in use is cut at `t`.
    fn cut(&mut self, t: Ms) {
        if !self.legs.is_empty() {
            self.last_seen = self.at(t);
        }
        self.legs.retain(|l| l.start_ms < t);
        if let Some(last) = self.legs.last_mut()
            && last.end_ms.is_none_or(|e| e > t)
        {
            last.end_ms = Some(t);
        }
        assert!(
            self.legs.iter().all(|l| l.end_ms.is_some_and(|e| e <= t)),
            "cut: {} has a leg past {t}",
            self.flight
        );
    }

    /// Adds `leg` after the last one, which must end when it starts, turning
    /// to its course from the heading the last one ends on.
    fn push(&mut self, leg: Leg) {
        if leg.end_ms == Some(leg.start_ms) {
            return;
        }
        let leg = match self.legs.last() {
            Some(last) => {
                let (_, heading) = last.at(leg.start_ms);
                leg.turning_from(heading)
            }
            None => leg,
        };
        self.push_on_course(leg);
    }

    /// Adds `leg` after the last one, which must end when it starts, on its
    /// own course from the first: a landing or an unforced take-off.
    fn push_on_course(&mut self, leg: Leg) {
        if leg.end_ms == Some(leg.start_ms) {
            return;
        }
        if let Some(last) = self.legs.last() {
            assert_eq!(
                last.end_ms,
                Some(leg.start_ms),
                "M6: {} {:?} does not follow {:?}",
                self.flight,
                leg.phase,
                last.phase
            );
        }
        assert!(
            leg.top_speed() <= MAX_SPEED_DM_S,
            "M3: {} {:?} at {} dm/s: {leg:?}",
            self.flight,
            leg.phase,
            leg.top_speed()
        );
        self.legs.push(leg);
    }
}

/// Turns commands and outputs into tracks. See the module documentation.
#[derive(Clone, Debug)]
pub struct Planner {
    scene: Scene,
    seed: u64,
    tracks: BTreeMap<u32, Track>,
    by_flight: BTreeMap<String, u32>,
    pending: BTreeMap<String, Request>,
    next_id: u32,
    active: Vec<usize>,
    modes: Vec<RunwayMode>,
    holds: Vec<BTreeMap<u32, u32>>,
    lines: Vec<Vec<u32>>,
    spots: Vec<BTreeSet<usize>>,
    remote: BTreeSet<usize>,
    counter: u64,
    wet: bool,
    now_ms: Ms,
    forced_blends: u64,
    movements: u64,
    roster: Vec<RosterEntry>,
}

fn priority(emergency: Option<Emergency>) -> u8 {
    match emergency {
        Some(Emergency::Mayday) => 0,
        Some(Emergency::PanPan) => 1,
        None => 2,
    }
}

fn ground(p: Point) -> Point3 {
    (p.0, p.1, 0)
}

fn flat(p: Point3) -> Point {
    (p.0, p.1)
}

/// The length of a way along the ground.
fn length_of(route: &[Point]) -> i64 {
    route.windows(2).map(|w| distance(w[0], w[1])).sum()
}

fn path(route: Vec<Point>) -> Motion {
    let points = dedup(route.into_iter().map(ground).collect());
    Motion::path(points, Profile::Even, false)
}

/// Moving along `route` to a place in a line that points to `heading`:
/// backwards if the route goes straight back along the line.
fn along_line(route: Vec<Point>, heading: u16) -> Motion {
    let Motion::Path {
        points,
        heading_dd: course,
        ..
    } = path(route)
    else {
        unreachable!("a route is a path");
    };
    assert!(heading < 3_600, "along_line: heading {heading}");
    match points[..] {
        [at] => Motion::Still {
            at,
            heading_dd: heading,
        },
        [_, _] if geom::turn(course, 1_800) == heading => Motion::path(points, Profile::Even, true),
        _ => Motion::path(points, Profile::Even, false),
    }
}

/// The time to cover `length` decimetres at `dm_s`, at least `least_ms`.
fn time_for(length: i64, dm_s: i64, least_ms: Ms) -> Ms {
    assert!(dm_s > 0 && length >= 0, "time_for: {length} dm at {dm_s}");
    let ms = Ms::try_from(length * 1_000 / dm_s).expect("positive");
    ms.max(least_ms)
}

impl Planner {
    /// A planner for `scene`, with cosmetic choices drawn from `seed`, and
    /// the runway ends `active` in use at the start.
    ///
    /// # Panics
    /// If `active` names an end the scene does not have.
    #[must_use]
    pub fn new(scene: Scene, seed: u64, active: &[String], modes: Vec<RunwayMode>) -> Self {
        let ends = scene.ends.len();
        let runways = scene.runways.len();
        assert_eq!(modes.len(), runways, "Planner::new: one mode per runway");
        let active = active
            .iter()
            .map(|name| scene.end_index(name).expect("an active end exists"))
            .collect();
        Self {
            scene,
            seed,
            tracks: BTreeMap::new(),
            by_flight: BTreeMap::new(),
            pending: BTreeMap::new(),
            next_id: 1,
            active,
            modes,
            holds: vec![BTreeMap::new(); ends],
            lines: vec![Vec::new(); ends],
            spots: vec![BTreeSet::new(); runways],
            remote: BTreeSet::new(),
            counter: 0,
            wet: false,
            now_ms: 0,
            forced_blends: 0,
            movements: 0,
            roster: Vec::new(),
        }
    }

    /// The scene it plans in.
    #[must_use]
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Every track, by identifier.
    #[must_use]
    pub fn tracks(&self) -> &BTreeMap<u32, Track> {
        &self.tracks
    }

    /// The aircraft flying or about to fly as `flight`, if any.
    #[must_use]
    pub fn id_of(&self, flight: &str) -> Option<u32> {
        self.by_flight.get(flight).copied()
    }

    /// The flight aircraft `id` is now, if it is in the scene.
    #[must_use]
    pub fn flight_of(&self, id: u32) -> Option<&str> {
        self.tracks.get(&id).map(|t| t.flight.as_str())
    }

    /// How many times a plan could not meet an anchor and slid onto it
    /// instead.
    #[must_use]
    pub fn forced_blends(&self) -> u64 {
        self.forced_blends
    }

    /// Landings and take-offs seen.
    #[must_use]
    pub fn movements(&self) -> u64 {
        self.movements
    }

    /// Takes the roster changes since the last call.
    pub fn take_roster(&mut self) -> Vec<RosterEntry> {
        std::mem::take(&mut self.roster)
    }

    /// A command about to be applied at `at_ms`: requests give the
    /// aircraft type, the time asked for and the onward flight.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn observe_command(&mut self, at_ms: Ms, command: &Command) {
        assert!(
            at_ms >= self.now_ms,
            "observe_command: {at_ms} before {}",
            self.now_ms
        );
        let (flight, request) = match command {
            Command::RequestLanding {
                flight,
                aircraft,
                earliest_ms,
                onward,
                ..
            } => (
                flight,
                aircraft_index(aircraft).map(|a| Request {
                    aircraft: a,
                    earliest_ms: (*earliest_ms).max(at_ms),
                    landing: true,
                    onward: onward.as_ref().map(|o| (o.flight.clone(), o.earliest_ms)),
                }),
            ),
            Command::RequestDeparture {
                flight,
                aircraft,
                earliest_ms,
            } => (
                flight,
                aircraft_index(aircraft).map(|a| Request {
                    aircraft: a,
                    earliest_ms: (*earliest_ms).max(at_ms),
                    landing: false,
                    onward: None,
                }),
            ),
            _ => return,
        };
        if let Some(request) = request
            && !self.by_flight.contains_key(flight)
        {
            self.pending.insert(flight.clone(), request);
        }
        assert!(
            self.pending.len() <= 64,
            "observe_command: {} requests never answered",
            self.pending.len()
        );
    }

    /// Plays every planned change due by `t`: aircraft whose climb or
    /// diversion has ended leave the scene.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn settle(&mut self, t: Ms) {
        assert!(t >= self.now_ms, "settle: {t} before {}", self.now_ms);
        self.now_ms = t;
        let gone: Vec<u32> = self
            .tracks
            .values()
            .filter(|track| track.removes_ms.is_some_and(|r| r <= t))
            .map(|track| track.id)
            .collect();
        for id in gone {
            self.remove(id);
        }
        assert!(
            self.tracks
                .values()
                .all(|tr| tr.removes_ms.is_none_or(|r| r > t)),
            "settle: a track outlived its removal"
        );
    }

    fn remove(&mut self, id: u32) {
        let track = self.tracks.remove(&id).expect("remove: a track");
        self.by_flight.retain(|_, v| *v != id);
        if let Some((e, level)) = track.hold {
            self.holds[e].remove(&level);
        }
        if let Some(e) = track.end {
            self.lines[e].retain(|v| *v != id);
        }
        self.roster.push(RosterEntry {
            removed: true,
            ..Self::entry(&track)
        });
        assert!(
            !self.by_flight.values().any(|v| *v == id),
            "remove: {id} still named"
        );
        assert!(!self.tracks.contains_key(&id), "remove: {id} still tracked");
    }

    fn entry(track: &Track) -> RosterEntry {
        let kind = aircraft(track.aircraft);
        RosterEntry {
            id: track.id,
            flight: track.flight.clone(),
            aircraft: kind.icao,
            wake: kind.wake,
            arriving: track.arriving,
            emergency: track.emergency,
            notice: track.emergency.map_or_else(String::new, |kind| {
                format!("{} {}", emergency_name(kind), track.flight)
            }),
            shape: look_of(kind.icao).shape,
            livery: livery_of(&track.flight),
            removed: false,
        }
    }

    fn track(&mut self, flight: &str) -> Option<&mut Track> {
        let id = *self.by_flight.get(flight)?;
        self.tracks.get_mut(&id)
    }

    fn position(&self, id: u32, t: Ms) -> (Point3, u16) {
        self.tracks[&id].at(t)
    }

    /// One output of the airport, in the order it gave them.
    ///
    /// A diversion for running out of holding time is stamped with its
    /// deadline, which the airport may notice later; the planner, which has
    /// already shown the plane holding, sends it away from the latest time
    /// it has seen.
    ///
    /// # Panics
    /// If other outputs arrive out of time order, which would be a bug in
    /// the session.
    pub fn observe_output(&mut self, output: &Output) {
        let at = output_time(output);
        let late = matches!(output, Output::Diverted { .. } | Output::Cancelled { .. });
        if let Some(at) = at {
            assert!(
                at >= self.now_ms || late,
                "observe_output: {output:?} before {}",
                self.now_ms
            );
            self.settle(at.max(self.now_ms));
        }
        match output {
            Output::Accepted { flight, at_ms } => self.accepted(flight, *at_ms),
            Output::Rejected { subject, .. } => {
                self.pending.remove(subject);
            }
            Output::EmergencyDeclared {
                flight,
                at_ms,
                kind,
            } => self.emergency(flight, *kind, *at_ms),
            Output::ApproachStarted {
                flight,
                runway,
                at_ms,
                lands_ms,
            } => self.approach(flight, runway, *at_ms, *lands_ms),
            Output::WentAround {
                flight,
                runway,
                at_ms,
                ..
            } => self.went_around(flight, runway, *at_ms),
            Output::Landed {
                flight,
                runway,
                at_ms,
                vacated_ms,
                delay_ms,
                ..
            } => self.landed(flight, runway, *at_ms, *vacated_ms, *delay_ms),
            Output::WaitingForGate { flight, at_ms } => self.wait_for_gate(flight, *at_ms),
            Output::GateAssigned {
                flight,
                terminal,
                gate,
                at_ms,
                parks_ms,
            } => self.gate_assigned(flight, terminal, *gate, *at_ms, *parks_ms),
            Output::Parked { flight, .. } => self.end_emergency(flight),
            Output::LeftGate { flight, at_ms, .. } => self.left_gate(flight, *at_ms),
            Output::PushedBack {
                flight,
                runway,
                at_ms,
                ready_ms,
            } => self.pushed_back(flight, runway, *at_ms, *ready_ms),
            Output::Rerouted {
                flight,
                runway,
                at_ms,
                ready_ms,
            } => self.rerouted(flight, runway, *at_ms, *ready_ms),
            Output::Departed {
                flight,
                runway,
                at_ms,
                vacated_ms,
                ..
            } => self.departed(flight, runway, *at_ms, *vacated_ms),
            Output::Diverted { flight, at_ms, .. } => {
                self.diverted(flight, (*at_ms).max(self.now_ms));
            }
            Output::Cancelled { flight, .. } => {
                if let Some(id) = self.by_flight.remove(flight)
                    && let Some(track) = self.tracks.get_mut(&id)
                {
                    track.onward = None;
                }
            }
            Output::ActiveRunways { at_ms, runways } => self.active_runways(runways, *at_ms),
            Output::RunwayModeChanged { runway, mode, .. } => {
                if let Some(r) = self.scene.runways.iter().position(|g| &g.name == runway) {
                    self.modes[r] = *mode;
                }
            }
            Output::ConditionsChanged { surface, at_ms, .. } => {
                let wet = *surface == Surface::Wet;
                if wet != self.wet {
                    self.wet = wet;
                    for e in 0..self.lines.len() {
                        self.relay_line(e, *at_ms);
                    }
                }
            }
            _ => {}
        }
    }

    fn accepted(&mut self, flight: &str, at: Ms) {
        if self.by_flight.contains_key(flight) {
            return;
        }
        let Some(request) = self.pending.remove(flight) else {
            return;
        };
        let id = self.next_id;
        self.next_id += 1;
        let mut track = Track {
            id,
            flight: flight.to_owned(),
            onward: request.onward.as_ref().map(|o| o.0.clone()),
            aircraft: request.aircraft,
            arriving: request.landing,
            emergency: None,
            legs: Vec::new(),
            removes_ms: None,
            asked_ms: request.earliest_ms,
            onward_due_ms: request.onward.as_ref().map(|o| o.1),
            landing_delay_ms: None,
            hold: None,
            used_end: None,
            end: None,
            stand: None,
            spot: None,
            line_key: None,
            line_place: None,
            taxi_via: Vec::new(),
            taxi_start_ms: 0,
            ready_ms: 0,
            queue_ready_ms: 0,
            diverting: false,
            climbing_until_ms: 0,
            last_seen: ((0, 0, 0), 0),
        };
        if request.landing {
            let e = self.choose_hold_end(None);
            let level = self.take_level(e, id);
            track.hold = Some((e, level));
            let start = request.earliest_ms.saturating_sub(INBOUND_MS).max(at);
            let fix = self.hold_point(e, level);
            let edge = self.scene.edge_point(self.edge_angle(flight));
            let edge = (edge.0, edge.1, INBOUND_HEIGHT_DM);
            let span = request.earliest_ms - start;
            let f = geom::fraction(span, 0, INBOUND_MS);
            let from = (
                geom::lerp(fix.0, edge.0, f),
                geom::lerp(fix.1, edge.1, f),
                geom::lerp(fix.2, edge.2, f),
            );
            track.push(Leg::new(
                Phase::Inbound,
                start,
                Some(request.earliest_ms),
                Motion::path(vec![from, fix], Profile::Even, false),
            ));
            track.push(self.orbit_leg(e, level, request.earliest_ms, None));
        } else {
            let i = (0..=self.remote.len())
                .find(|i| !self.remote.contains(i))
                .expect("a free remote stand");
            self.remote.insert(i);
            let stand = self.remote_stand(i);
            track.stand = Some(StandRef::Remote(i));
            track.push(
                Leg::new(
                    Phase::AtStand,
                    at,
                    None,
                    Motion::Still {
                        at: ground(stand.point),
                        heading_dd: stand.heading_dd,
                    },
                )
                .holding(Slot::Remote(i)),
            );
        }
        self.roster.push(Self::entry(&track));
        self.by_flight.insert(flight.to_owned(), id);
        if let Some(onward) = &track.onward {
            self.by_flight.insert(onward.clone(), id);
        }
        assert!(
            self.tracks.insert(id, track).is_none(),
            "accepted: {id} reused"
        );
        assert!(
            self.by_flight.len() <= 2 * self.tracks.len(),
            "accepted: names"
        );
    }

    fn remote_stand(&self, i: usize) -> Stand {
        self.scene.remote_stand(i)
    }

    fn edge_angle(&self, flight: &str) -> u32 {
        let mut hash = Fnv1a::new();
        std::hash::Hasher::write(&mut hash, flight.as_bytes());
        let mut rng = Rng::new(mix(self.seed, std::hash::Hasher::finish(&hash)));
        let angle = u32::try_from(rng.below(3_600)).expect("below 3 600");
        assert!(angle < 3_600, "edge_angle: {angle}");
        angle
    }

    fn choose_hold_end(&self, current: Option<usize>) -> usize {
        let landing: Vec<usize> = self
            .active
            .iter()
            .copied()
            .filter(|&e| self.modes[self.scene.ends[e].runway].allows(true))
            .collect();
        let candidates = if landing.is_empty() {
            &self.active
        } else {
            &landing
        };
        if current.is_some_and(|c| candidates.contains(&c)) {
            return current.expect("checked");
        }
        let chosen = candidates
            .iter()
            .copied()
            .min_by_key(|&e| (self.holds[e].len(), e))
            .or(current)
            .unwrap_or(0);
        assert!(chosen < self.scene.ends.len(), "choose_hold_end: {chosen}");
        chosen
    }

    fn take_level(&mut self, e: usize, id: u32) -> u32 {
        let taken = u32::try_from(self.holds[e].len()).expect("few holding levels");
        let level = (0..=taken)
            .find(|l| !self.holds[e].contains_key(l))
            .expect("a free level");
        self.holds[e].insert(level, id);
        assert!(self.holds[e][&level] == id, "take_level: {level}");
        level
    }

    fn hold_point(&self, e: usize, level: u32) -> Point3 {
        let end = &self.scene.ends[e];
        let height = end.fix_height_dm + i64::from(level) * HOLD_LEVEL_DM;
        assert!(height > 0, "hold_point: height {height}");
        (end.fix.0, end.fix.1, height)
    }

    /// The orbit of end `e` at `level` from `from_ms`, starting at the fix,
    /// or at the point nearest `near`.
    fn orbit_leg(&self, e: usize, level: u32, from_ms: Ms, near: Option<Point>) -> Leg {
        let end = &self.scene.ends[e];
        let start_dd = near.map_or(end.hold_fix_dd, |p| heading_dd(end.hold_centre, p));
        Leg::new(
            Phase::Holding,
            from_ms,
            None,
            Motion::Orbit {
                centre: end.hold_centre,
                radius: HOLD_RADIUS_DM,
                height: self.hold_point(e, level).2,
                start_dd,
                from_ms,
                period_ms: HOLD_PERIOD_MS,
            },
        )
    }

    fn emergency(&mut self, flight: &str, kind: Emergency, at: Ms) {
        let counter = self.counter;
        let Some(track) = self.track(flight) else {
            return;
        };
        track.emergency = Some(kind);
        let entry = Self::entry(track);
        let end = track.end;
        if let Some(key) = &mut track.line_key {
            key.0 = priority(Some(kind));
            key.2 = counter;
        }
        self.counter += 1;
        self.roster.push(entry);
        if let Some(e) = end {
            self.relay_line(e, at);
        }
    }

    /// Ends the emergency of `flight`, now at its gate.
    fn end_emergency(&mut self, flight: &str) {
        let Some(track) = self.track(flight) else {
            return;
        };
        assert!(
            track.arriving,
            "end_emergency: {flight} parked as a departure"
        );
        if track.emergency.take().is_none() {
            return;
        }
        let entry = Self::entry(track);
        assert!(
            entry.notice.is_empty(),
            "end_emergency: {flight} still has a label"
        );
        self.roster.push(entry);
    }

    fn approach(&mut self, flight: &str, runway: &str, at: Ms, lands: Ms) {
        let Some(e) = self.scene.end_index(runway) else {
            return;
        };
        let Some(&id) = self.by_flight.get(flight) else {
            return;
        };
        let (p0, _) = self.position(id, at);
        self.release_hold(id);
        let end = self.scene.ends[e].clone();
        let threshold = ground(end.threshold);
        let fix = (end.fix.0, end.fix.1, end.fix_height_dm);
        let span = lands.saturating_sub(at);
        let track = self.tracks.get_mut(&id).expect("a track");
        let old = track.legs.iter().rev().find(|l| l.start_ms <= at).cloned();
        track.cut(at);
        track.used_end = Some(e);
        track.end = Some(e);
        let mut planned = Leg::new(
            Phase::Approach,
            at,
            Some(lands),
            Motion::path(vec![fix, threshold], Profile::Even, false),
        );
        if let Some(old) = old {
            planned.blend = Some(Box::new(Blend {
                from: strip(old, at),
                until_ms: at + BLEND_MS.min(span / 2),
            }));
        }
        if span > 1 && planned.top_speed() <= APPROACH_JOIN_DM_S {
            track.push(planned);
            return;
        }
        let mut forced = true;
        let mut chosen = None;
        let seen = track.seen_before(at) || !track.legs.is_empty();
        for quarter in (0..=4).rev() {
            let d = distance(end.fix, end.threshold) * quarter / 4;
            let join = step(
                end.threshold,
                u32::from(geom::turn(end.heading_dd, 1_800)),
                d,
            );
            let join = (join.0, join.1, d * crate::scene::GLIDE_E4 / 10_000);
            let points = if seen {
                vec![p0, join, threshold]
            } else {
                vec![join, threshold]
            };
            let points = dedup(points);
            let motion = if points.len() == 1 {
                Motion::Still {
                    at: threshold,
                    heading_dd: end.heading_dd,
                }
            } else {
                Motion::path(points, Profile::Even, false)
            };
            let leg = Leg::new(Phase::Approach, at, Some(lands), motion).ending_on(end.heading_dd);
            let fits = leg.top_speed() <= APPROACH_JOIN_DM_S;
            chosen = Some(leg);
            if fits {
                forced = false;
                break;
            }
        }
        track.push(chosen.expect("five tries"));
        if forced {
            self.forced_blends += 1;
        }
    }

    fn release_hold(&mut self, id: u32) {
        let track = self.tracks.get_mut(&id).expect("release_hold: a track");
        if let Some((e, level)) = track.hold.take() {
            let freed = self.holds[e].remove(&level);
            assert_eq!(freed, Some(id), "release_hold: level {level} of end {e}");
        }
        assert!(
            self.tracks[&id].hold.is_none(),
            "release_hold: still holding"
        );
    }

    fn went_around(&mut self, flight: &str, runway: &str, at: Ms) {
        let Some(e) = self.scene.end_index(runway) else {
            return;
        };
        let Some(&id) = self.by_flight.get(flight) else {
            return;
        };
        let (p0, _) = self.position(id, at);
        let heading = self.scene.ends[e].heading_dd;
        let out = self.scene.ray(flat(p0), u32::from(heading), GO_AROUND_DM);
        let out = (out.0, out.1, p0.2.max(GO_AROUND_HEIGHT_DM));
        let to = self.choose_hold_end(None);
        let level = self.take_level(to, id);
        let track = self.tracks.get_mut(&id).expect("a track");
        track.cut(at);
        track.hold = Some((to, level));
        track.end = None;
        track.climbing_until_ms = at + GO_AROUND_MS;
        track.push(Leg::new(
            Phase::GoAround,
            at,
            Some(at + GO_AROUND_MS),
            Motion::path(vec![p0, out], Profile::Even, false),
        ));
        self.return_to_hold(id, at + GO_AROUND_MS, Phase::GoAround);
    }

    /// From `from_ms`, flies aircraft `id` from where its plan has it then
    /// to its holding fix at [`RETURN_DM_S`], and into the orbit.
    fn return_to_hold(&mut self, id: u32, from_ms: Ms, phase: Phase) {
        let (e, level) = self.tracks[&id].hold.expect("return_to_hold: a hold");
        let (p, _) = self.position(id, from_ms);
        let fix = self.hold_point(e, level);
        let arrives = from_ms + time_for(distance3(p, fix), RETURN_DM_S, 1_000);
        let orbit = self.orbit_leg(e, level, arrives, None);
        let track = self.tracks.get_mut(&id).expect("a track");
        track.cut(from_ms);
        track.push(Leg::new(
            phase,
            from_ms,
            Some(arrives),
            Motion::path(vec![p, fix], Profile::Even, false),
        ));
        track.push(orbit);
        assert!(
            track.legs.last().is_some_and(|l| l.end_ms.is_none()),
            "return_to_hold"
        );
    }

    fn landed(&mut self, flight: &str, runway: &str, at: Ms, vacated: Ms, delay: Ms) {
        let Some(e) = self.scene.end_index(runway) else {
            return;
        };
        let Some(&id) = self.by_flight.get(flight) else {
            return;
        };
        self.movements += 1;
        let (p0, _) = self.position(id, at);
        let end = &self.scene.ends[e];
        let threshold = ground(end.threshold);
        let centre = ground(self.scene.runways[end.runway].centre);
        let heading = end.heading_dd;
        let seen = self.tracks[&id].seen_before(at);
        let p0 = if seen { p0 } else { threshold };
        if p0 != threshold {
            self.forced_blends += 1;
        }
        let track = self.tracks.get_mut(&id).expect("a track");
        track.cut(at);
        track.used_end = Some(e);
        track.end = None;
        track.landing_delay_ms = Some(delay);
        track.push_on_course(Leg::new(
            Phase::Rollout,
            at,
            Some(vacated),
            Motion::path(dedup(vec![p0, threshold, centre]), Profile::Slowing, false),
        ));
        track.push(Leg::new(
            Phase::Rollout,
            vacated,
            None,
            Motion::Still {
                at: centre,
                heading_dd: heading,
            },
        ));
    }

    fn wait_for_gate(&mut self, flight: &str, at: Ms) {
        let Some(&id) = self.by_flight.get(flight) else {
            return;
        };
        let Some(r) = self.tracks[&id].used_runway(&self.scene) else {
            return;
        };
        let i = (0..=self.spots[r].len())
            .find(|i| !self.spots[r].contains(i))
            .expect("a free spot");
        self.spots[r].insert(i);
        let spot = self.scene.spot(r, i);
        let (p0, _) = self.position(id, at);
        let route = self.scene.route_to_spot(flat(p0), r, i);
        let there = at + time_for(length_of(&route), SHUFFLE_DM_S, 1_000);
        let track = self.tracks.get_mut(&id).expect("a track");
        track.cut(at);
        track.spot = Some(i);
        track.push(Leg::new(
            Phase::WaitingForGate,
            at,
            Some(there),
            path(route),
        ));
        track.push(
            Leg::new(
                Phase::WaitingForGate,
                there,
                None,
                Motion::Still {
                    at: ground(spot.point),
                    heading_dd: spot.heading_dd,
                },
            )
            .holding(Slot::Spot(r, i)),
        );
    }

    fn gate_assigned(&mut self, flight: &str, terminal: &str, gate: u16, at: Ms, parks: Ms) {
        let Some(t) = self.scene.terminal_index(terminal) else {
            return;
        };
        let Some(&id) = self.by_flight.get(flight) else {
            return;
        };
        let Some(r) = self.tracks[&id].used_runway(&self.scene) else {
            return;
        };
        let p0 = flat(self.position(id, at).0);
        let stand = self.scene.gate_stand(t, gate);
        let spot = self.tracks[&id].spot;
        if let Some(i) = spot {
            self.spots[r].remove(&i);
        }
        let lane = spot.and_then(|i| self.scene.backs_out_to(p0, &self.scene.spot(r, i)));
        let track = self.tracks.get_mut(&id).expect("a track");
        track.cut(at);
        track.spot = None;
        track.stand = Some(StandRef::Gate(t, gate));
        let mut from = (at, p0);
        if let Some(lane) = lane {
            let backing = time_for(distance(p0, lane), BACK_OUT_DM_S, 1_000);
            let out = at + backing.min(parks.saturating_sub(at) / 4);
            track.push(Leg::new(
                Phase::TaxiIn,
                at,
                Some(out),
                Motion::path(vec![ground(p0), ground(lane)], Profile::Even, true),
            ));
            from = (out, lane);
        }
        track.push(Leg::new(
            Phase::TaxiIn,
            from.0,
            Some(parks),
            path(self.scene.route_to_gate(from.1, r, t, gate)),
        ));
        track.push(
            Leg::new(
                Phase::AtGate,
                parks,
                None,
                Motion::Still {
                    at: ground(stand.point),
                    heading_dd: stand.heading_dd,
                },
            )
            .holding(Slot::Gate(t, gate)),
        );
    }

    fn left_gate(&mut self, flight: &str, at: Ms) {
        let Some(&id) = self.by_flight.get(flight) else {
            return;
        };
        if self.tracks[&id].onward.is_none() {
            let track = self.tracks.get_mut(&id).expect("a track");
            track.cut(at);
            track.removes_ms = Some(at);
            self.settle(at);
        }
    }

    fn pushed_back(&mut self, flight: &str, runway: &str, at: Ms, ready: Ms) {
        let Some(e) = self.scene.end_index(runway) else {
            return;
        };
        let Some(&id) = self.by_flight.get(flight) else {
            return;
        };
        let Some(stand_ref) = self.tracks[&id].stand else {
            return;
        };
        let (stand, terminal) = match stand_ref {
            StandRef::Gate(t, g) => (self.scene.gate_stand(t, g), t),
            StandRef::Remote(i) => {
                self.remote.remove(&i);
                (self.remote_stand(i), 0)
            }
        };
        let via = self.scene.way_out(&stand, terminal);
        let key = (priority(self.tracks[&id].emergency), ready, self.counter);
        self.counter += 1;
        let track = self.tracks.get_mut(&id).expect("a track");
        if track.arriving {
            track.arriving = false;
            flight.clone_into(&mut track.flight);
            track.onward = None;
            track.asked_ms = track.onward_due_ms.unwrap_or(track.asked_ms);
            let entry = Self::entry(track);
            self.by_flight.retain(|name, v| *v != id || name == flight);
            self.roster.push(entry);
        }
        let track = self.tracks.get_mut(&id).expect("a track");
        track.cut(at);
        track.stand = None;
        let pushed_at = at + PUSHBACK_MOVE_MS.min(START_UP_MS);
        track.push(Leg::new(
            Phase::Pushback,
            at,
            Some(pushed_at),
            Motion::path(
                vec![ground(stand.point), ground(stand.pushed)],
                Profile::Even,
                true,
            ),
        ));
        track.push(Leg::new(
            Phase::Pushback,
            pushed_at,
            Some(at + START_UP_MS),
            Motion::Still {
                at: ground(stand.pushed),
                heading_dd: stand.heading_dd,
            },
        ));
        track.taxi_via = via;
        track.taxi_start_ms = at + START_UP_MS;
        track.ready_ms = ready;
        track.queue_ready_ms = ready;
        track.end = Some(e);
        track.line_key = Some(key);
        track.line_place = None;
        self.lines[e].push(id);
        self.relay_line(e, at);
        assert!(
            self.tracks[&id].line_place.is_some(),
            "pushed_back: {flight} has no place in line"
        );
    }

    fn rerouted(&mut self, flight: &str, runway: &str, at: Ms, ready: Ms) {
        let Some(e) = self.scene.end_index(runway) else {
            return;
        };
        let Some(&id) = self.by_flight.get(flight) else {
            return;
        };
        let Some(old) = self.tracks[&id].end else {
            return;
        };
        if old == e {
            let track = self.tracks.get_mut(&id).expect("a track");
            track.queue_ready_ms = ready;
            if ready <= at {
                track.ready_ms = track.ready_ms.min(at);
            }
            self.relay_line(e, at);
            return;
        }
        self.lines[old].retain(|v| *v != id);
        let old_ready = self.taxi_end(id, at);
        let old_point = flat(self.position(id, old_ready).0);
        self.relay_line(old, at);
        let (p0, _) = self.position(id, at);
        let last_place = self.lines[e].len();
        let track = self.tracks.get_mut(&id).expect("a track");
        if at < old_ready {
            track.cut(old_ready);
            track.taxi_via = vec![old_point];
            track.taxi_start_ms = old_ready;
        } else {
            track.cut(at);
            track.taxi_via = vec![flat(p0)];
            track.taxi_start_ms = at;
        }
        track.queue_ready_ms = ready;
        let mut ready = ready;
        if ready <= track.taxi_start_ms {
            let from = *track.taxi_via.last().expect("a taxi starts somewhere");
            let length = length_of(&self.scene.route_to_line(from, e, last_place));
            let track = self.tracks.get_mut(&id).expect("a track");
            ready = track.taxi_start_ms + time_for(length, FORCED_TAXI_DM_S, 1_000);
            if length > 0 {
                self.forced_blends += 1;
            }
        }
        let track = self.tracks.get_mut(&id).expect("a track");
        assert!(
            ready > track.taxi_start_ms,
            "rerouted: {flight} ready at {ready}, taxiing from {} ({} to {runway} at {at}, old ready {old_ready})",
            track.taxi_start_ms,
            old
        );
        track.ready_ms = ready;
        track.end = Some(e);
        track.line_place = None;
        self.lines[e].push(id);
        self.relay_line(e, at);
    }

    /// Puts end `e`'s line in the order its aircraft reach it, then queue
    /// order, but behind the rest any that need more runway than this one
    /// has on the surface as it is, which the airport holds back; and sends each aircraft whose
    /// place changed to its new one, from `now`.
    fn relay_line(&mut self, e: usize, now: Ms) {
        let mut line = std::mem::take(&mut self.lines[e]);
        let length_m = self.scene.runways[self.scene.ends[e].runway].length_dm / DM_PER_M;
        line.sort_by_key(|id| {
            let track = &self.tracks[id];
            let key = track.line_key.expect("a departure in line has a key");
            let dry_m = aircraft(track.aircraft).runway_m;
            let needs_m = if self.wet {
                (dry_m * WET_LENGTH_PERCENT).div_ceil(100)
            } else {
                dry_m
            };
            (
                i64::from(needs_m) > length_m,
                track.queue_ready_ms,
                key.1,
                key.2,
            )
        });
        for (place, &id) in line.iter().enumerate() {
            if self.tracks[&id].line_place != Some(place) {
                self.retarget(id, e, place, now);
            }
        }
        assert!(
            line.windows(2).all(|w| w[0] != w[1]),
            "relay_line: an aircraft twice in line"
        );
        self.lines[e] = line;
        assert!(
            self.lines[e]
                .iter()
                .all(|id| self.tracks[id].end == Some(e)),
            "relay_line: a stranger in line"
        );
    }

    fn retarget(&mut self, id: u32, e: usize, place: usize, now: Ms) {
        let (p_now, _) = self.position(id, now);
        let track = self.tracks.get(&id).expect("a track");
        let (via, start) = if now < track.taxi_start_ms {
            (track.taxi_via.clone(), track.taxi_start_ms)
        } else if now < track.ready_ms {
            (vec![flat(p_now)], now)
        } else {
            self.move_up(id, e, place, now);
            return;
        };
        let from = *via.last().expect("a taxi starts somewhere");
        let mut route = via.clone();
        route.extend(self.scene.route_to_line(from, e, place).into_iter().skip(1));
        let ready = self.taxi_end(id, now);
        let track = &self.tracks[&id];
        let length = length_of(&route);
        let old_speed = track.leg_at(now).map_or(0, Leg::top_speed);
        let span = i64::try_from(ready - start).unwrap_or(i64::MAX).max(1);
        let taxiing = start == now && track.line_place.is_some_and(|old| old != place);
        if taxiing
            && length.saturating_mul(1_000) / span
                > old_speed.saturating_mul(5) / 4 + RETARGET_SLACK_DM_S
        {
            self.shuffle_after(id, e, place, ready);
            return;
        }
        let ready = if length.saturating_mul(1_000) / span > MAX_TAXI_DM_S {
            self.forced_blends += 1;
            start + time_for(length, FORCED_TAXI_DM_S, 1_000)
        } else {
            ready
        };
        let line_heading = self.scene.line_heading(e, place);
        let track = self.tracks.get_mut(&id).expect("a track");
        track.cut(start);
        track.taxi_via = via;
        track.taxi_start_ms = start;
        track.line_place = Some(place);
        track.push(
            Leg::new(Phase::TaxiOut, start, Some(ready), path(route)).ending_on(line_heading),
        );
        self.hold_short(id, e, place, ready);
    }

    /// Moves departure `id`, in the line behind end `e`, along it to `place`
    /// from `from_ms`, taking at least as long as it needs to turn.
    fn move_up(&mut self, id: u32, e: usize, place: usize, from_ms: Ms) {
        let (from, heading) = self.position(id, from_ms);
        let route = self.scene.route_along_line(flat(from), e, place);
        let line_heading = self.scene.line_heading(e, place);
        let turning = hurried_turn_time(turn_between(heading, line_heading));
        let there = from_ms + time_for(length_of(&route), SHUFFLE_DM_S, turning.max(1_000));
        let motion = along_line(route, line_heading);
        let track = self.tracks.get_mut(&id).expect("a track");
        track.cut(from_ms);
        track.line_place = Some(place);
        track.push(
            Leg::new(Phase::HoldingShort, from_ms, Some(there), motion).ending_on(line_heading),
        );
        self.hold_short(id, e, place, there);
    }

    /// Keeps departure `id` at `place` in the line behind end `e` from
    /// `from_ms`, when its last leg brings it there.
    fn hold_short(&mut self, id: u32, e: usize, place: usize, from_ms: Ms) {
        let still = Motion::Still {
            at: ground(self.scene.line_place(e, place)),
            heading_dd: self.scene.line_heading(e, place),
        };
        let track = self.tracks.get_mut(&id).expect("a track");
        track.push(
            Leg::new(Phase::HoldingShort, from_ms, None, still).holding(Slot::Line(e, place)),
        );
        assert_eq!(
            track.line_place,
            Some(place),
            "hold_short: {} holds elsewhere",
            track.flight
        );
    }

    /// When departure `id`, taxiing at `now`, reaches its line place: the
    /// airport's time, or later if its taxi was too long to make it.
    fn taxi_end(&self, id: u32, now: Ms) -> Ms {
        let track = &self.tracks[&id];
        let end = track.ready_ms.max(
            track
                .legs
                .iter()
                .rev()
                .find(|l| l.phase == Phase::TaxiOut)
                .and_then(|l| l.end_ms)
                .filter(|&e| e > now)
                .unwrap_or(0),
        );
        assert!(end >= track.ready_ms, "taxi_end: {} early", track.flight);
        end
    }

    /// Keeps a taxiing departure on its way to its old place, then
    /// shuffles it up to `place` once it is there at `ready`: too little
    /// time is left to change course.
    fn shuffle_after(&mut self, id: u32, e: usize, place: usize, ready: Ms) {
        let track = &self.tracks[&id];
        let Some(old) = track.line_place else { return };
        assert!(
            old != place,
            "shuffle_after: {} already at place {place}",
            track.flight
        );
        self.move_up(id, e, place, ready);
        assert!(
            self.tracks[&id]
                .legs
                .last()
                .is_some_and(|l| l.end_ms.is_none()),
            "shuffle_after: no end"
        );
    }

    fn departed(&mut self, flight: &str, runway: &str, at: Ms, vacated: Ms) {
        let Some(e) = self.scene.end_index(runway) else {
            return;
        };
        let Some(&id) = self.by_flight.get(flight) else {
            return;
        };
        self.movements += 1;
        if let Some(old) = self.tracks[&id].end {
            self.lines[old].retain(|v| *v != id);
            self.tracks.get_mut(&id).expect("a track").end = None;
            self.relay_line(old, at);
        }
        let (p0, _) = self.position(id, at);
        let end = self.scene.ends[e].clone();
        let roll_ms = vacated.saturating_sub(at);
        let length = self.scene.runways[end.runway].length_dm;
        let roll = (LIFT_OFF_HALF_DM_S * i64::try_from(roll_ms).expect("small") / 1_000)
            .clamp(1_000, (length - 2_000).max(1_000));
        let mut lift_off = step(end.threshold, u32::from(end.heading_dd), roll);
        let old = self.tracks[&id]
            .legs
            .iter()
            .rev()
            .find(|l| l.start_ms <= at)
            .cloned();
        let forced = flat(p0) != end.threshold || p0.2 != 0;
        let mut leg = Leg::new(
            Phase::TakeOffRoll,
            at,
            Some(vacated),
            Motion::path(
                vec![ground(end.threshold), ground(lift_off)],
                Profile::Speeding,
                false,
            ),
        );
        if forced && let Some(old) = old {
            self.forced_blends += 1;
            let gap = distance(flat(p0), end.threshold);
            let blend_ms = time_for(gap, 500, FORCED_BLEND_MS).min(roll_ms.max(1));
            leg.blend = Some(Box::new(Blend {
                from: strip(old, at),
                until_ms: at + blend_ms,
            }));
            if leg.top_speed() > MAX_SPEED_DM_S {
                let points = vec![ground(flat(p0)), ground(end.threshold), ground(lift_off)];
                leg = roll_along(points, Profile::Speeding, at, vacated);
            }
            if leg.top_speed() > MAX_SPEED_DM_S {
                let (join, off) = joining(flat(p0), &end, roll, length);
                lift_off = off;
                let points = vec![ground(flat(p0)), ground(join), ground(off)];
                leg = roll_along(points.clone(), Profile::Speeding, at, vacated);
                if leg.top_speed() > MAX_SPEED_DM_S {
                    leg = roll_along(points, Profile::Even, at, vacated);
                }
            }
        }
        let climb_out = self.scene.ray(
            lift_off,
            u32::from(end.heading_dd),
            CLIMB_DM_S * i64::try_from(CLIMB_MS / 1_000).expect("small"),
        );
        let track = self.tracks.get_mut(&id).expect("a track");
        track.cut(at);
        track.used_end = Some(e);
        track.line_key = None;
        track.line_place = None;
        if forced {
            track.push(leg);
        } else {
            track.push_on_course(leg);
        }
        track.push(Leg::new(
            Phase::Climb,
            vacated,
            Some(vacated + CLIMB_MS),
            Motion::path(
                vec![
                    ground(lift_off),
                    (climb_out.0, climb_out.1, CLIMB_HEIGHT_DM),
                ],
                Profile::Even,
                false,
            ),
        ));
        track.removes_ms = Some(vacated + CLIMB_MS);
    }

    fn diverted(&mut self, flight: &str, at: Ms) {
        let Some(&id) = self.by_flight.get(flight) else {
            return;
        };
        self.release_hold(id);
        if self.tracks[&id].appears_ms() > at {
            let track = self.tracks.get_mut(&id).expect("a track");
            track.legs.truncate(1);
            track.removes_ms = Some(at);
            self.settle(at);
            return;
        }
        let (p0, _) = self.position(id, at);
        let edge = self.scene.nearest_edge(flat(p0));
        let track = self.tracks.get_mut(&id).expect("a track");
        track.cut(at);
        track.diverting = true;
        track.push(Leg::new(
            Phase::Diverting,
            at,
            Some(at + DIVERT_MS),
            Motion::path(
                dedup(vec![p0, (edge.0, edge.1, p0.2.max(CLIMB_HEIGHT_DM))]),
                Profile::Even,
                false,
            ),
        ));
        track.removes_ms = Some(at + DIVERT_MS);
    }

    fn active_runways(&mut self, runways: &[String], at: Ms) {
        self.active = runways
            .iter()
            .filter_map(|name| self.scene.end_index(name))
            .collect();
        let holders: Vec<u32> = self
            .tracks
            .values()
            .filter(|t| t.hold.is_some())
            .map(|t| t.id)
            .collect();
        for id in holders {
            let (e, level) = self.tracks[&id].hold.expect("a holder");
            let to = self.choose_hold_end(Some(e));
            if to == e {
                continue;
            }
            self.holds[e].remove(&level);
            let new_level = self.take_level(to, id);
            self.tracks.get_mut(&id).expect("a track").hold = Some((to, new_level));
            self.move_hold(id, at);
        }
    }

    /// Sends a holding or inbound aircraft to its new holding fix from
    /// `at`.
    fn move_hold(&mut self, id: u32, at: Ms) {
        let track = &self.tracks[&id];
        let (e, level) = track.hold.expect("move_hold: a hold");
        if track.appears_ms() > at {
            let start = track.appears_ms();
            let from = track.legs[0].motion.first(start);
            let asked = track.asked_ms;
            let fix = self.hold_point(e, level);
            let orbit = self.orbit_leg(e, level, asked.max(start), None);
            let track = self.tracks.get_mut(&id).expect("a track");
            track.legs.clear();
            track.push(Leg::new(
                Phase::Inbound,
                start,
                Some(asked.max(start)),
                Motion::path(vec![from, fix], Profile::Even, false),
            ));
            track.push(orbit);
            return;
        }
        let leg = track.leg_at(at).expect("a leg now");
        match leg.phase {
            Phase::Holding => {
                let (p, _) = track.at(at);
                let old = strip(leg.clone(), at);
                let fix = self.hold_point(e, level);
                let span = time_for(distance3(p, fix), RETURN_DM_S * 3 / 4, BLEND_MS);
                let mut orbit = self.orbit_leg(e, level, at, Some(flat(p)));
                orbit.blend = Some(Box::new(Blend {
                    from: old,
                    until_ms: at + span,
                }));
                if orbit.top_speed() <= MAX_SPEED_DM_S {
                    let track = self.tracks.get_mut(&id).expect("a track");
                    track.cut(at);
                    track.push(orbit);
                } else {
                    self.return_to_hold(id, at, Phase::Holding);
                }
            }
            Phase::GoAround if at < track.climbing_until_ms => {
                let until = track.climbing_until_ms;
                self.return_to_hold(id, until, Phase::GoAround);
            }
            phase => {
                let phase = if phase == Phase::Inbound {
                    phase
                } else {
                    Phase::GoAround
                };
                let asked = track.asked_ms;
                let (p, _) = track.at(at);
                let fix = self.hold_point(e, level);
                let arrives = asked.max(at + time_for(distance3(p, fix), RETURN_DM_S, 1_000));
                let orbit = self.orbit_leg(e, level, arrives, None);
                let track = self.tracks.get_mut(&id).expect("a track");
                track.cut(at);
                track.push(Leg::new(
                    phase,
                    at,
                    Some(arrives),
                    Motion::path(vec![p, fix], Profile::Even, false),
                ));
                track.push(orbit);
            }
        }
    }

    fn flags(track: &Track, t: Ms) -> u8 {
        let mut flags = match track.emergency {
            Some(Emergency::PanPan) => FLAG_PAN_PAN,
            Some(Emergency::Mayday) => FLAG_MAYDAY,
            None => 0,
        };
        if track.diverting {
            flags |= FLAG_DIVERTING;
        }
        let gone = !track.arriving && track.removes_ms.is_some();
        if !gone && track.late_ms(t) > DELAYED_MS {
            flags |= FLAG_DELAYED;
        }
        assert!(flags < 16, "flags: {flags}");
        flags
    }

    /// The flights whose aircraft are in the scene at `t`.
    ///
    /// # Panics
    /// If an aircraft has no flight, which would be a bug here.
    #[must_use]
    pub fn flights_in_view(&self, t: Ms) -> BTreeSet<&str> {
        let flights: BTreeSet<&str> = self
            .tracks
            .values()
            .filter(|track| track.appears_ms() <= t && track.removes_ms.is_none_or(|r| r > t))
            .map(|track| track.flight.as_str())
            .collect();
        assert!(
            !flights.contains(""),
            "flights_in_view: an aircraft without a flight"
        );
        flights
    }

    /// Fills `columns` with every aircraft in the scene at `t`. Ask only for
    /// times up to the session clock: the planner never guesses ahead of
    /// the airport. A time before the last output shows aircraft that have
    /// left since as gone.
    ///
    /// # Panics
    /// If a position does not fit an `i32`, which would be a bug here.
    pub fn frame(&self, t: Ms, columns: &mut FrameColumns) {
        columns.clear();
        for track in self.tracks.values() {
            if track.appears_ms() > t || track.removes_ms.is_some_and(|r| r <= t) {
                continue;
            }
            let ((x, y, z), heading) = track.at(t);
            let leg = track.leg_at(t).expect("a visible track has a leg");
            columns.ids.push(track.id);
            columns.x.push(i32::try_from(x).expect("x fits an i32"));
            columns.y.push(i32::try_from(y).expect("y fits an i32"));
            columns.z.push(i32::try_from(z).expect("z fits an i32"));
            columns.heading.push(heading);
            columns.phase.push(leg.phase as u8);
            columns.flags.push(Self::flags(track, t));
        }
        assert!(
            columns.x.len() == columns.len() && columns.flags.len() == columns.len(),
            "frame: columns of different lengths"
        );
    }

    /// Checks M1 and M3 to M6 against the airport's `snapshot` at the
    /// planner's clock. Scans everything, so it runs only in debug builds,
    /// tests and the `paranoid` feature.
    ///
    /// # Panics
    /// On the first rule found broken.
    pub fn check_invariants(&self, snapshot: &Snapshot) {
        let t = self.now_ms;
        assert_eq!(
            snapshot.now_ms, t,
            "check_invariants: snapshot at another time"
        );
        // M1: every flight the airport handles has one track.
        let mut handled: BTreeSet<&str> = BTreeSet::new();
        handled.extend(snapshot.queue.iter().map(|q| q.flight.as_str()));
        for runway in &snapshot.runways {
            handled.extend(runway.approaches.iter().map(|a| a.flight.as_str()));
        }
        if let Some(ground) = &snapshot.ground {
            handled.extend(ground.waiting.iter().map(String::as_str));
            handled.extend(ground.stands.iter().map(|s| s.flight.as_str()));
            for terminal in &ground.terminals {
                handled.extend(terminal.gates.iter().map(|g| g.flight.as_str()));
            }
        }
        for flight in &handled {
            let id = self.by_flight.get(*flight);
            assert!(id.is_some(), "M1: {flight} has no track");
            assert!(
                self.tracks.contains_key(id.expect("checked")),
                "M1: {flight}"
            );
        }
        let mut slots: BTreeMap<Slot, u32> = BTreeMap::new();
        for track in self.tracks.values() {
            let named = handled.contains(track.flight.as_str())
                || track.onward.as_deref().is_some_and(|o| handled.contains(o));
            let leg = track.leg_at(t);
            let phase = leg.map(|l| l.phase);
            assert!(
                named
                    || matches!(
                        phase,
                        Some(Phase::Rollout | Phase::Climb | Phase::TakeOffRoll | Phase::Diverting)
                    ),
                "M1: {} ({phase:?}) is not handled by the airport",
                track.flight
            );
            // M6: legs follow one another with no gap or overlap.
            for pair in track.legs.windows(2) {
                assert_eq!(
                    pair[0].end_ms,
                    Some(pair[1].start_ms),
                    "M6: {}",
                    track.flight
                );
                assert!(
                    pair[0].start_ms < pair[1].start_ms,
                    "M6: {} empty leg",
                    track.flight
                );
            }
            assert!(
                track
                    .legs
                    .last()
                    .is_some_and(|l| l.end_ms.is_none_or(|e| e >= t)),
                "M6: {} has no plan for now",
                track.flight
            );
            for leg in &track.legs {
                assert!(
                    leg.top_speed() <= MAX_SPEED_DM_S,
                    "M3: {} {:?}",
                    track.flight,
                    leg.phase
                );
            }
            let Some(leg) = leg else { continue };
            if track.appears_ms() > t {
                continue;
            }
            // M4: one aircraft per stand, spot and line place.
            if let Some(slot) = leg.slot
                && let Some(other) = slots.insert(slot, track.id)
            {
                panic!("M4: {slot:?} held by {other} and {}", track.id);
            }
            self.check_surface(track, leg, t);
        }
    }

    /// M5: an aircraft is on a runway's surface only rolling out, taking
    /// off, landing or lined up, on the runway the airport named, or
    /// taxiing across one.
    fn check_surface(&self, track: &Track, leg: &Leg, t: Ms) {
        let (p, _) = track.at(t);
        if p.2 != 0 {
            return;
        }
        let moving = !matches!(leg.motion, Motion::Still { .. });
        let named = |r: usize| {
            track.used_runway(&self.scene) == Some(r)
                || track.end.is_some_and(|e| self.scene.ends[e].runway == r)
        };
        let on_named = self.scene.runways_under(flat(p)).any(named);
        for r in self.scene.runways_under(flat(p)) {
            let own = named(r);
            let allowed = match leg.phase {
                Phase::Rollout | Phase::Approach | Phase::TakeOffRoll | Phase::Climb => on_named,
                Phase::HoldingShort => own && (moving || track.line_place == Some(0)),
                Phase::TaxiIn | Phase::TaxiOut | Phase::WaitingForGate => moving,
                _ => false,
            };
            assert!(
                allowed,
                "M5: {} {:?} on runway {} at {p:?}",
                track.flight, leg.phase, self.scene.runways[r].name
            );
        }
    }
}

/// A take-off along `points` from `at` until `vacated`.
fn roll_along(points: Vec<Point3>, profile: Profile, at: Ms, vacated: Ms) -> Leg {
    assert!(points.len() >= 2, "roll_along: nowhere to go");
    Leg::new(
        Phase::TakeOffRoll,
        at,
        Some(vacated),
        Motion::path(dedup(points), profile, false),
    )
}

/// Where a plane at `from`, cleared to take off from `end` but too far
/// down its line to reach the threshold in time, joins the runway, which
/// is `length` long, and where it then lifts off: `roll` along it, or
/// further if it joins beyond that.
fn joining(from: Point, end: &EndGeom, roll: i64, length: i64) -> (Point, Point) {
    let heading = u32::from(end.heading_dd);
    let furthest = (length - LEAST_ROLL_DM).max(0);
    let along = (0..=furthest / JOIN_STEP_DM)
        .map(|k| k * JOIN_STEP_DM)
        .min_by_key(|&k| distance(from, step(end.threshold, heading, k)))
        .unwrap_or(0);
    let off = roll.max(along + LEAST_ROLL_DM).min(length);
    assert!(off > along, "joining: {} takes off backwards", end.name);
    (
        step(end.threshold, heading, along),
        step(end.threshold, heading, off),
    )
}

/// `leg` as a blend's starting plan at `at`: its own finished blend is
/// dropped.
fn strip(mut leg: Leg, at: Ms) -> Leg {
    if leg.blend.as_ref().is_some_and(|b| b.until_ms <= at) {
        leg.blend = None;
    }
    leg.end_ms = None;
    leg
}

fn dedup(points: Vec<Point3>) -> Vec<Point3> {
    let mut out: Vec<Point3> = Vec::with_capacity(points.len());
    for p in points {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    assert!(!out.is_empty(), "dedup: no points");
    out
}

/// When an output happened, for ordering; `None` for an inspection, whose
/// time may lie ahead.
#[must_use]
pub fn output_time(output: &Output) -> Option<Ms> {
    Some(match output {
        Output::RunwayInspection { .. } => return None,
        Output::Accepted { at_ms, .. }
        | Output::Rejected { at_ms, .. }
        | Output::Landed { at_ms, .. }
        | Output::Departed { at_ms, .. }
        | Output::Diverted { at_ms, .. }
        | Output::ApproachStarted { at_ms, .. }
        | Output::WentAround { at_ms, .. }
        | Output::EmergencyDeclared { at_ms, .. }
        | Output::RunwayClosed { at_ms, .. }
        | Output::RunwayOpened { at_ms, .. }
        | Output::ActiveRunways { at_ms, .. }
        | Output::WindChanged { at_ms, .. }
        | Output::ConditionsChanged { at_ms, .. }
        | Output::GroundStopStarted { at_ms, .. }
        | Output::GroundStopLifted { at_ms, .. }
        | Output::GateAssigned { at_ms, .. }
        | Output::Parked { at_ms, .. }
        | Output::WaitingForGate { at_ms, .. }
        | Output::LeftGate { at_ms, .. }
        | Output::PushedBack { at_ms, .. }
        | Output::Rerouted { at_ms, .. }
        | Output::Cancelled { at_ms, .. }
        | Output::RunwayModeChanged { at_ms, .. }
        | Output::GatesChanged { at_ms, .. } => *at_ms,
    })
}
