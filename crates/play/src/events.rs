//! Lines for the event log: one for each output worth showing, with its
//! kind and severity, and the text from [`crate::describe`].

use airport::{Ms, Output};
use serde::{Deserialize, Serialize};

use crate::describe::{describe_with, refusal_text, time_of_day};
use crate::motion::output_time;

/// What an event line is about. The numbers are part of the browser API:
/// add kinds at the end and never reorder them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum EventKind {
    /// A command was refused.
    Rejected,
    /// A flight landed.
    Landed,
    /// A flight took off.
    Departed,
    /// An arrival started its final approach.
    ApproachStarted,
    /// An arrival went around.
    WentAround,
    /// An arrival diverted.
    Diverted,
    /// A flight declared an emergency.
    Emergency,
    /// A runway closed.
    RunwayClosed,
    /// A runway closure was lifted.
    RunwayOpened,
    /// A runway is shut for inspection.
    Inspection,
    /// The runway directions in use changed.
    ActiveRunways,
    /// The wind changed.
    Wind,
    /// A ground stop started.
    GroundStop,
    /// A ground stop was lifted.
    GroundStopLifted,
    /// A plane was given a gate.
    GateAssigned,
    /// A plane parked at its gate.
    Parked,
    /// A plane waits for a gate.
    WaitingForGate,
    /// A plane left its gate.
    LeftGate,
    /// A departure pushed back.
    PushedBack,
    /// A departure taxis to another runway.
    Rerouted,
    /// An onward flight was cancelled.
    Cancelled,
    /// What a runway is used for changed.
    RunwayMode,
    /// Visibility or the surface changed.
    Conditions,
    /// A terminal's open gates changed.
    Gates,
    /// A seeded surprise started.
    Surprise,
}

/// How much an event matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Severity {
    /// Routine.
    Info,
    /// Go-arounds, diversions, closures and stops.
    Warning,
    /// Emergencies, inspections and surprises.
    Alert,
}

/// One line of the event log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventLine {
    /// Sim seconds when it happened.
    pub at_s: u32,
    /// What it is about.
    pub kind: EventKind,
    /// How much it matters.
    pub severity: Severity,
    /// The flight it concerns, if one.
    pub flight: Option<String>,
    /// The runway it concerns, if one.
    pub runway: Option<String>,
    /// What happened, in words.
    pub text: String,
}

/// Whole sim seconds, saturating at `u32::MAX`.
#[must_use]
pub fn seconds(ms: Ms) -> u32 {
    u32::try_from(ms / 1_000).unwrap_or(u32::MAX)
}

/// The text of [`describe_with`] without its leading clock, other times
/// written as times of day, and a refusal with its reason in words. An
/// inspection is told as its plane lands, when nobody knows yet how long
/// the plane will stand on the runway, so its end is left out.
fn text_of(output: &Output) -> Option<String> {
    if let Output::Rejected { reason, .. } = output {
        return Some(format!("Refused: {}", refusal_text(*reason)));
    }
    if let Output::RunwayInspection { runway, .. } = output {
        return Some(format!("runway {runway} shut for inspection"));
    }
    let line = describe_with(output, &time_of_day)?;
    let text = match line.split_once(' ') {
        Some((_, rest)) => rest.to_owned(),
        None => line,
    };
    Some(text)
}

/// The event line for `output`, if it is worth one.
///
/// # Panics
/// Never, unless a check on its own state fails, which would be a bug here.
#[must_use]
pub fn line_for(output: &Output) -> Option<EventLine> {
    use EventKind as K;
    use Severity::{Alert, Info, Warning};
    // An inspection is told when it starts, which may lie ahead.
    let at = match output {
        Output::RunwayInspection { from_ms, .. } => *from_ms,
        _ => output_time(output)?,
    };
    let text = text_of(output)?;
    let (kind, severity, flight, runway): (EventKind, Severity, Option<&str>, Option<&str>) =
        match output {
            Output::Accepted { .. } => return None,
            Output::Rejected { subject, .. } => (K::Rejected, Warning, Some(subject), None),
            Output::Landed { flight, runway, .. } => (K::Landed, Info, Some(flight), Some(runway)),
            Output::Departed { flight, runway, .. } => {
                (K::Departed, Info, Some(flight), Some(runway))
            }
            Output::ApproachStarted { flight, runway, .. } => {
                (K::ApproachStarted, Info, Some(flight), Some(runway))
            }
            Output::WentAround { flight, runway, .. } => {
                (K::WentAround, Warning, Some(flight), Some(runway))
            }
            Output::Diverted { flight, .. } => (K::Diverted, Warning, Some(flight), None),
            Output::EmergencyDeclared { flight, .. } => (K::Emergency, Alert, Some(flight), None),
            Output::RunwayClosed { runway, .. } => (K::RunwayClosed, Warning, None, Some(runway)),
            Output::RunwayOpened { runway, .. } => (K::RunwayOpened, Info, None, Some(runway)),
            Output::RunwayInspection { runway, .. } => (K::Inspection, Alert, None, Some(runway)),
            Output::ActiveRunways { .. } => (K::ActiveRunways, Info, None, None),
            Output::WindChanged { .. } => (K::Wind, Info, None, None),
            Output::GroundStopStarted { .. } => (K::GroundStop, Warning, None, None),
            Output::GroundStopLifted { .. } => (K::GroundStopLifted, Info, None, None),
            Output::GateAssigned { flight, .. } => (K::GateAssigned, Info, Some(flight), None),
            Output::Parked { flight, .. } => (K::Parked, Info, Some(flight), None),
            Output::WaitingForGate { flight, .. } => (K::WaitingForGate, Info, Some(flight), None),
            Output::LeftGate { flight, .. } => (K::LeftGate, Info, Some(flight), None),
            Output::PushedBack { flight, runway, .. } => {
                (K::PushedBack, Info, Some(flight), Some(runway))
            }
            Output::Rerouted { flight, runway, .. } => {
                (K::Rerouted, Info, Some(flight), Some(runway))
            }
            Output::Cancelled { flight, .. } => (K::Cancelled, Warning, Some(flight), None),
            Output::RunwayModeChanged { runway, .. } => (K::RunwayMode, Info, None, Some(runway)),
            Output::ConditionsChanged { .. } => (K::Conditions, Info, None, None),
            Output::GatesChanged { .. } => (K::Gates, Info, None, None),
        };
    assert!(!text.is_empty(), "events: empty text for {kind:?}");
    let line = EventLine {
        at_s: seconds(at),
        kind,
        severity,
        // A refused command can name no flight; say none.
        flight: flight.filter(|f| !f.is_empty()).map(str::to_owned),
        runway: runway.map(str::to_owned),
        text,
    };
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inspection_is_an_alert_at_its_start_and_a_nameless_flight_is_none() {
        let line = line_for(&Output::RunwayInspection {
            runway: "09/27".to_owned(),
            from_ms: 90_000,
            until_ms: 990_000,
        })
        .expect("an inspection line");
        assert_eq!(
            (line.kind, line.severity, line.at_s),
            (EventKind::Inspection, Severity::Alert, 90)
        );
        assert_eq!(line.runway.as_deref(), Some("09/27"));
        assert_eq!(line.text, "runway 09/27 shut for inspection");
        let line = line_for(&Output::Rejected {
            at_ms: 0,
            subject: String::new(),
            reason: airport::command::RejectReason::UnknownFlight,
        })
        .expect("a rejection line");
        assert_eq!(line.flight, None);
    }
}
