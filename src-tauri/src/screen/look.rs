//! When a page has been seen well enough to decide something.
//!
//! Pages fade in, buttons pulse and a stream that has just started is blurred. A single
//! frame therefore proves nothing except a full match. Every check of the game page goes
//! through `watch`, which looks again on new frames and keeps the last reason. Before
//! 2026-12-27 there were more than twenty private versions of this loop, and the places
//! without one stopped runs in which nothing was wrong.
use crate::runner::clock::{Clock, SystemClock};
use std::time::Duration;

/// What one look at the page gave.
pub(crate) enum Look<T> {
    Seen(T),
    /// Not (yet) as wanted. The last reason is reported when the time is over.
    NotYet(String),
}

impl<T> Look<T> {
    /// A reading that failed is a reason to look again, not a result.
    pub(crate) fn from_reading(reading: Result<T, String>) -> Self {
        match reading {
            Ok(seen) => Self::Seen(seen),
            Err(reason) => Self::NotYet(reason),
        }
    }

    pub(crate) fn when(ready: bool, seen: T, reason: &str) -> Self {
        if ready {
            Self::Seen(seen)
        } else {
            Self::NotYet(reason.into())
        }
    }
}

/// How long to look. A look that reads much text takes seconds, so the time alone could
/// be over after the first one.
#[derive(Clone, Copy)]
pub(crate) struct Patience {
    pub(crate) time: Duration,
    pub(crate) looks: u32,
    pub(crate) pause: Duration,
}

/// For a page that is already open or has just been asked for.
pub(crate) const PAGE: Patience = Patience {
    time: Duration::from_millis(4500),
    looks: 8,
    pause: Duration::from_millis(300),
};

/// Looks until the page is as wanted. The number of the look is passed on: the first may
/// use the frame at hand, every later one has to take a new frame. An error ends the
/// watch at once, and is meant for a stop by the user or a lost device.
pub(crate) fn watch<T>(
    clock: &dyn Clock,
    patience: Patience,
    mut look: impl FnMut(u32) -> Result<Look<T>, String>,
) -> Result<T, String> {
    let start = clock.now();
    let mut number = 0;
    loop {
        let reason = match look(number)? {
            Look::Seen(seen) => return Ok(seen),
            Look::NotYet(reason) => reason,
        };
        number += 1;
        if number >= patience.looks && clock.elapsed(start) >= patience.time {
            return Err(reason);
        }
        clock.sleep(patience.pause);
    }
}

/// `watch` on the clock of the computer.
pub(crate) fn watch_page<T>(
    patience: Patience,
    look: impl FnMut(u32) -> Result<Look<T>, String>,
) -> Result<T, String> {
    watch(&SystemClock::default(), patience, look)
}

/// For a question that may be answered with no. A look says so with an empty reason:
/// the page could be read, and what was asked for is not on it.
pub(crate) fn none_if_absent<T>(seen: Result<T, String>) -> Result<Option<T>, String> {
    match seen {
        Ok(seen) => Ok(Some(seen)),
        Err(reason) if reason.is_empty() => Ok(None),
        Err(reason) => Err(reason),
    }
}

/// Accepts a reading once the one before it was the same. For a page of which nothing
/// is known beforehand, so that no match can prove it complete.
pub(crate) struct Steady<T> {
    last: Option<T>,
}

impl<T> Default for Steady<T> {
    fn default() -> Self {
        Self { last: None }
    }
}

impl<T> Steady<T> {
    pub(crate) fn accept(
        &mut self,
        now: T,
        same: impl FnOnce(&T, &T) -> bool,
        reason: &str,
    ) -> Look<T> {
        if self.last.as_ref().is_some_and(|last| same(last, &now)) {
            self.last = None;
            return Look::Seen(now);
        }
        self.last = Some(now);
        Look::NotYet(reason.into())
    }

    /// After a frame that could not be read the comparison starts again.
    pub(crate) fn forget(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::clock::VirtualClock;

    fn run(
        patience: Patience,
        cost: u64,
        answers: Vec<Result<Look<u8>, String>>,
    ) -> (Result<u8, String>, u32) {
        let clock = VirtualClock::default();
        let mut left = answers.into_iter();
        let mut looks = 0;
        let result = watch(&clock, patience, |number| {
            assert_eq!(number, looks);
            looks += 1;
            clock.sleep(Duration::from_millis(cost));
            left.next().unwrap_or_else(|| Ok(Look::NotYet("still dark".into())))
        });
        (result, looks)
    }

    fn not_yet(reason: &str) -> Result<Look<u8>, String> {
        Ok(Look::NotYet(reason.into()))
    }

    #[test]
    fn a_page_that_fades_in_is_looked_at_again() {
        let (seen, looks) = run(PAGE, 50, vec![not_yet("dark"), not_yet("dark"), Ok(Look::Seen(7))]);
        assert_eq!((seen, looks), (Ok(7), 3));
        // A match on the first frame costs nothing more.
        assert_eq!(run(PAGE, 50, vec![Ok(Look::Seen(1))]), (Ok(1), 1));
    }

    #[test]
    fn the_last_reason_is_reported_after_both_time_and_looks() {
        let (result, looks) = run(PAGE, 50, vec![not_yet("dark")]);
        assert_eq!(result, Err("still dark".into()));
        assert!(looks >= 12, "quick looks fill the time: {looks}");
        // Looks of three seconds each must not end after the second one.
        assert_eq!(run(PAGE, 3000, vec![]).1, PAGE.looks);
    }

    #[test]
    fn an_error_ends_the_watch_at_once() {
        let (result, looks) = run(PAGE, 50, vec![not_yet("dark"), Err("stopped".into())]);
        assert_eq!((result, looks), (Err("stopped".into()), 2));
    }

    #[test]
    fn only_a_readable_page_without_it_is_a_no() {
        let absent = |reason| none_if_absent(run(PAGE, 3000, vec![]).0.map_err(|_| reason));
        assert_eq!(none_if_absent(Ok(3)), Ok(Some(3)));
        assert_eq!(absent(String::new()), Ok(None));
        assert_eq!(absent("dark".into()), Err("dark".into()));
    }

    #[test]
    fn a_steady_reading_needs_two_equal_ones_in_a_row() {
        let mut steady = Steady::default();
        let mut seen = |value: Option<u8>| match value {
            Some(v) => matches!(steady.accept(v, |a, b| a == b, "moving"), Look::Seen(_)),
            None => {
                steady.forget();
                false
            }
        };
        assert!(!seen(Some(1)) && !seen(Some(2)));
        assert!(!seen(None) && !seen(Some(2)));
        assert!(seen(Some(2)));
        // Nothing is carried over to the next question.
        assert!(!seen(Some(2)));
    }
}
