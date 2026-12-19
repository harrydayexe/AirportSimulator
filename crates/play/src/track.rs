//! Legs: what one aircraft does over one stretch of time, and where that
//! puts it at any moment within it.

use airport::Ms;

use crate::geom::{self, PPM, Point, Point3, distance3, ease, fraction, lerp};

/// The fastest any aircraft may move in the scene, in decimetres a second:
/// 200 m/s, about 390 kt (M3). **Check.**
pub const MAX_SPEED_DM_S: i64 = 2_000;

/// What an aircraft is doing, as the browser colours it. The numbers are
/// part of the browser's API: add phases at the end and never reorder them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Phase {
    /// Flying in from the edge of the scene to its holding fix.
    Inbound = 0,
    /// Circling a holding fix.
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
}

impl Phase {
    /// Every phase, in number order.
    pub const ALL: [Self; 15] = [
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
}

/// A place only one aircraft may stand still at (M4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    /// A gate stand: terminal position, gate number from 1.
    Gate(usize, u16),
    /// A remote stand near terminal 1.
    Remote(usize),
    /// A remote spot beside a runway: runway position, spot number.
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
                };
                assert!((0..=PPM).contains(&g), "Motion::at: progress {g}");
                along_path(points, along, g, *reverse, *heading_dd)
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
                let factor = if *profile == Profile::Even { 1 } else { 2 };
                even.saturating_mul(factor) + 1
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

/// The point `fraction_ppm` parts per million of the way along a path.
fn along_path(
    points: &[Point3],
    along: &[i64],
    fraction_ppm: i64,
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
    let i = along
        .partition_point(|&a| a <= reached)
        .clamp(1, points.len() - 1);
    let (a, b) = (points[i - 1], points[i]);
    let seg = along[i] - along[i - 1];
    let part = if seg == 0 {
        PPM
    } else {
        ((reached - along[i - 1]) * PPM / seg).clamp(0, PPM)
    };
    let point = (
        lerp(a.0, b.0, part),
        lerp(a.1, b.1, part),
        lerp(a.2, b.2, part),
    );
    let mut h = if (a.0, a.1) == (b.0, b.1) {
        heading
    } else {
        geom::heading_dd((a.0, a.1), (b.0, b.1))
    };
    if reverse && (a.0, a.1) != (b.0, b.1) {
        h = geom::turn(h, 1_800);
    }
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
            slot: None,
        }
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
        let (new, heading) = self.motion.at(t, self.start_ms, self.planned_end_ms);
        let Some(blend) = &self.blend else {
            return (new, heading);
        };
        if t >= blend.until_ms {
            return (new, heading);
        }
        let (old, old_heading) = blend.from.at(t);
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
        (p, if f < PPM / 2 { old_heading } else { heading })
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
        assert_eq!(even.at(25, 0, Some(100)), ((500, 0, 0), 900));
        assert_eq!(even.at(75, 0, Some(100)), ((1_000, 500, 0), 0));
        assert_eq!(even.at(200, 0, Some(100)).0, (1_000, 1_000, 0));
        let slowing = Motion::path(points.clone(), Profile::Slowing, false);
        // Halfway through the time, three quarters of the way.
        assert_eq!(slowing.at(50, 0, Some(100)).0, (1_000, 500, 0));
        let speeding = Motion::path(points, Profile::Speeding, false);
        assert_eq!(speeding.at(50, 0, Some(100)).0, (500, 0, 0));
        assert_eq!(even.top_speed(0, Some(100_000)), 21);
        let climb = Motion::path(vec![(0, 0, 0), (300, 0, 400)], Profile::Even, false);
        assert_eq!(climb.at(50, 0, Some(100)).0, (150, 0, 200));
        assert_eq!(climb.top_speed(0, Some(1_000)), 501);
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
