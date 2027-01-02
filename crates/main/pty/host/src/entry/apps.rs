//! Who may drive the host. It is one app for the whole life of the host, unless that app leaves its agents here to be
//! replaced by a newer one. Then the host waits for the next app, for a limited time.

use serde_json::value::RawValue;

use crate::host_link::handover::{AgentEnd, LeaveHost};

/// What an app has left here.
struct Left<W> {
    by: W,
    /// Tells this time from an earlier one.
    number: u64,
    note: Box<RawValue>,
    ends: Vec<AgentEnd>,
}

/// What follows from a connection that is gone.
#[derive(Debug, PartialEq)]
pub(super) enum Gone {
    /// It was not the app's.
    Nobody,
    /// The app has left its agents here.
    Left,
    /// The app is gone, and the terminals with it. An app that took over and never got to speak has these agents from the
    /// one before, and nobody has ended them.
    App(Vec<AgentEnd>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(super) enum Refused {
    #[error("The pty host has an app already")]
    HasAnApp,
    #[error("The pty host waits for no other app")]
    WaitsForNobody,
    #[error("The app has not asked for its last word")]
    HasNoLastWord,
}

/// `W` names a connection.
pub(super) struct Apps<W> {
    app: Option<W>,
    left: Option<Left<W>>,
    times_left: u64,
    /// An app has taken over these agents, and has not said its first word yet.
    taken_over: Option<Vec<AgentEnd>>,
}

impl<W> Default for Apps<W> {
    fn default() -> Self {
        Self {
            app: None,
            left: None,
            times_left: 0,
            taken_over: None,
        }
    }
}

impl<W: Copy + PartialEq> Apps<W> {
    /// The app is whoever speaks as the app first. Nobody else may drive the terminals.
    pub fn check(&mut self, window: W) -> Result<(), Refused> {
        if self.left.as_ref().is_some_and(|left| left.by != window) {
            return Err(Refused::HasAnApp);
        }
        match self.app {
            Some(app) if app != window => Err(Refused::HasAnApp),
            _ => {
                self.app = Some(window);
                Ok(())
            }
        }
    }

    /// An app that says more has not left. It does so when it never heard that it could leave, and ends its agents
    /// itself then.
    pub fn stays(&mut self, window: W) -> bool {
        self.left.take_if(|left| left.by == window).is_some()
    }

    /// Keeps what the app leaves for the next one, and gives this time its number.
    pub fn leave(&mut self, window: W, left: LeaveHost) -> Result<u64, Refused> {
        self.check(window)?;
        self.times_left += 1;
        self.left = Some(Left {
            by: window,
            number: self.times_left,
            note: left.note,
            ends: left.ends,
        });
        Ok(self.times_left)
    }

    pub fn is_waiting(&self) -> bool {
        self.left.is_some()
    }

    /// The next app drives the terminals from here on, and gets the note. The one before it may still be ending.
    pub fn take_over(&mut self, window: W) -> Result<Box<RawValue>, Refused> {
        let left = self.left.take().ok_or(Refused::WaitsForNobody)?;
        self.app = Some(window);
        self.taken_over = Some(left.ends);
        Ok(left.note)
    }

    /// Whether an app that took over begins now. It is so once for each.
    pub fn is_first_word(&mut self) -> bool {
        self.taken_over.take().is_some()
    }

    /// How the agents end that an app left at this time. `None` when it was not the last time, or an app has them.
    pub fn give_up(&mut self, number: u64) -> Option<Vec<AgentEnd>> {
        let left = self.left.take_if(|left| left.number == number)?;
        Some(left.ends)
    }

    /// As [`Self::give_up`], for whoever does not want to take over what waits.
    pub fn refuse(&mut self) -> Option<Vec<AgentEnd>> {
        Some(self.left.take()?.ends)
    }

    pub fn gone(&mut self, window: W) -> Gone {
        if self.left.as_ref().is_some_and(|left| left.by == window) {
            Gone::Left
        } else if self.app == Some(window) {
            Gone::App(self.taken_over.take().unwrap_or_default())
        } else {
            Gone::Nobody
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::value::to_raw_value;

    use super::*;

    fn leaving(note: &str) -> LeaveHost {
        LeaveHost {
            note: to_raw_value(note).unwrap(),
            ends: vec![AgentEnd {
                pty_id: 7,
                exit_sequence: Vec::new(),
                console_close_is_graceful: true,
            }],
            wait_ms: 1_000,
        }
    }

    #[test]
    fn only_the_first_app_drives_the_terminals() {
        let mut apps = Apps::default();
        assert_eq!(apps.check(1), Ok(()));
        assert_eq!(apps.check(1), Ok(()));
        assert!(!apps.is_first_word());
        assert_eq!(apps.check(2), Err(Refused::HasAnApp));
        assert_eq!(apps.take_over(2).unwrap_err(), Refused::WaitsForNobody);
        assert_eq!(apps.gone(2), Gone::Nobody);
        assert_eq!(apps.gone(1), Gone::App(Vec::new()));
    }

    #[test]
    fn the_next_app_takes_over_once_and_the_first_has_no_say_any_more() {
        let mut apps = Apps::default();
        assert_eq!(apps.leave(1, leaving("a")), Ok(1));
        assert!(apps.is_waiting());
        // Nobody drives them by speaking alone.
        assert_eq!(apps.check(2), Err(Refused::HasAnApp));
        assert_eq!(apps.gone(1), Gone::Left);
        assert_eq!(apps.take_over(2).unwrap().get(), "\"a\"");
        assert!(!apps.is_waiting());
        assert!(apps.is_first_word());
        assert!(!apps.is_first_word());
        assert_eq!(apps.take_over(3).unwrap_err(), Refused::WaitsForNobody);
        assert_eq!(apps.check(1), Err(Refused::HasAnApp));
        // The first one's connection may go only now.
        assert_eq!(apps.gone(1), Gone::Nobody);
        assert_eq!(apps.gone(2), Gone::App(Vec::new()));
    }

    /// It crashed, or could not read the note.
    #[test]
    fn the_agents_of_an_app_that_is_gone_before_its_first_word_still_end_in_order() {
        let mut apps = Apps::default();
        apps.leave(1, leaving("a")).unwrap();
        apps.take_over(2).unwrap();
        assert_eq!(apps.gone(2), Gone::App(leaving("a").ends));
    }

    #[test]
    fn a_wait_that_is_over_ends_only_the_agents_of_its_own_time() {
        let mut apps = Apps::default();
        let first = apps.leave(1, leaving("a")).unwrap();
        apps.take_over(2).unwrap();
        assert_eq!(apps.give_up(first), None);
        let second = apps.leave(2, leaving("b")).unwrap();
        assert_eq!(apps.give_up(first), None);
        assert_eq!(apps.give_up(second), Some(leaving("b").ends));
        assert_eq!(apps.refuse(), None);
    }

    #[test]
    fn an_app_that_says_more_has_not_left() {
        let mut apps = Apps::default();
        apps.leave(1, leaving("a")).unwrap();
        assert!(!apps.stays(2));
        assert!(apps.stays(1));
        assert!(!apps.is_waiting());
        assert_eq!(apps.gone(1), Gone::App(Vec::new()));
    }
}
