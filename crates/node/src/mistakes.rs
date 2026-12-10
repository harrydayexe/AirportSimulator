//! Deliberate mistakes, compiled only with the `mistakes` feature: the
//! host's tests and builds made on purpose to show one (spec ticket E4).
//!
//! Each [`Mistake`] breaks the replica or the group client in one
//! well-known way; `raft::mistakes` holds those of the Raft member. The
//! host's tests switch them on one at a time and run seeds until a checker
//! catches the run going wrong. This module, and every line that reads it,
//! exists only with the `mistakes` feature, which the host's tests turn on,
//! and a build made on purpose to show a mistake (the `mistakes` feature of
//! the host, the command line and the browser's wasm), so a normal build
//! has no switches at all.
//!
//! A switch is on for the thread that turned it on, until the guard [`make`]
//! returned is dropped. A run is stepped on one thread, so every node of the
//! run sees it, and tests on other threads do not.

use std::cell::Cell;

/// One way of getting the replica or the group client wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mistake {
    /// Switch 9: skip the duplicate table, and apply every committed
    /// request to the airport.
    ApplyEveryRequest,
    /// Switch 10: in the group client, give a resend a new `seq`: the
    /// resend after a timeout, when the request may well have been applied
    /// and only its answer lost. (One sent on to another replica after a
    /// refusal keeps its `seq`, and so does one resent on a timeout after
    /// every replica refused it: it was never taken.)
    NewSeqOnResend,
}

impl Mistake {
    /// This mistake's bit in the set of those switched on.
    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

thread_local! {
    /// The mistakes switched on for this thread, one bit each.
    static MADE: Cell<u8> = const { Cell::new(0) };
}

/// Whether `mistake` is switched on for this thread.
#[must_use]
pub fn made(mistake: Mistake) -> bool {
    MADE.with(|made| made.get() & mistake.bit() != 0)
}

/// Switch `mistakes` on for this thread, and every other off, until the
/// guard returned is dropped. Exactly these, whatever was on before: a run
/// that an assertion stopped without dropping its guard (in the browser,
/// where a panic cannot be caught) leaves nothing on for the next run.
#[must_use = "the mistakes are switched off again when the guard is dropped"]
pub fn make(mistakes: &[Mistake]) -> Making {
    let previous = MADE.with(|made| {
        let previous = made.get();
        made.set(mistakes.iter().fold(0, |bits, m| bits | m.bit()));
        previous
    });
    Making { previous }
}

/// Keeps mistakes switched on; dropping it switches back on those that
/// were on before, and only those.
#[derive(Debug)]
pub struct Making {
    /// The mistakes that were on before.
    previous: u8,
}

impl Drop for Making {
    fn drop(&mut self) {
        MADE.with(|made| made.set(self.previous));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_is_made_only_while_its_guard_lives() {
        assert!(!made(Mistake::NewSeqOnResend));
        {
            let _on = make(&[Mistake::NewSeqOnResend]);
            assert!(made(Mistake::NewSeqOnResend));
            assert!(!made(Mistake::ApplyEveryRequest));
        }
        assert!(!made(Mistake::NewSeqOnResend));
    }

    #[test]
    fn a_guard_switches_on_exactly_its_own_mistakes() {
        let _outer = make(&[Mistake::NewSeqOnResend]);
        {
            let _inner = make(&[Mistake::ApplyEveryRequest]);
            assert!(made(Mistake::ApplyEveryRequest));
            assert!(!made(Mistake::NewSeqOnResend));
        }
        assert!(made(Mistake::NewSeqOnResend));
        assert!(!made(Mistake::ApplyEveryRequest));
    }
}
