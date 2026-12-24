//! What the browser draws, worked out here: the fixed layout of the scene
//! and the changing state of the airfield.

use airport::command::{Reason, RunwayMode, StopScope, Surface, Visibility};
use airport::state::RunwaySnapshot;
use airport::{Ms, Snapshot};
use serde::{Deserialize, Serialize};

use crate::airports::{LAYOUTS, SURROUNDINGS};
use crate::describe::{hour_and_minute, stopped_on};
use crate::events::seconds;
use crate::field::Field;
use crate::geom::distance;
use crate::scene::{Bounds, BuildingKind, Scene};
use crate::surprise::storming;
use crate::surroundings::SurroundingsLayout;

/// A point in decimetres east and north of the origin.
pub(crate) fn xy(p: (i64, i64)) -> (i32, i32) {
    let x = i32::try_from(p.0).expect("scene points fit an i32");
    let y = i32::try_from(p.1).expect("scene points fit an i32");
    (x, y)
}

/// The west, south, east and north edges of `b`.
fn edges(b: &Bounds) -> (i32, i32, i32, i32) {
    let (west, south) = xy((b.min_x, b.min_y));
    let (east, north) = xy((b.max_x, b.max_y));
    assert!(west < east && south < north, "layout: an empty area {b:?}");
    (west, south, east, north)
}

/// One runway as drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunwayLayout {
    /// The full name, e.g. `09L/27R`.
    pub name: String,
    /// The low end's name.
    pub low: String,
    /// The high end's name.
    pub high: String,
    /// The low end's threshold.
    pub low_threshold: (i32, i32),
    /// The high end's threshold.
    pub high_threshold: (i32, i32),
    /// Width in decimetres.
    pub width_dm: i32,
    /// How far in from the low end planes may first touch down.
    pub low_displaced_dm: i32,
    /// How far in from the high end they may.
    pub high_displaced_dm: i32,
}

/// One gate stand as drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandLayout {
    /// Where the aircraft stands.
    pub point: (i32, i32),
    /// The way it faces, in tenths of a degree.
    pub heading_dd: u16,
}

/// One terminal as drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalLayout {
    /// The terminal's name.
    pub name: String,
    /// Where its pier starts.
    pub point: (i32, i32),
    /// Its gate stands, gate 1 first.
    pub stands: Vec<StandLayout>,
}

/// The ring planes wait on, as drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingLayout {
    /// Its centre.
    pub centre: (i32, i32),
    /// Its radius.
    pub radius: i32,
}

/// One building as drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingLayout {
    /// What it is.
    pub kind: BuildingKind,
    /// The corners of the ground it covers, anticlockwise.
    pub corners: Vec<(i32, i32)>,
    /// Its height in decimetres.
    pub height_dm: i32,
}

/// Everything fixed about the scene.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// Every runway.
    pub runways: Vec<RunwayLayout>,
    /// Every terminal.
    pub terminals: Vec<TerminalLayout>,
    /// Remote stands near terminal 1.
    pub remote_stands: Vec<StandLayout>,
    /// Taxi lines as flat `x, y` pairs, one after another.
    pub taxi_points: Vec<i32>,
    /// Where each taxi line starts in `taxi_points`, counting pairs, with
    /// one more entry for the end.
    pub taxi_offsets: Vec<u32>,
    /// The ring planes wait on.
    pub ring: RingLayout,
    /// Every building; none where the scene has only taxi lines.
    pub buildings: Vec<BuildingLayout>,
    /// The corners of each paved area, anticlockwise.
    pub aprons: Vec<Vec<(i32, i32)>>,
    /// How wide its taxiways are, in decimetres.
    pub taxiway_width_dm: i32,
    /// The bearing the picture is turned to, in degrees: along the runways.
    pub view_deg: u16,
    /// How large planes are drawn, as a percentage of the size that suits
    /// an invented airport, whose runways are far apart.
    pub plane_percent: u16,
    /// What is round a real airport; an invented one stands on grass.
    pub surroundings: Option<SurroundingsLayout>,
    /// Westmost, southmost, eastmost and northmost edges.
    pub bounds: (i32, i32, i32, i32),
    /// The ground alone, with a margin: runways, taxi lines and stands, as
    /// `bounds` writes them. For a view that shows taxiing aircraft.
    pub airfield_bounds: (i32, i32, i32, i32),
}

/// The way the picture looks along the runways of an invented airport.
const INVENTED_VIEW_DEG: u16 = 90;
/// How large planes are at a real airport: the big jets as large as life.
const REAL_PLANE_PERCENT: u16 = 75;
/// How wide taxiways are at a real airport, and at an invented one.
const TAXIWAY_WIDTHS_DM: (i32, i32) = (300, 400);

/// The corners of a shape as drawn.
fn outline(corners: &[(i64, i64)]) -> Vec<(i32, i32)> {
    assert!(corners.len() >= 3, "layout: a shape of {corners:?}");
    corners.iter().map(|&p| xy(p)).collect()
}

/// How far in from the threshold of runway end `e` planes touch down.
fn displaced_dm(scene: &Scene, e: usize) -> i32 {
    let end = &scene.ends[e];
    i32::try_from(distance(end.threshold, end.touchdown)).expect("less than its runway")
}

impl Layout {
    /// The layout of `scene`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn of(scene: &Scene) -> Self {
        let stand = |s: &crate::scene::Stand| StandLayout {
            point: xy(s.point),
            heading_dd: s.heading_dd,
        };
        let mut taxi_points = Vec::new();
        let mut taxi_offsets = vec![0];
        for line in scene.taxi_lines() {
            for p in line {
                let (x, y) = xy(p);
                taxi_points.push(x);
                taxi_points.push(y);
            }
            taxi_offsets.push(u32::try_from(taxi_points.len() / 2).expect("few points"));
        }
        let (min_x, min_y, max_x, max_y) = edges(&scene.bounds);
        let real = scene.field();
        let surroundings = real.and_then(|field| {
            let row = LAYOUTS.iter().position(|a| a.code == field.code())?;
            let middle = scene.ring.centre;
            Some(SurroundingsLayout::of(
                LAYOUTS[row],
                SURROUNDINGS[row],
                middle,
            ))
        });
        let layout = Self {
            runways: scene
                .runways
                .iter()
                .enumerate()
                .map(|(i, r)| RunwayLayout {
                    name: r.name.clone(),
                    low: r.low.clone(),
                    high: r.high.clone(),
                    low_threshold: xy(r.low_threshold),
                    high_threshold: xy(r.high_threshold),
                    width_dm: i32::try_from(r.width_dm).expect("a runway's width"),
                    low_displaced_dm: displaced_dm(scene, 2 * i),
                    high_displaced_dm: displaced_dm(scene, 2 * i + 1),
                })
                .collect(),
            terminals: scene
                .terminals
                .iter()
                .map(|t| TerminalLayout {
                    name: t.name.clone(),
                    point: xy(t.point),
                    stands: t.stands.iter().map(stand).collect(),
                })
                .collect(),
            remote_stands: scene.remote_stands.iter().map(stand).collect(),
            taxi_points,
            taxi_offsets,
            ring: RingLayout {
                centre: xy(scene.ring.centre),
                radius: i32::try_from(scene.ring.radius).expect("a ring's radius"),
            },
            buildings: scene
                .buildings
                .iter()
                .map(|b| BuildingLayout {
                    kind: b.kind,
                    corners: outline(&b.corners),
                    height_dm: i32::try_from(b.height_dm).expect("a building's height"),
                })
                .collect(),
            aprons: scene.aprons.iter().map(|a| outline(a)).collect(),
            taxiway_width_dm: real.map_or(TAXIWAY_WIDTHS_DM.1, |_| TAXIWAY_WIDTHS_DM.0),
            view_deg: real.map_or(INVENTED_VIEW_DEG, Field::grid_deg),
            plane_percent: real.map_or(100, |_| REAL_PLANE_PERCENT),
            surroundings,
            bounds: (min_x, min_y, max_x, max_y),
            airfield_bounds: (0, 0, 0, 0),
        };
        let layout = Self {
            airfield_bounds: ground_bounds(&layout),
            ..layout
        };
        assert_eq!(
            layout.taxi_offsets.last().map(|&n| n as usize * 2),
            Some(layout.taxi_points.len()),
            "layout: taxi offsets do not cover the points"
        );
        assert!(min_x < max_x && min_y < max_y, "layout: empty bounds");
        let (a, b, c, d) = layout.airfield_bounds;
        assert!(
            min_x <= a && a < c && c <= max_x && min_y <= b && b < d && d <= max_y,
            "layout: the airfield {:?} is not inside the scene",
            layout.airfield_bounds
        );
        layout
    }
}

/// How far the airfield view reaches past the outermost ground point, in
/// decimetres: 300 m.
const AIRFIELD_MARGIN_DM: i32 = 3_000;

/// The box around every runway threshold, taxi point and stand of
/// `layout`, widened by [`AIRFIELD_MARGIN_DM`] and kept inside its bounds.
fn ground_bounds(layout: &Layout) -> (i32, i32, i32, i32) {
    let stands = layout
        .terminals
        .iter()
        .flat_map(|t| t.stands.iter())
        .chain(&layout.remote_stands)
        .map(|s| s.point);
    let thresholds = layout
        .runways
        .iter()
        .flat_map(|r| [r.low_threshold, r.high_threshold]);
    let taxi = layout.taxi_points.chunks_exact(2).map(|p| (p[0], p[1]));
    let mut points = stands.chain(thresholds).chain(taxi);
    let first = points.next().expect("a layout has runways");
    let (min_x, min_y, max_x, max_y) = points.fold(
        (first.0, first.1, first.0, first.1),
        |(a, b, c, d), (x, y)| (a.min(x), b.min(y), c.max(x), d.max(y)),
    );
    let (sx, sy, ex, ey) = layout.bounds;
    let ground = (
        (min_x - AIRFIELD_MARGIN_DM).max(sx),
        (min_y - AIRFIELD_MARGIN_DM).max(sy),
        (max_x + AIRFIELD_MARGIN_DM).min(ex),
        (max_y + AIRFIELD_MARGIN_DM).min(ey),
    );
    assert!(
        ground.0 < ground.2 && ground.1 < ground.3,
        "layout: empty airfield {ground:?}"
    );
    ground
}

/// One runway's state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunwayState {
    /// The full name.
    pub name: String,
    /// The end in use, if any.
    pub active_end: Option<String>,
    /// What it is used for.
    pub mode: RunwayMode,
    /// Sim seconds when its last closure ends, if closed.
    pub closed_until_s: Option<u32>,
    /// Sim seconds when its inspection ends, if one is under way.
    pub inspection_until_s: Option<u32>,
    /// Planes on final approach to it.
    pub approaches: u32,
    /// What a list of runways calls it: its name, and that it is on standby
    /// if it is.
    pub label: String,
    /// What its label on the ground says while nothing can use it, such as "09L/27R
    /// closed until 10:15"; otherwise empty.
    pub notice: String,
    /// Whether the user closed it, and so can reopen it early.
    pub can_reopen: bool,
}

/// One terminal's gates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatesState {
    /// The terminal's name.
    pub name: String,
    /// Gates 1 to this are open.
    pub open: u16,
    /// The gates holding a plane, or one taxiing to them.
    pub occupied: Vec<u16>,
}

/// A ground stop in force.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopState {
    /// Why.
    pub reason: Reason,
    /// Which movements it holds.
    pub scope: StopScope,
}

/// Everything about the airfield that changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Airfield {
    /// Every runway.
    pub runways: Vec<RunwayState>,
    /// Every terminal's gates.
    pub gates: Vec<GatesState>,
    /// Direction the wind blows from, in degrees.
    pub wind_direction_deg: u16,
    /// Wind speed in knots.
    pub wind_speed_kt: u16,
    /// Gusts in knots, if any.
    pub gust_kt: Option<u16>,
    /// How far pilots can see.
    pub visibility: Visibility,
    /// Whether the runways are wet.
    pub surface: Surface,
    /// Ground stops in force.
    pub ground_stops: Vec<StopState>,
    /// The most important thing happening now, in words.
    pub headline: String,
    /// The runway ends in use, in words.
    pub runway_use: String,
    /// Sim seconds when the storm ends, if there is one.
    pub storm_until_s: Option<u32>,
    /// Sim seconds when the fog is due to clear, if there is any and it is
    /// due to.
    pub fog_until_s: Option<u32>,
}

impl Airfield {
    /// The airfield in `snapshot`, where the storm and the fog, if there
    /// is either, end at the times in `ends`.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn of(snapshot: &Snapshot, ends: WeatherEnds) -> Self {
        let now: Ms = snapshot.now_ms;
        let storm = ends.storm_ms.filter(|_| storming(snapshot));
        let fog = ends
            .fog_ms
            .filter(|_| snapshot.visibility == Visibility::Low);
        let airfield = Self {
            runways: snapshot
                .runways
                .iter()
                .map(|r| RunwayState {
                    name: r.name.clone(),
                    active_end: r.active_end.clone(),
                    mode: r.mode,
                    closed_until_s: (!r.closures.is_empty())
                        .then(|| r.reopens_ms.map(seconds))
                        .flatten(),
                    inspection_until_s: r.inspection_until_ms.filter(|&t| t > now).map(seconds),
                    approaches: u32::try_from(r.approaches.len()).unwrap_or(u32::MAX),
                    label: match r.mode {
                        RunwayMode::Standby => format!("{} on standby", r.name),
                        _ => r.name.clone(),
                    },
                    notice: runway_notice(r, now).unwrap_or_default(),
                    can_reopen: r.closures.contains(&Reason::Other),
                })
                .collect(),
            gates: snapshot.ground.as_ref().map_or_else(Vec::new, |g| {
                g.terminals
                    .iter()
                    .map(|t| GatesState {
                        name: t.name.clone(),
                        open: t.open,
                        occupied: t.gates.iter().map(|g| g.gate).collect(),
                    })
                    .collect()
            }),
            wind_direction_deg: snapshot.wind.direction_deg,
            wind_speed_kt: snapshot.wind.speed_kt,
            gust_kt: snapshot.wind.gust_kt,
            visibility: snapshot.visibility,
            surface: snapshot.surface,
            ground_stops: snapshot
                .ground_stops
                .iter()
                .map(|s| StopState {
                    reason: s.reason,
                    scope: s.scope,
                })
                .collect(),
            headline: headline(snapshot, storm, fog),
            runway_use: runway_use(snapshot),
            storm_until_s: storm.map(seconds),
            fog_until_s: fog.map(seconds),
        };
        assert_eq!(
            airfield.runways.len(),
            snapshot.runways.len(),
            "airfield: runways"
        );
        airfield
    }
}

/// When the weather the session started is due to end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WeatherEnds {
    /// When the storm ends, if there is one.
    pub storm_ms: Option<Ms>,
    /// When the fog clears, if there is any.
    pub fog_ms: Option<Ms>,
}

fn until(ms: Option<Ms>) -> String {
    ms.map_or_else(String::new, |ms| format!(" until {}", hour_and_minute(ms)))
}

/// Why nothing can use `runway` at `now` and until when, in words, if
/// nothing can. Nobody knows when an inspection will end while the plane it
/// waits for is still on the runway.
fn runway_notice(runway: &RunwaySnapshot, now: Ms) -> Option<String> {
    assert!(!runway.name.is_empty(), "runway_notice: no name");
    if !runway.closures.is_empty() {
        return Some(format!(
            "{} closed{}",
            runway.name,
            until(runway.reopens_ms)
        ));
    }
    if let Some(standing) = &runway.standing {
        return Some(stopped_on(&standing.flight, &standing.runway));
    }
    let ends = runway.inspection_until_ms.filter(|&t| t > now)?;
    Some(format!(
        "{} being inspected{}",
        runway.name,
        until((!runway.inspection_waits).then_some(ends))
    ))
}

/// The most important thing happening now, in words: a storm, a ground
/// stop, no runway to use, closed runways, inspections, fog, or nothing.
fn headline(snapshot: &Snapshot, storm: Option<Ms>, fog: Option<Ms>) -> String {
    let now = snapshot.now_ms;
    let runways = &snapshot.runways;
    let (closed, inspected): (Vec<_>, Vec<_>) = runways
        .iter()
        .filter_map(|r| Some((!r.closures.is_empty(), runway_notice(r, now)?)))
        .partition(|(closed, _)| *closed);
    let words = |notices: &[(bool, String)]| {
        let texts: Vec<&str> = notices.iter().map(|(_, text)| text.as_str()).collect();
        texts.join(", ")
    };
    assert!(
        closed.len() <= runways.len() && inspected.len() <= runways.len(),
        "headline: more runways than there are"
    );
    let text = if storming(snapshot) {
        format!("Thunderstorm: all movements stopped{}", until(storm))
    } else if let Some(stop) = snapshot.ground_stops.first() {
        let held = match stop.scope {
            StopScope::All => "all movements held",
            StopScope::Arrivals => "arrivals held",
            StopScope::Departures => "departures held",
        };
        format!("Ground stop: {held}")
    } else if closed.len() == runways.len() {
        let first = runways.iter().filter_map(|r| r.reopens_ms).min();
        format!("Every runway closed{}", until(first))
    } else if runways.iter().all(|r| r.active_end.is_none()) {
        "No runway can be used in this wind".to_owned()
    } else if !closed.is_empty() {
        words(&closed)
    } else if !inspected.is_empty() {
        words(&inspected)
    } else if snapshot.visibility == Visibility::Low {
        format!("Fog{}: planes land further apart", until(fog))
    } else {
        "Normal operations".to_owned()
    };
    assert!(!text.is_empty(), "headline: nothing to say");
    text
}

/// The runway ends in use, in words: together if each takes landings and
/// take-offs, apart if not.
fn runway_use(snapshot: &Snapshot) -> String {
    let used_for = |modes: &[RunwayMode]| {
        let ends: Vec<&str> = snapshot
            .runways
            .iter()
            .filter(|r| modes.contains(&r.mode))
            .filter_map(|r| r.active_end.as_deref())
            .collect();
        listed(&ends)
    };
    let mixed = used_for(&[RunwayMode::Mixed]);
    let landing = used_for(&[RunwayMode::Mixed, RunwayMode::Landings]);
    let taking_off = used_for(&[RunwayMode::Mixed, RunwayMode::TakeOffs]);
    let text = match (landing, taking_off) {
        (None, None) => "No runway in use".to_owned(),
        (Some(ends), Some(others)) if ends == others => {
            assert_eq!(Some(ends), mixed, "runway_use: ends used for both");
            format!("Using {others}")
        }
        (landing, taking_off) => {
            let landing = landing.map(|ends| format!("landing on {ends}"));
            let taking_off = taking_off.map(|ends| format!("taking off from {ends}"));
            let both: Vec<String> = landing.into_iter().chain(taking_off).collect();
            sentence(&both.join(", "))
        }
    };
    assert!(!text.is_empty(), "runway_use: nothing to say");
    text
}

/// `names` as words: "27L", "27L and 27R", "18, 27L and 27R".
fn listed(names: &[&str]) -> Option<String> {
    let (last, rest) = names.split_last()?;
    if rest.is_empty() {
        return Some((*last).to_owned());
    }
    let text = format!("{} and {last}", rest.join(", "));
    assert!(text.len() > last.len(), "listed: {text}");
    Some(text)
}

/// `text` with a capital first letter.
fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let Some(first) = letters.next() else {
        return String::new();
    };
    let capital: String = first.to_uppercase().chain(letters).collect();
    assert!(!capital.is_empty(), "sentence: {text:?} vanished");
    capital
}

#[cfg(test)]
mod tests {
    use airport::Airport;
    use airport::command::{Command, Emergency};

    use super::*;
    use crate::preset::Preset;

    fn airport() -> Airport {
        Airport::new(Preset::MidfieldTerminal.config()).unwrap()
    }

    fn close(runway: &str, minutes: Ms) -> Command {
        Command::CloseRunway {
            runway: runway.to_owned(),
            reason: Reason::Other,
            reopens_ms: minutes * 60_000,
        }
    }

    #[test]
    fn the_headline_is_the_most_important_thing_happening() {
        let mut airport = airport();
        let ends = WeatherEnds {
            storm_ms: Some(220 * 60_000),
            fog_ms: Some(75 * 60_000),
        };
        let mut then = |command: Command| {
            let _ = airport.apply(&command);
            Airfield::of(&airport.snapshot(), ends).headline
        };
        let conditions = |visibility| Command::SetConditions {
            visibility,
            surface: Surface::Dry,
        };
        assert_eq!(then(conditions(Visibility::Good)), "Normal operations");
        assert_eq!(
            then(conditions(Visibility::Low)),
            "Fog until 07:15: planes land further apart"
        );
        assert_eq!(then(close("09L/27R", 255)), "09L/27R closed until 10:15");
        assert_eq!(
            then(close("09R/27L", 60)),
            "Every runway closed until 07:00"
        );
        let stop = |reason, scope| Command::GroundStop { reason, scope };
        assert_eq!(
            then(stop(Reason::Other, StopScope::Departures)),
            "Ground stop: departures held"
        );
        assert_eq!(
            then(stop(Reason::Storm, StopScope::All)),
            "Thunderstorm: all movements stopped until 09:40"
        );
    }

    #[test]
    fn a_plane_standing_on_a_runway_is_named_and_nobody_says_until_when() {
        // An A320 lands on 09L at 0, comes to a stop 68.4 s later and
        // stands for ten minutes, until 668.4 s. The inspection then takes
        // five, until 06:16:08.
        let mut airport = airport();
        for command in [
            Command::RequestLanding {
                flight: "BAW12".to_owned(),
                aircraft: "A320".to_owned(),
                earliest_ms: 0,
                onward: None,
                hold_ms: None,
            },
            Command::DeclareEmergency {
                flight: "BAW12".to_owned(),
                kind: Emergency::Mayday,
                stops_ms: 600_000,
            },
        ] {
            let _ = airport.apply(&command);
        }
        let mut at = |now_ms| {
            let _ = airport.apply(&Command::AdvanceTime { now_ms });
            let airfield = Airfield::of(&airport.snapshot(), WeatherEnds::default());
            let runway = &airfield.runways[0];
            assert_eq!(airfield.headline, runway.notice, "at {now_ms}");
            assert!(runway.inspection_until_s.is_some(), "at {now_ms}");
            airfield.headline
        };
        let stopped = "BAW12 stopped on 09L, emergency services attending";
        assert_eq!(at(1_000), "09L/27R being inspected");
        assert_eq!(at(69_000), stopped);
        assert_eq!(at(668_000), stopped);
        assert_eq!(at(669_000), "09L/27R being inspected until 06:16");
        let _ = airport.apply(&Command::AdvanceTime { now_ms: 969_000 });
        let after = Airfield::of(&airport.snapshot(), WeatherEnds::default());
        assert_eq!(after.headline, "Normal operations");
        assert_eq!(after.runways[0].inspection_until_s, None);
    }

    #[test]
    fn the_runways_in_use_are_listed_by_what_they_are_used_for() {
        let mut airport = airport();
        let mut then = |command: Command| {
            let _ = airport.apply(&command);
            Airfield::of(&airport.snapshot(), WeatherEnds::default()).runway_use
        };
        let mode = |runway: &str, mode| Command::SetRunwayMode {
            runway: runway.to_owned(),
            mode,
        };
        let west = Command::SetWind {
            direction_deg: 270,
            speed_kt: 12,
            gust_kt: None,
        };
        assert_eq!(then(west), "Using 27R and 27L");
        assert_eq!(
            then(mode("09L/27R", RunwayMode::Landings)),
            "Landing on 27R and 27L, taking off from 27L"
        );
        assert_eq!(
            then(mode("09R/27L", RunwayMode::TakeOffs)),
            "Landing on 27R, taking off from 27L"
        );
        assert_eq!(then(close("09L/27R", 60)), "Taking off from 27L");
        assert_eq!(then(close("09R/27L", 60)), "No runway in use");
    }
}
