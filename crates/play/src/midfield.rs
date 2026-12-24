//! The ground of `Preset::MidfieldTerminal`: one terminal of three piers
//! between two parallel runways, a taxi graph that keeps planes out of the
//! buildings and off the runways, and an apron each side. All in decimetres.

use crate::geom::{DM_PER_M, Point, turn};
use crate::scene::{Bounds, Building, BuildingKind, EndGeom, Stand};
use crate::taxi::TaxiGraph;

/// Gate stands at the terminal.
pub const GATES: u16 = 60;

const fn m(metres: i64) -> i64 {
    metres * DM_PER_M
}

/// How far from the centre each parallel taxiway runs.
const TAXIWAY_Y: i64 = m(590);
/// How far from the centre each runway runs.
const RUNWAY_Y: i64 = m(700);
/// Half the length of the northern taxiway, and of its runway.
const NORTH_HALF: i64 = m(1_950);
/// Half the length of the southern taxiway, and of its runway.
const SOUTH_HALF: i64 = m(1_830);
/// How far east and west of the centre each runway's jet exits are.
const NORTH_JET_EXIT_X: i64 = m(975);
const SOUTH_JET_EXIT_X: i64 = m(915);
/// How far east and west of the centre the two crossings are.
const CROSSING_X: i64 = m(740);
/// How far east and west of the centre the stand lanes are.
const STAND_LANES_X: [i64; 3] = [m(170), m(270), m(610)];
/// How far north and south of the centre the apron lanes are, and where
/// they end.
const APRON_LANES_Y: [i64; 2] = [m(230), m(440)];
const APRON_LANES_END: i64 = m(1_940);

/// Where the piers' centrelines run, in the order their gates are numbered.
const PIERS_X: [i64; 3] = [0, m(-440), m(440)];
/// Gates at each pier.
const GATES_PER_PIER: u16 = 20;
/// How far north and south of the centre the first row of gates is, and
/// how much further each later one is.
const FIRST_ROW_Y: i64 = m(95);
const ROW_SPACING: i64 = m(100);
/// How far from its pier's centreline a gate stand is, and a plane pushed
/// back from it.
const STAND_LATERAL: i64 = m(75);
const PUSHED_LATERAL: i64 = m(170);

/// How far from the centre the first column of each apron is, and how much
/// further out each later one is.
const APRON_FIRST_X: i64 = m(840);
const APRON_SPACING: i64 = m(100);
/// The rows of an apron: where a plane stands, and the lane behind it.
const APRON_ROWS: [(i64, i64); 4] = [
    (m(330), m(440)),
    (m(130), m(230)),
    (m(-130), m(-230)),
    (m(-330), m(-440)),
];

/// The gap between places in the lines for take-off.
const LINE_SPACING: i64 = m(100);

/// The taxi graph: parallel taxiways, runway end links, exits, crossings,
/// stand lanes and apron lanes.
///
/// # Panics
/// Never, unless the lines no longer meet, which would be a bug here.
#[must_use]
pub fn taxi_graph() -> TaxiGraph {
    let mut edges = Vec::new();
    for (side, half, exit) in [
        (1, NORTH_HALF, NORTH_JET_EXIT_X),
        (-1, SOUTH_HALF, SOUTH_JET_EXIT_X),
    ] {
        let taxiway = side * TAXIWAY_Y;
        let runway = side * RUNWAY_Y;
        edges.push(((-half, taxiway), (half, taxiway)));
        for x in [-half, -exit, 0, exit, half] {
            edges.push(((x, taxiway), (x, runway)));
        }
        for x in STAND_LANES_X {
            for x in [-x, x] {
                edges.push(((x, side * FIRST_ROW_Y), (x, taxiway)));
            }
        }
        for y in APRON_LANES_Y {
            for east in [-1, 1] {
                edges.push((
                    (east * CROSSING_X, side * y),
                    (east * APRON_LANES_END, side * y),
                ));
            }
        }
    }
    for x in [-CROSSING_X, CROSSING_X] {
        edges.push(((x, -TAXIWAY_Y), (x, TAXIWAY_Y)));
    }
    let graph = TaxiGraph::new(&edges);
    assert_eq!(graph.edges().count(), 34, "midfield: taxi lines");
    graph
}

/// Gate `gate`, from 1: pier by pier, and along each pier row by row
/// outwards, north-west, north-east, south-west, south-east.
///
/// # Panics
/// If `gate` is 0.
#[must_use]
pub fn gate_stand(gate: u16) -> Stand {
    assert!(gate >= 1, "midfield: gate 0");
    let i = gate - 1;
    let pier = usize::from(i / GATES_PER_PIER).min(PIERS_X.len() - 1);
    let along = i - u16::try_from(pier).expect("three piers") * GATES_PER_PIER;
    let (row, quarter) = (i64::from(along / 4), along % 4);
    let north = if quarter < 2 { 1 } else { -1 };
    let east = if quarter.is_multiple_of(2) { -1 } else { 1 };
    let y = north * (FIRST_ROW_Y + row * ROW_SPACING);
    let pushed = (PIERS_X[pier] + east * PUSHED_LATERAL, y);
    let stand = Stand {
        point: (PIERS_X[pier] + east * STAND_LATERAL, y),
        heading_dd: if east > 0 { 2_700 } else { 900 },
        pushed,
        access: pushed,
    };
    assert_eq!(
        stand.point.1, stand.pushed.1,
        "midfield: gate {gate} does not push straight back"
    );
    stand
}

fn apron_stand(east: i64, column: usize, row: usize) -> Stand {
    let (y, lane) = APRON_ROWS[row];
    let column = i64::try_from(column).expect("apron columns fit an i64");
    let x = east * (APRON_FIRST_X + column * APRON_SPACING);
    assert!(
        lane.abs() > y.abs(),
        "midfield: row {row} is behind its lane"
    );
    assert!(x.abs() > CROSSING_X, "midfield: {x} is on the crossing");
    Stand {
        point: (x, y),
        heading_dd: if y > 0 { 1_800 } else { 0 },
        pushed: (x, lane),
        access: (x, lane),
    }
}

/// Remote stand `i` on the departures apron, west: column by column
/// outwards.
#[must_use]
pub fn remote_stand(i: usize) -> Stand {
    apron_stand(-1, i / APRON_ROWS.len(), i % APRON_ROWS.len())
}

/// Spot `i` on the waiting apron, east, for planes off the northern runway
/// or the southern one: each has its own two rows, column by column
/// outwards.
#[must_use]
pub fn spot(north: bool, i: usize) -> Stand {
    let rows = APRON_ROWS.len() / 2;
    let row = if north { i % rows } else { rows + i % rows };
    apron_stand(1, i / rows, row)
}

/// Place `k` in the line for take-off from `end`: 0 is the threshold, 1 the
/// corner of its link and the taxiway, and each later one further along the
/// taxiway towards the centre.
///
/// # Panics
/// Never, unless a check on its own state fails, which would be a bug here.
#[must_use]
pub fn line_place(end: &EndGeom, k: usize) -> Point {
    let (x, y) = end.threshold;
    assert_eq!(y.abs(), RUNWAY_Y, "midfield: {} is elsewhere", end.name);
    let Some(back) = k.checked_sub(1) else {
        return end.threshold;
    };
    let back = i64::try_from(back).expect("line places fit an i64") * LINE_SPACING;
    let place = (x - x.signum() * back, y.signum() * TAXIWAY_Y);
    assert!(place.1.abs() < y.abs(), "midfield: a line on the runway");
    place
}

/// The heading of a plane at place `k` in the line for `end`: down the
/// runway at the threshold, and towards the runway's end behind it.
#[must_use]
pub fn line_heading(end: &EndGeom, k: usize) -> u16 {
    if k == 0 {
        end.heading_dd
    } else {
        turn(end.heading_dd, 1_800)
    }
}

/// The terminal's buildings and the tower.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn buildings() -> Vec<Building> {
    let block = |kind, centre: Point, size: Point, height_m| Building {
        kind,
        footprint: Bounds {
            min_x: centre.0 - size.0 / 2,
            min_y: centre.1 - size.1 / 2,
            max_x: centre.0 + size.0 / 2,
            max_y: centre.1 + size.1 / 2,
        },
        height_dm: m(height_m),
    };
    let mut buildings: Vec<Building> = PIERS_X
        .iter()
        .map(|&x| block(BuildingKind::Pier, (x, 0), (m(30), m(1_080)), 14))
        .collect();
    buildings.extend([
        block(BuildingKind::Link, (0, 0), (m(880), m(40)), 14),
        block(BuildingKind::Hall, (0, 0), (m(120), m(80)), 26),
        block(BuildingKind::Tower, (m(675), 0), (m(14), m(14)), 70),
    ]);
    assert!(
        buildings
            .iter()
            .all(|b| b.footprint.min_x < b.footprint.max_x && b.height_dm > 0),
        "midfield: a building with no size"
    );
    buildings
}

/// The paved areas: round the piers, the departures apron and the waiting
/// apron.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn aprons() -> Vec<Bounds> {
    let area = |min_x, max_x, half_y: i64| Bounds {
        min_x: m(min_x),
        min_y: m(-half_y),
        max_x: m(max_x),
        max_y: m(half_y),
    };
    let aprons = vec![
        area(-640, 640, 560),
        area(-1_990, -790, 470),
        area(790, 1_990, 470),
    ];
    assert!(
        aprons.iter().all(|a| a.max_y < RUNWAY_Y),
        "midfield: an apron on a runway"
    );
    aprons
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gates_are_numbered_pier_by_pier_and_row_by_row() {
        let at = |gate| {
            let s = gate_stand(gate);
            (s.point, s.heading_dd, s.pushed)
        };
        assert_eq!(at(1), ((-750, 950), 900, (-1_700, 950)));
        assert_eq!(at(2), ((750, 950), 2_700, (1_700, 950)));
        assert_eq!(at(3), ((-750, -950), 900, (-1_700, -950)));
        assert_eq!(at(4), ((750, -950), 2_700, (1_700, -950)));
        assert_eq!(at(20).0, (750, -4_950));
        // The second pier is the western one, the third the eastern.
        assert_eq!(at(21).0, (-5_150, 950));
        assert_eq!(at(42), ((5_150, 950), 2_700, (6_100, 950)));
        assert_eq!(at(60).0, (5_150, -4_950));
    }

    #[test]
    fn aprons_back_onto_their_lanes_with_noses_to_the_middle() {
        let first = remote_stand(0);
        assert_eq!(
            (first.point, first.pushed),
            ((-8_400, 3_300), (-8_400, 4_400))
        );
        assert_eq!(first.heading_dd, 1_800);
        let last = remote_stand(47);
        assert_eq!(
            (last.point, last.pushed),
            ((-19_400, -3_300), (-19_400, -4_400))
        );
        assert_eq!(last.heading_dd, 0);
        assert_eq!(spot(true, 3).point, (9_400, 1_300));
        assert_eq!(spot(false, 0).point, (8_400, -1_300));
    }
}
