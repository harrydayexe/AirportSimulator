//! `airport-sim play`: a live session run natively, for comparing with the
//! browser and for seed sweeps.

use std::fmt::Write as _;

use play::Preset;
use play::feed::TrafficLevel;
use play::session::{Record, Session, SessionOptions};
use play::surprise::SurpriseLevel;
use serde::Serialize;
use serde_json::json;

use crate::{Printed, SeedRange, unless_stopped};

/// Hours a session runs unless told otherwise: one day.
pub const DEFAULT_HOURS: u64 = 24;
/// The longest session the command runs: thirty days.
pub const MAX_HOURS: u64 = 30 * 24;
/// How often the summary records a frame: every 30 sim minutes.
pub const SAMPLE_MS: u64 = 30 * 60_000;

/// What `play` was asked to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayOptions {
    /// The preset, if given; a sweep otherwise takes turns.
    pub preset: Option<Preset>,
    /// Traffic level, if given.
    pub traffic: Option<TrafficLevel>,
    /// Surprise level, if given.
    pub surprises: Option<SurpriseLevel>,
    /// Hours to run, if given.
    pub hours: Option<u64>,
    /// A record to replay.
    pub record: Option<String>,
}

/// One of `play`'s enumerated values, by its serde name.
pub fn parse_name<T: serde::de::DeserializeOwned>(what: &str, text: &str) -> Result<T, String> {
    serde_json::from_value(serde_json::Value::String(text.to_owned()))
        .map_err(|_| format!("{text} is not a {what}"))
}

/// The frame of `session` now, as the summary prints it.
fn frame(session: &Session) -> serde_json::Value {
    let f = session.frame();
    json!({
        "at_s": session.now_s(),
        "ids": f.ids,
        "x": f.x,
        "y": f.y,
        "z": f.z,
        "heading": f.heading,
        "phase": f.phase,
        "flags": f.flags,
    })
}

/// Runs `session` to `end_ms` in steps of a minute, sampling a frame every
/// [`SAMPLE_MS`].
fn run_to(session: &mut Session, end_ms: u64) -> Vec<serde_json::Value> {
    let mut frames = Vec::new();
    let mut t = session.now_ms();
    while t < end_ms {
        t = (t + 60_000).min(end_ms);
        session.advance_to(t);
        if t.is_multiple_of(SAMPLE_MS) {
            frames.push(frame(session));
        }
    }
    frames
}

/// The JSON summary of a finished run.
fn summary(session: &Session, frames: &[serde_json::Value]) -> serde_json::Value {
    let (drawn, started) = session.surprise_counts();
    json!({
        "options": session.options(),
        "end_ms": session.now_ms(),
        "fingerprint": session.fingerprint(),
        "stats": session.stats(),
        "rejected": session.airport().stats().rejected,
        "surprises": { "drawn": drawn, "started": started },
        "movements": session.planner().movements(),
        "forced_blends": session.planner().forced_blends(),
        "frames": frames,
    })
}

fn to_text(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("a summary serialises") + "\n"
}

/// The session options for `seed` from `options`, with the preset given
/// or `fallback`.
fn session_options(seed: u64, options: &PlayOptions, fallback: Preset) -> SessionOptions {
    let defaults = SessionOptions::default();
    SessionOptions {
        seed,
        preset: options.preset.unwrap_or(fallback),
        traffic: options.traffic.unwrap_or(defaults.traffic),
        surprises: options.surprises.unwrap_or(defaults.surprises),
        ..defaults
    }
}

/// Runs one session, or replays a record, and prints its summary.
///
/// # Errors
/// If the record cannot be read or is not one, or the hours are too many.
pub fn run(seed: u64, options: &PlayOptions) -> Result<Printed, String> {
    let hours = options.hours.unwrap_or(DEFAULT_HOURS);
    if hours == 0 || hours > MAX_HOURS {
        return Err(format!("--hours needs 1 to {MAX_HOURS} for play"));
    }
    if let Some(path) = &options.record {
        let text = if path == "-" {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                .map_err(|e| format!("cannot read standard input: {e}"))?;
            text
        } else {
            std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?
        };
        let record: Record =
            serde_json::from_str(&text).map_err(|e| format!("{path} is not a record: {e}"))?;
        let end = record.end_ms;
        let mut session = Session::replaying(record).map_err(|e| e.to_string())?;
        let frames = run_to(&mut session, end);
        let mismatch = session
            .events()
            .iter()
            .any(|e| e.kind == play::events::EventKind::RecordMismatch);
        let mut value = summary(&session, &frames);
        value["matched"] = json!(!mismatch);
        return Ok(Printed {
            text: to_text(&value),
            passed: !mismatch,
        });
    }
    let mut session = Session::new(session_options(seed, options, Preset::default()));
    let frames = run_to(&mut session, hours * 3_600_000);
    Ok(Printed::ok(to_text(&summary(&session, &frames))))
}

/// Plays the seeds of `seeds` in turn, each on its preset (taking turns
/// unless one is given), stopping at the first that an assertion stops,
/// that has a request refused, or whose record does not replay.
pub fn sweep(seeds: SeedRange, options: &PlayOptions, quiet: bool) -> Printed {
    let hours = options.hours.unwrap_or(DEFAULT_HOURS).clamp(1, MAX_HOURS);
    let SeedRange { first, end } = seeds;
    let mut seed = first;
    loop {
        let turn = seed % u64::try_from(Preset::ALL.len()).expect("a few presets");
        let fallback = Preset::ALL[usize::try_from(turn).expect("a few presets")];
        let session_options = session_options(seed, options, fallback);
        let outcome = unless_stopped(|| {
            let mut session = Session::new(session_options);
            let _ = run_to(&mut session, hours * 3_600_000);
            let rejected = session.airport().stats().rejected;
            if rejected > 0 {
                return Err(format!("{rejected} commands refused"));
            }
            let mut replay =
                Session::from_record(&session.record_json()).map_err(|e| e.to_string())?;
            let _ = run_to(&mut replay, session.now_ms());
            if replay.fingerprint() == session.fingerprint() {
                Ok(())
            } else {
                Err("its record did not replay to the same fingerprint".to_owned())
            }
        });
        let failure = match outcome {
            Ok(Ok(())) => None,
            Ok(Err(message)) => Some(message),
            Err(message) => Some(format!("stopped by an assertion in the code: {message}")),
        };
        if let Some(message) = failure {
            let preset = to_text(&session_options.preset);
            let mut text = format!("seed {seed} failed ({}): {message}\n", preset.trim());
            if seed > first {
                let _ = writeln!(text, "seeds {first} to {} passed before it", seed - 1);
            }
            let _ = writeln!(
                text,
                "\nreplay it: cargo run --release -p airport-sim --features paranoid -- play \
                 --seed {seed} --preset {} --hours {hours}{}",
                preset.trim().trim_matches('"'),
                options
                    .surprises
                    .map(|s| format!(" --surprises {}", to_text(&s).trim().trim_matches('"')))
                    .unwrap_or_default()
            );
            return Printed {
                text,
                passed: false,
            };
        }
        if !quiet && (seed - first) % 100 == 99 {
            eprintln!("play seeds {first} to {seed} passed");
        }
        match seed.checked_add(1) {
            Some(next) if Some(next) != end => seed = next,
            _ => break,
        }
    }
    Printed::ok(format!(
        "play seeds {first} to {seed} passed, {hours} hours each\n"
    ))
}
