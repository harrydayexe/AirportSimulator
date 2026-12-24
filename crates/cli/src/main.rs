//! `airport-sim`: command-line wrapper around the host.

use std::fmt::Write as _;
use std::io::Read as _;
use std::panic::{self, AssertUnwindSafe};
use std::process::ExitCode;

use host::DemoOptions;
#[cfg(test)]
use host::airport::command::DivertReason;
use host::airport::scenario::RunResult;
#[cfg(test)]
use host::airport::{Output, RunwayMode, StopScope, Surface, Visibility};
use host::faults::Level;
use host::mistakes::Switches;
use host::run::Report;
use host::trial::{Replay, Trial};
use play::describe::{clock, describe};

#[path = "play.rs"]
mod play_cmd;

const USAGE: &str = "\
usage: airport-sim <command> [options]

commands:
  demo            run the demonstration scenario and print what happened
  gen             print the demonstration scenario as JSON
  run <file>      run a scenario from a JSON file (`-` for standard input)
  seeds           play a short scenario on replicas under faults, seed after
                  seed, and stop at the first seed that breaks a rule
  replay          play one seed of `seeds` again and print its report
  play            run a live session natively and print a JSON summary: the
                  fingerprint, the stats and frames every 30 sim minutes
  airports        print a card for each real airport as JSON

options for demo, gen and replay:
  --seed N        random seed: for replay, of the whole run (default 1)

options for demo and gen:
  --hours N       hours of traffic (default 6)
  --arrivals N    arrivals an hour (default 40)
  --departures N  departures an hour (default 40)

options for demo and run:
  --json          print the full result as JSON
  --quiet         print only the summary

options for seeds and replay:
  --level L       how hard the faults are: calm, rough or hostile (default hostile)
  --replicas N    replicas of the airport, 1 to 9 (default 3)
  --mistake N     play with switch N of spec ticket E4 on, a mistake made on
                  purpose (repeat it for more); only in a build with the
                  `mistakes` feature, such as `just seeds-mistake N`. With 3
                  replicas, a few seeds catch switches 1, 2, 3, 5 and 9;
                  7 needs --replicas 5; an assertion, not a checker, stops
                  10; 4, 6 and 8 are rarely or never caught here: see
                  `cargo test -p host --test mistakes switch_N -- --ignored`

options for seeds:
  --seeds A..B    the seeds from A up to but not including B (default 0..100);
                  A.. goes on until a seed fails or the program is stopped
  --quiet         do not report progress every 10000 seeds

options for play:
  --seed N        seed of the session (default 1)
  --preset P      parallels_and_crossing (default), single_runway,
                  close_parallels, midfield_terminal, heathrow, gatwick,
                  london_city, charles_de_gaulle, dubai, hong_kong,
                  kennedy, o_hare, atlanta or san_francisco; a sweep takes
                  turns unless given
  --design CODE   in place of --preset, an airport as the drawing page writes
                  one: a terminal (small, medium or large, -long or -wide),
                  then for each runway how far east and north of it the
                  middle is and its length, in metres, such as
                  medium-wide/0.670.3000/-300.-680.2800
  --airports A    which take turns in a sweep: all (default), invented or real
  --hours N       sim hours to run (default 24)
  --surprises L   off, occasional (default) or frequent
  --traffic L     quiet, normal (default) or busy
  --seeds A..B    sweep: play each seed by the minute and again in one stride,
                  and stop at the first stopped by an assertion, with a
                  request refused, or whose fingerprints differ
  --quiet         in a sweep, do not report progress every 100 seeds

options for replay:
  --trace         print everything that happened in the run before its report
  --json          print only the replay as JSON: the nodes as they started,
                  the trace and how the run ended, as the web app gets it
";

/// Each option, and the commands that take it, as [`USAGE`] lists them.
/// [`FILE`] stands for the scenario file of `run`.
const TAKEN_BY: &[(&str, &[&str])] = &[
    ("--seed", &["demo", "gen", "replay", "play"]),
    ("--hours", &["demo", "gen", "play"]),
    ("--arrivals", &["demo", "gen"]),
    ("--departures", &["demo", "gen"]),
    ("--json", &["demo", "run", "replay"]),
    ("--quiet", &["demo", "run", "seeds", "play"]),
    ("--level", &["seeds", "replay"]),
    ("--replicas", &["seeds", "replay"]),
    ("--mistake", &["seeds", "replay"]),
    ("--seeds", &["seeds", "play"]),
    ("--preset", &["play"]),
    ("--design", &["play"]),
    ("--airports", &["play"]),
    ("--surprises", &["play"]),
    ("--traffic", &["play"]),
    ("--trace", &["replay"]),
    (FILE, &["run"]),
];

/// The name [`TAKEN_BY`] gives a scenario file.
const FILE: &str = "a scenario file";

/// How often a sweep of seeds says how far it has got.
const PROGRESS_EVERY: u64 = 10_000;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(printed) => {
            print!("{}", printed.text);
            if printed.passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// What a command prints, and whether every rule it checked held.
#[derive(Debug, PartialEq, Eq)]
struct Printed {
    /// The text for standard output.
    text: String,
    /// Whether the program should report success.
    passed: bool,
}

impl Printed {
    /// `text`, from a command that checked nothing that could fail.
    fn ok(text: String) -> Self {
        Self { text, passed: true }
    }
}

/// The seeds a sweep plays: from `first`, up to but not including `end`,
/// or with no end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SeedRange {
    /// The first seed.
    first: u64,
    /// The seed after the last, or `None` to go on until one fails.
    end: Option<u64>,
}

impl SeedRange {
    /// `A..B` or `A..`, with `A` below `B`.
    fn parse(text: &str) -> Option<Self> {
        let (first, end) = text.split_once("..")?;
        let first = first.parse().ok()?;
        let end = match end {
            "" => None,
            end => Some(end.parse().ok().filter(|&end| end > first)?),
        };
        Some(Self { first, end })
    }
}

struct Options {
    demo: DemoOptions,
    json: bool,
    quiet: bool,
    file: Option<String>,
    level: Level,
    replicas: u32,
    mistakes: Switches,
    seeds: SeedRange,
    trace: bool,
    play: play_cmd::PlayOptions,
    /// The options given, by their names in [`TAKEN_BY`], so that one the
    /// command does not take can be refused rather than ignored.
    given: Vec<&'static str>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            demo: DemoOptions::default(),
            json: false,
            quiet: false,
            file: None,
            level: Level::Hostile,
            replicas: Trial::REPLICAS,
            mistakes: Switches::NONE,
            seeds: SeedRange {
                first: 0,
                end: Some(100),
            },
            trace: false,
            play: play_cmd::PlayOptions::default(),
            given: Vec::new(),
        }
    }
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut mistakes = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if let Some(&(name, _)) = TAKEN_BY.iter().find(|&&(name, _)| name == arg) {
            options.given.push(name);
        }
        let mut number = |name: &str| -> Result<u64, String> {
            args.next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("{name} needs a whole number\n\n{USAGE}"))
        };
        let small = |n: u64| u32::try_from(n).map_err(|_| format!("{n} is too large"));
        match arg.as_str() {
            "--seed" => options.demo.seed = number("--seed")?,
            "--hours" => {
                let hours = number("--hours")?;
                options.demo.hours = small(hours)?;
                options.play.hours = Some(hours);
            }
            "--preset" | "--design" | "--airports" | "--surprises" | "--traffic" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{arg} needs a value\n\n{USAGE}"))?;
                match arg.as_str() {
                    "--preset" => {
                        let preset: play::Preset = play_cmd::parse_name("preset", value)?;
                        options.play.site = Some(preset.into());
                    }
                    "--design" => {
                        options.play.site = Some(play::Design::parse(value)?.into());
                    }
                    "--airports" => {
                        options.play.airports = play_cmd::parse_name("set of airports", value)?;
                    }
                    "--surprises" => {
                        options.play.surprises =
                            Some(play_cmd::parse_name("surprise level", value)?);
                    }
                    _ => {
                        options.play.traffic = Some(play_cmd::parse_name("traffic level", value)?);
                    }
                }
            }
            "--arrivals" => options.demo.arrivals_per_hour = small(number("--arrivals")?)?,
            "--departures" => options.demo.departures_per_hour = small(number("--departures")?)?,
            "--replicas" => {
                let n = number("--replicas")?;
                options.replicas = u32::try_from(n)
                    .ok()
                    .filter(|n| (1..=Trial::MAX_REPLICAS).contains(n))
                    .ok_or_else(|| {
                        format!("--replicas needs 1 to {}\n\n{USAGE}", Trial::MAX_REPLICAS)
                    })?;
            }
            "--mistake" => mistakes.push(small(number("--mistake")?)?),
            "--level" => {
                options.level = args
                    .next()
                    .ok_or_else(|| format!("--level needs a level\n\n{USAGE}"))?
                    .parse()?;
            }
            "--seeds" => {
                options.seeds = args
                    .next()
                    .and_then(|v| SeedRange::parse(v))
                    .ok_or_else(|| {
                        format!("--seeds needs a range such as 0..100 or 100..\n\n{USAGE}")
                    })?;
            }
            "--json" => options.json = true,
            "--quiet" => options.quiet = true,
            "--trace" => options.trace = true,
            file if options.file.is_none() && (file == "-" || !file.starts_with('-')) => {
                options.file = Some(file.to_owned());
                options.given.push(FILE);
            }
            other => return Err(format!("unexpected argument {other}\n\n{USAGE}")),
        }
    }
    options.mistakes = Switches::of(&mistakes)?;
    Ok(options)
}

/// Refuse any option in `options` that `command` does not take, rather
/// than ignore it: `seeds --seed 19` would otherwise play seeds 0 to 99.
fn check_taken(command: &str, options: &Options) -> Result<(), String> {
    for &given in &options.given {
        let takes = TAKEN_BY
            .iter()
            .any(|&(name, commands)| name == given && commands.contains(&command));
        if !takes {
            return Err(format!("{command} does not take {given}\n\n{USAGE}"));
        }
    }
    if ["--preset", "--design"]
        .iter()
        .all(|option| options.given.contains(option))
    {
        return Err(format!(
            "{command} takes --preset or --design, not both\n\n{USAGE}"
        ));
    }
    Ok(())
}

fn run(args: &[String]) -> Result<Printed, String> {
    let Some((command, rest)) = args.split_first() else {
        return Err(USAGE.to_owned());
    };
    if command == "airports" && rest.is_empty() {
        return Ok(play_cmd::airports());
    }
    if !TAKEN_BY
        .iter()
        .any(|(_, commands)| commands.contains(&command.as_str()))
    {
        return Err(USAGE.to_owned());
    }
    let options = parse(rest)?;
    check_taken(command, &options)?;
    let scenario = match command.as_str() {
        "gen" => return Ok(Printed::ok(host::demo_scenario_json(options.demo) + "\n")),
        "demo" => host::demo_scenario_json(options.demo),
        "run" => read(options.file.as_deref())?,
        "seeds" => return Ok(sweep(&options)),
        "replay" => return Ok(replay(&options)),
        "play" if options.given.contains(&"--seeds") => {
            return Ok(play_cmd::sweep(options.seeds, &options.play, options.quiet));
        }
        "play" => return play_cmd::run(options.demo.seed, &options.play),
        _ => return Err(USAGE.to_owned()),
    };
    if options.json {
        return Ok(Printed::ok(host::run_scenario_json(&scenario)? + "\n"));
    }
    Ok(Printed::ok(report(
        &host::run_scenario(&scenario)?,
        options.quiet,
    )))
}

fn read(file: Option<&str>) -> Result<String, String> {
    match file {
        None => Err(format!("run needs a scenario file\n\n{USAGE}")),
        Some("-") => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|e| format!("cannot read standard input: {e}"))?;
            Ok(text)
        }
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}")),
    }
}

/// The trial of `seed` with the level, replicas and mistakes of `options`.
fn trial(seed: u64, options: &Options) -> Trial {
    Trial {
        seed,
        level: options.level,
        replicas: options.replicas,
        mistakes: options.mistakes,
    }
}

/// How a trial is played, after its seed: `hostile, 3 replicas`, then the
/// switches it has on, if any.
fn setting(trial: &Trial) -> String {
    let mut text = format!("{}, {}", trial.level, replicas(trial.replicas));
    match trial.mistakes.numbers().count() {
        0 => {}
        1 => {
            let _ = write!(text, ", switch {}", trial.mistakes);
        }
        _ => {
            let _ = write!(text, ", switches {}", trial.mistakes);
        }
    }
    text
}

/// Run `f`, turning a panic (an assertion in the code that stopped the run)
/// into its message. The panic is still printed to standard error as usual,
/// with where in the code it happened.
fn unless_stopped<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    panic::catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default()
    })
}

/// Play the trials of `options.seeds` in turn, stopping at the first that
/// breaks a rule or is stopped by an assertion in the code.
fn sweep(options: &Options) -> Printed {
    let SeedRange { first, end } = options.seeds;
    let mut seed = first;
    loop {
        let trial = trial(seed, options);
        match unless_stopped(|| trial.run()) {
            Ok(report) if report.passed() => {}
            ended => {
                return Printed {
                    text: failed(&trial, first, &ended),
                    passed: false,
                };
            }
        }
        if !options.quiet && (seed - first) % PROGRESS_EVERY == PROGRESS_EVERY - 1 {
            eprintln!("seeds {first} to {seed} passed");
        }
        match seed.checked_add(1) {
            Some(next) if Some(next) != end => seed = next,
            _ => break,
        }
    }
    let switches = match options.mistakes.numbers().count() {
        0 => String::new(),
        1 => format!(", and switch {} on", options.mistakes),
        _ => format!(", and switches {} on", options.mistakes),
    };
    Printed::ok(format!(
        "seeds {first} to {seed} passed at the {} level, with {}{switches}\n",
        options.level,
        replicas(options.replicas)
    ))
}

/// `1 replica`, `3 replicas`.
fn replicas(n: u32) -> String {
    if n == 1 {
        "1 replica".to_owned()
    } else {
        format!("{n} replicas")
    }
}

/// What a sweep prints about the trial that failed, after the seeds from
/// `first` before it passed: the seed, the rule, and how to replay it, on
/// the command line and, if the web view can play it, in the browser.
fn failed(trial: &Trial, first: u64, ended: &Result<Report, String>) -> String {
    let Trial {
        seed,
        level,
        replicas,
        mistakes,
    } = *trial;
    let setting = setting(trial);
    let mut text = String::new();
    match ended {
        Ok(report) => {
            let rule = report.first_failure().map_or("?", |failure| failure.rule);
            let _ = writeln!(text, "seed {seed} broke the rule \"{rule}\" ({setting})");
            let _ = writeln!(text, "{report}");
        }
        Err(message) => {
            let _ = writeln!(
                text,
                "seed {seed} was stopped by an assertion in the code ({setting})"
            );
            let _ = writeln!(text, "{message}");
        }
    }
    if seed > first {
        let _ = writeln!(text, "seeds {first} to {} passed before it", seed - 1);
    }
    // The replay is built as this sweep was: with the switches, and with
    // the whole-state scans if the sweep had them, since one may be what
    // stopped it.
    let features = match (!mistakes.is_empty(), cfg!(feature = "paranoid")) {
        (false, false) => "",
        (true, false) => " --features mistakes",
        (false, true) => " --features paranoid",
        (true, true) => " --features mistakes,paranoid",
    };
    let mut switches = String::new();
    for n in mistakes.numbers() {
        let _ = write!(switches, " --mistake {n}");
    }
    let _ = writeln!(text, "\nreplay it with the trace on:");
    let _ = writeln!(
        text,
        "  cargo run --release -p airport-sim{features} -- replay --seed {seed} --level {level} \
         --replicas {replicas}{switches} --trace"
    );
    // The web view plays the usual number of replicas with one switch at
    // most, and cannot catch an assertion to show the trace up to it.
    let one_switch = mistakes.numbers().count() <= 1;
    if ended.is_ok() && replicas == Trial::REPLICAS && one_switch {
        let (recipe, switch) = if mistakes.is_empty() {
            ("dev", String::new())
        } else {
            ("dev-mistakes", format!(", switch {mistakes}"))
        };
        let _ = writeln!(text, "or watch it in the browser:");
        let _ = writeln!(
            text,
            "  just {recipe}, then on the replica view: seed {seed}, faults {level}{switch}"
        );
    }
    text
}

/// Play the trial of `options.demo.seed` again, tracing it if asked, and
/// print its report.
fn replay(options: &Options) -> Printed {
    let trial = trial(options.demo.seed, options);
    let _on = trial.mistakes.make();
    let (mut sim, schedule, answer) = trial.build();
    let start = if options.trace || options.json {
        Replay::watch(&mut sim)
    } else {
        Vec::new()
    };
    let ended = unless_stopped(|| sim.finish(&schedule, &answer));
    let passed = ended.as_ref().is_ok_and(Report::passed);
    if options.json {
        let ended = ended.as_ref().map_err(String::as_str);
        return Printed {
            text: Replay::new(&trial, start, &sim, ended).to_json() + "\n",
            passed,
        };
    }
    let mut text = String::new();
    if options.trace {
        let _ = writeln!(text, "{}", sim.trace());
    }
    match ended {
        Ok(report) => {
            let _ = writeln!(text, "{report}");
        }
        Err(message) => {
            let _ = writeln!(
                text,
                "seed {} was stopped by an assertion in the code at {} ms: {message}",
                trial.seed,
                sim.now()
            );
        }
    }
    Printed { text, passed }
}

fn report(result: &RunResult, quiet: bool) -> String {
    let mut text = String::new();
    if !quiet {
        for output in &result.outputs {
            if let Some(line) = describe(output) {
                let _ = writeln!(text, "{line}");
            }
        }
        let _ = writeln!(text);
    }
    let end = &result.end;
    let stats = end.stats;
    let mean = |total: u64, count: u64| total.checked_div(count).unwrap_or(0) / 1_000;
    let _ = writeln!(text, "ended at     {}", clock(end.now_ms));
    let _ = writeln!(text, "accepted     {}", stats.accepted);
    let _ = writeln!(
        text,
        "landed       {} (mean delay {} s)",
        stats.landed,
        mean(stats.arrival_delay_ms, stats.landed)
    );
    let _ = writeln!(
        text,
        "departed     {} (mean delay {} s)",
        stats.departed,
        mean(stats.departure_delay_ms, stats.departed)
    );
    let _ = writeln!(text, "diverted     {}", stats.diverted);
    let _ = writeln!(text, "cancelled    {}", stats.cancelled);
    let _ = writeln!(text, "rejected     {}", stats.rejected);
    let _ = writeln!(text, "still queued {}", end.queue.len());
    let _ = writeln!(text, "fingerprint  {}", end.fingerprint);
    text
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use host::airport::command::GoAroundReason;
    use host::airport::{Emergency, Reason, RejectReason};

    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn clock_formats_simulated_time() {
        assert_eq!(clock(0), "00:00:00");
        assert_eq!(clock(999), "00:00:00");
        assert_eq!(clock(3_661_000), "01:01:01");
        assert_eq!(clock(86_399_999), "23:59:59");
        // Hours are not wrapped at a day.
        assert_eq!(clock(360_000_000), "100:00:00");
    }

    #[test]
    fn options_have_defaults() {
        let options = parse(&[]).unwrap();
        assert_eq!(options.demo, DemoOptions::default());
        assert_eq!(options.demo.seed, 1);
        assert_eq!(options.demo.hours, 6);
        assert_eq!(options.demo.arrivals_per_hour, 40);
        assert_eq!(options.demo.departures_per_hour, 40);
        assert!(!options.json && !options.quiet);
        assert_eq!(options.file, None);
    }

    #[test]
    fn each_option_is_read() {
        let options = parse(&args(&[
            "--seed",
            "7",
            "--hours",
            "2",
            "--arrivals",
            "10",
            "--departures",
            "5",
            "--json",
            "--quiet",
            "file.json",
        ]))
        .unwrap();
        assert_eq!(
            options.demo,
            DemoOptions {
                seed: 7,
                hours: 2,
                arrivals_per_hour: 10,
                departures_per_hour: 5,
            }
        );
        assert!(options.json && options.quiet);
        assert_eq!(options.file.as_deref(), Some("file.json"));
    }

    #[test]
    fn a_number_option_needs_a_number() {
        for list in [
            &["--seed"][..],
            &["--seed", "x"],
            &["--seed", "-5"],
            &["--seed", "--json"],
        ] {
            let Err(error) = parse(&args(list)) else {
                panic!("{list:?} was accepted");
            };
            assert!(error.starts_with("--seed needs a whole number"), "{error}");
        }
    }

    #[test]
    fn an_hour_count_must_fit() {
        let Err(error) = parse(&args(&["--hours", "4294967296"])) else {
            panic!("accepted");
        };
        assert_eq!(error, "4294967296 is too large");
    }

    #[test]
    fn unknown_and_surplus_arguments_are_refused() {
        for (list, start) in [
            (&["--bogus"][..], "unexpected argument --bogus"),
            (&["a.json", "b.json"], "unexpected argument b.json"),
        ] {
            let Err(error) = parse(&args(list)) else {
                panic!("{list:?} was accepted");
            };
            assert!(error.starts_with(start), "{error}");
        }
    }

    #[test]
    fn a_dash_means_standard_input() {
        assert_eq!(parse(&args(&["-"])).unwrap().file.as_deref(), Some("-"));
    }

    #[test]
    fn no_command_or_an_unknown_one_prints_usage() {
        assert_eq!(run(&[]), Err(USAGE.to_owned()));
        assert_eq!(run(&args(&["fly"])), Err(USAGE.to_owned()));
    }

    #[test]
    fn gen_prints_the_scenario_the_host_builds() {
        let expected = host::demo_scenario_json(DemoOptions {
            seed: 7,
            ..DemoOptions::default()
        }) + "\n";
        assert_eq!(
            run(&args(&["gen", "--seed", "7"])),
            Ok(Printed::ok(expected))
        );
    }

    #[test]
    fn run_needs_a_file_that_exists() {
        let error = run(&args(&["run"])).unwrap_err();
        assert!(error.starts_with("run needs a scenario file"), "{error}");
        let error = run(&args(&["run", "/no/such/file"])).unwrap_err();
        assert!(error.starts_with("cannot read /no/such/file: "), "{error}");
    }

    #[test]
    fn options_for_seeds_and_replay_have_defaults() {
        let options = parse(&[]).unwrap();
        assert_eq!(options.level, Level::Hostile);
        assert_eq!(options.replicas, 3);
        assert_eq!(
            options.seeds,
            SeedRange {
                first: 0,
                end: Some(100)
            }
        );
        assert!(!options.trace);
    }

    #[test]
    fn options_for_seeds_and_replay_are_read() {
        let options = parse(&args(&[
            "--level",
            "rough",
            "--replicas",
            "5",
            "--seeds",
            "10..20",
            "--trace",
        ]))
        .unwrap();
        assert_eq!(options.level, Level::Rough);
        assert_eq!(options.replicas, 5);
        assert_eq!(
            options.seeds,
            SeedRange {
                first: 10,
                end: Some(20)
            }
        );
        assert!(options.trace);
        let open = parse(&args(&["--seeds", "7.."])).unwrap();
        assert_eq!(
            open.seeds,
            SeedRange {
                first: 7,
                end: None
            }
        );
    }

    #[test]
    fn bad_options_for_seeds_and_replay_are_refused() {
        for (list, start) in [
            (&["--level"][..], "--level needs a level"),
            (&["--level", "stormy"], "stormy is not a level"),
            (&["--replicas", "0"], "--replicas needs 1 to 9"),
            (&["--replicas", "10"], "--replicas needs 1 to 9"),
            (&["--replicas", "63"], "--replicas needs 1 to 9"),
            (&["--replicas", "4000000000"], "--replicas needs 1 to 9"),
            (&["--replicas", "4294967296"], "--replicas needs 1 to 9"),
            (&["--replicas", "x"], "--replicas needs a whole number"),
            (&["--seeds"], "--seeds needs a range"),
            (&["--seeds", "5"], "--seeds needs a range"),
            (&["--seeds", "5..5"], "--seeds needs a range"),
            (&["--seeds", "5..2"], "--seeds needs a range"),
            (&["--seeds", "..5"], "--seeds needs a range"),
            (&["--seeds", "a..b"], "--seeds needs a range"),
        ] {
            let Err(error) = parse(&args(list)) else {
                panic!("{list:?} was accepted");
            };
            assert!(error.starts_with(start), "{list:?}: {error}");
        }
        // The usage and the error agree on the bound.
        assert!(USAGE.contains(&format!("1 to {} (default 3)", Trial::MAX_REPLICAS)));
        assert!(parse(&args(&["--replicas", "9"])).is_ok());
    }

    #[test]
    fn an_option_for_another_command_is_refused() {
        for (list, start) in [
            (&["seeds", "--seed", "1"][..], "seeds does not take --seed"),
            (
                &["replay", "--seeds", "0..1"],
                "replay does not take --seeds",
            ),
            (&["gen", "--trace"], "gen does not take --trace"),
            (&["gen", "--json"], "gen does not take --json"),
            (&["run", "-", "--seed", "1"], "run does not take --seed"),
            (&["demo", "file.json"], "demo does not take a scenario file"),
            (
                &["seeds", "--level", "calm", "--seeds", "0..1", "--trace"],
                "seeds does not take --trace",
            ),
            (&["replay", "--quiet"], "replay does not take --quiet"),
        ] {
            let Err(error) = run(&args(list)) else {
                panic!("{list:?} was accepted");
            };
            assert!(error.starts_with(start), "{list:?}: {error}");
        }
        // The table and the usage agree: the blocks of options in the usage
        // pair each option with the commands that take it.
        let mut listed = BTreeSet::new();
        for block in USAGE.split("\n\n") {
            let Some((head, lines)) = block
                .strip_prefix("options for ")
                .and_then(|block| block.split_once(":\n"))
            else {
                continue;
            };
            for line in lines.lines() {
                let Some(name) = line.strip_prefix("  --") else {
                    continue;
                };
                let name = format!("--{}", name.split(' ').next().unwrap_or_default());
                for command in head
                    .split([',', ' '])
                    .filter(|w| !w.is_empty() && *w != "and")
                {
                    listed.insert((command.to_owned(), name.clone()));
                }
            }
        }
        let table: BTreeSet<_> = TAKEN_BY
            .iter()
            .filter(|&&(name, _)| name != FILE)
            .flat_map(|&(name, commands)| {
                commands
                    .iter()
                    .map(move |&command| (command.to_owned(), name.to_owned()))
            })
            .collect();
        assert_eq!(listed, table);
    }

    #[test]
    fn a_sweep_that_passes_says_which_seeds_it_played() {
        let printed = run(&args(&["seeds", "--seeds", "3..5", "--level", "rough"])).unwrap();
        assert_eq!(
            printed,
            Printed::ok("seeds 3 to 4 passed at the rough level, with 3 replicas\n".to_owned())
        );
        let one = run(&args(&[
            "seeds",
            "--seeds",
            "3..4",
            "--level",
            "calm",
            "--replicas",
            "1",
        ]))
        .unwrap();
        assert_eq!(
            one,
            Printed::ok("seeds 3 to 3 passed at the calm level, with 1 replica\n".to_owned())
        );
        let trial = Trial {
            replicas: 1,
            ..Trial::new(3, Level::Calm)
        };
        assert_eq!(setting(&trial), "calm, 1 replica");
    }

    #[test]
    #[ignore = "simulation: run by `just sims`"]
    fn a_replay_prints_its_report_and_its_trace_if_asked() {
        let plain = run(&args(&["replay", "--seed", "2", "--level", "calm"])).unwrap();
        assert!(plain.passed);
        assert_eq!(
            plain.text,
            format!("{}\n", Trial::new(2, Level::Calm).run())
        );
        let traced = run(&args(&[
            "replay", "--seed", "2", "--level", "calm", "--trace",
        ]))
        .unwrap();
        assert!(traced.passed);
        assert!(traced.text.ends_with(&plain.text));
        assert!(traced.text.starts_with("        0 ms  node 0 woken\n"));
        let json = run(&args(&[
            "replay", "--seed", "2", "--level", "calm", "--json",
        ]))
        .unwrap();
        assert!(json.passed);
        // The replay the browser gets for the same trial.
        assert_eq!(json.text, host::replay_json(2, "calm", &[]).unwrap() + "\n");
    }

    #[test]
    fn a_run_stopped_by_an_assertion_is_reported_with_its_message() {
        assert_eq!(unless_stopped(|| 7), Ok(7));
        // A panic's message without arguments is a `&str`; with, a `String`.
        assert_eq!(
            unless_stopped(|| panic!("H1 broke")),
            Err::<(), _>("H1 broke".to_owned())
        );
        let n = 3;
        assert_eq!(
            unless_stopped(|| panic!("H{n} broke")),
            Err::<(), _>("H3 broke".to_owned())
        );
        let text = failed(&Trial::new(9, Level::Rough), 4, &Err("H1 broke".to_owned()));
        assert!(
            text.starts_with(
                "seed 9 was stopped by an assertion in the code (rough, 3 replicas)\nH1 broke\n\
                 seeds 4 to 8 passed before it\n"
            ),
            "{text}"
        );
    }

    #[test]
    #[ignore = "simulation: run by `just sims`"]
    fn a_broken_build_is_caught_with_a_seed_that_replays_to_the_same_failure() {
        // Switch 7 of spec ticket E4: count two copies of the same vote
        // reply as two votes.
        let swept = run(&args(&[
            "seeds",
            "--level",
            "rough",
            "--replicas",
            "5",
            "--mistake",
            "7",
            "--seeds",
            "0..100",
        ]))
        .unwrap();
        assert!(!swept.passed, "{}", swept.text);
        let text = &swept.text;
        let seed: u64 = text
            .strip_prefix("seed ")
            .and_then(|rest| rest.split(' ').next())
            .and_then(|seed| seed.parse().ok())
            .unwrap_or_else(|| panic!("no seed: {text}"));
        assert!(
            text.starts_with(&format!(
                "seed {seed} broke the rule \"one leader per term\" (rough, 5 replicas, switch 7)\n"
            )),
            "{text}"
        );
        // The command it prints replays the seed, with the trace on and the
        // same switch, in a build that has it.
        let command = text
            .lines()
            .find_map(|line| {
                line.strip_prefix("  cargo run --release -p airport-sim --features mistakes -- ")
            })
            .unwrap_or_else(|| panic!("no command: {text}"));
        assert_eq!(
            command,
            format!("replay --seed {seed} --level rough --replicas 5 --mistake 7 --trace")
        );
        // The web view plays three replicas, so it is not offered.
        assert!(!text.contains("browser"), "{text}");
        let replayed = run(&args(&command.split(' ').collect::<Vec<_>>())).unwrap();
        assert!(!replayed.passed);
        // To the same failure: the report the sweep printed ends the replay,
        // after the trace.
        let report = Trial {
            seed,
            level: Level::Rough,
            replicas: 5,
            mistakes: Switches::of(&[7]).unwrap(),
        }
        .run();
        assert!(!report.passed());
        assert!(text.contains(&format!("\n{report}\n")), "{text}");
        // And before it, the trace, from the start of the run to the event
        // after which the rule was broken.
        let trace = replayed
            .text
            .strip_suffix(&format!("\n{report}\n"))
            .unwrap_or_else(|| panic!("the report does not end the replay"));
        assert!(trace.starts_with("        0 ms  "), "{trace}");
        let at = report.first_failure().unwrap().at;
        let last = trace.lines().last().unwrap();
        assert!(last.starts_with(&format!("{at:>9} ms  ")), "{last}");
        assert!(trace.lines().count() > 20, "{trace}");
    }

    #[test]
    fn switches_are_read_by_number_and_checked() {
        let options = parse(&args(&["--mistake", "9", "--mistake", "2"])).unwrap();
        assert_eq!(options.mistakes, Switches::of(&[2, 9]).unwrap());
        assert!(parse(&[]).unwrap().mistakes.is_empty());
        for (list, start) in [
            (&["--mistake"][..], "--mistake needs a whole number"),
            (&["--mistake", "x"], "--mistake needs a whole number"),
            (&["--mistake", "11"], "there is no switch 11"),
        ] {
            let Err(error) = parse(&args(list)) else {
                panic!("{list:?} was accepted");
            };
            assert!(error.starts_with(start), "{list:?}: {error}");
        }
    }

    #[test]
    fn a_seed_failed_by_one_switch_is_offered_to_the_browser() {
        // Switch 2 of spec ticket E4, forget who you voted for when
        // restarting: caught at the first seed at the rough level.
        let swept = run(&args(&[
            "seeds",
            "--level",
            "rough",
            "--mistake",
            "2",
            "--seeds",
            "0..1",
        ]))
        .unwrap();
        assert!(!swept.passed);
        assert!(
            swept.text.starts_with(
                "seed 0 broke the rule \"one vote per term\" (rough, 3 replicas, switch 2)\n"
            ),
            "{}",
            swept.text
        );
        assert!(
            swept.text.ends_with(
                "\nreplay it with the trace on:\n  cargo run --release -p airport-sim --features \
                 mistakes -- replay --seed 0 --level rough --replicas 3 --mistake 2 --trace\n\
                 or watch it in the browser:\n  just dev-mistakes, then on the replica view: \
                 seed 0, faults rough, switch 2\n"
            ),
            "{}",
            swept.text
        );
        // The replay the browser gets for it is the one the command line
        // prints, and fails the same way.
        let json = run(&args(&[
            "replay",
            "--seed",
            "0",
            "--level",
            "rough",
            "--mistake",
            "2",
            "--json",
        ]))
        .unwrap();
        assert!(!json.passed);
        assert_eq!(
            json.text,
            host::replay_json(0, "rough", &[2]).unwrap() + "\n"
        );
        let replay: serde_json::Value = serde_json::from_str(&json.text).unwrap();
        assert_eq!(replay["mistakes"], serde_json::json!([2]));
        assert_eq!(replay["end"]["rule"], "one vote per term");
        // With no switch, the same seed passes.
        let plain = run(&args(&["seeds", "--level", "rough", "--seeds", "0..1"])).unwrap();
        assert_eq!(
            plain,
            Printed::ok("seeds 0 to 0 passed at the rough level, with 3 replicas\n".to_owned())
        );
    }

    #[test]
    fn a_mean_delay_with_no_flights_is_zero() {
        let empty = r#"{"airport":{"name":"X","runways":[{"low":"09","high":"27","heading_deg":90,"length_m":3000}]},"commands":[]}"#;
        let result = host::run_scenario(empty).unwrap();
        let text = report(&result, true);
        assert!(text.contains("landed       0 (mean delay 0 s)"), "{text}");
        assert!(text.contains("departed     0 (mean delay 0 s)"), "{text}");
    }

    fn landed(emergency: Option<Emergency>) -> Output {
        Output::Landed {
            flight: "BAW1".into(),
            aircraft: "A320".into(),
            runway: "27L".into(),
            at_ms: 60_000,
            vacated_ms: 110_000,
            stopped_ms: 0,
            delay_ms: 12_000,
            emergency,
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one check per kind of output reads best in one place"
    )]
    fn every_output_has_its_line() {
        let line = |output: Output| describe(&output).unwrap();
        assert_eq!(
            describe(&Output::Accepted {
                flight: "A".into(),
                at_ms: 0
            }),
            None
        );
        assert_eq!(
            line(landed(Some(Emergency::Mayday))),
            "00:01:00 BAW1 (A320) landed on 27L, delayed 12 s [mayday]"
        );
        assert!(line(landed(Some(Emergency::PanPan))).ends_with(" [panpan]"));
        assert!(line(landed(None)).ends_with("delayed 12 s"));
        assert_eq!(
            line(Output::Departed {
                flight: "D".into(),
                aircraft: "B738".into(),
                runway: "09".into(),
                at_ms: 0,
                vacated_ms: 40_000,
                delay_ms: 0,
                emergency: None,
            }),
            "00:00:00 D (B738) departed from 09, delayed 0 s"
        );
        assert_eq!(
            line(Output::WindChanged {
                at_ms: 0,
                direction_deg: 5,
                speed_kt: 10,
                gust_kt: None,
            }),
            "00:00:00 wind 005 at 10 kt"
        );
        assert_eq!(
            line(Output::WindChanged {
                at_ms: 0,
                direction_deg: 5,
                speed_kt: 10,
                gust_kt: Some(25),
            }),
            "00:00:00 wind 005 at 10 kt gusting 25"
        );
        assert_eq!(
            line(Output::ConditionsChanged {
                at_ms: 0,
                visibility: Visibility::Low,
                surface: Surface::Wet,
            }),
            "00:00:00 low visibility, wet runways"
        );
        assert!(
            line(Output::RunwayOpened {
                runway: "09/27".into(),
                at_ms: 0,
                reason: Reason::Storm,
                open: false
            })
            .contains("still closed")
        );
        assert_eq!(
            line(Output::GroundStopStarted {
                at_ms: 0,
                reason: Reason::Curfew,
                scope: StopScope::Departures,
            }),
            "00:00:00 ground stop for departures: curfew"
        );
        assert!(
            line(Output::GroundStopLifted {
                at_ms: 0,
                reason: Reason::Storm,
                clear: false
            })
            .ends_with(", another remains")
        );
        assert!(
            line(Output::Rejected {
                subject: "A".into(),
                at_ms: 0,
                reason: RejectReason::DuplicateFlight
            })
            .contains("rejected: DuplicateFlight")
        );
        assert_eq!(
            line(Output::RunwayInspection {
                runway: "09/27".into(),
                from_ms: 60_000,
                until_ms: 960_000
            }),
            "00:01:00 runway 09/27 shut for inspection until 00:16:00"
        );
        assert_eq!(
            line(Output::ApproachStarted {
                flight: "A".into(),
                runway: "27L".into(),
                at_ms: 0,
                lands_ms: 157_665
            }),
            "00:00:00 A on final for 27L, landing at 00:02:37"
        );
        assert_eq!(
            line(Output::WentAround {
                flight: "A".into(),
                runway: "27L".into(),
                at_ms: 60_000,
                reason: GoAroundReason::RunwayClosed
            }),
            "00:01:00 A went around from 27L: the runway closed"
        );
        assert_eq!(
            line(Output::Diverted {
                flight: "A".into(),
                at_ms: 60_000,
                delay_ms: 30_000,
                reason: DivertReason::NoRunway
            }),
            "00:01:00 A diverted after 30 s: no runway it can use"
        );
        assert_eq!(
            line(Output::RunwayClosed {
                runway: "09/27".into(),
                at_ms: 60_000,
                reason: Reason::Storm,
                reopens_ms: 3_600_000
            }),
            "00:01:00 runway 09/27 closed until 01:00:00: storm"
        );
        assert_eq!(
            line(Output::GateAssigned {
                flight: "A".into(),
                terminal: "T1".into(),
                gate: 3,
                at_ms: 60_000,
                parks_ms: 150_713
            }),
            "00:01:00 A taxiing to T1 gate 3, there at 00:02:30"
        );
        assert_eq!(
            line(Output::PushedBack {
                flight: "D".into(),
                runway: "09L".into(),
                at_ms: 0,
                ready_ms: 350_152
            }),
            "00:00:00 D pushed back for 09L, there at 00:05:50"
        );
        for output in [
            Output::Parked {
                flight: "A".into(),
                terminal: "T1".into(),
                gate: 3,
                at_ms: 0,
            },
            Output::WaitingForGate {
                flight: "A".into(),
                at_ms: 0,
            },
            Output::LeftGate {
                flight: "A".into(),
                terminal: "T1".into(),
                gate: 3,
                at_ms: 0,
            },
            Output::Rerouted {
                flight: "D".into(),
                runway: "09R".into(),
                at_ms: 0,
                ready_ms: 1,
            },
            Output::GatesChanged {
                terminal: "T1".into(),
                at_ms: 0,
                gates: 4,
            },
            Output::Cancelled {
                flight: "A2".into(),
                at_ms: 0,
            },
            Output::RunwayModeChanged {
                runway: "09L/27R".into(),
                at_ms: 0,
                mode: RunwayMode::TakeOffs,
            },
        ] {
            let text = line(output);
            assert!(
                text.starts_with("00:00:00 ") && !text.contains('{'),
                "{text}"
            );
        }
        assert_eq!(
            line(Output::ActiveRunways {
                at_ms: 0,
                runways: vec!["27R".into(), "27L".into()]
            }),
            "00:00:00 runways in use: 27R, 27L"
        );
        for output in [
            Output::Diverted {
                flight: "A".into(),
                at_ms: 0,
                delay_ms: 0,
                reason: DivertReason::HoldLimit,
            },
            Output::EmergencyDeclared {
                flight: "A".into(),
                at_ms: 0,
                kind: Emergency::Mayday,
            },
            Output::GroundStopStarted {
                at_ms: 0,
                reason: Reason::Storm,
                scope: StopScope::All,
            },
        ] {
            assert!(line(output).starts_with("00:00:00 "));
        }
    }

    #[test]
    fn play_prints_the_same_summary_for_the_same_seed() {
        let given = args(&[
            "play",
            "--seed",
            "3",
            "--hours",
            "2",
            "--preset",
            "single_runway",
        ]);
        let first = run(&given).unwrap();
        assert!(first.passed);
        assert_eq!(first, run(&given).unwrap());
        let summary: serde_json::Value = serde_json::from_str(&first.text).unwrap();
        assert_eq!(summary["end_ms"], 7_200_000);
        assert_eq!(summary["frames"].as_array().unwrap().len(), 4);
        assert_eq!(summary["options"]["site"]["preset"], "single_runway");
        assert_eq!(summary["rejected"], 0);
        assert!(run(&args(&["play", "--preset", "nowhere"])).is_err());
        assert!(run(&args(&["play", "--hours", "0"])).is_err());
    }

    #[test]
    fn play_plays_a_design() {
        let code = "large-wide/0.670.3000/-300.-680.2800";
        let play = |more: &[&str]| run(&args(&[&["play", "--hours", "1"], more].concat()));
        let printed = play(&["--design", code]).unwrap();
        let summary: serde_json::Value = serde_json::from_str(&printed.text).unwrap();
        assert_eq!(
            summary["options"]["site"]["design"],
            serde_json::json!({
                "terminal": "large_wide",
                "runways": [
                    { "along_m": 0, "out_m": 670, "length_m": 3000 },
                    { "along_m": -300, "out_m": -680, "length_m": 2800 },
                    null,
                    null,
                ],
            })
        );
        assert_eq!(summary["rejected"], 0);
        let sweep = play(&["--design", code, "--seeds", "0..2"]).unwrap();
        assert!(sweep.passed, "{}", sweep.text);
    }

    #[test]
    fn a_bad_design_or_one_beside_a_preset_is_refused() {
        let play = |more: &[&str]| run(&args(&[&["play"], more].concat())).unwrap_err();
        assert_eq!(
            play(&["--design", "huge/0.670.3000"]),
            "That address isn't of an airport anyone could draw here"
        );
        assert!(play(&["--design"]).starts_with("--design needs a value\n"));
        let design = ["--design", "medium-wide/0.670.3000"];
        let preset = ["--preset", "heathrow"];
        for both in [[design, preset], [preset, design]] {
            assert!(
                play(&both.concat()).starts_with("play takes --preset or --design, not both\n")
            );
        }
        let elsewhere = run(&args(&[&["seeds"], &design[..]].concat())).unwrap_err();
        assert!(elsewhere.starts_with("seeds does not take --design\n"));
    }

    #[test]
    fn airports_prints_a_card_for_each_real_airport() {
        let printed = run(&args(&["airports"])).unwrap();
        let cards: serde_json::Value = serde_json::from_str(&printed.text).unwrap();
        assert_eq!(cards.as_array().unwrap().len(), 10);
        assert_eq!(cards[0]["code"], "LHR");
        assert!(run(&args(&["airports", "--seed", "1"])).is_err());
    }

    #[test]
    fn a_play_sweep_plays_every_seed() {
        let printed = run(&args(&[
            "play", "--seeds", "0..3", "--hours", "1", "--quiet",
        ]))
        .unwrap();
        assert!(printed.passed, "{}", printed.text);
        assert_eq!(printed.text, "play seeds 0 to 2 passed, 1 hours each\n");
        let sweep = |airports| {
            run(&args(&[
                "play",
                "--seeds",
                "2..3",
                "--hours",
                "1",
                "--airports",
                airports,
            ]))
        };
        assert!(sweep("real").unwrap().passed);
        assert!(sweep("imaginary").is_err());
    }
}
