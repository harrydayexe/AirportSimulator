//! How each airport is run: its runway plans, wind, traffic and words.
use airport::command::RunwayMode::{self, Landings as L, Mixed as M, TakeOffs as T};

/// Runway ends in use at the same time, and what each is for.
pub type Plan = &'static [(&'static str, RunwayMode)];

/// What makes one airport run as it does.
#[derive(Clone, Copy, Debug)]
pub struct Operations {
    /// Three-letter code.
    pub code: &'static str,
    /// What people call it.
    pub name: &'static str,
    /// Where it is.
    pub place: &'static str,
    /// One line on what makes it different.
    pub note: &'static str,
    /// Runway plans, the preferred first.
    pub plans: &'static [Plan],
    /// How often the wind settles from each direction: weight, degrees, knots. The first is where it starts.
    pub winds: &'static [(u64, u16, u16)],
    /// Arrivals on a normal day.
    pub arrivals_a_day: u32,
    /// Each hour's share of the arrivals, from 06:00.
    pub profile: &'static [u32; 24],
    /// Aircraft types and their weights.
    pub types: &'static [(&'static str, u32)],
    /// Airline designators and their weights.
    pub airlines: &'static [(&'static str, u32)],
    /// Least minutes at the gate.
    pub turnaround_min: u64,
    /// Whether close parallels may land in a stagger when pilots can see far.
    pub staggered: bool,
    /// Types cleared to use a runway shorter than they usually need.
    pub short_field: &'static [&'static str],
    /// Weights of mayday, pan-pan, incident, thunderstorm, fog and wind shift.
    pub surprises: [u64; 6],
}

const EVEN: [u32; 24] = [6, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 7, 6, 4, 2, 0, 0, 0, 0, 1, 4];
const AMERICAN: [u32; 24] = [4, 6, 8, 8, 8, 8, 8, 8, 8, 9, 9, 9, 9, 8, 8, 6, 4, 2, 1, 1, 0, 0, 1, 2];
const NIGHT_HUB: [u32; 24] = [8, 6, 5, 5, 5, 7, 8, 8, 5, 4, 5, 6, 7, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8];
const COMMUTER: [u32; 24] = [8, 12, 10, 7, 6, 6, 6, 6, 6, 8, 10, 12, 12, 9, 6, 3, 0, 0, 0, 0, 0, 0, 0, 0];

const AMERICAN_HUB: &[(&str, u32)] =
    &[("E190", 34), ("B738", 28), ("A320", 18), ("A321", 14), ("B763", 2), ("B788", 2), ("A333", 1), ("B77W", 1)];

/// Every airport, in the order of the presets.
pub const OPERATIONS: [Operations; 10] = [
    Operations {
        code: "LHR",
        name: "Heathrow",
        place: "London, United Kingdom",
        note: "Two runways, always full: one lands, the other takes off",
        plans: &[&[("27R", L), ("27L", T)], &[("09L", L), ("09R", T)]],
        winds: &[(70, 240, 9), (30, 70, 8)],
        arrivals_a_day: 657,
        profile: &EVEN,
        types: &[("A320", 46), ("B788", 13), ("A321", 12), ("B77W", 10), ("A359", 9), ("A333", 5), ("A388", 2), ("B738", 2), ("E190", 1)],
        airlines: &[("BAW", 50), ("VIR", 6), ("EIN", 5), ("DLH", 5), ("AAL", 4), ("UAL", 4), ("SAS", 3), ("KLM", 3), ("SWR", 3), ("IBE", 3), ("AFR", 2), ("DAL", 2), ("QTR", 2), ("UAE", 2), ("AIC", 2)],
        turnaround_min: 60,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 1, 2, 2],
    },
    Operations {
        code: "LGW",
        name: "Gatwick",
        place: "London, United Kingdom",
        note: "One runway for everything, and one of the busiest anywhere",
        plans: &[&[("26L", M)], &[("08R", M)], &[("26R", M)], &[("08L", M)]],
        winds: &[(72, 240, 8), (28, 70, 8)],
        arrivals_a_day: 355,
        profile: &EVEN,
        types: &[("A320", 58), ("A321", 14), ("B738", 14), ("B788", 8), ("AT76", 2), ("B77W", 2), ("A359", 1), ("E190", 1)],
        airlines: &[("EZY", 48), ("BAW", 14), ("VLG", 8), ("TOM", 8), ("WUK", 5), ("NOZ", 4), ("RYR", 4), ("EIN", 2), ("TAP", 2), ("UAE", 2)],
        turnaround_min: 50,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 1, 2, 2],
    },
    Operations {
        code: "LCY",
        name: "London City",
        place: "London, United Kingdom",
        note: "A short runway between two docks, for small jets only",
        plans: &[&[("27", M)], &[("09", M)]],
        winds: &[(70, 240, 9), (30, 80, 8)],
        arrivals_a_day: 85,
        profile: &COMMUTER,
        types: &[("E190", 92), ("AT76", 4), ("DH8D", 4)],
        airlines: &[("CFE", 78), ("KLM", 7), ("LGL", 5), ("SWR", 4), ("DLH", 3), ("ITY", 3)],
        turnaround_min: 40,
        staggered: false,
        short_field: &["E190"],
        surprises: [3, 3, 2, 1, 2, 2],
    },
    Operations {
        code: "CDG",
        name: "Charles de Gaulle",
        place: "Paris, France",
        note: "Two pairs of runways: the outer ones land, the inner ones take off",
        plans: &[&[("26L", L), ("26R", T), ("27R", L), ("27L", T)], &[("08R", L), ("08L", T), ("09L", L), ("09R", T)]],
        winds: &[(60, 240, 9), (40, 50, 8)],
        arrivals_a_day: 657,
        profile: &EVEN,
        types: &[("A320", 48), ("E190", 12), ("A321", 10), ("B738", 8), ("B77W", 8), ("A359", 6), ("B788", 5), ("A333", 3)],
        airlines: &[("AFR", 54), ("EJU", 9), ("FDX", 5), ("DAL", 4), ("DLH", 3), ("VLG", 3), ("BAW", 2), ("KLM", 2), ("SAS", 2), ("UAE", 2), ("QTR", 1), ("AIC", 1)],
        turnaround_min: 60,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 1, 2, 2],
    },
    Operations {
        code: "DXB",
        name: "Dubai International",
        place: "Dubai, United Arab Emirates",
        note: "Big jets from all over the world, right through the night",
        plans: &[&[("30L", L), ("30R", T)], &[("12L", L), ("12R", T)]],
        winds: &[(65, 310, 9), (35, 120, 7)],
        arrivals_a_day: 623,
        profile: &NIGHT_HUB,
        types: &[("B738", 36), ("B77W", 30), ("A388", 13), ("A320", 8), ("A321", 4), ("A359", 4), ("A333", 3), ("B788", 2)],
        airlines: &[("UAE", 50), ("FDB", 32), ("IGO", 4), ("AIC", 3), ("SVA", 2), ("PIA", 2), ("GFA", 2), ("BAW", 1), ("QTR", 1), ("AXB", 3)],
        turnaround_min: 70,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 1, 1, 3],
    },
    Operations {
        code: "HKG",
        name: "Hong Kong International",
        place: "Hong Kong",
        note: "Three long runways on an island made for them",
        plans: &[&[("07L", L), ("07C", T), ("07R", M)], &[("25R", L), ("25C", T), ("25L", M)]],
        winds: &[(70, 80, 10), (30, 250, 8)],
        arrivals_a_day: 541,
        profile: &EVEN,
        types: &[("A333", 22), ("A321", 20), ("A359", 16), ("B77W", 16), ("A320", 14), ("B738", 6), ("B788", 6)],
        airlines: &[("CPA", 38), ("HKE", 14), ("CRK", 8), ("CCA", 4), ("CAL", 4), ("EVA", 4), ("CES", 4), ("CSN", 3), ("SIA", 3), ("HGB", 3), ("FDX", 3), ("UPS", 3), ("UAE", 2)],
        turnaround_min: 70,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 3, 1, 2],
    },
    Operations {
        code: "JFK",
        name: "John F. Kennedy",
        place: "New York, United States",
        note: "Two pairs of runways that cross, so the wind changes everything",
        plans: &[
            &[("31R", L), ("31L", M)],
            &[("22L", L), ("22R", M), ("31L", T)],
            &[("22L", L), ("22R", M)],
            &[("04R", L), ("04L", M), ("31L", T)],
            &[("04R", L), ("04L", M)],
            &[("13L", L), ("22L", L), ("13R", T)],
            &[("13L", L), ("13R", M)],
        ],
        winds: &[(35, 310, 12), (35, 200, 11), (20, 40, 11), (10, 140, 9)],
        arrivals_a_day: 636,
        profile: &AMERICAN,
        types: &[("A320", 24), ("A321", 22), ("E190", 20), ("B738", 10), ("B763", 5), ("B788", 5), ("A333", 5), ("B77W", 5), ("A359", 3), ("A388", 1)],
        airlines: &[("JBU", 32), ("DAL", 30), ("AAL", 12), ("EDV", 10), ("RPA", 6), ("BAW", 3), ("VIR", 2), ("AFR", 2), ("UAE", 1), ("DLH", 1), ("KAL", 1)],
        turnaround_min: 55,
        staggered: true,
        short_field: &[],
        surprises: [3, 3, 2, 2, 1, 3],
    },
    Operations {
        code: "ORD",
        name: "O'Hare",
        place: "Chicago, United States",
        note: "Eight runways, six in use at once, and more flights than anywhere",
        plans: &[
            &[("27R", L), ("27C", L), ("28C", L), ("27L", T), ("28R", T), ("22L", T)],
            &[("09L", L), ("09C", L), ("10C", L), ("09R", T), ("10L", T), ("04R", T)],
        ],
        winds: &[(58, 260, 10), (37, 80, 10), (3, 190, 14), (2, 360, 14)],
        arrivals_a_day: 1_174,
        profile: &AMERICAN,
        types: AMERICAN_HUB,
        airlines: &[("UAL", 34), ("SKW", 22), ("AAL", 22), ("ENY", 10), ("GJS", 4), ("DAL", 3), ("FFT", 2), ("JBU", 1), ("BAW", 1), ("DLH", 1)],
        turnaround_min: 45,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 3, 1, 2],
    },
    Operations {
        code: "ATL",
        name: "Hartsfield-Jackson",
        place: "Atlanta, United States",
        note: "More passengers than anywhere, on five parallel runways",
        plans: &[
            &[("26R", L), ("27L", L), ("28", M), ("26L", T), ("27R", T)],
            &[("08L", L), ("09R", L), ("10", M), ("08R", T), ("09L", T)],
        ],
        winds: &[(65, 290, 8), (35, 90, 8)],
        arrivals_a_day: 1_106,
        profile: &AMERICAN,
        types: AMERICAN_HUB,
        airlines: &[("DAL", 64), ("EDV", 14), ("SWA", 8), ("SKW", 4), ("FFT", 4), ("AAL", 3), ("UAL", 2), ("AFR", 1), ("KLM", 1)],
        turnaround_min: 45,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 3, 1, 1],
    },
    Operations {
        code: "SFO",
        name: "San Francisco International",
        place: "San Francisco, United States",
        note: "Two close pairs that cross in the middle, and fog off the bay",
        plans: &[
            &[("28R", L), ("28L", L), ("01L", T), ("01R", T)],
            &[("19R", L), ("19L", L), ("10L", T), ("10R", T)],
            &[("28R", M), ("28L", M)],
        ],
        winds: &[(90, 280, 14), (10, 160, 14)],
        arrivals_a_day: 540,
        profile: &AMERICAN,
        types: &[("A320", 24), ("A321", 22), ("E190", 20), ("B738", 14), ("B788", 6), ("B77W", 5), ("A359", 4), ("B763", 2), ("A333", 2), ("A388", 1)],
        airlines: &[("UAL", 46), ("SKW", 16), ("ASA", 10), ("SWA", 7), ("DAL", 7), ("AAL", 6), ("JBU", 3), ("BAW", 1), ("SIA", 1), ("CPA", 1), ("ANA", 1), ("KAL", 1)],
        turnaround_min: 50,
        staggered: true,
        short_field: &[],
        surprises: [3, 3, 2, 1, 4, 1],
    },
];
