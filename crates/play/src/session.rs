//! The live session: one airport with endless seeded traffic and
//! surprises, a sim clock with speed and pause, user commands at any
//! moment, and where every aircraft is.

use std::collections::{BTreeSet, VecDeque};

use airport::command::{Command, Emergency, Reason, RunwayMode, StopScope, Surface, Visibility};
use airport::{Airport, MS_PER_DAY, MS_PER_HOUR, MS_PER_MINUTE, Ms, Output, Snapshot};
use serde::Serialize;

use crate::card::Card;
use crate::demand::{Demand, TrafficLevel};
use crate::describe::{hour_and_minute, refusal_text};
use crate::disruptions::{Disruption, Disruptions};
use crate::events::{EventKind, EventLine, Severity, line_for, seconds};
use crate::feed::{Feed, TAG_SCENE, TAG_SURPRISES, TAG_TRIGGERS};
use crate::motion::{FrameColumns, Planner, RosterEntry};
use crate::plans::{Planning, REVIEW_MS};
use crate::preset::Preset;
use crate::scene::Scene;
use crate::site::Site;
use crate::stats::{History, SAMPLE_MS, Stats, Tally};
use crate::stops::with_stop;
use crate::surprise::{
    Fired, SurpriseKind, SurpriseLevel, Surprises, refusal, set_wind, usual_wind,
};
use crate::view::{Airfield, Layout, WeatherEnds};

/// The longest real time one tick counts, so a tab back from the
/// background does not jump hours.
pub const MAX_TICK_MS: u32 = 250;
/// The latest time a session runs to: a year, far inside the airport's
/// own limit.
pub const MAX_SESSION_MS: Ms = 365 * MS_PER_DAY;
/// The furthest one skip goes: 24 hours.
pub const MAX_SKIP_MINUTES: u16 = 24 * 60;
/// Most event lines kept between reads.
pub const EVENTS_KEPT: usize = 1_000;

/// How fast sim time runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Speed {
    /// Stopped.
    Paused,
    /// Real time.
    X1,
    /// Five times real time.
    X5,
    /// Twenty times real time.
    #[default]
    X20,
    /// Sixty times real time.
    X60,
    /// 120 times real time.
    X120,
    /// Ten times real time.
    X10,
}

impl Speed {
    /// Sim milliseconds per real millisecond.
    #[must_use]
    pub fn factor(self) -> u64 {
        match self {
            Self::Paused => 0,
            Self::X1 => 1,
            Self::X5 => 5,
            Self::X20 => 20,
            Self::X60 => 60,
            Self::X120 => 120,
            Self::X10 => 10,
        }
    }
}

/// How a session starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct SessionOptions {
    /// Seeds the traffic, the surprises and the motion.
    pub seed: u64,
    /// The airport.
    pub site: Site,
    /// How busy it is.
    pub traffic: TrafficLevel,
    /// Whether traffic follows the day's peaks.
    pub rush_hours: bool,
    /// How often surprises come.
    pub surprises: SurpriseLevel,
    /// How fast time runs at the start.
    pub speed: Speed,
}

impl Default for SessionOptions {
    fn default() -> Self {
        Self {
            seed: 1,
            site: Site::Preset(Preset::ParallelsAndCrossing),
            traffic: TrafficLevel::Normal,
            rush_hours: true,
            surprises: SurpriseLevel::Occasional,
            speed: Speed::X20,
        }
    }
}

/// Sim time `ms` as the user reads it: "Day 1, 06:00" at 0.
///
/// # Panics
/// Never: the text always has a day and a time.
#[must_use]
pub fn clock_text_at(ms: Ms) -> String {
    let minutes = ms / MS_PER_MINUTE + 6 * 60;
    let day = minutes / (24 * 60) + 1;
    let text = format!("Day {day}, {:02}:{:02}", minutes / 60 % 24, minutes % 60);
    assert!(day >= 1 && text.len() >= 12, "clock: {text}");
    text
}

/// What became of a user command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandResult {
    /// Whether it was carried out.
    pub accepted: bool,
    /// Why not, if it was refused; otherwise empty.
    pub message: String,
}

impl CommandResult {
    fn accepted() -> Self {
        Self {
            accepted: true,
            message: String::new(),
        }
    }

    fn refused(message: &str) -> Self {
        assert!(!message.is_empty(), "session: refused without a reason");
        Self {
            accepted: false,
            message: message.to_owned(),
        }
    }
}

/// What falls due next in the advance loop. Ties at one time go in this
/// order, then by the order items were added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Due {
    Sample,
    Feed,
    Surprise,
    Runways,
}

/// A live airport.
#[derive(Debug)]
pub struct Session {
    options: SessionOptions,
    airport: Airport,
    planner: Planner,
    feed: Feed,
    surprises: Surprises,
    planning: Planning,
    speed: Speed,
    now: Ms,
    next_sample: Ms,
    next_review: Ms,
    tally: Tally,
    disruptions: Disruptions,
    events: VecDeque<EventLine>,
    airfield: Airfield,
    airfield_stale: bool,
    /// When planes that land after a mayday stop on the runway and leave
    /// it, which changes the airfield without a word from the airport.
    airfield_changes: BTreeSet<Ms>,
    airfield_version: u32,
    frame: FrameColumns,
    surprise_commands: u64,
    surprise_rejections: u64,
    settled_at: Option<Ms>,
}

/// Whether `output` may change what the airfield view shows.
fn changes_airfield(output: &Output) -> bool {
    matches!(
        output,
        Output::RunwayClosed { .. }
            | Output::RunwayOpened { .. }
            | Output::RunwayInspection { .. }
            | Output::ActiveRunways { .. }
            | Output::WindChanged { .. }
            | Output::GroundStopStarted { .. }
            | Output::GroundStopLifted { .. }
            | Output::RunwayModeChanged { .. }
            | Output::ConditionsChanged { .. }
            | Output::GatesChanged { .. }
            | Output::GateAssigned { .. }
            | Output::Parked { .. }
            | Output::LeftGate { .. }
            | Output::ApproachStarted { .. }
            | Output::WentAround { .. }
            | Output::Landed { .. }
            | Output::Diverted { .. }
            | Output::Cancelled { .. }
    )
}

impl Session {
    /// A session starting at sim time 0, 06:00 on day 1.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn new(options: SessionOptions) -> Self {
        let (config, scene) = options.site.open();
        let operations = options.site.operations();
        let demand = Demand::at(options.site, &config, options.traffic);
        let airport = Airport::new(config).expect("presets are valid");
        let planner = Planner::new(scene, det::mix(options.seed, TAG_SCENE), &airport);
        let airfield = Airfield::of(&airport.snapshot(), WeatherEnds::default());
        let mut session = Self {
            options,
            feed: Feed::new(options.seed, demand, options.rush_hours),
            surprises: Surprises::new(
                det::mix(options.seed, TAG_SURPRISES),
                det::mix(options.seed, TAG_TRIGGERS),
                options.surprises,
                operations,
            ),
            planning: Planning::new(operations.map_or(&[], |o| o.plans)),
            speed: options.speed,
            airport,
            planner,
            now: 0,
            next_sample: 0,
            next_review: REVIEW_MS,
            tally: Tally::default(),
            disruptions: Disruptions::default(),
            events: VecDeque::new(),
            airfield,
            airfield_stale: false,
            airfield_changes: BTreeSet::new(),
            airfield_version: 0,
            frame: FrameColumns::default(),
            surprise_commands: 0,
            surprise_rejections: 0,
            settled_at: None,
        };
        if let Some(operations) = operations {
            session.send(&set_wind(usual_wind(operations)));
        }
        session.review_runways();
        session.events.clear();
        session.refresh_airfield();
        assert_eq!(session.airport.now_ms(), 0, "session: airport not at 0");
        session
    }

    /// How the session started.
    #[must_use]
    pub fn options(&self) -> SessionOptions {
        self.options
    }

    /// The airport.
    #[must_use]
    pub fn airport(&self) -> &Airport {
        &self.airport
    }

    /// The motion planner.
    #[must_use]
    pub fn planner(&self) -> &Planner {
        &self.planner
    }

    /// The scene the aircraft move in.
    #[must_use]
    pub fn scene(&self) -> &Scene {
        self.planner.scene()
    }

    /// Sim milliseconds since 06:00 on day 1.
    #[must_use]
    pub fn now_ms(&self) -> Ms {
        self.now
    }

    /// Whole sim seconds since 06:00 on day 1.
    #[must_use]
    pub fn now_s(&self) -> u32 {
        seconds(self.now)
    }

    /// The clock as the user reads it: "Day 1, 06:00".
    #[must_use]
    pub fn clock_text(&self) -> String {
        clock_text_at(self.now)
    }

    /// The speed now.
    #[must_use]
    pub fn speed(&self) -> Speed {
        self.speed
    }

    /// Changes the speed, which changes nothing that happens.
    pub fn set_speed(&mut self, speed: Speed) {
        self.speed = speed;
    }

    /// Commands sent so far by surprises, the ones the user started
    /// included, and how many were refused.
    #[must_use]
    pub fn surprise_commands(&self) -> (u64, u64) {
        (self.surprise_commands, self.surprise_rejections)
    }

    /// Surprises drawn and started so far: a drawn surprise with no
    /// target is skipped.
    #[must_use]
    pub fn surprise_counts(&self) -> (u64, u64) {
        (self.surprises.drawn(), self.surprises.started())
    }

    /// When the next flight request is due, if one is generated.
    #[must_use]
    pub fn next_request_ms(&self) -> Option<Ms> {
        self.feed.next_due()
    }

    /// Lets `real_elapsed_ms` of real time pass, at most [`MAX_TICK_MS`],
    /// at the session's speed.
    pub fn tick(&mut self, real_elapsed_ms: u32) {
        let real = u64::from(real_elapsed_ms.min(MAX_TICK_MS));
        let target = self.now + real * self.speed.factor();
        self.advance_to(target);
    }

    /// Runs the session forward at once by `minutes` of sim time, at most
    /// [`MAX_SKIP_MINUTES`].
    pub fn skip(&mut self, minutes: u16) {
        let skipped = Ms::from(minutes.min(MAX_SKIP_MINUTES)) * MS_PER_MINUTE;
        self.advance_to(self.now + skipped);
    }

    /// Runs a session that has just started forward to the time its airport
    /// is worth looking at, with planes at the gates and on the move.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn skip_to_opening(&mut self) {
        let opening = self.options.site.opening_minutes();
        self.skip(opening.saturating_sub(self.minutes_played()));
        assert!(
            self.minutes_played() >= opening,
            "session: opened before {opening} minutes"
        );
    }

    /// Whole sim minutes since the session started.
    fn minutes_played(&self) -> u16 {
        u16::try_from(self.now / MS_PER_MINUTE).unwrap_or(u16::MAX)
    }

    /// Plays everything due up to sim time `t`, at most
    /// [`MAX_SESSION_MS`], then brings the frame up to date. An earlier
    /// time changes nothing.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn advance_to(&mut self, t: Ms) {
        let t = t.min(MAX_SESSION_MS);
        if t < self.now {
            return;
        }
        self.feed.fill_to(t);
        while let Some((at, due)) = self.next_due().filter(|&(at, _)| at <= t) {
            assert!(
                at >= self.now,
                "session: {due:?} due at {at} before {}",
                self.now
            );
            self.advance_airport(at);
            match due {
                Due::Sample => {
                    self.tally.sample(at, self.airport.queue_len());
                    self.next_sample += SAMPLE_MS;
                }
                Due::Feed => {
                    let (_, command) = self.feed.pop().expect("feed item due");
                    self.send(&command);
                }
                Due::Surprise => self.fire_surprise(at),
                Due::Runways => {
                    self.review_runways();
                    self.next_review += REVIEW_MS;
                }
            }
        }
        self.advance_airport(t);
        assert_eq!(self.now, t, "session: clock not at {t}");
        self.refresh_airfield();
        self.planner.frame(t, &mut self.frame);
        self.check_invariants();
    }

    fn next_due(&self) -> Option<(Ms, Due)> {
        [
            Some((self.next_sample, Due::Sample)),
            self.feed.next_due().map(|at| (at, Due::Feed)),
            self.surprises.next_due().map(|at| (at, Due::Surprise)),
            self.planning
                .chooses()
                .then_some((self.next_review, Due::Runways)),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Brings the airport to `t`. Every command is followed by an
    /// `AdvanceTime` to its own time, so the airport answers it at once,
    /// and a second `AdvanceTime` to the same time is skipped: the
    /// airport is then sent exactly the same however the ticks fall.
    fn advance_airport(&mut self, t: Ms) {
        assert!(t >= self.now, "session: time going back to {t}");
        if self.settled_at == Some(t) {
            assert_eq!(self.airport.now_ms(), t, "session: settled elsewhere");
            return;
        }
        self.now = t;
        self.settled_at = Some(t);
        let outputs = self.airport.apply(&Command::AdvanceTime { now_ms: t });
        self.take_outputs(&outputs);
        self.planner.settle(t);
        self.tally.prune(t);
        self.disruptions.prune(t);
    }

    fn take_outputs(&mut self, outputs: &[Output]) {
        for output in outputs {
            self.planner.observe_output(output);
            self.tally.observe(output);
            self.disruptions.observe(output);
            if changes_airfield(output) {
                self.airfield_stale = true;
            }
            if let Output::Landed {
                vacated_ms,
                stopped_ms,
                emergency: Some(Emergency::Mayday),
                ..
            } = output
            {
                self.airfield_changes
                    .extend([vacated_ms - stopped_ms, *vacated_ms]);
            }
            if let Some(line) = line_for(output) {
                self.push_event(line);
            }
        }
    }

    fn push_event(&mut self, line: EventLine) {
        self.events.push_back(line);
        while self.events.len() > EVENTS_KEPT {
            self.events.pop_front();
        }
    }

    fn send(&mut self, command: &Command) -> Vec<Output> {
        assert!(
            !matches!(command, Command::AdvanceTime { .. }),
            "session: time moves only through advance_to"
        );
        let command = with_stop(self.options.seed, command);
        self.planner.observe_command(self.now, &command);
        let outputs = self.airport.apply(&command);
        self.take_outputs(&outputs);
        self.planner.settle(self.now);
        self.settled_at = None;
        let now = self.now;
        self.advance_airport(now);
        outputs
    }

    fn fire_surprise(&mut self, at: Ms) {
        let snapshot = self.airport.snapshot();
        let fired = self.surprises.fire(at, &snapshot);
        self.carry_out(fired);
    }

    /// Shows a surprise's alert and sends its commands.
    fn carry_out(&mut self, fired: Fired) {
        assert!(
            fired.alert.is_none() || !fired.commands.is_empty(),
            "session: a surprise that does nothing"
        );
        self.airfield_stale = true;
        if let Some(alert) = fired.alert {
            if alert.kind == SurpriseKind::WindShift {
                self.disruptions.wind_shift(self.now);
            }
            self.push_event(EventLine {
                at_s: seconds(self.now),
                kind: EventKind::Surprise,
                severity: Severity::Alert,
                flight: alert.flight,
                runway: alert.runway,
                text: alert.text,
            });
        }
        for command in &fired.commands {
            let outputs = self.send(command);
            self.surprise_commands += 1;
            if outputs.iter().any(|o| matches!(o, Output::Rejected { .. })) {
                self.surprise_rejections += 1;
            }
        }
        self.review_runways();
    }

    /// Puts the airport on the runway plan that suits it now, if it has
    /// plans and is on another.
    fn review_runways(&mut self) {
        if !self.planning.chooses() {
            return;
        }
        let snapshot = self.airport.snapshot();
        assert_eq!(snapshot.now_ms, self.now, "session: airport off time");
        if let Some(command) = self.planning.review(self.airport.config(), &snapshot) {
            let outputs = self.send(&command);
            assert!(
                !outputs.iter().any(|o| matches!(o, Output::Rejected { .. })),
                "session: a runway plan refused: {outputs:?}"
            );
        }
    }

    /// Brings the views up to date after a command the user gave.
    fn after_command(&mut self) {
        self.refresh_airfield();
        self.planner.frame(self.now, &mut self.frame);
        self.check_invariants();
    }

    /// Works the airfield view out again if something that shows on it may
    /// have changed, and counts a new version if it did.
    fn refresh_airfield(&mut self) {
        let now_s = seconds(self.now);
        let inspected = self
            .airfield
            .runways
            .iter()
            .any(|r| r.inspection_until_s.is_some_and(|until| until <= now_s));
        let later = self.airfield_changes.split_off(&(self.now + 1));
        let changed = !std::mem::replace(&mut self.airfield_changes, later).is_empty();
        if !self.airfield_stale && !inspected && !changed {
            return;
        }
        self.airfield_stale = false;
        let airfield = self.airfield_now();
        if airfield != self.airfield {
            self.airfield = airfield;
            self.airfield_version = self.airfield_version.wrapping_add(1);
        }
        assert!(
            self.airfield.runways.len() == self.planner.scene().runways.len(),
            "session: an airfield with other runways"
        );
    }

    fn airfield_now(&self) -> Airfield {
        let snapshot = self.airport.snapshot();
        assert_eq!(snapshot.now_ms, self.now, "session: airport off time");
        Airfield::of(
            &snapshot,
            WeatherEnds {
                storm_ms: self.surprises.storm_until(),
                fog_ms: self.surprises.fog_until(),
            },
        )
    }

    /// The airport as a disruption the user starts sees it. An emergency goes
    /// to a flight whose aircraft is in the scene, if there is one: the queue
    /// also holds flights that are still on their way to it.
    fn snapshot_to_trigger(&self, kind: SurpriseKind) -> Snapshot {
        let snapshot = self.airport.snapshot();
        assert_eq!(snapshot.now_ms, self.now, "session: airport off time");
        if !matches!(kind, SurpriseKind::Mayday | SurpriseKind::PanPan) {
            return snapshot;
        }
        let in_view = self.planner.flights_in_view(self.now);
        let mut seen = snapshot.clone();
        seen.queue.retain(|f| in_view.contains(f.flight.as_str()));
        assert!(
            seen.queue.len() <= snapshot.queue.len(),
            "session: a longer queue in view"
        );
        if refusal(kind, &seen).is_none() {
            seen
        } else {
            snapshot
        }
    }

    /// Sends the airport a command the user gives now.
    fn user(&mut self, command: &Command) -> CommandResult {
        let before = (self.airfield.visibility, self.airfield.surface);
        let outputs = self.send(command);
        for output in &outputs {
            if let Output::ConditionsChanged {
                visibility,
                surface,
                ..
            } = output
            {
                self.surprises
                    .overrule(*visibility != before.0, *surface != before.1);
            }
        }
        let rejected = outputs.iter().find_map(|o| match o {
            Output::Rejected { reason, .. } => Some(*reason),
            _ => None,
        });
        self.review_runways();
        self.after_command();
        rejected.map_or_else(CommandResult::accepted, |reason| {
            CommandResult::refused(refusal_text(reason))
        })
    }

    fn check_invariants(&self) {
        if cfg!(any(debug_assertions, feature = "paranoid")) {
            self.planner.check_invariants(&self.airport.snapshot());
            assert_eq!(
                self.airfield,
                self.airfield_now(),
                "session: the airfield changed unnoticed at {}",
                self.now
            );
        }
    }

    /// The airport's fingerprint, in hex.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        format!("{:016x}", self.airport.fingerprint())
    }

    /// Where every aircraft is now: one row each, lowest identifier first.
    #[must_use]
    pub fn frame(&self) -> &FrameColumns {
        &self.frame
    }

    /// Aircraft that appeared, changed name or left since the last call.
    pub fn roster_changes(&mut self) -> Vec<RosterEntry> {
        self.planner.take_roster()
    }

    /// Changes whenever the airfield view should be redrawn.
    #[must_use]
    pub fn airfield_version(&self) -> u32 {
        self.airfield_version
    }

    /// Event lines since the last call.
    pub fn events(&mut self) -> Vec<EventLine> {
        self.events.drain(..).collect()
    }

    /// The airport as it is now.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        self.airport.snapshot()
    }

    /// The fixed layout of the scene.
    #[must_use]
    pub fn layout(&self) -> Layout {
        Layout::of(self.planner.scene())
    }

    /// The airfield as it is now.
    #[must_use]
    pub fn airfield(&self) -> &Airfield {
        &self.airfield
    }

    /// What is known about aircraft `aircraft_id` of the frame, in words;
    /// `None` once it has gone.
    #[must_use]
    pub fn card(&self, aircraft_id: u32) -> Option<Card> {
        let track = self.planner.tracks().get(&aircraft_id)?;
        let declarable = self.declarable(&track.flight).unwrap_or(&[]);
        Card::of(track, self.planner.scene(), self.now, declarable)
    }

    /// The emergencies `flight` can still declare, if it is waiting in the
    /// queue: none it has already declared, nor a lesser one.
    fn declarable(&self, flight: &str) -> Option<&'static [Emergency]> {
        assert!(!flight.is_empty(), "declarable: no flight");
        let snapshot = self.airport.snapshot();
        let waiting = snapshot.queue.iter().find(|f| f.flight == flight)?;
        Some(match waiting.emergency {
            None => &[Emergency::PanPan, Emergency::Mayday],
            Some(Emergency::PanPan) => &[Emergency::Mayday],
            Some(Emergency::Mayday) => &[],
        })
    }

    /// The stats panel.
    #[must_use]
    pub fn stats(&self) -> Stats {
        self.tally.stats(&self.airport.snapshot())
    }

    /// The recovery chart.
    #[must_use]
    pub fn history(&self) -> History {
        self.tally.history()
    }

    /// The disruptions of the last day: those that last first, then the
    /// latest to end.
    #[must_use]
    pub fn disruptions(&self) -> Vec<Disruption> {
        self.disruptions.list(&self.airfield)
    }

    /// Closes `runway` for `minutes`, at most a day.
    pub fn close_runway(&mut self, runway: &str, minutes: u16) -> CommandResult {
        let ms = u64::from(minutes) * MS_PER_MINUTE;
        if minutes == 0 || ms > MS_PER_DAY {
            return CommandResult::refused("a closure lasts 1 minute to a day");
        }
        self.user(&Command::CloseRunway {
            runway: runway.to_owned(),
            reason: Reason::Other,
            reopens_ms: self.now + ms,
        })
    }

    /// Lifts the user's closure of `runway`. Refused if the user has not
    /// closed it: an incident ends by itself.
    pub fn open_runway(&mut self, runway: &str) -> CommandResult {
        let snapshot = self.airport.snapshot();
        let known = snapshot.runways.iter().find(|r| r.name == runway);
        if let Some(state) = known.filter(|r| !r.closures.contains(&Reason::Other)) {
            return CommandResult::refused(&match state.reopens_ms {
                Some(at) => format!("{runway} can't be reopened before {}", hour_and_minute(at)),
                None => format!("{runway} is not closed"),
            });
        }
        self.user(&Command::OpenRunway {
            runway: runway.to_owned(),
            reason: Reason::Other,
        })
    }

    /// Stops the movements `scope` covers.
    pub fn ground_stop(&mut self, scope: StopScope) -> CommandResult {
        self.user(&Command::GroundStop {
            reason: Reason::Other,
            scope,
        })
    }

    /// Lifts the user's ground stop.
    pub fn lift_ground_stop(&mut self) -> CommandResult {
        self.user(&Command::LiftGroundStop {
            reason: Reason::Other,
        })
    }

    /// Sets the wind.
    pub fn set_wind(
        &mut self,
        direction_deg: u16,
        speed_kt: u16,
        gust_kt: Option<u16>,
    ) -> CommandResult {
        self.user(&Command::SetWind {
            direction_deg,
            speed_kt,
            gust_kt,
        })
    }

    /// Sets visibility and the runways' surface.
    pub fn set_conditions(&mut self, visibility: Visibility, surface: Surface) -> CommandResult {
        self.user(&Command::SetConditions {
            visibility,
            surface,
        })
    }

    /// Opens gates 1 to `gates` of `terminal`, at most the stands drawn.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    pub fn set_gates(&mut self, terminal: &str, gates: u16) -> CommandResult {
        let scene = self.planner.scene();
        let Some(t) = scene.terminal_index(terminal) else {
            return CommandResult::refused("no such terminal");
        };
        let drawn = u16::try_from(scene.terminals[t].stands.len()).unwrap_or(u16::MAX);
        if gates > drawn {
            return CommandResult::refused("more gates than the terminal has stands");
        }
        self.user(&Command::SetGates {
            terminal: terminal.to_owned(),
            gates,
        })
    }

    /// Sets what `runway` is used for. From then on the runways are the
    /// user's to choose, and the airport no longer changes plan by itself.
    pub fn set_runway_mode(&mut self, runway: &str, mode: RunwayMode) -> CommandResult {
        if self.airport.config().runway_index(runway).is_some() {
            self.planning.leave_to_user();
        }
        self.user(&Command::SetRunwayMode {
            runway: runway.to_owned(),
            mode,
        })
    }

    /// Declares an emergency for aircraft `aircraft_id` of the frame, if
    /// it is a flight waiting in the queue.
    pub fn declare_emergency(&mut self, aircraft_id: u32, kind: Emergency) -> CommandResult {
        let Some(flight) = self.planner.flight_of(aircraft_id).map(str::to_owned) else {
            return CommandResult::refused("no such aircraft");
        };
        let Some(declarable) = self.declarable(&flight) else {
            return CommandResult::refused("only a flight waiting in the queue can declare");
        };
        if !declarable.contains(&kind) {
            return CommandResult::refused(&format!("{flight} has already declared an emergency"));
        }
        self.user(&Command::DeclareEmergency {
            flight,
            kind,
            stops_ms: 0,
        })
    }

    /// Changes how often surprises come, drawing the next one afresh.
    pub fn set_surprises(&mut self, level: SurpriseLevel) -> CommandResult {
        self.surprises.set_level(level, self.now);
        self.after_command();
        CommandResult::accepted()
    }

    /// Starts a disruption now, as a surprise would, that ends by itself.
    /// Refused if it cannot happen, with the reason in words.
    pub fn trigger(&mut self, kind: SurpriseKind) -> CommandResult {
        let snapshot = self.snapshot_to_trigger(kind);
        match self.surprises.trigger(kind, self.now, &snapshot) {
            Ok(fired) => {
                self.carry_out(fired);
                self.after_command();
                CommandResult::accepted()
            }
            Err(reason) => CommandResult::refused(reason),
        }
    }

    /// The surprise level now.
    #[must_use]
    pub fn surprise_level(&self) -> SurpriseLevel {
        self.surprises.level()
    }

    /// Runs for `hours` of sim time from now in steps of a minute,
    /// for native sweeps.
    pub fn run_hours(&mut self, hours: u64) {
        let end = self.now + hours * MS_PER_HOUR;
        while self.now < end.min(MAX_SESSION_MS) {
            self.advance_to((self.now + MS_PER_MINUTE).min(end));
        }
    }
}
