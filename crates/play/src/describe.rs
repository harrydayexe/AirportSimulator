//! One-line text for each airport output, shared by the CLI and the live session.

use airport::command::DivertReason;
use airport::{Output, RunwayMode, StopScope, Surface, Visibility};

/// `hh:mm:ss` for a simulated time.
#[must_use]
pub fn clock(ms: u64) -> String {
    let s = ms / 1_000;
    format!("{:02}:{:02}:{:02}", s / 3_600, s / 60 % 60, s % 60)
}

/// The line for one output about gates and taxiing.
#[must_use]
pub fn describe_ground(output: &Output) -> String {
    match output {
        Output::GateAssigned {
            flight,
            terminal,
            gate,
            at_ms,
            parks_ms,
        } => format!(
            "{} {flight} taxiing to {terminal} gate {gate}, there at {}",
            clock(*at_ms),
            clock(*parks_ms)
        ),
        Output::Parked {
            flight,
            terminal,
            gate,
            at_ms,
        } => format!(
            "{} {flight} parked at {terminal} gate {gate}",
            clock(*at_ms)
        ),
        Output::WaitingForGate { flight, at_ms } => {
            format!("{} {flight} waiting for a gate", clock(*at_ms))
        }
        Output::LeftGate {
            flight,
            terminal,
            gate,
            at_ms,
        } => format!("{} {flight} left {terminal} gate {gate}", clock(*at_ms)),
        Output::PushedBack {
            flight,
            runway,
            at_ms,
            ready_ms,
        } => format!(
            "{} {flight} pushed back for {runway}, there at {}",
            clock(*at_ms),
            clock(*ready_ms)
        ),
        Output::Rerouted {
            flight,
            runway,
            at_ms,
            ready_ms,
        } => format!(
            "{} {flight} taxiing on to {runway}, there at {}",
            clock(*at_ms),
            clock(*ready_ms)
        ),
        Output::GatesChanged {
            terminal,
            at_ms,
            gates,
        } => format!("{} {terminal} has {gates} gates open", clock(*at_ms)),
        Output::RunwayModeChanged {
            runway,
            at_ms,
            mode,
        } => format!(
            "{} {runway} now used for {}",
            clock(*at_ms),
            match mode {
                RunwayMode::Mixed => "landings and take-offs",
                RunwayMode::Landings => "landings",
                RunwayMode::TakeOffs => "take-offs",
            }
        ),
        Output::Cancelled { flight, at_ms } => format!(
            "{} {flight} cancelled: its aircraft diverted",
            clock(*at_ms)
        ),
        other => format!("{other:?}"),
    }
}

/// The line for one output, or `None` for outputs that print nothing.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one line per kind of output reads best in one place"
)]
pub fn describe(output: &Output) -> Option<String> {
    let tag = |emergency: &Option<_>| match emergency {
        Some(kind) => format!(" [{kind:?}]").to_lowercase(),
        None => String::new(),
    };
    Some(match output {
        Output::Accepted { .. } => return None,
        Output::GateAssigned { .. }
        | Output::Parked { .. }
        | Output::WaitingForGate { .. }
        | Output::LeftGate { .. }
        | Output::PushedBack { .. }
        | Output::Rerouted { .. }
        | Output::Cancelled { .. }
        | Output::RunwayModeChanged { .. }
        | Output::GatesChanged { .. } => describe_ground(output),
        Output::Rejected {
            subject,
            at_ms,
            reason,
        } => format!("{} {subject} rejected: {reason:?}", clock(*at_ms)),
        Output::Landed {
            flight,
            aircraft,
            runway,
            at_ms,
            delay_ms,
            emergency,
            ..
        } => format!(
            "{} {flight} ({aircraft}) landed on {runway}, delayed {} s{}",
            clock(*at_ms),
            delay_ms / 1_000,
            tag(emergency)
        ),
        Output::Departed {
            flight,
            aircraft,
            runway,
            at_ms,
            delay_ms,
            emergency,
            ..
        } => format!(
            "{} {flight} ({aircraft}) departed from {runway}, delayed {} s{}",
            clock(*at_ms),
            delay_ms / 1_000,
            tag(emergency)
        ),
        Output::ApproachStarted {
            flight,
            runway,
            at_ms,
            lands_ms,
        } => format!(
            "{} {flight} on final for {runway}, landing at {}",
            clock(*at_ms),
            clock(*lands_ms)
        ),
        Output::WentAround {
            flight,
            runway,
            at_ms,
            reason,
        } => format!(
            "{} {flight} went around from {runway}: {reason:?}",
            clock(*at_ms)
        ),
        Output::Diverted {
            flight,
            at_ms,
            delay_ms,
            reason,
        } => format!(
            "{} {flight} diverted after {} s: {}",
            clock(*at_ms),
            delay_ms / 1_000,
            match reason {
                DivertReason::HoldLimit => "held too long",
                DivertReason::NoRunway => "no runway it can use",
            }
        ),
        Output::EmergencyDeclared {
            flight,
            at_ms,
            kind,
        } => format!("{} {flight} declared {kind:?}", clock(*at_ms)),
        Output::RunwayClosed {
            runway,
            at_ms,
            reason,
            reopens_ms,
        } => format!(
            "{} runway {runway} closed until {}: {reason:?}",
            clock(*at_ms),
            clock(*reopens_ms)
        ),
        Output::RunwayOpened {
            runway,
            at_ms,
            reason,
            open,
        } => format!(
            "{} runway {runway} {}: {reason:?} over",
            clock(*at_ms),
            if *open { "open" } else { "still closed" }
        ),
        Output::RunwayInspection {
            runway,
            from_ms,
            until_ms,
        } => format!(
            "{} runway {runway} shut for inspection until {}",
            clock(*from_ms),
            clock(*until_ms)
        ),
        Output::ActiveRunways { at_ms, runways } => {
            format!("{} runways in use: {}", clock(*at_ms), runways.join(", "))
        }
        Output::WindChanged {
            at_ms,
            direction_deg,
            speed_kt,
            gust_kt,
        } => format!(
            "{} wind {direction_deg:03} at {speed_kt} kt{}",
            clock(*at_ms),
            gust_kt.map_or_else(String::new, |gust| format!(" gusting {gust}"))
        ),
        Output::ConditionsChanged {
            at_ms,
            visibility,
            surface,
        } => format!(
            "{} {} visibility, {} runways",
            clock(*at_ms),
            match visibility {
                Visibility::Good => "good",
                Visibility::Low => "low",
            },
            match surface {
                Surface::Dry => "dry",
                Surface::Wet => "wet",
            }
        ),
        Output::GroundStopStarted {
            at_ms,
            reason,
            scope,
        } => format!(
            "{} ground stop{}: {reason:?}",
            clock(*at_ms),
            match scope {
                StopScope::All => "",
                StopScope::Arrivals => " for arrivals",
                StopScope::Departures => " for departures",
            }
        ),
        Output::GroundStopLifted {
            at_ms,
            reason,
            clear,
        } => format!(
            "{} ground stop for {reason:?} lifted{}",
            clock(*at_ms),
            if *clear { "" } else { ", another remains" }
        ),
    })
}
