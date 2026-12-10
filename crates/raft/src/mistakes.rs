//! Deliberate mistakes, compiled only with the `mistakes` feature: the
//! host's tests and builds made on purpose to show one (spec ticket E4).
//!
//! Each [`Mistake`] breaks the member in one well-known way. The host's
//! tests switch them on one at a time and run seeds until a checker catches
//! the run going wrong: the only way to know that seeds passing means
//! something. This module, and every line that reads it, exists only with
//! the `mistakes` feature, which the host's tests turn on, and a build made
//! on purpose to show a mistake (the `mistakes` feature of the host, the
//! command line and the browser's wasm), so a normal build of the member
//! has no switches at all.
//!
//! A switch is on for the thread that turned it on, until the guard [`make`]
//! returned is dropped. A run is stepped on one thread, so every member of
//! the run sees it, and tests on other threads do not.

use std::cell::Cell;

/// One way of getting Raft wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mistake {
    /// Switch 1: grant a vote without comparing the candidate's log with
    /// one's own.
    VoteWithoutComparingLogs,
    /// Switch 2: forget who you voted for when restarting.
    ForgetVoteOnRestart,
    /// Switch 3: forget the election term when restarting, and come back in
    /// the term of the last entry of the log, the latest the log can tell.
    ForgetTermOnRestart,
    /// Switch 4: as leader, commit an entry from an earlier term as soon as
    /// a majority holds it.
    ///
    /// A leader that sends each follower the whole rest of its log in every
    /// message ([`Mistake::SendOneEntryAtATime`] is off) never lets this
    /// show. It takes office with an empty entry of its own term, and every
    /// reply it counts covers its log as it was sent, that entry included:
    /// whatever a majority is known to hold ends in an entry of its own
    /// term, and counting copies commits nothing the correct rule would
    /// not. Switch it on with that one to see it go wrong.
    CommitEarlierTermByCounting,
    /// Switch 5: on accepting entries, always cut the log off after the
    /// last one sent, even when nothing conflicted.
    CutLogAfterEveryAppend,
    /// Switch 6: as a follower, set the commit position to whatever the
    /// leader says (as far as the log goes), even beyond what the accepted
    /// message covered.
    ///
    /// A leader that sends each follower the whole rest of its log in every
    /// message ([`Mistake::SendOneEntryAtATime`] is off) never lets this
    /// show: its commit position is never beyond the end of its log, so
    /// never beyond the last entry a message it sent covers. Switch it on
    /// with that one to see it go wrong.
    CommitWhateverLeaderSays,
    /// Not a mistake on its own: as leader, send a follower at most one
    /// entry in each message, the first it lacks. A follower that is
    /// behind then catches up an entry at a time, which is slow but safe,
    /// as the host's tests show. It is what lets switches 4
    /// ([`Mistake::CommitEarlierTermByCounting`]) and 6
    /// ([`Mistake::CommitWhateverLeaderSays`]) do harm.
    SendOneEntryAtATime,
    /// Switch 7: count two copies of the same vote reply as two votes.
    CountRepeatedVote,
    /// Switch 8: let a reply from an earlier election term update what the
    /// leader believes a follower holds.
    StaleReplyUpdatesFollower,
}

impl Mistake {
    /// This mistake's bit in the set of those switched on.
    fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

thread_local! {
    /// The mistakes switched on for this thread, one bit each.
    static MADE: Cell<u16> = const { Cell::new(0) };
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
    previous: u16,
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
        assert!(!made(Mistake::CountRepeatedVote));
        {
            let _on = make(&[Mistake::CountRepeatedVote, Mistake::ForgetVoteOnRestart]);
            assert!(made(Mistake::CountRepeatedVote));
            assert!(made(Mistake::ForgetVoteOnRestart));
            assert!(!made(Mistake::ForgetTermOnRestart));
        }
        assert!(!made(Mistake::CountRepeatedVote));
        assert!(!made(Mistake::ForgetVoteOnRestart));
    }

    #[test]
    fn a_guard_switches_on_exactly_its_own_mistakes() {
        let outer = make(&[Mistake::CountRepeatedVote]);
        {
            let _inner = make(&[Mistake::ForgetTermOnRestart]);
            assert!(made(Mistake::ForgetTermOnRestart));
            assert!(!made(Mistake::CountRepeatedVote));
        }
        assert!(made(Mistake::CountRepeatedVote));
        assert!(!made(Mistake::ForgetTermOnRestart));
        // A guard never dropped (a run stopped where a panic cannot be
        // caught) does not leak into the next guard's run.
        std::mem::forget(make(&[Mistake::ForgetVoteOnRestart]));
        {
            let _next = make(&[]);
            assert!(!made(Mistake::ForgetVoteOnRestart));
        }
        drop(outer);
    }
}
