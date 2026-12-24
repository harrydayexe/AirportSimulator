//! Where things are drawn, worked out once from the configuration, in
//! integer decimetres (see [`crate::geom`]). The engine's points (runway
//! thresholds and centres, terminal points) are kept exactly; everything
//! else (the holding ring, gate stands, remote stands and spots, the lines
//! behind take-off points) is cosmetic.

use airport::config::{AirportConfig, RunwayConfig};
use airport::data::{METRES_PER_NM, aircraft};
use airport::layout;
use serde::{Deserialize, Serialize};

use crate::airports::AirportData;
use crate::field::Field;
use crate::geom::{
    self, DM_PER_M, Point, Point3, distance, from_metres, heading_dd, manhattan, step, turn,
};
use crate::midfield;
use crate::preset::Preset;
use crate::taxi::TaxiGraph;

/// How wide every runway is drawn: 45 m.
pub const RUNWAY_WIDTH_DM: i64 = 450;
/// `tan 3° * 10 000`: the glide path's slope.
pub const GLIDE_E4: i64 = 524;
/// The least radius of the holding ring: 6 km. **Check.**
pub const RING_RADIUS_DM: i64 = 60_000;
/// How far the holding ring passes beyond the furthest threshold, at
/// least: 3.5 km.
pub const RING_CLEARANCE_DM: i64 = 35_000;
/// How long one lap of the holding ring takes. **Check.**
pub const RING_LAP_MS: u64 = 380_000;
/// The height of the lowest level of the holding ring: 1 000 m.
pub const RING_HEIGHT_DM: i64 = 10_000;
/// The height between levels of the holding ring: 300 m.
pub const HOLD_LEVEL_DM: i64 = 3_000;
/// How many levels the holding ring has; more planes than this share them.
pub const HOLD_LEVELS: u32 = 8;
/// The gap between gates along a pier: 80 m. **Check.**
pub const STAND_SPACING_DM: i64 = 800;
/// How far from the pier's centreline a gate stand is: 50 m.
pub const STAND_LATERAL_DM: i64 = 500;
/// How far out from the terminal's point the first gate along the pier is.
pub const PIER_START_DM: i64 = 600;
/// How far a plane is pushed back from its stand: 60 m.
pub const PUSHBACK_DM: i64 = 600;
/// Remote stands near terminal 1, for departures with no arriving aircraft:
/// more than the most departures of their own one hour can bring.
pub const REMOTE_STANDS: usize = 48;
/// How far from the pier's centreline each row of remote stands is.
const REMOTE_ROWS_DM: [i64; 4] = [2_000, -2_000, 3_200, -3_200];
/// How far beside a runway's centreline its first row of remote spots is.
pub const SPOT_LATERAL_DM: i64 = 1_500;
/// The gap between remote spots along a row, and between rows.
pub const SPOT_SPACING_DM: i64 = 700;
/// Remote spots in each row beside a runway.
pub const SPOTS_PER_ROW: usize = 8;
/// How far beside the centreline the line behind a take-off point is.
pub const LINE_LATERAL_DM: i64 = 1_200;
/// The gap between places in the line behind a take-off point: 70 m.
pub const LINE_SPACING_DM: i64 = 700;
/// How far the final approach fix may be from its distance, because
/// headings that are not cardinal round a little.
const FIX_ROUNDING_DM: u64 = 12;
/// Space left around everything drawn, to the scene's edge: 2 km.
pub const SCENE_MARGIN_DM: i64 = 20_000;

/// One runway, as both its ends share it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunwayGeom {
    /// The full name, e.g. `09L/27R`.
    pub name: String,
    /// The lower-numbered end's name.
    pub low: String,
    /// The other end's name.
    pub high: String,
    /// The threshold of the low end.
    pub low_threshold: Point,
    /// The threshold of the high end.
    pub high_threshold: Point,
    /// The centre point.
    pub centre: Point,
    /// The heading of the low end.
    pub heading_dd: u16,
    /// Length between thresholds.
    pub length_dm: i64,
    /// Width of the surface.
    pub width_dm: i64,
    /// The heading pointing across the runway away from the other runways
    /// (or, for a runway alone, from the terminals): where its
    /// remote spots go.
    pub away_dd: u16,
    /// The heading pointing across the runway towards the terminals: where
    /// the lines behind its take-off points go.
    pub terminal_dd: u16,
}

/// One end of a runway: where landings come from and take-offs start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndGeom {
    /// The end's name, e.g. `27R`.
    pub name: String,
    /// The runway's position in the configuration.
    pub runway: usize,
    /// Whether this is the runway's high end.
    pub high: bool,
    /// Where take-offs start: the end of the tarmac.
    pub threshold: Point,
    /// Where landings touch down, further in if that has been moved.
    pub touchdown: Point,
    /// The direction of landings and take-offs.
    pub heading_dd: u16,
    /// The final approach fix.
    pub fix: Point,
    /// Where jets that land here turn off.
    pub jet_exit: Point,
    /// Where every other plane that lands here turns off.
    pub exit: Point,
}

impl EndGeom {
    /// Where a plane of `aircraft_type` that lands here turns off.
    ///
    /// # Panics
    /// If there is no such type.
    #[must_use]
    pub fn exit_for(&self, aircraft_type: u16) -> Point {
        let jet = aircraft(aircraft_type).jet;
        let exit = if jet { self.jet_exit } else { self.exit };
        assert!(
            distance(self.threshold, exit) >= distance(self.threshold, self.exit),
            "exit_for: the jets of {} turn off first",
            self.name
        );
        exit
    }
}

/// The ring round the whole airport that every waiting plane flies,
/// clockwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ring {
    /// The middle of the runways.
    pub centre: Point,
    /// Its radius.
    pub radius: i64,
}

impl Ring {
    /// The ring round `runways`.
    fn round(runways: &[RunwayGeom]) -> Self {
        let count = i64::try_from(runways.len()).expect("few runways");
        assert!(count > 0, "Ring::round: no runways");
        let sum = |of: fn(&RunwayGeom) -> i64| runways.iter().map(of).sum::<i64>();
        let centre = (sum(|r| r.centre.0) / count, sum(|r| r.centre.1) / count);
        let furthest = runways
            .iter()
            .flat_map(|r| [r.low_threshold, r.high_threshold])
            .map(|t| distance(t, centre))
            .max()
            .expect("an airport has runways");
        let radius = RING_RADIUS_DM.max(furthest + RING_CLEARANCE_DM);
        assert!(
            radius > furthest,
            "Ring::round: a threshold outside the ring"
        );
        Self { centre, radius }
    }
}

/// A place where a plane stands still: a gate, a remote stand or a spot
/// where it waits for a gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stand {
    /// Where the plane stands.
    pub point: Point,
    /// Which way its nose points.
    pub heading_dd: u16,
    /// Where it is when pushed back.
    pub pushed: Point,
    /// Where its taxi line is: the point on the pier's centreline beside it
    /// or, on a taxi graph, the lane behind it.
    pub access: Point,
}

/// What a building is, for drawing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildingKind {
    /// A pier with gates along both sides.
    Pier,
    /// The passage joining the piers.
    Link,
    /// The terminal's main hall.
    Hall,
    /// The control tower.
    Tower,
}

/// A solid building.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Building {
    /// What it is.
    pub kind: BuildingKind,
    /// The corners of the ground it covers, anticlockwise.
    pub corners: Vec<Point>,
    /// Its height.
    pub height_dm: i64,
}

/// How planes get about on the ground.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ground {
    /// Straight lines between runways and the terminals' points, and along
    /// each terminal's pier.
    Direct,
    /// Along a taxi graph, between places of its own: [`crate::midfield`].
    Midfield(TaxiGraph),
    /// Along the taxiways of a real airport.
    Real(Box<Field>),
}

/// A terminal and its pier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalGeom {
    /// The terminal's name.
    pub name: String,
    /// The engine's point for it, where taxi times start and end.
    pub point: Point,
    /// The heading the pier runs along from the point.
    pub pier_dd: u16,
    /// Gate stands, gate 1 first.
    pub stands: Vec<Stand>,
}

/// The rectangle every drawn thing lies in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// Westmost `x`.
    pub min_x: i64,
    /// Southmost `y`.
    pub min_y: i64,
    /// Eastmost `x`.
    pub max_x: i64,
    /// Northmost `y`.
    pub max_y: i64,
}

impl Bounds {
    /// Whether `p` lies inside, edges included.
    #[must_use]
    pub fn contains(&self, p: Point) -> bool {
        (self.min_x..=self.max_x).contains(&p.0) && (self.min_y..=self.max_y).contains(&p.1)
    }

    /// Its corners, anticlockwise.
    ///
    /// # Panics
    /// If nothing is inside.
    #[must_use]
    pub fn corners(&self) -> Vec<Point> {
        assert!(
            self.min_x < self.max_x && self.min_y < self.max_y,
            "corners: nothing inside {self:?}"
        );
        vec![
            (self.min_x, self.min_y),
            (self.max_x, self.min_y),
            (self.max_x, self.max_y),
            (self.min_x, self.max_y),
        ]
    }

    fn centre(&self) -> Point {
        (
            i64::midpoint(self.min_x, self.max_x),
            i64::midpoint(self.min_y, self.max_y),
        )
    }
}

/// Everything about the scene that never changes during a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scene {
    /// Every runway, in configuration order.
    pub runways: Vec<RunwayGeom>,
    /// Every runway end: `2r` is runway `r`'s low end, `2r + 1` its high end.
    pub ends: Vec<EndGeom>,
    /// Where planes wait to land.
    pub ring: Ring,
    /// Every terminal, in configuration order.
    pub terminals: Vec<TerminalGeom>,
    /// Remote stands near terminal 1.
    pub remote_stands: Vec<Stand>,
    /// The rectangle everything lies in.
    pub bounds: Bounds,
    /// Buildings to keep clear of, if this scene has any.
    pub buildings: Vec<Building>,
    /// The corners of each paved area, anticlockwise, if this scene has any.
    pub aprons: Vec<Vec<Point>>,
    ground: Ground,
}

/// How far `toward` lies to the right of a line through `centre` on
/// `heading`, scaled by 10 000; negative to the left.
fn across(heading: u16, centre: Point, toward: Point) -> i128 {
    let probe = step((0, 0), u32::from(turn(heading, 900)), 10_000);
    let to = (toward.0 - centre.0, toward.1 - centre.1);
    let right = i128::from(probe.0) * i128::from(to.0) + i128::from(probe.1) * i128::from(to.1);
    assert!(
        right.abs() <= i128::from(geom::MAX_COORD_DM) * 4 * 10_000,
        "across: {right}"
    );
    right
}

fn away_from(heading: u16, centre: Point, toward: Point) -> u16 {
    let right = turn(heading, 900);
    let away = if across(heading, centre, toward) > 0 {
        turn(heading, -900)
    } else {
        right
    };
    assert!(
        away == turn(heading, 900) || away == turn(heading, -900),
        "away_from: {away} is not across {heading}"
    );
    away
}

fn runway_geom(config: &RunwayConfig, runways: Point, terminals: Point) -> RunwayGeom {
    let (low, high) = layout::thresholds(config).expect("a laid-out airport places every runway");
    let centre = from_metres(
        config
            .centre_m
            .map(|(x, y)| (i64::from(x), i64::from(y)))
            .expect("placed"),
    );
    let heading_dd = u16::try_from(u32::from(config.heading_deg) * 10).expect("below 3 600");
    let geom = RunwayGeom {
        name: config.name(),
        low: config.low.clone(),
        high: config.high.clone(),
        low_threshold: from_metres(low),
        high_threshold: from_metres(high),
        centre,
        heading_dd,
        length_dm: i64::from(config.length_m) * DM_PER_M,
        width_dm: RUNWAY_WIDTH_DM,
        away_dd: if across(heading_dd, centre, runways) == 0 {
            away_from(heading_dd, centre, terminals)
        } else {
            away_from(heading_dd, centre, runways)
        },
        terminal_dd: turn(away_from(heading_dd, centre, terminals), 1_800),
    };
    assert!(
        manhattan(geom.low_threshold, geom.centre) <= geom.length_dm,
        "runway_geom: {} threshold beyond its length",
        geom.name
    );
    assert!(heading_dd < 3_600, "runway_geom: heading {heading_dd}");
    geom
}

fn end_geom(
    config: &RunwayConfig,
    runway: &RunwayGeom,
    r: usize,
    high: bool,
    final_dm: i64,
) -> EndGeom {
    let (threshold, heading_dd, name) = if high {
        (
            runway.high_threshold,
            turn(runway.heading_dd, 1_800),
            runway.high.clone(),
        )
    } else {
        (runway.low_threshold, runway.heading_dd, runway.low.clone())
    };
    let displaced_dm = i64::from(config.touchdown_m(high)) * DM_PER_M;
    let touchdown = step(threshold, u32::from(heading_dd), displaced_dm);
    let fix = step(touchdown, u32::from(turn(heading_dd, 1_800)), final_dm);
    let exit = |jet| {
        let point = layout::exit_point(config, high, jet);
        from_metres(point.expect("a laid-out airport places every runway"))
    };
    let end = EndGeom {
        name,
        runway: r,
        high,
        threshold,
        touchdown,
        heading_dd,
        fix,
        jet_exit: exit(true),
        exit: exit(false),
    };
    assert!(
        distance(end.fix, end.touchdown).abs_diff(final_dm) <= FIX_ROUNDING_DM,
        "end_geom: fix of {} is not on the final",
        end.name
    );
    assert!(
        final_dm == 0 || end.fix != end.touchdown,
        "end_geom: no final"
    );
    end
}

/// The cardinal heading pointing away from the nearest runway centre.
fn pier_heading(point: Point, runways: &[RunwayGeom]) -> u16 {
    let nearest = runways
        .iter()
        .min_by_key(|r| (distance(point, r.centre), r.centre))
        .expect("an airport has runways");
    let v = (point.0 - nearest.centre.0, point.1 - nearest.centre.1);
    let heading = if v.1.abs() >= v.0.abs() {
        if v.1 > 0 { 0 } else { 1_800 }
    } else if v.0 > 0 {
        900
    } else {
        2_700
    };
    assert!(
        heading % 900 == 0,
        "pier_heading: {heading} is not cardinal"
    );
    assert!(
        v == (0, 0)
            || heading_dd((0, 0), v)
                .abs_diff(heading)
                .min(3_600 - heading_dd((0, 0), v).abs_diff(heading))
                <= 450,
        "pier_heading: {heading} does not point away"
    );
    heading
}

fn stand_at(point: Point, pier_dd: u16, along: i64, lateral: i64) -> Stand {
    let side = if lateral >= 0 { 900 } else { -900 };
    let out = turn(pier_dd, side);
    let access = step(point, u32::from(pier_dd), along);
    let at = step(access, u32::from(out), lateral.abs());
    let stand = Stand {
        point: at,
        heading_dd: turn(out, 1_800),
        pushed: step(at, u32::from(out), PUSHBACK_DM),
        access,
    };
    assert_eq!(
        manhattan(stand.access, stand.point),
        lateral.abs(),
        "stand_at: not beside the pier"
    );
    assert_eq!(
        manhattan(stand.point, stand.pushed),
        PUSHBACK_DM,
        "stand_at: pushback"
    );
    stand
}

/// Remote stand `i` near `first`: rows beside its pier, further out each
/// pair of rows.
fn remote_stand_of(first: &TerminalGeom, i: usize) -> Stand {
    let per_row = REMOTE_STANDS / REMOTE_ROWS_DM.len();
    let along = PIER_START_DM + i64::try_from(i % per_row).expect("small") * STAND_SPACING_DM;
    let row = i / per_row;
    let lateral = REMOTE_ROWS_DM.get(row).copied().unwrap_or_else(|| {
        let pair = i64::try_from(row / 2).expect("rows fit an i64");
        let out = REMOTE_ROWS_DM[2] + (pair - 1) * 1_200;
        if row.is_multiple_of(2) { out } else { -out }
    });
    assert!(
        lateral.abs() >= REMOTE_ROWS_DM[0],
        "remote_stand_of: row {row}"
    );
    stand_at(first.point, first.pier_dd, along, lateral)
}

fn terminal_geoms(
    ground: &airport::GroundConfig,
    points: &[Point],
    runways: &[RunwayGeom],
    stand_cap: u16,
) -> Vec<TerminalGeom> {
    assert_eq!(
        ground.terminals.len(),
        points.len(),
        "terminal_geoms: points"
    );
    let terminals: Vec<TerminalGeom> = ground
        .terminals
        .iter()
        .zip(points)
        .map(|(t, &point)| {
            let pier_dd = pier_heading(point, runways);
            let stands = (0..t.gates.max(stand_cap))
                .map(|i| {
                    let along = PIER_START_DM + i64::from(i / 2) * STAND_SPACING_DM;
                    let lateral = if i.is_multiple_of(2) {
                        STAND_LATERAL_DM
                    } else {
                        -STAND_LATERAL_DM
                    };
                    stand_at(point, pier_dd, along, lateral)
                })
                .collect();
            TerminalGeom {
                name: t.name.clone(),
                point,
                pier_dd,
                stands,
            }
        })
        .collect();
    assert!(
        terminals
            .iter()
            .all(|t| t.stands.len() >= usize::from(stand_cap)),
        "terminal_geoms: too few stands"
    );
    terminals
}

impl Scene {
    /// The scene of `preset`. It does not measure how far planes taxi, which
    /// takes much longer than laying out the ground.
    #[must_use]
    pub fn of(preset: Preset) -> Self {
        Self::laid_out(preset, &preset.settings())
    }

    /// The scene of `preset`, whose airport's settings, but for the taxi
    /// table worked out from the scene, are `config`.
    pub(crate) fn laid_out(preset: Preset, config: &AirportConfig) -> Self {
        let scene = Self::direct(config, preset.stand_cap());
        match preset.layout() {
            Some(airport) => scene.into_real(airport),
            None if preset == Preset::MidfieldTerminal => scene.into_midfield(),
            None => scene,
        }
    }

    /// The scene of a laid-out airport with `stand_cap` stands at each
    /// terminal, or its configured gates if more, and straight taxi lines.
    ///
    /// # Panics
    /// If the airport has no ground or an unplaced runway: every preset has
    /// both.
    pub(crate) fn direct(config: &AirportConfig, stand_cap: u16) -> Self {
        let ground = config
            .ground
            .as_ref()
            .expect("Scene::direct: an airport with gates");
        let count = i64::try_from(ground.terminals.len()).expect("few terminals");
        let points: Vec<Point> = ground
            .terminals
            .iter()
            .map(|t| from_metres((i64::from(t.position_m.0), i64::from(t.position_m.1))))
            .collect();
        let centroid = (
            points.iter().map(|p| p.0).sum::<i64>() / count,
            points.iter().map(|p| p.1).sum::<i64>() / count,
        );
        let placed: Vec<Point> = config
            .runways
            .iter()
            .filter_map(|r| r.centre_m)
            .map(|(x, y)| from_metres((i64::from(x), i64::from(y))))
            .collect();
        let many = i64::try_from(placed.len()).expect("few runways").max(1);
        let middle = (
            placed.iter().map(|p| p.0).sum::<i64>() / many,
            placed.iter().map(|p| p.1).sum::<i64>() / many,
        );
        let runways: Vec<RunwayGeom> = config
            .runways
            .iter()
            .map(|r| runway_geom(r, middle, centroid))
            .collect();
        let final_dm = i64::from(config.final_approach_nm)
            * i64::try_from(METRES_PER_NM).expect("small")
            * DM_PER_M;
        let ends: Vec<EndGeom> = runways
            .iter()
            .enumerate()
            .flat_map(|(r, g)| {
                [
                    end_geom(&config.runways[r], g, r, false, final_dm),
                    end_geom(&config.runways[r], g, r, true, final_dm),
                ]
            })
            .collect();
        let terminals = terminal_geoms(ground, &points, &runways, stand_cap);
        let first = &terminals[0];
        let per_row = REMOTE_STANDS / REMOTE_ROWS_DM.len();
        let remote_stands = (0..REMOTE_STANDS)
            .map(|i| {
                let along =
                    PIER_START_DM + i64::try_from(i % per_row).expect("small") * STAND_SPACING_DM;
                stand_at(
                    first.point,
                    first.pier_dd,
                    along,
                    REMOTE_ROWS_DM[i / per_row],
                )
            })
            .collect();
        let mut scene = Self {
            ring: Ring::round(&runways),
            runways,
            ends,
            terminals,
            remote_stands,
            bounds: Bounds {
                min_x: 0,
                min_y: 0,
                max_x: 0,
                max_y: 0,
            },
            buildings: Vec::new(),
            aprons: Vec::new(),
            ground: Ground::Direct,
        };
        scene.bounds = scene.work_out_bounds();
        assert_eq!(
            scene.ends.len(),
            2 * scene.runways.len(),
            "Scene::direct: ends"
        );
        assert!(
            scene
                .terminals
                .iter()
                .all(|t| t.stands.len() >= usize::from(stand_cap)),
            "Scene::direct: a terminal has too few stands"
        );
        scene
    }

    /// The same runways and terminal with the ground of [`crate::midfield`].
    fn into_midfield(mut self) -> Self {
        assert_eq!(self.terminals.len(), 1, "into_midfield: terminals");
        let terminal = &mut self.terminals[0];
        terminal.pier_dd = 0;
        terminal.stands = (1..=midfield::GATES).map(midfield::gate_stand).collect();
        self.remote_stands = (0..REMOTE_STANDS).map(midfield::remote_stand).collect();
        self.buildings = midfield::buildings();
        self.aprons = midfield::aprons();
        let taxi = midfield::taxi_graph();
        assert!(
            self.ends.iter().all(|end| taxi.contains(end.threshold)),
            "into_midfield: a runway end the taxiways do not reach"
        );
        self.ground = Ground::Midfield(taxi);
        self.bounds = self.work_out_bounds();
        self
    }

    /// The same runways with the ground of `airport`.
    pub(crate) fn into_real(mut self, airport: &AirportData<'_>) -> Self {
        assert_eq!(
            self.runways.len(),
            airport.runways.len(),
            "into_real: runways"
        );
        assert_eq!(
            self.terminals.len(),
            airport.terminals.len(),
            "into_real: terminals"
        );
        for (runway, strip) in self.runways.iter_mut().zip(airport.runways) {
            runway.width_dm = i64::from(strip.width_m) * DM_PER_M;
        }
        let field = Field::new(airport, &self.runways, &self.ends);
        for (terminal, stands) in self.terminals.iter_mut().zip(field.stands()) {
            terminal.stands.clone_from(stands);
        }
        self.remote_stands = field.parking().to_vec();
        self.buildings = airport.buildings();
        self.aprons = field.aprons().to_vec();
        self.ground = Ground::Real(Box::new(field));
        self.bounds = self.work_out_bounds();
        self
    }

    fn work_out_bounds(&self) -> Bounds {
        let mut points: Vec<Point> = Vec::new();
        for (r, g) in self.runways.iter().enumerate() {
            points.extend([g.low_threshold, g.high_threshold, g.centre]);
            points.extend((0..2 * SPOTS_PER_ROW).map(|i| self.spot(r, i).point));
        }
        for (e, end) in self.ends.iter().enumerate() {
            points.extend([end.fix, end.threshold]);
            points.extend((0..16).map(|k| self.line_place(e, k)));
        }
        let Ring { centre, radius } = self.ring;
        points.extend([
            (centre.0 - radius, centre.1 - radius),
            (centre.0 + radius, centre.1 + radius),
        ]);
        for t in &self.terminals {
            points.push(t.point);
            points.extend(t.stands.iter().flat_map(|s| [s.point, s.pushed]));
        }
        points.extend(self.remote_stands.iter().flat_map(|s| [s.point, s.pushed]));
        let bounds = Bounds {
            min_x: points.iter().map(|p| p.0).min().expect("points") - SCENE_MARGIN_DM,
            min_y: points.iter().map(|p| p.1).min().expect("points") - SCENE_MARGIN_DM,
            max_x: points.iter().map(|p| p.0).max().expect("points") + SCENE_MARGIN_DM,
            max_y: points.iter().map(|p| p.1).max().expect("points") + SCENE_MARGIN_DM,
        };
        assert!(
            points.iter().all(|p| bounds.contains(*p)),
            "work_out_bounds: a point outside"
        );
        assert!(
            bounds.max_x - bounds.min_x > 2 * SCENE_MARGIN_DM
                && bounds.max_y - bounds.min_y > 2 * SCENE_MARGIN_DM,
            "work_out_bounds: an empty scene"
        );
        bounds
    }

    /// The point of the holding ring on heading `dd` from its centre, at
    /// the height of `level`.
    ///
    /// # Panics
    /// If `dd` is not a heading.
    #[must_use]
    pub fn ring_point(&self, dd: u16, level: u32) -> Point3 {
        assert!(dd < 3_600, "ring_point: heading {dd}");
        let at = step(self.ring.centre, u32::from(dd), self.ring.radius);
        let height = RING_HEIGHT_DM + i64::from(level % HOLD_LEVELS) * HOLD_LEVEL_DM;
        assert!(self.bounds.contains(at), "ring_point: {at:?} outside");
        (at.0, at.1, height)
    }

    /// The end called `name`, if any.
    #[must_use]
    pub fn end_index(&self, name: &str) -> Option<usize> {
        self.ends.iter().position(|e| e.name == name)
    }

    /// The terminal called `name`, if any.
    #[must_use]
    pub fn terminal_index(&self, name: &str) -> Option<usize> {
        self.terminals.iter().position(|t| t.name == name)
    }

    fn spot_of(runway: &RunwayGeom, i: usize) -> Point {
        let row = i64::try_from(i / SPOTS_PER_ROW).expect("spot rows fit an i64");
        let place = i64::try_from(i % SPOTS_PER_ROW).expect("small");
        let half = i64::try_from(SPOTS_PER_ROW).expect("small") - 1;
        let along = (2 * place - half) * SPOT_SPACING_DM / 2;
        let beside = step(
            runway.centre,
            u32::from(runway.away_dd),
            SPOT_LATERAL_DM + row * SPOT_SPACING_DM,
        );
        let spot = step(beside, u32::from(runway.heading_dd), along);
        assert!(
            along.abs() <= half * SPOT_SPACING_DM,
            "spot_of: {along} along"
        );
        assert!(geom::within(spot), "spot_of: spot {i} is outside any scene");
        spot
    }

    /// Which lot planes off runway `r` wait for a gate in: each runway's own
    /// or, at a real airport, the one for all of them.
    ///
    /// # Panics
    /// If `r` names no runway.
    #[must_use]
    pub fn spot_lot(&self, r: usize) -> usize {
        assert!(r < self.runways.len(), "spot_lot: runway {r}");
        match self.ground {
            Ground::Direct | Ground::Midfield(_) => r,
            Ground::Real(_) => self.remote_lot(),
        }
    }

    /// The lot of the remote stands, after the runways' own.
    #[must_use]
    pub fn remote_lot(&self) -> usize {
        self.runways.len()
    }

    /// The runways that cross runway `r`.
    ///
    /// # Panics
    /// Never, unless `r` names no runway.
    pub fn crossing(&self, r: usize) -> impl Iterator<Item = usize> + '_ {
        assert!(r < self.runways.len(), "crossing: runway {r}");
        let own = &self.runways[r];
        (0..self.runways.len()).filter(move |&other| {
            let (low, high) = (own.low_threshold, own.high_threshold);
            let across = &self.runways[other];
            other != r
                && geom::crossing(low, high, across.low_threshold, across.high_threshold).is_some()
        })
    }

    /// Where plane `i` off runway `r` waits for a gate: beside the runway's
    /// centre, in rows of [`SPOTS_PER_ROW`], each further out than the last;
    /// or on the waiting apron.
    ///
    /// # Panics
    /// If `r` names no runway.
    #[must_use]
    pub fn spot(&self, r: usize, i: usize) -> Stand {
        assert!(r < self.runways.len(), "spot: runway {r}");
        let runway = &self.runways[r];
        match &self.ground {
            Ground::Direct => {
                let point = Self::spot_of(runway, i);
                Stand {
                    point,
                    heading_dd: runway.heading_dd,
                    pushed: point,
                    access: point,
                }
            }
            Ground::Midfield(_) => midfield::spot(runway.centre.1 > 0, i),
            Ground::Real(field) => field.spot(i),
        }
    }

    /// Place `k` in the line behind end `e`'s take-off point. Place 0 is the
    /// take-off point; place 1 is beside it, on the terminals' side; the
    /// rest go back from there, beyond the runway's end or, on a taxi
    /// graph, along the taxiway.
    ///
    /// # Panics
    /// If `e` names no end.
    #[must_use]
    pub fn line_place(&self, e: usize, k: usize) -> Point {
        assert!(e < self.ends.len(), "line_place: end {e}");
        let end = &self.ends[e];
        if k == 0 {
            return end.threshold;
        }
        match &self.ground {
            Ground::Direct => {}
            Ground::Midfield(_) => return midfield::line_place(end, k),
            Ground::Real(field) => return field.queue_place(e, k).0,
        }
        let toward_terminals = self.runways[end.runway].terminal_dd;
        let beside = step(end.threshold, u32::from(toward_terminals), LINE_LATERAL_DM);
        let back = i64::try_from(k - 1).expect("line places fit an i64") * LINE_SPACING_DM;
        let place = step(beside, u32::from(turn(end.heading_dd, 1_800)), back);
        assert!(
            geom::within(place),
            "line_place: place {k} outside any scene"
        );
        place
    }

    /// The heading a plane at place `k` in the line behind end `e` faces.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn line_heading(&self, e: usize, k: usize) -> u16 {
        assert!(e < self.ends.len(), "line_heading: end {e}");
        let heading = match &self.ground {
            Ground::Direct => self.ends[e].heading_dd,
            Ground::Midfield(_) => midfield::line_heading(&self.ends[e], k),
            Ground::Real(_) if k == 0 => self.ends[e].heading_dd,
            Ground::Real(field) => field.queue_place(e, k).1,
        };
        assert!(
            k > 0 || heading == self.ends[e].heading_dd,
            "line_heading: lined up across the runway"
        );
        heading
    }

    /// Whether runway `r` meets the ground at an angle nearer east-west than
    /// north-south.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn runs_east_west(&self, r: usize) -> bool {
        assert!(r < self.runways.len(), "runs_east_west: runway {r}");
        let h = u32::from(self.runways[r].heading_dd);
        geom::sin_dd(h).abs() >= geom::cos_dd(h).abs()
    }

    /// The taxi route from runway `r`'s centre to the point `to`: off the
    /// runway at right angles first, then the other way. Its length by `x`
    /// plus `y` is the engine's taxi distance.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn route_from_runway(&self, r: usize, to: Point) -> Vec<Point> {
        assert!(r < self.runways.len(), "route_from_runway: runway {r}");
        self.route_leaving(r, self.runways[r].centre, to)
    }

    /// The taxi route from `from`, on or beside runway `r`, to `to`: across
    /// the runway's line first, then the other way.
    ///
    /// # Panics
    /// If `r` names no runway.
    #[must_use]
    pub fn route_leaving(&self, r: usize, from: Point, to: Point) -> Vec<Point> {
        let corner = if self.runs_east_west(r) {
            (from.0, to.1)
        } else {
            (to.0, from.1)
        };
        let route = staircase(from, corner, to);
        assert!(route.len() <= 3, "route_leaving: {} points", route.len());
        route
    }

    /// Remote stand `i` near terminal 1: one drawn, or where the rows would
    /// put it if the scene drew fewer.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn remote_stand(&self, i: usize) -> Stand {
        let stand = self
            .remote_stands
            .get(i)
            .copied()
            .unwrap_or_else(|| match &self.ground {
                Ground::Direct => remote_stand_of(&self.terminals[0], i),
                Ground::Midfield(_) => midfield::remote_stand(i),
                Ground::Real(field) => field.spot(i),
            });
        assert!(
            geom::within(stand.point),
            "remote_stand: {i} outside any scene"
        );
        stand
    }

    /// The stand of `gate` (from 1) at terminal `t`: one drawn, or where the
    /// pier would put it if the scene drew fewer.
    ///
    /// # Panics
    /// If `t` names no terminal or `gate` is 0.
    #[must_use]
    pub fn gate_stand(&self, t: usize, gate: u16) -> Stand {
        assert!(t < self.terminals.len(), "gate_stand: terminal {t}");
        assert!(gate >= 1, "gate_stand: gate 0");
        let terminal = &self.terminals[t];
        let i = gate - 1;
        terminal
            .stands
            .get(usize::from(i))
            .copied()
            .unwrap_or_else(|| {
                if matches!(self.ground, Ground::Midfield(_)) {
                    return midfield::gate_stand(gate);
                }
                let along = PIER_START_DM + i64::from(i / 2) * STAND_SPACING_DM;
                let lateral = if i.is_multiple_of(2) {
                    STAND_LATERAL_DM
                } else {
                    -STAND_LATERAL_DM
                };
                stand_at(terminal.point, terminal.pier_dd, along, lateral)
            })
    }

    /// The taxi route from `from` to the point `to` beside end `e`, arriving
    /// across the runway: the last leg is at right angles to it.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn route_to_end(&self, from: Point, e: usize, to: Point) -> Vec<Point> {
        assert!(e < self.ends.len(), "route_to_end: end {e}");
        let corner = if self.runs_east_west(self.ends[e].runway) {
            (to.0, from.1)
        } else {
            (from.0, to.1)
        };
        staircase(from, corner, to)
    }

    /// The way from `from`, on runway `r` or its exit, to where plane `i`
    /// waits for a gate.
    ///
    /// # Panics
    /// If `r` names no runway.
    #[must_use]
    pub fn route_to_spot(&self, from: Point, r: usize, i: usize) -> Vec<Point> {
        let spot = self.spot(r, i);
        let mut route = match &self.ground {
            Ground::Direct => vec![from],
            Ground::Midfield(taxi) => taxi.route(from, spot.access),
            Ground::Real(field) => field.taxiways().route(from, spot.access),
        };
        route.push(spot.point);
        assert_eq!(route[0], from, "route_to_spot: starts elsewhere");
        route
    }

    /// Where a plane at `from`, on its way into or standing at `spot`, backs
    /// out to before it can taxi on; `None` if it can go straight from here.
    /// The line of its row goes on past the end of its lane, to spots
    /// further out than the lanes reach.
    ///
    /// # Panics
    /// If `from` is neither, which would be a bug in the planner.
    #[must_use]
    pub fn backs_out_to(&self, from: Point, spot: &Stand) -> Option<Point> {
        match &self.ground {
            Ground::Direct => None,
            Ground::Midfield(taxi) => {
                let on_a_line = taxi.contains(from) || from.1 == spot.access.1;
                assert!(
                    on_a_line || from.0 == spot.point.0,
                    "backs_out_to: {from:?} is neither on a taxi line nor in its spot"
                );
                (!on_a_line).then_some(spot.access)
            }
            Ground::Real(field) => field.backs_out_to(from, spot),
        }
    }

    /// The way from `from`, on runway `r` or where planes off it wait, to
    /// the stand of `gate` at terminal `t`.
    ///
    /// # Panics
    /// If `r` names no runway, `t` no terminal, or `gate` is 0.
    #[must_use]
    pub fn route_to_gate(&self, from: Point, r: usize, t: usize, gate: u16) -> Vec<Point> {
        let stand = self.gate_stand(t, gate);
        let mut route = match &self.ground {
            Ground::Direct => {
                let mut route = self.route_leaving(r, from, self.terminals[t].point);
                route.push(stand.access);
                route
            }
            Ground::Midfield(taxi) => taxi.route(from, stand.access),
            Ground::Real(field) => field.taxiways().route(from, stand.access),
        };
        route.push(stand.point);
        assert_eq!(route[0], from, "route_to_gate: starts elsewhere");
        route
    }

    /// The points a departure pushed back from `stand`, near terminal `t`,
    /// passes before it turns for its runway: the last is where the way to
    /// the line starts.
    ///
    /// # Panics
    /// If `t` names no terminal.
    #[must_use]
    pub fn way_out(&self, stand: &Stand, t: usize) -> Vec<Point> {
        assert!(t < self.terminals.len(), "way_out: terminal {t}");
        let mut via = vec![stand.pushed];
        if matches!(self.ground, Ground::Direct) {
            via.extend([stand.access, self.terminals[t].point]);
        }
        via.dedup();
        assert_eq!(via[0], stand.pushed, "way_out: starts elsewhere");
        via
    }

    /// The way from `from` to place `k` in the line behind end `e`.
    ///
    /// # Panics
    /// If `e` names no end.
    #[must_use]
    pub fn route_to_line(&self, from: Point, e: usize, k: usize) -> Vec<Point> {
        let place = self.line_place(e, k);
        match &self.ground {
            Ground::Direct => self.route_to_end(from, e, place),
            Ground::Midfield(taxi) => taxi.route(from, place),
            Ground::Real(field) => field.taxiways().route(from, place),
        }
    }

    /// The way from `from`, in the line behind end `e` or close to it, to
    /// place `k` there.
    ///
    /// # Panics
    /// If `e` names no end.
    #[must_use]
    pub fn route_along_line(&self, from: Point, e: usize, k: usize) -> Vec<Point> {
        let place = self.line_place(e, k);
        match &self.ground {
            Ground::Direct => vec![from, place],
            Ground::Midfield(taxi) => taxi.route(from, place),
            Ground::Real(field) => field.taxiways().route(from, place),
        }
    }

    /// The ground of a real airport, if this scene is of one.
    #[must_use]
    pub fn field(&self) -> Option<&Field> {
        match &self.ground {
            Ground::Direct | Ground::Midfield(_) => None,
            Ground::Real(field) => Some(field),
        }
    }

    /// The taxi graph the midfield airport's planes keep to, if this scene
    /// is of it.
    #[must_use]
    pub fn taxi_graph(&self) -> Option<&TaxiGraph> {
        match &self.ground {
            Ground::Direct | Ground::Real(_) => None,
            Ground::Midfield(taxi) => Some(taxi),
        }
    }

    /// Every taxi line drawn: each edge of the taxi graph once; or, without
    /// one, from each runway's centre to each terminal, from each terminal
    /// to each take-off point, and each pier.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn taxi_lines(&self) -> Vec<Vec<Point>> {
        match &self.ground {
            Ground::Direct => {}
            Ground::Midfield(taxi) => return taxi.edges().map(|(a, b)| vec![a, b]).collect(),
            Ground::Real(field) => {
                let lines = field.taxiways().lines();
                return lines.iter().map(|&(a, b)| vec![a, b]).collect();
            }
        }
        let mut lines = Vec::new();
        for r in 0..self.runways.len() {
            for t in &self.terminals {
                lines.push(self.route_from_runway(r, t.point));
            }
        }
        for t in &self.terminals {
            for (e, end) in self.ends.iter().enumerate() {
                lines.push(self.route_to_end(t.point, e, end.threshold));
            }
            let far = t.stands.last().map_or(t.point, |s| s.access);
            lines.push(vec![t.point, far]);
        }
        assert!(
            lines.iter().all(|l| !l.is_empty()),
            "taxi_lines: an empty line"
        );
        assert!(lines.len() >= self.terminals.len(), "taxi_lines: too few");
        lines
    }

    /// The point on the scene's edge on heading `dd` from its centre.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn edge_point(&self, dd: u32) -> Point {
        let b = self.bounds;
        let c = b.centre();
        let (sx, sy) = (geom::sin_dd(dd), geom::cos_dd(dd));
        let half_x = b.max_x - c.0;
        let half_y = b.max_y - c.1;
        let tx = if sx == 0 {
            i64::MAX
        } else {
            half_x * 10_000 / sx.abs()
        };
        let ty = if sy == 0 {
            i64::MAX
        } else {
            half_y * 10_000 / sy.abs()
        };
        let t = tx.min(ty);
        let mut p = (c.0 + sx * t / 10_000, c.1 + sy * t / 10_000);
        if tx <= ty {
            p.0 = if sx > 0 { b.max_x } else { b.min_x };
        } else {
            p.1 = if sy > 0 { b.max_y } else { b.min_y };
        }
        let p = (p.0.clamp(b.min_x, b.max_x), p.1.clamp(b.min_y, b.max_y));
        assert!(b.contains(p), "edge_point: {p:?} outside the bounds");
        assert!(
            p.0 == b.min_x || p.0 == b.max_x || p.1 == b.min_y || p.1 == b.max_y,
            "edge_point: {p:?} is not on the edge"
        );
        p
    }

    /// The point `length` along `heading` from `from`, or the furthest
    /// point inside the bounds short of it.
    ///
    /// # Panics
    /// If `from` is outside the bounds, which would be a bug here.
    #[must_use]
    pub fn ray(&self, from: Point, heading: u32, length: i64) -> Point {
        assert!(self.bounds.contains(from), "ray: {from:?} outside");
        let (mut inside, mut outside) = (0, length.max(0) + 1);
        if self.bounds.contains(step(from, heading, length.max(0))) {
            return step(from, heading, length.max(0));
        }
        while outside - inside > 1 {
            let mid = inside + (outside - inside) / 2;
            if self.bounds.contains(step(from, heading, mid)) {
                inside = mid;
            } else {
                outside = mid;
            }
        }
        let p = step(from, heading, inside);
        assert!(self.bounds.contains(p), "ray: {p:?} outside");
        p
    }

    /// The nearest point on the scene's edge to `p`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn nearest_edge(&self, p: Point) -> Point {
        let b = self.bounds;
        let p = (p.0.clamp(b.min_x, b.max_x), p.1.clamp(b.min_y, b.max_y));
        let options = [
            ((p.0 - b.min_x), (b.min_x, p.1)),
            ((b.max_x - p.0), (b.max_x, p.1)),
            ((p.1 - b.min_y), (p.0, b.min_y)),
            ((b.max_y - p.1), (p.0, b.max_y)),
        ];
        let (gap, edge) = options.into_iter().min().expect("four sides");
        assert!(gap >= 0, "nearest_edge: {p:?} outside");
        assert!(b.contains(edge), "nearest_edge: {edge:?} outside");
        edge
    }

    /// Whether `p` lies on runway `r`'s surface, edges included.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn on_runway(&self, r: usize, p: Point) -> bool {
        assert!(r < self.runways.len(), "on_runway: runway {r}");
        let g = &self.runways[r];
        let h = u32::from(g.heading_dd);
        let (ux, uy) = (geom::sin_dd(h), geom::cos_dd(h));
        let (dx, dy) = (i128::from(p.0 - g.centre.0), i128::from(p.1 - g.centre.1));
        let along = (dx * i128::from(ux) + dy * i128::from(uy)).abs();
        let across = (dx * i128::from(uy) - dy * i128::from(ux)).abs();
        let half_length = i128::from(g.length_dm / 2 + 1) * 10_000;
        let half_width = i128::from(g.width_dm / 2 + 1) * 10_000;
        along <= half_length && across <= half_width
    }

    /// The runways whose surface `p` is on.
    pub fn runways_under(&self, p: Point) -> impl Iterator<Item = usize> + '_ {
        (0..self.runways.len()).filter(move |&r| self.on_runway(r, p))
    }
}

/// `from`, `corner`, `to`, without repeated points.
fn staircase(from: Point, corner: Point, to: Point) -> Vec<Point> {
    let mut route = vec![from];
    for p in [corner, to] {
        if route.last() != Some(&p) {
            route.push(p);
        }
    }
    assert!(
        route
            .windows(2)
            .all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1),
        "staircase: a leg that is not east-west or north-south"
    );
    assert_eq!(
        route.windows(2).map(|w| manhattan(w[0], w[1])).sum::<i64>(),
        manhattan(from, to),
        "staircase: longer than the distance by x plus y"
    );
    route
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_points_are_kept_exactly() {
        let s = Scene::of(Preset::SingleRunway);
        assert_eq!(s.runways[0].low_threshold, (-16_000, 0));
        assert_eq!(s.runways[0].high_threshold, (16_000, 0));
        assert_eq!(s.terminals[0].point, (0, -9_000));
        // 6 nm is 11 112 m.
        assert_eq!(s.ends[0].fix, (-16_000 - 111_120, 0));
        assert_eq!(s.ends[1].fix, (16_000 + 111_120, 0));
        // The terminal is south of the runway, so the pier runs south.
        assert_eq!(s.terminals[0].pier_dd, 1_800);
        assert_eq!(s.runways[0].away_dd, 0);
    }

    #[test]
    fn the_holding_ring_goes_round_every_runway() {
        // The thresholds are 1 600 m from the centre: 3.5 km beyond is less
        // than 6 km.
        let s = Scene::of(Preset::SingleRunway);
        let ring = Ring {
            centre: (0, 0),
            radius: 60_000,
        };
        assert_eq!(s.ring, ring);
        assert_eq!(s.ring_point(0, 0), (0, 60_000, 10_000));
        assert_eq!(s.ring_point(900, 2), (60_000, 0, 16_000));
        // The ninth plane shares the lowest level.
        assert_eq!(s.ring_point(1_800, 8), (0, -60_000, 10_000));
        // A runway 6 km long puts its thresholds 3 km out, and the ring
        // 6.5 km.
        let long = RunwayConfig::new("09", "27", 90, 6_000).at(100, 0);
        let runway = runway_geom(&long, (0, 0), (0, -9_000));
        let ring = Ring {
            centre: (1_000, 0),
            radius: 65_000,
        };
        assert_eq!(Ring::round(&[runway]), ring);
    }

    #[test]
    fn gates_line_both_sides_of_the_pier() {
        let s = Scene::of(Preset::SingleRunway);
        let stands = &s.terminals[0].stands;
        assert_eq!(stands.len(), 36);
        // Pier south from (0, -900 m): gate 1 60 m down on one side, gate 2
        // opposite, gate 3 80 m further.
        assert_eq!(stands[0].point, (-500, -9_600));
        assert_eq!(stands[1].point, (500, -9_600));
        assert_eq!(stands[2].point, (-500, -10_400));
        assert_eq!(stands[0].pushed, (-1_100, -9_600));
        assert_eq!(stands[0].heading_dd, 900);
    }
}
