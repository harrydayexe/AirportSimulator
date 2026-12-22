//! A taxi graph: east-west and north-south lines that planes keep to on the
//! ground, and the shortest way along them between two points.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::{Point, manhattan};

/// Straight east-west and north-south edges that join wherever they touch
/// or cross.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaxiGraph {
    edges: Vec<Edge>,
}

/// One edge, its lower end first, and every point where it meets another,
/// both its ends included, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Edge {
    low: Point,
    high: Point,
    joins: Vec<Point>,
}

impl Edge {
    fn new(a: Point, b: Point) -> Self {
        assert!(a != b, "TaxiGraph: an edge with no length at {a:?}");
        assert!(
            a.0 == b.0 || a.1 == b.1,
            "TaxiGraph: {a:?} to {b:?} is neither east-west nor north-south"
        );
        Self {
            low: a.min(b),
            high: a.max(b),
            joins: Vec::new(),
        }
    }

    /// The point of the edge nearest `p`, by `x` plus `y`.
    fn nearest(&self, p: Point) -> Point {
        let on = (
            p.0.clamp(self.low.0, self.high.0),
            p.1.clamp(self.low.1, self.high.1),
        );
        assert!(self.contains(on), "TaxiGraph: {on:?} is off its edge");
        on
    }

    fn contains(&self, p: Point) -> bool {
        (self.low.0..=self.high.0).contains(&p.0) && (self.low.1..=self.high.1).contains(&p.1)
    }

    /// Where this edge and `other` meet: at one point if they cross or
    /// touch, and at each end that lies on the other if they overlap.
    fn meets(&self, other: &Self) -> Vec<Point> {
        let corner = if self.low.0 == self.high.0 {
            (self.low.0, other.low.1)
        } else {
            (other.low.0, self.low.1)
        };
        [other.low, other.high, self.low, self.high, corner]
            .into_iter()
            .filter(|&p| self.contains(p) && other.contains(p))
            .collect()
    }
}

impl TaxiGraph {
    /// The graph of `edges`, each given by its two ends.
    ///
    /// # Panics
    /// If an edge has no length or is neither east-west nor north-south, or
    /// if some edge cannot be reached from another.
    #[must_use]
    pub fn new(edges: &[(Point, Point)]) -> Self {
        let mut edges: Vec<Edge> = edges.iter().map(|&(a, b)| Edge::new(a, b)).collect();
        assert!(!edges.is_empty(), "TaxiGraph: no edges");
        for i in 0..edges.len() {
            let joins: BTreeSet<Point> = edges
                .iter()
                .flat_map(|other| edges[i].meets(other))
                .collect();
            edges[i].joins = joins.into_iter().collect();
        }
        let graph = Self { edges };
        let start = graph.edges[0].low;
        assert!(
            graph
                .edges
                .iter()
                .all(|e| graph.shortest(start, e.low).is_some()),
            "TaxiGraph: an edge no other reaches"
        );
        graph
    }

    /// Every edge once, by its two ends, in the order given.
    pub fn edges(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        self.edges.iter().map(|e| (e.low, e.high))
    }

    /// Whether `p` lies on an edge.
    #[must_use]
    pub fn contains(&self, p: Point) -> bool {
        self.edges.iter().any(|e| e.contains(p))
    }

    /// The point on any edge nearest `p`, by `x` plus `y`; of several as
    /// near, the lowest.
    ///
    /// # Panics
    /// Never, unless a check on its own result fails, which would be a bug here.
    #[must_use]
    pub fn nearest(&self, p: Point) -> Point {
        let nearest = self
            .edges
            .iter()
            .map(|e| e.nearest(p))
            .min_by_key(|&on| (manhattan(p, on), on))
            .expect("a graph has edges");
        assert!(self.contains(nearest), "TaxiGraph: {nearest:?} is off it");
        assert!(
            nearest == p || !self.contains(p),
            "TaxiGraph: {p:?} moved though it is on the graph"
        );
        nearest
    }

    /// The shortest way from `from` to `to` along the edges, as the points
    /// where it turns. An end off the graph joins it at its nearest point.
    /// Of ways as short as each other, the points' own order decides, so
    /// the answer is always the same.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn route(&self, from: Point, to: Point) -> Vec<Point> {
        let (on, off) = (self.nearest(from), self.nearest(to));
        let along = self.shortest(on, off).expect("every edge is reachable");
        let mut route = vec![from];
        for p in along.into_iter().chain([to]) {
            push_turn(&mut route, p);
        }
        assert_eq!(route.first(), Some(&from), "TaxiGraph: starts elsewhere");
        assert_eq!(route.last(), Some(&to), "TaxiGraph: ends elsewhere");
        route
    }

    /// Dijkstra's algorithm between two points on the graph.
    fn shortest(&self, from: Point, to: Point) -> Option<Vec<Point>> {
        assert!(
            self.contains(from) && self.contains(to),
            "TaxiGraph: {from:?} or {to:?} is off the graph"
        );
        let mut best: BTreeMap<Point, (i64, Point)> = BTreeMap::from([(from, (0, from))]);
        let mut open: BTreeSet<(i64, Point)> = BTreeSet::from([(0, from)]);
        while let Some((length, p)) = open.pop_first() {
            if p == to {
                let mut route = vec![to];
                while let Some(&(_, before)) = best.get(&route[route.len() - 1]) {
                    if before == route[route.len() - 1] {
                        break;
                    }
                    route.push(before);
                }
                route.reverse();
                assert_eq!(route[0], from, "TaxiGraph: a route from elsewhere");
                return Some(route);
            }
            if best[&p].0 < length {
                continue;
            }
            for next in self.neighbours(p, to) {
                let reached = (length + manhattan(p, next), p);
                if best.get(&next).is_none_or(|&known| reached < known) {
                    best.insert(next, reached);
                    open.insert((reached.0, next));
                }
            }
        }
        None
    }

    /// The joins next to `p` on every edge it lies on, and `to` itself where
    /// no join comes before it.
    fn neighbours(&self, p: Point, to: Point) -> Vec<Point> {
        let mut found = Vec::new();
        for edge in self.edges.iter().filter(|e| e.contains(p)) {
            let after = edge.joins.partition_point(|&j| j <= p);
            let before = edge.joins.partition_point(|&j| j < p);
            let next = edge.joins.get(after).copied();
            let previous = before.checked_sub(1).map(|i| edge.joins[i]);
            let between = edge.contains(to)
                && to != p
                && previous.is_none_or(|j| j <= to)
                && next.is_none_or(|j| to <= j);
            if between {
                found.push(to);
            }
            found.extend(previous);
            found.extend(next);
        }
        assert!(
            found.iter().all(|&n| n != p),
            "TaxiGraph: {p:?} is its own neighbour"
        );
        found
    }
}

/// Adds `p` to `route`, dropping the last point if `p` only goes straight on
/// from it.
fn push_turn(route: &mut Vec<Point>, p: Point) {
    let Some(&last) = route.last() else {
        route.push(p);
        return;
    };
    if p == last {
        return;
    }
    if let Some(&before) = route.len().checked_sub(2).and_then(|i| route.get(i)) {
        let straight = |a: i64, b: i64, c: i64| (a < b && b < c) || (a > b && b > c);
        let on = (before.0 == last.0 && last.0 == p.0 && straight(before.1, last.1, p.1))
            || (before.1 == last.1 && last.1 == p.1 && straight(before.0, last.0, p.0));
        if on {
            route.pop();
        }
    }
    route.push(p);
    assert!(
        route.windows(2).all(|w| w[0] != w[1]),
        "push_turn: a repeated point"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ladder: two rails 100 apart, from `x` 0 to 300, with rungs at
    /// 0, 100 and 300.
    fn ladder() -> TaxiGraph {
        TaxiGraph::new(&[
            ((0, 0), (300, 0)),
            ((300, 100), (0, 100)),
            ((0, 0), (0, 100)),
            ((100, 100), (100, 0)),
            ((300, 0), (300, 100)),
        ])
    }

    #[test]
    fn a_route_goes_the_shortest_way_and_lists_only_its_turns() {
        // From (50, 0) to (200, 100): by the rung at 100, 50 + 100 + 100;
        // by the one at 300 it would be 450.
        assert_eq!(
            ladder().route((50, 0), (200, 100)),
            vec![(50, 0), (100, 0), (100, 100), (200, 100)]
        );
    }

    #[test]
    fn an_end_off_the_graph_joins_at_its_nearest_point() {
        // (120, 30) is 20 from the rung at 100 and 30 from the lower rail.
        assert_eq!(
            ladder().route((120, 30), (0, 100)),
            vec![(120, 30), (100, 30), (100, 100), (0, 100)]
        );
        // (200, 50) is 50 from either rail: the lower point wins.
        assert_eq!(ladder().nearest((200, 50)), (200, 0));
        assert_eq!(
            ladder().route((0, 0), (200, 50)),
            vec![(0, 0), (200, 0), (200, 50)]
        );
    }

    #[test]
    fn both_ends_on_one_edge_go_straight() {
        assert_eq!(ladder().route((20, 0), (280, 0)), vec![(20, 0), (280, 0)]);
        assert_eq!(ladder().route((280, 0), (110, 0)), vec![(280, 0), (110, 0)]);
        assert_eq!(ladder().route((40, 0), (40, 0)), vec![(40, 0)]);
    }

    #[test]
    fn ways_as_short_as_each_other_always_give_the_same_one() {
        // From (0, 0) to (100, 100), by either corner it is 200. The last
        // step comes from (0, 100), the lower of the two points before it.
        let square = [
            ((0, 0), (100, 0)),
            ((0, 100), (100, 100)),
            ((0, 0), (0, 100)),
            ((100, 0), (100, 100)),
        ];
        let mut reversed = square;
        reversed.reverse();
        for edges in [square, reversed] {
            let route = TaxiGraph::new(&edges).route((0, 0), (100, 100));
            assert_eq!(route, vec![(0, 0), (0, 100), (100, 100)]);
        }
    }

    #[test]
    #[should_panic(expected = "an edge no other reaches")]
    fn a_graph_in_two_pieces_is_refused() {
        let _ = TaxiGraph::new(&[((0, 0), (10, 0)), ((0, 50), (10, 50))]);
    }
}
