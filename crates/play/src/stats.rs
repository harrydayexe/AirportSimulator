//! Counts for the stats panel and the recovery chart, worked out in Rust so
//! the browser only shows them.

use std::collections::VecDeque;

use airport::command::{Emergency, Reason, Visibility};
use airport::state::Kind;
use airport::{MS_PER_HOUR, MS_PER_MINUTE, Ms, Output, Snapshot};
use serde::{Deserialize, Serialize};

use crate::events::seconds;

/// How often the history takes a sample.
pub const SAMPLE_MS: Ms = 5 * MS_PER_MINUTE;
/// How many samples the history keeps: 24 hours.
pub const SAMPLES_KEPT: usize = 288;

/// The airport at a glance.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    /// Arrivals waiting to start their approach.
    pub waiting_to_land: u32,
    /// Arrivals on final approach.
    pub on_approach: u32,
    /// Departures waiting to take off.
    pub holding_short: u32,
    /// Planes at or taxiing to a gate.
    pub at_gates: u32,
    /// Planes clear of the runway waiting for a gate.
    pub waiting_for_gate: u32,
    /// Flights landed so far.
    pub landed: u64,
    /// Flights departed so far.
    pub departed: u64,
    /// Flights diverted so far.
    pub diverted: u64,
    /// Onward flights cancelled so far.
    pub cancelled: u64,
    /// Average delay of the landings and take-offs of the last hour, in
    /// whole seconds.
    pub average_delay_s: u32,
    /// Landings and take-offs in the last hour.
    pub movements_last_hour: u32,
}

/// The recovery chart: one row every [`SAMPLE_MS`], the last 24 hours.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    /// Sim seconds of each sample.
    pub time_s: Vec<u32>,
    /// Average delay over the hour before, in seconds.
    pub average_delay_s: Vec<u32>,
    /// Flights waiting in the queue.
    pub waiting: Vec<u32>,
    /// Movements over the hour before.
    pub movements: Vec<u32>,
    /// Diversions over the hour before.
    pub diversions: Vec<u32>,
    /// Sim seconds when each disruption of those hours began, in order.
    pub mark_s: Vec<u32>,
    /// What each of those disruptions is, in words.
    pub mark_text: Vec<String>,
}

/// One sample of the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample {
    time_s: u32,
    average_delay_s: u32,
    waiting: u32,
    movements: u32,
    diversions: u32,
}

/// The session's own record of recent movements and diversions, and the
/// history samples.
#[derive(Clone, Debug, Default)]
pub struct Tally {
    movements: VecDeque<(Ms, Ms)>,
    diversions: VecDeque<Ms>,
    samples: VecDeque<Sample>,
    marks: VecDeque<(u32, String)>,
    foggy: bool,
}

fn kind_text(kind: Emergency) -> &'static str {
    match kind {
        Emergency::Mayday => "Mayday",
        Emergency::PanPan => "Pan-pan",
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Tally {
    /// Notes a movement or diversion.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn observe(&mut self, output: &Output) {
        let before = self.movements.len() + self.diversions.len();
        match output {
            Output::Landed {
                at_ms, delay_ms, ..
            }
            | Output::Departed {
                at_ms, delay_ms, ..
            } => self.movements.push_back((*at_ms, *delay_ms)),
            Output::Diverted { at_ms, .. } => self.diversions.push_back(*at_ms),
            _ => {}
        }
        let mark = self.disruption(output);
        if let Some((at, text)) = mark {
            self.mark(at, text);
        }
        assert!(
            self.movements.len() + self.diversions.len() <= before + 1,
            "tally: counted twice"
        );
    }

    /// The disruption `output` begins, if it begins one.
    fn disruption(&mut self, output: &Output) -> Option<(Ms, String)> {
        let (at, text) = match output {
            Output::RunwayClosed { runway, at_ms, .. } => (*at_ms, format!("{runway} closed")),
            Output::GroundStopStarted { at_ms, reason, .. } => {
                let text = match reason {
                    Reason::Storm => "Thunderstorm",
                    _ => "Ground stop",
                };
                (*at_ms, text.to_owned())
            }
            Output::EmergencyDeclared {
                flight,
                at_ms,
                kind,
            } => (*at_ms, format!("{} {flight}", kind_text(*kind))),
            Output::ConditionsChanged {
                at_ms, visibility, ..
            } => {
                let was = std::mem::replace(&mut self.foggy, *visibility == Visibility::Low);
                if was || !self.foggy {
                    return None;
                }
                (*at_ms, "Fog".to_owned())
            }
            _ => return None,
        };
        assert!(!text.is_empty(), "tally: a disruption with no name");
        Some((at, text))
    }

    /// Notes a disruption that began at `at`, for the recovery chart.
    ///
    /// # Panics
    /// If `text` is empty.
    pub fn mark(&mut self, at: Ms, text: String) {
        assert!(!text.is_empty(), "tally: a mark with no words");
        self.marks.push_back((seconds(at), text));
        while self.marks.len() > SAMPLES_KEPT {
            self.marks.pop_front();
        }
        assert!(
            self.marks.len() <= SAMPLES_KEPT,
            "tally: {} marks",
            self.marks.len()
        );
    }

    /// Forgets what happened more than an hour before `now`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn prune(&mut self, now: Ms) {
        let since = now.saturating_sub(MS_PER_HOUR);
        while self.movements.front().is_some_and(|&(at, _)| at < since) {
            self.movements.pop_front();
        }
        while self.diversions.front().is_some_and(|&at| at < since) {
            self.diversions.pop_front();
        }
        assert!(
            self.diversions.front().is_none_or(|&at| at >= since),
            "tally: stale diversion"
        );
    }

    fn recent(&self, now: Ms) -> (u32, u32, u32) {
        let since = now.saturating_sub(MS_PER_HOUR);
        let mut moves = 0_u64;
        let mut delay = 0_u64;
        for &(at, d) in &self.movements {
            if at >= since && at <= now {
                moves += 1;
                delay += d;
            }
        }
        let average = delay.checked_div(moves).unwrap_or(0) / 1_000;
        let diversions = self
            .diversions
            .iter()
            .filter(|&&at| at >= since && at <= now)
            .count();
        assert!(moves <= self.movements.len() as u64, "tally: miscounted");
        (
            u32::try_from(average).unwrap_or(u32::MAX),
            u32::try_from(moves).unwrap_or(u32::MAX),
            count(diversions),
        )
    }

    /// Takes a history sample of the airport at `now`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn sample(&mut self, now: Ms, waiting: usize) {
        self.prune(now);
        let (average_delay_s, movements, diversions) = self.recent(now);
        let sample = Sample {
            time_s: seconds(now),
            average_delay_s,
            waiting: count(waiting),
            movements,
            diversions,
        };
        assert!(
            self.samples.back().is_none_or(|s| s.time_s < sample.time_s),
            "tally: samples out of order"
        );
        self.samples.push_back(sample);
        while self.samples.len() > SAMPLES_KEPT {
            self.samples.pop_front();
        }
    }

    /// The history kept.
    #[must_use]
    pub fn history(&self) -> History {
        let mut history = History::default();
        for s in &self.samples {
            history.time_s.push(s.time_s);
            history.average_delay_s.push(s.average_delay_s);
            history.waiting.push(s.waiting);
            history.movements.push(s.movements);
            history.diversions.push(s.diversions);
        }
        let since = history.time_s.first().copied().unwrap_or(0);
        for (at_s, text) in self.marks.iter().filter(|(at_s, _)| *at_s >= since) {
            history.mark_s.push(*at_s);
            history.mark_text.push(text.clone());
        }
        history
    }

    /// The stats for the airport at `snapshot`'s time.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn stats(&self, snapshot: &Snapshot) -> Stats {
        let now = snapshot.now_ms;
        let (average_delay_s, movements_last_hour, _) = self.recent(now);
        let landing = snapshot
            .queue
            .iter()
            .filter(|f| f.kind == Kind::Arrival)
            .count();
        let on_approach: usize = snapshot.runways.iter().map(|r| r.approaches.len()).sum();
        let (at_gates, waiting_for_gate) = snapshot.ground.as_ref().map_or((0, 0), |g| {
            (
                g.terminals.iter().map(|t| t.gates.len()).sum(),
                g.waiting.len(),
            )
        });
        let stats = Stats {
            waiting_to_land: count(landing),
            on_approach: count(on_approach),
            holding_short: count(snapshot.queue.len() - landing),
            at_gates: count(at_gates),
            waiting_for_gate: count(waiting_for_gate),
            landed: snapshot.stats.landed,
            departed: snapshot.stats.departed,
            diverted: snapshot.stats.diverted,
            cancelled: snapshot.stats.cancelled,
            average_delay_s,
            movements_last_hour,
        };
        assert!(
            u64::from(stats.movements_last_hour) <= stats.landed + stats.departed,
            "stats: more movements this hour than ever"
        );
        stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::Preset;
    use airport::Airport;
    use airport::command::{Command, StopScope};

    fn landing(flight: &str, earliest_ms: Ms, hold_ms: Option<Ms>) -> Command {
        Command::RequestLanding {
            flight: flight.to_owned(),
            aircraft: "A320".to_owned(),
            earliest_ms,
            onward: None,
            hold_ms,
        }
    }

    /// Three landings ten minutes apart, which nothing delays; then a
    /// ground stop on arrivals, so a fourth with five minutes' holding
    /// diverts; then a landing held up by the stop until it lifts.
    #[test]
    fn a_short_scripted_session_counts_as_worked_out_by_hand() {
        let mut airport = Airport::new(Preset::SingleRunway.config()).unwrap();
        let mut tally = Tally::default();
        let send = |airport: &mut Airport, tally: &mut Tally, command: Command| {
            for output in airport.apply(&command) {
                tally.observe(&output);
            }
        };
        for (i, flight) in ["A1", "A2", "A3"].iter().enumerate() {
            let at = 30 * MS_PER_MINUTE + i as u64 * 10 * MS_PER_MINUTE;
            send(&mut airport, &mut tally, landing(flight, at, None));
        }
        send(
            &mut airport,
            &mut tally,
            Command::AdvanceTime {
                now_ms: 70 * MS_PER_MINUTE,
            },
        );
        let reason = Reason::Other;
        send(
            &mut airport,
            &mut tally,
            Command::GroundStop {
                reason,
                scope: StopScope::Arrivals,
            },
        );
        send(
            &mut airport,
            &mut tally,
            landing("D1", 80 * MS_PER_MINUTE, Some(5 * MS_PER_MINUTE)),
        );
        send(
            &mut airport,
            &mut tally,
            landing("L1", 80 * MS_PER_MINUTE, None),
        );
        send(
            &mut airport,
            &mut tally,
            Command::AdvanceTime {
                now_ms: 90 * MS_PER_MINUTE,
            },
        );
        send(&mut airport, &mut tally, Command::LiftGroundStop { reason });
        send(
            &mut airport,
            &mut tally,
            Command::AdvanceTime {
                now_ms: 100 * MS_PER_MINUTE,
            },
        );
        let stats = tally.stats(&airport.snapshot());
        // A1, A2, A3 on time at 30, 40, 50 min; D1 diverted at 85 min;
        // L1 lands after the lift at 90 min, ten minutes late at least.
        assert_eq!((stats.landed, stats.diverted, stats.departed), (4, 1, 0));
        assert_eq!(stats.waiting_to_land + stats.on_approach, 0);
        assert_eq!(
            stats.movements_last_hour, 3,
            "A2, A3 and L1 within the hour to 100 min"
        );
        let snapshot = airport.snapshot();
        assert!(snapshot.stats.arrival_delay_ms >= 10 * MS_PER_MINUTE);
        assert_eq!(
            u64::from(stats.average_delay_s),
            snapshot.stats.arrival_delay_ms / 3 / 1_000,
            "the delay is all L1's, over three movements"
        );
        tally.sample(100 * MS_PER_MINUTE, airport.queue_len());
        let history = tally.history();
        assert_eq!(history.time_s, vec![6_000]);
        assert_eq!(history.diversions, vec![1]);
        assert_eq!(history.movements, vec![3]);
        assert_eq!(history.mark_s, Vec::<u32>::new(), "before the sample");
    }
}
