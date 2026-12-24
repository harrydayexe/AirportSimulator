//! Integer geometry for the scene, in decimetres east (`x`) and north (`y`)
//! of the airport's origin, with headings in tenths of a degree true:
//! 0 is north and 900 is east.

use airport::layout::{self, sin_e4};

/// A point on the ground, in decimetres east and north of the origin.
pub type Point = (i64, i64);

/// A point in the air: east, north and height above the ground, in
/// decimetres.
pub type Point3 = (i64, i64, i64);

/// Decimetres in one metre.
pub const DM_PER_M: i64 = 10;

/// Tenths of a degree in a full turn.
pub const FULL_TURN_DD: u32 = 3_600;

/// Parts per million: the fixed-point scale of fractions along a leg.
pub const PPM: i64 = 1_000_000;

/// The furthest any point of a scene may be from the origin on either axis,
/// in decimetres: far beyond any airport, and small enough that sums of
/// squares fit an `i128` many times over.
pub const MAX_COORD_DM: i64 = 10_000_000;

/// An engine point in metres as a scene point in decimetres.
///
/// # Panics
/// If the point is further out than [`MAX_COORD_DM`], which no valid
/// airport has.
#[must_use]
pub fn from_metres(point: layout::Point) -> Point {
    let p = (point.0 * DM_PER_M, point.1 * DM_PER_M);
    assert!(
        p.0.abs() <= MAX_COORD_DM && p.1.abs() <= MAX_COORD_DM,
        "from_metres: {point:?} is outside any scene"
    );
    assert!(
        p.0 % DM_PER_M == 0 && p.1 % DM_PER_M == 0,
        "from_metres: {p:?} is not whole metres"
    );
    p
}

/// The distance by `x` plus the distance by `y`.
///
/// # Panics
/// If either point is outside [`MAX_COORD_DM`].
#[must_use]
pub fn manhattan(a: Point, b: Point) -> i64 {
    assert!(
        within(a) && within(b),
        "manhattan: {a:?} or {b:?} is outside any scene"
    );
    let d = (a.0 - b.0).abs() + (a.1 - b.1).abs();
    assert!(d >= 0, "manhattan: negative distance {d}");
    d
}

/// Whether a point is inside [`MAX_COORD_DM`] on both axes.
#[must_use]
pub fn within(p: Point) -> bool {
    p.0.abs() <= MAX_COORD_DM && p.1.abs() <= MAX_COORD_DM
}

/// The straight-line distance on the ground, rounded down.
///
/// # Panics
/// If either point is outside [`MAX_COORD_DM`].
#[must_use]
pub fn distance(a: Point, b: Point) -> i64 {
    assert!(
        within(a) && within(b),
        "distance: {a:?} or {b:?} is outside any scene"
    );
    let (dx, dy) = (i128::from(a.0 - b.0), i128::from(a.1 - b.1));
    let squared = u128::try_from(dx * dx + dy * dy).expect("a sum of squares is positive");
    let d = i64::try_from(squared.isqrt()).expect("distance: fits an i64 within the scene");
    assert!(
        d <= manhattan(a, b) && d * 2 >= manhattan(a, b) - 2,
        "distance: {d} against manhattan {}",
        manhattan(a, b)
    );
    d
}

/// The distance in the air, height included, rounded down.
///
/// # Panics
/// If either point is outside [`MAX_COORD_DM`].
#[must_use]
pub fn distance3(a: Point3, b: Point3) -> i64 {
    let ground = distance((a.0, a.1), (b.0, b.1));
    let dz = (a.2 - b.2).abs();
    assert!(
        dz <= 2 * MAX_COORD_DM,
        "distance3: height difference {dz} dm"
    );
    let squared = u128::try_from(i128::from(ground).pow(2) + i128::from(dz).pow(2))
        .expect("a sum of squares is positive");
    let d = i64::try_from(squared.isqrt()).expect("distance3: fits an i64");
    assert!(d >= ground && d >= dz, "distance3: {d} shorter than a side");
    d
}

/// `sin * 10 000` of an angle in tenths of a degree, interpolated between
/// whole degrees.
///
/// # Panics
/// Never, unless a check on its own result fails.
#[must_use]
pub fn sin_dd(dd: u32) -> i64 {
    let dd = dd % FULL_TURN_DD;
    let whole = u16::try_from(dd / 10).expect("below 360 degrees");
    let tenths = i64::from(dd % 10);
    let (a, b) = (sin_e4(whole), sin_e4(whole + 1));
    let value = a + (b - a) * tenths / 10;
    assert!(
        value.abs() <= 10_000,
        "sin_dd({dd}): {value} is more than one"
    );
    assert!(
        value >= a.min(b) && value <= a.max(b),
        "sin_dd({dd}): {value} outside {a}..{b}"
    );
    value
}

/// `cos * 10 000` of an angle in tenths of a degree.
#[must_use]
pub fn cos_dd(dd: u32) -> i64 {
    sin_dd(dd % FULL_TURN_DD + 900)
}

/// The point `length` decimetres from `from` on heading `dd`.
///
/// # Panics
/// If the result is outside [`MAX_COORD_DM`].
#[must_use]
pub fn step(from: Point, dd: u32, length: i64) -> Point {
    assert!(length.abs() <= 2 * MAX_COORD_DM, "step: {length} dm");
    let to = (
        from.0 + sin_dd(dd) * length / 10_000,
        from.1 + cos_dd(dd) * length / 10_000,
    );
    assert!(within(to), "step: {to:?} is outside any scene");
    to
}

/// The corners of the smallest box along heading `dd` with all of `points`
/// in it, anticlockwise.
///
/// # Panics
/// If there are no points, or one is outside [`MAX_COORD_DM`].
#[must_use]
pub fn box_round(dd: u16, points: &[Point]) -> Vec<Point> {
    let (ahead, right) = (u32::from(dd), u32::from(turn(dd, 900)));
    let origin = *points.first().expect("box_round: no points");
    assert!(points.iter().all(|&p| within(p)), "box_round: far away");
    let reach = |way: u32| {
        let along = points.iter().map(|p| {
            let scaled = (p.0 - origin.0) * sin_dd(way) + (p.1 - origin.1) * cos_dd(way);
            (scaled + 5_000).div_euclid(10_000)
        });
        let least = along.clone().min().expect("points");
        (least, along.max().expect("points"))
    };
    let ((back, front), (left, side)) = (reach(ahead), reach(right));
    [(front, side), (front, left), (back, left), (back, side)]
        .into_iter()
        .map(|(on, off)| step(step(origin, ahead, on), right, off))
        .collect()
}

/// The heading from `from` to `to` in tenths of a degree, 0 to 3 599, or 0
/// if they are the same point.
///
/// # Panics
/// If either point is outside [`MAX_COORD_DM`].
#[must_use]
pub fn heading_dd(from: Point, to: Point) -> u16 {
    assert!(within(from) && within(to), "heading_dd: outside any scene");
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if dx == 0 && dy == 0 {
        return 0;
    }
    let (ax, ay) = (dx.abs(), dy.abs());
    let (small, large) = (ax.min(ay), ax.max(ay));
    let a = atan_dd(small, large);
    let from_axis = if ay >= ax { a } else { 900 - a };
    let heading = match (dx >= 0, dy >= 0) {
        (true, true) => from_axis,
        (true, false) => 1_800 - from_axis,
        (false, false) => 1_800 + from_axis,
        (false, true) => (3_600 - from_axis) % 3_600,
    };
    assert!(heading < 3_600, "heading_dd: {heading}");
    u16::try_from(heading).expect("below 3 600")
}

/// The angle in tenths of a degree, 0 to 450, whose tangent is
/// `small / large`.
fn atan_dd(small: i64, large: i64) -> u32 {
    assert!(
        large > 0 && (0..=large).contains(&small),
        "atan_dd: {small} / {large}"
    );
    let (mut low, mut high) = (0u32, 450u32);
    while low < high {
        let mid = u32::midpoint(low, high);
        let below = i128::from(sin_dd(mid)) * i128::from(large)
            < i128::from(small) * i128::from(cos_dd(mid));
        if below {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    assert!(low <= 450, "atan_dd: {low}");
    low
}

/// The heading `dd` turned by `by` tenths of a degree, wrapped into 0 to
/// 3 599.
///
/// # Panics
/// Never, unless a check on its own state fails, which would be a bug here.
#[must_use]
pub fn turn(dd: u16, by: i32) -> u16 {
    let turned = (i32::from(dd) + by).rem_euclid(3_600);
    assert!((0..3_600).contains(&turned), "turn: {turned}");
    u16::try_from(turned).expect("below 3 600")
}

/// How far to turn from heading `from` to face `to`, the shorter way round:
/// clockwise positive, -1 799 to 1 800.
///
/// # Panics
/// Never, unless a check on its own state fails, which would be a bug here.
#[must_use]
pub fn turn_between(from: u16, to: u16) -> i32 {
    let clockwise = (i32::from(to) - i32::from(from)).rem_euclid(3_600);
    let by = if clockwise > 1_800 {
        clockwise - 3_600
    } else {
        clockwise
    };
    assert!((-1_799..=1_800).contains(&by), "turn_between: {by}");
    assert_eq!(turn(from, by), to % 3_600, "turn_between: misses");
    by
}

/// Each turn, as [`turn_between`] gives it, that following `route` takes from
/// facing `facing` to facing `onto` at its end.
///
/// # Panics
/// If a point of `route` is outside [`MAX_COORD_DM`].
#[must_use]
pub fn turns_along(facing: u16, route: &[Point], onto: u16) -> Vec<i32> {
    let mut headings = vec![facing];
    headings.extend(
        route
            .windows(2)
            .filter(|leg| leg[0] != leg[1])
            .map(|leg| heading_dd(leg[0], leg[1])),
    );
    headings.push(onto);
    let turns: Vec<i32> = headings
        .windows(2)
        .map(|h| turn_between(h[0], h[1]))
        .collect();
    let turned = turns.iter().fold(facing, |h, by| turn(h, *by));
    assert_eq!(turned, onto % 3_600, "turns_along: ends elsewhere");
    turns
}

/// The point of the line from `a` to `b` nearest `p`, to the nearest
/// decimetre.
///
/// # Panics
/// If a point is outside [`MAX_COORD_DM`].
#[must_use]
pub fn nearest_on(a: Point, b: Point, p: Point) -> Point {
    assert!(
        within(a) && within(b) && within(p),
        "nearest_on: outside any scene"
    );
    let line = (i128::from(b.0 - a.0), i128::from(b.1 - a.1));
    let to = (i128::from(p.0 - a.0), i128::from(p.1 - a.1));
    let squared = line.0 * line.0 + line.1 * line.1;
    if squared == 0 {
        return a;
    }
    let along = (to.0 * line.0 + to.1 * line.1).clamp(0, squared);
    let on = (
        a.0 + rounded(line.0 * along, squared),
        a.1 + rounded(line.1 * along, squared),
    );
    assert!(
        (a.0.min(b.0)..=a.0.max(b.0)).contains(&on.0)
            && (a.1.min(b.1)..=a.1.max(b.1)).contains(&on.1),
        "nearest_on: {on:?} is off the line"
    );
    on
}

/// Where the lines from `a` to `b` and from `c` to `d` cross, to the
/// nearest decimetre; `None` if they don't, or run the same way.
///
/// # Panics
/// If a point is outside [`MAX_COORD_DM`].
#[must_use]
pub fn crossing(a: Point, b: Point, c: Point, d: Point) -> Option<Point> {
    assert!(
        [a, b, c, d].into_iter().all(within),
        "crossing: outside any scene"
    );
    let one = (i128::from(b.0 - a.0), i128::from(b.1 - a.1));
    let other = (i128::from(d.0 - c.0), i128::from(d.1 - c.1));
    let between = (i128::from(c.0 - a.0), i128::from(c.1 - a.1));
    let area = |u: (i128, i128), v: (i128, i128)| u.0 * v.1 - u.1 * v.0;
    let whole = area(one, other);
    if whole == 0 {
        return None;
    }
    let sign = whole.signum();
    let (along_one, along_other) = (area(between, other) * sign, area(between, one) * sign);
    let whole = whole.abs();
    let met = (0..=whole).contains(&along_one) && (0..=whole).contains(&along_other);
    let at = met.then(|| {
        (
            a.0 + rounded(one.0 * along_one, whole),
            a.1 + rounded(one.1 * along_one, whole),
        )
    });
    assert!(
        at.is_none_or(within),
        "crossing: {at:?} is outside any scene"
    );
    at
}

/// `scaled / whole` to the nearest whole number, halves up.
fn rounded(scaled: i128, whole: i128) -> i64 {
    assert!(whole > 0, "rounded: a share of {whole}");
    let nearest = (2 * scaled + whole).div_euclid(2 * whole);
    i64::try_from(nearest).expect("a share of a line within the scene")
}

/// `a + (b - a) * f`, with `f` in parts per million.
///
/// # Panics
/// If `f` is outside 0 to [`PPM`].
#[must_use]
pub fn lerp(a: i64, b: i64, f: i64) -> i64 {
    assert!((0..=PPM).contains(&f), "lerp: fraction {f}");
    let value = i64::try_from(i128::from(a) + i128::from(b - a) * i128::from(f) / i128::from(PPM))
        .expect("lerp: between two i64 values");
    assert!(
        value >= a.min(b) && value <= a.max(b),
        "lerp: {value} outside {a}..{b}"
    );
    value
}

/// Smoothstep, `3f^2 - 2f^3`, with `f` and the result in parts per million.
///
/// # Panics
/// If `f` is outside 0 to [`PPM`].
#[must_use]
pub fn ease(f: i64) -> i64 {
    assert!((0..=PPM).contains(&f), "ease: fraction {f}");
    let f = i128::from(f);
    let p = i128::from(PPM);
    let value = i64::try_from(f * f * (3 * p - 2 * f) / (p * p)).expect("ease: within PPM");
    assert!((0..=PPM).contains(&value), "ease: {value}");
    value
}

/// How far through `start..end` the time `t` is, in parts per million,
/// clamped to the ends.
///
/// # Panics
/// If `end` is before `start`.
#[must_use]
pub fn fraction(t: u64, start: u64, end: u64) -> i64 {
    assert!(end >= start, "fraction: {start}..{end}");
    if end == start || t >= end {
        return PPM;
    }
    if t <= start {
        return 0;
    }
    let f = u128::from(t - start) * u128::from(PPM.unsigned_abs()) / u128::from(end - start);
    let f = i64::try_from(f).expect("fraction: below PPM");
    assert!((0..=PPM).contains(&f), "fraction: {f}");
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_point_the_way_of_the_compass() {
        assert_eq!(heading_dd((0, 0), (0, 10)), 0);
        assert_eq!(heading_dd((0, 0), (10, 0)), 900);
        assert_eq!(heading_dd((0, 0), (0, -10)), 1_800);
        assert_eq!(heading_dd((0, 0), (-10, 0)), 2_700);
        assert_eq!(heading_dd((0, 0), (10, 10)), 450);
        assert_eq!(heading_dd((0, 0), (-10, 10)), 3_150);
        assert_eq!(heading_dd((5, 5), (5, 5)), 0);
        // tan 30 = 0.57735: 5 770 east for 10 000 north rounds up to 30.0 degrees.
        assert_eq!(heading_dd((0, 0), (5_770, 10_000)), 300);
    }

    #[test]
    fn the_turns_along_a_route_count_its_corners_and_both_ends() {
        // North, then east, then south, from facing west to facing south.
        let route = [(0, 0), (0, 500), (0, 500), (500, 500), (500, 0)];
        assert_eq!(turns_along(2_700, &route, 1_800), [900, 900, 900, 0]);
        // Straight there, but facing the other way at first and at the end.
        assert_eq!(turns_along(0, &[(0, 0), (0, -9)], 0), [1_800, 1_800]);
        assert_eq!(turns_along(300, &[(7, 7)], 200), [-100]);
    }

    #[test]
    fn a_step_goes_the_heading_and_the_distance() {
        assert_eq!(step((0, 0), 900, 1_000), (1_000, 0));
        assert_eq!(step((0, 0), 1_800, 1_000), (0, -1_000));
        assert_eq!(step((100, 100), 300, 10_000), (5_100, 8_760));
        for dd in (0..3_600).step_by(37) {
            let to = step((0, 0), dd, 100_000);
            let back = u32::from(heading_dd((0, 0), to));
            assert!(
                back.abs_diff(dd).min(3_600 - back.abs_diff(dd)) <= 1,
                "{dd}"
            );
            assert!(distance((0, 0), to).abs_diff(100_000) <= 20, "{dd}");
        }
    }

    #[test]
    fn interpolated_sines_move_smoothly_between_degrees() {
        assert_eq!(sin_dd(300), 5_000);
        assert_eq!(sin_dd(305), i64::midpoint(5_000, sin_e4(31)));
        assert_eq!(cos_dd(0), 10_000);
        assert_eq!(sin_dd(3_600 + 900), 10_000);
    }

    #[test]
    fn fractions_and_easing_stay_within_bounds() {
        assert_eq!(fraction(5, 0, 10), 500_000);
        assert_eq!(fraction(0, 5, 5), PPM);
        assert_eq!(fraction(20, 0, 10), PPM);
        assert_eq!(fraction(1, 2, 10), 0);
        assert_eq!(ease(0), 0);
        assert_eq!(ease(500_000), 500_000);
        assert_eq!(ease(PPM), PPM);
        assert_eq!(lerp(10, 20, 500_000), 15);
        assert_eq!(lerp(20, 10, 250_000), 18);
        assert_eq!(turn(100, -200), 3_500);
        assert_eq!(turn_between(3_500, 100), 200);
        assert_eq!(turn_between(100, 3_500), -200);
        assert_eq!(turn_between(900, 2_700), 1_800);
        assert_eq!(distance3((0, 0, 0), (30, 0, 40)), 50);
    }
}
