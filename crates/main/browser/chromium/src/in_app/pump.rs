//! When Chromium's loop gets its next turn on the app's main thread.
//!
//! Chromium has no thread of its own for it on macOS. It says when it has work, from any thread, and the app calls it
//! then. It also wants a turn now and then without asking. These are the rules of the example that comes with it
//! (`main_message_loop_external_pump.cc`), with one timer in place of its two ways.

use std::time::{Duration, Instant};

/// How long Chromium waits at most for a turn while a browser runs.
const LONGEST: Duration = Duration::from_millis(1000 / 30);

/// Every answer is how long until the timer has to fire, or none when it stays as it is.
#[derive(Default)]
pub(crate) struct Pump {
    /// A browser runs, so its loop turns without being asked too.
    is_running: bool,
    is_turning: bool,
    /// The user quit in the middle of a turn.
    is_quitting: bool,
    /// The turn the timer is set for.
    due: Option<Instant>,
    /// What Chromium asked for last. It takes the place of everything before it, and can be later than `due`.
    last: Option<Instant>,
}

impl Pump {
    /// Before the first pane and after the last one nothing turns by itself.
    pub(crate) fn run(&mut self, is_running: bool, now: Instant) -> Option<Duration> {
        self.is_running = is_running;
        if is_running { self.asked(0, now) } else { None }
    }

    /// Chromium has work in so many milliseconds. No delay means now.
    pub(crate) fn asked(&mut self, milliseconds: i64, now: Instant) -> Option<Duration> {
        let delay = Duration::from_millis(u64::try_from(milliseconds).unwrap_or(0));
        let delay = if self.is_running {
            delay.min(LONGEST)
        } else {
            delay
        };
        let due = now + delay;
        self.last = Some(due);
        // An earlier turn stays, because one too many does no harm. The last one follows it.
        if self.due.is_some_and(|earlier| earlier <= due) {
            return None;
        }
        self.due = Some(due);
        // A turn sets the timer at its end.
        (!self.is_turning).then_some(delay)
    }

    /// The timer fired. Chromium may only be called when this says so, and [`Self::ended`] has to follow then.
    pub(crate) fn begin(&mut self, now: Instant) -> bool {
        if self.is_turning {
            // Something in the turn runs a loop of its own, such as a menu. Chromium takes no call inside a call.
            self.due = Some(now);
            return false;
        }
        self.is_turning = true;
        self.due = None;
        self.last = self.last.filter(|last| *last > now);
        true
    }

    pub(crate) fn ended(&mut self, now: Instant) -> Option<Duration> {
        self.is_turning = false;
        if self.due.is_none() {
            self.due = self.last.or_else(|| self.is_running.then(|| now + LONGEST));
        }
        self.due.map(|due| due.saturating_duration_since(now))
    }

    /// Whether Chromium is in the middle of a turn.
    pub(crate) const fn is_turning(&self) -> bool {
        self.is_turning
    }

    /// The user quits. Answers whether that has to wait, because Chromium cannot end in the middle of a turn.
    pub(crate) fn quit(&mut self) -> bool {
        self.is_quitting |= self.is_turning;
        self.is_turning
    }

    /// A turn is over. Answers whether the user quit in it.
    pub(crate) fn take_quit(&mut self) -> bool {
        std::mem::take(&mut self.is_quitting)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    fn running(now: Instant) -> Pump {
        let mut pump = Pump::default();
        assert_eq!(pump.run(true, now), Some(ms(0)));
        assert!(pump.begin(now));
        assert_eq!(pump.ended(now), Some(LONGEST));
        pump
    }

    #[test]
    fn a_browser_that_runs_gets_a_turn_every_33_ms_without_asking() {
        let start = Instant::now();
        let mut pump = running(start);
        for turn in 1..4 {
            assert!(pump.begin(start + LONGEST * turn));
            assert_eq!(pump.ended(start + LONGEST * turn), Some(ms(33)));
        }
    }

    #[test]
    fn nothing_turns_by_itself_before_the_first_pane_and_after_the_last() {
        let now = Instant::now();
        let mut pump = Pump::default();
        assert!(pump.begin(now));
        assert_eq!(pump.ended(now), None);
        let mut pump = running(now);
        assert_eq!(pump.run(false, now), None);
        assert!(pump.begin(now));
        assert_eq!(pump.ended(now), None);
        // Chromium stays, and what it asks for it still gets, when it wants it.
        assert_eq!(pump.asked(500, now), Some(ms(500)));
        assert!(pump.begin(now + ms(500)));
        assert_eq!(pump.ended(now + ms(500)), None);
    }

    #[test]
    fn a_later_turn_that_was_asked_for_last_follows_the_earlier_one() {
        let now = Instant::now();
        let mut pump = Pump::default();
        assert_eq!(pump.asked(500, now), Some(ms(500)));
        assert_eq!(pump.asked(1000, now), None);
        assert!(pump.begin(now + ms(500)));
        assert_eq!(pump.ended(now + ms(500)), Some(ms(500)));
        assert!(pump.begin(now + ms(1000)));
        assert_eq!(pump.ended(now + ms(1000)), None);
    }

    #[test]
    fn a_quit_in_a_turn_waits_for_its_end() {
        let now = Instant::now();
        let mut pump = running(now);
        assert!(
            !pump.quit() && !pump.take_quit(),
            "outside a turn it goes on at once"
        );
        assert!(pump.begin(now));
        assert!(pump.quit());
        pump.ended(now);
        assert!(pump.take_quit());
        assert!(!pump.take_quit() && !pump.quit(), "once");
    }

    #[test]
    fn a_turn_comes_when_it_is_asked_for_and_the_earliest_counts() {
        let now = Instant::now();
        let mut pump = running(now);
        assert_eq!(pump.asked(10, now), Some(ms(10)));
        assert_eq!(pump.asked(20, now), None);
        assert_eq!(pump.asked(0, now), Some(ms(0)));
        assert_eq!(pump.asked(5, now), None);
        assert!(pump.begin(now));
        assert_eq!(
            pump.ended(now),
            Some(ms(5)),
            "the last one, after the earlier turn"
        );
        assert!(pump.begin(now + ms(5)));
        assert_eq!(pump.ended(now), Some(ms(33)));
        // More than the longest is the longest, and less than nothing is now.
        assert_eq!(pump.asked(5000, now), None);
        assert_eq!(pump.asked(-3, now), Some(ms(0)));
    }

    #[test]
    fn what_is_asked_for_in_a_turn_sets_the_timer_at_its_end() {
        let now = Instant::now();
        let mut pump = running(now);
        assert!(pump.begin(now));
        assert_eq!(pump.asked(8, now), None);
        assert_eq!(pump.ended(now + ms(3)), Some(ms(5)));
        assert!(pump.begin(now + ms(8)));
        assert_eq!(pump.asked(2, now), None);
        assert_eq!(pump.ended(now + ms(9)), Some(ms(0)));
    }

    #[test]
    fn a_turn_inside_a_turn_waits_for_its_end() {
        let now = Instant::now();
        let mut pump = running(now);
        assert!(pump.begin(now));
        assert!(!pump.begin(now));
        assert!(pump.is_turning());
        assert_eq!(pump.ended(now), Some(ms(0)));
        assert!(!pump.is_turning());
        assert!(pump.begin(now));
        assert_eq!(pump.ended(now), Some(ms(33)));
    }
}
