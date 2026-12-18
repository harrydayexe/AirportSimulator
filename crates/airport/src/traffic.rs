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
    /// Whether each arrival leaves again as an onward departure, due 60 to
    /// 90 minutes after it asks to land. Departures of their own are then
    /// generated only for the first hour. Needs an airport with gates.
    pub linked: bool,
    /// If set, each arrival can hold for a time drawn from this range, in
    /// milliseconds, both ends included, rather than for as long as the
    /// airport allows.
    pub hold_ms: Option<(Ms, Ms)>,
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
    /// [`default_mix`].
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
            hold_ms: None,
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
/// If flights are to be generated but the mix has no weight (T1), or if the
/// result is out of order or reuses an identifier (T3).
#[must_use]
pub fn generate(params: &TrafficParams) -> Vec<Timed> {
    let mut rng = Rng::new(params.seed);
    let total_weight: u64 = params.mix.iter().map(|(_, w)| u64::from(*w)).sum();
    let mut flights = Vec::new();
    let mut number = 100u32;
    for (landing, per_hour) in [
        (true, params.arrivals_per_hour),
        (false, params.departures_per_hour),
    ] {
        let window_ms = if params.linked && !landing {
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
            let earliest_ms = params.start_ms + rng.below(window_ms);
            assert!(earliest_ms >= params.start_ms, "traffic: before window");
            let aircraft = pick(&params.mix, rng.below(total_weight));
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the index is below AIRLINES.len(), so it fits in a usize"
            )]
            let airline = AIRLINES[rng.below(AIRLINES.len() as u64) as usize];
            let flight = format!("{airline}{number}");
            number += 1;
            let command = if landing {
                let onward = params.linked.then(|| {
                    let onward = Onward {
                        flight: format!("{airline}{number}"),
                        earliest_ms: earliest_ms
                            + ONWARD_AFTER_MS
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
                params.linked && onward.earliest_ms >= *earliest_ms + ONWARD_AFTER_MS,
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

/// The least time from an arrival asking to land to its onward flight's
/// time to leave, when flights are linked.
const ONWARD_AFTER_MS: Ms = 60 * MS_PER_MINUTE;

/// How much later than [`ONWARD_AFTER_MS`] an onward flight may be due.
const ONWARD_SPREAD_MS: Ms = 30 * MS_PER_MINUTE;

/// The type `roll` lands on, with each type covering `weight` values.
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

    #[test]
    fn pick_lands_on_the_right_side_of_each_boundary() {
        let mix = vec![("FIRST".to_owned(), 3), ("SECOND".to_owned(), 2)];
        let picks: Vec<String> = [0, 2, 3, 4].iter().map(|r| pick(&mix, *r)).collect();
        assert_eq!(picks, ["FIRST", "FIRST", "SECOND", "SECOND"]);
    }
}
