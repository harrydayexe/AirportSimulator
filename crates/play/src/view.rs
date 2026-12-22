//! What the browser draws, worked out here: the fixed layout of the scene
//! and the changing state of the airfield.

use airport::command::{Reason, RunwayMode, StopScope, Surface, Visibility};
use airport::{Ms, Snapshot};
use serde::{Deserialize, Serialize};

use crate::events::seconds;
use crate::scene::{Bounds, BuildingKind, Scene};

/// A point in decimetres east and north of the origin.
fn xy(p: (i64, i64)) -> (i32, i32) {
    let x = i32::try_from(p.0).expect("scene points fit an i32");
    let y = i32::try_from(p.1).expect("scene points fit an i32");
    (x, y)
}

/// The west, south, east and north edges of `b`.
fn edges(b: &Bounds) -> (i32, i32, i32, i32) {
    let (west, south) = xy((b.min_x, b.min_y));
    let (east, north) = xy((b.max_x, b.max_y));
    assert!(west < east && south < north, "layout: an empty area {b:?}");
    (west, south, east, north)
}

/// One runway as drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunwayLayout {
    /// The full name, e.g. `09L/27R`.
    pub name: String,
    /// The low end's name.
    pub low: String,
    /// The high end's name.
    pub high: String,
    /// The low end's threshold.
    pub low_threshold: (i32, i32),
    /// The high end's threshold.
    pub high_threshold: (i32, i32),
    /// Width in decimetres.
    pub width_dm: i32,
}

/// One gate stand as drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandLayout {
    /// Where the aircraft stands.
    pub point: (i32, i32),
    /// The way it faces, in tenths of a degree.
    pub heading_dd: u16,
}

/// One terminal as drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalLayout {
    /// The terminal's name.
    pub name: String,
    /// Where its pier starts.
    pub point: (i32, i32),
    /// Its gate stands, gate 1 first.
    pub stands: Vec<StandLayout>,
}

/// One holding fix as drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixLayout {
    /// The runway end it serves.
    pub end: String,
    /// The fix.
    pub point: (i32, i32),
    /// The centre of the hold's orbit.
    pub hold_centre: (i32, i32),
}

/// One building as drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingLayout {
    /// What it is.
    pub kind: BuildingKind,
    /// Its west, south, east and north walls.
    pub footprint: (i32, i32, i32, i32),
    /// Its height in decimetres.
    pub height_dm: i32,
}

/// Everything fixed about the scene.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// Every runway.
    pub runways: Vec<RunwayLayout>,
    /// Every terminal.
    pub terminals: Vec<TerminalLayout>,
    /// Remote stands near terminal 1.
    pub remote_stands: Vec<StandLayout>,
    /// Taxi lines as flat `x, y` pairs, one after another.
    pub taxi_points: Vec<i32>,
    /// Where each taxi line starts in `taxi_points`, counting pairs, with
    /// one more entry for the end.
    pub taxi_offsets: Vec<u32>,
    /// One holding fix per runway end.
    pub fixes: Vec<FixLayout>,
    /// Every building; none where the scene has only taxi lines.
    pub buildings: Vec<BuildingLayout>,
    /// Paved areas, each by its west, south, east and north edges.
    pub aprons: Vec<(i32, i32, i32, i32)>,
    /// Westmost, southmost, eastmost and northmost edges.
    pub bounds: (i32, i32, i32, i32),
    /// The ground alone, with a margin: runways, taxi lines and stands, as
    /// `bounds` writes them. For a view that shows taxiing aircraft.
    pub airfield_bounds: (i32, i32, i32, i32),
}

impl Layout {
    /// The layout of `scene`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn of(scene: &Scene) -> Self {
        let stand = |s: &crate::scene::Stand| StandLayout {
            point: xy(s.point),
            heading_dd: s.heading_dd,
        };
        let mut taxi_points = Vec::new();
        let mut taxi_offsets = vec![0];
        for line in scene.taxi_lines() {
            for p in line {
                let (x, y) = xy(p);
                taxi_points.push(x);
                taxi_points.push(y);
            }
            taxi_offsets.push(u32::try_from(taxi_points.len() / 2).expect("few points"));
        }
        let (min_x, min_y, max_x, max_y) = edges(&scene.bounds);
        let layout = Self {
            runways: scene
                .runways
                .iter()
                .map(|r| RunwayLayout {
                    name: r.name.clone(),
                    low: r.low.clone(),
                    high: r.high.clone(),
                    low_threshold: xy(r.low_threshold),
                    high_threshold: xy(r.high_threshold),
                    width_dm: i32::try_from(r.width_dm).expect("a runway's width"),
                })
                .collect(),
            terminals: scene
                .terminals
                .iter()
                .map(|t| TerminalLayout {
                    name: t.name.clone(),
                    point: xy(t.point),
                    stands: t.stands.iter().map(stand).collect(),
                })
                .collect(),
            remote_stands: scene.remote_stands.iter().map(stand).collect(),
            taxi_points,
            taxi_offsets,
            fixes: scene
                .ends
                .iter()
                .map(|e| FixLayout {
                    end: e.name.clone(),
                    point: xy(e.fix),
                    hold_centre: xy(e.hold_centre),
                })
                .collect(),
            buildings: scene
                .buildings
                .iter()
                .map(|b| BuildingLayout {
                    kind: b.kind,
                    footprint: edges(&b.footprint),
                    height_dm: i32::try_from(b.height_dm).expect("a building's height"),
                })
                .collect(),
            aprons: scene.aprons.iter().map(edges).collect(),
            bounds: (min_x, min_y, max_x, max_y),
            airfield_bounds: (0, 0, 0, 0),
        };
        let layout = Self {
            airfield_bounds: ground_bounds(&layout),
            ..layout
        };
        assert_eq!(
            layout.taxi_offsets.last().map(|&n| n as usize * 2),
            Some(layout.taxi_points.len()),
            "layout: taxi offsets do not cover the points"
        );
        assert!(min_x < max_x && min_y < max_y, "layout: empty bounds");
        let (a, b, c, d) = layout.airfield_bounds;
        assert!(
            min_x <= a && a < c && c <= max_x && min_y <= b && b < d && d <= max_y,
            "layout: the airfield {:?} is not inside the scene",
            layout.airfield_bounds
        );
        layout
    }
}

/// How far the airfield view reaches past the outermost ground point, in
/// decimetres: 300 m.
const AIRFIELD_MARGIN_DM: i32 = 3_000;

/// The box around every runway threshold, taxi point and stand of
/// `layout`, widened by [`AIRFIELD_MARGIN_DM`] and kept inside its bounds.
fn ground_bounds(layout: &Layout) -> (i32, i32, i32, i32) {
    let stands = layout
        .terminals
        .iter()
        .flat_map(|t| t.stands.iter())
        .chain(&layout.remote_stands)
        .map(|s| s.point);
    let thresholds = layout
        .runways
        .iter()
        .flat_map(|r| [r.low_threshold, r.high_threshold]);
    let taxi = layout.taxi_points.chunks_exact(2).map(|p| (p[0], p[1]));
    let mut points = stands.chain(thresholds).chain(taxi);
    let first = points.next().expect("a layout has runways");
    let (min_x, min_y, max_x, max_y) = points.fold(
        (first.0, first.1, first.0, first.1),
        |(a, b, c, d), (x, y)| (a.min(x), b.min(y), c.max(x), d.max(y)),
    );
    let (sx, sy, ex, ey) = layout.bounds;
    let ground = (
        (min_x - AIRFIELD_MARGIN_DM).max(sx),
        (min_y - AIRFIELD_MARGIN_DM).max(sy),
        (max_x + AIRFIELD_MARGIN_DM).min(ex),
        (max_y + AIRFIELD_MARGIN_DM).min(ey),
    );
    assert!(
        ground.0 < ground.2 && ground.1 < ground.3,
        "layout: empty airfield {ground:?}"
    );
    ground
}

/// One runway's state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunwayState {
    /// The full name.
    pub name: String,
    /// The end in use, if any.
    pub active_end: Option<String>,
    /// What it is used for.
    pub mode: RunwayMode,
    /// Sim seconds when its last closure ends, if closed.
    pub closed_until_s: Option<u32>,
    /// Sim seconds when its inspection ends, if one is under way.
    pub inspection_until_s: Option<u32>,
    /// Planes on final approach to it.
    pub approaches: u32,
}

/// One terminal's gates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatesState {
    /// The terminal's name.
    pub name: String,
    /// Gates 1 to this are open.
    pub open: u16,
    /// The gates holding a plane, or one taxiing to them.
    pub occupied: Vec<u16>,
}

/// A ground stop in force.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopState {
    /// Why.
    pub reason: Reason,
    /// Which movements it holds.
    pub scope: StopScope,
}

/// Everything about the airfield that changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Airfield {
    /// Every runway.
    pub runways: Vec<RunwayState>,
    /// Every terminal's gates.
    pub gates: Vec<GatesState>,
    /// Direction the wind blows from, in degrees.
    pub wind_direction_deg: u16,
    /// Wind speed in knots.
    pub wind_speed_kt: u16,
    /// Gusts in knots, if any.
    pub gust_kt: Option<u16>,
    /// How far pilots can see.
    pub visibility: Visibility,
    /// Whether the runways are wet.
    pub surface: Surface,
    /// Ground stops in force.
    pub ground_stops: Vec<StopState>,
}

impl Airfield {
    /// The airfield in `snapshot`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn of(snapshot: &Snapshot) -> Self {
        let now: Ms = snapshot.now_ms;
        let airfield = Self {
            runways: snapshot
                .runways
                .iter()
                .map(|r| RunwayState {
                    name: r.name.clone(),
                    active_end: r.active_end.clone(),
                    mode: r.mode,
                    closed_until_s: (!r.closures.is_empty())
                        .then(|| r.reopens_ms.map(seconds))
                        .flatten(),
                    inspection_until_s: r.inspection_until_ms.filter(|&t| t > now).map(seconds),
                    approaches: u32::try_from(r.approaches.len()).unwrap_or(u32::MAX),
                })
                .collect(),
            gates: snapshot.ground.as_ref().map_or_else(Vec::new, |g| {
                g.terminals
                    .iter()
                    .map(|t| GatesState {
                        name: t.name.clone(),
                        open: t.open,
                        occupied: t.gates.iter().map(|g| g.gate).collect(),
                    })
                    .collect()
            }),
            wind_direction_deg: snapshot.wind.direction_deg,
            wind_speed_kt: snapshot.wind.speed_kt,
            gust_kt: snapshot.wind.gust_kt,
            visibility: snapshot.visibility,
            surface: snapshot.surface,
            ground_stops: snapshot
                .ground_stops
                .iter()
                .map(|s| StopState {
                    reason: s.reason,
                    scope: s.scope,
                })
                .collect(),
        };
        assert_eq!(
            airfield.runways.len(),
            snapshot.runways.len(),
            "airfield: runways"
        );
        airfield
    }
}
