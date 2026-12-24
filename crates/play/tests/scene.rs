//! P3: each preset's scene is inside its bounds, no two stands overlap,
//! nothing that stands still is on a runway, and every taxi line is as long
//! by `x` plus `y` as the engine's taxi time assumes; or, at the midfield
//! airport, keeps to the taxi graph, clear of buildings and runways.

use airport::layout::taxi_ms;
use play::geom::{Point, distance, manhattan, step};
use play::{Preset, Scene};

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
            places.push((
                format!("spot {i} of {}", s.runways[r].name),
                s.spot(r, i).point,
            ));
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
        let s = Scene::of(preset);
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
fn landings_touch_down_where_the_threshold_has_moved_to() {
    for preset in Preset::ALL {
        let (config, s) = preset.open();
        for end in &s.ends {
            let runway = &config.runways[end.runway];
            let moved = i64::from(runway.touchdown_m(end.high)) * 10;
            let along = step(end.threshold, u32::from(end.heading_dd), moved);
            assert_eq!(end.touchdown, along, "{preset:?} {}", end.name);
            assert_eq!(end.touchdown == end.threshold, moved == 0);
            let left = distance(end.touchdown, end.jet_exit);
            assert!(left < distance(end.threshold, end.jet_exit) + 1);
        }
        assert_eq!(
            preset.layout().is_none(),
            config.ground.unwrap().taxi.is_none()
        );
    }
    let heathrow = Preset::Heathrow.config();
    assert!(heathrow.runways.iter().any(|r| r.displaced_m != (0, 0)));
}

/// Whether two places are in the lines for opposite ends of one runway of
/// the midfield airport: only one end is in use at a time, so they may be
/// the same.
fn may_share(s: &Scene, a: &str, b: &str) -> bool {
    let end = |place: &str| {
        let (_, name) = place.split_once(" behind ")?;
        s.end_index(name)
    };
    let opposite = |a: usize, b: usize| a != b && s.ends[a].runway == s.ends[b].runway;
    s.taxi_graph().is_some() && end(a).zip(end(b)).is_some_and(|(a, b)| opposite(a, b))
}

#[test]
fn no_two_places_overlap_and_none_is_on_a_runway() {
    for preset in Preset::INVENTED {
        let s = Scene::of(preset);
        let places = still_places(&s);
        for (i, (a, pa)) in places.iter().enumerate() {
            assert_eq!(
                s.runways_under(*pa).count(),
                0,
                "{preset:?}: {a} is on a runway"
            );
            for (b, pb) in &places[i + 1..] {
                assert!(
                    may_share(&s, a, b) || manhattan(*pa, *pb) >= 400,
                    "{preset:?}: {a} and {b} overlap"
                );
            }
        }
    }
}

#[test]
fn taxi_lines_are_as_long_as_the_engine_assumes() {
    for preset in Preset::ALL {
        let s = Scene::of(preset);
        if s.taxi_graph().is_some() {
            continue;
        }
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
    let engine_ms = taxi_ms(metres(from), metres(to), 0);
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
    let s = Scene::of(Preset::ParallelsAndCrossing);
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

/// Spots for each runway that the lanes of the waiting apron reach.
const SPOTS: usize = 24;

/// Every kind of way a plane takes on the ground of the midfield airport,
/// with the runway ends and centres it may touch.
fn midfield_routes(s: &Scene) -> Vec<(String, Vec<Point>, Vec<Point>)> {
    let mut routes = Vec::new();
    let gates = u16::try_from(s.terminals[0].stands.len()).unwrap();
    let spots = SPOTS;
    let places = 18;
    let exits = s.ends.iter().flat_map(|end| {
        let runway = &s.runways[end.runway];
        [end.exit, end.jet_exit].map(|exit| (end.runway, runway, exit))
    });
    for (r, runway, exit) in exits {
        for i in 0..spots {
            let to_spot = s.route_to_spot(exit, r, i);
            routes.push((format!("{} to spot {i}", runway.name), to_spot, vec![exit]));
        }
        for gate in 1..=gates {
            let to_gate = s.route_to_gate(exit, r, 0, gate);
            routes.push((
                format!("{} to gate {gate}", runway.name),
                to_gate,
                vec![exit],
            ));
            for i in 0..spots {
                let lane = s.spot(r, i).access;
                let to_gate = s.route_to_gate(lane, r, 0, gate);
                routes.push((format!("spot {i} to gate {gate}"), to_gate, vec![]));
            }
        }
    }
    let stands = (1..=gates).map(|g| (format!("gate {g}"), s.gate_stand(0, g)));
    let remote = (0..s.remote_stands.len()).map(|i| (format!("stand {i}"), s.remote_stand(i)));
    let mut starts: Vec<(String, Point)> = stands
        .chain(remote)
        .map(|(name, stand)| (name, *s.way_out(&stand, 0).last().unwrap()))
        .collect();
    for (e, end) in s.ends.iter().enumerate() {
        starts.extend((0..places).map(|k| (format!("{} place {k}", end.name), s.line_place(e, k))));
    }
    for (e, end) in s.ends.iter().enumerate() {
        for k in 0..places {
            for (name, from) in &starts {
                routes.push((
                    format!("{name} to {} place {k}", end.name),
                    s.route_to_line(*from, e, k),
                    vec![*from, end.threshold],
                ));
            }
        }
        for k in 1..places {
            let up = s.route_along_line(s.line_place(e, k), e, k - 1);
            routes.push((
                format!("up {} to {}", end.name, k - 1),
                up,
                vec![end.threshold],
            ));
        }
    }
    routes
}

/// Points along `route` at most 5 m apart, its ends included.
fn walk(route: &[Point]) -> Vec<Point> {
    let mut points = vec![route[0]];
    for w in route.windows(2) {
        let steps = manhattan(w[0], w[1]) / 50 + 1;
        points.extend((1..=steps).map(|i| {
            (
                w[0].0 + (w[1].0 - w[0].0) * i / steps,
                w[0].1 + (w[1].1 - w[0].1) * i / steps,
            )
        }));
    }
    points
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn midfield_routes_keep_to_the_graph_and_off_the_runways() {
    let s = Scene::of(Preset::MidfieldTerminal);
    let taxi = s.taxi_graph().unwrap();
    let stands: Vec<Point> = (0..s.terminals[0].stands.len())
        .map(|i| s.terminals[0].stands[i].point)
        .chain(
            (0..s.runways.len())
                .flat_map(|r| (0..SPOTS).map(move |i| (r, i)))
                .map(|(r, i)| s.spot(r, i).point),
        )
        .collect();
    for (name, route, allowed) in midfield_routes(&s) {
        // Only the last few metres into a stand or a spot leave the graph.
        let on_graph = if stands.contains(route.last().unwrap()) {
            &route[..route.len() - 1]
        } else {
            &route[..]
        };
        for leg in on_graph.windows(2) {
            assert!(
                leg[0].0 == leg[1].0 || leg[0].1 == leg[1].1,
                "{name}: {leg:?}"
            );
        }
        for p in walk(on_graph) {
            assert!(taxi.contains(p), "{name} leaves the graph at {p:?}");
        }
        for p in walk(&route) {
            if s.runways_under(p).next().is_some() {
                assert!(
                    allowed.iter().any(|a| manhattan(*a, p) <= 225),
                    "{name} is on a runway at {p:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_spot_past_the_lanes_can_be_reached_and_left_at_any_moment() {
    let s = Scene::of(Preset::MidfieldTerminal);
    for (r, runway) in s.runways.iter().enumerate() {
        for i in SPOTS..SPOTS + 40 {
            let spot = s.spot(r, i);
            for p in walk(&s.route_to_spot(runway.centre, r, i)) {
                let from = s.backs_out_to(p, &spot).unwrap_or(p);
                assert!(from == p || from == spot.access, "spot {i} from {p:?}");
                let route = s.route_to_gate(from, r, 0, 60);
                assert!(
                    route
                        .windows(2)
                        .all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1),
                    "spot {i} from {p:?}: {route:?}"
                );
            }
        }
    }
}

#[test]
fn no_taxi_line_passes_close_to_a_building() {
    let s = Scene::of(Preset::MidfieldTerminal);
    assert_eq!(s.buildings.len(), 6);
    let near = |building: &play::scene::Building, p: Point| {
        let (low, high) = (building.corners[0], building.corners[2]);
        (p.0.clamp(low.0, high.0), p.1.clamp(low.1, high.1))
    };
    for line in s.taxi_lines() {
        assert_eq!(line.len(), 2, "each edge once");
        for p in walk(&line) {
            for b in &s.buildings {
                assert!(
                    play::geom::distance(p, near(b, p)) >= 450,
                    "{p:?} is close to the {:?}",
                    b.kind
                );
            }
        }
    }
    for stand in &s.terminals[0].stands {
        for b in &s.buildings {
            let p = stand.point;
            assert!(
                play::geom::distance(p, near(b, p)) >= 450,
                "{p:?} is too close"
            );
        }
    }
}

#[test]
fn the_midfield_layout_matches_the_plan() {
    let s = Scene::of(Preset::MidfieldTerminal);
    let place = |end: &str, k| {
        let e = s.end_index(end).unwrap();
        (s.line_place(e, k), s.line_heading(e, k))
    };
    assert_eq!(place("27R", 0), ((19_500, 7_000), 2_700));
    assert_eq!(place("27R", 1), ((19_500, 5_900), 900));
    assert_eq!(place("27R", 4), ((16_500, 5_900), 900));
    assert_eq!(place("09R", 1), ((-18_300, -5_900), 2_700));
    // Jets turn off three quarters of the way down: 975 m past the middle
    // of 09L/27R and 915 m past that of 09R/27L, each on its own link.
    let exits = |end: &str| {
        let end = &s.ends[s.end_index(end).unwrap()];
        (end.jet_exit, end.exit)
    };
    assert_eq!(exits("09L"), ((9_750, 7_000), (0, 7_000)));
    assert_eq!(exits("27R"), ((-9_750, 7_000), (0, 7_000)));
    assert_eq!(exits("09R"), ((9_150, -7_000), (0, -7_000)));
    assert_eq!(exits("27L"), ((-9_150, -7_000), (0, -7_000)));
    assert_eq!(
        s.route_to_gate((9_750, 7_000), 0, 0, 1)[..2],
        [(9_750, 7_000), (9_750, 5_900)]
    );
    // Off 09L/27R at (0, 700 m) to gate 1, 75 m west of the middle pier at
    // y = 95 m: down the exit, west to the lane at x = -170 m, down it and
    // in.
    assert_eq!(
        s.route_to_gate(s.runways[0].centre, 0, 0, 1),
        vec![
            (0, 7_000),
            (0, 5_900),
            (-1_700, 5_900),
            (-1_700, 950),
            (-750, 950)
        ]
    );
}
