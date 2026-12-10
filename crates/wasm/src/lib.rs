//! WebAssembly bindings for the web app. Keep this layer thin: it converts
//! types and forwards calls to the host, and holds no logic of its own.

use host::DemoOptions;
use wasm_bindgen::prelude::{JsError, wasm_bindgen};

/// The demonstration scenario as JSON. See `host::demo_scenario_json`.
/// `seed` is a full `u64` (a `bigint` in JavaScript), so any seed the
/// command line prints can be replayed in the browser.
#[wasm_bindgen(js_name = demoScenario)]
#[must_use]
pub fn demo_scenario(
    seed: u64,
    hours: u32,
    arrivals_per_hour: u32,
    departures_per_hour: u32,
) -> String {
    host::demo_scenario_json(DemoOptions {
        seed,
        hours,
        arrivals_per_hour,
        departures_per_hour,
    })
}

/// Runs a scenario given as JSON and returns the result as JSON. See
/// `host::run_scenario_json`.
///
/// # Errors
/// Throws if the JSON is not a scenario or its airport is invalid.
#[wasm_bindgen(js_name = runScenario)]
pub fn run_scenario(scenario_json: &str) -> Result<String, JsError> {
    host::run_scenario_json(scenario_json).map_err(|message| JsError::new(&message))
}

/// The trial of `seed` at the fault `level` (`"calm"`, `"rough"` or
/// `"hostile"`): a short scenario played by three replicas and the driver
/// under that level's seeded faults, with every checker on, and the
/// switches of spec ticket E4 numbered in `mistakes`, if given, on. Returns
/// its replay as JSON: each node's view at the start, the whole trace, and
/// how the run ended. See `host::replay_json`. The same seed, level and
/// switches give the same JSON as `airport-sim replay --seed S --level L
/// --json` (with `--mistake N` for each switch), unless an assertion stops
/// the run: natively that is a `stopped` ending, here it throws a
/// `RuntimeError`.
///
/// # Errors
/// Throws if `level` names no level, or `mistakes` a switch this build does
/// not have: a normal build has none (see [`mistakes`]). Throws a
/// `RuntimeError` if an assertion stops the run: a panic in WebAssembly
/// traps, and cannot be caught to report a `stopped` ending.
#[wasm_bindgen(js_name = runTrial)]
pub fn run_trial(seed: u64, level: &str, mistakes: Option<Vec<u32>>) -> Result<String, JsError> {
    host::replay_json(seed, level, &mistakes.unwrap_or_default())
        .map_err(|message| JsError::new(&message))
}

/// The switches of spec ticket E4 this build has, as JSON: a list of
/// objects with each one's `number` and `mistake`. See
/// `host::mistakes::switches_json`. Always `[]` in a normal build: only a
/// build with the `mistakes` feature (`just dev-mistakes`) has any.
#[wasm_bindgen]
#[must_use]
pub fn mistakes() -> String {
    host::mistakes::switches_json()
}
