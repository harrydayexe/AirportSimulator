//! The way down from anywhere round the airport to a runway: where a plane
//! joins the final approach, and the points it flies through.

use airport::Ms;
use airport::data::{METRES_PER_NM, aircraft};

use crate::geom::{
    self, DM_PER_M, Point, Point3, distance, distance3, heading_dd, lerp, step, turn_between,
};
use crate::scene::{EndGeom, GLIDE_E4};

/// The fastest a way down is planned: 150 m/s.
pub const APPROACH_JOIN_DM_S: i64 = 1_500;
/// The nearest to the threshold a plane joins the final: 3 km.
const NEAREST_JOIN_DM: i64 = 30_000;
/// The furthest from the threshold a plane joins the final: 11 km.
const FURTHEST_JOIN_DM: i64 = 110_000;
/// The gap between the joining points tried.
const JOIN_STEP_DM: i64 = 5_000;
/// The sharpest turn onto the final that a plane flying straight to it
/// makes: 100 degrees.
const SHARPEST_JOIN_DD: u32 = 1_000;
/// How far beside the final a circuit runs: 2 km.
const CIRCUIT_DM: i64 = 20_000;
/// How fast a way down is best flown, against the approach speed of the
/// type, the turns and the descent included.
const BEST_SPEED_PERCENT: i64 = 115;

/// A way down to a runway's threshold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WayDown {
    /// Where it leads through, the threshold last.
    pub points: Vec<Point3>,
    /// The speed it takes, in decimetres a second.
    pub speed_dm_s: i64,
}

impl WayDown {
    /// Flying through `points` in `span_ms`.
    fn through(points: Vec<Point3>, span_ms: Ms) -> Self {
        let length: i64 = points.windows(2).map(|w| distance3(w[0], w[1])).sum();
        let span = i64::try_from(span_ms).unwrap_or(i64::MAX).max(1);
        assert!(length >= 0, "WayDown::through: {length} dm");
        assert!(
            points.last().is_some_and(|p| p.2 == 0),
            "WayDown::through: ends in the air"
        );
        Self {
            points,
            speed_dm_s: length.saturating_mul(1_000) / span + 1,
        }
    }

    /// Whether it is slow enough to fly.
    #[must_use]
    pub fn fits(&self) -> bool {
        self.speed_dm_s <= APPROACH_JOIN_DM_S
    }
}

/// The speed a type best flies its way down at, in decimetres a second.
fn best_speed(aircraft_type: u16) -> i64 {
    let kt = i64::from(aircraft(aircraft_type).approach_speed_kt);
    let metre_hours = i64::try_from(METRES_PER_NM).expect("small");
    let speed = kt * metre_hours * DM_PER_M * BEST_SPEED_PERCENT / 100 / 3_600;
    assert!(speed > 0, "best_speed: type {aircraft_type}");
    speed
}

/// The point on the final of `end`, `out` decimetres from where landings
/// touch down, on the glide path.
fn on_final(end: &EndGeom, out: i64) -> Point3 {
    let back = u32::from(geom::turn(end.heading_dd, 1_800));
    let at = step(end.touchdown, back, out);
    assert!(out >= 0, "on_final: {out} beyond the touchdown");
    (at.0, at.1, out * GLIDE_E4 / 10_000)
}

/// Where a circuit from `from` leads before it turns onto the final at
/// `join`: beside it, on the side `from` is on.
fn beside(from: Point, end: &EndGeom, join: Point3) -> Point {
    let out = turn_between(end.heading_dd, heading_dd(end.touchdown, from));
    let side = geom::turn(end.heading_dd, if out < 0 { -900 } else { 900 });
    let at = step((join.0, join.1), u32::from(side), CIRCUIT_DM);
    assert!(
        distance(at, (join.0, join.1)).abs_diff(CIRCUIT_DM) <= 20,
        "beside: {at:?} is not beside {join:?}"
    );
    at
}

/// From `from` onto the final of `end` at `join` and down: straight there
/// if the turn onto the final is not too sharp, or else by a circuit.
fn by_way_of(from: Point3, end: &EndGeom, join: Point3) -> Vec<Point3> {
    let (start, at) = ((from.0, from.1), (join.0, join.1));
    let threshold = (end.touchdown.0, end.touchdown.1, 0);
    let turn = turn_between(heading_dd(start, at), end.heading_dd);
    let mut points = vec![from];
    if start != at && turn.unsigned_abs() > SHARPEST_JOIN_DD {
        let corner = beside(start, end, join);
        let (first, second) = (distance(start, corner), distance(corner, at));
        let part = geom::PPM * first / (first + second).max(1);
        points.push((corner.0, corner.1, lerp(from.2, join.2, part)));
    }
    points.extend([join, threshold]);
    points.dedup();
    assert!(points.len() >= 2, "by_way_of: nowhere to go");
    points
}

/// The way down for a plane of `aircraft_type` at `from`, to be at the
/// threshold of `end` in `span_ms`: of all the joining points tried, the
/// one whose speed suits the type best, or the slowest if none
/// [`fits`](WayDown::fits).
///
/// # Panics
/// If `from` or `end` is outside any scene.
#[must_use]
pub fn way_down(from: Point3, end: &EndGeom, aircraft_type: u16, span_ms: Ms) -> WayDown {
    let best = best_speed(aircraft_type);
    let ways = (0..=(FURTHEST_JOIN_DM - NEAREST_JOIN_DM) / JOIN_STEP_DM).map(|k| {
        let join = on_final(end, NEAREST_JOIN_DM + k * JOIN_STEP_DM);
        WayDown::through(by_way_of(from, end, join), span_ms)
    });
    let chosen = ways
        .min_by_key(|way| {
            let wrong = if way.fits() {
                way.speed_dm_s.abs_diff(best)
            } else {
                way.speed_dm_s.unsigned_abs()
            };
            (!way.fits(), wrong)
        })
        .expect("there are joining points");
    assert_eq!(chosen.points[0], from, "way_down: starts elsewhere");
    chosen
}

/// The way down for a plane that appears on the final of `end` and is at
/// its threshold in `span_ms`: from the final approach fix, or from as far
/// out as it can fly from in the time.
///
/// # Panics
/// If `end` is outside any scene.
#[must_use]
pub fn straight_in(end: &EndGeom, span_ms: Ms) -> WayDown {
    let whole = distance(end.fix, end.touchdown);
    let way = (0..=4)
        .rev()
        .map(|quarter| {
            let mut points = vec![on_final(end, whole * quarter / 4), on_final(end, 0)];
            points.dedup();
            WayDown::through(points, span_ms)
        })
        .find(WayDown::fits)
        .expect("standing at the threshold is slow enough");
    assert!(
        way.points.last() == Some(&on_final(end, 0)),
        "straight_in: ends elsewhere"
    );
    way
}

#[cfg(test)]
mod tests {
    use airport::data::AIRCRAFT_TYPES;

    use super::*;
    use crate::preset::Preset;
    use crate::scene::{HOLD_LEVELS, Scene};

    /// How long the airport gives a type for its final approach.
    fn span(final_approach_nm: u32, aircraft_type: u16) -> Ms {
        let final_m = u64::from(final_approach_nm) * METRES_PER_NM;
        let kt = u64::from(aircraft(aircraft_type).approach_speed_kt);
        final_m * 3_600_000 / (kt * METRES_PER_NM)
    }

    #[test]
    #[ignore = "simulation: run by `just sims`"]
    fn every_way_down_from_the_ring_can_be_flown_and_ends_along_the_runway() {
        for preset in Preset::ALL {
            let scene = Scene::of(preset);
            let final_nm = preset.config().final_approach_nm;
            for (end, degree) in scene
                .ends
                .iter()
                .flat_map(|end| (0..360u16).map(move |d| (end, d)))
            {
                for i in 0..AIRCRAFT_TYPES.len() {
                    let i = u16::try_from(i).unwrap();
                    let level = u32::from(degree) % HOLD_LEVELS;
                    let from = scene.ring_point(degree * 10, level);
                    let way = way_down(from, end, i, span(final_nm, i));
                    let said = format!("{preset:?} {} {} from {degree}", end.name, i);
                    assert!(way.fits(), "{said}: {} dm/s", way.speed_dm_s);
                    let [.., join, threshold] = way.points[..] else {
                        panic!("{said}: {:?}", way.points);
                    };
                    assert_eq!((threshold.0, threshold.1), end.touchdown, "{said}");
                    let down = heading_dd((join.0, join.1), end.touchdown);
                    assert!(turn_between(down, end.heading_dd).abs() <= 1, "{said}");
                    if let [_, before, join, _] = way.points[..] {
                        let onto = heading_dd((before.0, before.1), (join.0, join.1));
                        let turn = turn_between(onto, end.heading_dd).abs();
                        assert!((899..=901).contains(&turn), "{said}: {turn}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_plane_ahead_of_the_final_goes_straight_to_it_and_one_behind_flies_a_circuit() {
        let scene = Scene::of(Preset::SingleRunway);
        let end = &scene.ends[0];
        // 09 of the single runway: its threshold is 1 600 m west of the
        // centre, so its final lies along y = 0 from 4 600 m to 12 600 m
        // west. An A320's best speed is 137 kt x 1.15, 81 m/s, so its way
        // down in 157 665 ms is best 12 778 m long.
        let west = way_down((-140_000, 0, 10_000), end, 5, 157_665);
        assert_eq!(west.points.len(), 3, "{west:?}");
        assert!(west.points.iter().all(|p| p.1 == 0), "{west:?}");
        // From 6 km east the turn onto the final would be half a turn. The
        // shortest circuit joins at 4 600 m west: 10 786 m to the point 2 km
        // beside it, 2 km across and 3 km down, 15.8 km or 100 m/s.
        let east = way_down((60_000, 0, 10_000), end, 5, 157_665);
        assert_eq!(
            east.points[1..]
                .iter()
                .map(|p| (p.0, p.1))
                .collect::<Vec<_>>(),
            [(-46_000, -20_000), (-46_000, 0), (-16_000, 0)]
        );
        assert!((990..=1_020).contains(&east.speed_dm_s), "{east:?}");
    }

    #[test]
    fn a_plane_with_no_time_to_spare_is_planned_as_slowly_as_can_be() {
        let scene = Scene::of(Preset::SingleRunway);
        let way = way_down((60_000, 0, 10_000), &scene.ends[0], 5, 60_000);
        assert!(!way.fits());
        assert_eq!(way.points[2].0, -46_000);
        // From the fix, 11 112 m out, a minute needs 185 m/s; from three
        // quarters of that, 139 m/s.
        let straight = straight_in(&scene.ends[0], 60_000);
        assert_eq!(straight.points[0].0, -16_000 - 83_340);
        assert!(straight.fits());
    }
}
