//! Seeded surprises: maydays, incidents, storms, fog and wind shifts,
//! drawn from the session's surprise stream and aimed from the snapshot.
//! The user can start one too, drawn from a stream of its own.

use std::collections::BTreeMap;

use airport::command::{Command, Emergency, Reason, RunwayMode, StopScope, Surface, Visibility};
use airport::state::Kind;
use airport::wind::angle_between;
use airport::{MS_PER_MINUTE, Ms, Snapshot, Wind};
use det::Rng;
use serde::{Deserialize, Serialize};

use crate::airports::Operations;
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// The wind turns 60 to 180 degrees, at 5 to 25 knots; at a real
    /// airport to another of its usual winds, for one to three hours.
    WindShift,
}

/// How far from the wind now a real airport's next wind is, at least.
const TURN_LEAST_DEG: u16 = 60;
/// How far a wind shift may be either way from the usual direction.
const DIRECTION_SPREAD_DEG: u16 = 20;
/// How far a wind shift may be either way from the usual speed.
const SPEED_SPREAD_KT: u16 = 4;
/// The least wind a wind shift brings.
const LEAST_WIND_KT: u16 = 3;
/// The shortest and longest time until a real airport's usual wind is back.
const USUAL_WIND_BACK_MINUTES: (u64, u64) = (60, 180);

/// The kinds with their weights at an invented airport.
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
    UsualWind { set: Wind },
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
            "Every runway in use is already closed",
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

/// The runways that are open and not on standby.
fn open_runways(snapshot: &Snapshot) -> Vec<&str> {
    snapshot
        .runways
        .iter()
        .filter(|r| r.closures.is_empty() && r.mode != RunwayMode::Standby)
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
    /// How the airport is run, if it is a real one.
    operations: Option<&'static Operations>,
    level: SurpriseLevel,
    items: BTreeMap<(Ms, u64), Item>,
    added: u64,
    started: u64,
    drawn: u64,
}

impl Surprises {
    /// A schedule at `level`, its first surprise drawn from time 0, with
    /// the user's triggers drawn from `trigger_seed`, for a real airport run
    /// as `operations` or an invented one.
    ///
    /// # Panics
    /// If a real airport has no usual wind.
    #[must_use]
    pub fn new(
        seed: u64,
        trigger_seed: u64,
        level: SurpriseLevel,
        operations: Option<&'static Operations>,
    ) -> Self {
        assert!(
            operations.is_none_or(|o| !o.winds.is_empty()),
            "surprises: an airport without wind"
        );
        let mut surprises = Self {
            rng: Rng::new(seed),
            trigger_rng: Rng::new(trigger_seed),
            operations,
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

    /// The user changed the visibility, the runways' surface or both, so the
    /// fog or the drying that was to change them back no longer does.
    ///
    /// # Panics
    /// If neither changed, or if a check on its own state fails, which would
    /// be a bug here or in the session.
    pub fn overrule(&mut self, visibility: bool, surface: bool) {
        assert!(visibility || surface, "surprises: nothing to overrule");
        let was = self.items.len();
        self.items.retain(|_, item| match item {
            Item::ClearFog { .. } => !visibility,
            Item::Dry { .. } => !surface,
            Item::Next | Item::LiftStorm { .. } | Item::UsualWind { .. } => true,
        });
        assert!(
            was - self.items.len() <= 2,
            "surprises: two endings of one kind"
        );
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
        let mut rng = self.trigger_rng.clone();
        let fired = self.start(kind, &mut rng, now, snapshot);
        self.trigger_rng = rng;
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
                let weights = self.weights();
                let kind = pick(&mut self.rng, &weights);
                // The details come from a stream of their own, so that what
                // they draw, which depends on the airport, changes nothing
                // about the surprises after this one.
                let mut rng = Rng::new(self.rng.next_u64());
                if refusal(kind, snapshot).is_some() {
                    return Fired::default();
                }
                let fired = self.start(kind, &mut rng, now, snapshot);
                if fired.alert.is_some() {
                    self.started += 1;
                }
                fired
            }
            Item::UsualWind { set } => self.end_shift(set, snapshot),
            Item::LiftStorm { previous, set } => {
                let mut commands = Vec::new();
                if storming(snapshot) {
                    commands.push(Command::LiftGroundStop {
                        reason: Reason::Storm,
                    });
                }
                // The storm's wind goes, unless someone has changed it since.
                if snapshot.wind == set {
                    commands.push(set_wind(previous));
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
            Item::ClearFog { previous } => Fired {
                commands: if snapshot.visibility == Visibility::Low {
                    vec![Command::SetConditions {
                        visibility: previous,
                        surface: snapshot.surface,
                    }]
                } else {
                    Vec::new()
                },
                alert: None,
            },
        }
    }

    /// Starts `kind`, which the airport as it is allows.
    fn start(&mut self, kind: SurpriseKind, rng: &mut Rng, now: Ms, snapshot: &Snapshot) -> Fired {
        assert_eq!(
            refusal(kind, snapshot),
            None,
            "surprises: {kind:?} cannot start"
        );
        match kind {
            SurpriseKind::Mayday | SurpriseKind::PanPan => {
                let flight = one_of(rng, &targets(kind, snapshot));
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
                        stops_ms: 0,
                    }],
                }
            }
            SurpriseKind::Incident => {
                let runway = one_of(rng, &open_runways(snapshot));
                let minutes = between(rng, 15, 45);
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
            SurpriseKind::Thunderstorm => self.storm(rng, now, snapshot),
            SurpriseKind::Fog => {
                let minutes = between(rng, 45, 120);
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
                let wind = if let Some(operations) = self.operations {
                    self.next_wind(operations, rng, now, snapshot.wind)
                } else {
                    let direction = turned(rng, snapshot.wind.direction_deg, 60, 180);
                    let speed = u16::try_from(between(rng, 5, 25)).expect("a few knots");
                    steady(direction, speed)
                };
                Fired {
                    alert: Some(Alert::new(
                        kind,
                        format!(
                            "Wind shift: {:03}° at {} kt",
                            wind.direction_deg, wind.speed_kt
                        ),
                    )),
                    commands: vec![set_wind(wind)],
                }
            }
        }
    }

    /// How often each kind comes here.
    fn weights(&self) -> [(SurpriseKind, u64); 6] {
        let mut weights = WEIGHTS;
        if let Some(operations) = self.operations {
            for ((_, weight), here) in weights.iter_mut().zip(operations.surprises) {
                *weight = here;
            }
        }
        assert!(
            weights.iter().any(|(_, weight)| *weight > 0),
            "surprises: none ever comes"
        );
        weights
    }

    /// The wind a real airport turns to from `current`: near another of its
    /// usual winds, until its usual wind comes back. Draws from `rng` as
    /// many times as an invented airport does.
    fn next_wind(
        &mut self,
        operations: &Operations,
        rng: &mut Rng,
        now: Ms,
        current: Wind,
    ) -> Wind {
        let far = |least: u16| -> Vec<((u16, u16), u64)> {
            let winds = operations.winds.iter();
            winds
                .filter(|(_, from, _)| angle_between(*from, current.direction_deg) > least)
                .map(|&(weight, from, kt)| ((from, kt), weight))
                .collect()
        };
        let mut others = far(TURN_LEAST_DEG);
        if others.is_empty() {
            others = far(0);
        }
        let (from, kt) = pick(rng, &others);
        let direction = nearby(rng, 360 + from, DIRECTION_SPREAD_DEG) % 360;
        let mut rest = Rng::new(rng.next_u64());
        let speed = nearby(&mut rest, kt, SPEED_SPREAD_KT).max(LEAST_WIND_KT);
        let wind = steady(direction, speed);
        let (soonest, latest) = USUAL_WIND_BACK_MINUTES;
        let back = now + between(&mut rest, soonest, latest) * MS_PER_MINUTE;
        self.items
            .retain(|_, item| !matches!(item, Item::UsualWind { .. }));
        self.add(back, Item::UsualWind { set: wind });
        wind
    }

    /// Ends a real airport's wind shift, which `set` the wind: its usual wind
    /// comes back, unless someone has changed it since. If a storm has, it
    /// comes back when the storm ends.
    fn end_shift(&mut self, set: Wind, snapshot: &Snapshot) -> Fired {
        let operations = self
            .operations
            .expect("only a real airport has a usual wind");
        let usual = usual_wind(operations);
        for item in self.items.values_mut() {
            if let Item::LiftStorm { previous, .. } = item
                && *previous == set
            {
                *previous = usual;
            }
        }
        Fired {
            commands: if snapshot.wind == set {
                vec![set_wind(usual)]
            } else {
                Vec::new()
            },
            alert: None,
        }
    }

    /// A storm, which wets dry runways until a while after it ends. If the
    /// last storm's runways are still drying they stay wet for this one,
    /// and dry when this one says.
    fn storm(&mut self, rng: &mut Rng, now: Ms, snapshot: &Snapshot) -> Fired {
        let lasts = between(rng, 10, 30);
        let dries = between(rng, 30, 60);
        let direction = turned(rng, snapshot.wind.direction_deg, 30, 90);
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
}

/// The wind an airport run as `operations` starts with and goes back to.
///
/// # Panics
/// If it has none.
#[must_use]
pub fn usual_wind(operations: &Operations) -> Wind {
    let &(_, from, kt) = operations.winds.first().expect("an airport has wind");
    assert!(from <= 360, "usual_wind: from {from}");
    steady(from % 360, kt)
}

fn steady(direction_deg: u16, speed_kt: u16) -> Wind {
    Wind {
        direction_deg,
        speed_kt,
        gust_kt: None,
    }
}

/// The command that makes the wind `wind`.
#[must_use]
pub fn set_wind(wind: Wind) -> Command {
    Command::SetWind {
        direction_deg: wind.direction_deg,
        speed_kt: wind.speed_kt,
        gust_kt: wind.gust_kt,
    }
}

/// One of `choices` by weight.
fn pick<T: Copy>(rng: &mut Rng, choices: &[(T, u64)]) -> T {
    let total: u64 = choices.iter().map(|(_, weight)| weight).sum();
    assert!(total > 0, "surprises: nothing has any weight");
    let mut roll = rng.below(total);
    for &(choice, weight) in choices {
        if roll < weight {
            return choice;
        }
        roll -= weight;
    }
    unreachable!("surprises: a roll beyond the total weight")
}

/// `value` or up to `spread` either way.
fn nearby(rng: &mut Rng, value: u16, spread: u16) -> u16 {
    let by = u16::try_from(between(rng, 0, u64::from(2 * spread))).expect("a small spread");
    let near = (value + by).saturating_sub(spread);
    assert!(near.abs_diff(value) <= spread, "nearby: {near} to {value}");
    near
}

fn between(rng: &mut Rng, low: Ms, high: Ms) -> Ms {
    assert!(low <= high, "surprises: range {low}..{high}");
    low + rng.below(high - low + 1)
}

fn one_of(rng: &mut Rng, names: &[&str]) -> String {
    assert!(!names.is_empty(), "surprises: nothing to choose from");
    let index = rng.below(names.len() as u64);
    names[usize::try_from(index).expect("an index")].to_owned()
}

/// `from` degrees turned by `low` to `high` degrees, either way.
fn turned(rng: &mut Rng, from: u16, low: u64, high: u64) -> u16 {
    let by = u16::try_from(between(rng, low, high)).expect("under a full turn");
    let to = if rng.below(2) == 0 {
        (from % 360 + by) % 360
    } else {
        (from % 360 + 360 - by) % 360
    };
    assert!(to < 360, "surprises: wind {to}");
    to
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
            let mut surprises = Surprises::new(det::mix(7, 2), 0, level, None);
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
        let mut surprises = Surprises::new(1, 0, SurpriseLevel::Off, None);
        assert_eq!(surprises.next_due(), None);
        surprises.set_level(SurpriseLevel::Frequent, 1_000);
        let due = surprises.next_due().unwrap();
        assert!((1_000 + 15 * MS_PER_MINUTE..=1_000 + 45 * MS_PER_MINUTE).contains(&due));
        surprises.set_level(SurpriseLevel::Off, 2_000);
        assert_eq!(surprises.next_due(), None);
    }

    #[test]
    fn the_airport_changes_neither_when_surprises_come_nor_which() {
        let stocked = stocked_snapshot();
        let empty = Airport::new(Preset::SingleRunway.config())
            .unwrap()
            .snapshot();
        let mut foggy = stocked.clone();
        foggy.visibility = Visibility::Low;
        let drawn = |seed, base: &Snapshot| {
            let mut surprises = Surprises::new(seed, 0, SurpriseLevel::Frequent, None);
            let mut kinds = BTreeMap::new();
            while let Some(at) = surprises.next_due().filter(|&at| at < 5 * MS_PER_DAY) {
                let mut snapshot = base.clone();
                snapshot.now_ms = at;
                let before = surprises.drawn();
                let fired = surprises.fire(at, &snapshot);
                if surprises.drawn() > before {
                    kinds.insert(at, fired.alert.map(|alert| alert.kind));
                }
            }
            kinds
        };
        for seed in 0..20 {
            let all = drawn(seed, &stocked);
            assert!(all.len() > 100, "seed {seed}: {}", all.len());
            for base in [&empty, &foggy] {
                let fewer = drawn(seed, base);
                assert!(fewer.values().any(Option::is_none), "seed {seed}");
                assert!(all.keys().eq(fewer.keys()), "seed {seed}: other times");
                for (at, kind) in fewer.iter().filter(|(_, kind)| kind.is_some()) {
                    assert_eq!(all[at], *kind, "seed {seed} at {at}");
                }
            }
        }
    }

    #[test]
    fn a_storm_puts_the_wind_back_unless_someone_changed_it() {
        for user_changes_it in [false, true] {
            let mut airport = Airport::new(Preset::SingleRunway.config()).unwrap();
            let before = airport.snapshot().wind;
            let mut surprises = Surprises::new(3, 0, SurpriseLevel::Frequent, None);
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

    /// Plays Kennedy's wind shifts alone, `shifts` of them, letting each end
    /// if `they_end` or sending the next while the last still blows. Returns
    /// how many blew from near each of its winds.
    fn kennedy_shifts(shifts: u32, they_end: bool) -> Vec<u32> {
        let kennedy = Preset::Kennedy.operations().unwrap();
        let mut airport = Airport::new(Preset::SingleRunway.config()).unwrap();
        let _ = airport.apply(&set_wind(usual_wind(kennedy)));
        let mut surprises = Surprises::new(5, 6, SurpriseLevel::Off, Some(kennedy));
        let mut seen = vec![0; kennedy.winds.len()];
        for _ in 0..shifts {
            let before = airport.snapshot();
            let fired = surprises
                .trigger(SurpriseKind::WindShift, before.now_ms, &before)
                .unwrap();
            for command in &fired.commands {
                let _ = airport.apply(command);
            }
            let wind = airport.snapshot().wind;
            let mut near = (0..kennedy.winds.len()).filter(|&i| {
                let (_, from, kt) = kennedy.winds[i];
                angle_between(from, wind.direction_deg) <= DIRECTION_SPREAD_DEG
                    && kt.abs_diff(wind.speed_kt) <= SPEED_SPREAD_KT
                    && angle_between(from, before.wind.direction_deg) > TURN_LEAST_DEG
            });
            seen[near.next().expect("near one of its winds")] += 1;
            assert_eq!(near.next(), None, "{wind:?}");
            assert!(wind.speed_kt >= LEAST_WIND_KT && wind.gust_kt.is_none());
            let back = surprises.next_due().expect("it ends");
            let (soonest, latest) = USUAL_WIND_BACK_MINUTES;
            let lasts = back - before.now_ms;
            assert!((soonest * MS_PER_MINUTE..=latest * MS_PER_MINUTE).contains(&lasts));
            let now_ms = if they_end { back } else { before.now_ms + 1 };
            let _ = airport.apply(&Command::AdvanceTime { now_ms });
            if they_end {
                for command in surprises.fire(back, &airport.snapshot()).commands {
                    let _ = airport.apply(&command);
                }
                assert_eq!(airport.snapshot().wind, usual_wind(kennedy));
                assert_eq!(surprises.next_due(), None);
            }
        }
        seen
    }

    #[test]
    fn kennedy_sees_all_its_winds_and_every_shift_ends() {
        // From the usual 310 the others are 200, 040 and 140, weighing 35, 20
        // and 10 of 65: 538, 308 and 154 in a thousand.
        let seen = kennedy_shifts(1_000, true);
        assert_eq!(seen[0], 0);
        for (count, expected) in seen[1..].iter().zip([538_u32, 308, 154]) {
            assert!(count.abs_diff(expected) < 60, "{seen:?}");
        }
        let seen = kennedy_shifts(1_000, false);
        assert!(seen.iter().all(|&count| count > 50), "{seen:?}");
    }

    /// San Francisco on one runway, with its wind turned by a shift.
    fn shifted() -> (Airport, Surprises, Wind) {
        let operations = Preset::SanFrancisco.operations().unwrap();
        let mut airport = Airport::new(Preset::SingleRunway.config()).unwrap();
        let _ = airport.apply(&set_wind(usual_wind(operations)));
        let mut surprises = Surprises::new(1, 2, SurpriseLevel::Off, Some(operations));
        trigger(&mut airport, &mut surprises, SurpriseKind::WindShift);
        (airport, surprises, usual_wind(operations))
    }

    fn trigger(airport: &mut Airport, surprises: &mut Surprises, kind: SurpriseKind) {
        let snapshot = airport.snapshot();
        let fired = surprises.trigger(kind, snapshot.now_ms, &snapshot).unwrap();
        for command in &fired.commands {
            let _ = airport.apply(command);
        }
    }

    /// Lets everything scheduled happen.
    fn run_out(airport: &mut Airport, surprises: &mut Surprises) {
        while let Some(now_ms) = surprises.next_due() {
            let _ = airport.apply(&Command::AdvanceTime { now_ms });
            for command in surprises.fire(now_ms, &airport.snapshot()).commands {
                let _ = airport.apply(&command);
            }
        }
    }

    #[test]
    fn a_wind_the_user_sets_after_a_shift_is_left_alone() {
        let (mut airport, mut surprises, _) = shifted();
        let _ = airport.apply(&set_wind(steady(123, 7)));
        run_out(&mut airport, &mut surprises);
        assert_eq!(airport.snapshot().wind, steady(123, 7));
    }

    #[test]
    fn the_usual_wind_comes_back_after_a_storm_that_outlasts_the_shift() {
        let (mut airport, mut surprises, usual) = shifted();
        let due = surprises.next_due().unwrap();
        // The storm starts a minute before the shift would end.
        let _ = airport.apply(&Command::AdvanceTime {
            now_ms: due - MS_PER_MINUTE,
        });
        trigger(&mut airport, &mut surprises, SurpriseKind::Thunderstorm);
        assert!(airport.snapshot().wind.gust_kt.is_some());
        run_out(&mut airport, &mut surprises);
        assert_eq!(airport.snapshot().wind, usual);
    }

    #[test]
    fn an_incident_leaves_runways_on_standby_alone() {
        let mut airport = Airport::new(Preset::ParallelsAndCrossing.config()).unwrap();
        let _ = airport.apply(&Command::UseRunways {
            plan: vec![airport::command::RunwayUse {
                end: "27L".to_owned(),
                mode: RunwayMode::Mixed,
            }],
        });
        let mut surprises = Surprises::new(1, 2, SurpriseLevel::Off, None);
        let snapshot = airport.snapshot();
        assert_eq!(open_runways(&snapshot), ["09R/27L"]);
        trigger(&mut airport, &mut surprises, SurpriseKind::Incident);
        assert_eq!(
            refusal(SurpriseKind::Incident, &airport.snapshot()),
            Some("Every runway in use is already closed")
        );
    }

    #[test]
    fn a_surprise_takes_as_many_draws_at_every_airport() {
        let snapshot = stocked_snapshot();
        for kind in WEIGHTS.map(|(kind, _)| kind) {
            let mut after: Vec<Rng> = Preset::ALL
                .iter()
                .map(|preset| {
                    let level = SurpriseLevel::Off;
                    let mut surprises = Surprises::new(1, 77, level, preset.operations());
                    surprises.trigger(kind, 0, &snapshot).unwrap();
                    surprises.trigger_rng
                })
                .collect();
            let next: Vec<u64> = after.iter_mut().map(Rng::next_u64).collect();
            assert!(next.windows(2).all(|w| w[0] == w[1]), "{kind:?}: {next:?}");
        }
    }

    #[test]
    fn foggy_airports_get_fog_and_stormy_ones_storms() {
        let base = stocked_snapshot();
        let count = |preset: Preset, kind: SurpriseKind| {
            let level = SurpriseLevel::Frequent;
            let mut surprises = Surprises::new(9, 0, level, preset.operations());
            let mut count = 0;
            while let Some(at) = surprises.next_due().filter(|&at| at < 100 * MS_PER_DAY) {
                let mut snapshot = base.clone();
                snapshot.now_ms = at;
                let alert = surprises.fire(at, &snapshot).alert;
                count += u32::from(alert.is_some_and(|a| a.kind == kind));
            }
            count
        };
        // Weights 4 and 1 of 13, then 3 and 1 of 13.
        let (fog, storm) = (SurpriseKind::Fog, SurpriseKind::Thunderstorm);
        let foggy = count(Preset::SanFrancisco, fog);
        assert!(foggy > 3 * count(Preset::HongKong, fog), "{foggy}");
        let stormy = count(Preset::HongKong, storm);
        assert!(stormy > 2 * count(Preset::SanFrancisco, storm), "{stormy}");
    }
}
