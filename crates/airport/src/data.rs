//! The data tables behind the four modelled aspects of real operations
//! (design/design-proposal.md, Phase 1). Every number the rules use lives
//! here, not in the logic.
//!
//! Sources: ICAO Doc 4444 (PANS-ATM) chapter 4 for the wake turbulence
//! categories, chapters 5, 6 and 8 for the separation minima, and the ICAO
//! A380 wake guidance for the "super" rows. Approach speeds and runway
//! lengths are representative published figures per type. Check a value
//! against the rule book before changing it.

use serde::{Deserialize, Serialize};

use crate::Ms;

/// ICAO wake turbulence category, lightest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WakeClass {
    /// 7 000 kg or less.
    Light,
    /// Between 7 000 kg and 136 000 kg.
    Medium,
    /// 136 000 kg or more.
    Heavy,
    /// The Airbus A380.
    Super,
}

impl WakeClass {
    const fn index(self) -> usize {
        let index = self as usize;
        assert!(
            (index == 0) == matches!(self, WakeClass::Light),
            "WakeClass::index: only Light is class zero"
        );
        index
    }
}

/// Minimum radar separation on approach where wake is not the limit, in
/// nautical miles (Doc 4444, 8.7.3).
pub const MIN_RADAR_SEPARATION_NM: u32 = 3;

/// Minimum distance between landings in low visibility, in nautical miles,
/// in place of [`MIN_RADAR_SEPARATION_NM`]. A wake minimum that is larger
/// still applies. **Assumption. Check.**
pub const LOW_VISIBILITY_SEPARATION_NM: u32 = 6;

/// Wake separation on approach in nautical miles, `[leader][follower]`.
/// Zero means wake sets no minimum for that pair (Doc 4444, 8.7.3.4, plus
/// the A380 guidance).
const WAKE_APPROACH_NM: [[u32; 4]; 4] = [
    // follower: Light, Medium, Heavy, Super
    [0, 0, 0, 0], // behind a Light
    [5, 0, 0, 0], // behind a Medium
    [6, 5, 4, 0], // behind a Heavy
    [8, 7, 6, 0], // behind a Super
];

/// The same under the newer categories (`RECAT-EU`), their six classes
/// squeezed into four. **Check.**
const RECAT_APPROACH_NM: [[u32; 4]; 4] = [
    // follower: Light, Medium, Heavy, Super
    [0, 0, 0, 0], // behind a Light
    [5, 0, 0, 0], // behind a Medium
    [7, 4, 3, 0], // behind a Heavy
    [8, 5, 4, 0], // behind a Super
];

/// Which table of wake separations an airport uses on approach.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum WakeScheme {
    /// The four classes of ICAO Doc 4444.
    #[default]
    Doc4444,
    /// The newer, mostly closer gaps that many large airports use.
    Recat,
}

impl WakeScheme {
    const fn approach_nm(self) -> &'static [[u32; 4]; 4] {
        match self {
            Self::Doc4444 => &WAKE_APPROACH_NM,
            Self::Recat => &RECAT_APPROACH_NM,
        }
    }
}

/// Required distance between two arrivals on the same runway, in nautical
/// miles: the wake minimum of `scheme` or `min_nm`, whichever is greater. `min_nm` is
/// [`MIN_RADAR_SEPARATION_NM`], or [`LOW_VISIBILITY_SEPARATION_NM`] in low
/// visibility.
///
/// # Panics
/// If `min_nm` is neither of those, which would be a bug in the caller.
#[must_use]
pub fn approach_separation_nm(
    scheme: WakeScheme,
    leader: WakeClass,
    follower: WakeClass,
    min_nm: u32,
) -> u32 {
    assert!(
        min_nm == MIN_RADAR_SEPARATION_NM || min_nm == LOW_VISIBILITY_SEPARATION_NM,
        "approach_separation_nm: a minimum of {min_nm} nm"
    );
    let nm = scheme.approach_nm()[leader.index()][follower.index()].max(min_nm);
    assert!(
        (min_nm..=8).contains(&nm),
        "approach_separation_nm: {nm} nm for {leader:?} then {follower:?}"
    );
    nm
}

/// Minimum time between two departures from the same runway where wake is
/// not the limit (Doc 4444, 5.6: one-minute separation).
pub const MIN_DEPARTURE_INTERVAL_MS: Ms = 60_000;

/// Wake separation between departures in milliseconds, `[leader][follower]`
/// (Doc 4444, 5.8.3, plus the A380 guidance). Zero means no wake minimum.
const WAKE_DEPARTURE_MS: [[Ms; 4]; 4] = [
    // follower: Light, Medium, Heavy, Super
    [0, 0, 0, 0],                   // behind a Light
    [120_000, 0, 0, 0],             // behind a Medium
    [120_000, 120_000, 0, 0],       // behind a Heavy
    [180_000, 180_000, 120_000, 0], // behind a Super
];

/// Required time between two departures from the same runway: the wake
/// minimum or the general minimum, whichever is greater.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn departure_separation_ms(leader: WakeClass, follower: WakeClass) -> Ms {
    let ms = WAKE_DEPARTURE_MS[leader.index()][follower.index()].max(MIN_DEPARTURE_INTERVAL_MS);
    assert!(
        ms <= 180_000,
        "departure_separation_ms: {ms} ms is above the longest wake minimum"
    );
    ms
}

/// Time an arrival occupies the runway from crossing the threshold to
/// turning off, by wake class, for a runway with well-placed exits. A
/// runway's `exit_extra_ms` is added on top.
const ARRIVAL_OCCUPANCY_MS: [Ms; 4] = [40_000, 50_000, 55_000, 60_000];

/// Time a departure occupies the runway from starting its roll to lifting
/// off, by wake class.
const DEPARTURE_OCCUPANCY_MS: [Ms; 4] = [30_000, 40_000, 50_000, 55_000];

/// The shortest time any movement occupies a runway.
pub const MIN_OCCUPANCY_MS: Ms = 30_000;

/// Time a landing occupies a wet runway beyond what it would dry.
/// **Assumption. Check.**
pub const WET_EXTRA_OCCUPANCY_MS: Ms = 10_000;

/// The speed at which a jet turns off a runway at its jet exit, in metres a
/// second.
pub const JET_EXIT_SPEED_M_S: u64 = 15;

/// The nearest a jet exit may be to the threshold, as a percentage of the
/// runway's length: its centre.
pub const MIN_JET_EXIT_PERCENT: u8 = 50;

/// Runway length an aircraft needs on a wet runway, as a percentage of the
/// length it needs dry. **Assumption. Check.**
pub const WET_LENGTH_PERCENT: u32 = 115;

/// See [`ARRIVAL_OCCUPANCY_MS`].
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn arrival_occupancy_ms(class: WakeClass) -> Ms {
    let ms = ARRIVAL_OCCUPANCY_MS[class.index()];
    assert!(
        ms >= MIN_OCCUPANCY_MS,
        "arrival_occupancy_ms: {ms} ms for {class:?} is below the minimum"
    );
    assert!(
        ms <= 60_000,
        "arrival_occupancy_ms: {ms} ms for {class:?} is above the table"
    );
    ms
}

/// How long a landing of type `index` takes to slow evenly from its
/// approach speed to [`JET_EXIT_SPEED_M_S`] over `exit_m` metres, rounded up.
///
/// # Panics
/// If `exit_m` is beyond the longest runway, which no configuration allows.
#[must_use]
pub fn slowing_ms(index: u16, exit_m: u32) -> Ms {
    assert!(
        exit_m <= MAX_RUNWAY_LENGTH_M,
        "slowing_ms: an exit {exit_m} m along a runway"
    );
    let kt = u64::from(aircraft(index).approach_speed_kt);
    let both = kt * METRES_PER_NM + JET_EXIT_SPEED_M_S * 3_600;
    let ms = (2 * u64::from(exit_m) * 3_600_000).div_ceil(both);
    assert!(
        ms <= MAX_SLOWING_MS,
        "slowing_ms: {ms} ms for type {index} over {exit_m} m"
    );
    ms
}

/// The longest [`slowing_ms`] can be: the whole of the longest runway, by a
/// type that crosses the threshold already as slow as the exit.
pub const MAX_SLOWING_MS: Ms = MAX_RUNWAY_LENGTH_M as u64 * 1_000 / JET_EXIT_SPEED_M_S;

/// See [`DEPARTURE_OCCUPANCY_MS`].
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn departure_occupancy_ms(class: WakeClass) -> Ms {
    let ms = DEPARTURE_OCCUPANCY_MS[class.index()];
    assert!(
        ms >= MIN_OCCUPANCY_MS,
        "departure_occupancy_ms: {ms} ms for {class:?} is below the minimum"
    );
    assert!(
        ms <= 55_000,
        "departure_occupancy_ms: {ms} ms for {class:?} is above the table"
    );
    ms
}

/// How long a runway stays closed for inspection after a mayday landing.
pub const DEFAULT_MAYDAY_INSPECTION_MS: Ms = 15 * 60_000;

/// How long an arrival can hold before it gives up and diverts.
pub const DEFAULT_MAX_ARRIVAL_HOLD_MS: Ms = 45 * 60_000;

/// How long a plane that goes around takes before it can land again. A
/// study of large European airports found medians of 11.5 to 16.5 minutes.
pub const GO_AROUND_MS: Ms = 12 * 60_000;

/// The longest a runway may be closed for at once. A choice: every closure
/// has a reopening time.
pub const MAX_CLOSURE_MS: Ms = 24 * 3_600_000;

/// Length of the common final approach path, in nautical miles: where a 3
/// degree glide path meets 2 000 ft.
pub const DEFAULT_FINAL_APPROACH_NM: u32 = 6;

/// Crosswind limit used for a runway unless it sets its own, in knots.
pub const DEFAULT_CROSSWIND_LIMIT_KT: u16 = 25;
/// Farthest a runway's centre may be from the airport's origin, in metres.
pub const MAX_POSITION_M: i32 = 20_000;
/// Longest runway a configuration may have, in metres. The longest in
/// civil use is about 5 500 m.
pub const MAX_RUNWAY_LENGTH_M: u32 = 6_000;
/// Farthest any point an aircraft taxis to or from may be from the origin
/// along either axis, in metres: a threshold of the longest runway at the
/// edge of the airport.
pub const MAX_REACH_M: u64 = MAX_POSITION_M.unsigned_abs() as u64 + MAX_RUNWAY_LENGTH_M as u64 / 2;
/// A runway keeps its end until the tailwind there, gusts included, is
/// above this many knots, then turns round.
pub const END_CHANGE_TAILWIND_KT: i64 = 5;
/// When a runway turns round, an approach to the old end carries on only if
/// its tailwind, gusts included, is at most this many knots.
pub const MAX_APPROACH_TAILWIND_KT: i64 = 10;
/// Two runways whose headings differ by no more than this many degrees
/// (ignoring which way round each is) count as near parallel.
pub const NEAR_PARALLEL_DEG: u16 = 15;
/// Near-parallel runways closer together than this, centreline to
/// centreline in metres, are close parallels: their departures and their
/// approaches are separated as if on one runway.
pub const CLOSE_PARALLEL_M: u64 = 760;
/// Near-parallel runways closer than this, but not close, are medium
/// parallels: only their approaches are separated. 760 to 1 034 m.
pub const MEDIUM_PARALLEL_M: u64 = 1_035;
/// How far a landing on a close parallel must be from the threshold when a
/// take-off starts on the other runway, in nautical miles.
pub const TAKE_OFF_AHEAD_OF_LANDING_NM: u32 = 2;

/// Taxi speed on the ground, in knots.
pub const TAXI_KT: u64 = 15;
/// Metres in a nautical mile.
pub const METRES_PER_NM: u64 = 1_852;
/// Time from pushback to the start of the taxi: engines started, checks
/// done.
pub const START_UP_MS: Ms = 4 * 60_000;
/// What each departure already given a runway, and not yet gone, adds to
/// that runway's cost when the next departure chooses one.
pub const RUNWAY_QUEUE_PENALTY_MS: Ms = 60_000;
/// Most terminals one airport may have.
pub const MAX_TERMINALS: usize = 8;
/// Most gates one terminal may have.
pub const MAX_GATES: u16 = 200;
/// How long a plane stays at its gate unless the airport sets otherwise.
pub const DEFAULT_TURNAROUND_MS: Ms = 60 * 60_000;
/// Shortest turnaround an airport may set.
pub const MIN_TURNAROUND_MS: Ms = 60_000;
/// Longest turnaround an airport may set.
pub const MAX_TURNAROUND_MS: Ms = 24 * 3_600_000;

/// Latest simulated time an airport accepts: about 100 years. Every time the
/// rules add to stays far enough below `u64::MAX` that no sum can overflow.
pub const MAX_TIME_MS: Ms = 100 * 365 * 24 * 3_600_000;

/// How far ahead a flight may ask for a slot: 120 hours, the earliest a
/// flight plan can be filed before departure (ICAO Doc 4444, EUROCONTROL
/// IFPS).
pub const MAX_FILING_AHEAD_MS: Ms = 120 * 3_600_000;

/// Upper bounds on the configurable times and distances, so a configuration
/// file cannot push the arithmetic past `u64` (see [`MAX_TIME_MS`]).
pub const MAX_EXIT_EXTRA_MS: Ms = 10 * 60_000;
/// See [`MAX_EXIT_EXTRA_MS`].
pub const MAX_MAYDAY_INSPECTION_MS: Ms = 24 * 3_600_000;
/// The longest a mayday landing may be allowed to stand on its runway. See
/// [`MAX_EXIT_EXTRA_MS`].
pub const MAX_MAYDAY_STOP_MS: Ms = 3_600_000;
/// See [`MAX_EXIT_EXTRA_MS`].
pub const MAX_ARRIVAL_HOLD_MS: Ms = 24 * 3_600_000;
/// See [`MAX_EXIT_EXTRA_MS`].
pub const MAX_FINAL_APPROACH_NM: u32 = 50;
/// The most any taxi may be longer than the straight measure, in metres.
/// See [`MAX_EXIT_EXTRA_MS`].
pub const MAX_DETOUR_M: u32 = 20_000;
/// The longest single taxi, in metres: no two points are more than
/// `4 * MAX_REACH_M` apart by `x` plus `y`, and [`MAX_DETOUR_M`] comes on
/// top. A table of taxi distances may hold nothing longer.
pub const MAX_TAXI_M: u64 = 4 * MAX_REACH_M + MAX_DETOUR_M as u64;
/// The time [`MAX_TAXI_M`] takes at [`TAXI_KT`]. See [`MAX_EXIT_EXTRA_MS`].
pub const MAX_TAXI_MS: Ms = (MAX_TAXI_M * 3_600_000).div_ceil(TAXI_KT * METRES_PER_NM);

/// The short performance table kept for each aircraft type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AircraftType {
    /// ICAO type designator, e.g. `A320`.
    pub icao: &'static str,
    /// Wake turbulence class, which sets the separation behind it.
    pub wake: WakeClass,
    /// Final approach speed in knots.
    pub approach_speed_kt: u32,
    /// Runway length the type needs, in metres.
    pub runway_m: u32,
    /// Runway length it needs to land, in metres, at an airport that tells
    /// landings from take-offs: a round figure for a normal landing weight
    /// with a safety margin. **Check.**
    pub landing_m: u32,
    /// Whether it is a jet, which rolls on to a runway's jet exit.
    pub jet: bool,
}

/// A jet, with its designator, wake class, approach speed in knots and the
/// runway it needs in metres, to take off and to land.
const fn jet(
    icao: &'static str,
    wake: WakeClass,
    kt: u32,
    (runway_m, landing_m): (u32, u32),
) -> AircraftType {
    let ty = prop(icao, wake, kt, (runway_m, landing_m));
    AircraftType { jet: true, ..ty }
}

/// The same for a propeller plane.
const fn prop(
    icao: &'static str,
    wake: WakeClass,
    kt: u32,
    (runway_m, landing_m): (u32, u32),
) -> AircraftType {
    assert!(kt > 0, "prop: approach speed of zero");
    assert!(
        landing_m > 0 && landing_m <= runway_m,
        "prop: a landing needs no runway, or more than a take-off"
    );
    assert!(!icao.is_empty(), "prop: empty ICAO designator");
    AircraftType {
        icao,
        wake,
        approach_speed_kt: kt,
        runway_m,
        landing_m,
        jet: false,
    }
}

/// Every aircraft type the simulator knows. Saved state refers to a type by
/// its position here, so append new types at the end.
pub const AIRCRAFT_TYPES: [AircraftType; 14] = [
    prop("C172", WakeClass::Light, 65, (500, 400)),
    prop("PC12", WakeClass::Light, 85, (800, 700)),
    prop("AT76", WakeClass::Medium, 113, (1_350, 1_050)),
    prop("DH8D", WakeClass::Medium, 122, (1_400, 1_290)),
    jet("E190", WakeClass::Medium, 124, (1_700, 1_290)),
    jet("A320", WakeClass::Medium, 137, (2_000, 1_500)),
    jet("B738", WakeClass::Medium, 144, (2_300, 1_650)),
    jet("A321", WakeClass::Medium, 141, (2_300, 1_600)),
    jet("B763", WakeClass::Heavy, 140, (2_500, 1_650)),
    jet("A333", WakeClass::Heavy, 137, (2_500, 1_750)),
    jet("B788", WakeClass::Heavy, 140, (2_600, 1_600)),
    jet("A359", WakeClass::Heavy, 140, (2_600, 1_950)),
    jet("B77W", WakeClass::Heavy, 149, (3_000, 1_850)),
    jet("A388", WakeClass::Super, 138, (3_000, 2_100)),
];

/// Position of a type in [`AIRCRAFT_TYPES`], by ICAO designator.
///
/// # Panics
/// Never, unless a check on its own result fails, which would be a bug here.
#[must_use]
pub fn aircraft_index(icao: &str) -> Option<u16> {
    let index = AIRCRAFT_TYPES
        .iter()
        .position(|t| t.icao == icao)
        .and_then(|i| u16::try_from(i).ok());
    assert!(
        index.is_none() || !icao.is_empty(),
        "aircraft_index: empty designator found"
    );
    index
}

/// The type at a position previously returned by [`aircraft_index`].
///
/// # Panics
/// If `index` is not a position in [`AIRCRAFT_TYPES`] (D7).
#[must_use]
pub fn aircraft(index: u16) -> &'static AircraftType {
    let ty = AIRCRAFT_TYPES.get(usize::from(index)).unwrap_or_else(|| {
        panic!(
            "aircraft index {index} is outside the table of {}",
            AIRCRAFT_TYPES.len()
        )
    });
    assert!(
        ty.approach_speed_kt > 0 && ty.runway_m >= ty.landing_m && ty.landing_m > 0,
        "D1: {} has a zero speed or runway length",
        ty.icao
    );
    assert!(
        !ty.icao.is_empty(),
        "aircraft: the type at position {index} has no designator"
    );
    ty
}

/// `sin(d degrees) * 10 000`, rounded, for d in 0..=90. A fixed table because
/// the platform's sine may differ between machines (design section 4).
pub const SIN_E4: [u32; 91] = [
    0, 175, 349, 523, 698, 872, 1045, 1219, 1392, 1564, //
    1736, 1908, 2079, 2250, 2419, 2588, 2756, 2924, 3090, 3256, //
    3420, 3584, 3746, 3907, 4067, 4226, 4384, 4540, 4695, 4848, //
    5000, 5150, 5299, 5446, 5592, 5736, 5878, 6018, 6157, 6293, //
    6428, 6561, 6691, 6820, 6947, 7071, 7193, 7314, 7431, 7547, //
    7660, 7771, 7880, 7986, 8090, 8192, 8290, 8387, 8480, 8572, //
    8660, 8746, 8829, 8910, 8988, 9063, 9135, 9205, 9272, 9336, //
    9397, 9455, 9511, 9563, 9613, 9659, 9703, 9744, 9781, 9816, //
    9848, 9877, 9903, 9925, 9945, 9962, 9976, 9986, 9994, 9998, //
    10000,
];

// Facts about the tables above that the rules rely on. Checked when the
// crate is built, so a bad edit to a table fails the build, not a run.
const _: () = {
    // D1, D2: `approach_gap_ms` divides by the approach speed; every type
    // needs some runway; and a position fits the `u16` saved state uses.
    assert!(AIRCRAFT_TYPES.len() <= u16::MAX as usize);
    let mut i = 0;
    while i < AIRCRAFT_TYPES.len() {
        assert!(AIRCRAFT_TYPES[i].approach_speed_kt > 0);
        assert!(AIRCRAFT_TYPES[i].runway_m > 0);
        assert!(AIRCRAFT_TYPES[i].landing_m > 0);
        i += 1;
    }

    // D3: no gap on one runway is zero (A22).
    let mut smallest = Ms::MAX;
    let mut found = false;
    let mut c = 0;
    while c < 4 {
        let (a, d) = (ARRIVAL_OCCUPANCY_MS[c], DEPARTURE_OCCUPANCY_MS[c]);
        smallest = if a < smallest { a } else { smallest };
        smallest = if d < smallest { d } else { smallest };
        found = found || a == MIN_OCCUPANCY_MS || d == MIN_OCCUPANCY_MS;
        c += 1;
    }
    assert!(found && smallest == MIN_OCCUPANCY_MS);

    // D4: the sine table runs from 0 to 1 and never falls.
    assert!(SIN_E4[0] == 0 && SIN_E4[90] == 10_000);
    let mut d = 1;
    while d < SIN_E4.len() {
        assert!(SIN_E4[d - 1] <= SIN_E4[d]);
        d += 1;
    }

    // D5: a heavier follower never needs more room than a lighter one
    // behind the same leader.
    let mut leader = 0;
    while leader < 4 {
        let mut follower = 1;
        while follower < 4 {
            assert!(WAKE_APPROACH_NM[leader][follower] <= WAKE_APPROACH_NM[leader][follower - 1]);
            assert!(RECAT_APPROACH_NM[leader][follower] <= RECAT_APPROACH_NM[leader][follower - 1]);
            assert!(WAKE_DEPARTURE_MS[leader][follower] <= WAKE_DEPARTURE_MS[leader][follower - 1]);
            follower += 1;
        }
        leader += 1;
    }

    // D8: the defaults a scenario starts from lie inside the limits that
    // `validate` enforces.
    assert!(DEFAULT_MAYDAY_INSPECTION_MS <= MAX_MAYDAY_INSPECTION_MS);
    assert!(DEFAULT_MAX_ARRIVAL_HOLD_MS <= MAX_ARRIVAL_HOLD_MS);
    assert!(DEFAULT_FINAL_APPROACH_NM <= MAX_FINAL_APPROACH_NM);
    assert!(
        MIN_TURNAROUND_MS <= DEFAULT_TURNAROUND_MS && DEFAULT_TURNAROUND_MS <= MAX_TURNAROUND_MS
    );
    assert!(MIN_OCCUPANCY_MS <= MIN_DEPARTURE_INTERVAL_MS);
    assert!(CLOSE_PARALLEL_M < MEDIUM_PARALLEL_M);

    // The time cap leaves room for every sum the rules make on top of it.
    assert!(
        MAX_TIME_MS
            < Ms::MAX / 4
                - MAX_FILING_AHEAD_MS
                - MAX_ARRIVAL_HOLD_MS
                - MAX_MAYDAY_INSPECTION_MS
                - MAX_MAYDAY_STOP_MS
                - MAX_EXIT_EXTRA_MS
                - MAX_SLOWING_MS
                - MAX_CLOSURE_MS
                - GO_AROUND_MS
                - START_UP_MS
                - MAX_TURNAROUND_MS
                - MAX_TAXI_MS
    );
};

#[cfg(test)]
mod tests {
    use super::WakeClass::{Heavy, Light, Medium, Super};
    use super::*;

    #[test]
    fn slowing_to_the_jet_exit_takes_the_mean_of_both_speeds() {
        // An A320 at 137 kt covers 253 724 m an hour, and 15 m/s is 54 000:
        // 2 x 2 925 m x 3 600 000 / 307 724 = 68 437.9 ms.
        let a320 = aircraft_index("A320").unwrap();
        assert_eq!(slowing_ms(a320, 2_925), 68_438);
        assert_eq!(slowing_ms(a320, 0), 0);
        let props: Vec<&str> = AIRCRAFT_TYPES
            .iter()
            .filter(|t| !t.jet)
            .map(|t| t.icao)
            .collect();
        assert_eq!(props, ["C172", "PC12", "AT76", "DH8D"]);
    }

    #[test]
    fn approach_separation_matches_doc_4444() {
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Heavy, Light, MIN_RADAR_SEPARATION_NM),
            6
        );
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Heavy, Medium, MIN_RADAR_SEPARATION_NM),
            5
        );
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Heavy, Heavy, MIN_RADAR_SEPARATION_NM),
            4
        );
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Medium, Light, MIN_RADAR_SEPARATION_NM),
            5
        );
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Super, Heavy, MIN_RADAR_SEPARATION_NM),
            6
        );
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Super, Medium, MIN_RADAR_SEPARATION_NM),
            7
        );
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Super, Light, MIN_RADAR_SEPARATION_NM),
            8
        );
    }

    #[test]
    fn low_visibility_raises_only_the_smaller_minimums() {
        let low = LOW_VISIBILITY_SEPARATION_NM;
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Medium, Medium, low),
            6
        );
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Heavy, Heavy, low),
            6
        );
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Heavy, Light, low),
            6
        );
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Super, Medium, low),
            7
        );
        assert_eq!(
            approach_separation_nm(WakeScheme::Doc4444, Super, Light, low),
            8
        );
    }

    #[test]
    fn radar_minimum_applies_where_wake_does_not() {
        for (leader, follower) in [
            (Light, Light),
            (Light, Heavy),
            (Medium, Medium),
            (Medium, Heavy),
            (Heavy, Super),
            (Super, Super),
        ] {
            assert_eq!(
                approach_separation_nm(
                    WakeScheme::Doc4444,
                    leader,
                    follower,
                    MIN_RADAR_SEPARATION_NM
                ),
                3
            );
        }
    }

    #[test]
    fn departure_separation_matches_doc_4444() {
        assert_eq!(departure_separation_ms(Heavy, Medium), 120_000);
        assert_eq!(departure_separation_ms(Heavy, Light), 120_000);
        assert_eq!(departure_separation_ms(Medium, Light), 120_000);
        assert_eq!(departure_separation_ms(Super, Medium), 180_000);
        assert_eq!(departure_separation_ms(Super, Heavy), 120_000);
        assert_eq!(departure_separation_ms(Medium, Medium), 60_000);
        assert_eq!(departure_separation_ms(Heavy, Heavy), 60_000);
    }

    #[test]
    fn aircraft_table_is_consistent() {
        for (i, t) in AIRCRAFT_TYPES.iter().enumerate() {
            assert_eq!(aircraft_index(t.icao), u16::try_from(i).ok());
            assert!(t.approach_speed_kt > 0);
        }
        assert_eq!(aircraft_index("ZZZZ"), None);
        assert_eq!(aircraft(aircraft_index("A388").unwrap()).wake, Super);
    }

    const CLASSES: [WakeClass; 4] = [Light, Medium, Heavy, Super];

    #[test]
    fn every_pair_in_the_approach_table() {
        // Doc 4444 with the 3 nm radar minimum applied, [leader][follower].
        let expected = [
            [3, 3, 3, 3], // behind a Light
            [5, 3, 3, 3], // behind a Medium
            [6, 5, 4, 3], // behind a Heavy
            [8, 7, 6, 3], // behind a Super
        ];
        for (l, leader) in CLASSES.iter().enumerate() {
            for (f, follower) in CLASSES.iter().enumerate() {
                assert_eq!(
                    approach_separation_nm(
                        WakeScheme::Doc4444,
                        *leader,
                        *follower,
                        MIN_RADAR_SEPARATION_NM
                    ),
                    expected[l][f],
                    "{follower:?} behind {leader:?}"
                );
            }
        }
    }

    #[test]
    fn every_pair_in_the_departure_table() {
        let expected = [
            [60_000, 60_000, 60_000, 60_000],    // behind a Light
            [120_000, 60_000, 60_000, 60_000],   // behind a Medium
            [120_000, 120_000, 60_000, 60_000],  // behind a Heavy
            [180_000, 180_000, 120_000, 60_000], // behind a Super
        ];
        for (l, leader) in CLASSES.iter().enumerate() {
            for (f, follower) in CLASSES.iter().enumerate() {
                assert_eq!(
                    departure_separation_ms(*leader, *follower),
                    expected[l][f],
                    "{follower:?} behind {leader:?}"
                );
            }
        }
    }

    #[test]
    fn occupancy_by_class() {
        let arrival: Vec<Ms> = CLASSES.iter().map(|c| arrival_occupancy_ms(*c)).collect();
        let departure: Vec<Ms> = CLASSES.iter().map(|c| departure_occupancy_ms(*c)).collect();
        assert_eq!(arrival, [40_000, 50_000, 55_000, 60_000]);
        assert_eq!(departure, [30_000, 40_000, 50_000, 55_000]);
    }

    #[test]
    fn the_sine_table_is_right() {
        assert_eq!(SIN_E4[30], 5_000);
        assert_eq!(SIN_E4[45], 7_071);
        assert_eq!(SIN_E4[60], 8_660);
        assert!(SIN_E4.windows(2).all(|w| w[0] <= w[1]));
        // sin² + cos² = 1, to within the rounding of two four-digit values
        // (the largest error in the table is 11 286). Catches a mistyped
        // entry.
        for d in 0..=90 {
            let a = u64::from(SIN_E4[d]);
            let b = u64::from(SIN_E4[90 - d]);
            let sum = a * a + b * b;
            assert!(sum.abs_diff(100_000_000) <= 15_000, "{d} degrees: {sum}");
        }
    }

    #[test]
    #[should_panic(expected = "outside the table")]
    fn an_unknown_aircraft_index_panics() {
        let _ = aircraft(14);
    }

    #[test]
    fn aircraft_codes_are_unique_and_the_default_mix_knows_them_all() {
        let codes: std::collections::BTreeSet<&str> =
            AIRCRAFT_TYPES.iter().map(|t| t.icao).collect();
        assert_eq!(codes.len(), AIRCRAFT_TYPES.len());
        let mix = crate::traffic::default_mix();
        for (icao, _) in &mix {
            assert!(aircraft_index(icao).is_some(), "{icao} is not in the table");
        }
        assert_eq!(mix.iter().map(|(_, w)| w).sum::<u32>(), 100);
    }
}
