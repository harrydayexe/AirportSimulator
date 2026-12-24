//! The C-style enums JS sees, each mirroring a Rust enum one for one, with
//! `From` both ways. Their numbers are part of the browser API: add
//! variants at the end and never reorder them.
//!
//! wasm-bindgen's generated `TryFrom<JsValue>` for each enum compares the
//! JS number, a float, with each variant's number. That is glue at the
//! boundary, not simulation arithmetic, and it is the only float code here.
#![expect(
    clippy::float_cmp,
    reason = "wasm-bindgen's generated enum conversion compares the JS number"
)]

use wasm_bindgen::prelude::wasm_bindgen;

/// Declares a C-style enum for JS that mirrors a Rust enum one for one, with
/// `From` both ways. The numbers are part of the browser API: add variants at
/// the end and never reorder them.
macro_rules! mirror {
    ($(#[$meta:meta])* $name:ident = $rust:path { $($(#[$vmeta:meta])* $variant:ident = $n:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[wasm_bindgen]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum $name {
            $($(#[$vmeta])* $variant = $n),+
        }

        impl From<$name> for $rust {
            fn from(value: $name) -> Self {
                match value {
                    $($name::$variant => Self::$variant),+
                }
            }
        }

        impl From<$rust> for $name {
            fn from(value: $rust) -> Self {
                match value {
                    $(<$rust>::$variant => Self::$variant),+
                }
            }
        }
    };
}

mirror! {
    /// The airport a session plays.
    Preset = play::Preset {
        /// Two parallels and a shorter runway crossing both.
        ParallelsAndCrossing = 0,
        /// One runway and one terminal.
        SingleRunway = 1,
        /// Two parallels close enough to be tied by wake.
        CloseParallels = 2,
        /// Two parallels with one terminal of three piers between them.
        MidfieldTerminal = 3,
        /// London Heathrow.
        Heathrow = 4,
        /// London Gatwick.
        Gatwick = 5,
        /// London City.
        LondonCity = 6,
        /// Paris Charles de Gaulle.
        CharlesDeGaulle = 7,
        /// Dubai International.
        Dubai = 8,
        /// Hong Kong International.
        HongKong = 9,
        /// New York John F. Kennedy.
        Kennedy = 10,
        /// Chicago O'Hare.
        OHare = 11,
        /// Hartsfield-Jackson Atlanta.
        Atlanta = 12,
        /// San Francisco International.
        SanFrancisco = 13,
    }
}

mirror! {
    /// A terminal to build an airport round.
    TerminalPlan = play::design::TerminalPlan {
        /// 20 gates on one long pier.
        SmallLong = 0,
        /// 20 gates on two short piers.
        SmallWide = 1,
        /// 48 gates on two long piers.
        MediumLong = 2,
        /// 48 gates on three shorter piers.
        MediumWide = 3,
        /// 80 gates on four long piers.
        LargeLong = 4,
        /// 80 gates on five shorter piers.
        LargeWide = 5,
    }
}

mirror! {
    /// What a building is, which says how it is drawn.
    BuildingKind = play::scene::BuildingKind {
        /// A pier, with gates along both sides.
        Pier = 0,
        /// The link that joins the piers.
        Link = 1,
        /// The passenger hall.
        Hall = 2,
        /// The control tower.
        Tower = 3,
    }
}

mirror! {
    /// What covers the ground round an airport.
    GroundKind = play::airports::Ground {
        /// Farmland.
        Fields = 0,
        /// Dense streets and blocks.
        City = 1,
        /// Suburban streets.
        Houses = 2,
        /// Sand.
        Sand = 3,
        /// Open water.
        Sea = 4,
        /// Woodland.
        Trees = 5,
    }
}

mirror! {
    /// What a patch of ground is, in the order to draw them.
    AreaKind = play::airports::Area {
        /// Sea, lake, dock or reservoir.
        Water = 0,
        /// Land in the sea.
        Land = 1,
        /// High ground.
        Hills = 2,
        /// Marsh.
        Marsh = 3,
        /// Woods and parks.
        Woods = 4,
        /// Suburban streets.
        Houses = 5,
        /// Dense streets and blocks.
        City = 6,
        /// Warehouses and yards.
        Works = 7,
    }
}

mirror! {
    /// What a line on the ground is, in the order to draw them.
    LineKind = play::airports::Line {
        /// A river too narrow to have banks.
        River = 0,
        /// A railway.
        Railway = 1,
        /// A main road.
        Road = 2,
        /// A motorway.
        Motorway = 3,
    }
}

mirror! {
    /// How fast sim time runs.
    Speed = play::Speed {
        /// Stopped.
        Paused = 0,
        /// Real time.
        X1 = 1,
        /// Five times real time.
        X5 = 2,
        /// Twenty times real time.
        X20 = 3,
        /// Sixty times real time.
        X60 = 4,
        /// 120 times real time.
        X120 = 5,
        /// Ten times real time.
        X10 = 6,
    }
}

mirror! {
    /// How busy the airport is.
    TrafficLevel = play::demand::TrafficLevel {
        /// Half of `Normal`.
        Quiet = 0,
        /// As much as the airport can take in its busiest hour.
        Normal = 1,
        /// One and a half times `Normal`.
        Busy = 2,
    }
}

mirror! {
    /// How often seeded surprises come.
    SurpriseLevel = play::surprise::SurpriseLevel {
        /// Never.
        Off = 0,
        /// Every 60 to 120 minutes.
        Occasional = 1,
        /// Every 15 to 45 minutes.
        Frequent = 2,
    }
}

mirror! {
    /// What an aircraft is doing, as `aircraftPhase` numbers it.
    Phase = play::track::Phase {
        /// Flying in from the edge of the scene to the ring round the airport.
        Inbound = 0,
        /// Circling the airport on that ring.
        Holding = 1,
        /// On final approach.
        Approach = 2,
        /// Climbing away from a broken-off approach.
        GoAround = 3,
        /// Slowing down along the runway after touching down.
        Rollout = 4,
        /// Taxiing to its gate.
        TaxiIn = 5,
        /// Waiting beside the runway for a gate.
        WaitingForGate = 6,
        /// Parked at its gate.
        AtGate = 7,
        /// At a remote stand.
        AtStand = 8,
        /// Pushed back and starting up.
        Pushback = 9,
        /// Taxiing to the runway.
        TaxiOut = 10,
        /// In the line for take-off.
        HoldingShort = 11,
        /// Speeding up along the runway.
        TakeOffRoll = 12,
        /// Climbing away after take-off.
        Climb = 13,
        /// Flying away to another airport.
        Diverting = 14,
        /// Standing on the runway after a mayday landing.
        Stopped = 15,
    }
}

mirror! {
    /// What a ground stop holds.
    StopScope = airport::command::StopScope {
        /// Every take-off and every approach.
        All = 0,
        /// Approaches only.
        Arrivals = 1,
        /// Take-offs only.
        Departures = 2,
    }
}

mirror! {
    /// How far pilots can see.
    Visibility = airport::command::Visibility {
        /// Normal separation.
        Good = 0,
        /// Low-visibility procedures: wider gaps.
        Low = 1,
    }
}

mirror! {
    /// The state of the runways' surface.
    Surface = airport::command::Surface {
        /// Dry.
        Dry = 0,
        /// Wet: longer runs.
        Wet = 1,
    }
}

mirror! {
    /// What a runway is used for.
    RunwayMode = airport::command::RunwayMode {
        /// Landings and take-offs.
        Mixed = 0,
        /// Landings only.
        Landings = 1,
        /// Take-offs only.
        TakeOffs = 2,
        /// Nothing, not even an emergency.
        Standby = 3,
    }
}

mirror! {
    /// An emergency a flight declares.
    Emergency = airport::command::Emergency {
        /// Urgent: priority in the queue.
        PanPan = 0,
        /// Distress: lands next.
        Mayday = 1,
    }
}

mirror! {
    /// Why a runway is closed or traffic is stopped.
    Reason = airport::command::Reason {
        /// Planned works.
        Maintenance = 0,
        /// Weather.
        Storm = 1,
        /// Night restrictions.
        Curfew = 2,
        /// Something on the runway.
        Incident = 3,
        /// Anything else, and every user action.
        Other = 4,
    }
}

mirror! {
    /// An aircraft's wake class.
    WakeClass = airport::data::WakeClass {
        /// Light.
        Light = 0,
        /// Medium.
        Medium = 1,
        /// Heavy.
        Heavy = 2,
        /// Super.
        Super = 3,
    }
}

mirror! {
    /// What an event line is about.
    EventKind = play::events::EventKind {
        /// A command was refused.
        Rejected = 0,
        /// A flight landed.
        Landed = 1,
        /// A flight took off.
        Departed = 2,
        /// An arrival started its final approach.
        ApproachStarted = 3,
        /// An arrival went around.
        WentAround = 4,
        /// An arrival diverted.
        Diverted = 5,
        /// A flight declared an emergency.
        Emergency = 6,
        /// A runway closed.
        RunwayClosed = 7,
        /// A runway closure was lifted.
        RunwayOpened = 8,
        /// A runway is shut for inspection.
        Inspection = 9,
        /// The runway directions in use changed.
        ActiveRunways = 10,
        /// The wind changed.
        Wind = 11,
        /// A ground stop started.
        GroundStop = 12,
        /// A ground stop was lifted.
        GroundStopLifted = 13,
        /// A plane was given a gate.
        GateAssigned = 14,
        /// A plane parked at its gate.
        Parked = 15,
        /// A plane waits for a gate.
        WaitingForGate = 16,
        /// A plane left its gate.
        LeftGate = 17,
        /// A departure pushed back.
        PushedBack = 18,
        /// A departure taxis to another runway.
        Rerouted = 19,
        /// An onward flight was cancelled.
        Cancelled = 20,
        /// What a runway is used for changed.
        RunwayMode = 21,
        /// Visibility or the surface changed.
        Conditions = 22,
        /// A terminal's open gates changed.
        Gates = 23,
        /// A seeded surprise started.
        Surprise = 24,
    }
}

mirror! {
    /// How much an event matters.
    Severity = play::events::Severity {
        /// Routine.
        Info = 0,
        /// Go-arounds, diversions, closures and stops.
        Warning = 1,
        /// Emergencies, inspections and surprises.
        Alert = 2,
    }
}

mirror! {
    /// A disruption the user can start.
    SurpriseKind = play::surprise::SurpriseKind {
        /// A waiting arrival declares a mayday.
        Mayday = 0,
        /// A waiting flight declares a pan-pan.
        PanPan = 1,
        /// An open runway closes for a while.
        Incident = 2,
        /// Everything stops while a storm passes over.
        Thunderstorm = 3,
        /// Visibility drops for a while.
        Fog = 4,
        /// The wind turns.
        WindShift = 5,
    }
}

mirror! {
    /// What a disruption is.
    DisruptionKind = play::disruptions::DisruptionKind {
        /// A runway closed.
        RunwayClosed = 0,
        /// Movements stopped.
        GroundStop = 1,
        /// Movements stopped by a thunderstorm.
        Thunderstorm = 2,
        /// Low visibility.
        Fog = 3,
        /// The wind turned.
        WindShift = 4,
        /// A flight declared a mayday.
        Mayday = 5,
        /// A flight declared a pan-pan.
        PanPan = 6,
    }
}

mirror! {
    /// The size of model an aircraft is drawn with.
    Shape = play::looks::Shape {
        /// A small single-engined plane.
        Light = 0,
        /// A regional plane with propellers.
        Turboprop = 1,
        /// A jet with one aisle.
        Narrow = 2,
        /// A jet with two aisles.
        Wide = 3,
        /// A jet with two decks.
        Jumbo = 4,
    }
}
