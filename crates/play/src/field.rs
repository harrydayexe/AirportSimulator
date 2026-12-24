//! The ground of a real airport, worked out from [`crate::airports`]:
//! taxiways in any direction and the shortest way along them, the stands
//! and where planes push back to, the queues for take-off, the spots where
//! planes wait for a gate, and how far apart it all is.

use std::collections::{BTreeMap, BTreeSet};

use airport::config::TaxiTable;

use crate::airports::{AirportData, Berth, ROUND_CORNERS, Row};
use crate::geom::{
    DM_PER_M, Point, box_round, crossing, distance, heading_dd, nearest_on, step, turn,
};
use crate::scene::{EndGeom, RunwayGeom, Stand};

/// How near two things must be to be joined.
const JOIN_DM: i64 = 6 * DM_PER_M;
/// How far off a line a point may be from rounding alone.
const ON_LINE_DM: i64 = 2;
/// How much longer a way seems for each piece of it that is on a runway,
/// so that planes go round the end when that is not much further.
const RUNWAY_DETOUR_DM: i64 = 700 * DM_PER_M;
/// The least distance from a stand back to where a plane is pushed.
const PUSHBACK_LEAST_DM: i64 = 60 * DM_PER_M;
/// The least distance from a spot where a plane waits for a gate back to
/// its taxi line.
const SPOT_LEAST_DM: i64 = 20 * DM_PER_M;
/// How many places a row of parking goes on for past its end.
const SPOTS_BEYOND: i64 = 4;
/// How far behind a stand its taxi line is looked for.
const PUSHBACK_MOST_DM: i64 = 500 * DM_PER_M;
/// The gap between places in the queues for take-off.
const QUEUE_SPACING_DM: i64 = 80 * DM_PER_M;
/// How far from the middle of every runway a plane in a queue stops.
const CLEAR_OF_RUNWAY_DM: i64 = 75 * DM_PER_M;
/// How far a plane that waits past the marked spots is from everything else.
const ROOM_DM: i64 = 70 * DM_PER_M;
/// How far the paved ground goes past the middle of a parked plane.
const PAVED_DM: i64 = 45 * DM_PER_M;
/// How much further out the corners of a round apron are than what it is to
/// reach, as its sides cut inside them.
const ROUND_PAVED_DM: i64 = 5 * DM_PER_M;
/// How finely the start of a queue is chosen.
const QUEUE_STEP_DM: i64 = DM_PER_M;

/// A piece of taxiway between two neighbouring joins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Link {
    ends: (usize, usize),
    length: i64,
    on_runway: bool,
}

/// A place on the taxiways: a point of one piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    link: usize,
    point: Point,
}

/// How far something is: what decides the way, then its real length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Far {
    cost: i64,
    length: i64,
}

impl Far {
    fn and(self, further: Self) -> Self {
        Self {
            cost: self.cost + further.cost,
            length: self.length + further.length,
        }
    }
}

/// How a join is reached: how far it is, and the join before it if any.
type Reached = BTreeMap<usize, (Far, Option<usize>)>;

/// Taxiways in any direction, joined wherever they meet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taxiways {
    lines: Vec<(Point, Point)>,
    joins: Vec<Point>,
    links: Vec<Link>,
    links_at: Vec<Vec<usize>>,
    runways: Vec<[Point; 4]>,
}

/// Whether the line from `a` to `b` touches the shape with `corners`.
fn touches(corners: &[Point; 4], a: Point, b: Point) -> bool {
    assert!(a != b, "touches: no line at {a:?}");
    let sides = (0..4).map(|i| (corners[i], corners[(i + 1) % 4]));
    let inside = |p: Point| {
        let left = |(from, to): (Point, Point)| {
            let along = (i128::from(to.0 - from.0), i128::from(to.1 - from.1));
            let off = (i128::from(p.0 - from.0), i128::from(p.1 - from.1));
            along.0 * off.1 - along.1 * off.0 <= 0
        };
        sides.clone().all(left)
    };
    inside(a) || inside(b) || sides.clone().any(|(c, d)| crossing(a, b, c, d).is_some())
}

/// The corners of a runway's surface, clockwise.
fn surface(runway: &RunwayGeom) -> [Point; 4] {
    let ahead = u32::from(runway.heading_dd);
    let right = u32::from(turn(runway.heading_dd, 900));
    let half = runway.width_dm / 2;
    assert!(half > 0, "surface: {} has no width", runway.name);
    let beyond = |from: Point, dm: i64, side: i64| step(step(from, ahead, dm), right, side);
    [
        beyond(runway.high_threshold, DM_PER_M, -half),
        beyond(runway.high_threshold, DM_PER_M, half),
        beyond(runway.low_threshold, -DM_PER_M, half),
        beyond(runway.low_threshold, -DM_PER_M, -half),
    ]
}

/// The known point within [`JOIN_DM`] of `p`, the nearest if there are
/// several, or `p` itself, known from now on.
fn settle(known: &mut Vec<Point>, p: Point) -> Point {
    let near = known
        .iter()
        .copied()
        .map(|k| (distance(k, p), k))
        .filter(|&(gap, _)| gap <= JOIN_DM)
        .min();
    if let Some((_, k)) = near {
        return k;
    }
    known.push(p);
    assert!(known.contains(&p), "settle: {p:?} forgotten");
    p
}

/// Every point where `lines[i]` meets another, its own ends included, in
/// order along it.
fn joins_of(lines: &[(Point, Point)], i: usize) -> Vec<Point> {
    let (a, b) = lines[i];
    let mut joins = BTreeSet::from([a, b]);
    for (j, &(c, d)) in lines.iter().enumerate() {
        if j == i {
            continue;
        }
        let near =
            |p: Point, (from, to): (Point, Point)| distance(p, nearest_on(from, to, p)) <= JOIN_DM;
        let ends: Vec<Point> = [c, d]
            .into_iter()
            .filter(|&p| near(p, (a, b)))
            .chain([a, b].into_iter().filter(|&p| near(p, (c, d))))
            .collect();
        let cross =
            crossing(a, b, c, d).filter(|&p| ends.iter().all(|&end| distance(p, end) > JOIN_DM));
        joins.extend(ends);
        joins.extend(cross);
    }
    let mut ordered: Vec<Point> = joins.into_iter().collect();
    ordered.sort_by_key(|&p| (distance(a, nearest_on(a, b, p)), p != a, p == b, p));
    assert!(
        ordered.first() == Some(&a) && ordered.last() == Some(&b),
        "joins_of: {a:?} to {b:?} is out of order"
    );
    ordered
}

impl Taxiways {
    /// The taxiways of `lines`, whose ends move onto any of `anchors` near
    /// them, and which cross `runways`.
    ///
    /// # Panics
    /// If some line cannot be reached from another.
    #[must_use]
    pub fn new(lines: &[(Point, Point)], anchors: &[Point], runways: &[RunwayGeom]) -> Self {
        let mut known = anchors.to_vec();
        let lines: Vec<(Point, Point)> = lines
            .iter()
            .map(|&(a, b)| (settle(&mut known, a), settle(&mut known, b)))
            .collect();
        assert!(
            !lines.is_empty() && lines.iter().all(|(a, b)| a != b),
            "Taxiways: a line with no length"
        );
        let mut ways = Self {
            joins: Vec::new(),
            links: Vec::new(),
            links_at: Vec::new(),
            runways: runways.iter().map(surface).collect(),
            lines,
        };
        let mut index: BTreeMap<Point, usize> = BTreeMap::new();
        let mut linked: BTreeSet<(usize, usize)> = BTreeSet::new();
        for i in 0..ways.lines.len() {
            let along: Vec<usize> = joins_of(&ways.lines, i)
                .into_iter()
                .map(|p| {
                    *index.entry(p).or_insert_with(|| {
                        ways.joins.push(p);
                        ways.links_at.push(Vec::new());
                        ways.joins.len() - 1
                    })
                })
                .collect();
            for pair in along.windows(2) {
                let ends = (pair[0].min(pair[1]), pair[0].max(pair[1]));
                if ends.0 == ends.1 || !linked.insert(ends) {
                    continue;
                }
                let (a, b) = (ways.joins[ends.0], ways.joins[ends.1]);
                ways.links_at[ends.0].push(ways.links.len());
                ways.links_at[ends.1].push(ways.links.len());
                ways.links.push(Link {
                    ends,
                    length: distance(a, b).max(1),
                    on_runway: ways.on_runway(a, b),
                });
            }
        }
        let start = Place {
            link: 0,
            point: ways.joins[ways.links[0].ends.0],
        };
        let reached = ways.explore(start, None, &BTreeSet::new());
        let lost = (0..ways.joins.len()).find(|join| !reached.contains_key(join));
        assert!(
            lost.is_none(),
            "Taxiways: nothing leads to {:?}",
            lost.map(|join| ways.joins[join])
        );
        ways
    }

    /// Every line, by its two ends, in the order given.
    #[must_use]
    pub fn lines(&self) -> &[(Point, Point)] {
        &self.lines
    }

    fn on_runway(&self, a: Point, b: Point) -> bool {
        a != b && self.runways.iter().any(|corners| touches(corners, a, b))
    }

    /// How far `a` is from `b`, both on piece `link`.
    fn along(&self, link: usize, a: Point, b: Point) -> Far {
        let length = distance(a, b);
        let link = &self.links[link];
        let whole = length + ON_LINE_DM >= link.length;
        let on_runway = length > 0 && link.on_runway && (whole || self.on_runway(a, b));
        assert!(
            length <= link.length + 2 * ON_LINE_DM,
            "Taxiways: {a:?} to {b:?} is longer than its piece"
        );
        Far {
            cost: length + if on_runway { RUNWAY_DETOUR_DM } else { 0 },
            length,
        }
    }

    /// The place on the taxiways nearest `p`: `p` itself if it is on one.
    fn nearest(&self, p: Point) -> Place {
        let (gap, link, on) = self
            .links
            .iter()
            .enumerate()
            .map(|(i, link)| {
                let on = nearest_on(self.joins[link.ends.0], self.joins[link.ends.1], p);
                (distance(p, on), i, on)
            })
            .min()
            .expect("taxiways have pieces");
        assert!(gap >= 0, "Taxiways: {p:?} is {gap} dm away");
        Place {
            link,
            point: if gap <= ON_LINE_DM { p } else { on },
        }
    }

    /// Whether `p` lies on a taxiway, but for rounding.
    #[must_use]
    pub fn contains(&self, p: Point) -> bool {
        self.nearest(p).point == p
    }

    /// Dijkstra's algorithm from `from` to every join or, given one, to as
    /// many as settle the way to `until`, passing none of `avoid`.
    fn explore(&self, from: Place, until: Option<Place>, avoid: &BTreeSet<usize>) -> Reached {
        let mut best = Reached::new();
        let mut open: BTreeSet<(Far, usize)> = BTreeSet::new();
        let ends = self.links[from.link].ends;
        for join in [ends.0, ends.1] {
            if avoid.contains(&join) {
                continue;
            }
            let far = self.along(from.link, from.point, self.joins[join]);
            best.insert(join, (far, None));
            open.insert((far, join));
        }
        let mut settled: BTreeSet<usize> = BTreeSet::new();
        while let Some((far, join)) = open.pop_first() {
            if best[&join].0 < far || !settled.insert(join) {
                continue;
            }
            let near = until.map(|to| self.links[to.link].ends);
            if near.is_some_and(|(a, b)| settled.contains(&a) && settled.contains(&b)) {
                break;
            }
            for &link in &self.links_at[join] {
                let Link {
                    ends,
                    length,
                    on_runway,
                } = self.links[link];
                let next = if ends.0 == join { ends.1 } else { ends.0 };
                if avoid.contains(&next) {
                    continue;
                }
                let reached = far.and(Far {
                    cost: length + if on_runway { RUNWAY_DETOUR_DM } else { 0 },
                    length,
                });
                if best.get(&next).is_none_or(|&(known, _)| reached < known) {
                    best.insert(next, (reached, Some(join)));
                    open.insert((reached, next));
                }
            }
        }
        assert!(
            [ends.0, ends.1]
                .iter()
                .all(|end| best.contains_key(end) || avoid.contains(end)),
            "Taxiways: a search that never started"
        );
        best
    }

    /// The place nearest `p`, and how far every join is from it.
    fn all_from(&self, p: Point) -> (Place, Reached) {
        let place = self.nearest(p);
        let reached = self.explore(place, None, &BTreeSet::new());
        assert!(!reached.is_empty(), "all_from: nothing joins {p:?}");
        (place, reached)
    }

    /// How far `to` is from `from`, and the join the way there passes last,
    /// if any, once `reached` has been worked out from `from`.
    fn far(&self, from: Place, reached: &Reached, to: Place) -> (Far, Option<usize>) {
        let ends = self.links[to.link].ends;
        let straight =
            (from.link == to.link).then(|| (self.along(to.link, from.point, to.point), None));
        let round = [ends.0, ends.1].into_iter().filter_map(|join| {
            let (far, _) = reached.get(&join)?;
            let last = self.along(to.link, self.joins[join], to.point);
            Some((far.and(last), Some(join)))
        });
        let nearest = straight.into_iter().chain(round).min();
        let (far, last) = nearest.expect("every taxiway can be reached");
        assert!(far.cost >= far.length, "Taxiways: {far:?}");
        (far, last)
    }

    /// The joins a way passes, up to and including `last`.
    fn back_from(&self, reached: &Reached, last: Option<usize>) -> Vec<usize> {
        let mut way = Vec::new();
        let mut at = last;
        while let Some(join) = at {
            way.push(join);
            at = reached[&join].1;
            assert!(way.len() <= self.joins.len(), "Taxiways: a way in circles");
        }
        way.reverse();
        way
    }

    /// The shortest way from `from` to `to`: straight to the nearest point
    /// of any taxiway, along them, and straight off again, as the points
    /// where it turns. Runways are gone round where that is not much
    /// further. Of ways as good as each other, the same one is always taken.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn route(&self, from: Point, to: Point) -> Vec<Point> {
        let (on, off) = (self.nearest(from), self.nearest(to));
        let reached = self.explore(on, Some(off), &BTreeSet::new());
        let (_, last) = self.far(on, &reached, off);
        let mut route = vec![from];
        let along = self.back_from(&reached, last);
        let along = along.into_iter().map(|join| self.joins[join]);
        for p in [on.point].into_iter().chain(along).chain([off.point, to]) {
            push_turn(&mut route, p);
        }
        assert_eq!(route.first(), Some(&from), "Taxiways: starts elsewhere");
        assert_eq!(route.last(), Some(&to), "Taxiways: ends elsewhere");
        route
    }

    /// The first point at least `least` behind a plane at `berth` that is on
    /// a taxiway, if there is one within [`PUSHBACK_MOST_DM`].
    fn behind(&self, berth: Berth, least: i64) -> Option<Point> {
        let back = u32::from(turn(berth.heading_dd, 1_800));
        let far = step(berth.point, back, PUSHBACK_MOST_DM);
        let first = self
            .links
            .iter()
            .map(|link| (self.joins[link.ends.0], self.joins[link.ends.1]))
            .filter_map(|(a, b)| crossing(berth.point, far, a, b))
            .map(|p| (distance(berth.point, p), p))
            .filter(|&(gap, _)| gap >= least)
            .min();
        assert!(
            first.is_none_or(|(gap, _)| gap <= PUSHBACK_MOST_DM),
            "Taxiways: {first:?} is too far back"
        );
        first.map(|(_, p)| p)
    }
}

/// Adds `p` to `route`, dropping the last point if it lies on the straight
/// line to `p` from the one before, but for rounding.
fn push_turn(route: &mut Vec<Point>, p: Point) {
    if route.last() == Some(&p) {
        return;
    }
    if let [.., before, last] = route[..]
        && before != p
        && distance(last, nearest_on(before, p, last)) <= ON_LINE_DM
    {
        route.pop();
    }
    route.push(p);
    assert!(
        route.windows(2).all(|w| w[0] != w[1]),
        "push_turn: a repeated point"
    );
}

/// The ground of one real airport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    code: &'static str,
    grid_deg: u16,
    /// The row of parking that goes on past its marked spots, and where it
    /// starts.
    last_row: (Row, Point),
    ways: Taxiways,
    /// Each runway's middle line.
    middles: Vec<(Point, Point)>,
    stands: Vec<Vec<Stand>>,
    /// The spots marked out for planes that wait for a gate.
    parking: Vec<Stand>,
    /// The corners of each paved area, anticlockwise.
    aprons: Vec<Vec<Point>>,
    /// Behind each runway end, where planes stop and which way they face,
    /// from the end back.
    queues: Vec<Vec<(Point, u16)>>,
}

/// `dm` in whole metres, to the nearest.
fn whole_metres(dm: i64) -> u32 {
    u32::try_from((dm + DM_PER_M / 2) / DM_PER_M).expect("a distance on an airport")
}

fn mean(lengths: &[i64]) -> u32 {
    let count = i64::try_from(lengths.len()).expect("few stands");
    assert!(count > 0, "mean: of nothing");
    whole_metres(lengths.iter().sum::<i64>() / count)
}

/// Place `k` of a row of parking spots, or as many past its end, in the
/// row itself or `behind` rows further from its taxiway.
fn place_in(row: &Row, start: Point, k: i64, behind: i64) -> Berth {
    assert!(k >= 0 && behind >= 0, "place_in: place {k} of row {behind}");
    let nose = u32::from(row.nose_deg) * 10;
    let pitch = row.pitch_m * DM_PER_M;
    let first = step(start, nose, behind * pitch);
    Berth {
        point: step(first, u32::from(row.heading_deg) * 10, k * pitch),
        heading_dd: row.nose_deg * 10,
    }
}

/// The corners of the paved ground round `stands`, which are in a row on
/// `heading`, reaching back to where planes are pushed.
fn paved(heading: u16, stands: &[Stand]) -> Vec<Point> {
    let points: Vec<Point> = stands
        .iter()
        .flat_map(|stand| {
            let round = [0, 900, 1_800, 2_700]
                .map(|side| step(stand.point, u32::from(turn(heading, side)), PAVED_DM));
            round.into_iter().chain([stand.pushed])
        })
        .collect();
    assert!(!points.is_empty(), "paved: no stands");
    box_round(heading, &points)
}

/// The paved ground of `airport`: round each pier, the round terminal and
/// each row of parking, where `at_gate` and `parked` give its stands.
fn aprons_of(
    airport: &AirportData<'_>,
    at_gate: impl Fn(Berth) -> Stand,
    parked: impl Fn(Berth) -> Stand,
) -> Vec<Vec<Point>> {
    let mut aprons: Vec<Vec<Point>> = Vec::new();
    for pier in airport.piers {
        let berths = pier.berths(airport.point(pier.from));
        let stands: Vec<Stand> = berths.into_iter().map(&at_gate).collect();
        aprons.push(paved(pier.heading_deg * 10, &stands));
    }
    if let Some(ring) = airport.ring {
        let centre = airport.point(ring.centre);
        let stands = ring.berths(centre).into_iter().map(&at_gate);
        let furthest = stands.map(|stand| distance(centre, stand.pushed)).max();
        let furthest = furthest.expect("a round terminal has stands");
        let corners = (0..ROUND_CORNERS).map(|k| {
            let round = i32::from(k) * 3_600 / i32::from(ROUND_CORNERS);
            let bearing = u32::from(turn(0, -round));
            step(centre, bearing, furthest + ROUND_PAVED_DM)
        });
        aprons.push(corners.collect());
    }
    for row in airport.parking {
        let stands: Vec<Stand> = (0..row.count)
            .map(|k| parked(place_in(row, airport.point(row.from), k, 0)))
            .collect();
        aprons.push(paved(row.heading_deg * 10, &stands));
    }
    assert!(
        aprons.iter().all(|corners| corners.len() >= 4),
        "aprons_of: ground with no size"
    );
    aprons
}

impl Field {
    /// The ground of `airport`, whose runways are `runways` with the ends
    /// `ends`.
    ///
    /// # Panics
    /// If some of the taxiways, or a runway's end, quarter or centre, cannot
    /// be reached, or a stand has no taxiway behind it.
    #[must_use]
    pub fn new(airport: &AirportData<'_>, runways: &[RunwayGeom], ends: &[EndGeom]) -> Self {
        let anchors: Vec<Point> = ends
            .iter()
            .flat_map(|end| [end.threshold, end.jet_exit])
            .chain(runways.iter().map(|r| r.centre))
            .collect();
        let lines: Vec<(Point, Point)> = airport
            .taxiways
            .iter()
            .flat_map(|way| way.windows(2))
            .map(|ends| (airport.point(ends[0]), airport.point(ends[1])))
            .collect();
        let ways = Taxiways::new(&lines, &anchors, runways);
        for anchor in anchors {
            assert!(
                ways.joins.contains(&anchor),
                "{}: no taxiway at {anchor:?} on a runway",
                airport.code
            );
        }
        let stand = |berth: Berth, least: i64| {
            let pushed = ways.behind(berth, least);
            let pushed =
                pushed.unwrap_or_else(|| panic!("{}: no taxiway behind {berth:?}", airport.code));
            Stand {
                point: berth.point,
                heading_dd: berth.heading_dd,
                pushed,
                access: pushed,
            }
        };
        let stands: Vec<Vec<Stand>> = (0..airport.terminals.len())
            .map(|terminal| {
                let berths = airport.berths(terminal).into_iter();
                berths.map(|b| stand(b, PUSHBACK_LEAST_DM)).collect()
            })
            .collect();
        let parking: Vec<Stand> = airport
            .parking
            .iter()
            .flat_map(|row| (0..row.count).map(|k| place_in(row, airport.point(row.from), k, 0)))
            .map(|berth| stand(berth, SPOT_LEAST_DM))
            .collect();
        assert!(!parking.is_empty(), "{}: nowhere to wait", airport.code);
        let aprons = aprons_of(
            airport,
            |berth| stand(berth, PUSHBACK_LEAST_DM),
            |berth| stand(berth, SPOT_LEAST_DM),
        );
        let last = *airport.parking.last().expect("an airport has parking");
        let mut field = Self {
            code: airport.code,
            grid_deg: airport.grid_deg,
            last_row: (last, airport.point(last.from)),
            middles: runways
                .iter()
                .map(|r| (r.low_threshold, r.high_threshold))
                .collect(),
            stands,
            parking,
            aprons,
            queues: Vec::new(),
            ways,
        };
        field.queues = ends
            .iter()
            .map(|end| {
                let (start, reached) = field.ways.all_from(end.threshold);
                field.queue(end, start, &reached)
            })
            .collect();
        assert_eq!(field.queues.len(), ends.len(), "Field: one queue an end");
        field
    }

    /// Mean distances along the taxiways between the runways' `ends`, where
    /// jets turn off, and the terminals.
    ///
    /// # Panics
    /// If `ends` are not the ones this ground was made with.
    #[must_use]
    pub fn distances(&self, ends: &[EndGeom]) -> TaxiTable {
        assert_eq!(self.queues.len(), ends.len(), "distances: other ends");
        let mut table = TaxiTable {
            to_terminals_m: Vec::new(),
            to_ends_m: vec![Vec::new(); self.stands.len()],
            between_ends_m: Vec::new(),
        };
        for end in ends {
            self.measure(end, ends, &mut table);
        }
        table
    }

    /// Adds how far everything is from `end` to `table`.
    fn measure(&self, end: &EndGeom, ends: &[EndGeom], table: &mut TaxiTable) {
        let ways = &self.ways;
        let (exit, from_exit) = ways.all_from(end.jet_exit);
        let (start, from_start) = ways.all_from(end.threshold);
        let means = |place: Place, reached: &Reached, into: bool| -> Vec<u32> {
            let to_stand = |stand: &Stand| {
                let (far, _) = ways.far(place, reached, ways.nearest(stand.access));
                let nose_in = distance(stand.access, stand.point);
                far.length + if into { nose_in } else { 0 }
            };
            let terminals = self.stands.iter();
            terminals
                .map(|stands| mean(&stands.iter().map(to_stand).collect::<Vec<i64>>()))
                .collect()
        };
        let to_terminals = means(exit, &from_exit, true);
        let to_end = means(start, &from_start, false);
        let between: Vec<u32> = ends
            .iter()
            .map(|other| {
                let place = ways.nearest(other.threshold);
                whole_metres(ways.far(start, &from_start, place).0.length)
            })
            .collect();
        assert_eq!(
            between.len(),
            2 * self.middles.len(),
            "measure: two ends a runway"
        );
        table.to_terminals_m.push(to_terminals);
        for (row, metres) in table.to_ends_m.iter_mut().zip(to_end) {
            row.push(metres);
        }
        table.between_ends_m.push(between);
    }

    /// The queue behind `end`: places every [`QUEUE_SPACING_DM`] of the
    /// shortest way back from it to the nearest gate, and on to the furthest
    /// place that is reached past there, clear of every runway.
    fn queue(&self, end: &EndGeom, start: Place, reached: &Reached) -> Vec<(Point, u16)> {
        let ways = &self.ways;
        let (_, gate, last) = self
            .stands
            .iter()
            .flatten()
            .map(|stand| {
                let place = ways.nearest(stand.access);
                let (far, last) = ways.far(start, reached, place);
                (far, place, last)
            })
            .min_by_key(|&(far, place, _)| (far, place.point))
            .expect("an airport has stands");
        let back = ways.back_from(reached, last);
        let mut way = Vec::new();
        for p in [end.threshold]
            .into_iter()
            .chain(back.iter().map(|&join| ways.joins[join]))
            .chain([gate.point])
            .chain(self.beyond(gate, &back))
        {
            push_turn(&mut way, p);
        }
        let clear = |p: Point| self.clear_of_runways(p);
        let mut places = Vec::new();
        let mut until_next = 0;
        for leg in way.windows(2) {
            let length = distance(leg[0], leg[1]);
            let facing = heading_dd(leg[1], leg[0]);
            let mut along = until_next;
            while along < length {
                let p = step_towards(leg[0], leg[1], along, length);
                let stops = clear(p);
                if stops {
                    places.push((p, facing));
                }
                along += if places.is_empty() {
                    QUEUE_STEP_DM
                } else {
                    QUEUE_SPACING_DM
                };
            }
            until_next = along - length;
        }
        assert!(
            !places.is_empty(),
            "{}: nowhere to queue for {}",
            self.code,
            end.name
        );
        places
    }

    /// The way on from `gate` to the furthest join that can be reached
    /// without touching a runway or passing any of `behind` again.
    fn beyond(&self, gate: Place, behind: &[usize]) -> Vec<Point> {
        let avoid: BTreeSet<usize> = behind.iter().copied().collect();
        let onward = self.ways.explore(gate, None, &avoid);
        let furthest = onward
            .iter()
            .filter(|(_, (far, _))| far.cost == far.length)
            .max_by_key(|&(&join, &(far, _))| (far, join));
        let way = self
            .ways
            .back_from(&onward, furthest.map(|(&join, _)| join));
        assert!(
            way.iter().all(|join| !avoid.contains(join)),
            "Field: a queue in circles"
        );
        way.into_iter().map(|join| self.ways.joins[join]).collect()
    }

    /// Whether a plane that stops at `p` is out of the way of every runway.
    fn clear_of_runways(&self, p: Point) -> bool {
        self.middles
            .iter()
            .all(|&(a, b)| distance(p, nearest_on(a, b, p)) >= CLEAR_OF_RUNWAY_DM)
    }

    /// Its taxiways.
    #[must_use]
    pub fn taxiways(&self) -> &Taxiways {
        &self.ways
    }

    /// The stands of each terminal, gate 1 first.
    #[must_use]
    pub fn stands(&self) -> &[Vec<Stand>] {
        &self.stands
    }

    /// The corners of each paved area, anticlockwise.
    #[must_use]
    pub fn aprons(&self) -> &[Vec<Point>] {
        &self.aprons
    }

    /// The code of the airport it is the ground of.
    #[must_use]
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The way most of its runways run.
    #[must_use]
    pub fn grid_deg(&self) -> u16 {
        self.grid_deg
    }

    /// The spots marked out for planes that wait for a gate.
    #[must_use]
    pub fn parking(&self) -> &[Stand] {
        &self.parking
    }

    /// Where plane `i` waits for a gate: in the marked rows in turn, then on
    /// in the line of the last, and then in more like it further from the
    /// taxiway, wherever there is room.
    ///
    /// # Panics
    /// Never, unless the spot is outside any scene, which would be a bug here.
    #[must_use]
    pub fn spot(&self, i: usize) -> Stand {
        if let Some(&spot) = self.parking.get(i) {
            return spot;
        }
        let (row, start) = &self.last_row;
        let berth = (0..)
            .flat_map(|behind| {
                (0..row.count + SPOTS_BEYOND).map(move |k| place_in(row, *start, k, behind))
            })
            .filter(|berth| self.has_room(berth.point))
            .nth(i - self.parking.len())
            .expect("the ground goes on");
        let behind = self.ways.behind(berth, SPOT_LEAST_DM);
        let access = behind.unwrap_or_else(|| self.ways.nearest(berth.point).point);
        assert!(self.ways.contains(access), "Field: spot {i} is cut off");
        Stand {
            point: berth.point,
            heading_dd: berth.heading_dd,
            pushed: access,
            access,
        }
    }

    /// Whether a plane can wait at `p`, away from every marked spot, stand,
    /// taxiway and runway.
    fn has_room(&self, p: Point) -> bool {
        let apart = |other: Point| distance(p, other) >= ROOM_DM;
        self.clear_of_runways(p)
            && self.parking.iter().all(|spot| apart(spot.point))
            && self.stands.iter().flatten().all(|stand| apart(stand.point))
            && self
                .ways
                .lines()
                .iter()
                .all(|&(a, b)| apart(nearest_on(a, b, p)))
    }

    /// Place `k`, from 1, in the queue behind runway end `e`, and the way a
    /// plane there faces. Past the last place of the way back, the queue goes
    /// straight on, clear of every runway.
    ///
    /// # Panics
    /// If `e` names no end or `k` is 0.
    #[must_use]
    pub fn queue_place(&self, e: usize, k: usize) -> (Point, u16) {
        assert!(k >= 1, "queue_place: the runway's end is not in the queue");
        let places = &self.queues[e];
        if let Some(&place) = places.get(k - 1) {
            return place;
        }
        let &(mut p, facing) = places.last().expect("a queue has places");
        let back = u32::from(turn(facing, 1_800));
        let mut further = k - places.len();
        while further > 0 {
            p = step(p, back, QUEUE_SPACING_DM);
            if self.clear_of_runways(p) {
                further -= 1;
            }
        }
        assert!(self.clear_of_runways(p), "queue_place: {p:?} on a runway");
        (p, facing)
    }

    /// Where a plane at `from`, on its way into or standing at `spot`, backs
    /// out to before it can taxi on; `None` if it can go straight from here.
    #[must_use]
    pub fn backs_out_to(&self, from: Point, spot: &Stand) -> Option<Point> {
        (!self.ways.contains(from)).then_some(spot.access)
    }
}

/// The point `along` of the `length` from `a` to `b`.
fn step_towards(a: Point, b: Point, along: i64, length: i64) -> Point {
    assert!(
        length > 0 && (0..=length).contains(&along),
        "step_towards: {along} of {length}"
    );
    (
        a.0 + (b.0 - a.0) * along / length,
        a.1 + (b.1 - a.1) * along / length,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runway(heading_dd: u16, middle: Point, length_dm: i64) -> RunwayGeom {
        let ahead = u32::from(heading_dd);
        RunwayGeom {
            name: "test".to_owned(),
            low: "low".to_owned(),
            high: "high".to_owned(),
            low_threshold: step(middle, ahead, -length_dm / 2),
            high_threshold: step(middle, ahead, length_dm / 2),
            centre: middle,
            heading_dd,
            length_dm,
            width_dm: 450,
            away_dd: 0,
            terminal_dd: 1_800,
        }
    }

    #[test]
    fn lines_that_cross_at_an_angle_join_there() {
        // One line runs east, the other north-east by east: 400 m east for
        // every 300 m north. They cross 1 000 m along the first.
        let ways = Taxiways::new(
            &[((0, 0), (20_000, 0)), ((6_000, -3_000), (14_000, 3_000))],
            &[],
            &[],
        );
        assert_eq!(ways.joins.len(), 5);
        assert!(ways.joins.contains(&(10_000, 0)));
        assert_eq!(
            ways.route((0, 0), (14_000, 3_000)),
            vec![(0, 0), (10_000, 0), (14_000, 3_000)]
        );
        // From 100 m north of the first line, straight to it first.
        assert_eq!(
            ways.route((2_000, 1_000), (6_000, -3_000)),
            vec![(2_000, 1_000), (2_000, 0), (10_000, 0), (6_000, -3_000)]
        );
    }

    #[test]
    fn an_end_near_a_line_or_a_runway_joins_it() {
        let ways = Taxiways::new(
            &[((0, 0), (10_000, 0)), ((5_000, 50), (5_030, 4_960))],
            &[(5_000, 5_000)],
            &[],
        );
        assert_eq!(
            ways.route((0, 0), (5_000, 5_000)),
            vec![(0, 0), (5_000, 50), (5_000, 5_000)]
        );
    }

    #[test]
    #[should_panic(expected = "nothing leads to")]
    fn taxiways_in_two_pieces_are_refused() {
        let _ = Taxiways::new(&[((0, 0), (10_000, 0)), ((0, 61), (10_000, 61))], &[], &[]);
    }

    #[test]
    fn a_way_goes_round_a_runway_s_end_unless_that_is_far_further() {
        // A 1 000 m runway due east with a taxiway across its middle and
        // another round its eastern end.
        let across = |half: i64| {
            Taxiways::new(
                &[
                    ((0, -2_000), (0, 2_000)),
                    ((0, -2_000), (half, -2_000)),
                    ((half, -2_000), (half, 2_000)),
                    ((half, 2_000), (0, 2_000)),
                ],
                &[],
                &[runway(900, (0, 0), 10_000)],
            )
        };
        // Round the end is 2 * 600 m longer, more than the 700 m that
        // crossing counts for.
        assert_eq!(
            across(6_000).route((0, -2_000), (0, 2_000)),
            vec![(0, -2_000), (0, 2_000)]
        );
        // With the runway's end only 300 m away it would be 600 m longer.
        let short = Taxiways::new(
            &[
                ((2_500, -2_000), (2_500, 2_000)),
                ((2_500, -2_000), (5_500, -2_000)),
                ((5_500, -2_000), (5_500, 2_000)),
                ((5_500, 2_000), (2_500, 2_000)),
            ],
            &[],
            &[runway(900, (0, 0), 10_000)],
        );
        assert_eq!(
            short.route((2_500, -2_000), (2_500, 2_000)),
            vec![
                (2_500, -2_000),
                (5_500, -2_000),
                (5_500, 2_000),
                (2_500, 2_000)
            ]
        );
    }

    #[test]
    fn a_stand_on_a_slanted_pier_is_pushed_back_square_to_it() {
        // Heathrow's T4 points to 048 from u = 800, v = -1 470, 60 m wide,
        // with stands on its left. The first is 45 m along, and its plane's
        // middle 30 + 45 m out:
        //   east  800 + 45 sin 48 - 75 cos 48 =  800 + 33.4 - 50.2 =  783.2
        //   north -1 470 + 45 cos 48 + 75 sin 48 = -1 470 + 30.1 + 55.7
        let scene = crate::Scene::of(crate::Preset::Heathrow);
        let stand = scene.field().unwrap().stands()[3][0];
        assert!(distance(stand.point, (7_832, -13_842)) <= 3, "{stand:?}");
        assert_eq!(stand.heading_dd, 1_380);
        // Behind it, to 318, the taxiway from (655, -1 399) to (1 287, -830)
        // also runs to 048, square to the way back.
        let back = heading_dd(stand.point, stand.pushed);
        assert!((3_170..=3_190).contains(&back), "{back}");
        let gap = distance(stand.point, stand.pushed);
        assert!((600..=900).contains(&gap), "{gap} dm");
    }

    #[test]
    fn parking_goes_on_in_the_line_of_its_last_row_where_there_is_room() {
        // Heathrow: eight spots south from u = -630, v = 300, then eight
        // west from u = 800, v = -1 000, 75 m apart.
        let scene = crate::Scene::of(crate::Preset::Heathrow);
        let at = |i| scene.field().unwrap().spot(i).point;
        assert_eq!(at(0), (-6_300, 3_000));
        assert_eq!(at(7), (-6_300, -2_250));
        assert_eq!(at(8), (8_000, -10_000));
        assert_eq!(at(16), (2_000, -10_000));
        // Gatwick's second row would run on into its first.
        let scene = crate::Scene::of(crate::Preset::Gatwick);
        let field = scene.field().unwrap();
        for i in 0..field.parking().len() {
            for beyond in field.parking().len()..20 {
                let gap = distance(field.spot(i).point, field.spot(beyond).point);
                assert!(gap >= ROOM_DM, "{i} and {beyond} are {gap} dm apart");
            }
        }
    }
}
