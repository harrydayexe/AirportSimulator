//! WebAssembly bindings for the live session (`design/phase-3-3-isometric-front-end.md`).
//! Keep this layer thin: it converts types and forwards calls to `play`, and
//! holds no logic of its own.
//!
//! Per-frame data goes out as typed arrays, which are plain JS copies.
//! Objects are returned only when they change or are asked for, and the
//! caller frees them. Times are whole sim seconds, positions decimetres,
//! headings tenths of a degree; the seed is the only `u64`.

use wasm_bindgen::prelude::{JsError, wasm_bindgen};

mod design;
mod enums;
mod values;

pub use design::{Design, DesignRunway};

pub use enums::{
    AreaKind, BuildingKind, DisruptionKind, Emergency, EventKind, GroundKind, LineKind, Phase,
    Preset, Reason, RunwayMode, Severity, Shape, Speed, StopScope, Surface, SurpriseKind,
    SurpriseLevel, TerminalPlan, TrafficLevel, Visibility, WakeClass,
};

pub use values::{
    Airfield, AirportCard, BuildingLayout, Card, CommandResult, Disruption, EventLine, GatesState,
    History, Layout, LineLayout, NameLayout, PatchLayout, RosterEntry, RunwayLayout, RunwayState,
    StandLayout, Stats, StopState, SurroundingsLayout, TerminalLayout,
};

/// Whole sim seconds as the user reads them, as [`Session::clock_text`]
/// does for now: "Day 1, 06:00" at 0.
#[wasm_bindgen(js_name = clockAt)]
#[must_use]
pub fn clock_at(at_s: u32) -> String {
    play::session::clock_text_at(u64::from(at_s) * 1_000)
}

/// Whole sim seconds as a time of day, such as "09:40".
#[wasm_bindgen(js_name = timeAt)]
#[must_use]
pub fn time_at(at_s: u32) -> String {
    play::describe::hour_and_minute(u64::from(at_s) * 1_000)
}

/// Traffic `level` at the airport of `preset` in words, such as "Normal, 30
/// arrivals an hour".
#[wasm_bindgen(js_name = trafficWords)]
#[must_use]
pub fn traffic_words(preset: Preset, level: TrafficLevel) -> String {
    play::demand::traffic_words(play::Preset::from(preset).into(), level.into())
}

/// A card for each real airport, all of it in words.
#[wasm_bindgen]
#[must_use]
pub fn catalogue() -> Vec<AirportCard> {
    play::catalogue::catalogue()
        .into_iter()
        .map(AirportCard::from)
        .collect()
}

/// What [`Session::layout`] gives for a session at `preset`, without one.
#[wasm_bindgen(js_name = layoutOf)]
#[must_use]
pub fn layout_of(preset: Preset) -> Layout {
    play::view::Layout::of(&play::Scene::of(preset.into())).into()
}

/// How a session starts. The constructor gives the defaults: seed 1,
/// `ParallelsAndCrossing`, `Normal`, rush hours on, `Occasional`, `X20`.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionOptions {
    /// Seeds the traffic, the surprises and the motion (a `bigint`).
    pub seed: u64,
    /// The airport.
    pub preset: Preset,
    /// How busy it is.
    pub traffic: TrafficLevel,
    /// Whether traffic follows the day's peaks.
    #[wasm_bindgen(js_name = rushHours)]
    pub rush_hours: bool,
    /// How often surprises come.
    pub surprises: SurpriseLevel,
    /// How fast time runs at the start.
    pub speed: Speed,
}

#[wasm_bindgen]
impl SessionOptions {
    /// The defaults.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl Default for SessionOptions {
    fn default() -> Self {
        let play::SessionOptions {
            seed,
            site: _,
            traffic,
            rush_hours,
            surprises,
            speed,
        } = play::SessionOptions::default();
        Self {
            seed,
            preset: play::Preset::default().into(),
            traffic: traffic.into(),
            rush_hours,
            surprises: surprises.into(),
            speed: speed.into(),
        }
    }
}

impl From<SessionOptions> for play::SessionOptions {
    fn from(o: SessionOptions) -> Self {
        Self {
            seed: o.seed,
            site: play::Preset::from(o.preset).into(),
            traffic: o.traffic.into(),
            rush_hours: o.rush_hours,
            surprises: o.surprises.into(),
            speed: o.speed.into(),
        }
    }
}

/// A live session: one airport with endless seeded traffic, surprises, a
/// sim clock and aircraft motion. See `play::Session`.
#[wasm_bindgen]
pub struct Session {
    inner: play::Session,
}

#[wasm_bindgen]
impl Session {
    /// A new session.
    ///
    /// # Errors
    /// Never today; kept so that options a later version can refuse throw.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &SessionOptions) -> Result<Session, JsError> {
        Ok(Self {
            inner: play::Session::new((*options).into()),
        })
    }

    /// A new session at an airport the user designed: `options` but for its
    /// preset.
    #[wasm_bindgen(js_name = ofDesign)]
    #[must_use]
    pub fn of_design(design: &Design, options: &SessionOptions) -> Self {
        Self {
            inner: play::Session::new(play::SessionOptions {
                site: design.site(),
                ..(*options).into()
            }),
        }
    }

    /// Moves sim time on by `real_elapsed_ms` (capped at 250) times the speed.
    pub fn tick(&mut self, real_elapsed_ms: u32) {
        self.inner.tick(real_elapsed_ms);
    }

    /// Runs forward at once by `minutes` of sim time.
    pub fn skip(&mut self, minutes: u16) {
        self.inner.skip(minutes);
    }

    /// Runs a new session forward to the time its page opens.
    #[wasm_bindgen(js_name = skipToOpening)]
    pub fn skip_to_opening(&mut self) {
        self.inner.skip_to_opening();
    }

    /// Changes how fast time runs.
    #[wasm_bindgen(js_name = setSpeed)]
    pub fn set_speed(&mut self, speed: Speed) {
        self.inner.set_speed(speed.into());
    }

    /// How fast time runs.
    #[must_use]
    pub fn speed(&self) -> Speed {
        self.inner.speed().into()
    }

    /// Whole sim seconds since the start (Day 1, 06:00).
    #[wasm_bindgen(js_name = nowS)]
    #[must_use]
    pub fn now_s(&self) -> u32 {
        self.inner.now_s()
    }

    /// The sim clock as text, such as "Day 1, 06:00".
    #[wasm_bindgen(js_name = clockText)]
    #[must_use]
    pub fn clock_text(&self) -> String {
        self.inner.clock_text()
    }

    /// The live aircraft's identifiers, one row per aircraft, lowest first.
    #[wasm_bindgen(js_name = aircraftIds)]
    #[must_use]
    pub fn aircraft_ids(&self) -> Vec<u32> {
        self.inner.frame().ids.clone()
    }

    /// Decimetres east of the origin, in the rows of `aircraftIds`.
    #[wasm_bindgen(js_name = aircraftX)]
    #[must_use]
    pub fn aircraft_x(&self) -> Vec<i32> {
        self.inner.frame().x.clone()
    }

    /// Decimetres north of the origin, in the rows of `aircraftIds`.
    #[wasm_bindgen(js_name = aircraftY)]
    #[must_use]
    pub fn aircraft_y(&self) -> Vec<i32> {
        self.inner.frame().y.clone()
    }

    /// Decimetres above the ground, in the rows of `aircraftIds`.
    #[wasm_bindgen(js_name = aircraftZ)]
    #[must_use]
    pub fn aircraft_z(&self) -> Vec<i32> {
        self.inner.frame().z.clone()
    }

    /// Tenths of a degree true, in the rows of `aircraftIds`.
    #[wasm_bindgen(js_name = aircraftHeading)]
    #[must_use]
    pub fn aircraft_heading(&self) -> Vec<u16> {
        self.inner.frame().heading.clone()
    }

    /// [`Phase`] numbers, in the rows of `aircraftIds`.
    #[wasm_bindgen(js_name = aircraftPhase)]
    #[must_use]
    pub fn aircraft_phase(&self) -> Vec<u8> {
        self.inner.frame().phase.clone()
    }

    /// Flag bits, in the rows of `aircraftIds`: 1 pan-pan, 2 mayday, 4
    /// delayed more than 15 minutes, 8 diverting.
    #[wasm_bindgen(js_name = aircraftFlags)]
    #[must_use]
    pub fn aircraft_flags(&self) -> Vec<u8> {
        self.inner.frame().flags.clone()
    }

    /// What changed about the aircraft since the last call: empty unless
    /// something did.
    #[wasm_bindgen(js_name = rosterChanges)]
    pub fn roster_changes(&mut self) -> Vec<RosterEntry> {
        self.inner
            .roster_changes()
            .into_iter()
            .map(RosterEntry::from)
            .collect()
    }

    /// Changes whenever [`Session::airfield`] would return something new.
    #[wasm_bindgen(js_name = airfieldVersion)]
    #[must_use]
    pub fn airfield_version(&self) -> u32 {
        self.inner.airfield_version()
    }

    /// The event lines since the last call: empty unless something happened.
    pub fn events(&mut self) -> Vec<EventLine> {
        self.inner
            .events()
            .into_iter()
            .map(EventLine::from)
            .collect()
    }

    /// The fixed layout of the scene.
    #[must_use]
    pub fn layout(&self) -> Layout {
        self.inner.layout().into()
    }

    /// The airfield's state now.
    #[must_use]
    pub fn airfield(&self) -> Airfield {
        self.inner.airfield().clone().into()
    }

    /// What is known about one aircraft, in words; nothing once it has gone.
    #[must_use]
    pub fn card(&self, aircraft_id: u32) -> Option<Card> {
        self.inner.card(aircraft_id).map(Card::from)
    }

    /// The airport at a glance.
    #[must_use]
    pub fn stats(&self) -> Stats {
        self.inner.stats().into()
    }

    /// The recovery chart's samples.
    #[must_use]
    pub fn history(&self) -> History {
        self.inner.history().into()
    }

    /// The disruptions of the last day: those that last first, then the
    /// latest to end.
    #[must_use]
    pub fn disruptions(&self) -> Vec<Disruption> {
        self.inner
            .disruptions()
            .into_iter()
            .map(Disruption::from)
            .collect()
    }

    /// The airport's fingerprint now, in hex.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        self.inner.fingerprint()
    }

    /// Closes a runway for `minutes` (1 to 1,440).
    #[wasm_bindgen(js_name = closeRunway)]
    pub fn close_runway(&mut self, runway: &str, minutes: u16) -> CommandResult {
        self.inner.close_runway(runway, minutes).into()
    }

    /// Lifts the user's closure of a runway.
    #[wasm_bindgen(js_name = openRunway)]
    pub fn open_runway(&mut self, runway: &str) -> CommandResult {
        self.inner.open_runway(runway).into()
    }

    /// Starts the user's ground stop.
    #[wasm_bindgen(js_name = groundStop)]
    pub fn ground_stop(&mut self, scope: StopScope) -> CommandResult {
        self.inner.ground_stop(scope.into()).into()
    }

    /// Lifts the user's ground stop.
    #[wasm_bindgen(js_name = liftGroundStop)]
    pub fn lift_ground_stop(&mut self) -> CommandResult {
        self.inner.lift_ground_stop().into()
    }

    /// Sets the wind.
    #[wasm_bindgen(js_name = setWind)]
    pub fn set_wind(
        &mut self,
        direction_deg: u16,
        speed_kt: u16,
        gust_kt: Option<u16>,
    ) -> CommandResult {
        self.inner.set_wind(direction_deg, speed_kt, gust_kt).into()
    }

    /// Sets visibility and the runways' surface.
    #[wasm_bindgen(js_name = setConditions)]
    pub fn set_conditions(&mut self, visibility: Visibility, surface: Surface) -> CommandResult {
        self.inner
            .set_conditions(visibility.into(), surface.into())
            .into()
    }

    /// Sets how many gates of a terminal are open.
    #[wasm_bindgen(js_name = setGates)]
    pub fn set_gates(&mut self, terminal: &str, gates: u16) -> CommandResult {
        self.inner.set_gates(terminal, gates).into()
    }

    /// Sets what a runway is used for.
    #[wasm_bindgen(js_name = setRunwayMode)]
    pub fn set_runway_mode(&mut self, runway: &str, mode: RunwayMode) -> CommandResult {
        self.inner.set_runway_mode(runway, mode.into()).into()
    }

    /// Declares an emergency for the aircraft with this identifier, which
    /// must be a flight waiting in the airport's queue.
    #[wasm_bindgen(js_name = declareEmergency)]
    pub fn declare_emergency(&mut self, aircraft_id: u32, kind: Emergency) -> CommandResult {
        self.inner
            .declare_emergency(aircraft_id, kind.into())
            .into()
    }

    /// Changes how often surprises come.
    #[wasm_bindgen(js_name = setSurprises)]
    pub fn set_surprises(&mut self, level: SurpriseLevel) -> CommandResult {
        self.inner.set_surprises(level.into()).into()
    }

    /// Starts a disruption now, which ends by itself.
    pub fn trigger(&mut self, kind: SurpriseKind) -> CommandResult {
        self.inner.trigger(kind.into()).into()
    }

    /// How often surprises come.
    #[wasm_bindgen(js_name = surpriseLevel)]
    #[must_use]
    pub fn surprise_level(&self) -> SurpriseLevel {
        self.inner.surprise_level().into()
    }
}
