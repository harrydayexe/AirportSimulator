//! Which runways a real airport uses and what for: the one of its plans
//! that suits the wind and the runways that are open.

use airport::command::{Command, RunwayUse};
use airport::data::END_CHANGE_TAILWIND_KT;
use airport::wind::components;
use airport::{AirportConfig, MS_PER_MINUTE, Ms, Snapshot};

use crate::airports::Plan;

/// How often an airport looks at its plans again, besides whenever a command
/// changes its wind or its runways.
pub const REVIEW_MS: Ms = MS_PER_MINUTE;
/// How much less headwind a plan may have than the best one and still be
/// used because it comes earlier in the list.
const PREFERENCE_KT: i64 = 5;
/// Winds are worked out in knots times this.
const KT_E4: i64 = 10_000;

/// The least headwind on any of the ends `plan` lands on, in knots times
/// 10 000, or `None` if the airport can't use the plan: one of its runways
/// is closed or being inspected, or has too much wind behind or across it,
/// gusts included.
fn score(plan: Plan, config: &AirportConfig, snapshot: &Snapshot) -> Option<i64> {
    let mut least: Option<i64> = None;
    for (end, mode) in plan {
        let r = config
            .runway_index(end)
            .unwrap_or_else(|| panic!("plans: no runway end {end}"));
        let (runway, now) = (&config.runways[r], &snapshot.runways[r]);
        let high = runway.high == *end;
        let gusting = components(snapshot.wind.gusting(), runway.heading_deg);
        let usable = now.closures.is_empty()
            && now.inspection_until_ms.is_none_or(|t| t <= snapshot.now_ms)
            && snapshot.wind.tailwind_e4(runway.heading_deg, high)
                <= END_CHANGE_TAILWIND_KT * KT_E4
            && gusting.crosswind_e4 <= u64::from(runway.crosswind_limit_kt) * 10_000;
        if !usable {
            return None;
        }
        if mode.allows(true) {
            let ahead = components(snapshot.wind, runway.heading_deg).headwind_e4;
            let ahead = if high { -ahead } else { ahead };
            least = Some(least.map_or(ahead, |l| l.min(ahead)));
        }
    }
    assert!(least.is_some(), "plans: {plan:?} lands nowhere");
    least
}

/// The place in `plans` of the one the airport should use: the first within
/// 5 kt of the most headwind any gives, or `None` if it can use none.
///
/// # Panics
/// If a plan names an end the airport doesn't have, or lands nowhere.
#[must_use]
pub fn best(plans: &[Plan], config: &AirportConfig, snapshot: &Snapshot) -> Option<usize> {
    assert_eq!(
        config.runways.len(),
        snapshot.runways.len(),
        "plans: another airport's snapshot"
    );
    let scores: Vec<Option<i64>> = plans
        .iter()
        .map(|plan| score(plan, config, snapshot))
        .collect();
    let most = scores.iter().flatten().max()?;
    let first = scores
        .iter()
        .position(|s| s.is_some_and(|s| s >= most - PREFERENCE_KT * KT_E4));
    assert!(first.is_some(), "plans: none as good as the best");
    first
}

/// The runway plan an airport is on.
#[derive(Clone, Debug)]
pub struct Planning {
    plans: &'static [Plan],
    /// The plan in use, by its place in the list; `None` while the airport
    /// is left to choose its own ends.
    current: Option<usize>,
    by_hand: bool,
}

impl Planning {
    /// An airport with `plans`, not yet on any of them.
    ///
    /// # Panics
    /// If one of them has no runways.
    #[must_use]
    pub fn new(plans: &'static [Plan]) -> Self {
        assert!(
            plans.iter().all(|plan| !plan.is_empty()),
            "plans: one without runways"
        );
        Self {
            plans,
            current: None,
            by_hand: false,
        }
    }

    /// Whether there is anything to choose.
    #[must_use]
    pub fn chooses(&self) -> bool {
        !self.plans.is_empty() && !self.by_hand
    }

    /// Leaves the runways as they are from now on: someone has begun to
    /// choose them by hand.
    pub fn leave_to_user(&mut self) {
        self.by_hand = true;
    }

    /// The command that puts the airport on the plan it should use as it is
    /// in `snapshot`, unless it is on it already.
    ///
    /// # Panics
    /// If the airport is not the one whose plans these are.
    pub fn review(&mut self, config: &AirportConfig, snapshot: &Snapshot) -> Option<Command> {
        if !self.chooses() {
            return None;
        }
        let chosen = best(self.plans, config, snapshot);
        if chosen == self.current {
            return None;
        }
        self.current = chosen;
        let plan = chosen.map_or(&[][..], |i| self.plans[i]);
        assert!(
            plan.is_empty() == chosen.is_none(),
            "plans: {chosen:?} is empty"
        );
        Some(Command::UseRunways {
            plan: plan
                .iter()
                .map(|&(end, mode)| RunwayUse {
                    end: end.to_owned(),
                    mode,
                })
                .collect(),
        })
    }
}
