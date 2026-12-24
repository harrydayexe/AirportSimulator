//! Where runways lie and which of them cross, in whole metres and integer
//! arithmetic. `x` is east and `y` north; heading 0 is north and 90 is east.

use crate::Ms;
use crate::config::RunwayConfig;
use crate::data::{
    CLOSE_PARALLEL_M, MAX_DETOUR_M, MAX_REACH_M, MAX_TAXI_M, MAX_TAXI_MS, MEDIUM_PARALLEL_M,
    METRES_PER_NM, MIN_JET_EXIT_PERCENT, NEAR_PARALLEL_DEG, SIN_E4, TAXI_KT,
};

/// A point in metres east and north of the airport's origin.
pub type Point = (i64, i64);

/// A runway's two thresholds.
pub type Segment = (Point, Point);

/// `sin(deg) * 10 000` for any angle in whole degrees.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn sin_e4(deg: u16) -> i64 {
    let d = usize::from(deg % 360);
    assert!(d < 360, "sin_e4: {deg} degrees folded to {d}");
    let value = match d {
        0..=90 => i64::from(SIN_E4[d]),
        91..=180 => i64::from(SIN_E4[180 - d]),
        181..=270 => -i64::from(SIN_E4[d - 180]),
        _ => -i64::from(SIN_E4[360 - d]),
    };
    assert!(
        value.abs() <= 10_000,
        "sin_e4({deg}): {value} is more than one"
    );
    value
}

/// `cos(deg) * 10 000` for any angle in whole degrees.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn cos_e4(deg: u16) -> i64 {
    assert!(deg % 360 + 90 < 450, "cos_e4: {deg} degrees folded badly");
    let value = sin_e4(deg % 360 + 90);
    assert!(
        value.abs() <= 10_000,
        "cos_e4({deg}): {value} is more than one"
    );
    value
}

fn half_vector(runway: &RunwayConfig) -> Point {
    let length = i64::from(runway.length_m);
    let half = (
        sin_e4(runway.heading_deg) * length / 20_000,
        cos_e4(runway.heading_deg) * length / 20_000,
    );
    assert!(
        half.0.abs() <= length / 2 && half.1.abs() <= length / 2,
        "half_vector: {half:?} longer than half of {length} m"
    );
    half
}

/// The `low` and `high` threshold points, or `None` if the runway has no
/// position.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn thresholds(runway: &RunwayConfig) -> Option<Segment> {
    let (cx, cy) = runway.centre_m?;
    let (cx, cy) = (i64::from(cx), i64::from(cy));
    let (hx, hy) = half_vector(runway);
    let ends = ((cx - hx, cy - hy), (cx + hx, cy + hy));
    assert!(
        hx.abs() <= i64::from(runway.length_m) && hy.abs() <= i64::from(runway.length_m),
        "thresholds: half length ({hx}, {hy}) beyond the runway"
    );
    Some(ends)
}

/// How far down `runway` a landing turns off, as a percentage of its length:
/// at the jet exit if it has one and a `jet` lands, or else at the centre.
fn exit_percent(runway: &RunwayConfig, jet: bool) -> u8 {
    let percent = match runway.jet_exit_percent {
        Some(percent) if jet => percent,
        _ => MIN_JET_EXIT_PERCENT,
    };
    assert!(
        (MIN_JET_EXIT_PERCENT..=100).contains(&percent),
        "Y4: an exit {percent}% of the way down {}",
        runway.name()
    );
    percent
}

/// How far from the threshold a landing turns off `runway`, in metres,
/// rounded down.
///
/// # Panics
/// If the exit is outside its limits, which no valid configuration's is (Y4).
#[must_use]
pub fn exit_m(runway: &RunwayConfig, jet: bool) -> u32 {
    let metres = runway.length_m * u32::from(exit_percent(runway, jet)) / 100;
    assert!(
        metres <= runway.length_m,
        "exit_m: {metres} m down a runway of {} m",
        runway.length_m
    );
    metres
}

/// Where a landing on the `high` or low end of `runway` turns off it, or
/// `None` if the runway has no position.
///
/// # Panics
/// If the exit is outside its limits, which no valid configuration's is (Y4).
#[must_use]
pub fn exit_point(runway: &RunwayConfig, high: bool, jet: bool) -> Option<Point> {
    let (cx, cy) = runway.centre_m?;
    let (hx, hy) = half_vector(runway);
    let beyond = 2 * i64::from(exit_percent(runway, jet)) - 100;
    let way = if high { -beyond } else { beyond };
    let past = (hx * way / 100, hy * way / 100);
    assert!(
        past.0.abs() <= hx.abs() && past.1.abs() <= hy.abs(),
        "exit_point: {past:?} from the centre is off the runway"
    );
    Some((i64::from(cx) + past.0, i64::from(cy) + past.1))
}

fn cross(origin: Point, a: Point, b: Point) -> i128 {
    let (ox, oy) = (i128::from(origin.0), i128::from(origin.1));
    (i128::from(a.0) - ox) * (i128::from(b.1) - oy)
        - (i128::from(a.1) - oy) * (i128::from(b.0) - ox)
}

fn within_box(a: Point, b: Point, p: Point) -> bool {
    a.0.min(b.0) <= p.0 && p.0 <= a.0.max(b.0) && a.1.min(b.1) <= p.1 && p.1 <= a.1.max(b.1)
}

/// Whether two segments share any point. Touching ends and overlapping
/// collinear segments count.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn segments_meet(a: Segment, b: Segment) -> bool {
    let (p1, p2) = a;
    let (p3, p4) = b;
    let d1 = cross(p3, p4, p1).signum();
    let d2 = cross(p3, p4, p2).signum();
    let d3 = cross(p1, p2, p3).signum();
    let d4 = cross(p1, p2, p4).signum();
    assert!(
        [d1, d2, d3, d4].iter().all(|d| d.abs() <= 1),
        "segments_meet: signs {d1} {d2} {d3} {d4}"
    );
    if d1 * d2 < 0 && d3 * d4 < 0 {
        return true;
    }
    (d1 == 0 && within_box(p3, p4, p1))
        || (d2 == 0 && within_box(p3, p4, p2))
        || (d3 == 0 && within_box(p1, p2, p3))
        || (d4 == 0 && within_box(p1, p2, p4))
}

/// How far apart two headings are, ignoring which way round each runway is
/// used, from 0 to 90 degrees.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn heading_gap_deg(a: u16, b: u16) -> u16 {
    let apart = (a % 360).abs_diff(b % 360) % 180;
    assert!(apart < 180, "heading_gap_deg({a}, {b}): apart {apart}");
    let gap = apart.min(180 - apart);
    assert!(gap <= 90, "heading_gap_deg({a}, {b}): gap {gap}");
    gap
}

/// Whether the two runways point within [`NEAR_PARALLEL_DEG`] of each other.
#[must_use]
pub fn near_parallel(a: &RunwayConfig, b: &RunwayConfig) -> bool {
    heading_gap_deg(a.heading_deg, b.heading_deg) <= NEAR_PARALLEL_DEG
}

fn distance_to_centreline(from: Point, runway: &RunwayConfig) -> Option<u64> {
    let (cx, cy) = runway.centre_m?;
    let (dx, dy) = (
        i128::from(cx) - i128::from(from.0),
        i128::from(cy) - i128::from(from.1),
    );
    let (ux, uy) = (
        i128::from(sin_e4(runway.heading_deg)),
        i128::from(cos_e4(runway.heading_deg)),
    );
    assert!(
        ux.abs() <= 10_000 && uy.abs() <= 10_000,
        "distance_to_centreline: unit vector ({ux}, {uy}) longer than one"
    );
    let scaled = (dx * uy - dy * ux).unsigned_abs() / 10_000;
    Some(u64::try_from(scaled).unwrap_or(u64::MAX))
}

/// The distance in metres from each runway's centre to the other's
/// centreline, the smaller of the two so that the order never matters.
/// `None` if either runway has no position.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn spacing_m(a: &RunwayConfig, b: &RunwayConfig) -> Option<u64> {
    let (ax, ay) = a.centre_m?;
    let (bx, by) = b.centre_m?;
    let from_a = distance_to_centreline((i64::from(ax), i64::from(ay)), b)?;
    let from_b = distance_to_centreline((i64::from(bx), i64::from(by)), a)?;
    let spacing = from_a.min(from_b);
    Some(spacing)
}

/// Time to taxi from `from` to `to` at [`TAXI_KT`], rounded up: the distance
/// is the difference in `x` plus the difference in `y`, and `detour_m` more.
///
/// # Panics
/// If the points are further apart than any two within
/// [`MAX_REACH_M`] of the origin on each axis can be, or the detour is
/// beyond [`MAX_DETOUR_M`].
#[must_use]
pub fn taxi_ms(from: Point, to: Point, detour_m: u32) -> Ms {
    let metres = from.0.abs_diff(to.0) + from.1.abs_diff(to.1);
    // Y2: every point is within `MAX_REACH_M` of the origin on each axis.
    assert!(
        metres <= 4 * MAX_REACH_M,
        "taxi_ms: {metres} m between {from:?} and {to:?}"
    );
    assert!(detour_m <= MAX_DETOUR_M, "Y2: a detour of {detour_m} m");
    taxi_time_ms(metres + u64::from(detour_m))
}

/// Time to taxi `metres` at [`TAXI_KT`], rounded up.
///
/// # Panics
/// If that is further than any taxi may be (Y2).
#[must_use]
pub fn taxi_time_ms(metres: u64) -> Ms {
    assert!(metres <= MAX_TAXI_M, "Y2: a taxi of {metres} m");
    let ms = (metres * 3_600_000).div_ceil(TAXI_KT * METRES_PER_NM);
    assert!(ms <= MAX_TAXI_MS, "taxi_time_ms: {ms} ms");
    ms
}

/// For each runway, the bit mask of the other runways whose segments meet
/// its own. A runway without a position crosses nothing.
///
/// # Panics
/// If there are more than 16 runways, which would not fit a mask.
#[must_use]
pub fn crossing_masks(runways: &[RunwayConfig]) -> Vec<u16> {
    assert!(
        runways.len() <= u16::BITS as usize,
        "Y1: {} runways do not fit a 16-bit mask",
        runways.len()
    );
    let segments: Vec<Option<Segment>> = runways.iter().map(thresholds).collect();
    let mut masks = vec![0u16; runways.len()];
    for (a, first) in segments.iter().enumerate() {
        for (b, second) in segments.iter().enumerate() {
            if a == b {
                continue;
            }
            if let (Some(first), Some(second)) = (first, second)
                && segments_meet(*first, *second)
            {
                masks[a] |= 1 << b;
            }
        }
    }
    assert!(
        masks.iter().enumerate().all(|(a, mask)| mask >> a & 1 == 0),
        "crossing_masks: a runway crosses itself"
    );
    assert!(
        (0..masks.len()).all(|a| (0..masks.len()).all(|b| masks[a] >> b & 1 == masks[b] >> a & 1)),
        "crossing_masks: a crossing is one-way"
    );
    masks
}

/// How a movement on one runway constrains a movement on another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Relation {
    /// The runways' segments meet: one plane at a time on the two.
    Crossing,
    /// Near parallel and under [`CLOSE_PARALLEL_M`] apart.
    Close,
    /// Near parallel and under [`MEDIUM_PARALLEL_M`] apart.
    Medium,
    /// Neither affects the other.
    Independent,
}

/// The relation of every pair of runways, `a * count + b` for runways `a`
/// and `b`, from the crossing masks `crossing` and the positions. Crossing
/// wins over near parallel; without positions, only crossings count. A
/// runway's relation to itself is `Crossing`, though the airport never asks.
///
/// # Panics
/// If `crossing` does not have one mask per runway.
#[must_use]
pub fn relations(runways: &[RunwayConfig], crossing: &[u16]) -> Vec<Relation> {
    let count = runways.len();
    assert_eq!(crossing.len(), count, "relations: one mask per runway");
    assert!(
        count <= 16
            && crossing
                .iter()
                .all(|mask| count == 16 || mask >> count == 0),
        "relations: a mask names a runway that does not exist"
    );
    let mut table = Vec::with_capacity(count * count);
    for (a, first) in runways.iter().enumerate() {
        for (b, second) in runways.iter().enumerate() {
            let spacing = spacing_m(first, second);
            let relation = if a == b || crossing[a] >> b & 1 == 1 {
                Relation::Crossing
            } else if !near_parallel(first, second) {
                Relation::Independent
            } else {
                match spacing {
                    Some(m) if m < CLOSE_PARALLEL_M => Relation::Close,
                    Some(m) if m < MEDIUM_PARALLEL_M => Relation::Medium,
                    _ => Relation::Independent,
                }
            };
            table.push(relation);
        }
    }
    // Y3: one entry per pair, the same either way round.
    assert_eq!(table.len(), count * count);
    assert!(
        (0..count).all(|a| table[a * count + a] == Relation::Crossing),
        "relations: a runway does not cross itself"
    );
    assert!(
        (0..count).all(|a| (0..count).all(|b| table[a * count + b] == table[b * count + a])),
        "relations: not symmetric"
    );
    table
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AirportConfig;
    use crate::rng::Rng;

    fn runway(heading: u16, length: u32, x: i32, y: i32) -> RunwayConfig {
        RunwayConfig::new("A", "B", heading, length).at(x, y)
    }

    #[test]
    fn angles_fold_into_every_quadrant() {
        assert_eq!(sin_e4(30), 5_000);
        assert_eq!(sin_e4(150), 5_000);
        assert_eq!(sin_e4(210), -5_000);
        assert_eq!(sin_e4(330), -5_000);
        assert_eq!(sin_e4(390), 5_000);
        assert_eq!(cos_e4(0), 10_000);
        assert_eq!(cos_e4(60), 5_000);
        assert_eq!(cos_e4(120), -5_000);
        assert_eq!(cos_e4(180), -10_000);
        assert_eq!(cos_e4(240), -5_000);
        assert_eq!(cos_e4(300), 5_000);
    }

    #[test]
    fn sine_squared_plus_cosine_squared_is_one() {
        for deg in 0..360 {
            let (s, c) = (sin_e4(deg), cos_e4(deg));
            assert!((s * s + c * c).abs_diff(100_000_000) <= 15_000, "{deg}");
        }
    }

    #[test]
    fn jets_turn_off_at_the_jet_exit_and_the_rest_at_the_centre() {
        // 3 900 m from (-1 950, 700) to (1 950, 700): 75% of the way is
        // 2 925 m, 975 m past the centre on either end's side.
        let mut runway = RunwayConfig::new("09L", "27R", 90, 3_900).at(0, 700);
        assert_eq!(exit_point(&runway, false, true), Some((0, 700)));
        runway.jet_exit_percent = Some(75);
        assert_eq!(exit_point(&runway, false, true), Some((975, 700)));
        assert_eq!(exit_point(&runway, true, true), Some((-975, 700)));
        assert_eq!(exit_point(&runway, false, false), Some((0, 700)));
        assert_eq!(exit_point(&runway, true, false), Some((0, 700)));
        assert_eq!(
            (exit_m(&runway, true), exit_m(&runway, false)),
            (2_925, 1_950)
        );
        runway.jet_exit_percent = Some(100);
        assert_eq!(exit_point(&runway, true, true), Some((-1_950, 700)));
        runway.centre_m = None;
        assert_eq!(exit_point(&runway, true, true), None);
    }

    #[test]
    fn thresholds_lie_half_a_length_either_side_of_the_centre() {
        let east = runway(90, 3_900, 0, 700);
        assert_eq!(thresholds(&east), Some(((-1_950, 700), (1_950, 700))));
        let south = runway(180, 2_400, 500, 0);
        assert_eq!(thresholds(&south), Some(((500, 1_200), (500, -1_200))));
        assert_eq!(thresholds(&RunwayConfig::new("A", "B", 90, 3_000)), None);
    }

    #[test]
    fn touching_segments_meet() {
        let a = ((0, 0), (100, 0));
        assert!(segments_meet(a, ((100, 0), (200, 50))));
        assert!(segments_meet(a, ((50, 0), (50, 80))));
        assert!(segments_meet(a, ((50, -80), (50, 80))));
    }

    #[test]
    fn collinear_segments_meet_only_if_they_overlap() {
        let a = ((0, 0), (100, 0));
        assert!(segments_meet(a, ((60, 0), (300, 0))));
        assert!(!segments_meet(a, ((101, 0), (300, 0))));
        assert!(!segments_meet(a, ((0, 1), (100, 1))));
    }

    #[test]
    fn a_segment_that_stops_short_does_not_meet() {
        let a = ((0, 0), (100, 0));
        assert!(!segments_meet(a, ((50, 1), (50, 80))));
    }

    #[test]
    fn headings_are_compared_ignoring_direction() {
        assert_eq!(heading_gap_deg(5, 178), 7);
        assert_eq!(heading_gap_deg(90, 270), 0);
        assert_eq!(heading_gap_deg(0, 90), 90);
        assert_eq!(heading_gap_deg(350, 10), 20);
        assert_eq!(heading_gap_deg(10, 350), 20);
        assert!(near_parallel(&runway(80, 1, 0, 0), &runway(95, 1, 0, 0)));
        assert!(!near_parallel(&runway(80, 1, 0, 0), &runway(96, 1, 0, 0)));
    }

    #[test]
    fn the_demo_airport_laid_out_crosses_as_it_was_listed() {
        let mut config = AirportConfig::demo();
        config.runways[0].centre_m = Some((0, 700));
        config.runways[1].centre_m = Some((0, -700));
        config.runways[2].centre_m = Some((500, 0));
        config.crossings.clear();
        assert_eq!(config.validate(), Ok(vec![0b100, 0b100, 0b011]));
        assert_eq!(
            thresholds(&config.runways[0]),
            Some(((-1_950, 700), (1_950, 700)))
        );
        assert_eq!(
            thresholds(&config.runways[2]),
            Some(((500, 1_200), (500, -1_200)))
        );
        // Both parallels run east-west, 700 m either side of y = 0.
        assert_eq!(
            spacing_m(&config.runways[0], &config.runways[1]),
            Some(1_400)
        );
        assert_eq!(
            spacing_m(&config.runways[1], &config.runways[0]),
            Some(1_400)
        );
    }

    #[test]
    fn taxi_time_is_the_distance_by_x_plus_y_at_taxi_speed() {
        // 700 m at 15 kt: 700 * 3 600 000 / (15 * 1 852) = 90 712.7, so 90 713.
        assert_eq!(taxi_ms((0, 0), (700, 0), 0), 90_713);
        assert_eq!(taxi_ms((300, -200), (0, 200), 0), 90_713);
        assert_eq!(taxi_ms((5, 5), (5, 5), 0), 0);
        assert_eq!(taxi_ms((0, 0), (0, 100), 600), 90_713);
    }

    #[test]
    fn spacing_is_unknown_without_positions() {
        let placed = runway(90, 3_000, 0, 0);
        let loose = RunwayConfig::new("C", "D", 90, 3_000);
        assert_eq!(spacing_m(&placed, &loose), None);
        assert_eq!(spacing_m(&loose, &placed), None);
    }

    #[test]
    fn spacing_measures_across_the_runway_not_along_it() {
        // 090 centred at the origin; the other centred 3000 east, 400 north.
        let a = runway(90, 3_000, 0, 0);
        let b = runway(90, 3_000, 3_000, 400);
        assert_eq!(spacing_m(&a, &b), Some(400));
    }

    fn random_runway(rng: &mut Rng) -> RunwayConfig {
        let heading = u16::try_from(rng.below(360)).unwrap();
        let length = u32::try_from(1_000 + rng.below(4_000)).unwrap();
        let x = i32::try_from(rng.below(6_001)).unwrap() - 3_000;
        let y = i32::try_from(rng.below(6_001)).unwrap() - 3_000;
        runway(heading, length, x, y)
    }

    #[test]
    fn the_order_of_a_pair_never_matters() {
        for seed in 0..20 {
            let mut rng = Rng::new(seed);
            for _ in 0..200 {
                let a = random_runway(&mut rng);
                let b = random_runway(&mut rng);
                let (sa, sb) = (thresholds(&a).unwrap(), thresholds(&b).unwrap());
                assert_eq!(segments_meet(sa, sb), segments_meet(sb, sa));
                assert_eq!(near_parallel(&a, &b), near_parallel(&b, &a));
                assert_eq!(spacing_m(&a, &b), spacing_m(&b, &a));
            }
        }
    }

    #[test]
    fn parallels_are_close_medium_or_independent_by_spacing() {
        let relation = |dy: i32| {
            let runways = [runway(90, 3_500, 0, 0), runway(95, 3_500, 0, dy)];
            relations(&runways, &[0, 0])[1]
        };
        // Spacing is the smaller distance across a centreline, dy x cos 5 deg
        // = dy x 0.9962: 762 gives 759, 763 gives 760, 1 038 gives 1 034
        // and 1 039 gives 1 035.
        assert_eq!(relation(700), Relation::Close);
        assert_eq!(relation(762), Relation::Close);
        assert_eq!(relation(763), Relation::Medium);
        assert_eq!(relation(1_038), Relation::Medium);
        assert_eq!(relation(1_039), Relation::Independent);
    }

    #[test]
    fn crossing_wins_and_unpositioned_runways_only_cross() {
        // Near parallel, 300 m apart and overlapping: they also cross.
        let runways = [runway(90, 3_500, 0, 0), runway(100, 3_500, 0, 300)];
        let crossing = crossing_masks(&runways);
        assert_eq!(relations(&runways, &crossing)[1], Relation::Crossing);
        let mut plain = [runway(90, 3_500, 0, 0), runway(90, 3_500, 0, 300)];
        for r in &mut plain {
            r.centre_m = None;
        }
        assert_eq!(
            relations(&plain, &[0, 0]),
            [
                Relation::Crossing,
                Relation::Independent,
                Relation::Independent,
                Relation::Crossing
            ]
        );
        assert_eq!(relations(&plain, &[0b10, 0b01])[1], Relation::Crossing);
        // Far apart and at right angles.
        let apart = [runway(90, 3_500, 0, 0), runway(180, 3_500, 9_000, 0)];
        assert_eq!(relations(&apart, &[0, 0])[1], Relation::Independent);
    }
}
