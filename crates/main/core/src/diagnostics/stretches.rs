//! What holds the core's one thread, and for how long.
//!
//! While a piece of work runs, no message is begun, so every window waits for it. A turn is all that the thread does
//! before it can begin the next message: the timers that are due and the tasks that can go on. The turns are timed in a
//! test and in a build with the tools for developers. In a build for users they are only counted.

use std::cell::Cell;
use std::time::{Duration, Instant};

use crate::dev::IS_DEV;

/// A turn over this is written down.
const LONGEST_TURN: Duration = Duration::from_millis(50);

const WATCHES: bool = cfg!(test) || IS_DEV;

thread_local! {
    /// The number of the last turn, and whether it still runs.
    static TURN: Cell<(u64, bool)> = const { Cell::new((0, false)) };
    /// The longest part of this turn.
    static LONGEST: Cell<(&'static str, Duration)> = const { Cell::new(("", Duration::ZERO)) };
}

/// Runs a piece of work under the name it is written down with: that of its message, or what it is.
pub fn part<T>(name: &'static str, work: impl FnOnce() -> T) -> T {
    if !WATCHES {
        return work();
    }
    let started = Instant::now();
    let done = work();
    let took = started.elapsed();
    if took > LONGEST.get().1 {
        LONGEST.set((name, took));
    }
    done
}

/// Runs one turn of the thread, and writes it down when it took too long.
pub fn turn<T>(work: impl FnOnce() -> T) -> T {
    let number = TURN.get().0 + 1;
    TURN.set((number, true));
    let done = if WATCHES { timed(work) } else { work() };
    TURN.set((number, false));
    done
}

/// Which turn runs on this thread. None on every other thread than the core's.
pub fn turn_now() -> Option<u64> {
    let (number, is_running) = TURN.get();
    is_running.then_some(number)
}

fn timed<T>(work: impl FnOnce() -> T) -> T {
    LONGEST.set(("", Duration::ZERO));
    let started = Instant::now();
    let done = work();
    let took = started.elapsed();
    let (part, part_took) = LONGEST.get();
    if took > LONGEST_TURN {
        tracing::warn!(
            "[core] {part} held the thread for {} ms, in a turn of {} ms",
            part_took.as_millis(),
            took.as_millis()
        );
    }
    #[cfg(test)]
    seen::turn_took(part, took);
    done
}

/// The longest turn, for a test.
#[cfg(test)]
pub mod seen {
    use std::cell::Cell;
    use std::time::Duration;

    thread_local! {
        static LONGEST: Cell<(&'static str, Duration)> = const { Cell::new(("", Duration::ZERO)) };
    }

    pub(crate) fn turn_took(part: &'static str, took: Duration) {
        if took > LONGEST.get().1 {
            LONGEST.set((part, took));
        }
    }

    /// The longest turn of the thread that asks since it asked before, with its longest part.
    pub fn take() -> (&'static str, Duration) {
        LONGEST.replace(("", Duration::ZERO))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::tests::logged;

    #[test]
    fn a_turn_that_is_too_long_is_logged_with_its_longest_part() {
        let long = Duration::from_millis(60);
        let lines = logged(|| {
            turn(|| {
                part("short", || {});
                part("slow", || std::thread::sleep(long));
            });
        });
        let begins = "[core] slow held the thread for ";
        assert!(lines.starts_with(begins), "{lines}");
        let numbers = lines
            .split_whitespace()
            .filter_map(|word| word.parse::<u128>().ok());
        let numbers: Vec<_> = numbers.collect();
        let [of_part, of_turn] = numbers[..] else {
            panic!("{lines}");
        };
        assert!(long.as_millis() <= of_part && of_part <= of_turn, "{lines}");
    }
}
