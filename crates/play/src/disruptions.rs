//! What has disrupted the airport: when each disruption began and ended,
//! and what it is in words, worked out from the airport's outputs.

use std::cmp::Reverse;
use std::collections::VecDeque;

use airport::command::{Emergency, Reason, Visibility};
use airport::{MS_PER_DAY, MS_PER_MINUTE, Ms, Output};
use serde::{Deserialize, Serialize};

use crate::describe::{emergency_name, hour_and_minute};
use crate::events::seconds;
use crate::view::Airfield;

/// How long an ended disruption is kept: as long as the recovery chart's
/// history.
pub const KEPT_MS: Ms = MS_PER_DAY;

/// What a disruption is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisruptionKind {
    /// A runway closed.
    RunwayClosed,
    /// Movements stopped.
    GroundStop,
    /// Movements stopped by a thunderstorm.
    Thunderstorm,
    /// Low visibility.
    Fog,
    /// The wind turned: a moment, not a stretch of time.
    WindShift,
    /// A flight declared a mayday.
    Mayday,
    /// A flight declared a pan-pan.
    PanPan,
}

/// One disruption, as the session lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disruption {
    /// Its place in the order the session's disruptions began, from 1.
    pub number: u32,
    /// What it is.
    pub kind: DisruptionKind,
    /// Sim seconds when it began.
    pub at_s: u32,
    /// Sim seconds when it ended; `None` while it lasts.
    pub ended_s: Option<u32>,
    /// What it is in words, such as "09L/27R closed".
    pub text: String,
    /// How long it lasted or will last, such as "Until 10:15"; empty for a
    /// moment.
    pub detail: String,
}

/// What a disruption happens to, which tells when it ends.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Subject {
    Runway(String),
    Movements(Reason),
    Visibility,
    Wind,
    Flight(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    number: u32,
    kind: DisruptionKind,
    subject: Subject,
    at_ms: Ms,
    ended_ms: Option<Ms>,
    text: String,
}

impl Entry {
    /// When it is due to end, if that is known in `airfield`.
    fn due_s(&self, airfield: &Airfield) -> Option<u32> {
        let due = match &self.subject {
            Subject::Runway(name) => airfield
                .runways
                .iter()
                .find(|r| &r.name == name)
                .and_then(|r| r.closed_until_s),
            Subject::Movements(Reason::Storm) => airfield.storm_until_s,
            Subject::Visibility => airfield.fog_until_s,
            Subject::Movements(_) | Subject::Wind | Subject::Flight(_) => None,
        };
        assert!(
            due.is_none_or(|due| due >= seconds(self.at_ms)),
            "disruptions: {} is due to end before it began",
            self.text
        );
        due
    }

    fn detail(&self, airfield: &Airfield) -> String {
        if self.kind == DisruptionKind::WindShift {
            return String::new();
        }
        let Some(ended) = self.ended_ms else {
            return self.due_s(airfield).map_or_else(
                || "Ongoing".to_owned(),
                |due| format!("Until {}", hour_and_minute(u64::from(due) * 1_000)),
            );
        };
        assert!(
            ended >= self.at_ms,
            "disruptions: {} ended before it began",
            self.text
        );
        match (ended - self.at_ms + MS_PER_MINUTE / 2) / MS_PER_MINUTE {
            0 => "Lasted under a minute".to_owned(),
            minutes => format!("Lasted {minutes} min"),
        }
    }
}

/// The session's own record of its disruptions.
#[derive(Clone, Debug, Default)]
pub struct Disruptions {
    entries: VecDeque<Entry>,
    begun: u32,
}

impl Disruptions {
    /// Notes the disruption `output` begins or ends, if it does either.
    pub fn observe(&mut self, output: &Output) {
        match output {
            Output::RunwayClosed { runway, at_ms, .. } => self.begin(
                DisruptionKind::RunwayClosed,
                Subject::Runway(runway.clone()),
                *at_ms,
                format!("{runway} closed"),
            ),
            Output::RunwayOpened {
                runway,
                at_ms,
                open: true,
                ..
            } => self.end(&Subject::Runway(runway.clone()), *at_ms),
            Output::GroundStopStarted { at_ms, reason, .. } => {
                let (kind, text) = match reason {
                    Reason::Storm => (DisruptionKind::Thunderstorm, "Thunderstorm"),
                    _ => (DisruptionKind::GroundStop, "Ground stop"),
                };
                self.begin(kind, Subject::Movements(*reason), *at_ms, text.to_owned());
            }
            Output::GroundStopLifted { at_ms, reason, .. } => {
                self.end(&Subject::Movements(*reason), *at_ms);
            }
            Output::ConditionsChanged {
                at_ms, visibility, ..
            } => match visibility {
                Visibility::Low => self.begin(
                    DisruptionKind::Fog,
                    Subject::Visibility,
                    *at_ms,
                    "Fog".to_owned(),
                ),
                Visibility::Good => self.end(&Subject::Visibility, *at_ms),
            },
            Output::EmergencyDeclared {
                flight,
                at_ms,
                kind,
            } => {
                let subject = Subject::Flight(flight.clone());
                self.end(&subject, *at_ms);
                let text = format!("{} {flight}", emergency_name(*kind));
                let kind = match kind {
                    Emergency::Mayday => DisruptionKind::Mayday,
                    Emergency::PanPan => DisruptionKind::PanPan,
                };
                self.begin(kind, subject, *at_ms, text);
            }
            Output::Parked { flight, at_ms, .. }
            | Output::Diverted { flight, at_ms, .. }
            | Output::Departed { flight, at_ms, .. } => {
                self.end(&Subject::Flight(flight.clone()), *at_ms);
            }
            _ => {}
        }
    }

    /// Notes that the wind turned at `at`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn wind_shift(&mut self, at: Ms) {
        let before = self.begun;
        self.begin(
            DisruptionKind::WindShift,
            Subject::Wind,
            at,
            "Wind shift".to_owned(),
        );
        assert_eq!(self.begun, before + 1, "disruptions: a wind shift lasts");
        self.end(&Subject::Wind, at);
    }

    /// Begins a disruption, unless the same thing is disrupted already.
    fn begin(&mut self, kind: DisruptionKind, subject: Subject, at_ms: Ms, text: String) {
        assert!(!text.is_empty(), "disruptions: one with no words");
        let lasting = |e: &Entry| e.ended_ms.is_none() && e.subject == subject;
        if self.entries.iter().any(lasting) {
            return;
        }
        self.begun += 1;
        self.entries.push_back(Entry {
            number: self.begun,
            kind,
            subject,
            at_ms,
            ended_ms: None,
            text,
        });
        assert!(
            self.entries.len() <= self.begun as usize,
            "disruptions: more kept than begun"
        );
    }

    fn end(&mut self, subject: &Subject, at_ms: Ms) {
        for entry in &mut self.entries {
            if entry.ended_ms.is_none() && entry.subject == *subject {
                entry.ended_ms = Some(at_ms.max(entry.at_ms));
            }
        }
        assert!(
            !self
                .entries
                .iter()
                .any(|e| e.ended_ms.is_none() && e.subject == *subject),
            "disruptions: {subject:?} did not end"
        );
    }

    /// Forgets those that ended more than [`KEPT_MS`] before `now`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn prune(&mut self, now: Ms) {
        let since = now.saturating_sub(KEPT_MS);
        let lasting = |e: &Entry| e.ended_ms.is_none();
        let before = self.entries.iter().filter(|e| lasting(e)).count();
        self.entries
            .retain(|e| e.ended_ms.is_none_or(|ended| ended >= since));
        assert_eq!(
            self.entries.iter().filter(|e| lasting(e)).count(),
            before,
            "disruptions: forgot one that lasts"
        );
    }

    /// The disruptions kept, with `airfield` as it is now: those that last
    /// first, the newest before the oldest, then those that ended, the
    /// latest to end first.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn list(&self, airfield: &Airfield) -> Vec<Disruption> {
        let mut entries: Vec<&Entry> = self.entries.iter().collect();
        entries.sort_by_key(|e| (e.ended_ms.is_some(), Reverse((e.ended_ms, e.number))));
        let list: Vec<Disruption> = entries
            .into_iter()
            .map(|e| Disruption {
                number: e.number,
                kind: e.kind,
                at_s: seconds(e.at_ms),
                ended_s: e.ended_ms.map(seconds),
                text: e.text.clone(),
                detail: e.detail(airfield),
            })
            .collect();
        assert_eq!(list.len(), self.entries.len(), "disruptions: lost one");
        assert!(
            list.iter()
                .all(|d| d.detail.is_empty() == (d.kind == DisruptionKind::WindShift)),
            "disruptions: the wrong ones have no detail"
        );
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::Preset;
    use crate::view::WeatherEnds;
    use airport::Airport;
    use airport::command::{Command, StopScope, Surface};

    /// An airport and the record of its disruptions, fed together.
    struct Rig {
        airport: Airport,
        disruptions: Disruptions,
    }

    impl Rig {
        fn new() -> Self {
            Self {
                airport: Airport::new(Preset::ParallelsAndCrossing.config()).unwrap(),
                disruptions: Disruptions::default(),
            }
        }

        fn send(&mut self, command: &Command) {
            for output in self.airport.apply(command) {
                self.disruptions.observe(&output);
            }
        }

        fn at(&mut self, minutes: u64) {
            self.send(&Command::AdvanceTime {
                now_ms: minutes * MS_PER_MINUTE,
            });
        }

        /// Each row's words, start and end in minutes, and detail.
        fn rows(&self, ends: WeatherEnds) -> Vec<(String, u32, Option<u32>, String)> {
            let airfield = Airfield::of(&self.airport.snapshot(), ends);
            self.disruptions
                .list(&airfield)
                .into_iter()
                .map(|d| (d.text, d.at_s / 60, d.ended_s.map(|s| s / 60), d.detail))
                .collect()
        }
    }

    fn row(
        text: &str,
        at: u32,
        ended: Option<u32>,
        detail: &str,
    ) -> (String, u32, Option<u32>, String) {
        (text.to_owned(), at, ended, detail.to_owned())
    }

    fn close(reason: Reason, until_minutes: u64) -> Command {
        Command::CloseRunway {
            runway: "09L".to_owned(),
            reason,
            reopens_ms: until_minutes * MS_PER_MINUTE,
        }
    }

    #[test]
    fn a_closed_runway_is_listed_until_it_reopens() {
        let mut rig = Rig::new();
        rig.at(225);
        rig.send(&close(Reason::Other, 255));
        let ends = WeatherEnds::default();
        assert_eq!(
            rig.rows(ends),
            [row("09L/27R closed", 225, None, "Until 10:15")]
        );
        rig.at(255);
        assert_eq!(
            rig.rows(ends),
            [row("09L/27R closed", 225, Some(255), "Lasted 30 min")]
        );
    }

    #[test]
    fn a_runway_closed_twice_is_one_row_until_no_closure_is_left() {
        let mut rig = Rig::new();
        rig.at(10);
        rig.send(&close(Reason::Other, 40));
        rig.at(20);
        rig.send(&close(Reason::Incident, 60));
        let ends = WeatherEnds::default();
        assert_eq!(
            rig.rows(ends),
            [row("09L/27R closed", 10, None, "Until 07:00")]
        );
        rig.at(45);
        assert_eq!(
            rig.rows(ends),
            [row("09L/27R closed", 10, None, "Until 07:00")]
        );
        rig.at(60);
        assert_eq!(
            rig.rows(ends),
            [row("09L/27R closed", 10, Some(60), "Lasted 50 min")]
        );
        rig.send(&close(Reason::Other, 90));
        assert_eq!(rig.rows(ends).len(), 2, "a new closure is a new row");
    }

    #[test]
    fn stops_that_overlap_each_end_with_their_own_reason() {
        let mut rig = Rig::new();
        let stop = |reason| Command::GroundStop {
            reason,
            scope: StopScope::All,
        };
        rig.at(10);
        rig.send(&stop(Reason::Other));
        rig.at(15);
        rig.send(&stop(Reason::Storm));
        rig.send(&Command::GroundStop {
            reason: Reason::Other,
            scope: StopScope::Arrivals,
        });
        let ends = WeatherEnds {
            storm_ms: Some(75 * MS_PER_MINUTE),
            fog_ms: None,
        };
        assert_eq!(
            rig.rows(ends),
            [
                row("Thunderstorm", 15, None, "Until 07:15"),
                row("Ground stop", 10, None, "Ongoing"),
            ]
        );
        rig.at(40);
        rig.send(&Command::LiftGroundStop {
            reason: Reason::Other,
        });
        assert_eq!(
            rig.rows(ends),
            [
                row("Thunderstorm", 15, None, "Until 07:15"),
                row("Ground stop", 10, Some(40), "Lasted 30 min"),
            ]
        );
        rig.at(41);
        rig.send(&Command::LiftGroundStop {
            reason: Reason::Storm,
        });
        assert_eq!(
            rig.rows(WeatherEnds::default()),
            [
                row("Thunderstorm", 15, Some(41), "Lasted 26 min"),
                row("Ground stop", 10, Some(40), "Lasted 30 min"),
            ]
        );
    }

    #[test]
    fn fog_lasts_while_visibility_is_low() {
        let mut rig = Rig::new();
        let conditions = |visibility, surface| Command::SetConditions {
            visibility,
            surface,
        };
        rig.at(5);
        rig.send(&conditions(Visibility::Good, Surface::Wet));
        assert_eq!(rig.rows(WeatherEnds::default()), []);
        rig.send(&conditions(Visibility::Low, Surface::Wet));
        rig.at(7);
        rig.send(&conditions(Visibility::Low, Surface::Dry));
        let ends = WeatherEnds {
            storm_ms: None,
            fog_ms: Some(65 * MS_PER_MINUTE),
        };
        assert_eq!(rig.rows(ends), [row("Fog", 5, None, "Until 07:05")]);
        rig.send(&conditions(Visibility::Good, Surface::Dry));
        assert_eq!(rig.rows(ends), [row("Fog", 5, Some(7), "Lasted 2 min")]);
    }

    #[test]
    fn a_wind_shift_is_a_moment() {
        let mut rig = Rig::new();
        rig.disruptions.wind_shift(3 * MS_PER_MINUTE);
        assert_eq!(
            rig.rows(WeatherEnds::default()),
            [row("Wind shift", 3, Some(3), "")]
        );
    }

    #[test]
    fn an_emergency_lasts_until_the_plane_parks_diverts_or_takes_off() {
        let mut rig = Rig::new();
        let landing = |flight: &str, aircraft: &str| Command::RequestLanding {
            flight: flight.to_owned(),
            aircraft: aircraft.to_owned(),
            earliest_ms: 60 * MS_PER_MINUTE,
            onward: None,
            hold_ms: None,
        };
        let declare = |flight: &str, kind| Command::DeclareEmergency {
            flight: flight.to_owned(),
            kind,
            stops_ms: 0,
        };
        rig.send(&landing("BAW1", "A320"));
        rig.send(&landing("BAW2", "A388"));
        rig.send(&Command::RequestDeparture {
            flight: "EZY1".to_owned(),
            aircraft: "A320".to_owned(),
            earliest_ms: 48 * MS_PER_MINUTE,
        });
        rig.at(50);
        rig.send(&declare("BAW1", Emergency::PanPan));
        rig.send(&declare("BAW2", Emergency::PanPan));
        rig.send(&declare("EZY1", Emergency::PanPan));
        rig.at(52);
        rig.send(&declare("BAW1", Emergency::Mayday));
        let ends = WeatherEnds::default();
        assert_eq!(
            rig.rows(ends),
            [
                row("Mayday BAW1", 52, None, "Ongoing"),
                row("Pan-pan EZY1", 50, None, "Ongoing"),
                row("Pan-pan BAW2", 50, None, "Ongoing"),
                row("Pan-pan BAW1", 50, Some(52), "Lasted 2 min"),
            ]
        );
        for runway in ["09L", "09R"] {
            rig.send(&Command::CloseRunway {
                runway: runway.to_owned(),
                reason: Reason::Other,
                reopens_ms: 70 * MS_PER_MINUTE,
            });
        }
        rig.at(60);
        let ended = |rig: &Rig, text: &str| {
            let rows = rig.rows(ends);
            let found = rows.iter().find(|r| r.0 == text);
            found.expect("a row").2
        };
        assert_eq!(
            ended(&rig, "Pan-pan BAW2"),
            Some(60),
            "no runway is long enough for it"
        );
        assert_eq!(ended(&rig, "Mayday BAW1"), None);
        rig.at(70);
        rig.at(120);
        assert!(ended(&rig, "Pan-pan EZY1").is_some());
        let mayday = ended(&rig, "Mayday BAW1").expect("it parked");
        assert!((62..75).contains(&mayday), "{mayday}");
    }

    #[test]
    fn ended_ones_are_kept_for_a_day_and_lasting_ones_for_ever() {
        let mut rig = Rig::new();
        rig.disruptions.wind_shift(0);
        rig.send(&Command::GroundStop {
            reason: Reason::Other,
            scope: StopScope::Departures,
        });
        rig.disruptions.prune(KEPT_MS);
        assert_eq!(rig.rows(WeatherEnds::default()).len(), 2);
        rig.disruptions.prune(KEPT_MS + 1);
        assert_eq!(
            rig.rows(WeatherEnds::default()),
            [row("Ground stop", 0, None, "Ongoing")]
        );
    }
}
