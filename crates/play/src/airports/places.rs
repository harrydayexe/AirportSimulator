//! Where an airport's stands and buildings come to on the ground, in
//! decimetres east and north of its middle.

use super::{AirportData, At, Hall, Pier, RingData, Sides};
use crate::geom::{DM_PER_M, Point, cos_dd, sin_dd, step, turn, within};
use crate::scene::BuildingKind;

/// How far from the wall of a pier the middle of a plane at its stand is.
const STAND_OUT_M: i64 = 45;
/// How long each side of a tower is.
const TOWER_SIDE_M: i64 = 14;
/// How many corners a round building is drawn with.
pub const ROUND_CORNERS: u16 = 24;

/// Where a plane stands at a gate, nose in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Berth {
    /// The plane's middle.
    pub point: Point,
    /// Which way its nose points.
    pub heading_dd: u16,
}

/// A solid building, by its corners, clockwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// What it is.
    pub kind: BuildingKind,
    /// Its corners.
    pub corners: Vec<Point>,
    /// Its height.
    pub height_dm: i64,
}

fn tenths(degrees: u16) -> u16 {
    assert!(degrees < 360, "tenths: a heading of {degrees} degrees");
    degrees * 10
}

/// The corners of a box round `centre`, `along` long on heading
/// `heading_dd` and `across` wide, clockwise from its front left.
fn corners_of(centre: Point, heading_dd: u16, along: i64, across: i64) -> Vec<Point> {
    assert!(
        along > 0 && across > 0,
        "corners_of: a box of {along} by {across}"
    );
    let ahead = u32::from(heading_dd);
    let right = u32::from(turn(heading_dd, 900));
    [(1, -1), (1, 1), (-1, 1), (-1, -1)]
        .into_iter()
        .map(|(front, side)| {
            let end = step(centre, ahead, front * along / 2);
            step(end, right, side * across / 2)
        })
        .collect()
}

impl Pier {
    /// Its stands: along it from where it starts, the left one before the
    /// right where it has both.
    fn berths(&self, from: Point) -> Vec<Berth> {
        let (count, first, gap) = self.stands;
        let heading = tenths(self.heading_deg);
        let wall = if self.size_m.2 == 0 {
            0
        } else {
            self.size_m.1 / 2
        };
        let sides: &[i32] = match self.sides {
            Sides::Left => &[-900],
            Sides::Right => &[900],
            Sides::Both => &[-900, 900],
        };
        let berths: Vec<Berth> = (0..count)
            .flat_map(|k| {
                let along = (first + k * gap) * DM_PER_M;
                let beside = step(from, u32::from(heading), along);
                sides.iter().map(move |&side| {
                    let out = turn(heading, side);
                    Berth {
                        point: step(beside, u32::from(out), (wall + STAND_OUT_M) * DM_PER_M),
                        heading_dd: turn(out, 1_800),
                    }
                })
            })
            .collect();
        assert!(!berths.is_empty(), "berths: none at {}", self.name);
        berths
    }
}

impl RingData {
    /// Its stands, evenly by bearing, anticlockwise.
    fn berths(&self, centre: Point) -> Vec<Berth> {
        let sweep = i64::from((self.first_deg + 360 - self.last_deg) % 360) * 10;
        assert!(self.stands >= 2 && sweep > 0, "berths: a ring of one stand");
        (0..self.stands)
            .map(|k| {
                let round = i32::try_from(sweep * k / (self.stands - 1)).expect("under a turn");
                let bearing = turn(tenths(self.first_deg), -round);
                Berth {
                    point: step(centre, u32::from(bearing), self.stands_m * DM_PER_M),
                    heading_dd: turn(bearing, 1_800),
                }
            })
            .collect()
    }

    fn block(&self, centre: Point) -> Block {
        let corners: Vec<Point> = (0..ROUND_CORNERS)
            .map(|k| {
                let bearing = u32::from(k) * 3_600 / u32::from(ROUND_CORNERS);
                step(centre, bearing, self.wall_m * DM_PER_M)
            })
            .collect();
        assert!(self.height_m > 0, "block: a flat ring");
        Block {
            kind: BuildingKind::Hall,
            corners,
            height_dm: self.height_m * DM_PER_M,
        }
    }
}

impl Hall {
    fn block(&self, centre: Point) -> Block {
        Block {
            kind: BuildingKind::Hall,
            corners: corners_of(
                centre,
                tenths(self.heading_deg),
                self.width_m * DM_PER_M,
                self.depth_m * DM_PER_M,
            ),
            height_dm: self.height_m * DM_PER_M,
        }
    }
}

impl AirportData {
    /// A place on the grid in decimetres east and north, to the nearest.
    ///
    /// # Panics
    /// If it is outside any scene, which no airport in the table has.
    #[must_use]
    pub fn point(&self, at: At) -> Point {
        let grid = u32::from(tenths(self.grid_deg));
        let (u, v) = (i64::from(at.0) * DM_PER_M, i64::from(at.1) * DM_PER_M);
        let nearest = |scaled: i64| (scaled + 5_000).div_euclid(10_000);
        let point = (
            nearest(u * sin_dd(grid) - v * cos_dd(grid)),
            nearest(u * cos_dd(grid) + v * sin_dd(grid)),
        );
        assert!(within(point), "{}: {at:?} is outside any scene", self.code);
        point
    }

    /// Every stand of `terminal`, gate 1 first: the first of each of its
    /// piers in turn, then the second of each, and so on.
    ///
    /// # Panics
    /// If it has no such terminal, or the terminal has no stands.
    #[must_use]
    pub fn berths(&self, terminal: usize) -> Vec<Berth> {
        assert!(
            terminal < self.terminals.len(),
            "{}: no terminal {terminal}",
            self.code
        );
        let mut piers: Vec<Vec<Berth>> = self
            .piers
            .iter()
            .filter(|p| p.terminal == terminal)
            .map(|p| p.berths(self.point(p.from)))
            .collect();
        piers.extend(
            self.ring
                .iter()
                .filter(|r| r.terminal == terminal)
                .map(|r| r.berths(self.point(r.centre))),
        );
        let longest = piers.iter().map(Vec::len).max().unwrap_or(0);
        let berths: Vec<Berth> = (0..longest)
            .flat_map(|k| piers.iter().filter_map(move |p| p.get(k).copied()))
            .collect();
        assert!(
            !berths.is_empty(),
            "{}: terminal {terminal} has no stands",
            self.code
        );
        berths
    }

    /// Every building, the tower last.
    ///
    /// # Panics
    /// If a building has no size, which none in the table is.
    #[must_use]
    pub fn blocks(&self) -> Vec<Block> {
        let piers = self.piers.iter().filter(|p| p.size_m.2 > 0).map(|p| {
            let (length, width, height) = p.size_m;
            let heading = tenths(p.heading_deg);
            let middle = step(
                self.point(p.from),
                u32::from(heading),
                length * DM_PER_M / 2,
            );
            Block {
                kind: BuildingKind::Pier,
                corners: corners_of(middle, heading, length * DM_PER_M, width * DM_PER_M),
                height_dm: height * DM_PER_M,
            }
        });
        let ring = self.ring.iter().map(|r| r.block(self.point(r.centre)));
        let halls = self.halls.iter().map(|h| h.block(self.point(h.centre)));
        let (tower, height) = self.tower;
        let side = TOWER_SIDE_M * DM_PER_M;
        let tower = Block {
            kind: BuildingKind::Tower,
            corners: corners_of(self.point(tower), tenths(self.grid_deg), side, side),
            height_dm: i64::from(height) * DM_PER_M,
        };
        let blocks: Vec<Block> = piers.chain(ring).chain(halls).chain([tower]).collect();
        assert!(
            blocks
                .iter()
                .all(|b| b.corners.len() >= 4 && b.height_dm > 0),
            "{}: a building with no size",
            self.code
        );
        blocks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::airports::LAYOUTS;
    use crate::geom::distance;

    #[test]
    fn a_grid_place_turns_with_the_grid() {
        let heathrow = LAYOUTS[0];
        assert_eq!(heathrow.point((100, 20)), (1_000, 200));
        let gatwick = LAYOUTS[1];
        assert_eq!(gatwick.grid_deg, 78);
        // 1 000 m on 078 is 978.1 m east and 207.9 m north; 100 m to its
        // left is 20.8 m west and 97.8 m north.
        assert_eq!(gatwick.point((1_000, 0)), (9_781, 2_079));
        assert_eq!(gatwick.point((0, 100)), (-208, 978));
    }

    #[test]
    fn gates_go_round_the_piers_in_turn() {
        // Heathrow's T3: two piers pointing west from u = 150, 30 m wide,
        // the first stand 70 m along. North's left is south of it.
        let berths = LAYOUTS[0].berths(1);
        assert_eq!(berths.len(), 20);
        let at = |i: usize| (berths[i].point, berths[i].heading_dd);
        assert_eq!(at(0), ((800, 500), 0));
        assert_eq!(at(1), ((800, -2_500), 0));
        assert_eq!(at(2), ((800, 1_700), 1_800));
        assert_eq!(at(3), ((800, -1_300), 1_800));
        assert_eq!(at(4), ((50, 500), 0));
    }

    #[test]
    fn a_ring_s_stands_go_anticlockwise_and_face_its_middle() {
        let paris = LAYOUTS[3];
        let ring = paris.ring.unwrap();
        let centre = paris.point(ring.centre);
        let berths = ring.berths(centre);
        assert_eq!(i64::try_from(berths.len()).unwrap(), ring.stands);
        for berth in &berths {
            let off = distance(berth.point, centre).abs_diff(ring.stands_m * DM_PER_M);
            assert!(off <= 12, "{berth:?} is {off} dm off the ring");
        }
        assert_eq!(berths[0].heading_dd, turn(tenths(ring.first_deg), 1_800));
        let last = berths[berths.len() - 1];
        assert_eq!(last.heading_dd, turn(tenths(ring.last_deg), 1_800));
    }
}
