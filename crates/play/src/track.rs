//! Legs: what one aircraft does over one stretch of time, and where that
//! puts it at any moment within it.

use airport::Ms;

use crate::geom::{self, PPM, Point, Point3, distance3, ease, fraction, lerp, turn, turn_between};

/// The fastest any aircraft may move in the scene, in decimetres a second:
/// 200 m/s, about 390 kt (M3). **Check.**
pub const MAX_SPEED_DM_S: i64 = 2_000;
/// How far behind and ahead of an aircraft the direction of its path is
/// taken from at least, so that it rounds a corner instead of snapping:
/// 30 m.
pub const LOOK_DM: i64 = 300;
/// How far behind and ahead in time that direction is taken from, where the
/// aircraft is fast enough for that to be further. **Check.**
pub const LOOK_MS: i64 = 2_500;
/// A corner sharper than this, a little over a right angle, turns too
/// quickly if its direction is taken from behind it to ahead of it: the
/// path doubles back there. **Check.**
pub const DOUBLING_BACK_DD: i32 = 1_000;
/// How long an aircraft takes over a quarter turn from the end of one leg
/// to the course of the next, or from its course to the heading it is to
/// stop on; other turns take in proportion. **Check.**
pub const QUARTER_TURN_MS: Ms = 7_000;

/// How much faster than unhurried a leg's turns may be to fit in it, as a
/// percentage. **Check.**
pub const MOST_HASTE_PERCENT: Ms = 150;

/// What an aircraft is doing, as the browser colours it. The numbers are
/// part of the browser's API: add phases at the end and never reorder them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Phase {
    /// Flying in from the edge of the scene to the ring round the airport.
    Inbound = 0,
    /// Circling the airport on that ring.
    Holding = 1,
    /// On final approach.
    Approach = 2,
    /// Climbing away from a broken-off approach and back to a hold.
    GoAround = 3,
    /// Slowing down along the runway after touching down.
    Rollout = 4,
    /// Taxiing to its gate.
    TaxiIn = 5,
    /// Waiting beside the runway for a gate to come free.
    WaitingForGate = 6,
    /// Parked at its gate.
    AtGate = 7,
    /// At a remote stand: a departure with no arriving aircraft.
    AtStand = 8,
    /// Pushed back from its stand and starting up.
    Pushback = 9,
    /// Taxiing to the runway.
    TaxiOut = 10,
    /// In the line behind the take-off point, or lined up on it.
    HoldingShort = 11,
    /// Speeding up along the runway.
    TakeOffRoll = 12,
    /// Climbing away after take-off.
    Climb = 13,
    /// Flying away to another airport.
    Diverting = 14,
    /// Standing on the runway after a mayday landing.
    Stopped = 15,
}

impl Phase {
    /// Every phase, in number order.
    pub const ALL: [Self; 16] = [
        Self::Inbound,
        Self::Holding,
        Self::Approach,
        Self::GoAround,
        Self::Rollout,
        Self::TaxiIn,
        Self::WaitingForGate,
        Self::AtGate,
        Self::AtStand,
        Self::Pushback,
        Self::TaxiOut,
        Self::HoldingShort,
        Self::TakeOffRoll,
        Self::Climb,
        Self::Diverting,
        Self::Stopped,
    ];
}

/// How speed changes along a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// The same speed all the way.
    Even,
    /// Slowing evenly to a stop at the end.
    Slowing,
    /// Speeding up evenly from a standstill.
    Speeding,
    /// Slowing evenly to a fifth of the first speed at the end, as a landing
    /// does that rolls through its turn-off.
    Rolling,
}

/// A place only one aircraft may stand still at (M4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    /// A gate stand: terminal position, gate number from 1.
    Gate(usize, u16),
    /// A place away from the gates: which lot
    /// ([`crate::scene::Scene::spot_lot`]), place in it.
    Spot(usize, usize),
    /// A place in the line behind a take-off point: end position, place.
    Line(usize, usize),
}

/// How the position moves through a leg.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Motion {
    /// Standing or hovering at one point.
    Still {
        /// Where.
        at: Point3,
        /// Which way the nose points.
        heading_dd: u16,
    },
    /// Along a line of points, from the first at the leg's start to the
    /// last at its planned end.
    Path {
        /// The points, at least one.
        points: Vec<Point3>,
        /// How far along the ground each point is from the first.
        along: Vec<i64>,
        /// How speed changes.
        profile: Profile,
        /// Whether the nose points back along the path (a pushback).
        reverse: bool,
        /// The heading if the path has no length.
        heading_dd: u16,
    },
    /// Clockwise round a circle, for ever.
    Orbit {
        /// The circle's centre.
        centre: Point,
        /// Its radius.
        radius: i64,
        /// The height flown.
        height: i64,
        /// The heading from the centre to the aircraft at `from_ms`.
        start_dd: u16,
        /// When it was at `start_dd`.
        from_ms: Ms,
        /// How long one turn takes.
        period_ms: Ms,
    },
}

impl Motion {
    /// A path through `points`.
    ///
    /// # Panics
    /// If `points` is empty.
    #[must_use]
    pub fn path(points: Vec<Point3>, profile: Profile, reverse: bool) -> Self {
        assert!(!points.is_empty(), "Motion::path: no points");
        let mut along = Vec::with_capacity(points.len());
        let mut total = 0;
        along.push(0);
        for w in points.windows(2) {
            total += geom::distance3(w[0], w[1]);
            along.push(total);
        }
        let heading_dd = points
            .windows(2)
            .find(|w| (w[0].0, w[0].1) != (w[1].0, w[1].1))
            .map_or(0, |w| geom::heading_dd((w[0].0, w[0].1), (w[1].0, w[1].1)));
        assert!(
            along.is_sorted() && along.len() == points.len(),
            "Motion::path: lengths out of order"
        );
        let heading_dd = if reverse {
            geom::turn(heading_dd, 1_800)
        } else {
            heading_dd
        };
        Self::Path {
            points,
            along,
            profile,
            reverse,
            heading_dd,
        }
    }

    /// The path's or point's first position.
    #[must_use]
    pub fn first(&self, start_ms: Ms) -> Point3 {
        match self {
            Self::Still { at, .. } => *at,
            Self::Path { points, .. } => points[0],
            Self::Orbit { .. } => self.at(start_ms, start_ms, None).0,
        }
    }

    /// Where it is at `t`, and its heading, for a leg starting at
    /// `start_ms` whose motion ends at `end_ms`.
    ///
    /// # Panics
    /// If a path has no planned end.
    #[must_use]
    pub fn at(&self, t: Ms, start_ms: Ms, end_ms: Option<Ms>) -> (Point3, u16) {
        match self {
            Self::Still { at, heading_dd } => (*at, *heading_dd),
            Self::Path {
                points,
                along,
                profile,
                reverse,
                heading_dd,
            } => {
                let end_ms = end_ms.expect("a path has an end");
                let f = fraction(t, start_ms, end_ms);
                let g = match profile {
                    Profile::Even => f,
                    Profile::Slowing => 2 * f - f * f / PPM,
                    Profile::Speeding => f * f / PPM,
                    Profile::Rolling => (5 * f - 2 * f * f / PPM) / 3,
                };
                assert!((0..=PPM).contains(&g), "Motion::at: progress {g}");
                let look = self.look(end_ms.saturating_sub(start_ms));
                along_path(points, along, g, look, *reverse, *heading_dd)
            }
            Self::Orbit {
                centre,
                radius,
                height,
                start_dd,
                from_ms,
                period_ms,
            } => {
                let into = t.saturating_sub(*from_ms) % period_ms;
                let turned = u32::try_from(into * 3_600 / period_ms).expect("below a turn");
                let angle = (u32::from(*start_dd) + turned) % 3_600;
                let p = (
                    centre.0 + geom::sin_dd(angle) * radius / 10_000,
                    centre.1 + geom::cos_dd(angle) * radius / 10_000,
                );
                let heading = u16::try_from((angle + 900) % 3_600).expect("below 3 600");
                ((p.0, p.1, *height), heading)
            }
        }
    }

    /// How far behind and ahead the direction of a path flown or taxied in
    /// `ms` is taken from.
    fn look(&self, ms: Ms) -> i64 {
        let Self::Path { along, .. } = self else {
            return LOOK_DM;
        };
        let total = *along.last().expect("a path has points");
        let ms = i64::try_from(ms).unwrap_or(i64::MAX).max(1);
        let look = LOOK_DM.max(total.saturating_mul(LOOK_MS) / ms);
        assert!(look >= LOOK_DM, "Motion::look: {look}");
        look
    }

    /// The fastest it moves, in decimetres a second, between `start_ms` and
    /// `end_ms`; `i64::MAX` for a path with length but no time.
    #[must_use]
    pub fn top_speed(&self, start_ms: Ms, end_ms: Option<Ms>) -> i64 {
        match self {
            Self::Still { .. } => 0,
            Self::Path {
                points, profile, ..
            } => {
                let length: i64 = points.windows(2).map(|w| distance3(w[0], w[1])).sum();
                let ms = end_ms.map_or(0, |e| e.saturating_sub(start_ms));
                if length == 0 {
                    return 0;
                }
                if ms == 0 {
                    return i64::MAX;
                }
                let ms = i64::try_from(ms).unwrap_or(i64::MAX);
                let even = length.saturating_mul(1_000) / ms;
                let first = match profile {
                    Profile::Even => even,
                    Profile::Slowing | Profile::Speeding => even.saturating_mul(2),
                    Profile::Rolling => even.saturating_mul(5) / 3,
                };
                first.saturating_add(1)
            }
            Self::Orbit {
                radius, period_ms, ..
            } => {
                let period = i64::try_from(*period_ms).unwrap_or(i64::MAX).max(1);
                2 * 31_416 * radius / 10_000 * 1_000 / period + 1
            }
        }
    }
}

/// Which segment of a path `reached` decimetres along it is on, by the
/// position of the point it ends at.
fn segment(along: &[i64], reached: i64) -> usize {
    let i = along
        .partition_point(|&a| a <= reached)
        .clamp(1, along.len() - 1);
    assert!(along[i - 1] <= reached, "segment: {reached} is before it");
    i
}

/// The point `reached` decimetres along a path.
fn point_at(points: &[Point3], along: &[i64], reached: i64) -> Point3 {
    let i = segment(along, reached);
    let (a, b) = (points[i - 1], points[i]);
    let seg = along[i] - along[i - 1];
    let part = if seg == 0 {
        PPM
    } else {
        ((reached - along[i - 1]) * PPM / seg).clamp(0, PPM)
    };
    (
        lerp(a.0, b.0, part),
        lerp(a.1, b.1, part),
        lerp(a.2, b.2, part),
    )
}

/// The heading from `a` to `b` over the ground, if they are apart.
fn course(a: Point3, b: Point3) -> Option<u16> {
    let (a, b) = ((a.0, a.1), (b.0, b.1));
    (a != b).then(|| geom::heading_dd(a, b))
}

/// Whether a path turns by more than [`DOUBLING_BACK_DD`] at one corner, or
/// at several so close together that an aircraft rounds them as one.
fn doubles_back(points: &[Point3]) -> bool {
    let legs: Vec<(u16, i64)> = points
        .windows(2)
        .filter_map(|w| Some((course(w[0], w[1])?, distance3(w[0], w[1]))))
        .collect();
    assert!(
        legs.len() < points.len().max(1),
        "doubles_back: more courses than segments"
    );
    (1..legs.len()).any(|first| {
        let mut turned = 0;
        let mut apart = 0;
        for corner in first..legs.len() {
            turned += turn_between(legs[corner - 1].0, legs[corner].0);
            if turned.abs() > DOUBLING_BACK_DD {
                return true;
            }
            apart += legs[corner].1;
            if apart > 2 * LOOK_DM {
                return false;
            }
        }
        false
    })
}

/// The average course of a path from `look` decimetres before `reached` to
/// `look` after it, going on straight past its ends: how an aircraft turns
/// round where its path doubles back.
fn average_course(points: &[Point3], along: &[i64], reached: i64, look: i64) -> Option<u16> {
    let (from, to) = (reached - look, reached + look);
    assert!(from < to, "average_course: nothing to look at");
    let mut first = None;
    let (mut last, mut turned_by, mut sum) = (0, 0, 0);
    for (w, ends) in points.windows(2).zip(along.windows(2)) {
        let Some(course) = course(w[0], w[1]) else {
            continue;
        };
        let turn = if first.is_none() {
            0
        } else {
            turn_between(last, course)
        };
        first.get_or_insert(course);
        turned_by += i64::from(turn);
        last = course;
        sum += i64::from(turn) * (to - ends[0].clamp(from, to));
    }
    let average = i32::try_from(sum / (to - from)).expect("a few turns");
    assert!(
        i64::from(average.abs()) <= turned_by.abs().max(3_600 * 4),
        "average_course: {average} of {turned_by}"
    );
    first.map(|first| turn(first, average))
}

/// The least time a leg that turns by `by` may take.
#[must_use]
pub fn hurried_turn_time(by: i32) -> Ms {
    turn_time(by) * 100 / MOST_HASTE_PERCENT
}

/// How long an unhurried turn of `by` takes.
fn turn_time(by: i32) -> Ms {
    let time = QUARTER_TURN_MS * Ms::from(by.unsigned_abs()) / 900;
    assert!(by.abs() <= 1_800, "turn_time: a turn of {by}");
    time.max(1)
}

/// `heading` turned by the part of `by` that is `f` parts per million of
/// it.
fn turned(heading: u16, by: i32, f: i64) -> u16 {
    let part = lerp(0, i64::from(by), f);
    turn(heading, i32::try_from(part).expect("within a turn"))
}

/// The point `fraction_ppm` parts per million of the way along a path.
fn along_path(
    points: &[Point3],
    along: &[i64],
    fraction_ppm: i64,
    look: i64,
    reverse: bool,
    heading: u16,
) -> (Point3, u16) {
    let total = *along.last().expect("a path has points");
    let first = points[0];
    let last = *points.last().expect("a path has points");
    if total == 0 {
        let z = lerp(first.2, last.2, fraction_ppm);
        return ((first.0, first.1, z), heading);
    }
    let reached = i64::try_from(i128::from(total) * i128::from(fraction_ppm) / i128::from(PPM))
        .expect("within the path");
    let point = point_at(points, along, reached);
    let i = segment(along, reached);
    let (a, b) = (points[i - 1], points[i]);
    let behind = point_at(points, along, (reached - look).max(0));
    let ahead = point_at(points, along, (reached + look).min(total));
    let course = if doubles_back(points) {
        average_course(points, along, reached, 2 * look)
    } else {
        course(behind, ahead).or_else(|| course(a, b))
    };
    let h = match course {
        Some(course) if reverse => turn(course, 1_800),
        Some(course) => course,
        None => heading,
    };
    assert!(reached <= total, "along_path: {reached} past {total}");
    (point, h)
}

/// Moving from one plan to another: for a while, the position slides
/// from where the old leg would be to where the new one is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blend {
    /// The leg replaced, as it was planned.
    pub from: Leg,
    /// When the slide ends.
    pub until_ms: Ms,
}

/// One stretch of an aircraft's track.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg {
    /// What it is doing.
    pub phase: Phase,
    /// When the leg starts.
    pub start_ms: Ms,
    /// When the leg stops being used: `None` while it lasts until something
    /// happens.
    pub end_ms: Option<Ms>,
    /// How it moves.
    pub motion: Motion,
    /// The end its motion was planned for, which may be after `end_ms` when
    /// a later plan cut the leg short.
    pub planned_end_ms: Option<Ms>,
    /// A slide from an earlier plan, if any.
    pub blend: Option<Box<Blend>>,
    /// How far the nose is from the leg's own course as it starts, which
    /// wears off at [`QUARTER_TURN_MS`] a quarter turn.
    pub turn_in: i32,
    /// The heading it turns to at the end of the leg, as fast, if not its
    /// course.
    pub ends_on: Option<u16>,
    /// The place it holds while the leg lasts, if any.
    pub slot: Option<Slot>,
}

impl Leg {
    /// A leg from `start_ms` to `end_ms` (`None`: until something
    /// happens).
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn new(phase: Phase, start_ms: Ms, end_ms: Option<Ms>, motion: Motion) -> Self {
        assert!(
            end_ms.is_none_or(|e| e >= start_ms),
            "Leg::new: {phase:?} ends at {end_ms:?} before {start_ms}"
        );
        assert!(
            end_ms.is_some() || !matches!(motion, Motion::Path { .. }),
            "Leg::new: an endless {phase:?} path"
        );
        Self {
            phase,
            start_ms,
            end_ms,
            motion,
            planned_end_ms: end_ms,
            blend: None,
            turn_in: 0,
            ends_on: None,
            slot: None,
        }
    }

    /// The same leg, starting with the nose on `heading`, where the last
    /// one left it.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn turning_from(mut self, heading: u16) -> Self {
        self.turn_in = 0;
        self.turn_in = turn_between(self.at(self.start_ms).1, heading);
        assert_eq!(
            self.at(self.start_ms).1,
            heading,
            "Leg::turning_from: {:?} starts on another heading",
            self.phase
        );
        self
    }

    /// The same leg, with the nose on `heading` by its planned end.
    ///
    /// # Panics
    /// If the leg has no planned end.
    #[must_use]
    pub fn ending_on(mut self, heading: u16) -> Self {
        assert!(
            self.planned_end_ms.is_some(),
            "Leg::ending_on: {:?} never ends",
            self.phase
        );
        assert!(heading < 3_600, "Leg::ending_on: {heading}");
        self.ends_on = Some(heading);
        self
    }

    /// The leg's own heading at `t`, with the turns at its start and end.
    /// If there is too little time for both it turns from the one heading
    /// to the other and never takes up its course.
    fn nose(&self, t: Ms, course: u16) -> u16 {
        let start = self.start_ms;
        let turn_ms = turn_time(self.turn_in);
        let Some(end) = self.planned_end_ms else {
            let part = ease(fraction(t, start, start + turn_ms));
            return turned(course, self.turn_in, PPM - part);
        };
        let (_, last) = self.motion.at(end, start, Some(end));
        let by = self
            .ends_on
            .map_or(0, |heading| turn_between(last, heading));
        let (span, wanted) = (end - start, turn_ms + turn_time(by));
        if wanted > span * MOST_HASTE_PERCENT / 100
            && let Some(heading) = self.ends_on
        {
            let (_, first) = self.motion.at(start, start, Some(end));
            let from = turned(first, self.turn_in, PPM);
            let part = ease(fraction(t, start, end));
            return turned(from, turn_between(from, heading), part);
        }
        let hurried = |ms: Ms| {
            if wanted > span {
                ms * span / wanted
            } else {
                ms
            }
        };
        let turned_in = ease(fraction(t, start, start + hurried(turn_ms)));
        let lined_up = ease(fraction(t, end - hurried(turn_time(by)), end));
        assert!(
            self.ends_on.is_some() || by == 0,
            "Leg::nose: {:?} turns to no heading",
            self.phase
        );
        turned(turned(course, self.turn_in, PPM - turned_in), by, lined_up)
    }

    /// The same leg, holding `slot`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn holding(mut self, slot: Slot) -> Self {
        assert!(
            matches!(self.motion, Motion::Still { .. }),
            "Leg::holding: {:?} moves",
            self.phase
        );
        self.slot = Some(slot);
        self
    }

    /// Where the aircraft is at `t`, and its heading.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn at(&self, t: Ms) -> (Point3, u16) {
        let (new, course) = self.motion.at(t, self.start_ms, self.planned_end_ms);
        let heading = self.nose(t, course);
        let Some(blend) = &self.blend else {
            return (new, heading);
        };
        if t >= blend.until_ms {
            return (new, heading);
        }
        let (old, _) = blend.from.at(t);
        let f = ease(fraction(t, self.start_ms, blend.until_ms));
        let p = (
            lerp(old.0, new.0, f),
            lerp(old.1, new.1, f),
            lerp(old.2, new.2, f),
        );
        assert!(
            blend.until_ms > self.start_ms,
            "Leg::at: a blend that ends before it starts"
        );
        (p, turned(heading, self.blend_turn(blend), PPM - f))
    }

    /// How far the old plan's heading is from the leg's own as a blend
    /// starts: it wears off across the blend.
    fn blend_turn(&self, blend: &Blend) -> i32 {
        let start = self.start_ms;
        let (_, course) = self.motion.at(start, start, self.planned_end_ms);
        turn_between(self.nose(start, course), blend.from.at(start).1)
    }

    /// The fastest the leg can move, in decimetres a second, blends
    /// included (M3).
    #[must_use]
    pub fn top_speed(&self) -> i64 {
        let own = self.motion.top_speed(self.start_ms, self.planned_end_ms);
        let Some(blend) = &self.blend else { return own };
        let old = blend.from.top_speed();
        let span = blend.until_ms.saturating_sub(self.start_ms).max(1);
        let gap = (0..=8)
            .map(|i| {
                let t = self.start_ms + span * i / 8;
                let (a, _) = blend.from.at(t);
                let (b, _) = self.motion.at(t, self.start_ms, self.planned_end_ms);
                distance3(a, b)
            })
            .max()
            .unwrap_or(0);
        let span = i64::try_from(span).unwrap_or(i64::MAX);
        own.max(old)
            .saturating_add(gap.saturating_mul(1_500) / span + 1)
    }

    /// Whether the leg is in use at `t`.
    #[must_use]
    pub fn covers(&self, t: Ms) -> bool {
        self.start_ms <= t && self.end_ms.is_none_or(|e| t < e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_are_numbered_in_order() {
        for (i, phase) in Phase::ALL.iter().enumerate() {
            assert_eq!(usize::from(*phase as u8), i);
        }
    }

    #[test]
    fn a_path_goes_evenly_slowing_or_speeding() {
        let points = vec![(0, 0, 0), (1_000, 0, 0), (1_000, 1_000, 0)];
        let even = Motion::path(points.clone(), Profile::Even, false);
        assert_eq!(even.at(25, 0, Some(100)), ((500, 0, 0), 450));
        assert_eq!(even.at(75, 0, Some(100)), ((1_000, 500, 0), 450));
        assert_eq!(even.at(200, 0, Some(100)).0, (1_000, 1_000, 0));
        let slowing = Motion::path(points.clone(), Profile::Slowing, false);
        // Halfway through the time, three quarters of the way.
        assert_eq!(slowing.at(50, 0, Some(100)).0, (1_000, 500, 0));
        let speeding = Motion::path(points, Profile::Speeding, false);
        assert_eq!(speeding.at(50, 0, Some(100)).0, (500, 0, 0));
        // Rolling, halfway through the time: (2.5 - 0.5) / 3 of the way. It
        // starts at five thirds of its mean speed, and covers the last
        // hundredth of the time at a fifth of that.
        let straight = vec![(0, 0, 0), (30_000, 0, 0)];
        let rolling = Motion::path(straight, Profile::Rolling, false);
        for (t, along) in [(50_000, 20_000), (1_000, 498), (99_000, 29_898)] {
            let x = rolling.at(t, 0, Some(100_000)).0.0;
            assert!((x - along).abs() <= 2, "{x} at {t}");
        }
        assert_eq!(rolling.at(100_000, 0, Some(100_000)).0.0, 30_000);
        assert_eq!(rolling.top_speed(0, Some(100_000)), 501);
        assert_eq!(even.top_speed(0, Some(100_000)), 21);
        let climb = Motion::path(vec![(0, 0, 0), (300, 0, 400)], Profile::Even, false);
        assert_eq!(climb.at(50, 0, Some(100)).0, (150, 0, 200));
        assert_eq!(climb.top_speed(0, Some(1_000)), 501);
    }

    #[test]
    fn a_corner_is_rounded_from_30_m_before_it_to_30_m_after() {
        let points = vec![(0, 0, 0), (1_000, 0, 0), (1_000, 1_000, 0)];
        let slow = Motion::path(points, Profile::Even, false);
        let heading_at = |t| slow.at(t, 0, Some(200_000)).1;
        assert_eq!(heading_at(69_000), 900);
        assert_eq!(heading_at(100_000), 450);
        assert_eq!(heading_at(131_000), 0);
    }

    #[test]
    fn an_aircraft_turns_round_where_its_path_doubles_back() {
        let points = vec![(0, 0, 0), (2_000, 0, 0), (0, 0, 0)];
        let there_and_back = Motion::path(points, Profile::Even, false);
        let heading_at = |t| there_and_back.at(t, 0, Some(400_000)).1;
        assert_eq!(heading_at(130_000), 900);
        assert_eq!(heading_at(200_000), 1_800);
        assert_eq!(heading_at(270_000), 2_700);
    }

    #[test]
    fn a_leg_turns_from_the_last_heading_and_to_the_one_it_ends_on() {
        let east = Motion::path(vec![(0, 0, 0), (6_000, 0, 0)], Profile::Even, false);
        let leg = Leg::new(Phase::TaxiOut, 0, Some(60_000), east)
            .ending_on(1_800)
            .turning_from(0);
        assert_eq!(leg.at(0).1, 0);
        assert_eq!(leg.at(QUARTER_TURN_MS / 2).1, 450);
        assert_eq!(leg.at(30_000).1, 900);
        assert_eq!(leg.at(60_000 - QUARTER_TURN_MS / 2).1, 1_350);
        assert_eq!(leg.at(60_000).1, 1_800);
    }

    #[test]
    fn a_leg_too_short_for_both_turns_goes_straight_to_the_last_heading() {
        let east = Motion::path(vec![(0, 0, 0), (100, 0, 0)], Profile::Even, false);
        let leg = Leg::new(Phase::HoldingShort, 0, Some(1_000), east)
            .ending_on(2_700)
            .turning_from(2_700);
        for t in [0, 250, 500, 1_000] {
            assert_eq!(leg.at(t).1, 2_700);
        }
    }

    #[test]
    fn an_orbit_turns_clockwise() {
        let orbit = Motion::Orbit {
            centre: (0, 0),
            radius: 1_000,
            height: 50,
            start_dd: 0,
            from_ms: 0,
            period_ms: 400,
        };
        assert_eq!(orbit.at(0, 0, None), ((0, 1_000, 50), 900));
        assert_eq!(orbit.at(100, 0, None), ((1_000, 0, 50), 1_800));
        assert_eq!(orbit.at(500, 0, None).0, (1_000, 0, 50));
    }

    #[test]
    fn a_blend_slides_from_the_old_plan_to_the_new() {
        let old = Leg::new(
            Phase::Holding,
            0,
            None,
            Motion::Still {
                at: (0, 0, 0),
                heading_dd: 0,
            },
        );
        let mut new = Leg::new(
            Phase::Approach,
            0,
            None,
            Motion::Still {
                at: (1_000, 0, 0),
                heading_dd: 900,
            },
        );
        new.blend = Some(Box::new(Blend {
            from: old,
            until_ms: 100,
        }));
        assert_eq!(new.at(0).0, (0, 0, 0));
        assert_eq!(new.at(50).0, (500, 0, 0));
        assert_eq!(new.at(100).0, (1_000, 0, 0));
        assert!(new.top_speed() >= 15_000);
    }
}
