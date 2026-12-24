//! What is round a real airport, as the browser draws it: worked out from
//! [`crate::airports::SURROUNDINGS`].

use serde::{Deserialize, Serialize};

use crate::airports::{AirportData, Area, At, Ground, Line, Surroundings};
use crate::geom::{DM_PER_M, Point, crossing, distance, step};
use crate::view::xy;

/// How far outside the fence the name of a place too far away to see is.
const FAR_NAME_DM: i64 = 800 * DM_PER_M;
/// Further than any airport reaches from its middle.
const BEYOND_DM: i64 = 20_000 * DM_PER_M;

/// A patch of ground.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchLayout {
    /// What is on it.
    pub kind: Area,
    /// Its corners, in order.
    pub corners: Vec<(i32, i32)>,
}

/// A road, railway or river.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineLayout {
    /// Which it is.
    pub kind: Line,
    /// Where it runs.
    pub points: Vec<(i32, i32)>,
}

/// The name of a place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameLayout {
    /// What to write, such as "Sipson" or "Central London, 23 km".
    pub text: String,
    /// Where to write it.
    pub point: (i32, i32),
    /// The true bearing of the place in degrees, if it is too far to see.
    pub bearing_deg: Option<u16>,
}

/// What is round an airport, as drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurroundingsLayout {
    /// What covers the ground where nothing else does.
    pub ground: Ground,
    /// The corners of the airport's own ground.
    pub fence: Vec<(i32, i32)>,
    /// Patches of ground, in the order to draw them.
    pub patches: Vec<PatchLayout>,
    /// Lines over them, in the order to draw them.
    pub lines: Vec<LineLayout>,
    /// Names of places.
    pub names: Vec<NameLayout>,
}

impl SurroundingsLayout {
    /// What is round `airport`, whose runways' middle is `middle`.
    ///
    /// # Panics
    /// If its fence does not go round `middle`.
    #[must_use]
    pub fn of(airport: &AirportData<'_>, surroundings: &Surroundings, middle: Point) -> Self {
        let place = |at: At| xy(airport.point(at));
        let places = |shape: &[At]| shape.iter().map(|&at| place(at)).collect();
        let mut patches: Vec<PatchLayout> = surroundings
            .areas
            .iter()
            .map(|&(kind, corners)| PatchLayout {
                kind,
                corners: places(corners),
            })
            .collect();
        patches.sort_by_key(|patch| patch.kind);
        let mut lines: Vec<LineLayout> = surroundings
            .lines
            .iter()
            .map(|&(kind, points)| LineLayout {
                kind,
                points: places(points),
            })
            .collect();
        lines.sort_by_key(|line| line.kind);
        assert!(
            patches.iter().all(|patch| patch.corners.len() >= 3)
                && lines.iter().all(|line| line.points.len() >= 2),
            "surroundings: {} has a patch or line of nothing",
            airport.code
        );
        let near = surroundings.names.iter().map(|&(name, at)| NameLayout {
            text: name.to_owned(),
            point: place(at),
            bearing_deg: None,
        });
        let fence: Vec<Point> = surroundings
            .fence
            .iter()
            .map(|&at| airport.point(at))
            .collect();
        let far = surroundings.far.iter().map(|&(name, bearing, km)| {
            let out = way_out(&fence, middle, bearing) + FAR_NAME_DM;
            NameLayout {
                text: format!("{name}, {km} km"),
                point: xy(step(middle, u32::from(bearing) * 10, out)),
                bearing_deg: Some(bearing),
            }
        });
        Self {
            ground: surroundings.ground,
            fence: places(surroundings.fence),
            patches,
            lines,
            names: near.chain(far).collect(),
        }
    }
}

/// How far it is from `middle` to the last of `fence` on `bearing`.
fn way_out(fence: &[Point], middle: Point, bearing: u16) -> i64 {
    assert!(bearing < 360, "way_out: a bearing of {bearing}");
    let beyond = step(middle, u32::from(bearing) * 10, BEYOND_DM);
    let next = fence.iter().cycle().skip(1);
    fence
        .iter()
        .zip(next)
        .filter_map(|(&a, &b)| crossing(middle, beyond, a, b))
        .map(|p| distance(middle, p))
        .max()
        .expect("a fence goes round the runways")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::airports::{LAYOUTS, SURROUNDINGS};
    use crate::{Preset, Scene};

    #[test]
    fn a_far_place_is_named_800_m_outside_the_last_of_the_fence() {
        // An L: due east of the middle the fence is crossed at 100 m, 200 m
        // and 300 m.
        let fence = [
            (-1_000, -1_000),
            (1_000, -1_000),
            (1_000, 500),
            (2_000, 500),
            (2_000, -1_000),
            (3_000, -1_000),
            (3_000, 1_000),
            (-1_000, 1_000),
        ];
        assert_eq!(way_out(&fence, (0, 0), 90), 3_000);
        assert_eq!(way_out(&fence, (0, 0), 0), 1_000);
        let scene = Scene::of(Preset::Heathrow);
        let middle = scene.ring.centre;
        let heathrow = SurroundingsLayout::of(LAYOUTS[0], SURROUNDINGS[0], middle);
        let london = heathrow.names.iter().find(|n| n.bearing_deg == Some(80));
        assert_eq!(london.unwrap().text, "Central London, 23 km");
    }

    #[test]
    fn every_airport_s_surroundings_are_in_the_order_to_draw_them() {
        for (airport, surroundings) in LAYOUTS.into_iter().zip(SURROUNDINGS) {
            let drawn = SurroundingsLayout::of(airport, surroundings, (0, 0));
            assert!(drawn.patches.is_sorted_by_key(|patch| patch.kind));
            assert!(drawn.lines.is_sorted_by_key(|line| line.kind));
            assert_eq!(drawn.patches.len(), surroundings.areas.len());
            assert_eq!(
                drawn.names.len(),
                surroundings.names.len() + surroundings.far.len()
            );
        }
    }
}
