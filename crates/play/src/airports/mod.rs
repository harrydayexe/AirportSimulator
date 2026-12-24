//! The real airports, as data. Positions are whole metres on the airport's
//! own grid: how far along `grid_deg`, then how far to the left of it.

use serde::{Deserialize, Serialize};

#[rustfmt::skip]
mod layouts;
#[rustfmt::skip]
mod operations;
mod places;
#[rustfmt::skip]
mod surroundings;

pub use layouts::LAYOUTS;
pub use operations::{OPERATIONS, Operations, Plan};
pub use places::{Berth, ROUND_CORNERS};
pub use surroundings::SURROUNDINGS;

/// A place on an airport's grid: metres along it, and to the left of it.
pub type At = (i32, i32);

/// Which sides of a pier have stands, facing the way it points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sides {
    /// Only the left.
    Left,
    /// Only the right.
    Right,
    /// Both.
    Both,
}

/// A runway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    /// The end with the lower number.
    pub low: &'static str,
    /// The other end.
    pub high: &'static str,
    /// True heading of a plane landing on the low end.
    pub heading_deg: u16,
    /// Its middle.
    pub centre: At,
    /// Length of the tarmac.
    pub length_m: u32,
    /// How far in from each end planes may first touch down: low end, high end.
    pub displaced_m: (u16, u16),
    /// Its width.
    pub width_m: u16,
}

/// A pier with stands along it, or a row of stands with no building.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pier {
    /// What it is called.
    pub name: &'static str,
    /// The terminal it belongs to, by its place in `terminals`.
    pub terminal: usize,
    /// The middle of the end it starts from.
    pub from: At,
    /// The way it points.
    pub heading_deg: u16,
    /// Its length, width and height. No building stands where the height is 0.
    pub size_m: (i64, i64, i64),
    /// Which sides have stands.
    pub sides: Sides,
    /// Stands on each side, how far along the first is, and the gap between them.
    pub stands: (i64, i64, i64),
}

/// A round terminal with stands about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingData {
    /// The terminal it is, by its place in `terminals`.
    pub terminal: usize,
    /// Its middle.
    pub centre: At,
    /// Radius of the building.
    pub wall_m: i64,
    /// Radius of the stands' middles.
    pub stands_m: i64,
    /// True bearing of the first stand from the middle.
    pub first_deg: u16,
    /// True bearing of the last stand, going anticlockwise.
    pub last_deg: u16,
    /// How many stands.
    pub stands: i64,
    /// Height of the building.
    pub height_m: i64,
}

/// A building without stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hall {
    /// Its middle.
    pub centre: At,
    /// Its length along `heading_deg`.
    pub width_m: i64,
    /// Its length across it.
    pub depth_m: i64,
    /// The way it points.
    pub heading_deg: u16,
    /// Its height.
    pub height_m: i64,
}

/// A row of parking spots for planes waiting for a gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The first spot.
    pub from: At,
    /// The way the row runs.
    pub heading_deg: u16,
    /// How many spots.
    pub count: i64,
    /// The way the planes face.
    pub nose_deg: u16,
    /// The gap between spots.
    pub pitch_m: i64,
}

/// Where everything on an airport stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AirportData<'a> {
    /// Three-letter code.
    pub code: &'static str,
    /// True bearing of the grid's first axis: the way most runways run.
    pub grid_deg: u16,
    /// Its runways.
    pub runways: &'a [Strip],
    /// Taxiways, as lines that join wherever they touch or cross.
    pub taxiways: &'a [&'a [At]],
    /// Its piers and rows of stands.
    pub piers: &'a [Pier],
    /// Its round terminal, if it has one.
    pub ring: Option<RingData>,
    /// Other buildings.
    pub halls: &'a [Hall],
    /// Where the tower is, and its height.
    pub tower: (At, u16),
    /// Parking spots.
    pub parking: &'a [Row],
    /// What the terminals are called.
    pub terminals: &'a [&'static str],
}

/// What covers the ground everywhere that nothing else does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ground {
    /// Farmland.
    Fields,
    /// Dense streets and blocks.
    City,
    /// Suburban streets.
    Houses,
    /// Sand.
    Sand,
    /// Open water.
    Sea,
    /// Woodland.
    Trees,
}

/// What a patch of ground is, in the order to draw them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// Sea, lake, dock or reservoir.
    Water,
    /// Land in the sea.
    Land,
    /// High ground.
    Hills,
    /// Marsh.
    Marsh,
    /// Woods and parks.
    Woods,
    /// Suburban streets.
    Houses,
    /// Dense streets and blocks.
    City,
    /// Warehouses and yards.
    Works,
}

/// What a line on the ground is, in the order to draw them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    /// A river too narrow to have banks.
    River,
    /// A railway.
    Railway,
    /// A main road.
    Road,
    /// A motorway.
    Motorway,
}

/// What is round an airport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surroundings {
    /// What covers the ground.
    pub ground: Ground,
    /// The airport's own grass, over everything else here.
    pub fence: &'static [At],
    /// Patches of ground.
    pub areas: &'static [(Area, &'static [At])],
    /// Roads, railways and rivers.
    pub lines: &'static [(Line, &'static [At])],
    /// Places to name, and where.
    pub names: &'static [(&'static str, At)],
    /// Places too far away to see: true bearing and kilometres.
    pub far: &'static [(&'static str, u16, u16)],
}

pub(crate) const fn strip(
    low: &'static str,
    high: &'static str,
    heading_deg: u16,
    centre: At,
    length_m: u32,
    displaced_m: (u16, u16),
    width_m: u16,
) -> Strip {
    Strip {
        low,
        high,
        heading_deg,
        centre,
        length_m,
        displaced_m,
        width_m,
    }
}

pub(crate) const fn pier(
    name: &'static str,
    terminal: usize,
    from: At,
    heading_deg: u16,
    size_m: (i64, i64, i64),
    sides: Sides,
    stands: (i64, i64, i64),
) -> Pier {
    Pier {
        name,
        terminal,
        from,
        heading_deg,
        size_m,
        sides,
        stands,
    }
}

pub(crate) const fn hall(
    centre: At,
    width_m: i64,
    depth_m: i64,
    heading_deg: u16,
    height_m: i64,
) -> Hall {
    Hall {
        centre,
        width_m,
        depth_m,
        heading_deg,
        height_m,
    }
}

pub(crate) const fn row(
    from: At,
    heading_deg: u16,
    count: i64,
    nose_deg: u16,
    pitch_m: i64,
) -> Row {
    Row {
        from,
        heading_deg,
        count,
        nose_deg,
        pitch_m,
    }
}
