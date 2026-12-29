//! `shutdown-wait.ts`: how long a host that was told to quit stays for its terminals and their transcripts.

use std::time::Duration;

use tokio::time::{Instant, sleep, timeout_at};

const SHUTDOWN_POLL: Duration = Duration::from_millis(25);

/// `waitToExit(wait)`: waits until no terminal is left, then for the transcripts, and at most `wait` in all.
/// A terminal that outlives the wait leaves its transcript unwritten.
pub async fn wait_to_exit(
    wait: Duration,
    live_child_count: impl Fn() -> usize,
    drain_transcripts: impl AsyncFnOnce(),
) {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if live_child_count() == 0 {
            // At the deadline the program ends, and the transcripts are written up to there.
            let _ = timeout_at(deadline, drain_transcripts()).await;
            return;
        }
        sleep(SHUTDOWN_POLL).await;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::pending;

    use super::*;

    const WAIT: Duration = Duration::from_millis(1_300);

    #[tokio::test(start_paused = true)]
    async fn drains_the_transcripts_once_the_last_terminal_is_gone() {
        let started = Instant::now();
        let drained_at = Cell::new(None);
        let live = || usize::from(started.elapsed() < Duration::from_millis(60));
        let drain = async || {
            drained_at.set(Some(started.elapsed()));
            sleep(Duration::from_millis(5)).await;
        };
        wait_to_exit(WAIT, live, drain).await;
        assert_eq!(drained_at.get(), Some(SHUTDOWN_POLL * 3));
        assert_eq!(started.elapsed(), Duration::from_millis(80));
    }

    #[tokio::test(start_paused = true)]
    async fn waits_no_longer_than_it_may() {
        let started = Instant::now();
        wait_to_exit(WAIT, || 0, async || pending().await).await;
        assert_eq!(started.elapsed(), WAIT);

        let started = Instant::now();
        let is_drained = Cell::new(false);
        wait_to_exit(WAIT, || 1, async || is_drained.set(true)).await;
        assert_eq!(started.elapsed(), WAIT);
        assert!(!is_drained.get());
    }
}
