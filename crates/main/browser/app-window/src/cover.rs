//! When the page of a covered window rests, and when it is back.

use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long a window is covered before its page rests. Somebody who goes through his windows waits for none.
const COVERED_FOR: Duration = Duration::from_secs(1);
/// The same for a window that has just come. Its page draws its board first.
const FIRST_COVERED_FOR: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sight {
    /// Hidden or minimized. Whoever hid it takes care of its page.
    Away,
    Seen,
    Covered,
}

pub struct Watched {
    pub hears: Rc<dyn Fn(bool)>,
    /// Since when it is not [`Sight::Away`].
    came: Option<Instant>,
    covered_since: Option<Instant>,
    is_covered: bool,
}

impl Watched {
    pub fn new(hears: impl Fn(bool) + 'static) -> Self {
        Self {
            hears: Rc::new(hears),
            came: None,
            covered_since: None,
            is_covered: false,
        }
    }

    /// What to tell, if it is news, and when to look again.
    pub fn now(&mut self, sight: Sight, now: Instant) -> (Option<bool>, Option<Duration>) {
        if sight == Sight::Away {
            self.came = None;
        } else {
            self.came.get_or_insert(now);
        }
        if sight != Sight::Covered {
            self.covered_since = None;
            let was_covered = std::mem::replace(&mut self.is_covered, false);
            return (was_covered.then_some(false), None);
        }
        if self.is_covered {
            return (None, None);
        }
        let covered_at = *self.covered_since.get_or_insert(now) + COVERED_FOR;
        let drawn_at = self.came.map_or(now, |came| came + FIRST_COVERED_FOR);
        let left = covered_at.max(drawn_at).saturating_duration_since(now);
        self.is_covered = left.is_zero();
        (
            self.is_covered.then_some(true),
            (!self.is_covered).then_some(left),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_rests_late_and_is_back_at_once() {
        let mut window = Watched::new(|_| {});
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        assert_eq!(window.now(Sight::Seen, at(0)), (None, None));
        let second = Duration::from_secs(1);
        assert_eq!(window.now(Sight::Covered, at(20)), (None, Some(second)));
        assert_eq!(window.now(Sight::Covered, at(21)), (Some(true), None));
        assert_eq!(window.now(Sight::Covered, at(22)), (None, None), "no news");
        assert_eq!(window.now(Sight::Seen, at(23)), (Some(false), None));
        // Somebody goes through his windows: each second begins anew.
        assert_eq!(window.now(Sight::Covered, at(24)), (None, Some(second)));
        assert_eq!(window.now(Sight::Seen, at(24)), (None, None));
        assert_eq!(window.now(Sight::Covered, at(25)), (None, Some(second)));
        assert_eq!(window.now(Sight::Covered, at(26)), (Some(true), None));
        // Its page has another reason to rest now, and hears that this one is gone.
        assert_eq!(window.now(Sight::Away, at(27)), (Some(false), None));
    }

    #[test]
    fn a_window_that_opens_behind_others_draws_its_board_first() {
        let mut window = Watched::new(|_| {});
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        // It waits hidden for as long as it likes, and that is no time to draw in.
        assert_eq!(window.now(Sight::Away, at(0)), (None, None));
        let left = |seconds| (None, Some(Duration::from_secs(seconds)));
        assert_eq!(window.now(Sight::Covered, at(100)), left(10));
        assert_eq!(window.now(Sight::Covered, at(104)), left(6));
        assert_eq!(window.now(Sight::Covered, at(110)), (Some(true), None));
    }
}
