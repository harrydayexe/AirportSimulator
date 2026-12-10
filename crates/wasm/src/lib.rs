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
/// under that level's seeded faults, with every checker on. Returns its
/// replay as JSON: each node's view at the start, the whole trace, and how
/// the run ended. See `host::replay_json`. The same seed and level give the
/// same JSON as `airport-sim replay --seed S --level L --json`.
///
/// # Errors
/// Throws if `level` names no level.
#[wasm_bindgen(js_name = runTrial)]
pub fn run_trial(seed: u64, level: &str) -> Result<String, JsError> {
    host::replay_json(seed, level).map_err(|message| JsError::new(&message))
}
