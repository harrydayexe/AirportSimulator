//! The traffic generator: a stream of flight requests from a random seed.

use crate::command::{Command, Onward};
use crate::rng::Rng;
use crate::scenario::Timed;
use crate::{MS_PER_HOUR, MS_PER_MINUTE, Ms};

/// What traffic to generate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrafficParams {
    /// Seed for the generator; the same parameters give the same traffic.
    pub seed: u64,
    /// Flights ask for times in `start_ms..start_ms + duration_ms`.
    pub start_ms: Ms,
    /// Length of the window flights ask for times in.
    pub duration_ms: Ms,
    /// Arrivals requested per hour of `duration_ms`.
    pub arrivals_per_hour: u32,
    /// Departures requested per hour of `duration_ms`.
    pub departures_per_hour: u32,
    /// How long before its requested time a flight files its request.
    pub notice_ms: Ms,
    /// Aircraft types and their relative share of the traffic.
    pub mix: Vec<(String, u32)>,
    /// Whether each arrival leaves again as an onward departure, due
    /// `onward_after_ms` to half an hour more after it asks to land.
    /// Departures of their own are then generated only for the first hour.
    /// Needs an airport with gates.
    pub linked: bool,
    /// The least time from an arrival asking to land to its onward
    /// flight's time to leave.
    pub onward_after_ms: Ms,
    /// Airline designators and their relative share of the traffic. Empty
    /// shares it evenly among ten airlines.
    pub airlines: Vec<(String, u32)>,
    /// If set, each arrival can hold for a time drawn from this range, in
    /// milliseconds, both ends included, rather than for as long as the
    /// airport allows.
    pub hold_ms: Option<(Ms, Ms)>,
    /// Rush hours: the relative share of flights asking for each hour of
    /// the window, the first starting at `start_ms`. Empty spreads them
    /// evenly. Otherwise it covers every hour, the last even if partial,
    /// with some weight among them; a flight picks an hour in proportion to
    /// its weight, then a time within it. The number of flights is the
    /// same either way. Departures of their own when flights are `linked`
    /// still spread evenly over the first hour.
    pub hourly_weights: Vec<u32>,
    /// The number of the first flight generated. Flights are numbered from
    /// it upwards, arrivals first; an onward flight takes the number after
    /// its arrival's. Chain calls with [`next_number`] to keep identifiers
    /// unique across them.
    pub first_number: u32,
}

/// A typical mix for a large airport: mostly medium jets, some heavies.
#[must_use]
pub fn default_mix() -> Vec<(String, u32)> {
    [
        ("A320", 28),
        ("B738", 24),
        ("A321", 10),
        ("E190", 8),
        ("AT76", 5),
        ("DH8D", 4),
        ("B788", 5),
        ("A359", 5),
        ("B77W", 4),
        ("A333", 3),
        ("B763", 1),
        ("A388", 2),
        ("PC12", 1),
    ]
    .into_iter()
    .map(|(icao, weight)| (icao.to_owned(), weight))
    .collect()
}

impl TrafficParams {
    /// Traffic starting at time 0, with 20 minutes' notice and
    /// [`default_mix`], numbered from 100.
    #[must_use]
    pub fn new(
        seed: u64,
        duration_ms: Ms,
        arrivals_per_hour: u32,
        departures_per_hour: u32,
    ) -> Self {
        Self {
            seed,
            start_ms: 0,
            duration_ms,
            arrivals_per_hour,
            departures_per_hour,
            notice_ms: 20 * 60_000,
            mix: default_mix(),
            linked: false,
            onward_after_ms: ONWARD_AFTER_MS,
            airlines: Vec::new(),
            hold_ms: None,
            hourly_weights: Vec::new(),
            first_number: 100,
        }
    }
}

const AIRLINES: [&str; 10] = [
    "BAW", "DLH", "AFR", "KLM", "EZY", "RYR", "UAE", "SAS", "IBE", "TAP",
];

/// Generates flight requests. Each flight asks for a uniformly random time
/// in the window, which makes the arrivals of each kind a Poisson stream.
/// The same parameters always give the same list, ordered by filing time.
///
/// # Panics
/// If flights are to be generated but the mix, or a list of airlines that
/// isn't empty, has no weight (T1), if the
/// hourly weights are given but miss an hour of the window or are all zero
/// (T4), or if the result is out of order or reuses an identifier (T3).
#[must_use]
pub fn generate(params: &TrafficParams) -> Vec<Timed> {
    check_hourly_weights(params);
    let mut rng = Rng::new(params.seed);
    let total_weight: u64 = params.mix.iter().map(|(_, w)| u64::from(*w)).sum();
    let mut flights = Vec::new();
    let mut number = params.first_number;
    for (landing, per_hour) in [
        (true, params.arrivals_per_hour),
        (false, params.departures_per_hour),
    ] {
        let first_hour_only = params.linked && !landing;
        let window_ms = if first_hour_only {
            params.duration_ms.min(MS_PER_HOUR)
        } else {
            params.duration_ms
        };
        let count = (u64::from(per_hour) * window_ms + MS_PER_HOUR / 2) / MS_PER_HOUR;
        if count > 0 {
            assert!(
                total_weight > 0 && window_ms > 0,
                "traffic: {count} flights to generate from an empty mix or window"
            );
        }
        for _ in 0..count {
            let earliest_ms = ask_time(params, &mut rng, window_ms, !first_hour_only);
            let aircraft = pick(&params.mix, rng.below(total_weight));
            let airline = pick_airline(&params.airlines, &mut rng);
            let flight = format!("{airline}{number}");
            number += 1;
            let command = if landing {
                let onward = params.linked.then(|| {
                    let onward = Onward {
                        flight: format!("{airline}{number}"),
                        earliest_ms: earliest_ms
                            + params.onward_after_ms
                            + rng.below(ONWARD_SPREAD_MS + 1),
                    };
                    number += 1;
                    onward
                });
                let hold_ms = params.hold_ms.map(|(shortest, longest)| {
                    assert!(
                        shortest <= longest,
                        "traffic: holds from {shortest} to {longest} ms"
                    );
                    shortest + rng.below(longest - shortest + 1)
                });
                Command::RequestLanding {
                    flight,
                    aircraft,
                    earliest_ms,
                    onward,
                    hold_ms,
                }
            } else {
                Command::RequestDeparture {
                    flight,
                    aircraft,
                    earliest_ms,
                }
            };
            flights.push(Timed {
                at_ms: earliest_ms.saturating_sub(params.notice_ms),
                command,
            });
        }
    }
    flights.sort_by_key(|timed| timed.at_ms);
    check_generated(params, &flights);
    flights
}

/// The first free flight number after `flights`, generated from `params`:
/// `first_number` plus one for each identifier used, two for a landing with
/// an onward flight.
///
/// # Panics
/// If `flights` holds a command other than a request (T3), or the numbers
/// run past `u32::MAX`.
#[must_use]
pub fn next_number(params: &TrafficParams, flights: &[Timed]) -> u32 {
    let used: u64 = flights
        .iter()
        .map(|timed| match &timed.command {
            Command::RequestLanding {
                onward: Some(_), ..
            } => 2,
            Command::RequestLanding { .. } | Command::RequestDeparture { .. } => 1,
            other => unreachable!("traffic only generates requests, not {other:?}"),
        })
        .sum();
    assert!(
        used >= flights.len() as u64 && used <= 2 * flights.len() as u64,
        "next_number: {used} identifiers for {} requests",
        flights.len()
    );
    let next = u64::from(params.first_number) + used;
    u32::try_from(next).expect("next_number: flight numbers past u32::MAX")
}

/// T4: hourly weights, if given, cover every hour of the window, the last
/// even if partial, and give some of them a weight.
fn check_hourly_weights(params: &TrafficParams) {
    let weights = &params.hourly_weights;
    if weights.is_empty() {
        return;
    }
    let hours = params.duration_ms.div_ceil(MS_PER_HOUR);
    assert!(
        weights.len() as u64 >= hours,
        "traffic: {} hourly weights for a window of {hours} hours",
        weights.len()
    );
    assert!(
        weights.iter().any(|w| *w > 0),
        "traffic: hourly weights are all zero"
    );
    assert!(
        hours == 0 || weights.iter().take(hour_count(hours)).any(|w| *w > 0),
        "traffic: hourly weights are all zero within the window"
    );
}

/// `hours` as a count of list entries.
fn hour_count(hours: u64) -> usize {
    usize::try_from(hours).unwrap_or(usize::MAX)
}

/// A time to ask for, in the window of `window_ms` from `params.start_ms`:
/// anywhere in it with equal chance, or, if `weighted` and hourly weights
/// are given, at any time in an hour picked in proportion to its weight.
fn ask_time(params: &TrafficParams, rng: &mut Rng, window_ms: Ms, weighted: bool) -> Ms {
    assert!(window_ms > 0, "traffic: a time in an empty window");
    let weights = &params.hourly_weights;
    let offset = if !weighted || weights.is_empty() {
        rng.below(window_ms)
    } else {
        let hours = hour_count(window_ms.div_ceil(MS_PER_HOUR));
        let total: u64 = weights.iter().take(hours).map(|w| u64::from(*w)).sum();
        // T4: checked by `check_hourly_weights` before any flight is made.
        assert!(total > 0, "traffic: no weight within the window");
        let hour = pick_hour(&weights[..hours], rng.below(total));
        let from = hour * MS_PER_HOUR;
        from + rng.below((window_ms - from).min(MS_PER_HOUR))
    };
    assert!(offset < window_ms, "traffic: {offset} ms past the window");
    params.start_ms + offset
}

/// The hour `roll` lands on, with each hour covering its weight in values.
fn pick_hour(weights: &[u32], mut roll: u64) -> u64 {
    for (hour, weight) in (0u64..).zip(weights) {
        let weight = u64::from(*weight);
        if roll < weight {
            return hour;
        }
        roll -= weight;
    }
    // T4: `ask_time` rolls below the total weight of these hours.
    unreachable!("traffic: roll beyond the total hourly weight")
}

/// T3: in filing order, filed no later than the time asked for, and every
/// identifier used once.
fn check_generated(params: &TrafficParams, flights: &[Timed]) {
    let mut ids = std::collections::BTreeSet::new();
    for timed in flights {
        let (Command::RequestLanding {
            flight,
            earliest_ms,
            ..
        }
        | Command::RequestDeparture {
            flight,
            earliest_ms,
            ..
        }) = &timed.command
        else {
            unreachable!("traffic only generates requests");
        };
        assert!(timed.at_ms <= *earliest_ms, "traffic: {flight} filed late");
        assert!(ids.insert(flight), "traffic: {flight} generated twice");
        if let Command::RequestLanding {
            onward: Some(onward),
            ..
        } = &timed.command
        {
            assert!(
                params.linked && onward.earliest_ms >= *earliest_ms + params.onward_after_ms,
                "traffic: {} due too soon",
                onward.flight
            );
            assert!(
                ids.insert(&onward.flight),
                "traffic: {} generated twice",
                onward.flight
            );
        }
    }
    assert!(flights.is_sorted_by_key(|timed| timed.at_ms));
    assert!(ids.len() >= flights.len(), "traffic: lost an identifier");
}

/// The least time to an onward flight unless the traffic sets its own.
const ONWARD_AFTER_MS: Ms = 60 * MS_PER_MINUTE;

/// How much later than the least time an onward flight may be due.
const ONWARD_SPREAD_MS: Ms = 30 * MS_PER_MINUTE;

/// The airline of the next flight: one of `airlines` by weight or, if there
/// are none, one of [`AIRLINES`] with equal chance.
fn pick_airline(airlines: &[(String, u32)], rng: &mut Rng) -> String {
    let total: u64 = if airlines.is_empty() {
        AIRLINES.len() as u64
    } else {
        airlines.iter().map(|(_, w)| u64::from(*w)).sum()
    };
    // T1
    assert!(total > 0, "traffic: no airline has any weight");
    let roll = rng.below(total);
    let airline = if airlines.is_empty() {
        let i = usize::try_from(roll).expect("traffic: a roll below ten fits a usize");
        AIRLINES[i].to_owned()
    } else {
        pick(airlines, roll)
    };
    assert!(!airline.is_empty(), "traffic: an airline with no name");
    airline
}

/// The name `roll` lands on, with each name covering its weight in values.
fn pick(mix: &[(String, u32)], mut roll: u64) -> String {
    assert!(!mix.is_empty(), "traffic: pick from an empty mix");
    for (icao, weight) in mix {
        let weight = u64::from(*weight);
        if roll < weight {
            return icao.clone();
        }
        roll -= weight;
    }
    // T2: `generate` rolls below the total weight and checks it is not zero.
    unreachable!("traffic: roll beyond the total weight of the mix")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::aircraft_index;

    #[test]
    fn same_seed_same_traffic() {
        let params = TrafficParams::new(7, 6 * MS_PER_HOUR, 30, 30);
        assert_eq!(generate(&params), generate(&params));
        let other = TrafficParams::new(8, 6 * MS_PER_HOUR, 30, 30);
        assert_ne!(generate(&params), generate(&other));
    }

    #[test]
    fn produces_the_requested_volume_of_known_types() {
        let params = TrafficParams::new(1, 2 * MS_PER_HOUR, 30, 20);
        let traffic = generate(&params);
        assert_eq!(traffic.len(), 100);
        let mut landings = 0;
        for timed in &traffic {
            let (aircraft, earliest_ms) = match &timed.command {
                Command::RequestLanding {
                    aircraft,
                    earliest_ms,
                    ..
                } => {
                    landings += 1;
                    (aircraft, *earliest_ms)
                }
                Command::RequestDeparture {
                    aircraft,
                    earliest_ms,
                    ..
                } => (aircraft, *earliest_ms),
                other => panic!("unexpected command {other:?}"),
            };
            assert!(aircraft_index(aircraft).is_some());
            assert!(earliest_ms < 2 * MS_PER_HOUR);
            assert!(timed.at_ms <= earliest_ms);
        }
        assert_eq!(landings, 60);
        assert!(traffic.windows(2).all(|w| w[0].at_ms <= w[1].at_ms));
    }

    /// `(flight, earliest_ms, aircraft, landing)` of every request.
    fn requests(traffic: &[Timed]) -> Vec<(String, Ms, String, bool)> {
        traffic
            .iter()
            .map(|t| match &t.command {
                Command::RequestLanding {
                    flight,
                    aircraft,
                    earliest_ms,
                    ..
                } => (flight.clone(), *earliest_ms, aircraft.clone(), true),
                Command::RequestDeparture {
                    flight,
                    aircraft,
                    earliest_ms,
                } => (flight.clone(), *earliest_ms, aircraft.clone(), false),
                other => panic!("unexpected command {other:?}"),
            })
            .collect()
    }

    #[test]
    fn the_flight_count_rounds_to_nearest() {
        let count = |duration_ms, per_hour| {
            generate(&TrafficParams::new(1, duration_ms, per_hour, 0)).len()
        };
        assert_eq!(count(30 * 60_000, 1), 1);
        assert_eq!(count(29 * 60_000, 1), 0);
        assert_eq!(count(0, 1_000), 0);
    }

    #[test]
    #[should_panic(expected = "empty mix")]
    fn an_empty_mix_is_a_bug() {
        let mut params = TrafficParams::new(1, MS_PER_HOUR, 5, 0);
        params.mix = vec![];
        let _ = generate(&params);
    }

    #[test]
    fn flights_are_numbered_from_100_arrivals_first() {
        let traffic = requests(&generate(&TrafficParams::new(4, MS_PER_HOUR, 3, 2)));
        let mut numbers: Vec<u32> = traffic.iter().map(|r| r.0[3..].parse().unwrap()).collect();
        numbers.sort_unstable();
        assert_eq!(numbers, [100, 101, 102, 103, 104]);
        let mut landing: Vec<u32> = traffic
            .iter()
            .filter(|r| r.3)
            .map(|r| r.0[3..].parse().unwrap())
            .collect();
        landing.sort_unstable();
        assert_eq!(landing, [100, 101, 102]);
    }

    #[test]
    fn numbering_starts_where_asked_and_next_number_follows_on() {
        let mut params = TrafficParams::new(4, MS_PER_HOUR, 3, 2);
        params.first_number = 500;
        let traffic = generate(&params);
        let mut numbers: Vec<u32> = requests(&traffic)
            .iter()
            .map(|r| r.0[3..].parse().unwrap())
            .collect();
        numbers.sort_unstable();
        assert_eq!(numbers, [500, 501, 502, 503, 504]);
        assert_eq!(next_number(&params, &traffic), 505);
        params.linked = true;
        let linked = generate(&params);
        // Three arrivals with onward flights, and two departures of their own.
        assert_eq!(next_number(&params, &linked), 508);
    }

    #[test]
    fn hours_chained_by_next_number_never_reuse_an_identifier() {
        let mut ids = std::collections::BTreeSet::new();
        let mut first_number = 100;
        for hour in 0..48 {
            let mut params = TrafficParams::new(hour + 77, MS_PER_HOUR, 40, 15);
            params.start_ms = hour * MS_PER_HOUR;
            params.linked = true;
            params.first_number = first_number;
            let traffic = generate(&params);
            for timed in &traffic {
                match &timed.command {
                    Command::RequestLanding { flight, onward, .. } => {
                        assert!(ids.insert(flight[3..].to_owned()), "{flight}");
                        let onward = onward.as_ref().unwrap();
                        assert!(ids.insert(onward.flight[3..].to_owned()), "{onward:?}");
                    }
                    Command::RequestDeparture { flight, .. } => {
                        assert!(ids.insert(flight[3..].to_owned()), "{flight}");
                    }
                    other => panic!("unexpected command {other:?}"),
                }
            }
            first_number = next_number(&params, &traffic);
        }
        assert_eq!(ids.len() as u64, u64::from(first_number) - 100);
    }

    #[test]
    fn notice_longer_than_the_wait_files_at_time_zero() {
        let mut params = TrafficParams::new(2, MS_PER_HOUR, 10, 10);
        params.notice_ms = u64::MAX;
        assert!(generate(&params).iter().all(|t| t.at_ms == 0));
    }

    #[test]
    fn requested_times_fall_in_the_window() {
        let mut params = TrafficParams::new(5, MS_PER_HOUR, 30, 30);
        params.start_ms = 1_000_000;
        let window = 1_000_000..1_000_000 + MS_PER_HOUR;
        assert!(
            requests(&generate(&params))
                .iter()
                .all(|r| window.contains(&r.1))
        );
    }

    #[test]
    fn a_single_type_mix_and_a_zero_weight() {
        let mut params = TrafficParams::new(6, MS_PER_HOUR, 20, 20);
        params.mix = vec![("A320".into(), 0), ("B738".into(), 5)];
        assert!(requests(&generate(&params)).iter().all(|r| r.2 == "B738"));
    }

    #[test]
    fn unlinked_traffic_is_what_it_was_before_flights_were_linked() {
        let traffic = generate(&TrafficParams::new(4, MS_PER_HOUR, 3, 2));
        let filed: Vec<Ms> = traffic.iter().map(|t| t.at_ms).collect();
        assert_eq!(filed, [0, 14_578, 542_508, 569_904, 2_319_192]);
        let expected = [
            ("EZY100", 948_358, "B77W", true),
            ("TAP103", 1_214_578, "A320", false),
            ("BAW102", 1_742_508, "AT76", true),
            ("SAS104", 1_769_904, "A321", false),
            ("UAE101", 3_519_192, "A320", true),
        ]
        .map(|(f, t, a, l)| (f.to_owned(), t, a.to_owned(), l));
        assert_eq!(requests(&traffic), expected);
    }

    #[test]
    fn linked_arrivals_leave_again_an_hour_to_an_hour_and_a_half_later() {
        let mut params = TrafficParams::new(9, 4 * MS_PER_HOUR, 20, 12);
        params.linked = true;
        let traffic = generate(&params);
        let (mut arrivals, mut departures) = (0, 0);
        for timed in &traffic {
            match &timed.command {
                Command::RequestLanding {
                    earliest_ms,
                    onward: Some(onward),
                    ..
                } => {
                    arrivals += 1;
                    let after = onward.earliest_ms - earliest_ms;
                    assert!((60 * MS_PER_MINUTE..=90 * MS_PER_MINUTE).contains(&after));
                }
                Command::RequestDeparture { earliest_ms, .. } => {
                    departures += 1;
                    assert!(*earliest_ms < MS_PER_HOUR);
                }
                other => panic!("unexpected command {other:?}"),
            }
        }
        // 20 an hour for 4 hours; 12 departures in the first hour only.
        assert_eq!((arrivals, departures), (80, 12));
    }

    #[test]
    fn arrivals_can_be_given_their_own_holding_times() {
        let mut params = TrafficParams::new(3, 2 * MS_PER_HOUR, 20, 20);
        let plain = generate(&params);
        params.hold_ms = Some((10 * MS_PER_MINUTE, 30 * MS_PER_MINUTE));
        let fuelled = generate(&params);
        assert_eq!(plain.len(), fuelled.len());
        let mut holds = Vec::new();
        for timed in &fuelled {
            match &timed.command {
                Command::RequestLanding { hold_ms, .. } => holds.push(hold_ms.unwrap()),
                Command::RequestDeparture { .. } => {}
                other => panic!("unexpected command {other:?}"),
            }
        }
        assert_eq!(holds.len(), 40);
        assert!(
            holds
                .iter()
                .all(|h| (10 * MS_PER_MINUTE..=30 * MS_PER_MINUTE).contains(h))
        );
        assert!(holds.iter().any(|h| *h != holds[0]));
        assert!(plain.iter().all(|t| !matches!(
            t.command,
            Command::RequestLanding {
                hold_ms: Some(_),
                ..
            }
        )));
    }

    /// How many flights ask for a time in each hour of the window.
    fn per_hour(traffic: &[Timed], hours: usize) -> Vec<u32> {
        let mut counts = vec![0; hours];
        for request in requests(traffic) {
            counts[usize::try_from(request.1 / MS_PER_HOUR).unwrap()] += 1;
        }
        counts
    }

    #[test]
    fn no_hourly_weights_give_todays_traffic() {
        // The times `unlinked_traffic_is_what_it_was_before_flights_were_linked`
        // recorded before rush hours existed.
        let mut params = TrafficParams::new(4, MS_PER_HOUR, 3, 2);
        params.hourly_weights = Vec::new();
        let filed: Vec<Ms> = generate(&params).iter().map(|t| t.at_ms).collect();
        assert_eq!(filed, [0, 14_578, 542_508, 569_904, 2_319_192]);
        // Weights move flights between hours but never change how many.
        params.duration_ms = 3 * MS_PER_HOUR;
        let even = generate(&params).len();
        params.hourly_weights = vec![5, 0, 1];
        assert_eq!(generate(&params).len(), even);
    }

    #[test]
    fn rush_hours_take_their_share_and_quiet_hours_none() {
        // 40 arrivals an hour for 4 hours is 160, weighted 0 : 3 : 0 : 1,
        // so about 120 in the second hour and 40 in the fourth.
        let mut params = TrafficParams::new(11, 4 * MS_PER_HOUR, 40, 0);
        params.hourly_weights = vec![0, 3, 0, 1];
        let traffic = generate(&params);
        assert_eq!(traffic.len(), 160);
        let counts = per_hour(&traffic, 4);
        assert_eq!((counts[0], counts[2]), (0, 0));
        assert_eq!(counts[1] + counts[3], 160);
        assert!((100..=140).contains(&counts[1]), "{counts:?}");
    }

    #[test]
    fn a_partial_last_hour_keeps_its_flights_inside_the_window() {
        // A 90-minute window with all the weight on its last half hour.
        let mut params = TrafficParams::new(12, 90 * MS_PER_MINUTE, 20, 20);
        params.hourly_weights = vec![0, 1];
        let traffic = generate(&params);
        assert_eq!(traffic.len(), 60);
        assert!(
            requests(&traffic)
                .iter()
                .all(|r| (MS_PER_HOUR..90 * MS_PER_MINUTE).contains(&r.1))
        );
    }

    #[test]
    fn an_onward_flight_waits_as_long_as_it_is_told() {
        let mut params = TrafficParams::new(21, 2 * MS_PER_HOUR, 40, 0);
        params.linked = true;
        params.onward_after_ms = 150 * MS_PER_MINUTE;
        let traffic = generate(&params);
        assert_eq!(traffic.len(), 80);
        for timed in &traffic {
            let Command::RequestLanding {
                earliest_ms,
                onward: Some(onward),
                ..
            } = &timed.command
            else {
                panic!("not a linked arrival: {timed:?}");
            };
            let wait = onward.earliest_ms - earliest_ms;
            assert!((150 * MS_PER_MINUTE..180 * MS_PER_MINUTE).contains(&wait));
        }
    }

    #[test]
    fn airlines_come_by_weight_and_change_nothing_else() {
        // As many shares as there are airlines by default, so that each roll
        // is the same.
        let mut params = TrafficParams::new(5, 10 * MS_PER_HOUR, 60, 0);
        let plain = requests(&generate(&params));
        params.airlines = vec![("BAW".to_owned(), 9), ("VIR".to_owned(), 1)];
        let weighted = requests(&generate(&params));
        assert_eq!(weighted.len(), 600);
        let virgin = weighted.iter().filter(|r| r.0.starts_with("VIR")).count();
        assert!((30..=90).contains(&virgin), "{virgin} of 600");
        assert!(weighted.iter().all(|r| ["BAW", "VIR"].contains(&&r.0[..3])));
        let rest = |r: &(String, Ms, String, bool)| (r.0[3..].to_owned(), r.1, r.2.clone(), r.3);
        assert!(plain.iter().map(rest).eq(weighted.iter().map(rest)));
    }

    #[test]
    #[should_panic(expected = "no airline has any weight")]
    fn airlines_without_weight_are_a_bug() {
        let mut params = TrafficParams::new(1, MS_PER_HOUR, 5, 0);
        params.airlines = vec![("BAW".to_owned(), 0)];
        let _ = generate(&params);
    }

    #[test]
    fn linked_departures_of_their_own_still_fill_the_first_hour() {
        let mut params = TrafficParams::new(13, 3 * MS_PER_HOUR, 10, 10);
        params.linked = true;
        params.hourly_weights = vec![0, 1, 1];
        let traffic = requests(&generate(&params));
        let arrivals: Vec<_> = traffic.iter().filter(|r| r.3).collect();
        let departures: Vec<_> = traffic.iter().filter(|r| !r.3).collect();
        assert_eq!((arrivals.len(), departures.len()), (30, 10));
        assert!(arrivals.iter().all(|r| r.1 >= MS_PER_HOUR));
        assert!(departures.iter().all(|r| r.1 < MS_PER_HOUR));
    }

    #[test]
    #[should_panic(expected = "all zero")]
    fn hourly_weights_all_zero_are_a_bug() {
        let mut params = TrafficParams::new(1, 2 * MS_PER_HOUR, 5, 5);
        params.hourly_weights = vec![0, 0];
        let _ = generate(&params);
    }

    #[test]
    #[should_panic(expected = "all zero within the window")]
    fn hourly_weights_only_past_the_window_are_a_bug() {
        let mut params = TrafficParams::new(1, 2 * MS_PER_HOUR, 5, 5);
        params.hourly_weights = vec![0, 0, 4];
        let _ = generate(&params);
    }

    #[test]
    #[should_panic(expected = "hourly weights for a window of 3 hours")]
    fn hourly_weights_shorter_than_the_window_are_a_bug() {
        let mut params = TrafficParams::new(1, 150 * MS_PER_MINUTE, 5, 5);
        params.hourly_weights = vec![1, 1];
        let _ = generate(&params);
    }

    #[test]
    fn pick_hour_lands_on_the_right_side_of_each_boundary() {
        let weights = [2, 0, 1];
        let hours: Vec<u64> = [0, 1, 2].iter().map(|r| pick_hour(&weights, *r)).collect();
        assert_eq!(hours, [0, 0, 2]);
    }

    #[test]
    fn pick_lands_on_the_right_side_of_each_boundary() {
        let mix = vec![("FIRST".to_owned(), 3), ("SECOND".to_owned(), 2)];
        let picks: Vec<String> = [0, 2, 3, 4].iter().map(|r| pick(&mix, *r)).collect();
        assert_eq!(picks, ["FIRST", "FIRST", "SECOND", "SECOND"]);
    }
}
