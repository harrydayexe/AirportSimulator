//! Seeded surprises: maydays, incidents, storms, fog and wind shifts,
//! drawn from the session's surprise stream and aimed from the snapshot.
//! The user can start one too, drawn from a stream of its own.

use std::collections::{BTreeMap, BTreeSet};

use airport::command::{Command, Emergency, Reason, StopScope, Surface, Visibility};
use airport::state::Kind;
use airport::{MS_PER_MINUTE, Ms, Snapshot, Wind};
use det::Rng;
use serde::{Deserialize, Serialize};

use crate::describe::emergency_name;

/// How often surprises come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurpriseLevel {
    /// Never.
    Off,
    /// Every 60 to 120 minutes.
    #[default]
    Occasional,
    /// Every 15 to 45 minutes.
    Frequent,
}

impl SurpriseLevel {
    /// The shortest and longest gap between surprises, if any come.
    #[must_use]
    pub fn gap_ms(self) -> Option<(Ms, Ms)> {
        match self {
            Self::Off => None,
            Self::Occasional => Some((60 * MS_PER_MINUTE, 120 * MS_PER_MINUTE)),
            Self::Frequent => Some((15 * MS_PER_MINUTE, 45 * MS_PER_MINUTE)),
        }
    }
}

/// Which surprise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurpriseKind {
    /// A waiting arrival declares a mayday.
    Mayday,
    /// A waiting flight declares a pan-pan.
    PanPan,
    /// An open runway closes for 15 to 45 minutes.
    Incident,
    /// Everything stops for 10 to 30 minutes; the wind turns and gusts,
    /// and the runways are wet until 30 to 60 minutes after.
    Thunderstorm,
    /// Visibility drops for 45 to 120 minutes.
    Fog,
    /// The wind turns 60 to 180 degrees, at 5 to 25 knots.
    WindShift,
}

/// The kinds with their weights.
pub const WEIGHTS: [(SurpriseKind, u64); 6] = [
    (SurpriseKind::Mayday, 3),
    (SurpriseKind::PanPan, 3),
    (SurpriseKind::Incident, 2),
    (SurpriseKind::Thunderstorm, 1),
    (SurpriseKind::Fog, 1),
    (SurpriseKind::WindShift, 2),
];

/// Something scheduled by the surprises.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Next,
    LiftStorm { previous: Wind, set: Wind },
    Dry { previous: Surface },
    ClearFog { previous: Visibility },
}

/// Who starts a surprise, which says which stream it is drawn from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Schedule,
    Trigger,
}

/// What the user's triggers have done that may leave a scheduled surprise
/// with nothing to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Triggered {
    storm: bool,
    fog: bool,
    flights: BTreeSet<String>,
    incidents: BTreeMap<String, Ms>,
}

/// The alert for a surprise that started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    /// Which surprise.
    pub kind: SurpriseKind,
    /// What happened, in words.
    pub text: String,
    /// The flight it concerns, if one.
    pub flight: Option<String>,
    /// The runway it concerns, if one.
    pub runway: Option<String>,
}

impl Alert {
    fn new(kind: SurpriseKind, text: String) -> Self {
        assert!(!text.is_empty(), "surprises: an alert that says nothing");
        Self {
            kind,
            text,
            flight: None,
            runway: None,
        }
    }
}

/// What a surprise falling due does: the commands to send, and the alert
/// to show if it is one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fired {
    /// Commands to send, in order.
    pub commands: Vec<Command>,
    /// The surprise that started, if one did.
    pub alert: Option<Alert>,
}

/// Why `kind` cannot happen at the airport as it is, if it cannot.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn refusal(kind: SurpriseKind, snapshot: &Snapshot) -> Option<&'static str> {
    let (possible, message) = match kind {
        SurpriseKind::Mayday => (
            !targets(kind, snapshot).is_empty(),
            "No arrival is waiting to land",
        ),
        SurpriseKind::PanPan => (!targets(kind, snapshot).is_empty(), "No flight is waiting"),
        SurpriseKind::Incident => (
            !open_runways(snapshot).is_empty(),
            "Every runway is already closed",
        ),
        SurpriseKind::Thunderstorm => (!storming(snapshot), "There is already a thunderstorm"),
        SurpriseKind::Fog => (
            snapshot.visibility != Visibility::Low,
            "It is already foggy",
        ),
        SurpriseKind::WindShift => (true, ""),
    };
    assert!(
        possible || !message.is_empty(),
        "surprises: {kind:?} refused without a reason"
    );
    (!possible).then_some(message)
}

/// The flights that can declare the emergency `kind` stands for.
fn targets(kind: SurpriseKind, snapshot: &Snapshot) -> Vec<&str> {
    snapshot
        .queue
        .iter()
        .filter(|f| {
            if kind == SurpriseKind::Mayday {
                f.kind == Kind::Arrival && f.emergency != Some(Emergency::Mayday)
            } else {
                f.emergency.is_none()
            }
        })
        .map(|f| f.flight.as_str())
        .collect()
}

fn open_runways(snapshot: &Snapshot) -> Vec<&str> {
    snapshot
        .runways
        .iter()
        .filter(|r| r.closures.is_empty())
        .map(|r| r.name.as_str())
        .collect()
}

/// Whether a storm has stopped the airport.
#[must_use]
pub fn storming(snapshot: &Snapshot) -> bool {
    snapshot
        .ground_stops
        .iter()
        .any(|s| s.reason == Reason::Storm)
}

/// The schedule of surprises and their endings.
#[derive(Clone, Debug)]
pub struct Surprises {
    rng: Rng,
    trigger_rng: Rng,
    triggered: Triggered,
    level: SurpriseLevel,
    items: BTreeMap<(Ms, u64), Item>,
    added: u64,
    started: u64,
    drawn: u64,
}

impl Surprises {
    /// A schedule at `level`, its first surprise drawn from time 0, with
    /// the user's triggers drawn from `trigger_seed`.
    #[must_use]
    pub fn new(seed: u64, trigger_seed: u64, level: SurpriseLevel) -> Self {
        let mut surprises = Self {
            rng: Rng::new(seed),
            trigger_rng: Rng::new(trigger_seed),
            triggered: Triggered::default(),
            level: SurpriseLevel::Off,
            items: BTreeMap::new(),
            added: 0,
            started: 0,
            drawn: 0,
        };
        surprises.set_level(level, 0);
        surprises
    }

    /// The level now.
    #[must_use]
    pub fn level(&self) -> SurpriseLevel {
        self.level
    }

    /// Surprises started so far.
    #[must_use]
    pub fn started(&self) -> u64 {
        self.started
    }

    /// Surprises drawn so far, counting those skipped for want of a
    /// target.
    #[must_use]
    pub fn drawn(&self) -> u64 {
        self.drawn
    }

    /// Changes the level at `now`, drawing the next surprise afresh.
    /// Endings already scheduled still happen.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn set_level(&mut self, level: SurpriseLevel, now: Ms) {
        self.items.retain(|_, item| *item != Item::Next);
        self.level = level;
        self.schedule_next(now);
        let nexts = self.items.values().filter(|i| **i == Item::Next).count();
        assert!(nexts <= 1, "surprises: {nexts} next surprises");
    }

    fn schedule_next(&mut self, now: Ms) {
        if let Some((low, high)) = self.level.gap_ms() {
            assert!(low > 0 && low <= high, "surprises: gap {low}..{high}");
            let gap = low + self.rng.below(high - low + 1);
            self.add(now + gap, Item::Next);
        }
    }

    fn add(&mut self, at: Ms, item: Item) {
        self.items.insert((at, self.added), item);
        self.added += 1;
    }

    /// When the next item falls due, if any is scheduled.
    #[must_use]
    pub fn next_due(&self) -> Option<Ms> {
        self.items.keys().next().map(|&(at, _)| at)
    }

    /// Starts `kind` now because the user asked. The surprises that come
    /// later are the same ones at the same times, unless the airport it
    /// changes has no flight or runway left for one of them.
    ///
    /// # Errors
    /// Why it cannot happen, if it cannot: nothing is drawn or scheduled.
    ///
    /// # Panics
    /// If the snapshot is not from `now`, which would be a bug in the
    /// session.
    pub fn trigger(
        &mut self,
        kind: SurpriseKind,
        now: Ms,
        snapshot: &Snapshot,
    ) -> Result<Fired, &'static str> {
        assert_eq!(snapshot.now_ms, now, "surprises: stale snapshot");
        if let Some(reason) = refusal(kind, snapshot) {
            return Err(reason);
        }
        let fired = self.start(kind, Source::Trigger, now, snapshot);
        match &fired.commands[..] {
            [Command::DeclareEmergency { flight, .. }] => {
                self.triggered.flights.insert(flight.clone());
            }
            [
                Command::CloseRunway {
                    runway, reopens_ms, ..
                },
            ] => {
                self.triggered.incidents.insert(runway.clone(), *reopens_ms);
            }
            _ => {
                self.triggered.storm |= kind == SurpriseKind::Thunderstorm;
                self.triggered.fog |= kind == SurpriseKind::Fog;
            }
        }
        assert!(
            fired.alert.is_some(),
            "surprises: {kind:?} triggered without an alert"
        );
        Ok(fired)
    }

    /// When the storm now over the airport ends, if there is one.
    #[must_use]
    pub fn storm_until(&self) -> Option<Ms> {
        self.ends(|item| matches!(item, Item::LiftStorm { .. }))
    }

    /// When the fog now on the airport is due to clear, if any is.
    #[must_use]
    pub fn fog_until(&self) -> Option<Ms> {
        self.ends(|item| matches!(item, Item::ClearFog { .. }))
    }

    fn ends(&self, which: impl Fn(&Item) -> bool) -> Option<Ms> {
        let mut due = self.items.iter().filter(|(_, item)| which(item));
        let first = due.next().map(|(&(at, _), _)| at);
        assert!(due.next().is_none(), "surprises: two endings of one kind");
        first
    }

    /// Draws what a scheduled surprise would have drawn if a trigger had
    /// not left it with nothing to do, so that the ones after it do not
    /// change.
    fn draw_unused(&mut self, kind: SurpriseKind, now: Ms, snapshot: &Snapshot) {
        let waiting = |flight: &String| snapshot.queue.iter().any(|f| &f.flight == flight);
        self.triggered.flights.retain(waiting);
        self.triggered.incidents.retain(|_, until| *until > now);
        let draws = match kind {
            SurpriseKind::Mayday | SurpriseKind::PanPan => {
                u32::from(!self.triggered.flights.is_empty())
            }
            SurpriseKind::Incident => 2 * u32::from(!self.triggered.incidents.is_empty()),
            SurpriseKind::Thunderstorm => 4 * u32::from(self.triggered.storm),
            SurpriseKind::Fog => u32::from(self.triggered.fog),
            SurpriseKind::WindShift => 0,
        };
        for _ in 0..draws {
            self.rng.next_u64();
        }
        assert!(
            refusal(kind, snapshot).is_some(),
            "surprises: {kind:?} could have happened"
        );
    }

    /// Runs the next item, due at `now`, against the airport as it is.
    ///
    /// # Panics
    /// If no item is due at `now`, which would be a bug in the session.
    pub fn fire(&mut self, now: Ms, snapshot: &Snapshot) -> Fired {
        let ((at, _), item) = self.items.pop_first().expect("surprises: nothing due");
        assert_eq!(at, now, "surprises: fired at the wrong time");
        assert_eq!(snapshot.now_ms, now, "surprises: stale snapshot");
        match item {
            Item::Next => {
                self.drawn += 1;
                self.schedule_next(now);
                let total: u64 = WEIGHTS.iter().map(|(_, w)| w).sum();
                let mut pick = self.rng.below(total);
                let kind = WEIGHTS
                    .iter()
                    .find(|(_, w)| {
                        let found = pick < *w;
                        pick = pick.saturating_sub(*w);
                        found
                    })
                    .map(|(k, _)| *k)
                    .expect("a kind within the weights");
                if refusal(kind, snapshot).is_some() {
                    self.draw_unused(kind, now, snapshot);
                    return Fired::default();
                }
                let fired = self.start(kind, Source::Schedule, now, snapshot);
                if fired.alert.is_some() {
                    self.started += 1;
                }
                fired
            }
            Item::LiftStorm { previous, set } => {
                self.triggered.storm = false;
                let mut commands = Vec::new();
                if storming(snapshot) {
                    commands.push(Command::LiftGroundStop {
                        reason: Reason::Storm,
                    });
                }
                // The storm's wind goes, unless someone has changed it since.
                if snapshot.wind == set {
                    commands.push(Command::SetWind {
                        direction_deg: previous.direction_deg,
                        speed_kt: previous.speed_kt,
                        gust_kt: previous.gust_kt,
                    });
                }
                assert!(commands.len() <= 2, "surprises: too much to lift");
                Fired {
                    commands,
                    alert: None,
                }
            }
            Item::Dry { previous } => Fired {
                commands: if snapshot.surface == Surface::Wet {
                    vec![Command::SetConditions {
                        visibility: snapshot.visibility,
                        surface: previous,
                    }]
                } else {
                    Vec::new()
                },
                alert: None,
            },
            Item::ClearFog { previous } => {
                self.triggered.fog = false;
                Fired {
                    commands: if snapshot.visibility == Visibility::Low {
                        vec![Command::SetConditions {
                            visibility: previous,
                            surface: snapshot.surface,
                        }]
                    } else {
                        Vec::new()
                    },
                    alert: None,
                }
            }
        }
    }

    fn below(&mut self, source: Source, n: u64) -> u64 {
        match source {
            Source::Schedule => self.rng.below(n),
            Source::Trigger => self.trigger_rng.below(n),
        }
    }

    fn between(&mut self, source: Source, low: Ms, high: Ms) -> Ms {
        assert!(low <= high, "surprises: range {low}..{high}");
        low + self.below(source, high - low + 1)
    }

    fn one_of(&mut self, source: Source, names: &[&str]) -> String {
        assert!(!names.is_empty(), "surprises: nothing to choose from");
        let index = self.below(source, names.len() as u64);
        names[usize::try_from(index).expect("an index")].to_owned()
    }

    /// Starts `kind`, which the airport as it is allows.
    fn start(&mut self, kind: SurpriseKind, source: Source, now: Ms, snapshot: &Snapshot) -> Fired {
        assert_eq!(
            refusal(kind, snapshot),
            None,
            "surprises: {kind:?} cannot start"
        );
        match kind {
            SurpriseKind::Mayday | SurpriseKind::PanPan => {
                let flight = self.one_of(source, &targets(kind, snapshot));
                let emergency = if kind == SurpriseKind::Mayday {
                    Emergency::Mayday
                } else {
                    Emergency::PanPan
                };
                let name = emergency_name(emergency);
                Fired {
                    alert: Some(Alert {
                        flight: Some(flight.clone()),
                        ..Alert::new(kind, format!("{name}: {flight}"))
                    }),
                    commands: vec![Command::DeclareEmergency {
                        flight,
                        kind: emergency,
                    }],
                }
            }
            SurpriseKind::Incident => {
                let runway = self.one_of(source, &open_runways(snapshot));
                let minutes = self.between(source, 15, 45);
                Fired {
                    alert: Some(Alert {
                        runway: Some(runway.clone()),
                        ..Alert::new(
                            kind,
                            format!("Runway incident: {runway} closed for {minutes} min"),
                        )
                    }),
                    commands: vec![Command::CloseRunway {
                        runway,
                        reason: Reason::Incident,
                        reopens_ms: now + minutes * MS_PER_MINUTE,
                    }],
                }
            }
            SurpriseKind::Thunderstorm => self.storm(source, now, snapshot),
            SurpriseKind::Fog => {
                let minutes = self.between(source, 45, 120);
                self.items
                    .retain(|_, item| !matches!(item, Item::ClearFog { .. }));
                self.add(
                    now + minutes * MS_PER_MINUTE,
                    Item::ClearFog {
                        previous: snapshot.visibility,
                    },
                );
                Fired {
                    alert: Some(Alert::new(kind, format!("Fog for {minutes} min"))),
                    commands: vec![Command::SetConditions {
                        visibility: Visibility::Low,
                        surface: snapshot.surface,
                    }],
                }
            }
            SurpriseKind::WindShift => {
                let direction = self.turned(source, snapshot.wind.direction_deg, 60, 180);
                let speed = u16::try_from(self.between(source, 5, 25)).expect("a few knots");
                Fired {
                    alert: Some(Alert::new(
                        kind,
                        format!("Wind shift: {direction:03}° at {speed} kt"),
                    )),
                    commands: vec![Command::SetWind {
                        direction_deg: direction,
                        speed_kt: speed,
                        gust_kt: None,
                    }],
                }
            }
        }
    }

    /// A storm, which wets dry runways until a while after it ends. If the
    /// last storm's runways are still drying they stay wet for this one,
    /// and dry when this one says.
    fn storm(&mut self, source: Source, now: Ms, snapshot: &Snapshot) -> Fired {
        let lasts = self.between(source, 10, 30);
        let dries = self.between(source, 30, 60);
        let direction = self.turned(source, snapshot.wind.direction_deg, 30, 90);
        let speed = snapshot.wind.speed_kt;
        let mut commands = vec![
            Command::GroundStop {
                reason: Reason::Storm,
                scope: StopScope::All,
            },
            Command::SetWind {
                direction_deg: direction,
                speed_kt: speed,
                gust_kt: Some(speed.saturating_add(15)),
            },
        ];
        let lift = now + lasts * MS_PER_MINUTE;
        let set = Wind {
            direction_deg: direction,
            speed_kt: speed,
            gust_kt: Some(speed.saturating_add(15)),
        };
        self.add(
            lift,
            Item::LiftStorm {
                previous: snapshot.wind,
                set,
            },
        );
        let was = self.items.len();
        self.items
            .retain(|_, item| !matches!(item, Item::Dry { .. }));
        let drying = self.items.len() < was;
        if snapshot.surface == Surface::Dry {
            commands.push(Command::SetConditions {
                visibility: snapshot.visibility,
                surface: Surface::Wet,
            });
        }
        if snapshot.surface == Surface::Dry || drying {
            self.add(
                lift + dries * MS_PER_MINUTE,
                Item::Dry {
                    previous: Surface::Dry,
                },
            );
        }
        Fired {
            alert: Some(Alert::new(
                SurpriseKind::Thunderstorm,
                format!("Thunderstorm: all movements stopped for {lasts} min"),
            )),
            commands,
        }
    }

    fn turned(&mut self, source: Source, from: u16, low: u64, high: u64) -> u16 {
        let by = u16::try_from(self.between(source, low, high)).expect("under a full turn");
        let to = if self.below(source, 2) == 0 {
            (from % 360 + by) % 360
        } else {
            (from % 360 + 360 - by) % 360
        };
        assert!(to < 360, "surprises: wind {to}");
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::Preset;
    use airport::{Airport, MS_PER_DAY};

    fn stocked_snapshot() -> Snapshot {
        let mut airport = Airport::new(Preset::SingleRunway.config()).unwrap();
        let _ = airport.apply(&Command::RequestLanding {
            flight: "BAW1".to_owned(),
            aircraft: "A320".to_owned(),
            earliest_ms: 3_600_000,
            onward: None,
            hold_ms: None,
        });
        airport.snapshot()
    }

    #[test]
    fn the_count_over_a_thousand_days_matches_the_gaps() {
        let base = stocked_snapshot();
        assert_eq!(base.queue.len(), 1);
        for (level, mean_minutes) in [
            (SurpriseLevel::Occasional, 90),
            (SurpriseLevel::Frequent, 30),
        ] {
            let mut surprises = Surprises::new(det::mix(7, 2), 0, level);
            let end = 1_000 * MS_PER_DAY;
            let mut kinds = BTreeMap::new();
            while let Some(at) = surprises.next_due().filter(|&at| at < end) {
                let mut snapshot = base.clone();
                snapshot.now_ms = at;
                let fired = surprises.fire(at, &snapshot);
                if let Some(Alert { kind, .. }) = fired.alert {
                    *kinds.entry(format!("{kind:?}")).or_insert(0_u64) += 1;
                }
            }
            let expected = 1_000 * 24 * 60 / mean_minutes;
            let drawn = surprises.drawn();
            assert!(
                drawn.abs_diff(expected) * 10 < expected,
                "{level:?}: {drawn} against {expected}"
            );
            assert_eq!(surprises.started(), drawn, "{level:?}: a surprise skipped");
            assert_eq!(kinds.len(), WEIGHTS.len(), "{kinds:?}");
        }
    }

    #[test]
    fn off_never_surprises_and_a_new_level_draws_afresh() {
        let mut surprises = Surprises::new(1, 0, SurpriseLevel::Off);
        assert_eq!(surprises.next_due(), None);
        surprises.set_level(SurpriseLevel::Frequent, 1_000);
        let due = surprises.next_due().unwrap();
        assert!((1_000 + 15 * MS_PER_MINUTE..=1_000 + 45 * MS_PER_MINUTE).contains(&due));
        surprises.set_level(SurpriseLevel::Off, 2_000);
        assert_eq!(surprises.next_due(), None);
    }

    #[test]
    fn a_storm_puts_the_wind_back_unless_someone_changed_it() {
        for user_changes_it in [false, true] {
            let mut airport = Airport::new(Preset::SingleRunway.config()).unwrap();
            let before = airport.snapshot().wind;
            let mut surprises = Surprises::new(3, 0, SurpriseLevel::Frequent);
            let mut storm_wind = None;
            let mut lifted = false;
            while let Some(at) = surprises.next_due().filter(|_| !lifted) {
                let _ = airport.apply(&Command::AdvanceTime { now_ms: at });
                let fired = surprises.fire(at, &airport.snapshot());
                let storm = fired
                    .alert
                    .is_some_and(|a| a.kind == SurpriseKind::Thunderstorm);
                let lifts = fired
                    .commands
                    .iter()
                    .any(|c| matches!(c, Command::LiftGroundStop { .. }));
                if storm_wind.is_none() && !storm {
                    continue;
                }
                for command in &fired.commands {
                    let _ = airport.apply(command);
                }
                if storm {
                    storm_wind = Some(airport.snapshot().wind);
                    assert_ne!(storm_wind, Some(before));
                    if user_changes_it {
                        let _ = airport.apply(&Command::SetWind {
                            direction_deg: 123,
                            speed_kt: 4,
                            gust_kt: None,
                        });
                    }
                }
                lifted = lifts;
            }
            assert!(lifted, "the storm never lifted");
            let after = airport.snapshot().wind;
            if user_changes_it {
                assert_eq!((after.direction_deg, after.speed_kt), (123, 4));
            } else {
                assert_eq!(after, before);
            }
        }
    }
}
