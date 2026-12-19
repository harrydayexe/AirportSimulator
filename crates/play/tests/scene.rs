//! P3: each preset's scene is inside its bounds, no two stands overlap,
//! nothing that stands still is on a runway, and every taxi line is as long
//! by `x` plus `y` as the engine's taxi time assumes.

use airport::layout::taxi_ms;
use play::geom::{Point, manhattan};
use play::{Preset, Scene};

fn scene(preset: Preset) -> Scene {
    Scene::new(&preset.config(), preset.stand_cap())
}

/// Every place a plane stands still or holds in line.
fn still_places(s: &Scene) -> Vec<(String, Point)> {
    let mut places = Vec::new();
    for t in &s.terminals {
        for (i, stand) in t.stands.iter().enumerate() {
            places.push((format!("{} gate {}", t.name, i + 1), stand.point));
        }
    }
    for (i, stand) in s.remote_stands.iter().enumerate() {
        places.push((format!("remote stand {i}"), stand.point));
    }
    for r in 0..s.runways.len() {
        for i in 0..64 {
            places.push((format!("spot {i} of {}", s.runways[r].name), s.spot(r, i)));
        }
    }
    for e in 0..s.ends.len() {
        for k in 1..24 {
            places.push((
                format!("place {k} behind {}", s.ends[e].name),
                s.line_place(e, k),
            ));
        }
    }
    places
}

#[test]
fn everything_lies_inside_the_bounds() {
    for preset in Preset::ALL {
        let s = scene(preset);
        for r in &s.runways {
            assert!(s.bounds.contains(r.low_threshold) && s.bounds.contains(r.high_threshold));
        }
        for e in &s.ends {
            assert!(s.bounds.contains(e.fix), "{preset:?} {}", e.name);
        }
        for t in &s.terminals {
            assert!(t.stands.iter().all(|st| s.bounds.contains(st.pushed)));
        }
        for line in s.taxi_lines() {
            assert!(line.iter().all(|p| s.bounds.contains(*p)), "{preset:?}");
        }
        for dd in (0..3_600).step_by(45) {
            let p = s.edge_point(dd);
            assert!(s.bounds.contains(p), "{preset:?} {dd}");
            assert_eq!(s.nearest_edge(p), p, "{preset:?} {dd}");
        }
    }
}

#[test]
fn no_two_places_overlap_and_none_is_on_a_runway() {
    for preset in Preset::ALL {
        let s = scene(preset);
        let places = still_places(&s);
        for (i, (a, pa)) in places.iter().enumerate() {
            assert_eq!(
                s.runways_under(*pa).count(),
                0,
                "{preset:?}: {a} is on a runway"
            );
            for (b, pb) in &places[i + 1..] {
                assert!(
                    manhattan(*pa, *pb) >= 400,
                    "{preset:?}: {a} and {b} overlap"
                );
            }
        }
    }
}

#[test]
fn taxi_lines_are_as_long_as_the_engine_assumes() {
    for preset in Preset::ALL {
        let s = scene(preset);
        for r in 0..s.runways.len() {
            for t in &s.terminals {
                let line = s.route_from_runway(r, t.point);
                check_line(&line, s.runways[r].centre, t.point);
            }
        }
        for t in &s.terminals {
            for (e, end) in s.ends.iter().enumerate() {
                let line = s.route_to_end(t.point, e, end.threshold);
                check_line(&line, t.point, end.threshold);
            }
        }
    }
}

fn check_line(line: &[Point], from: Point, to: Point) {
    assert_eq!((line[0], *line.last().unwrap()), (from, to));
    let length: i64 = line.windows(2).map(|w| manhattan(w[0], w[1])).sum();
    let metres = |p: Point| (p.0 / 10, p.1 / 10);
    let engine_ms = taxi_ms(metres(from), metres(to));
    // The engine's 15 kt over the line's length in metres, rounded up.
    let line_ms = (u64::try_from(length / 10).unwrap() * 3_600_000).div_ceil(15 * 1_852);
    assert_eq!(line_ms, engine_ms);
    assert!(
        line.windows(2)
            .all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1)
    );
}

#[test]
fn taxi_lines_leave_and_join_runways_at_right_angles() {
    let s = scene(Preset::ParallelsAndCrossing);
    // From 09L/27R's centre (0, 700 m) to T1 (-1 000 m, 0): south first.
    assert_eq!(
        s.route_from_runway(0, s.terminals[0].point),
        vec![(0, 7_000), (0, 0), (-10_000, 0)]
    );
    // From T1 to 27R's threshold (1 950 m, 700 m): east, then north onto it.
    let e = s.end_index("27R").unwrap();
    assert_eq!(
        s.route_to_end(s.terminals[0].point, e, s.ends[e].threshold),
        vec![(-10_000, 0), (19_500, 0), (19_500, 7_000)]
    );
    // From 18/36's centre (500 m, 0) to T2 (1 500 m, 0): straight east.
    assert_eq!(
        s.route_from_runway(2, s.terminals[1].point),
        vec![(5_000, 0), (15_000, 0)]
    );
}
