//! What the browser is given to draw of each airport.

mod shapes;

use play::airports::ROUND_CORNERS;
use play::geom::{Point, distance};
use play::scene::BuildingKind;
use play::view::Layout;
use play::{Preset, Scene};
use shapes::inside;

fn layout(preset: Preset) -> Layout {
    Layout::of(&Scene::of(preset))
}

fn wide((x, y): (i32, i32)) -> Point {
    (x.into(), y.into())
}

/// Whether going round `corners` turns left at every one.
fn anticlockwise(corners: &[(i32, i32)]) -> bool {
    let at = |i: usize| wide(corners[i % corners.len()]);
    (0..corners.len()).all(|i| {
        let (a, b, c) = (at(i), at(i + 1), at(i + 2));
        (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0) > 0
    })
}

#[test]
fn every_building_and_apron_goes_round_anticlockwise() {
    for preset in Preset::ALL {
        let layout = layout(preset);
        let buildings = layout.buildings.iter().map(|b| &b.corners);
        for corners in buildings.chain(&layout.aprons) {
            assert!(anticlockwise(corners), "{preset:?}: {corners:?}");
        }
    }
}

#[test]
fn every_stand_is_paved_back_to_its_taxi_line() {
    for preset in Preset::REAL {
        let scene = Scene::of(preset);
        let aprons: Vec<Vec<Point>> = Layout::of(&scene)
            .aprons
            .iter()
            .map(|corners| corners.iter().map(|&p| wide(p)).collect())
            .collect();
        let stands = scene.terminals.iter().flat_map(|t| &t.stands);
        for stand in stands.chain(&scene.remote_stands) {
            let (from, to) = (stand.point, stand.pushed);
            for part in 0..100 {
                let p = (
                    from.0 + (to.0 - from.0) * part / 100,
                    from.1 + (to.1 - from.1) * part / 100,
                );
                assert!(
                    aprons.iter().any(|corners| inside(corners, p)),
                    "{preset:?}: grass at {p:?} behind {stand:?}"
                );
            }
        }
    }
}

#[test]
fn a_round_terminal_has_24_corners_as_far_from_its_middle() {
    let paris = layout(Preset::CharlesDeGaulle);
    let round = paris
        .buildings
        .iter()
        .find(|b| b.corners.len() == usize::from(ROUND_CORNERS))
        .expect("T1 is round");
    assert_eq!(round.kind, BuildingKind::Hall);
    let count = i64::from(ROUND_CORNERS);
    let sum = |of: fn(Point) -> i64| round.corners.iter().map(|&p| of(wide(p))).sum::<i64>();
    let middle = (sum(|p| p.0) / count, sum(|p| p.1) / count);
    let radius = 10
        * Preset::CharlesDeGaulle
            .layout()
            .unwrap()
            .ring
            .unwrap()
            .wall_m;
    for &corner in &round.corners {
        assert!(distance(middle, wide(corner)).abs_diff(radius) <= 2);
    }
}

#[test]
fn a_real_airport_is_seen_along_its_runways_with_its_displaced_thresholds() {
    let gatwick = layout(Preset::Gatwick);
    assert_eq!((gatwick.view_deg, gatwick.plane_percent), (78, 75));
    assert_eq!(gatwick.taxiway_width_dm, 300);
    for preset in Preset::REAL {
        let strips = preset.layout().unwrap().runways;
        for (runway, strip) in layout(preset).runways.iter().zip(strips) {
            let drawn = (runway.low_displaced_dm, runway.high_displaced_dm);
            let given = strip.displaced_m;
            let off = |dm: i32, m: u16| dm.abs_diff(10 * i32::from(m));
            assert!(off(drawn.0, given.0) <= 2, "{preset:?}: {runway:?}");
            assert!(off(drawn.1, given.1) <= 2, "{preset:?}: {runway:?}");
        }
    }
    let midfield = layout(Preset::MidfieldTerminal);
    assert_eq!((midfield.view_deg, midfield.plane_percent), (90, 100));
    assert_eq!(midfield.taxiway_width_dm, 400);
    assert!(midfield.runways.iter().all(|r| r.low_displaced_dm == 0));
}
