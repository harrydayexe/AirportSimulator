//! The traffic feed: endless seeded flight requests, generated an hour at a
//! time, at least [`AHEAD_MS`] ahead of the clock.

use std::collections::BTreeMap;

use airport::command::Command;
use airport::traffic::{self, TrafficParams};
use airport::{MS_PER_HOUR, MS_PER_MINUTE, Ms};
use serde::{Deserialize, Serialize};

/// Stream tag for the traffic: hour `h` is seeded with
/// `mix(mix(seed, TAG_TRAFFIC), h)`.
pub const TAG_TRAFFIC: u64 = 1;
/// Stream tag for the surprises.
pub const TAG_SURPRISES: u64 = 2;
/// Stream tag for the motion planner's cosmetic choices.
pub const TAG_SCENE: u64 = 3;
/// The stream of the disruptions the user starts.
pub const TAG_TRIGGERS: u64 = 4;
/// Stream tag for how long maydays stand on the runway.
pub const TAG_STOPS: u64 = 5;

/// How far ahead of the clock the feed keeps traffic generated.
pub const AHEAD_MS: Ms = 2 * MS_PER_HOUR;
/// How long before its requested time a flight files.
pub const NOTICE_MS: Ms = 20 * MS_PER_MINUTE;
/// Shortest time an arrival can hold before it diverts.
pub const HOLD_MIN_MS: Ms = 20 * MS_PER_MINUTE;
/// Longest time an arrival can hold before it diverts.
pub const HOLD_MAX_MS: Ms = 60 * MS_PER_MINUTE;

/// Relative traffic for each hour of the day, the first entry for 06:00
/// to 07:00 (sim hour 0): low overnight, peaks from 07:00 to 09:00 and
/// from 17:00 to 19:00.
pub const PROFILE: [u32; 24] = [
    5, 8, 8, 7, 6, 5, 5, 5, 5, 6, 7, 8, 8, 7, 6, 4, 3, 2, 2, 2, 2, 2, 2, 3,
];

/// How busy the airport is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrafficLevel {
    /// 15 arrivals an hour on average.
    Quiet,
    /// 30 arrivals an hour on average.
    #[default]
    Normal,
    /// 45 arrivals an hour on average: meant to jam the gates.
    Busy,
}

impl TrafficLevel {
    /// Average arrivals an hour.
    #[must_use]
    pub fn arrivals_per_hour(self) -> u32 {
        match self {
            Self::Quiet => 15,
            Self::Normal => 30,
            Self::Busy => 45,
        }
    }
}

/// Arrivals asked for in sim hour `hour`.
///
/// # Panics
/// Never, unless a check on its own state fails, which would be a bug here.
#[must_use]
pub fn arrivals_in_hour(level: TrafficLevel, rush_hours: bool, hour: u64) -> u32 {
    let rate = level.arrivals_per_hour();
    if !rush_hours {
        return rate;
    }
    let total: u32 = PROFILE.iter().sum();
    let index = usize::try_from(hour % 24).expect("an hour of the day");
    let share = rate * PROFILE[index] * 24;
    let result = (share + total / 2) / total;
    assert!(result <= rate * 4, "feed: {result} arrivals in hour {hour}");
    result
}

/// Generated requests not yet sent, in the order they fall due.
#[derive(Clone, Debug)]
pub struct Feed {
    seed: u64,
    level: TrafficLevel,
    rush_hours: bool,
    hours: u64,
    next_number: u32,
    pending: BTreeMap<(Ms, u64), Command>,
    added: u64,
}

impl Feed {
    /// An empty feed; nothing is generated until [`Feed::fill_to`].
    #[must_use]
    pub fn new(seed: u64, level: TrafficLevel, rush_hours: bool) -> Self {
        Self {
            seed,
            level,
            rush_hours,
            hours: 0,
            next_number: 100,
            pending: BTreeMap::new(),
            added: 0,
        }
    }

    /// Hours generated so far.
    #[must_use]
    pub fn hours(&self) -> u64 {
        self.hours
    }

    /// Generates hours until traffic is known [`AHEAD_MS`] past `t`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn fill_to(&mut self, t: Ms) {
        let target = t.saturating_add(AHEAD_MS);
        while self.hours.saturating_mul(MS_PER_HOUR) < target {
            let before = self.hours;
            self.generate_hour();
            assert_eq!(self.hours, before + 1, "feed: hour not counted");
        }
        assert!(self.hours * MS_PER_HOUR >= target, "feed: behind {t}");
    }

    fn generate_hour(&mut self) {
        let hour = self.hours;
        let arrivals = arrivals_in_hour(self.level, self.rush_hours, hour);
        let mut params = TrafficParams::new(
            det::mix(det::mix(self.seed, TAG_TRAFFIC), hour),
            MS_PER_HOUR,
            arrivals,
            if hour == 0 { arrivals } else { 0 },
        );
        params.start_ms = hour * MS_PER_HOUR;
        params.notice_ms = NOTICE_MS;
        params.linked = true;
        params.hold_ms = Some((HOLD_MIN_MS, HOLD_MAX_MS));
        params.first_number = self.next_number;
        let flights = traffic::generate(&params);
        let next = traffic::next_number(&params, &flights);
        assert!(next >= self.next_number, "feed: numbering went back");
        self.next_number = next;
        for timed in flights {
            self.pending
                .insert((timed.at_ms, self.added), timed.command);
            self.added += 1;
        }
        self.hours += 1;
    }

    /// When the next request falls due, if one is pending.
    #[must_use]
    pub fn next_due(&self) -> Option<Ms> {
        self.pending.keys().next().map(|&(at, _)| at)
    }

    /// Takes the next request due.
    pub fn pop(&mut self) -> Option<(Ms, Command)> {
        self.pending
            .pop_first()
            .map(|((at, _), command)| (at, command))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rush_hours_keep_the_daily_average() {
        for level in [
            TrafficLevel::Quiet,
            TrafficLevel::Normal,
            TrafficLevel::Busy,
        ] {
            let day: u32 = (0..24).map(|h| arrivals_in_hour(level, true, h)).sum();
            let flat = level.arrivals_per_hour() * 24;
            assert!(day.abs_diff(flat) <= 12, "{level:?}: {day} against {flat}");
            assert!(arrivals_in_hour(level, true, 1) > arrivals_in_hour(level, true, 20));
        }
    }

    #[test]
    fn the_feed_stays_two_hours_ahead_with_unique_names() {
        let mut feed = Feed::new(9, TrafficLevel::Normal, true);
        feed.fill_to(0);
        assert_eq!(feed.hours(), 2);
        feed.fill_to(5 * MS_PER_HOUR + 1);
        assert_eq!(feed.hours(), 8);
        let mut names = std::collections::BTreeSet::new();
        let mut last = 0;
        while let Some((at, command)) = feed.pop() {
            assert!(at >= last);
            last = at;
            match command {
                Command::RequestLanding { flight, onward, .. } => {
                    assert!(names.insert(flight));
                    assert!(names.insert(onward.expect("linked").flight));
                }
                Command::RequestDeparture { flight, .. } => assert!(names.insert(flight)),
                other => panic!("{other:?}"),
            }
        }
    }
}
