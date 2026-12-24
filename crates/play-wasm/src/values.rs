//! The objects the session returns to JS, copied from `play`'s own types.
//! Points are split into `x` and `y` fields, counts saturate at `u32::MAX`
//! so that only the seed is a `bigint`, and field names are camelCase.

use wasm_bindgen::prelude::wasm_bindgen;

use crate::{
    AreaKind, BuildingKind, DisruptionKind, Emergency, EventKind, GroundKind, LineKind, Preset,
    Reason, RunwayMode, Severity, Shape, StopScope, Surface, Visibility, WakeClass,
};

/// A count as a `u32`, saturating.
fn count(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A change to what is known about one aircraft.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterEntry {
    /// The aircraft's identifier, which stays with it.
    pub id: u32,
    /// The flight it is now.
    pub flight: String,
    /// ICAO type designator.
    pub aircraft: String,
    /// Wake class.
    pub wake: WakeClass,
    /// Whether it is an arrival.
    pub arriving: bool,
    /// The emergency it has declared, if any.
    pub emergency: Option<Emergency>,
    /// What its label says while it has an emergency; otherwise empty.
    pub notice: String,
    /// The model it is drawn with.
    pub shape: Shape,
    /// Its tail colour.
    pub livery: u8,
    /// Whether it has left the scene.
    pub removed: bool,
}

impl From<play::motion::RosterEntry> for RosterEntry {
    fn from(e: play::motion::RosterEntry) -> Self {
        Self {
            id: e.id,
            flight: e.flight,
            aircraft: e.aircraft.to_owned(),
            wake: e.wake.into(),
            arriving: e.arriving,
            emergency: e.emergency.map(Emergency::from),
            notice: e.notice,
            shape: e.shape.into(),
            livery: e.livery,
            removed: e.removed,
        }
    }
}

/// What the card of one aircraft says.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// The flight it is now.
    pub flight: String,
    /// Its type in words.
    pub aircraft: String,
    /// What it is doing, in words.
    pub doing: String,
    /// How late it is, in words.
    pub delay: String,
    /// Its gate or runway, in words; empty while it has neither.
    pub place: String,
    /// The flight it leaves as and when, in words; empty if there is none.
    pub onward: String,
    /// Whether it can declare an emergency, or a worse one.
    #[wasm_bindgen(js_name = canDeclare)]
    pub can_declare: bool,
    /// Whether it can declare the lesser emergency, a pan-pan.
    #[wasm_bindgen(js_name = canPanPan)]
    pub can_pan_pan: bool,
}

impl From<play::card::Card> for Card {
    fn from(c: play::card::Card) -> Self {
        Self {
            flight: c.flight,
            aircraft: c.aircraft,
            doing: c.doing,
            delay: c.delay,
            place: c.place,
            onward: c.onward,
            can_declare: c.can_declare,
            can_pan_pan: c.can_pan_pan,
        }
    }
}

/// One line of the event log.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventLine {
    /// Sim seconds when it happened.
    #[wasm_bindgen(js_name = atS)]
    pub at_s: u32,
    /// What it is about.
    pub kind: EventKind,
    /// How much it matters.
    pub severity: Severity,
    /// The flight it concerns, if one.
    pub flight: Option<String>,
    /// The runway it concerns, if one.
    pub runway: Option<String>,
    /// What happened, in words.
    pub text: String,
}

impl From<play::events::EventLine> for EventLine {
    fn from(e: play::events::EventLine) -> Self {
        Self {
            at_s: e.at_s,
            kind: e.kind.into(),
            severity: e.severity.into(),
            flight: e.flight,
            runway: e.runway,
            text: e.text,
        }
    }
}

/// What became of a user command.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandResult {
    /// Whether it was carried out.
    pub accepted: bool,
    /// Why not, if it was refused; otherwise empty.
    pub message: String,
}

impl From<play::session::CommandResult> for CommandResult {
    fn from(r: play::session::CommandResult) -> Self {
        Self {
            accepted: r.accepted,
            message: r.message,
        }
    }
}

/// The airport at a glance.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    /// Arrivals waiting to start their approach.
    #[wasm_bindgen(js_name = waitingToLand)]
    pub waiting_to_land: u32,
    /// Arrivals on final approach.
    #[wasm_bindgen(js_name = onApproach)]
    pub on_approach: u32,
    /// Departures waiting to take off.
    #[wasm_bindgen(js_name = holdingShort)]
    pub holding_short: u32,
    /// Planes at or taxiing to a gate.
    #[wasm_bindgen(js_name = atGates)]
    pub at_gates: u32,
    /// Planes clear of the runway waiting for a gate.
    #[wasm_bindgen(js_name = waitingForGate)]
    pub waiting_for_gate: u32,
    /// Flights landed so far.
    pub landed: u32,
    /// Flights departed so far.
    pub departed: u32,
    /// Flights diverted so far.
    pub diverted: u32,
    /// Onward flights cancelled so far.
    pub cancelled: u32,
    /// Average delay over the last hour, in whole seconds.
    #[wasm_bindgen(js_name = averageDelayS)]
    pub average_delay_s: u32,
    /// Landings and take-offs in the last hour.
    #[wasm_bindgen(js_name = movementsLastHour)]
    pub movements_last_hour: u32,
}

impl From<play::stats::Stats> for Stats {
    fn from(s: play::stats::Stats) -> Self {
        Self {
            waiting_to_land: s.waiting_to_land,
            on_approach: s.on_approach,
            holding_short: s.holding_short,
            at_gates: s.at_gates,
            waiting_for_gate: s.waiting_for_gate,
            landed: count(s.landed),
            departed: count(s.departed),
            diverted: count(s.diverted),
            cancelled: count(s.cancelled),
            average_delay_s: s.average_delay_s,
            movements_last_hour: s.movements_last_hour,
        }
    }
}

/// The recovery chart: columns sampled every 5 sim minutes, the last 24
/// hours.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    /// Sim seconds of each sample.
    #[wasm_bindgen(js_name = timeS)]
    pub time_s: Vec<u32>,
    /// Average delay over the hour before, in seconds.
    #[wasm_bindgen(js_name = averageDelayS)]
    pub average_delay_s: Vec<u32>,
    /// Flights waiting in the queue.
    pub waiting: Vec<u32>,
    /// Movements over the hour before.
    pub movements: Vec<u32>,
    /// Diversions over the hour before.
    pub diversions: Vec<u32>,
}

impl From<play::stats::History> for History {
    fn from(h: play::stats::History) -> Self {
        Self {
            time_s: h.time_s,
            average_delay_s: h.average_delay_s,
            waiting: h.waiting,
            movements: h.movements,
            diversions: h.diversions,
        }
    }
}

/// One disruption of the airport.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disruption {
    /// Its place in the order the session's disruptions began, from 1.
    pub number: u32,
    /// What it is.
    pub kind: DisruptionKind,
    /// Sim seconds when it began.
    #[wasm_bindgen(js_name = atS)]
    pub at_s: u32,
    /// Sim seconds when it ended; nothing while it lasts.
    #[wasm_bindgen(js_name = endedS)]
    pub ended_s: Option<u32>,
    /// What it is, in words.
    pub text: String,
    /// How long it lasted or will last, in words; empty for a moment.
    pub detail: String,
}

impl From<play::disruptions::Disruption> for Disruption {
    fn from(d: play::disruptions::Disruption) -> Self {
        Self {
            number: d.number,
            kind: d.kind.into(),
            at_s: d.at_s,
            ended_s: d.ended_s,
            text: d.text,
            detail: d.detail,
        }
    }
}

/// One runway as drawn.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunwayLayout {
    /// The runway's name, such as "09L/27R".
    pub name: String,
    /// The name of its low end.
    pub low: String,
    /// The name of its high end.
    pub high: String,
    /// The low end's threshold, decimetres east.
    #[wasm_bindgen(js_name = lowX)]
    pub low_x: i32,
    /// The low end's threshold, decimetres north.
    #[wasm_bindgen(js_name = lowY)]
    pub low_y: i32,
    /// The high end's threshold, decimetres east.
    #[wasm_bindgen(js_name = highX)]
    pub high_x: i32,
    /// The high end's threshold, decimetres north.
    #[wasm_bindgen(js_name = highY)]
    pub high_y: i32,
    /// Width in decimetres.
    #[wasm_bindgen(js_name = widthDm)]
    pub width_dm: i32,
    /// How far in from the low end planes may first touch down, in decimetres.
    #[wasm_bindgen(js_name = lowDisplacedDm)]
    pub low_displaced_dm: i32,
    /// How far in from the high end they may.
    #[wasm_bindgen(js_name = highDisplacedDm)]
    pub high_displaced_dm: i32,
}

/// A stand: where a plane parks.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StandLayout {
    /// Decimetres east.
    pub x: i32,
    /// Decimetres north.
    pub y: i32,
    /// The parked heading, tenths of a degree.
    pub heading: u16,
}

impl From<play::view::StandLayout> for StandLayout {
    fn from(s: play::view::StandLayout) -> Self {
        Self {
            x: s.point.0,
            y: s.point.1,
            heading: s.heading_dd,
        }
    }
}

/// A terminal and its gate stands, gate 1 first.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalLayout {
    /// The terminal's name.
    pub name: String,
    /// Decimetres east.
    pub x: i32,
    /// Decimetres north.
    pub y: i32,
    /// Its gate stands.
    pub stands: Vec<StandLayout>,
}

/// `points` one after another, x then y.
fn flat(points: &[(i32, i32)]) -> Vec<i32> {
    points.iter().flat_map(|&(x, y)| [x, y]).collect()
}

/// Every shape of `shapes` one after another, and where each starts, counted
/// in points, with one more entry for the end.
fn joined(shapes: &[Vec<(i32, i32)>]) -> (Vec<i32>, Vec<u32>) {
    let mut offsets = vec![0];
    let mut points = 0;
    for shape in shapes {
        points += u32::try_from(shape.len()).expect("few points");
        offsets.push(points);
    }
    (
        shapes.iter().flat_map(|shape| flat(shape)).collect(),
        offsets,
    )
}

/// A building, as a block on the ground.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildingLayout {
    /// What it is.
    pub kind: BuildingKind,
    /// The corners of the ground it covers, anticlockwise, flat: x then y.
    pub corners: Vec<i32>,
    /// Its height in decimetres.
    #[wasm_bindgen(js_name = heightDm)]
    pub height_dm: i32,
}

/// A real airport to choose.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirportCard {
    /// The airport.
    pub preset: Preset,
    /// Its three-letter code.
    pub code: String,
    /// What people call it.
    pub name: String,
    /// Where it is.
    pub place: String,
    /// How many flights a day it has, such as "About 1,300 flights a day".
    pub flights: String,
    /// Its flights as a percentage of the busiest airport's.
    #[wasm_bindgen(js_name = sharePercent)]
    pub share_percent: u8,
    /// How many runways it has, such as "2 runways".
    pub runways: String,
    /// One line on what makes it different.
    pub note: String,
}

impl From<play::catalogue::AirportCard> for AirportCard {
    fn from(c: play::catalogue::AirportCard) -> Self {
        Self {
            preset: c.preset.into(),
            code: c.code,
            name: c.name,
            place: c.place,
            flights: c.flights,
            share_percent: c.share_percent,
            runways: c.runways,
            note: c.note,
        }
    }
}

/// A patch of ground round an airport.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchLayout {
    /// What is on it.
    pub kind: AreaKind,
    /// Its corners in order, flat: x then y.
    pub corners: Vec<i32>,
}

/// A road, railway or river.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineLayout {
    /// Which it is.
    pub kind: LineKind,
    /// Where it runs, flat: x then y.
    pub points: Vec<i32>,
}

/// The name of a place round an airport.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameLayout {
    /// What to write.
    pub text: String,
    /// Where to write it, decimetres east.
    pub x: i32,
    /// Where to write it, decimetres north.
    pub y: i32,
    /// The true bearing of the place in degrees, if it is too far to see.
    #[wasm_bindgen(js_name = bearingDeg)]
    pub bearing_deg: Option<u16>,
}

/// What is round a real airport.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurroundingsLayout {
    /// What covers the ground where nothing else does.
    pub ground: GroundKind,
    /// The corners of the airport's own ground, flat: x then y.
    pub fence: Vec<i32>,
    /// Patches of ground, in the order to draw them.
    pub patches: Vec<PatchLayout>,
    /// Lines over them, in the order to draw them.
    pub lines: Vec<LineLayout>,
    /// Names of places.
    pub names: Vec<NameLayout>,
}

impl From<play::surroundings::SurroundingsLayout> for SurroundingsLayout {
    fn from(s: play::surroundings::SurroundingsLayout) -> Self {
        Self {
            ground: s.ground.into(),
            fence: flat(&s.fence),
            patches: s
                .patches
                .into_iter()
                .map(|p| PatchLayout {
                    kind: p.kind.into(),
                    corners: flat(&p.corners),
                })
                .collect(),
            lines: s
                .lines
                .into_iter()
                .map(|l| LineLayout {
                    kind: l.kind.into(),
                    points: flat(&l.points),
                })
                .collect(),
            names: s
                .names
                .into_iter()
                .map(|n| NameLayout {
                    text: n.text,
                    x: n.point.0,
                    y: n.point.1,
                    bearing_deg: n.bearing_deg,
                })
                .collect(),
        }
    }
}

/// The fixed layout of the scene.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The runways.
    pub runways: Vec<RunwayLayout>,
    /// The terminals.
    pub terminals: Vec<TerminalLayout>,
    /// Stands for departures with no arriving aircraft.
    #[wasm_bindgen(js_name = remoteStands)]
    pub remote_stands: Vec<StandLayout>,
    /// Every taxi line's points, flat: x then y.
    #[wasm_bindgen(js_name = taxiPoints)]
    pub taxi_points: Vec<i32>,
    /// Where each taxi line starts in `taxiPoints`, counted in points, and
    /// one past the last.
    #[wasm_bindgen(js_name = taxiOffsets)]
    pub taxi_offsets: Vec<u32>,
    /// The buildings, if the airport has any.
    pub buildings: Vec<BuildingLayout>,
    /// The corners of the paved aprons, if the airport has any, each
    /// anticlockwise, one after another, flat: x then y.
    #[wasm_bindgen(js_name = apronPoints)]
    pub apron_points: Vec<i32>,
    /// Where each apron starts in `apronPoints`, counted in points, and one
    /// past the last.
    #[wasm_bindgen(js_name = apronOffsets)]
    pub apron_offsets: Vec<u32>,
    /// How wide the taxiways are, in decimetres.
    #[wasm_bindgen(js_name = taxiwayWidthDm)]
    pub taxiway_width_dm: i32,
    /// The bearing the picture is turned to, in degrees.
    #[wasm_bindgen(js_name = viewDeg)]
    pub view_deg: u16,
    /// How large planes are drawn, as a percentage.
    #[wasm_bindgen(js_name = planePercent)]
    pub plane_percent: u16,
    /// What is round a real airport; an invented one stands on grass.
    pub surroundings: Option<SurroundingsLayout>,
    /// The centre of the ring planes wait on, decimetres east.
    #[wasm_bindgen(js_name = ringX)]
    pub ring_x: i32,
    /// The centre of the ring, decimetres north.
    #[wasm_bindgen(js_name = ringY)]
    pub ring_y: i32,
    /// The radius of the ring.
    #[wasm_bindgen(js_name = ringRadius)]
    pub ring_radius: i32,
    /// The scene's west edge.
    #[wasm_bindgen(js_name = minX)]
    pub min_x: i32,
    /// The scene's south edge.
    #[wasm_bindgen(js_name = minY)]
    pub min_y: i32,
    /// The scene's east edge.
    #[wasm_bindgen(js_name = maxX)]
    pub max_x: i32,
    /// The scene's north edge.
    #[wasm_bindgen(js_name = maxY)]
    pub max_y: i32,
    /// The ground's west edge, with a margin.
    #[wasm_bindgen(js_name = groundMinX)]
    pub ground_min_x: i32,
    /// The ground's south edge, with a margin.
    #[wasm_bindgen(js_name = groundMinY)]
    pub ground_min_y: i32,
    /// The ground's east edge, with a margin.
    #[wasm_bindgen(js_name = groundMaxX)]
    pub ground_max_x: i32,
    /// The ground's north edge, with a margin.
    #[wasm_bindgen(js_name = groundMaxY)]
    pub ground_max_y: i32,
}

impl From<play::view::Layout> for Layout {
    fn from(l: play::view::Layout) -> Self {
        let (min_x, min_y, max_x, max_y) = l.bounds;
        let (ground_min_x, ground_min_y, ground_max_x, ground_max_y) = l.airfield_bounds;
        let (apron_points, apron_offsets) = joined(&l.aprons);
        Self {
            runways: l
                .runways
                .into_iter()
                .map(|r| RunwayLayout {
                    name: r.name,
                    low: r.low,
                    high: r.high,
                    low_x: r.low_threshold.0,
                    low_y: r.low_threshold.1,
                    high_x: r.high_threshold.0,
                    high_y: r.high_threshold.1,
                    width_dm: r.width_dm,
                    low_displaced_dm: r.low_displaced_dm,
                    high_displaced_dm: r.high_displaced_dm,
                })
                .collect(),
            terminals: l
                .terminals
                .into_iter()
                .map(|t| TerminalLayout {
                    name: t.name,
                    x: t.point.0,
                    y: t.point.1,
                    stands: t.stands.into_iter().map(StandLayout::from).collect(),
                })
                .collect(),
            remote_stands: l.remote_stands.into_iter().map(StandLayout::from).collect(),
            taxi_points: l.taxi_points,
            taxi_offsets: l.taxi_offsets,
            buildings: l
                .buildings
                .into_iter()
                .map(|b| BuildingLayout {
                    kind: b.kind.into(),
                    corners: flat(&b.corners),
                    height_dm: b.height_dm,
                })
                .collect(),
            apron_points,
            apron_offsets,
            taxiway_width_dm: l.taxiway_width_dm,
            view_deg: l.view_deg,
            plane_percent: l.plane_percent,
            surroundings: l.surroundings.map(SurroundingsLayout::from),
            ring_x: l.ring.centre.0,
            ring_y: l.ring.centre.1,
            ring_radius: l.ring.radius,
            min_x,
            min_y,
            max_x,
            max_y,
            ground_min_x,
            ground_min_y,
            ground_max_x,
            ground_max_y,
        }
    }
}

/// One runway's state.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunwayState {
    /// The runway's name.
    pub name: String,
    /// The end in use, if it is open.
    #[wasm_bindgen(js_name = activeEnd)]
    pub active_end: Option<String>,
    /// What it is used for.
    pub mode: RunwayMode,
    /// Sim seconds when its closure ends, if it is closed.
    #[wasm_bindgen(js_name = closedUntilS)]
    pub closed_until_s: Option<u32>,
    /// Sim seconds when its inspection ends, if one is under way.
    #[wasm_bindgen(js_name = inspectionUntilS)]
    pub inspection_until_s: Option<u32>,
    /// Arrivals on final approach to it.
    pub approaches: u32,
    /// What a list of runways calls it: its name, and that it is on standby
    /// if it is.
    pub label: String,
    /// What its label on the ground says while nothing can use it; otherwise
    /// empty.
    pub notice: String,
    /// Whether the user closed it, and so can reopen it early.
    #[wasm_bindgen(js_name = canReopen)]
    pub can_reopen: bool,
}

/// One terminal's gates.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatesState {
    /// The terminal's name.
    pub name: String,
    /// Gates 1 to this are open.
    pub open: u16,
    /// The gates taken, by number.
    pub occupied: Vec<u16>,
}

/// A ground stop in force.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopState {
    /// Who started it.
    pub reason: Reason,
    /// What it holds.
    pub scope: StopScope,
}

/// The changing state of the airfield.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Airfield {
    /// The runways, in layout order.
    pub runways: Vec<RunwayState>,
    /// The terminals' gates, in layout order.
    pub gates: Vec<GatesState>,
    /// Where the wind blows from, degrees true.
    #[wasm_bindgen(js_name = windDirectionDeg)]
    pub wind_direction_deg: u16,
    /// Wind speed in knots.
    #[wasm_bindgen(js_name = windSpeedKt)]
    pub wind_speed_kt: u16,
    /// Gusts in knots, if any.
    #[wasm_bindgen(js_name = gustKt)]
    pub gust_kt: Option<u16>,
    /// How far pilots can see.
    pub visibility: Visibility,
    /// The runways' surface.
    pub surface: Surface,
    /// Ground stops in force.
    #[wasm_bindgen(js_name = groundStops)]
    pub ground_stops: Vec<StopState>,
    /// The most important thing happening now, in words.
    pub headline: String,
    /// The runway ends in use, in words.
    #[wasm_bindgen(js_name = runwayUse)]
    pub runway_use: String,
    /// Sim seconds when the storm ends, if there is one.
    #[wasm_bindgen(js_name = stormUntilS)]
    pub storm_until_s: Option<u32>,
    /// Sim seconds when the fog is due to clear, if it is.
    #[wasm_bindgen(js_name = fogUntilS)]
    pub fog_until_s: Option<u32>,
}

impl From<play::view::Airfield> for Airfield {
    fn from(a: play::view::Airfield) -> Self {
        Self {
            runways: a
                .runways
                .into_iter()
                .map(|r| RunwayState {
                    name: r.name,
                    active_end: r.active_end,
                    mode: r.mode.into(),
                    closed_until_s: r.closed_until_s,
                    inspection_until_s: r.inspection_until_s,
                    approaches: r.approaches,
                    label: r.label,
                    notice: r.notice,
                    can_reopen: r.can_reopen,
                })
                .collect(),
            gates: a
                .gates
                .into_iter()
                .map(|g| GatesState {
                    name: g.name,
                    open: g.open,
                    occupied: g.occupied,
                })
                .collect(),
            wind_direction_deg: a.wind_direction_deg,
            wind_speed_kt: a.wind_speed_kt,
            gust_kt: a.gust_kt,
            visibility: a.visibility.into(),
            surface: a.surface.into(),
            ground_stops: a
                .ground_stops
                .into_iter()
                .map(|s| StopState {
                    reason: s.reason.into(),
                    scope: s.scope.into(),
                })
                .collect(),
            headline: a.headline,
            runway_use: a.runway_use,
            storm_until_s: a.storm_until_s,
            fog_until_s: a.fog_until_s,
        }
    }
}
