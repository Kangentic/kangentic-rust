//! Which window of the app a pane is in, and which page there has it.
//!
//! In the original a pane is an element of one page and ends with it. Here its page can go on living: the window's page
//! lets it go, and the page of the owner's next window takes it. Between the two nobody has it, or an agent has it alone.

use std::sync::{Mutex, MutexGuard, PoisonError};

use super::shown::HostWindow;
use kangentic_window::link::WindowLink;
use kangentic_window::pushes::Pushes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// No page of the app has asked for it yet.
    Unasked,
    /// By the page that calls it by this key.
    By(u64),
    /// By nobody for now. The number says which time this is.
    LetGo(u64),
    /// By nobody, while an agent works in it out of sight.
    Kept,
    /// Nobody came for it. It closes now, unless it is kept.
    Leaving,
    /// It closes, and nobody gets it any more.
    Over,
}

#[derive(Debug)]
struct At {
    window: Option<u32>,
    held: Held,
    times_let_go: u64,
}

pub struct Seat {
    link: WindowLink,
    pushes: Pushes,
    at: Mutex<At>,
}

impl Seat {
    pub fn new(host: HostWindow) -> Self {
        Self {
            link: host.link,
            pushes: host.pushes,
            at: Mutex::new(At::new(host.page)),
        }
    }

    fn at(&self) -> MutexGuard<'_, At> {
        // Nothing under this lock can be left half written.
        self.at.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The number of the window's page. None is the main one. A pane that was let go still names its last one.
    pub fn window(&self) -> Option<u32> {
        self.at().window
    }

    pub fn host(&self) -> HostWindow {
        HostWindow {
            link: self.link.clone(),
            pushes: self.pushes.clone(),
            page: self.window(),
        }
    }

    /// What the page that has it calls it.
    pub fn key(&self) -> Option<u64> {
        self.at().key()
    }

    pub fn is_held_by(&self, window: Option<u32>, key: u64) -> bool {
        let at = self.at();
        at.window == window && at.held == Held::By(key)
    }

    /// Whether a page may take it that is not in its window.
    pub fn is_free(&self) -> bool {
        matches!(self.at().held, Held::LetGo(_) | Held::Kept)
    }

    /// Whether nobody has it at all.
    pub fn is_let_go(&self) -> bool {
        matches!(self.at().held, Held::LetGo(_))
    }

    pub fn is_kept(&self) -> bool {
        self.at().held == Held::Kept
    }

    /// A page takes it. False when it closes already.
    pub fn take(&self, window: Option<u32>, key: u64) -> bool {
        self.at().take(window, key)
    }

    /// The page of this window goes, or gives it away. None when it does not have it, because another took it or none has it.
    pub fn let_go(&self, window: Option<u32>) -> Option<u64> {
        self.at().let_go(window)
    }

    /// Nobody came for it since it was let go for the time of this number.
    pub fn give_up(&self, time: u64) -> bool {
        self.at().give_up(time)
    }

    pub fn is_leaving(&self) -> bool {
        self.at().held == Held::Leaving
    }

    /// It goes on out of sight in the main window. False when it closes already.
    pub fn keep(&self) -> bool {
        self.at().keep()
    }

    pub fn is_over(&self) {
        self.at().held = Held::Over;
    }
}

impl At {
    const fn new(window: Option<u32>) -> Self {
        Self {
            window,
            held: Held::Unasked,
            times_let_go: 0,
        }
    }

    const fn key(&self) -> Option<u64> {
        match self.held {
            Held::By(key) => Some(key),
            Held::Unasked | Held::LetGo(_) | Held::Kept | Held::Leaving | Held::Over => None,
        }
    }

    fn take(&mut self, window: Option<u32>, key: u64) -> bool {
        if matches!(self.held, Held::Leaving | Held::Over) {
            return false;
        }
        self.window = window;
        self.held = Held::By(key);
        true
    }

    fn let_go(&mut self, window: Option<u32>) -> Option<u64> {
        self.key().filter(|_| self.window == window)?;
        self.times_let_go += 1;
        self.held = Held::LetGo(self.times_let_go);
        Some(self.times_let_go)
    }

    fn give_up(&mut self, time: u64) -> bool {
        let is_so = self.held == Held::LetGo(time);
        if is_so {
            self.held = Held::Leaving;
        }
        is_so
    }

    fn keep(&mut self) -> bool {
        let is_there = matches!(self.held, Held::By(_) | Held::LetGo(_) | Held::Leaving);
        if is_there {
            self.held = Held::Kept;
            self.window = None;
        }
        is_there
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_that_was_let_go_is_taken_or_given_up_and_never_both() {
        let mut at = At::new(None);
        assert_eq!(at.let_go(None), None, "nobody has it");
        assert!(at.take(None, 7));
        assert_eq!(at.key(), Some(7));
        let first = at.let_go(None).unwrap();
        assert_eq!((at.key(), at.let_go(None)), (None, None));
        assert!(at.take(Some(3), 8));
        assert_eq!((at.window, at.key()), (Some(3), Some(8)));
        assert!(!at.give_up(first), "somebody came");
        assert_eq!(at.let_go(None), None, "another window has it");
        let second = at.let_go(Some(3)).unwrap();
        assert!(!at.give_up(first), "that was the time before");
        assert!(at.give_up(second));
        assert!(!at.give_up(second));
        assert!(!at.take(None, 9), "it closes");
        assert_eq!(at.let_go(Some(3)), None);
    }

    #[test]
    fn a_pane_goes_on_with_its_agent_until_a_page_takes_it() {
        let mut at = At::new(Some(3));
        assert!(!at.keep(), "no page had it");
        assert!(at.take(Some(3), 7));
        assert!(at.keep());
        assert_eq!((at.window, at.key(), at.let_go(None)), (None, None, None));
        assert!(at.take(None, 8));
        let time = at.let_go(None).unwrap();
        assert!(at.give_up(time));
        assert!(at.keep(), "nobody came, and an agent works in it");
        assert!(!at.give_up(time));
        assert!(at.take(Some(4), 9));
        at.held = Held::Over;
        assert!(!at.keep());
    }
}
