//! What the terminals and the monitor need of the rest of the app.
//!
//! Whoever draws them hands one [`TerminalsPage`] over with [`use_terminals_page_provider`]. It holds the board's
//! page, whose fields it shows as its own. The state of the board and of the sessions is read from `BOARD` and
//! `SESSIONS`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_stores::accounts::Accounts;
use kangentic_ui_stores::monitor::Monitor;
use kangentic_ui_utils_board::board::activity_reason_start::ReasonStarts;
use kangentic_ui_utils_text::minute_clock::MinuteClock;
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;

use crate::open::TerminalsOthers;

/// The parts of a [`TerminalsPage`].
pub struct TerminalsParts {
    pub board_page: BoardPage,
    pub accounts: Accounts,
    pub monitor: Monitor,
    /// The same ones that the monitor and the sessions were made with.
    pub reasons: Rc<ReasonStarts>,
    /// The one clock whose minute every screen shows.
    pub minutes: Rc<MinuteClock>,
    /// `window.electronAPI.platform`: `win32`, `darwin` or `linux`.
    pub platform: &'static str,
    /// The find bars of this window. The icon that opens one is in a window's header.
    pub find_bars: TerminalFindRegistry,
    /// What crates own that are not ported yet.
    pub terminals: Rc<dyn TerminalsOthers>,
}

/// The app, as the terminals see it. A clone is the same one.
#[derive(Clone)]
pub struct TerminalsPage(Rc<Inner>);

struct Inner {
    parts: TerminalsParts,
    /// The task windows of the monitor that will open to be edited, by their anchors.
    open_for_edit: RefCell<HashSet<String>>,
}

impl PartialEq for TerminalsPage {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl TerminalsPage {
    #[must_use]
    pub fn new(parts: TerminalsParts) -> Self {
        Self(Rc::new(Inner {
            parts,
            open_for_edit: RefCell::default(),
        }))
    }

    #[must_use]
    pub fn accounts(&self) -> &Accounts {
        &self.0.parts.accounts
    }

    #[must_use]
    pub fn monitor(&self) -> &Monitor {
        &self.0.parts.monitor
    }

    #[must_use]
    pub fn reasons(&self) -> &Rc<ReasonStarts> {
        &self.0.parts.reasons
    }

    #[must_use]
    pub fn minutes(&self) -> &Rc<MinuteClock> {
        &self.0.parts.minutes
    }

    pub(crate) fn open_for_edit(&self, anchor: &str) {
        self.0.open_for_edit.borrow_mut().insert(anchor.to_owned());
    }

    /// Whether a window for `anchor` opens to be edited. The next one does not.
    pub(crate) fn take_open_for_edit(&self, anchor: &str) -> bool {
        self.0.open_for_edit.borrow_mut().remove(anchor)
    }

    #[must_use]
    pub fn platform(&self) -> &'static str {
        self.0.parts.platform
    }

    #[must_use]
    pub fn find_bars(&self) -> &TerminalFindRegistry {
        &self.0.parts.find_bars
    }

    /// What other crates own of the terminals. `others` is what they own of the board.
    #[must_use]
    pub fn terminals(&self) -> &Rc<dyn TerminalsOthers> {
        &self.0.parts.terminals
    }
}

impl Deref for TerminalsPage {
    type Target = BoardPage;

    fn deref(&self) -> &BoardPage {
        &self.0.parts.board_page
    }
}

/// Gives the page to every component below.
pub fn use_terminals_page_provider(page: impl FnOnce() -> TerminalsPage) -> TerminalsPage {
    use_context_provider(page)
}

#[must_use]
pub fn use_terminals_page() -> TerminalsPage {
    use_context::<TerminalsPage>()
}
