//! One-line text for each airport output, shared by the CLI and the live session.

use airport::command::{DivertReason, Emergency, GoAroundReason, Reason, RejectReason};
use airport::{Output, RunwayMode, StopScope, Surface, Visibility};

/// `hh:mm:ss` for a simulated time.
#[must_use]
pub fn clock(ms: u64) -> String {
    let s = ms / 1_000;
    format!("{:02}:{:02}:{:02}", s / 3_600, s / 60 % 60, s % 60)
}

/// Sim time `ms` as a time of day, `hh:mm:ss`, with sim time 0 at 06:00:
/// the clock the live session shows.
///
/// # Panics
/// Never: `clock` always writes eight characters for a time within a day.
#[must_use]
pub fn time_of_day(ms: u64) -> String {
    const DAY_MS: u64 = 24 * 3_600_000;
    let text = clock((ms % DAY_MS + 6 * 3_600_000) % DAY_MS);
    assert_eq!(text.len(), 8, "time of day: {text}");
    text
}

/// Sim time `ms` as a time of day without its seconds, `hh:mm`, with sim
/// time 0 at 06:00.
///
/// # Panics
/// Never: a time of day always has its seconds last.
#[must_use]
pub fn hour_and_minute(ms: u64) -> String {
    let full = time_of_day(ms);
    let (text, seconds) = full.rsplit_once(':').expect("hh:mm:ss");
    assert!(
        text.len() == 5 && seconds.len() == 2,
        "hour_and_minute: {full}"
    );
    text.to_owned()
}

/// What is happening while `flight` stands on the runway after landing on
/// `end` with a mayday. Nobody there knows when it will move off.
///
/// # Panics
/// If the flight or the runway end has no name.
#[must_use]
pub fn stopped_on(flight: &str, end: &str) -> String {
    assert!(!flight.is_empty(), "stopped_on: no flight");
    assert!(!end.is_empty(), "stopped_on: {flight} on no runway");
    format!("{flight} stopped on {end}, emergency services attending")
}

/// The name of an emergency, as a sentence starts with it.
#[must_use]
pub fn emergency_name(kind: Emergency) -> &'static str {
    match kind {
        Emergency::Mayday => "Mayday",
        Emergency::PanPan => "Pan-pan",
    }
}

/// Why a runway closed or movements stopped, in words, if there is more to
/// say than that someone asked.
fn reason_name(reason: Reason) -> Option<&'static str> {
    match reason {
        Reason::Maintenance => Some("maintenance"),
        Reason::Storm => Some("storm"),
        Reason::Curfew => Some("curfew"),
        Reason::Incident => Some("incident"),
        Reason::Other => None,
    }
}

/// Why the airport refused a command, in words.
#[must_use]
pub fn refusal_text(reason: RejectReason) -> &'static str {
    match reason {
        RejectReason::DuplicateFlight => "That flight has been here before",
        RejectReason::UnknownAircraft => "The airport does not know that aircraft type",
        RejectReason::NoSuitableRunway => "No runway here is long enough for it",
        RejectReason::UnknownFlight => "That flight is not waiting",
        RejectReason::UnknownRunway => "There is no such runway",
        RejectReason::InvalidWind => {
            "Wind comes from 0 to 360 degrees, and gusts are no slower than the wind"
        }
        RejectReason::InvalidTime => "That time is too far away",
        RejectReason::UnknownTerminal => "There is no such terminal",
        RejectReason::TooManyGates => "That is more gates than the terminal can have",
        RejectReason::NoGates => "This airport has no gates",
        RejectReason::RunwayUsedTwice => "A runway can only be used from one end at a time",
    }
}

/// The line for one output about gates and taxiing, with times as
/// [`clock`] writes them.
#[must_use]
pub fn describe_ground(output: &Output) -> String {
    describe_ground_with(output, &clock)
}

/// The line for one output about gates and taxiing, with times as `clock`
/// writes them.
#[must_use]
pub fn describe_ground_with(output: &Output, clock: &dyn Fn(u64) -> String) -> String {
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
            "{} {runway} now {}",
            clock(*at_ms),
            match mode {
                RunwayMode::Mixed => "used for landings and take-offs",
                RunwayMode::Landings => "used for landings",
                RunwayMode::TakeOffs => "used for take-offs",
                RunwayMode::Standby => "on standby",
            }
        ),
        Output::Cancelled { flight, at_ms } => format!(
            "{} {flight} cancelled: its aircraft diverted",
            clock(*at_ms)
        ),
        other => format!("{other:?}"),
    }
}

/// The line for one output, or `None` for outputs that print nothing,
/// with times as [`clock`] writes them.
#[must_use]
pub fn describe(output: &Output) -> Option<String> {
    describe_with(output, &clock)
}

/// The line for one output, or `None` for outputs that print nothing,
/// with times as `clock` writes them.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one line per kind of output reads best in one place"
)]
pub fn describe_with(output: &Output, clock: &dyn Fn(u64) -> String) -> Option<String> {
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
        | Output::GatesChanged { .. } => describe_ground_with(output, clock),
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
            "{} {flight} went around from {runway}: {}",
            clock(*at_ms),
            match reason {
                GoAroundReason::RunwayClosed => "the runway closed",
                GoAroundReason::RunwayChanged => "the runways in use changed",
                GoAroundReason::Stopped => "landings stopped",
                GoAroundReason::Emergency => "an emergency came first",
                GoAroundReason::Inspection => "the runway needs inspecting",
                GoAroundReason::Conditions => "the weather got worse",
            }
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
        } => format!(
            "{} {flight} declared a {}",
            clock(*at_ms),
            emergency_name(*kind).to_lowercase()
        ),
        Output::RunwayClosed {
            runway,
            at_ms,
            reason,
            reopens_ms,
        } => format!(
            "{} runway {runway} closed until {}{}",
            clock(*at_ms),
            clock(*reopens_ms),
            reason_name(*reason).map_or_else(String::new, |why| format!(": {why}"))
        ),
        Output::RunwayOpened {
            runway,
            at_ms,
            reason,
            open,
        } => format!(
            "{} runway {runway} {}{}",
            clock(*at_ms),
            if *open { "open" } else { "still closed" },
            reason_name(*reason).map_or_else(String::new, |why| format!(": {why} over"))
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
            "{} ground stop{}{}",
            clock(*at_ms),
            match scope {
                StopScope::All => "",
                StopScope::Arrivals => " for arrivals",
                StopScope::Departures => " for departures",
            },
            reason_name(*reason).map_or_else(String::new, |why| format!(": {why}"))
        ),
        Output::GroundStopLifted {
            at_ms,
            reason,
            clear,
        } => format!(
            "{} ground stop{} lifted{}",
            clock(*at_ms),
            reason_name(*reason).map_or_else(String::new, |why| format!(" for {why}")),
            if *clear { "" } else { ", another remains" }
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::{clock, hour_and_minute, time_of_day};

    #[test]
    fn the_live_clock_starts_at_six_and_wraps_at_midnight() {
        assert_eq!(clock(0), "00:00:00");
        assert_eq!(time_of_day(0), "06:00:00");
        assert_eq!(time_of_day(45 * 60_000 + 8_000), "06:45:08");
        assert_eq!(hour_and_minute(45 * 60_000 + 8_000), "06:45");
        // 18 hours after 06:00 is midnight; 19 h 1 min is 01:01 the next day.
        assert_eq!(time_of_day(18 * 3_600_000), "00:00:00");
        assert_eq!(time_of_day(19 * 3_600_000 + 60_000), "01:01:00");
    }
}
