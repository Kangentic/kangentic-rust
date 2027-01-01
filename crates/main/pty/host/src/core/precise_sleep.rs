//! A wait that ends when it should, also on Windows.
//!
//! Windows wakes a thread that waits at the next tick of its clock, and that ticks every 15.6 ms unless a program asks
//! for more. A wait of 16 ms then takes up to 31. So this asks for a tick each millisecond, and only while a short
//! wait is under way: a clock that always ticks that fast costs battery while nothing happens.

use std::time::Duration;

use tokio::time::{Instant, sleep_until};

/// A wait as long as this does not ask for the fine clock. One tick more or less is not noticed in it.
const LONG_WAIT: Duration = Duration::from_millis(100);

/// Waits until `due`. Dropping it ends the wait and gives the fine clock back.
pub(super) async fn until(due: Instant) {
    let is_short = due.saturating_duration_since(Instant::now()) < LONG_WAIT;
    let _fine = is_short.then(clock::Fine::ask);
    sleep_until(due).await;
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "only Windows itself can make its clock finer")]
mod clock {
    use windows::Win32::Media::{TIMERR_NOERROR, timeBeginPeriod, timeEndPeriod};

    const TICK_MS: u32 = 1;

    /// The clock of Windows ticks each millisecond for this process as long as one of these lives.
    pub(super) struct Fine {
        is_given: bool,
    }

    impl Fine {
        pub(super) fn ask() -> Self {
            // SAFETY: it takes a number and touches no memory of ours.
            let answer = unsafe { timeBeginPeriod(TICK_MS) };
            Self {
                is_given: answer == TIMERR_NOERROR,
            }
        }
    }

    impl Drop for Fine {
        fn drop(&mut self) {
            if self.is_given {
                // SAFETY: as above, and it takes back the one call that was answered with yes.
                unsafe { timeEndPeriod(TICK_MS) };
            }
        }
    }
}

#[cfg(not(windows))]
mod clock {
    /// The other systems wake a thread when its time is over.
    pub(super) struct Fine;

    impl Fine {
        pub(super) fn ask() -> Self {
            Self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shortest of some waits, because a busy computer only ever makes one longer.
    async fn shortest(wait: Duration) -> Duration {
        let mut shortest = Duration::MAX;
        for _ in 0..20 {
            let began = Instant::now();
            until(began + wait).await;
            shortest = shortest.min(began.elapsed());
        }
        shortest
    }

    #[tokio::test]
    async fn a_short_wait_does_not_last_until_the_next_tick_of_windows() {
        // The first wait can end at a tick by chance. Each later one begins right after a tick.
        until(Instant::now() + Duration::from_millis(5)).await;
        let wait = Duration::from_millis(5);
        let took = shortest(wait).await;
        assert!(took >= wait, "it ended early, after {took:?}");
        assert!(took < Duration::from_millis(12), "it took {took:?}");
    }

    #[tokio::test]
    async fn a_time_that_is_over_is_not_waited_for() {
        let began = Instant::now();
        until(began).await;
        assert!(began.elapsed() < Duration::from_secs(1));
    }
}
