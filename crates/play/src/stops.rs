//! How long a plane that lands after a mayday stands on the runway, chosen
//! from the session's seed and the flight's name alone, so that it is the
//! same whoever declared the emergency.

use airport::command::{Command, Emergency};
use airport::{MS_PER_MINUTE, Ms};
use det::Rng;

use crate::feed::TAG_STOPS;

/// One in this many planes doesn't stop. **Check.**
pub const TAXIS_OFF_ONE_IN: u64 = 3;
/// The shortest a plane that stops stands on the runway. **Check.**
pub const SHORTEST_STOP_MS: Ms = 5 * MS_PER_MINUTE;
/// The longest. **Check.**
pub const LONGEST_STOP_MS: Ms = 15 * MS_PER_MINUTE;

/// How long `flight` stands on the runway after a mayday landing in the
/// session of `seed`: 0 for one plane in [`TAXIS_OFF_ONE_IN`], and
/// otherwise a whole number of seconds from [`SHORTEST_STOP_MS`] to
/// [`LONGEST_STOP_MS`].
///
/// # Panics
/// If the flight has no name.
#[must_use]
pub fn stop_ms(seed: u64, flight: &str) -> Ms {
    assert!(!flight.is_empty(), "stop_ms: no flight");
    let stream = flight
        .bytes()
        .fold(det::mix(seed, TAG_STOPS), |s, b| det::mix(s, u64::from(b)));
    let mut rng = Rng::new(stream);
    if rng.below(TAXIS_OFF_ONE_IN) == 0 {
        return 0;
    }
    let spare_s = (LONGEST_STOP_MS - SHORTEST_STOP_MS) / 1_000;
    let stop = SHORTEST_STOP_MS + rng.below(spare_s + 1) * 1_000;
    assert!(stop <= LONGEST_STOP_MS, "stop_ms: {flight} for {stop} ms");
    stop
}

/// `command` with the stop its flight will make, if it declares a mayday.
///
/// # Panics
/// If a declaration names no flight.
#[must_use]
pub fn with_stop(seed: u64, command: &Command) -> Command {
    let mut command = command.clone();
    if let Command::DeclareEmergency {
        flight,
        kind: Emergency::Mayday,
        stops_ms,
    } = &mut command
    {
        assert!(!flight.is_empty(), "with_stop: a mayday from nobody");
        assert_eq!(*stops_ms, 0, "with_stop: {flight} has a stop already");
        *stops_ms = stop_ms(seed, flight);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_plane_in_three_taxis_off_and_the_rest_stop_for_5_to_15_minutes() {
        let stops: Vec<Ms> = (0..3_000).map(|i| stop_ms(7, &format!("BAW{i}"))).collect();
        let none = stops.iter().filter(|&&s| s == 0).count();
        assert!((900..=1_100).contains(&none), "{none} of 3,000 don't stop");
        let stopped = || stops.iter().copied().filter(|&s| s > 0);
        assert!(stopped().all(|s| (SHORTEST_STOP_MS..=LONGEST_STOP_MS).contains(&s)));
        assert!(stopped().min().unwrap() < SHORTEST_STOP_MS + 10_000);
        assert!(stopped().max().unwrap() > LONGEST_STOP_MS - 10_000);
    }

    #[test]
    fn a_stop_depends_on_the_seed_and_the_flight_and_only_a_mayday_has_one() {
        let of = |seed| (0..50).map(move |i| stop_ms(seed, &format!("EZY{i}")));
        assert!(of(1).eq(of(1)));
        assert!(!of(1).eq(of(2)));
        let flight = (0..50).map(|i| format!("EZY{i}"));
        let flight = flight.into_iter().find(|f| stop_ms(1, f) > 0).unwrap();
        let declare = |kind| Command::DeclareEmergency {
            flight: flight.clone(),
            kind,
            stops_ms: 0,
        };
        let pan_pan = declare(Emergency::PanPan);
        assert_eq!(with_stop(1, &pan_pan), pan_pan);
        assert_eq!(
            with_stop(1, &declare(Emergency::Mayday)),
            Command::DeclareEmergency {
                flight: flight.clone(),
                kind: Emergency::Mayday,
                stops_ms: stop_ms(1, &flight),
            }
        );
    }
}
