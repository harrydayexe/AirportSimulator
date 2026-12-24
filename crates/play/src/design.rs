//! An airport the user designs: a terminal chosen from a few, and up to
//! four parallel runways drawn round it. Everything else is worked out
//! here. A [`Design`] is always a whole airport that can be played: every
//! way of making or changing one either gives another or says why not.

use std::fmt::Write as _;

use airport::AirportConfig;
use airport::data::{MEDIUM_PARALLEL_M, aircraft, aircraft_index};
use serde::{Deserialize, Serialize};

use crate::airports::{
    AirportData, At, Operations, Pier, Plan, Sides, Strip, hall, pier, row, strip,
};
use crate::demand::{Demand, TrafficLevel};
use crate::geom::{DM_PER_M, Point};
use crate::looks::look_of;
use crate::preset::{real_config, set_mayday_stops};
use crate::scene::Scene;

/// The most runways a design may have.
pub const MAX_RUNWAYS: usize = 4;
/// The most runways on one side of the terminal.
const MAX_ON_A_SIDE: usize = 2;
/// The least distance between two runways: enough that neither affects the
/// other, on the grid runways are drawn on.
pub const LEAST_APART_M: i32 = 1_040;
/// The shortest and longest a runway may be.
pub const LENGTHS_M: (i32, i32) = (1_500, 4_000);
/// How far along from the terminal the middle of a runway may be.
const MOST_ALONG_M: i32 = 1_500;
/// How far out from the terminal a runway may be.
pub const MOST_OUT_M: i32 = 2_500;
/// Runways lie on a grid this fine along their own length and across it.
const ALONG_STEP_M: i32 = 50;
const OUT_STEP_M: i32 = 10;
/// Runways are a multiple of this long.
const LENGTH_STEP_M: i32 = 100;

const _: () = assert!(LEAST_APART_M.unsigned_abs() as u64 >= MEDIUM_PARALLEL_M);

/// How far a runway is from the taxiway beside it.
const TO_TAXIWAY_M: i32 = 187;
/// The least distance between the taxiways of a runway and of the terminal.
const TAXIWAYS_APART_M: i32 = 90;
/// The gap between piers, with a taxi lane down the middle.
const PIERS_APART_M: i32 = 320;
/// The gap between stands along a pier, and from its end to the first.
const STAND_GAP_M: i32 = 75;
const FIRST_STAND_M: i32 = 45;
/// How far the terminal's taxiways are from the ends of its piers.
const PIER_CLEAR_M: i32 = 82;
/// How far past a runway's end the way round it passes.
const ROUND_END_M: i32 = 300;
/// How much of the taxiway at each end of a runway is left to the queue
/// there, before the first way off it: with the way on to the runway, room for
/// eight planes.
const QUEUE_M: i32 = 500;
/// How far a jet's exit runs along the runway before it meets the taxiway.
const EXIT_RUN_M: i32 = 140;
/// Spots in each of the two rows where planes wait for a gate.
const PARKED: i32 = 8;
/// How far the first of them is from the last taxi lane, and the last from
/// the lane beyond it.
const PARKING_CLEAR_M: (i32, i32) = (110, 60);
/// How far the rows are from the taxiway behind them.
const PARKING_BACK_M: i32 = 95;
const RUNWAY_WIDTH_M: u16 = 45;

/// A terminal to build an airport round: a size, in one of two shapes.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum TerminalPlan {
    /// 20 gates on one long pier.
    SmallLong,
    /// 20 gates on two short piers.
    SmallWide,
    /// 48 gates on two long piers.
    MediumLong,
    /// 48 gates on three shorter piers.
    #[default]
    MediumWide,
    /// 80 gates on four long piers.
    LargeLong,
    /// 80 gates on five shorter piers.
    LargeWide,
}

impl TerminalPlan {
    /// Every plan, in the order of the browser's enum.
    pub const ALL: [Self; 6] = [
        Self::SmallLong,
        Self::SmallWide,
        Self::MediumLong,
        Self::MediumWide,
        Self::LargeLong,
        Self::LargeWide,
    ];

    /// How many piers it has, and stands on each side of one.
    fn piers(self) -> (i32, i32) {
        match self {
            Self::SmallLong => (1, 10),
            Self::SmallWide => (2, 5),
            Self::MediumLong => (2, 12),
            Self::MediumWide => (3, 8),
            Self::LargeLong => (4, 10),
            Self::LargeWide => (5, 8),
        }
    }

    /// Its name in an address.
    fn code(self) -> &'static str {
        match self {
            Self::SmallLong => "small-long",
            Self::SmallWide => "small-wide",
            Self::MediumLong => "medium-long",
            Self::MediumWide => "medium-wide",
            Self::LargeLong => "large-long",
            Self::LargeWide => "large-wide",
        }
    }

    /// How many gates it has.
    ///
    /// # Panics
    /// Never, unless a check on its own result fails, which would be a bug here.
    #[must_use]
    pub fn gates(self) -> u16 {
        let (piers, side) = self.piers();
        let gates = u16::try_from(2 * piers * side).expect("few gates");
        assert!(gates > 0, "gates: {self:?} has none");
        gates
    }

    /// How an airport with this terminal is run, but for its runways.
    fn operations(self) -> &'static Operations {
        match self {
            Self::SmallLong | Self::SmallWide => &SMALL,
            Self::MediumLong | Self::MediumWide => &MEDIUM,
            Self::LargeLong | Self::LargeWide => &LARGE,
        }
    }

    fn pier_length_m(self) -> i32 {
        2 * FIRST_STAND_M + STAND_GAP_M * (self.piers().1 - 1)
    }

    /// How far out its own taxiways run.
    fn taxiway_m(self) -> i32 {
        self.pier_length_m() / 2 + PIER_CLEAR_M
    }

    /// The nearest a runway may be to its middle.
    fn nearest_runway_m(self) -> i32 {
        let least = self.taxiway_m() + TO_TAXIWAY_M + TAXIWAYS_APART_M;
        let nearest = (least + OUT_STEP_M - 1) / OUT_STEP_M * OUT_STEP_M;
        assert!(
            nearest + LEAST_APART_M <= MOST_OUT_M,
            "nearest_runway_m: {self:?} leaves no room for a second runway"
        );
        nearest
    }
}

/// A runway of a design, on a grid whose middle is the terminal's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct DesignRunway {
    /// How far east of the terminal its middle is, in metres.
    pub along_m: i32,
    /// How far north of the terminal it is, in metres.
    pub out_m: i32,
    /// Its length in metres.
    pub length_m: i32,
}

impl DesignRunway {
    /// Whether it lies on the grid and inside the limits that don't depend
    /// on anything else.
    fn is_drawable(self) -> bool {
        self.along_m % ALONG_STEP_M == 0
            && self.out_m % OUT_STEP_M == 0
            && self.length_m % LENGTH_STEP_M == 0
            && self.along_m.abs() <= MOST_ALONG_M
            && self.out_m.abs() <= MOST_OUT_M
            && (LENGTHS_M.0..=LENGTHS_M.1).contains(&self.length_m)
    }

    /// Its western and eastern ends.
    fn ends_m(self) -> (i32, i32) {
        let half = self.length_m / 2;
        (self.along_m - half, self.along_m + half)
    }
}

/// `value` to the nearest multiple of `step`, kept from `low` to `high`,
/// which are multiples of it.
fn snapped(value: i32, step: i32, (low, high): (i32, i32)) -> i32 {
    assert!(
        low <= high && low % step == 0 && high % step == 0,
        "snapped: from {low} to {high} by {step}"
    );
    let nearest = (value.clamp(low, high) + step / 2).div_euclid(step) * step;
    nearest.clamp(low, high)
}

/// Whole metres of `dm`, however far off the page it is.
fn metres(dm: i64) -> i32 {
    let far = i64::from(4 * MOST_OUT_M);
    let metres = dm.div_euclid(DM_PER_M).clamp(-far, far);
    i32::try_from(metres).expect("a few kilometres")
}

/// Why a runway can't be added or put where it was asked for.
const FULL: &str = "An airport here can have four runways at most";
const NO_ROOM: &str = "There is no room for another runway";
const LAST: &str = "An airport needs a runway";
const BAD_ADDRESS: &str = "That address isn't of an airport anyone could draw here";

/// An airport the user designed. Its runways run east and west, and are
/// kept from north to south, so that one airport is always one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Design {
    terminal: TerminalPlan,
    runways: [Option<DesignRunway>; MAX_RUNWAYS],
}

impl Default for Design {
    /// The airport the drawing page opens on: a medium terminal and one
    /// runway of 3 000 m.
    fn default() -> Self {
        let terminal = TerminalPlan::default();
        let runway = DesignRunway {
            along_m: 0,
            out_m: terminal.nearest_runway_m(),
            length_m: 3_000,
        };
        Self::of(terminal, &[runway]).expect("one runway fits any terminal")
    }
}

impl Design {
    /// The airport with exactly these runways, in any order, or `None` if
    /// they can't be drawn round `terminal`.
    ///
    /// # Panics
    /// Never, unless a check on its own result fails, which would be a bug here.
    #[must_use]
    pub fn of(terminal: TerminalPlan, runways: &[DesignRunway]) -> Option<Self> {
        let mut ordered = runways.to_vec();
        ordered.sort_unstable_by_key(|r| -r.out_m);
        let fits = (1..=MAX_RUNWAYS).contains(&ordered.len())
            && ordered.iter().all(|r| r.is_drawable())
            && ordered.iter().enumerate().all(|(i, r)| {
                let mut others = ordered.clone();
                others.remove(i);
                is_free(terminal, &others, r.out_m)
            });
        if !fits {
            return None;
        }
        let mut slots = [None; MAX_RUNWAYS];
        for (slot, runway) in slots.iter_mut().zip(ordered) {
            *slot = Some(runway);
        }
        let design = Self {
            terminal,
            runways: slots,
        };
        assert_eq!(design.runways().count(), runways.len(), "of: a runway lost");
        Some(design)
    }

    /// Its terminal.
    #[must_use]
    pub fn terminal(&self) -> TerminalPlan {
        self.terminal
    }

    /// Its runways, from north to south.
    pub fn runways(&self) -> impl Iterator<Item = DesignRunway> + '_ {
        self.runways.iter().flatten().copied()
    }

    /// Its runways but for number `i`, and that one.
    fn split(&self, i: usize) -> (Vec<DesignRunway>, DesignRunway) {
        let mut others: Vec<DesignRunway> = self.runways().collect();
        assert!(i < others.len(), "design: no runway {i}");
        let runway = others.remove(i);
        (others, runway)
    }

    /// The same airport with a runway drawn from `from` to `to`, in
    /// decimetres: along the line of `from`, moved to the nearest place
    /// where it may be.
    ///
    /// # Errors
    /// If there is no room for it.
    pub fn drawn(&self, from: Point, to: Point) -> Result<Self, &'static str> {
        let others: Vec<DesignRunway> = self.runways().collect();
        if others.len() == MAX_RUNWAYS {
            return Err(FULL);
        }
        let (a, b) = (metres(from.0), metres(to.0));
        self.placed(
            others,
            i32::midpoint(a, b),
            metres(from.1),
            a.abs_diff(b).cast_signed(),
        )
    }

    /// The same airport with the middle of runway `i` moved to `to`, or as
    /// near as it may be.
    ///
    /// # Errors
    /// If there is no room for it.
    ///
    /// # Panics
    /// If it has no runway `i`.
    pub fn moved(&self, i: usize, to: Point) -> Result<Self, &'static str> {
        let (others, runway) = self.split(i);
        self.placed(others, metres(to.0), metres(to.1), runway.length_m)
    }

    /// The same airport with one end of runway `i`, the eastern one or the
    /// western, moved to `to`, or as near as it may be with the other end
    /// where it is.
    ///
    /// # Errors
    /// Never today: a runway may always be some other length where it is.
    ///
    /// # Panics
    /// If it has no runway `i`.
    pub fn stretched(&self, i: usize, eastern: bool, to: Point) -> Result<Self, &'static str> {
        let (others, runway) = self.split(i);
        let (west, east) = runway.ends_m();
        let x = metres(to.0);
        let (fixed, length) = if eastern {
            (west, x - west)
        } else {
            (east, east - x)
        };
        let to_limit = 2 * (MOST_ALONG_M - if eastern { west } else { -east });
        assert!(to_limit >= runway.length_m, "stretched: {runway:?}");
        let limits = (LENGTHS_M.0, LENGTHS_M.1.min(to_limit));
        let length = snapped(length, LENGTH_STEP_M, limits);
        let half = if eastern { length / 2 } else { -length / 2 };
        self.placed(others, fixed + half, runway.out_m, length)
    }

    /// The same airport without runway `i`.
    ///
    /// # Errors
    /// If it is the only one.
    ///
    /// # Panics
    /// If it has no runway `i`.
    pub fn without(&self, i: usize) -> Result<Self, &'static str> {
        let (others, _) = self.split(i);
        Self::of(self.terminal, &others).ok_or(LAST)
    }

    /// The same runways round another terminal, moved out where it needs
    /// more room.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn with_terminal(&self, terminal: TerminalPlan) -> Self {
        let mut inner_first: Vec<DesignRunway> = self.runways().collect();
        inner_first.sort_by_key(|r| r.out_m.abs());
        let mut placed: Vec<DesignRunway> = Vec::new();
        for runway in inner_first {
            let out_m = nearest_free(terminal, &placed, runway.out_m);
            let out_m = out_m.expect("every terminal has room for two runways a side");
            placed.push(DesignRunway { out_m, ..runway });
        }
        Self::of(terminal, &placed).expect("each runway was put where it may be")
    }

    /// This airport with `others` and a runway near the place and length
    /// given.
    fn placed(
        &self,
        others: Vec<DesignRunway>,
        along_m: i32,
        out_m: i32,
        length_m: i32,
    ) -> Result<Self, &'static str> {
        let runway = DesignRunway {
            along_m: snapped(along_m, ALONG_STEP_M, (-MOST_ALONG_M, MOST_ALONG_M)),
            out_m: nearest_free(self.terminal, &others, out_m).ok_or(NO_ROOM)?,
            length_m: snapped(length_m, LENGTH_STEP_M, LENGTHS_M),
        };
        let mut runways = others;
        runways.push(runway);
        let placed = Self::of(self.terminal, &runways);
        assert!(placed.is_some(), "placed: {runway:?} is not free");
        placed.ok_or(NO_ROOM)
    }

    /// Where no runway may go, as bands from south to north in decimetres:
    /// for a new one or, given `moving`, for that one.
    ///
    /// # Panics
    /// If it has no runway `moving`.
    #[must_use]
    pub fn taken(&self, moving: Option<usize>) -> Vec<(i64, i64)> {
        let others = moving.map_or_else(|| self.runways().collect(), |i| self.split(i).0);
        let mut bands: Vec<(i64, i64)> = Vec::new();
        let edge = |out_m: i32| i64::from(out_m) * DM_PER_M;
        for out_m in outs() {
            if is_free(self.terminal, &others, out_m) {
                continue;
            }
            match bands.last_mut() {
                Some((_, north)) if *north == edge(out_m) => *north = edge(out_m + OUT_STEP_M),
                _ => bands.push((edge(out_m), edge(out_m + OUT_STEP_M))),
            }
        }
        for band in &mut bands {
            band.1 -= edge(OUT_STEP_M);
        }
        assert!(!bands.is_empty(), "taken: the terminal takes no room");
        bands
    }

    /// The airport as the end of an address, such as
    /// `medium-wide/0.670.3000`: each runway's place along, place out and
    /// length.
    ///
    /// # Panics
    /// Never, unless a check on its own result fails, which would be a bug here.
    #[must_use]
    pub fn code(&self) -> String {
        let mut code = self.terminal.code().to_owned();
        for r in self.runways() {
            let _ = write!(code, "/{}.{}.{}", r.along_m, r.out_m, r.length_m);
        }
        assert!(code.contains('/'), "code: {code} has no runways");
        code
    }

    /// The airport that `code` is the [`Design::code`] of.
    ///
    /// # Errors
    /// If it is of none.
    pub fn parse(code: &str) -> Result<Self, &'static str> {
        let mut parts = code.split('/');
        let terminal = parts.next().and_then(|name| {
            let mut plans = TerminalPlan::ALL.into_iter();
            plans.find(|plan| plan.code() == name)
        });
        let runway = |text: &str| {
            let mut numbers = text.split('.').map(|n| n.parse::<i32>().ok());
            let mut next = || numbers.next().flatten();
            let runway = DesignRunway {
                along_m: next()?,
                out_m: next()?,
                length_m: next()?,
            };
            (numbers.next().is_none() && runway.is_drawable()).then_some(runway)
        };
        let runways: Option<Vec<DesignRunway>> = parts.take(MAX_RUNWAYS + 1).map(runway).collect();
        terminal
            .zip(runways)
            .and_then(|(terminal, runways)| Self::of(terminal, &runways))
            .ok_or(BAD_ADDRESS)
    }

    /// What it comes to in words, such as "48 gates and 2 runways".
    #[must_use]
    pub fn words(&self) -> String {
        let runways = match self.runways().count() {
            1 => "1 runway".to_owned(),
            several => format!("{several} runways"),
        };
        format!("{} gates and {runways}", self.terminal.gates())
    }

    /// Which planes its longest runway is long enough for, in words.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn planes_words(&self) -> String {
        let usual = self.terminal.operations().types;
        let fits = self.types();
        assert!(!fits.is_empty(), "planes_words: nothing can land");
        if fits.len() == usual.len() {
            return "Long enough for every plane that comes here".to_owned();
        }
        let neediest = fits.iter().max_by_key(|(icao, _)| runway_needed(icao));
        let neediest = neediest.map_or("", |(icao, _)| look_of(icao).name);
        format!("Long enough only for planes up to the {neediest}")
    }

    /// The types that come here and their weights: the usual ones that its
    /// longest runway is long enough for.
    fn types(&self) -> Vec<(&'static str, u32)> {
        let longest = self.runways().map(|r| r.length_m.unsigned_abs()).max();
        let longest = longest.expect("a design has a runway");
        let usual = self.terminal.operations().types.iter().copied();
        usual
            .filter(|(icao, _)| runway_needed(icao) <= longest)
            .collect()
    }

    /// The traffic it is sent at `level`: as much as its terminal is meant
    /// for, whatever its runways can take.
    #[must_use]
    pub fn demand(&self, level: TrafficLevel) -> Demand {
        Demand::of_types(self.terminal.operations(), &self.types(), level)
    }

    /// The winds and surprises it has.
    #[must_use]
    pub fn operations(&self) -> &'static Operations {
        self.terminal.operations()
    }

    /// The airport's settings, but for its taxi table, and the scene of it.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn laid_out(&self) -> (AirportConfig, Scene) {
        let field = Drawing::of(self);
        field.with_data(|data| {
            let mut config = real_config(data, self.terminal.operations());
            set_mayday_stops(&mut config);
            let scene = Scene::direct(&config, self.terminal.gates()).into_real(data);
            assert_eq!(scene.runways.len(), data.runways.len(), "laid_out: runways");
            (config, scene)
        })
    }
}

/// Every place across the grid where a runway might be, from the south.
fn outs() -> impl Iterator<Item = i32> {
    (-MOST_OUT_M / OUT_STEP_M..=MOST_OUT_M / OUT_STEP_M).map(|step| step * OUT_STEP_M)
}

/// Whether a runway may be `out_m` from the middle of `terminal`, with
/// `others` where they are.
fn is_free(terminal: TerminalPlan, others: &[DesignRunway], out_m: i32) -> bool {
    let same_side = others.iter().filter(|r| r.out_m.signum() == out_m.signum());
    out_m.abs() >= terminal.nearest_runway_m()
        && out_m.abs() <= MOST_OUT_M
        && same_side.count() < MAX_ON_A_SIDE
        && others
            .iter()
            .all(|r| (r.out_m - out_m).abs() >= LEAST_APART_M)
}

/// The place nearest `out_m` where a runway may be.
fn nearest_free(terminal: TerminalPlan, others: &[DesignRunway], out_m: i32) -> Option<i32> {
    let free = outs().filter(|&out| is_free(terminal, others, out));
    free.min_by_key(|&out| ((out - out_m).abs(), -out))
}

/// The length of runway that planes of type `icao` need.
fn runway_needed(icao: &str) -> u32 {
    aircraft(aircraft_index(icao).expect("the tables name known types")).runway_m
}

/// What is worked out from a design, held while an airport is made from it.
struct Drawing {
    runways: Vec<Strip>,
    taxiways: Vec<Vec<At>>,
    piers: Vec<Pier>,
    /// How far west of the middle the first taxi lane is.
    half_m: i32,
    /// How far out the terminal's own taxiways are.
    taxiway_m: i32,
}

/// The names of the runways' ends, from north to south.
fn names(count: usize) -> &'static [(&'static str, &'static str)] {
    match count {
        1 => &[("09", "27")],
        2 => &[("09L", "27R"), ("09R", "27L")],
        3 => &[("09L", "27R"), ("09C", "27C"), ("09R", "27L")],
        _ => &[
            ("09L", "27R"),
            ("09R", "27L"),
            ("10L", "28R"),
            ("10R", "28L"),
        ],
    }
}

impl Drawing {
    fn of(design: &Design) -> Self {
        let terminal = design.terminal;
        let (piers, a_side) = terminal.piers();
        let count = design.runways().count();
        let mut drawing = Self {
            runways: design
                .runways()
                .zip(names(count))
                .map(|(r, &(low, high))| {
                    let length = r.length_m.unsigned_abs();
                    let centre = (r.along_m, r.out_m);
                    strip(low, high, 90, centre, length, (0, 0), RUNWAY_WIDTH_M)
                })
                .collect(),
            taxiways: Vec::new(),
            piers: Vec::new(),
            half_m: piers * PIERS_APART_M / 2,
            taxiway_m: terminal.taxiway_m(),
        };
        let length = terminal.pier_length_m();
        let stands = (a_side.into(), FIRST_STAND_M.into(), STAND_GAP_M.into());
        drawing.piers = (0..piers)
            .map(|k| {
                let along = PIERS_APART_M / 2 + k * PIERS_APART_M - drawing.half_m;
                let size = (length.into(), 30, 14);
                pier(
                    "Pier",
                    0,
                    (along, -length / 2),
                    0,
                    size,
                    Sides::Both,
                    stands,
                )
            })
            .collect();
        for along in drawing.lanes() {
            let out = drawing.taxiway_m;
            drawing.taxiways.push(vec![(along, -out), (along, out)]);
        }
        for north in [1, -1] {
            let mut outwards: Vec<DesignRunway> = design
                .runways()
                .filter(|r| r.out_m.signum() == north)
                .collect();
            outwards.sort_by_key(|r| r.out_m.abs());
            drawing.join(north, &outwards);
        }
        assert_eq!(drawing.runways.len(), count, "Drawing: a runway lost");
        drawing
    }

    /// How far east the last taxi lane is, beyond the parking.
    fn east_m(&self) -> i32 {
        self.parking_m() + STAND_GAP_M * (PARKED - 1) + PARKING_CLEAR_M.1
    }

    /// How far east the parking starts.
    fn parking_m(&self) -> i32 {
        self.half_m + PARKING_CLEAR_M.0
    }

    /// How far east each taxi lane between the terminal's taxiways is.
    fn lanes(&self) -> Vec<i32> {
        self.pier_lanes().chain([self.east_m()]).collect()
    }

    /// How far east the taxi lanes beside the piers are.
    fn pier_lanes(&self) -> impl Iterator<Item = i32> + use<> {
        let piers = i32::try_from(self.piers.len()).expect("few piers");
        let half = self.half_m;
        (0..=piers).map(move |k| k * PIERS_APART_M - half)
    }

    /// Where the taxiway beside `runway` is joined, from west to east: by the
    /// lanes beside the piers that leave room for a queue at both its ends,
    /// or at its middle if there are none.
    fn joins(&self, runway: DesignRunway) -> Vec<i32> {
        let (low, high) = runway.ends_m();
        let inside = low + QUEUE_M..=high - QUEUE_M;
        assert!(inside.contains(&runway.along_m), "joins: {runway:?}");
        let lanes: Vec<i32> = self.pier_lanes().filter(|x| inside.contains(x)).collect();
        if lanes.is_empty() {
            vec![runway.along_m]
        } else {
            lanes
        }
    }

    /// Joins the terminal to the runways on one side of it, `outwards` from
    /// the nearest: the first by its [`Drawing::joins`], and the second round
    /// both ends of the first, so that nothing crosses a runway. The way to
    /// the second is along the terminal's own taxiway, which the queue for
    /// the first reaches only when it is long.
    fn join(&mut self, north: i32, outwards: &[DesignRunway]) {
        let inner = north * self.taxiway_m;
        let mut reach = (-self.half_m, self.east_m());
        let mut round = None;
        for runway in outwards {
            let taxiway = runway.out_m - north * TO_TAXIWAY_M;
            let (low, high) = runway.ends_m();
            let joins = round.map_or_else(|| self.joins(*runway), |(west, east)| vec![west, east]);
            for &along in &joins {
                self.taxiways.push(vec![(along, inner), (along, taxiway)]);
                reach = (reach.0.min(along), reach.1.max(along));
            }
            let ends = (low.min(joins[0]), high.max(joins[joins.len() - 1]));
            self.taxiways
                .push(vec![(ends.0, taxiway), (ends.1, taxiway)]);
            self.taxiways.extend(exits(*runway, taxiway));
            round = Some((
                low.min(reach.0) - ROUND_END_M,
                high.max(reach.1) + ROUND_END_M,
            ));
        }
        assert!(reach.0 < reach.1, "join: {reach:?}");
        self.taxiways.push(vec![(reach.0, inner), (reach.1, inner)]);
    }

    /// Calls `make` with the airport as the tables of [`crate::airports`]
    /// give one.
    fn with_data<R>(&self, make: impl FnOnce(&AirportData<'_>) -> R) -> R {
        let taxiways: Vec<&[At]> = self.taxiways.iter().map(Vec::as_slice).collect();
        let west = -self.half_m - 150;
        let back = self.taxiway_m - PARKING_BACK_M;
        let (count, gap) = (PARKED.into(), STAND_GAP_M.into());
        let data = AirportData {
            code: CODE,
            grid_deg: 90,
            runways: &self.runways,
            taxiways: &taxiways,
            piers: &self.piers,
            ring: None,
            halls: &[hall((west, 0), 110, 300, 90, 24)],
            tower: ((west, 220), 70),
            parking: &[
                row((self.parking_m(), back), 90, count, 180, gap),
                row((self.parking_m(), -back), 90, count, 0, gap),
            ],
            terminals: &["Terminal"],
        };
        assert!(!data.piers.is_empty(), "with_data: no gates");
        make(&data)
    }
}

/// The ways off `runway` to `taxiway`: one at each end, one in the middle,
/// and one for jets a quarter of the way from each end.
fn exits(runway: DesignRunway, taxiway: i32) -> [Vec<At>; 5] {
    let (low, high) = runway.ends_m();
    let quarter = runway.length_m / 4;
    let middle = runway.along_m;
    [
        (low, low),
        (high, high),
        (middle, middle),
        (middle + quarter, middle + quarter + EXIT_RUN_M),
        (middle - quarter, middle - quarter - EXIT_RUN_M),
    ]
    .map(|(on, off)| vec![(on, runway.out_m), (off, taxiway)])
}

/// What stands for a designed airport's three-letter code.
const CODE: &str = "Custom";

const NO_PLANS: &[Plan] = &[];

/// Each hour's share of the arrivals, from 06:00.
const DAY: [u32; 24] = [
    6, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 7, 6, 4, 2, 0, 0, 0, 0, 1, 4,
];

const AIRLINES: &[(&str, u32)] = &[
    ("BAW", 1),
    ("DLH", 1),
    ("AFR", 1),
    ("KLM", 1),
    ("RYR", 1),
    ("EZY", 1),
    ("UAL", 1),
    ("DAL", 1),
    ("UAE", 1),
    ("SWR", 1),
];

const fn operations(
    arrivals_a_day: u32,
    turnaround_min: u64,
    types: &'static [(&'static str, u32)],
) -> Operations {
    Operations {
        code: CODE,
        name: "Your airport",
        place: "",
        note: "",
        plans: NO_PLANS,
        winds: &[(70, 250, 9), (30, 80, 8)],
        arrivals_a_day,
        profile: &DAY,
        types,
        airlines: AIRLINES,
        turnaround_min,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 1, 2, 2],
    }
}

/// An airport for a small city: about one runway's worth of short flights.
const SMALL: Operations = operations(
    200,
    45,
    &[
        ("A320", 30),
        ("B738", 26),
        ("E190", 18),
        ("A321", 8),
        ("AT76", 10),
        ("DH8D", 7),
        ("PC12", 1),
    ],
);

/// An airport for a big city, more than one runway can take on a bad day.
const MEDIUM: Operations = operations(
    450,
    55,
    &[
        ("A320", 32),
        ("B738", 26),
        ("A321", 12),
        ("E190", 9),
        ("AT76", 5),
        ("DH8D", 3),
        ("B788", 5),
        ("A359", 3),
        ("A333", 2),
        ("B77W", 3),
    ],
);

/// A hub that needs two runways every day and a third on a bad one.
const LARGE: Operations = operations(
    800,
    60,
    &[
        ("A320", 32),
        ("B738", 22),
        ("A321", 14),
        ("E190", 6),
        ("AT76", 2),
        ("B788", 6),
        ("A359", 6),
        ("B77W", 6),
        ("A333", 4),
        ("A388", 2),
    ],
);
