//! The ground of every real airport: every stand is in reach of every
//! runway, nothing is too close to anything else, and queues and parking
//! keep out of the way.

mod shapes;

use play::airports::LAYOUTS;
use play::field::Field;
use play::geom::{DM_PER_M, Point, distance};
use play::scene::Stand;
use play::{Preset, Scene};
use shapes::{apart, from_line, inside, sides};

/// The least distance between two planes at their stands.
const STANDS_APART_DM: i64 = 73 * DM_PER_M;
/// The least distance from a building to a taxi line.
const BUILDING_CLEAR_DM: i64 = 40 * DM_PER_M;
/// The least distance from a plane at its stand to a taxi line.
const STAND_CLEAR_DM: i64 = 62 * DM_PER_M;

fn every_airport(mut check: impl FnMut(&str, &Scene, &Field)) {
    for (preset, airport) in Preset::REAL.into_iter().zip(LAYOUTS) {
        let scene = Scene::of(preset);
        let field = scene.field().expect("a real airport has a field");
        check(airport.code, &scene, field);
    }
}

fn stands(field: &Field) -> impl Iterator<Item = &Stand> {
    field.stands().iter().flatten()
}

fn length(route: &[Point]) -> i64 {
    route.windows(2).map(|leg| distance(leg[0], leg[1])).sum()
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn every_stand_reaches_every_runway_end_and_back() {
    every_airport(|code, scene, field| {
        let ways = field.taxiways();
        for stand in stands(field) {
            assert!(ways.contains(stand.pushed), "{code}: {stand:?}");
            for end in &scene.ends {
                let out = ways.route(stand.pushed, end.threshold);
                let back = ways.route(end.jet_exit, stand.access);
                for route in [out, back] {
                    assert!(
                        route.iter().all(|&p| ways.contains(p)),
                        "{code}: {route:?} leaves the taxiways"
                    );
                    assert!(
                        length(&route) < 20_000 * DM_PER_M,
                        "{code}: {} by way of {route:?}",
                        end.name
                    );
                }
            }
        }
    });
}

#[test]
fn stands_are_apart_from_each_other_and_from_the_taxi_lines() {
    every_airport(|code, _, field| {
        let all: Vec<&Stand> = stands(field).collect();
        for (i, one) in all.iter().enumerate() {
            for other in &all[i + 1..] {
                let gap = distance(one.point, other.point);
                assert!(
                    gap >= STANDS_APART_DM,
                    "{code}: {gap} dm: {one:?} {other:?}"
                );
            }
            for &line in field.taxiways().lines() {
                let gap = from_line(one.point, line);
                assert!(gap >= STAND_CLEAR_DM, "{code}: {gap} dm: {one:?} {line:?}");
            }
        }
    });
}

#[test]
fn taxi_lines_are_clear_of_the_buildings() {
    for (preset, airport) in Preset::REAL.into_iter().zip(LAYOUTS) {
        let scene = Scene::of(preset);
        for &line in scene.field().unwrap().taxiways().lines() {
            for block in airport.buildings() {
                assert!(
                    !inside(&block.corners, line.0),
                    "{}: a taxiway in {block:?}",
                    airport.code
                );
                let gap = sides(&block.corners).map(|side| apart(side, line)).min();
                assert!(
                    gap.unwrap() >= BUILDING_CLEAR_DM,
                    "{}: {gap:?} dm: {line:?} {block:?}",
                    airport.code
                );
            }
        }
    }
}

#[test]
fn queues_and_parking_are_off_the_runways_and_no_two_planes_share_a_place() {
    every_airport(|code, scene, field| {
        for (e, end) in scene.ends.iter().enumerate() {
            let places: Vec<Point> = (1..=40).map(|k| field.queue_place(e, k).0).collect();
            for (i, &place) in places.iter().enumerate() {
                assert_eq!(
                    scene.runways_under(place).count(),
                    0,
                    "{code}: place {} for {} is on a runway",
                    i + 1,
                    end.name
                );
                for &other in &places[i + 1..] {
                    assert!(
                        distance(place, other) >= 30 * DM_PER_M,
                        "{code}: two places of {} at {place:?} and {other:?}",
                        end.name
                    );
                }
            }
        }
        let spots: Vec<Stand> = (0..40).map(|i| field.spot(i)).collect();
        for (i, spot) in spots.iter().enumerate() {
            let under = scene.runways_under(spot.point).count();
            assert_eq!(under, 0, "{code}: spot {i} is on a runway");
            for other in &spots[i + 1..] {
                assert!(distance(spot.point, other.point) >= 70 * DM_PER_M, "{code}");
            }
        }
        for spot in field.parking() {
            for stand in stands(field) {
                let gap = distance(spot.point, stand.point);
                assert!(gap >= STAND_CLEAR_DM, "{code}: {spot:?} {stand:?}");
            }
        }
    });
}

#[test]
fn distances_are_the_mean_ways_in_whole_metres() {
    let scene = Scene::of(Preset::LondonCity);
    let field = scene.field().unwrap();
    let ways = field.taxiways();
    let end = &scene.ends[0];
    let count = i64::try_from(stands(field).count()).unwrap();
    let into: i64 = stands(field)
        .map(|s| length(&ways.route(end.jet_exit, s.access)) + distance(s.access, s.point))
        .sum();
    let out: i64 = stands(field)
        .map(|s| length(&ways.route(s.pushed, end.threshold)))
        .sum();
    let metres = |dm: i64| u32::try_from((dm / count + 5) / 10).unwrap();
    let distances = field.distances(&scene.ends);
    assert!(distances.to_terminals_m[0][0].abs_diff(metres(into)) <= 1);
    assert!(distances.to_ends_m[0][0].abs_diff(metres(out)) <= 1);
    // From one end to the other: 95 m off the runway, 1 508 m beside it and
    // 95 m back on.
    assert_eq!(distances.between_ends_m[0], vec![0, 1_698]);
    assert_eq!(distances.between_ends_m[1], vec![1_698, 0]);
}
