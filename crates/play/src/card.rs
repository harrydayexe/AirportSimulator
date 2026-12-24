//! The card shown for one aircraft the user has chosen, in words.

use airport::command::Emergency;
use airport::{MS_PER_MINUTE, Ms};
use serde::{Deserialize, Serialize};

use crate::describe::{hour_and_minute, stopped_on};
use crate::looks::look_of;
use crate::motion::Track;
use crate::scene::Scene;
use crate::track::Phase;

/// What the card of one aircraft says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// The flight it is now.
    pub flight: String,
    /// Its type in words, such as "Airbus A320".
    pub aircraft: String,
    /// What it is doing in words, such as "Taxiing to gate 14".
    pub doing: String,
    /// How late it is in words, such as "12 min late".
    pub delay: String,
    /// Its gate or runway in words, such as "Gate 14" or "Runway 27L";
    /// empty while it has neither.
    pub place: String,
    /// The flight it leaves as and when, such as "Leaves as BAW12, due
    /// 10:15"; empty if there is none.
    pub onward: String,
    /// Whether it can declare an emergency, or a worse one.
    pub can_declare: bool,
    /// Whether it can declare the lesser emergency, a pan-pan.
    pub can_pan_pan: bool,
}

impl Card {
    /// The card of `track` at `t`, if it is in the scene then. It can
    /// still declare the emergencies in `declarable`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn of(track: &Track, scene: &Scene, t: Ms, declarable: &[Emergency]) -> Option<Self> {
        if track.appears_ms() > t || track.removes_ms.is_some_and(|r| r <= t) {
            return None;
        }
        let phase = track.leg_at(t)?.phase;
        let card = Self {
            flight: track.flight.clone(),
            aircraft: look_of(airport::data::aircraft(track.aircraft).icao)
                .name
                .to_owned(),
            doing: doing(track, scene, phase),
            delay: lateness(track.late_ms(t)),
            place: place(track, scene, phase),
            onward: track.leaves_as().map_or_else(String::new, |(flight, due)| {
                format!("Leaves as {flight}, due {}", hour_and_minute(due))
            }),
            can_declare: !declarable.is_empty(),
            can_pan_pan: declarable.contains(&Emergency::PanPan),
        };
        assert!(!card.doing.is_empty(), "card: {phase:?} has no words");
        assert!(!card.delay.is_empty(), "card: no words for its delay");
        Some(card)
    }
}

/// How late `ms` is, in whole minutes.
fn lateness(ms: Ms) -> String {
    match ms / MS_PER_MINUTE {
        0 => "On time".to_owned(),
        minutes => format!("{minutes} min late"),
    }
}

/// The gate `track` is at or bound for in `phase`, or else the runway end
/// it is using or bound for.
fn place(track: &Track, scene: &Scene, phase: Phase) -> String {
    let runway = || {
        let on = track.end_name(scene);
        on.map_or_else(String::new, |end| format!("Runway {end}"))
    };
    let place = match phase {
        Phase::TaxiIn | Phase::AtGate | Phase::AtStand | Phase::Pushback => {
            track.gate(scene).map_or_else(String::new, |gate| {
                let (first, rest) = gate.split_at(1);
                first.to_uppercase() + rest
            })
        }
        Phase::Approach
        | Phase::Rollout
        | Phase::Stopped
        | Phase::TaxiOut
        | Phase::HoldingShort
        | Phase::TakeOffRoll
        | Phase::Climb => runway(),
        Phase::Inbound
        | Phase::Holding
        | Phase::GoAround
        | Phase::WaitingForGate
        | Phase::Diverting => String::new(),
    };
    assert!(
        phase != Phase::AtGate || !place.is_empty(),
        "card: {} is at a gate with no number",
        track.flight
    );
    place
}

/// What `track` is doing in `phase`, with the runway end or gate it is
/// doing it at.
fn doing(track: &Track, scene: &Scene, phase: Phase) -> String {
    let end = track.end_name(scene).unwrap_or("the runway");
    let gate = track
        .gate(scene)
        .unwrap_or_else(|| "a remote stand".to_owned());
    assert!(
        !end.is_empty() && !gate.is_empty(),
        "card: a place with no name"
    );
    match phase {
        Phase::Inbound => "Flying in".to_owned(),
        Phase::Holding => "Waiting to land".to_owned(),
        Phase::Approach => format!("Landing on {end}"),
        Phase::GoAround => "Going around to try again".to_owned(),
        Phase::Rollout => format!("Landed on {end}"),
        Phase::Stopped => stopped_on(&track.flight, end),
        Phase::TaxiIn => format!("Taxiing to {gate}"),
        Phase::WaitingForGate => "Waiting for a gate".to_owned(),
        Phase::AtGate | Phase::AtStand => format!("Parked at {gate}"),
        Phase::Pushback => format!("Pushing back from {gate}"),
        Phase::TaxiOut => format!("Taxiing to {end}"),
        Phase::HoldingShort => format!("Waiting to take off from {end}"),
        Phase::TakeOffRoll => format!("Taking off from {end}"),
        Phase::Climb => "Climbing away".to_owned(),
        Phase::Diverting => "Diverting to another airport".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lateness_is_in_whole_minutes() {
        assert_eq!(lateness(59_999), "On time");
        assert_eq!(lateness(60_000), "1 min late");
        assert_eq!(lateness(12 * MS_PER_MINUTE + 30_000), "12 min late");
    }
}
