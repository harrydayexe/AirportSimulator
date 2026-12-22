//! The live session: one airport with endless seeded traffic and
//! surprises, a sim clock with speed and pause, user commands at any
//! moment, a log that replays, and where every aircraft is.

use std::collections::VecDeque;

use airport::command::{Command, Emergency, Reason, RunwayMode, StopScope, Surface, Visibility};
use airport::{Airport, MS_PER_DAY, MS_PER_HOUR, MS_PER_MINUTE, Ms, Output, Snapshot};
use serde::{Deserialize, Serialize};

use crate::card::Card;
use crate::describe::{hour_and_minute, refusal_text};
use crate::events::{EventKind, EventLine, Severity, line_for, seconds};
use crate::feed::{Feed, TAG_SCENE, TAG_SURPRISES, TAG_TRIGGERS, TrafficLevel};
use crate::motion::{FrameColumns, Planner, RosterEntry};
use crate::preset::Preset;
use crate::scene::Scene;
use crate::stats::{History, SAMPLE_MS, Stats, Tally};
use crate::surprise::{Draws, Fired, SurpriseKind, SurpriseLevel, Surprises, refusal};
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
/// The record format of new sessions.
pub const RECORD_FORMAT: u32 = 2;
/// The first record format, whose sessions still replay as they were
/// played: their surprises draw all their details from one stream.
pub const FIRST_RECORD_FORMAT: u32 = 1;

/// How fast sim time runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionOptions {
    /// Seeds the traffic, the surprises and the motion.
    pub seed: u64,
    /// The airport.
    pub preset: Preset,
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
            preset: Preset::ParallelsAndCrossing,
            traffic: TrafficLevel::Normal,
            rush_hours: true,
            surprises: SurpriseLevel::Occasional,
            speed: Speed::X20,
        }
    }
}

/// A user command as logged: one the airport saw, a change of surprise
/// level, or a disruption the user started. The commands that disruption
/// sends are not logged, because replaying it sends them again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UserCommand {
    /// Sent to the airport.
    Airport(Command),
    /// The surprise level changed.
    Surprises {
        /// The new level.
        set_surprises: SurpriseLevel,
    },
    /// The user started a disruption.
    Trigger {
        /// Which one.
        trigger: SurpriseKind,
    },
}

/// One entry of the command log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Logged {
    /// The sim time it applied at.
    pub at_ms: Ms,
    /// What it was.
    pub command: UserCommand,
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

/// A saved session: enough to replay it exactly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// The record format: [`RECORD_FORMAT`], or [`FIRST_RECORD_FORMAT`] for
    /// a session that replays an old record.
    pub format: u32,
    /// The session's seed, also in `options`.
    pub seed: u64,
    /// How the session started.
    pub options: SessionOptions,
    /// Every user command, in order.
    pub commands: Vec<Logged>,
    /// The sim time it was saved at.
    pub end_ms: Ms,
    /// The airport's fingerprint then, in hex.
    pub fingerprint: String,
}

/// What became of a user command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandResult {
    /// Whether it was carried out.
    pub accepted: bool,
    /// Why not, if it was refused; otherwise empty.
    pub message: String,
    /// The log entry as JSON, or empty if it was refused before it
    /// reached the airport and so changed nothing and was not logged.
    pub logged: String,
}

impl CommandResult {
    fn refused(message: &str) -> Self {
        Self {
            accepted: false,
            message: message.to_owned(),
            logged: String::new(),
        }
    }
}

/// Why a record could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordError(pub String);

impl std::fmt::Display for RecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RecordError {}

/// What falls due next in the advance loop. Ties at one time go in this
/// order, then by the order items were added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Due {
    Sample,
    Feed,
    Surprise,
    Replay,
    Check,
}

/// A live airport.
#[derive(Debug)]
pub struct Session {
    options: SessionOptions,
    airport: Airport,
    planner: Planner,
    feed: Feed,
    surprises: Surprises,
    format: u32,
    speed: Speed,
    now: Ms,
    log: Vec<Logged>,
    replay: VecDeque<Logged>,
    check: Option<(Ms, String)>,
    next_sample: Ms,
    tally: Tally,
    events: VecDeque<EventLine>,
    airfield: Airfield,
    airfield_stale: bool,
    airfield_version: u32,
    frame: FrameColumns,
    surprise_commands: u64,
    surprise_rejections: u64,
    settled_at: Option<Ms>,
}

fn hex(fingerprint: u64) -> String {
    format!("{fingerprint:016x}")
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
        Self::of_format(options, RECORD_FORMAT)
    }

    fn of_format(options: SessionOptions, format: u32) -> Self {
        assert!(
            (FIRST_RECORD_FORMAT..=RECORD_FORMAT).contains(&format),
            "session: format {format}"
        );
        let config = options.preset.config();
        let scene = Scene::of(options.preset);
        let modes = config.runways.iter().map(|r| r.mode).collect();
        let airport = Airport::new(config).expect("presets are valid");
        let planner = Planner::new(
            scene,
            det::mix(options.seed, TAG_SCENE),
            &airport.active_runways(),
            modes,
        );
        let airfield = Airfield::of(&airport.snapshot(), WeatherEnds::default());
        let session = Self {
            options,
            feed: Feed::new(options.seed, options.traffic, options.rush_hours),
            surprises: Surprises::new(
                det::mix(options.seed, TAG_SURPRISES),
                det::mix(options.seed, TAG_TRIGGERS),
                options.surprises,
                if format == FIRST_RECORD_FORMAT {
                    Draws::Together
                } else {
                    Draws::Apart
                },
            ),
            format,
            speed: options.speed,
            airport,
            planner,
            now: 0,
            log: Vec::new(),
            replay: VecDeque::new(),
            check: None,
            next_sample: 0,
            tally: Tally::default(),
            events: VecDeque::new(),
            airfield,
            airfield_stale: false,
            airfield_version: 0,
            frame: FrameColumns::default(),
            surprise_commands: 0,
            surprise_rejections: 0,
            settled_at: None,
        };
        assert_eq!(session.airport.now_ms(), 0, "session: airport not at 0");
        session
    }

    /// A session that replays `json`, a [`Record`], as time passes. When
    /// it reaches the record's end it checks the fingerprint, and raises
    /// an alert if it differs. After that it carries on live.
    ///
    /// # Errors
    /// If the JSON is not a record of this format, or its commands are out
    /// of order or past its end.
    pub fn from_record(json: &str) -> Result<Self, RecordError> {
        let record: Record =
            serde_json::from_str(json).map_err(|e| RecordError(format!("not a record: {e}")))?;
        Self::replaying(record)
    }

    /// A session that replays `record`, as [`Session::from_record`].
    ///
    /// # Errors
    /// If the record is not of this format, its commands are out of order
    /// or past its end, or one is not a command the user's methods give.
    pub fn replaying(record: Record) -> Result<Self, RecordError> {
        if !(FIRST_RECORD_FORMAT..=RECORD_FORMAT).contains(&record.format) {
            return Err(RecordError(format!(
                "record format {} is not {FIRST_RECORD_FORMAT} to {RECORD_FORMAT}",
                record.format
            )));
        }
        if record.seed != record.options.seed {
            return Err(RecordError("the seed and the options disagree".to_owned()));
        }
        if record.end_ms > MAX_SESSION_MS {
            return Err(RecordError("the record ends too late".to_owned()));
        }
        let ordered = record.commands.windows(2).all(|w| w[0].at_ms <= w[1].at_ms);
        if !ordered || record.commands.iter().any(|c| c.at_ms > record.end_ms) {
            return Err(RecordError(
                "the commands are out of order or past the end".to_owned(),
            ));
        }
        let mut session = Self::of_format(record.options, record.format);
        if let Some(reason) = record
            .commands
            .iter()
            .find_map(|c| session.not_a_user_command(&c.command))
        {
            return Err(RecordError(format!(
                "the record has a command no user can give: {reason}"
            )));
        }
        session.replay = record.commands.into();
        session.check = Some((record.end_ms, record.fingerprint));
        Ok(session)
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

    /// Changes the speed. Not logged: it changes nothing that happens.
    pub fn set_speed(&mut self, speed: Speed) {
        self.speed = speed;
    }

    /// The command log so far.
    #[must_use]
    pub fn log(&self) -> &[Logged] {
        &self.log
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
    /// [`MAX_SKIP_MINUTES`]. Not logged: time never is.
    pub fn skip(&mut self, minutes: u16) {
        let skipped = Ms::from(minutes.min(MAX_SKIP_MINUTES)) * MS_PER_MINUTE;
        self.advance_to(self.now + skipped);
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
                Due::Replay => {
                    let entry = self.replay.pop_front().expect("replay item due");
                    // The live session refuses, and so never logs, an
                    // emergency for a flight not waiting or a disruption
                    // that cannot start; a record that has one was not made
                    // here, and it is skipped.
                    if self.possible(&entry.command) {
                        self.apply_logged(entry);
                    }
                }
                Due::Check => self.check_record(),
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
            self.replay.front().map(|e| (e.at_ms, Due::Replay)),
            self.check.as_ref().map(|(at, _)| (*at, Due::Check)),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Brings the airport to `t`. Every command is followed by an
    /// `AdvanceTime` to its own time, so the airport answers it at once,
    /// and a second `AdvanceTime` to the same time is skipped: a replay
    /// then sends the airport exactly what the live run sent, however the
    /// live run's ticks and commands fell.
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
    }

    fn take_outputs(&mut self, outputs: &[Output]) {
        for output in outputs {
            self.planner.observe_output(output);
            self.tally.observe(output);
            if changes_airfield(output) {
                self.airfield_stale = true;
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
        self.planner.observe_command(self.now, command);
        let outputs = self.airport.apply(command);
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
                self.tally.mark(self.now, "Wind shift".to_owned());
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
    }

    fn check_record(&mut self) {
        let (at, expected) = self.check.take().expect("a check due");
        let actual = hex(self.airport.fingerprint());
        if actual != expected {
            self.push_event(EventLine {
                at_s: seconds(at),
                kind: EventKind::RecordMismatch,
                severity: Severity::Alert,
                flight: None,
                runway: None,
                text: format!(
                    "The replay reached fingerprint {actual}, not the record's {expected}: \
                     the record comes from another version"
                ),
            });
        }
        assert!(self.check.is_none(), "session: checked twice");
    }

    /// Whether a replayed record's fingerprint check is still to come.
    #[must_use]
    pub fn replay_pending(&self) -> bool {
        self.check.is_some()
    }

    fn apply_logged(&mut self, entry: Logged) -> CommandResult {
        assert!(entry.at_ms == self.now, "session: logged command off time");
        let logged = serde_json::to_string(&entry).expect("a log entry serialises");
        let result = match &entry.command {
            UserCommand::Airport(command) => {
                if matches!(command, Command::AdvanceTime { .. }) {
                    CommandResult::refused("time moves only with the clock")
                } else {
                    let outputs = self.send(command);
                    let rejected = outputs.iter().find_map(|o| match o {
                        Output::Rejected { reason, .. } => Some(*reason),
                        _ => None,
                    });
                    CommandResult {
                        accepted: rejected.is_none(),
                        message: rejected.map(refusal_text).unwrap_or_default().to_owned(),
                        logged: logged.clone(),
                    }
                }
            }
            UserCommand::Surprises { set_surprises } => {
                self.surprises.set_level(*set_surprises, self.now);
                CommandResult {
                    accepted: true,
                    message: String::new(),
                    logged: logged.clone(),
                }
            }
            UserCommand::Trigger { trigger } => {
                let snapshot = self.snapshot_to_trigger(*trigger);
                match self.surprises.trigger(*trigger, self.now, &snapshot) {
                    Ok(fired) => {
                        self.carry_out(fired);
                        CommandResult {
                            accepted: true,
                            message: String::new(),
                            logged: logged.clone(),
                        }
                    }
                    Err(reason) => CommandResult::refused(reason),
                }
            }
        };
        if !result.logged.is_empty() {
            self.log.push(entry);
        }
        self.refresh_airfield();
        self.planner.frame(self.now, &mut self.frame);
        self.check_invariants();
        result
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
        if !self.airfield_stale && !inspected {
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

    /// Why `command` is not one the user's methods give, if it is not:
    /// only those may come from a record.
    fn not_a_user_command(&self, command: &UserCommand) -> Option<String> {
        let UserCommand::Airport(command) = command else {
            return None;
        };
        let refusal = match command {
            Command::CloseRunway { reason, .. }
            | Command::OpenRunway { reason, .. }
            | Command::GroundStop { reason, .. }
            | Command::LiftGroundStop { reason }
                if *reason != Reason::Other =>
            {
                Some("only surprises close runways or stop traffic for that reason".to_owned())
            }
            Command::CloseRunway { .. }
            | Command::OpenRunway { .. }
            | Command::GroundStop { .. }
            | Command::LiftGroundStop { .. }
            | Command::SetWind { .. }
            | Command::SetConditions { .. }
            | Command::SetRunwayMode { .. }
            | Command::DeclareEmergency { .. } => None,
            Command::SetGates { terminal, gates } => {
                let scene = self.planner.scene();
                let drawn = scene
                    .terminal_index(terminal)
                    .map(|t| scene.terminals[t].stands.len());
                match drawn {
                    Some(n) if usize::from(*gates) <= n => None,
                    Some(_) => Some("more gates than the terminal has stands".to_owned()),
                    None => Some(format!("no terminal {terminal}")),
                }
            }
            Command::AdvanceTime { .. }
            | Command::RequestLanding { .. }
            | Command::RequestDeparture { .. } => Some(format!("{command:?}")),
        };
        assert!(
            refusal.as_ref().is_none_or(|r| !r.is_empty()),
            "session: empty refusal"
        );
        refusal
    }

    /// Whether a logged `command` can happen now: an emergency needs its
    /// flight waiting in the queue, as [`Session::declare_emergency`]
    /// requires, and a disruption what [`Session::trigger`] requires.
    fn possible(&self, command: &UserCommand) -> bool {
        let snapshot = self.airport.snapshot();
        assert_eq!(snapshot.now_ms, self.now, "session: airport off time");
        match command {
            UserCommand::Airport(Command::DeclareEmergency { flight, .. }) => {
                snapshot.queue.iter().any(|f| &f.flight == flight)
            }
            UserCommand::Trigger { trigger } => refusal(*trigger, &snapshot).is_none(),
            UserCommand::Airport(_) | UserCommand::Surprises { .. } => true,
        }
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

    /// Logs and carries out a command the user gives now.
    fn user_command(&mut self, command: UserCommand) -> CommandResult {
        if self.replay_pending() {
            return CommandResult::refused("a record is replaying; wait for it to end");
        }
        self.apply_logged(Logged {
            at_ms: self.now,
            command,
        })
    }

    fn user(&mut self, command: Command) -> CommandResult {
        self.user_command(UserCommand::Airport(command))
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

    /// The record of the session so far.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn record(&self) -> Record {
        let record = Record {
            format: self.format,
            seed: self.options.seed,
            options: self.options,
            commands: self.log.clone(),
            end_ms: self.now,
            fingerprint: hex(self.airport.fingerprint()),
        };
        assert!(
            record.commands.iter().all(|c| c.at_ms <= record.end_ms),
            "session: logged past the clock"
        );
        record
    }

    /// The record as JSON.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn record_json(&self) -> String {
        serde_json::to_string(&self.record()).expect("a record serialises")
    }

    /// The airport's fingerprint, in hex.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        hex(self.airport.fingerprint())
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

    /// Closes `runway` for `minutes`, at most a day.
    pub fn close_runway(&mut self, runway: &str, minutes: u16) -> CommandResult {
        let ms = u64::from(minutes) * MS_PER_MINUTE;
        if minutes == 0 || ms > MS_PER_DAY {
            return CommandResult::refused("a closure lasts 1 minute to a day");
        }
        self.user(Command::CloseRunway {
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
        self.user(Command::OpenRunway {
            runway: runway.to_owned(),
            reason: Reason::Other,
        })
    }

    /// Stops the movements `scope` covers.
    pub fn ground_stop(&mut self, scope: StopScope) -> CommandResult {
        self.user(Command::GroundStop {
            reason: Reason::Other,
            scope,
        })
    }

    /// Lifts the user's ground stop.
    pub fn lift_ground_stop(&mut self) -> CommandResult {
        self.user(Command::LiftGroundStop {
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
        self.user(Command::SetWind {
            direction_deg,
            speed_kt,
            gust_kt,
        })
    }

    /// Sets visibility and the runways' surface.
    pub fn set_conditions(&mut self, visibility: Visibility, surface: Surface) -> CommandResult {
        self.user(Command::SetConditions {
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
        self.user(Command::SetGates {
            terminal: terminal.to_owned(),
            gates,
        })
    }

    /// Sets what `runway` is used for.
    pub fn set_runway_mode(&mut self, runway: &str, mode: RunwayMode) -> CommandResult {
        self.user(Command::SetRunwayMode {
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
        self.user(Command::DeclareEmergency { flight, kind })
    }

    /// Changes how often surprises come, drawing the next one afresh.
    pub fn set_surprises(&mut self, level: SurpriseLevel) -> CommandResult {
        self.user_command(UserCommand::Surprises {
            set_surprises: level,
        })
    }

    /// Starts a disruption now, as a surprise would, that ends by itself.
    /// Refused if it cannot happen, with the reason in words.
    pub fn trigger(&mut self, kind: SurpriseKind) -> CommandResult {
        self.user_command(UserCommand::Trigger { trigger: kind })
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
