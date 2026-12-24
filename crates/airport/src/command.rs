//! What goes into an airport (commands) and what comes out (outputs).
//!
//! Every time is simulated milliseconds ([`Ms`]). A flight is named by its
//! identifier (e.g. `BAW123`), an aircraft by its ICAO type designator (e.g.
//! `A320`).

use serde::{Deserialize, Serialize};

use crate::Ms;

/// What a runway is used for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunwayMode {
    /// Landings and take-offs.
    #[default]
    Mixed,
    /// Landings only, except for emergencies.
    Landings,
    /// Take-offs only, except for emergencies.
    TakeOffs,
    /// Nothing at all, not even an emergency.
    Standby,
}

impl RunwayMode {
    /// Whether an ordinary flight landing (`true`) or taking off may use a
    /// runway in this mode.
    #[must_use]
    pub fn allows(self, landing: bool) -> bool {
        match self {
            Self::Mixed => true,
            Self::Landings => landing,
            Self::TakeOffs => !landing,
            Self::Standby => false,
        }
    }

    /// Whether any flight landing (`true`) or taking off may use a runway in
    /// this mode: an ordinary one if the mode allows it, an `emergency`
    /// unless the runway is on standby.
    #[must_use]
    pub fn admits(self, landing: bool, emergency: bool) -> bool {
        self != Self::Standby && (emergency || self.allows(landing))
    }
}

/// One runway end in a plan, and what the runway is used for from it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RunwayUse {
    /// The end's name, e.g. `27R`.
    pub end: String,
    /// What it is for.
    pub mode: RunwayMode,
}

/// How far pilots can see on approach.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Landings are spaced by wake and radar minimums.
    #[default]
    Good,
    /// Landings are spaced at least
    /// [`LOW_VISIBILITY_SEPARATION_NM`](crate::data::LOW_VISIBILITY_SEPARATION_NM)
    /// apart.
    Low,
}

/// The state of every runway's surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// Each aircraft needs the runway length in its performance table.
    #[default]
    Dry,
    /// Landings take longer to clear the runway, and each aircraft needs
    /// more of it (see [`WET_EXTRA_OCCUPANCY_MS`](crate::data::WET_EXTRA_OCCUPANCY_MS)
    /// and [`WET_LENGTH_PERCENT`](crate::data::WET_LENGTH_PERCENT)).
    Wet,
}

/// Why a runway is closed or movements are stopped. Closures and ground
/// stops are tracked per reason, so a storm closure and a maintenance
/// closure of the same runway can overlap and be lifted separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Planned work on the runway or airfield.
    Maintenance,
    /// Weather unsafe for movements.
    Storm,
    /// Night-time noise restrictions.
    Curfew,
    /// An accident or obstruction.
    Incident,
    /// Any other reason.
    Other,
}

/// Which movements a ground stop halts. An emergency may land during any
/// stop.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum StopScope {
    /// Landings, take-offs and pushbacks.
    #[default]
    All,
    /// Landings only: approaches are broken off and none start.
    Arrivals,
    /// Take-offs and pushbacks only: departures wait, at their gates if
    /// they have not left them.
    Departures,
}

impl StopScope {
    /// Whether this stop halts ordinary landings.
    #[must_use]
    pub fn stops_arrivals(self) -> bool {
        matches!(self, Self::All | Self::Arrivals)
    }

    /// Whether this stop halts take-offs and pushbacks.
    #[must_use]
    pub fn stops_departures(self) -> bool {
        matches!(self, Self::All | Self::Departures)
    }
}

/// The two levels of declared emergency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Emergency {
    /// Urgent.
    PanPan,
    /// Life-threatening.
    Mayday,
}

/// The flight the same aircraft leaves as, after it lands and turns round.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Onward {
    /// The departing flight's identifier; must not have been used before.
    pub flight: String,
    /// The earliest it may push back.
    pub earliest_ms: Ms,
}

/// One instruction or fact sent to an airport.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// "The simulated time is now X." Time never goes backwards: an earlier
    /// time is ignored. A time past
    /// [`MAX_TIME_MS`](crate::data::MAX_TIME_MS) is rejected.
    AdvanceTime {
        /// The new simulated time.
        now_ms: Ms,
    },
    /// A flight wants to land, no earlier than `earliest_ms`, which may be at
    /// most [`MAX_FILING_AHEAD_MS`](crate::data::MAX_FILING_AHEAD_MS) ahead.
    RequestLanding {
        /// The flight identifier; must not have been used before.
        flight: String,
        /// ICAO type designator, e.g. `A320`.
        aircraft: String,
        /// The earliest time the flight can be at the runway.
        earliest_ms: Ms,
        /// The flight it leaves as after its turnaround, at an airport with
        /// gates. It is accepted along with the landing.
        #[serde(default)]
        onward: Option<Onward>,
        /// How long past `earliest_ms` it can hold before it must divert, at
        /// most [`MAX_ARRIVAL_HOLD_MS`](crate::data::MAX_ARRIVAL_HOLD_MS).
        /// Without it, the airport's `max_arrival_hold_ms` applies.
        #[serde(default)]
        hold_ms: Option<Ms>,
    },
    /// A flight wants to take off, no earlier than `earliest_ms`, which may
    /// be at most [`MAX_FILING_AHEAD_MS`](crate::data::MAX_FILING_AHEAD_MS)
    /// ahead. At an airport with gates, `earliest_ms` is when it leaves its
    /// stand rather than when it reaches the runway.
    RequestDeparture {
        /// The flight identifier; must not have been used before.
        flight: String,
        /// ICAO type designator, e.g. `A320`.
        aircraft: String,
        /// The earliest time the flight can be ready to roll.
        earliest_ms: Ms,
    },
    /// A waiting flight has declared an emergency.
    DeclareEmergency {
        /// The waiting flight.
        flight: String,
        /// How serious the emergency is.
        kind: Emergency,
        /// How long the plane will stand on the runway if it lands: only
        /// with a mayday, and at most the airport's `max_mayday_stop_ms`.
        #[serde(default)]
        stops_ms: Ms,
    },
    /// A runway is unusable until `reopens_ms`, or until opened again.
    /// `runway` is either end's name (`27L`) or the full name (`09R/27L`).
    /// Closing again for the same reason replaces the reopening time.
    CloseRunway {
        /// The runway to close.
        runway: String,
        /// Why it is closed; opening it again names the same reason.
        reason: Reason,
        /// When this closure ends: after the clock, and at most
        /// [`MAX_CLOSURE_MS`](crate::data::MAX_CLOSURE_MS) ahead.
        reopens_ms: Ms,
    },
    /// Lifts the closure made for `reason`. The runway is usable again once
    /// no closure remains.
    OpenRunway {
        /// The runway, named as in `CloseRunway`.
        runway: String,
        /// The closure to lift.
        reason: Reason,
    },
    /// The wind is now this: the direction it blows from in degrees true
    /// (0 to 360) and its speed in knots.
    SetWind {
        /// Direction the wind blows from, in degrees true.
        direction_deg: u16,
        /// Wind speed in knots.
        speed_kt: u16,
        /// Speed of the gusts in knots, if any; never below `speed_kt`.
        #[serde(default)]
        gust_kt: Option<u16>,
    },
    /// Halts the movements `scope` covers until lifted. Stopping again for
    /// the same reason with another scope replaces the scope.
    GroundStop {
        /// Why movements are stopped; lifting names the same reason.
        reason: Reason,
        /// Which movements stop: all of them unless given.
        #[serde(default)]
        scope: StopScope,
    },
    /// Lifts the ground stop made for `reason`.
    LiftGroundStop {
        /// The ground stop to lift.
        reason: Reason,
    },
    /// `terminal` now has gates 1 to `gates` open, from 0 to
    /// [`MAX_GATES`](crate::data::MAX_GATES). A plane at a gate that closes
    /// stays until it leaves.
    SetGates {
        /// The terminal's name.
        terminal: String,
        /// How many gates are open.
        gates: u16,
    },
    /// "Use this runway for landings, take-offs or both." Approaches
    /// already under way carry on; a departure taxiing to a runway that no
    /// longer takes off chooses another. Emergencies may use any runway that
    /// is not on standby.
    SetRunwayMode {
        /// Either end, or the full name.
        runway: String,
        /// What it is used for from now on.
        mode: RunwayMode,
    },
    /// "Visibility and the runways' surface are now these." Approaches
    /// planned under better conditions that are now too close together, or
    /// to a runway now too short, go around.
    SetConditions {
        /// How far pilots can see.
        visibility: Visibility,
        /// Whether the runways are wet.
        surface: Surface,
    },
    /// "Use these runway ends, for these jobs, and no other runway." Every
    /// runway left out goes on standby. A runway keeps the end it was given
    /// until the tailwind there turns it round. An empty plan puts every
    /// runway back to landings and take-offs, at whichever end the airport
    /// chooses. Approaches already under way carry on, as after
    /// `SetRunwayMode`.
    UseRunways {
        /// The ends to use, at most one of each runway.
        plan: Vec<RunwayUse>,
    },
}

/// Why a command was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    /// The flight identifier has been used before.
    DuplicateFlight,
    /// The aircraft type is not in the table in `data.rs`.
    UnknownAircraft,
    /// No runway at this airport is long enough for the aircraft type.
    NoSuitableRunway,
    /// The flight is not waiting here.
    UnknownFlight,
    /// No runway at this airport has that name.
    UnknownRunway,
    /// The wind direction is above 360 degrees, or a gust is below the
    /// wind speed.
    InvalidWind,
    /// The time is past [`MAX_TIME_MS`](crate::data::MAX_TIME_MS), a
    /// request asks for a slot more than
    /// [`MAX_FILING_AHEAD_MS`](crate::data::MAX_FILING_AHEAD_MS) ahead or can
    /// hold for more than
    /// [`MAX_ARRIVAL_HOLD_MS`](crate::data::MAX_ARRIVAL_HOLD_MS), or a
    /// closure would not end after the clock or would last more than
    /// [`MAX_CLOSURE_MS`](crate::data::MAX_CLOSURE_MS), or a plane would
    /// stand on its runway for longer than the airport allows or after
    /// anything but a mayday.
    InvalidTime,
    /// The airport has no terminal with that name.
    UnknownTerminal,
    /// More gates than [`MAX_GATES`](crate::data::MAX_GATES).
    TooManyGates,
    /// An onward flight at an airport without gates.
    NoGates,
    /// A runway plan uses one runway twice.
    RunwayUsedTwice,
}

/// Why an arrival diverted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DivertReason {
    /// It held for as long as it could without getting a slot.
    HoldLimit,
    /// No runway it could use was open and within its wind limits.
    NoRunway,
}

/// Why a plane on approach went around.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoAroundReason {
    /// Its runway was closed.
    RunwayClosed,
    /// Its runway turned round or went out of use for another reason.
    RunwayChanged,
    /// A ground stop started.
    Stopped,
    /// An emergency needed its slot.
    Emergency,
    /// A landing ahead declared a mayday, and the inspection after it
    /// would cover this one.
    Inspection,
    /// Visibility or the runway's surface got worse, so it is now too close
    /// to the landing ahead or the runway is too short for it.
    Conditions,
}

/// What the airport decided as a result of a command.
///
/// Every variant records `at_ms`, the simulated time it happened (or, for
/// `RunwayInspection`, `from_ms`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Output {
    /// The flight joined the queue.
    Accepted {
        /// The flight accepted.
        flight: String,
        /// When it was accepted.
        at_ms: Ms,
    },
    /// The command was refused and changed nothing.
    Rejected {
        /// The flight or runway the command named, if any.
        subject: String,
        /// When it was refused.
        at_ms: Ms,
        /// Why it was refused.
        reason: RejectReason,
    },
    /// The flight crossed the threshold of `runway` at `at_ms` and was clear
    /// of it at `vacated_ms`.
    Landed {
        /// The flight that landed.
        flight: String,
        /// Its ICAO type designator.
        aircraft: String,
        /// The runway direction used, e.g. `27L`.
        runway: String,
        /// When it crossed the threshold.
        at_ms: Ms,
        /// When it was clear of the runway.
        vacated_ms: Ms,
        /// How much of that time it stood on the runway after a mayday,
        /// just before it was clear.
        #[serde(default)]
        stopped_ms: Ms,
        /// How long after its requested time the flight landed.
        delay_ms: Ms,
        /// The emergency it had declared, if any.
        emergency: Option<Emergency>,
    },
    /// The flight started its take-off roll on `runway` at `at_ms` and was
    /// airborne at `vacated_ms`.
    Departed {
        /// The flight that departed.
        flight: String,
        /// Its ICAO type designator.
        aircraft: String,
        /// The runway direction used, e.g. `27L`.
        runway: String,
        /// When it started its take-off roll.
        at_ms: Ms,
        /// When it was airborne.
        vacated_ms: Ms,
        /// How long after its requested time the flight departed.
        delay_ms: Ms,
        /// The emergency it had declared, if any.
        emergency: Option<Emergency>,
    },
    /// The arrival started its final approach to `runway` at `at_ms` and
    /// will cross the threshold at `lands_ms`, unless it has to go around.
    ApproachStarted {
        /// The flight on approach.
        flight: String,
        /// The runway direction it is landing on, e.g. `27L`.
        runway: String,
        /// When it started its final approach.
        at_ms: Ms,
        /// When it will cross the threshold.
        lands_ms: Ms,
    },
    /// The arrival broke off its approach to `runway` and rejoined the queue.
    WentAround {
        /// The flight that went around.
        flight: String,
        /// The runway direction it was landing on.
        runway: String,
        /// When it went around.
        at_ms: Ms,
        /// Why it went around.
        reason: GoAroundReason,
    },
    /// The arrival could not be accepted and must go elsewhere.
    Diverted {
        /// The flight that diverted.
        flight: String,
        /// When it diverted.
        at_ms: Ms,
        /// How long it waited past the time it asked to land, or 0 if it
        /// diverted before then.
        delay_ms: Ms,
        /// Why it diverted.
        reason: DivertReason,
    },
    /// A waiting flight declared or upgraded an emergency and moves up the
    /// queue.
    EmergencyDeclared {
        /// The flight in difficulty.
        flight: String,
        /// When it declared.
        at_ms: Ms,
        /// How serious the emergency is.
        kind: Emergency,
    },
    /// `runway` is the full name, e.g. `09R/27L`.
    RunwayClosed {
        /// The full runway name.
        runway: String,
        /// When it closed.
        at_ms: Ms,
        /// Why it closed.
        reason: Reason,
        /// When this closure ends, unless opened earlier.
        reopens_ms: Ms,
    },
    /// A closure was lifted, by `OpenRunway` or at its reopening time.
    /// `open` says whether the runway is now usable or
    /// is still closed for another reason.
    RunwayOpened {
        /// The full runway name.
        runway: String,
        /// When the closure was lifted.
        at_ms: Ms,
        /// The closure that was lifted.
        reason: Reason,
        /// Whether no closure remains.
        open: bool,
    },
    /// The runway is shut for inspection after a mayday landing.
    RunwayInspection {
        /// The full runway name.
        runway: String,
        /// When the inspection starts.
        from_ms: Ms,
        /// When the runway is usable again.
        until_ms: Ms,
    },
    /// The set of runway directions in use changed (wind or closures).
    ActiveRunways {
        /// When the set changed.
        at_ms: Ms,
        /// The runway directions now in use, e.g. `27L`.
        runways: Vec<String>,
    },
    /// The wind changed.
    WindChanged {
        /// When it changed.
        at_ms: Ms,
        /// Direction the wind blows from, in degrees true.
        direction_deg: u16,
        /// Wind speed in knots.
        speed_kt: u16,
        /// Speed of the gusts in knots, if any.
        #[serde(default)]
        gust_kt: Option<u16>,
    },
    /// The movements `scope` covers stopped, or a stop for the same reason
    /// changed its scope.
    GroundStopStarted {
        /// When the stop began.
        at_ms: Ms,
        /// Why movements stopped.
        reason: Reason,
        /// Which movements stopped.
        #[serde(default)]
        scope: StopScope,
    },
    /// A plane clear of the runway was given a gate and starts to taxi
    /// there.
    GateAssigned {
        /// The flight that landed.
        flight: String,
        /// The terminal's name.
        terminal: String,
        /// The gate number, from 1.
        gate: u16,
        /// When it was given the gate.
        at_ms: Ms,
        /// When it will reach the gate.
        parks_ms: Ms,
    },
    /// The plane reached its gate.
    Parked {
        /// The flight that landed.
        flight: String,
        /// The terminal's name.
        terminal: String,
        /// The gate number, from 1.
        gate: u16,
        /// When it arrived at the gate.
        at_ms: Ms,
    },
    /// The plane is clear of the runway but no gate is free. It waits in
    /// line for one, first come, first served.
    WaitingForGate {
        /// The flight that landed.
        flight: String,
        /// When it started waiting.
        at_ms: Ms,
    },
    /// The plane finished its turnaround and left its gate, which is free
    /// again.
    LeftGate {
        /// The flight that landed.
        flight: String,
        /// The terminal's name.
        terminal: String,
        /// The gate number, from 1.
        gate: u16,
        /// When it left.
        at_ms: Ms,
    },
    /// A departure left its stand and was given a runway. It can take off
    /// from `ready_ms`, once started up and taxied there.
    PushedBack {
        /// The departing flight.
        flight: String,
        /// The runway direction it taxis to.
        runway: String,
        /// When it pushed back.
        at_ms: Ms,
        /// When it reaches the runway.
        ready_ms: Ms,
    },
    /// A departure's runway went out of use, so it taxis to another.
    Rerouted {
        /// The departing flight.
        flight: String,
        /// The runway direction it now taxis to.
        runway: String,
        /// When it was rerouted.
        at_ms: Ms,
        /// When it reaches the new runway.
        ready_ms: Ms,
    },
    /// An onward flight will not leave, because the arrival it was to leave
    /// as diverted.
    Cancelled {
        /// The onward flight.
        flight: String,
        /// When it was cancelled.
        at_ms: Ms,
    },
    /// What a runway is used for changed.
    RunwayModeChanged {
        /// The runway's full name, e.g. `09L/27R`.
        runway: String,
        /// When it changed.
        at_ms: Ms,
        /// What it is used for now.
        mode: RunwayMode,
    },
    /// Visibility or the runways' surface changed.
    ConditionsChanged {
        /// When they changed.
        at_ms: Ms,
        /// How far pilots can see now.
        visibility: Visibility,
        /// Whether the runways are wet now.
        surface: Surface,
    },
    /// A terminal's number of open gates changed.
    GatesChanged {
        /// The terminal's name.
        terminal: String,
        /// When it changed.
        at_ms: Ms,
        /// Gates 1 to this are open.
        gates: u16,
    },
    /// A ground stop was lifted. `clear` says whether movements may resume
    /// or another ground stop is still in force.
    GroundStopLifted {
        /// When the stop was lifted.
        at_ms: Ms,
        /// The ground stop that was lifted.
        reason: Reason,
        /// Whether no ground stop remains.
        clear: bool,
    },
}
