//! Airports the user designs: every one that can be drawn can be played,
//! and what it says of itself is true.

mod designs;
mod shapes;

use airport::layout::{self, Relation};
use play::demand::{TrafficLevel, traffic_words};
use play::design::{Design, DesignRunway, LEAST_APART_M, TerminalPlan};
use play::field::Field;
use play::geom::{DM_PER_M, Point, crossing, distance};
use play::surprise::SurpriseLevel;
use play::view::Layout;
use play::{Session, SessionOptions, Site};
use shapes::{apart, from_line, inside, sides};

const DESIGNS: u64 = 300;

fn runway(along_m: i32, out_m: i32, length_m: i32) -> DesignRunway {
    DesignRunway {
        along_m,
        out_m,
        length_m,
    }
}

fn dm(east_m: i64, north_m: i64) -> Point {
    (east_m * DM_PER_M, north_m * DM_PER_M)
}

fn outs(design: &Design) -> Vec<i32> {
    design.runways().map(|r| r.out_m).collect()
}

#[test]
fn the_page_opens_on_a_medium_terminal_with_one_runway() {
    // Piers of 8 stands a side are 2 x 45 + 7 x 75 = 615 m long. Half that,
    // 82 m to the taxiway, 90 m to the next and 187 m to the runway come to
    // 666 m, or 670 m on the grid.
    let design = Design::default();
    assert_eq!(design.terminal(), TerminalPlan::MediumWide);
    assert_eq!(design.code(), "medium-wide/0.670.3000");
    assert_eq!(design.words(), "48 gates and 1 runway");
}

#[test]
fn a_runway_is_drawn_where_the_pointer_went_or_as_near_as_it_may_be() {
    let design = Design::default();
    let drawn = |from, to| design.drawn(from, to).unwrap().code();
    assert_eq!(
        drawn(dm(-1_210, -900), dm(1_180, -870)),
        "medium-wide/0.670.3000/0.-900.2400"
    );
    // On the terminal it moves out to 670 m, and 1 000 m beyond the other
    // runway to 1 040 m.
    assert_eq!(
        drawn(dm(1_500, -100), dm(-1_500, -100)),
        "medium-wide/0.670.3000/0.-670.3000"
    );
    assert_eq!(
        drawn(dm(0, 1_670), dm(5_000, 1_670)),
        "medium-wide/1500.1710.4000/0.670.3000"
    );
    // A press without a drag draws the shortest there is.
    assert_eq!(
        drawn(dm(0, -900), dm(0, -900)),
        "medium-wide/0.670.3000/0.-900.1500"
    );
}

#[test]
fn an_airport_has_one_to_four_runways_and_two_a_side() {
    let mut design = Design::default();
    assert!(design.without(0).is_err());
    for (north, count) in [(1_800, 2), (2_400, 3), (-2_000, 4)] {
        design = design.drawn(dm(-1_000, north), dm(1_000, north)).unwrap();
        assert_eq!(design.runways().count(), count);
    }
    // The third had no room in the north, so it went south.
    assert_eq!(outs(&design), [1_800, 670, -670, -2_000]);
    assert!(design.drawn(dm(0, 0), dm(2_000, 0)).is_err());
    assert_eq!(outs(&design.without(1).unwrap()), [1_800, -670, -2_000]);
}

#[test]
fn stretching_a_runway_leaves_its_other_end_where_it_was() {
    let far = Design::parse("small-long/1500.750.1500").unwrap();
    for (eastern, to, code) in [
        (true, 3_000, "small-long/1500.750.1500"),
        (false, 0, "small-long/1100.750.2300"),
    ] {
        let stretched = far.stretched(0, eastern, dm(to, 0)).unwrap();
        assert_eq!(stretched.code(), code);
    }
    let design = Design::default();
    let east = design.stretched(0, true, dm(1_020, 0)).unwrap();
    assert_eq!(east.code(), "medium-wide/-250.670.2500");
    let west = design.stretched(0, false, dm(-900, 9_999)).unwrap();
    assert_eq!(west.code(), "medium-wide/300.670.2400");
}

#[test]
fn a_bigger_terminal_moves_the_runways_out_of_its_way() {
    let small = Design::of(
        TerminalPlan::SmallWide,
        &[runway(0, 560, 2_000), runway(0, 1_600, 2_000)],
    );
    let large = small.unwrap().with_terminal(TerminalPlan::MediumLong);
    assert_eq!(outs(&large), [1_860, 820]);
}

#[test]
fn what_is_taken_is_where_a_runway_may_not_go() {
    let bands = |moving| {
        let in_metres = |(south, north)| (south / DM_PER_M, north / DM_PER_M);
        let taken = Design::default().taken(moving);
        taken.into_iter().map(in_metres).collect::<Vec<_>>()
    };
    // The terminal takes 660 m each way, and the runway 1 030 m each way
    // from 670 m.
    assert_eq!(bands(None), [(-660, 1_700)]);
    assert_eq!(bands(Some(0)), [(-660, 660)]);
}

#[test]
fn an_address_leads_back_to_its_airport_and_a_bad_one_nowhere() {
    for seed in 0..DESIGNS {
        let design = designs::random(seed);
        assert_eq!(Design::parse(&design.code()), Ok(design));
    }
    for bad in [
        "",
        "medium-wide",
        "huge/0.670.3000",
        "medium-wide/0.660.3000",
        "medium-wide/0.675.3000",
        "medium-wide/0.670.9000",
        "medium-wide/0.670.3000.1",
        "medium-wide/0.670",
        "medium-wide/0.670.3000/",
        "medium-wide/0.670.3000/0.1700.3000",
        "medium-wide/0.99999999999.3000",
        "medium-wide/0.-2147483648.3000",
        "large-long/0.750.3000/0.1790.3000/0.-750.3000/0.-1790.3000/0.0.3000",
    ] {
        assert!(Design::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn traffic_goes_by_the_terminal_and_planes_by_the_longest_runway() {
    let of = |code| Design::parse(code).unwrap();
    let one = of("large-wide/0.670.3000");
    let three = of("large-wide/0.1710.2500/0.670.3000/0.-670.3000");
    for design in [one, three] {
        let words = traffic_words(design.into(), TrafficLevel::Normal);
        assert_eq!(words, "Normal, 800 arrivals a day");
        assert_eq!(
            design.planes_words(),
            "Long enough for every plane that comes here"
        );
    }
    let short = of("medium-wide/0.670.2000");
    assert_eq!(
        short.planes_words(),
        "Long enough only for planes up to the Airbus A320"
    );
    let words = traffic_words(short.into(), TrafficLevel::Normal);
    assert_eq!(words, "Normal, 450 arrivals a day");
}

#[test]
fn something_can_land_on_the_shortest_runway_at_every_terminal() {
    for plan in TerminalPlan::ALL {
        let mut design = Design::default().with_terminal(plan);
        design = design.stretched(0, true, dm(-9_000, 0)).unwrap();
        assert!(design.code().ends_with(".1500"), "{}", design.code());
        assert!(!design.demand(TrafficLevel::Normal).mix.is_empty());
        assert!(design.planes_words().contains("only for planes up to"));
    }
}

#[test]
fn no_runway_affects_another() {
    for seed in 0..DESIGNS {
        let design = designs::random(seed);
        let (config, _) = Site::from(design).open();
        let masks = config.validate().unwrap();
        let count = config.runways.len();
        let relations = layout::relations(&config.runways, &masks);
        for a in 0..count {
            for b in (0..count).filter(|&b| b != a) {
                let tie = relations[a * count + b];
                assert_eq!(tie, Relation::Independent, "{}", design.code());
            }
        }
        for pair in outs(&design).windows(2) {
            assert!(pair[0] - pair[1] >= LEAST_APART_M, "{}", design.code());
        }
    }
}

#[test]
fn everything_on_the_ground_is_clear_of_everything_else() {
    for seed in 0..DESIGNS {
        let design = designs::random(seed);
        let code = design.code();
        let scene = Site::from(design).scene();
        let field = scene.field().unwrap();
        let lines = field.taxiways().lines();
        let stands: Vec<Point> = field.stands().iter().flatten().map(|s| s.point).collect();
        for &stand in &stands {
            let near = lines.iter().map(|&l| from_line(stand, l)).min();
            assert!(near.unwrap() >= 62 * DM_PER_M, "{code}: {stand:?}");
        }
        for spot in field.parking() {
            let near = stands.iter().map(|&s| distance(s, spot.point)).min();
            assert!(near.unwrap() >= 62 * DM_PER_M, "{code}: {spot:?}");
        }
        for &line in lines {
            for block in &scene.buildings {
                let gap = sides(&block.corners).map(|side| apart(side, line)).min();
                assert!(!inside(&block.corners, line.0), "{code}: {line:?}");
                assert!(gap.unwrap() >= 40 * DM_PER_M, "{code}: {line:?} {block:?}");
            }
            for r in &scene.runways {
                let on = crossing(line.0, line.1, r.low_threshold, r.high_threshold);
                let across = on.is_some_and(|p| {
                    distance(p, line.0) > 2 * DM_PER_M && distance(p, line.1) > 2 * DM_PER_M
                });
                assert!(!across, "{code}: {line:?} crosses {}", r.name);
            }
        }
        check_queues(&code, &scene, field);
    }
}

/// No place in a queue or in the overflow parking is on a runway, and no
/// two of them are the same.
fn check_queues(code: &str, scene: &play::Scene, field: &Field) {
    let clear = |places: &[Point], least: i64| {
        for (i, &place) in places.iter().enumerate() {
            assert_eq!(scene.runways_under(place).count(), 0, "{code}: {place:?}");
            for &other in &places[i + 1..] {
                assert!(distance(place, other) >= least, "{code}: {place:?}");
            }
        }
    };
    for e in 0..scene.ends.len() {
        let queue: Vec<Point> = (1..=40).map(|k| field.queue_place(e, k).0).collect();
        clear(&queue, 30 * DM_PER_M);
    }
    let spots: Vec<Point> = (0..40).map(|i| field.spot(i).point).collect();
    clear(&spots, 70 * DM_PER_M);
}

/// That nothing going between a gate and runway `r` of `scene`, for the wind
/// that favours its end `e`, passes the first eight places of the queue for
/// that end of runway `inner`. A runway's own departures are in its queue.
fn check_queue_is_passed(code: &str, scene: &play::Scene, (r, inner): (usize, usize), e: usize) {
    let field = scene.field().unwrap();
    let place = |k| field.queue_place(2 * inner + e, k).0;
    let queue: Vec<Point> = (1..=8).map(place).collect();
    let end = &scene.ends[2 * r + e];
    for gate in (1..).take(field.stands()[0].len()) {
        let way_out = scene.way_out(&scene.gate_stand(0, gate), 0);
        let mut ways = vec![scene.route_to_gate(end.jet_exit, r, 0, gate)];
        if r != inner {
            ways.push(scene.route_to_line(*way_out.last().unwrap(), 2 * r + e, 1));
        }
        for leg in ways.iter().flat_map(|way| way.windows(2)) {
            for &place in &queue {
                assert!(
                    from_line(place, (leg[0], leg[1])) >= 40 * DM_PER_M,
                    "{code}, gate {gate}, {}: {place:?} is on the way",
                    end.name
                );
            }
        }
    }
}

#[test]
fn planes_pass_the_queue_for_the_nearest_runway() {
    let offset = [
        "large-wide/0.1710.3000/800.670.3000",
        "small-long/1500.1790.1500/-1500.750.1500",
    ];
    let designs = offset.map(|code| Design::parse(code).unwrap());
    for design in designs.into_iter().chain((0..40).map(designs::random)) {
        let scene = Site::from(design).scene();
        let outs = outs(&design);
        for r in 0..outs.len() {
            let beside = (0..outs.len()).filter(|&i| (outs[i] > 0) == (outs[r] > 0));
            let inner = beside.min_by_key(|&i| outs[i].abs()).unwrap();
            for e in [0, 1] {
                check_queue_is_passed(&design.code(), &scene, (r, inner), e);
            }
        }
    }
}

#[test]
fn what_is_drawn_before_a_session_is_what_the_session_draws() {
    for seed in 0..10 {
        let site = Site::from(designs::random(seed));
        let session = Session::new(SessionOptions {
            site,
            ..SessionOptions::default()
        });
        let layout = Layout::of(&site.scene());
        assert_eq!(layout, session.layout());
        assert!(layout.surroundings.is_none());
    }
}

/// How many planes divert over a calm day at `code`.
fn diverted(code: &str) -> u64 {
    let mut session = Session::new(SessionOptions {
        site: Design::parse(code).unwrap().into(),
        surprises: SurpriseLevel::Off,
        ..SessionOptions::default()
    });
    session.skip(24 * 60);
    session.stats().diverted
}

const ONE_TO_FOUR: [&str; 4] = [
    "/0.670.3000",
    "/0.670.3000/0.-670.3000",
    "/0.1710.3000/0.670.3000/0.-670.3000",
    "/0.1710.3000/0.670.3000/0.-670.3000/0.-1710.3000",
];

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_terminal_needs_enough_runways() {
    assert_eq!(diverted("small-wide/0.560.3000"), 0);
    for (i, runways) in ONE_TO_FOUR.iter().enumerate() {
        assert_eq!(diverted(&format!("medium-wide{runways}")), 0);
        let large = diverted(&format!("large-wide{runways}"));
        assert_eq!(large > 0, i == 0, "large with {} runways", i + 1);
    }
}
