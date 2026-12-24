//! Distances between lines and shapes on the ground, for the tests of the
//! real airports.

#![allow(dead_code, reason = "each test file uses some of these")]

use play::geom::{Point, crossing, distance, nearest_on};

/// Each side of the shape whose corners are `corners`.
pub fn sides(corners: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    let next = corners.iter().cycle().skip(1);
    corners.iter().copied().zip(next.copied())
}

/// How far `p` is from the line from `a` to `b`.
pub fn from_line(p: Point, (a, b): (Point, Point)) -> i64 {
    distance(p, nearest_on(a, b, p))
}

/// How far apart two lines are at their nearest.
pub fn apart(one: (Point, Point), other: (Point, Point)) -> i64 {
    if crossing(one.0, one.1, other.0, other.1).is_some() {
        return 0;
    }
    [
        from_line(one.0, other),
        from_line(one.1, other),
        from_line(other.0, one),
        from_line(other.1, one),
    ]
    .into_iter()
    .min()
    .unwrap()
}

/// Whether `p` is inside the shape whose corners are `corners`.
pub fn inside(corners: &[Point], p: Point) -> bool {
    let far = (p.0 + 1_000_000, p.1);
    let crossed = sides(corners)
        .filter(|&(a, b)| (a.1 > p.1) != (b.1 > p.1) && crossing(a, b, p, far).is_some())
        .count();
    crossed % 2 == 1
}

/// Whether the line from `a` to `b` is wholly inside the shape whose
/// corners are `corners`.
pub fn line_inside(corners: &[Point], (a, b): (Point, Point)) -> bool {
    inside(corners, a)
        && inside(corners, b)
        && sides(corners).all(|(c, d)| crossing(a, b, c, d).is_none())
}
