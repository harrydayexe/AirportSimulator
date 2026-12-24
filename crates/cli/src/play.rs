//! `airport-sim play`: a live session run natively, for comparing with the
//! browser and for seed sweeps.

use std::fmt::Write as _;

use play::demand::TrafficLevel;
use play::session::{Session, SessionOptions};
use play::surprise::SurpriseLevel;
use play::{Preset, Site};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Printed, SeedRange, unless_stopped};

/// Hours a session runs unless told otherwise: one day.
pub const DEFAULT_HOURS: u64 = 24;
/// The longest session the command runs: thirty days.
pub const MAX_HOURS: u64 = 30 * 24;
/// How often the summary records a frame: every 30 sim minutes.
pub const SAMPLE_MS: u64 = 30 * 60_000;

/// Which airports take turns in a sweep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Airports {
    /// Every one.
    #[default]
    All,
    /// The ones made up for tests.
    Invented,
    /// The real ones.
    Real,
}

impl Airports {
    fn presets(self) -> &'static [Preset] {
        match self {
            Self::All => &Preset::ALL,
            Self::Invented => &Preset::INVENTED,
            Self::Real => &Preset::REAL,
        }
    }
}

/// What `play` was asked to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayOptions {
    /// The preset or the design, if given; a sweep otherwise takes turns.
    pub site: Option<Site>,
    /// The airports that take turns in a sweep without one.
    pub airports: Airports,
    /// Traffic level, if given.
    pub traffic: Option<TrafficLevel>,
    /// Surprise level, if given.
    pub surprises: Option<SurpriseLevel>,
    /// Hours to run, if given.
    pub hours: Option<u64>,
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
        "disruptions": session.disruptions(),
        "layout": session.layout(),
        "frames": frames,
    })
}

fn to_text(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("a summary serialises") + "\n"
}

/// `airport-sim airports`: what the browser shows for choosing one.
pub fn airports() -> Printed {
    Printed::ok(to_text(&play::catalogue::catalogue()))
}

/// The serde name of one of `play`'s enumerated values, which
/// [`parse_name`] reads.
fn name(value: &impl Serialize) -> String {
    to_text(value).trim().trim_matches('"').to_owned()
}

/// The option that names `site`, and its name there.
fn site_args(site: Site) -> (&'static str, String) {
    match site {
        Site::Preset(preset) => ("--preset", name(&preset)),
        Site::Design(design) => ("--design", design.code()),
    }
}

/// The arguments that play `seed` again as a sweep with `options` did: as a
/// sweep of one, since only a sweep checks for refusals and for one stride
/// reaching the same end.
fn replay_args(seed: u64, site: Site, hours: u64, options: &PlayOptions) -> String {
    let end = seed
        .checked_add(1)
        .map_or_else(String::new, |end| end.to_string());
    let (option, site) = site_args(site);
    let mut args = format!("play --seeds {seed}..{end} {option} {site} --hours {hours}");
    if let Some(traffic) = &options.traffic {
        let _ = write!(args, " --traffic {}", name(traffic));
    }
    if let Some(surprises) = &options.surprises {
        let _ = write!(args, " --surprises {}", name(surprises));
    }
    args
}

/// The session options for `seed` from `options`, at the airport given or
/// `fallback`.
fn session_options(seed: u64, options: &PlayOptions, fallback: Preset) -> SessionOptions {
    let defaults = SessionOptions::default();
    SessionOptions {
        seed,
        site: options.site.unwrap_or(fallback.into()),
        traffic: options.traffic.unwrap_or(defaults.traffic),
        surprises: options.surprises.unwrap_or(defaults.surprises),
        ..defaults
    }
}

/// Runs one session and prints its summary.
///
/// # Errors
/// If the hours are none or too many.
pub fn run(seed: u64, options: &PlayOptions) -> Result<Printed, String> {
    let hours = options.hours.unwrap_or(DEFAULT_HOURS);
    if hours == 0 || hours > MAX_HOURS {
        return Err(format!("--hours needs 1 to {MAX_HOURS} for play"));
    }
    let mut session = Session::new(session_options(seed, options, Preset::default()));
    let frames = run_to(&mut session, hours * 3_600_000);
    Ok(Printed::ok(to_text(&summary(&session, &frames))))
}

/// Plays the seeds of `seeds` in turn, each at its airport (taking turns
/// unless one is given), stopping at the first that an assertion stops,
/// that has a request refused, or that ends elsewhere when
/// its time passes in one stride instead of by the minute.
pub fn sweep(seeds: SeedRange, options: &PlayOptions, quiet: bool) -> Printed {
    let hours = options.hours.unwrap_or(DEFAULT_HOURS).clamp(1, MAX_HOURS);
    let SeedRange { first, end } = seeds;
    let mut seed = first;
    loop {
        let presets = options.airports.presets();
        let turn = seed % u64::try_from(presets.len()).expect("a few presets");
        let fallback = presets[usize::try_from(turn).expect("a few presets")];
        let session_options = session_options(seed, options, fallback);
        let outcome = unless_stopped(|| {
            let mut session = Session::new(session_options);
            session.run_hours(hours);
            let rejected = session.airport().stats().rejected;
            if rejected > 0 {
                return Err(format!("{rejected} commands refused"));
            }
            let mut stride = Session::new(session_options);
            stride.advance_to(session.now_ms());
            if stride.fingerprint() == session.fingerprint() {
                Ok(())
            } else {
                Err("one stride reached another fingerprint than steps of a minute".to_owned())
            }
        });
        let failure = match outcome {
            Ok(Ok(())) => None,
            Ok(Err(message)) => Some(message),
            Err(message) => Some(format!("stopped by an assertion in the code: {message}")),
        };
        if let Some(message) = failure {
            let (_, site) = site_args(session_options.site);
            let mut text = format!("seed {seed} failed ({site}): {message}\n");
            if seed > first {
                let _ = writeln!(text, "seeds {first} to {} passed before it", seed - 1);
            }
            let _ = writeln!(
                text,
                "\nreplay it: cargo run --release -p airport-sim --features paranoid -- {}",
                replay_args(seed, session_options.site, hours, options)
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

#[cfg(test)]
mod tests {
    use play::Design;

    use super::*;

    #[test]
    fn a_failing_seed_is_replayed_as_the_sweep_played_it() {
        let mut options = PlayOptions::default();
        assert_eq!(
            replay_args(412, Preset::SingleRunway.into(), 24, &options),
            "play --seeds 412..413 --preset single_runway --hours 24"
        );
        options.traffic = Some(TrafficLevel::Busy);
        options.surprises = Some(SurpriseLevel::Frequent);
        assert_eq!(
            replay_args(u64::MAX, Preset::MidfieldTerminal.into(), 6, &options),
            format!(
                "play --seeds {}.. --preset midfield_terminal --hours 6 --traffic busy \
                 --surprises frequent",
                u64::MAX
            )
        );
        let design = Design::parse("large-wide/0.670.3000/-300.-680.2800").unwrap();
        assert_eq!(
            replay_args(7, design.into(), 3, &PlayOptions::default()),
            "play --seeds 7..8 --design large-wide/0.670.3000/-300.-680.2800 --hours 3"
        );
    }
}
