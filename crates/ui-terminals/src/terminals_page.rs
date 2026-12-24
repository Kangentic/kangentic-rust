//! What the terminals and the monitor need of the rest of the app.
//!
//! Whoever draws them hands one [`TerminalsPage`] over with [`use_terminals_page_provider`]. It holds the board's
//! page, whose fields it shows as its own. The state of the board and of the sessions is read from `BOARD` and
//! `SESSIONS`.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_helpers_text::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_stores::accounts::Accounts;

use crate::open::TerminalsOthers;

/// The parts of a [`TerminalsPage`].
pub struct TerminalsParts {
    pub board_page: BoardPage,
    pub accounts: Accounts,
    /// `window.electronAPI.platform`: `win32`, `darwin` or `linux`.
    pub platform: &'static str,
    /// The find bars of this window. The icon that opens one is in a window's header.
    pub find_bars: TerminalFindRegistry,
    /// What crates own that are not ported yet.
    pub terminals: Rc<dyn TerminalsOthers>,
}

/// The app, as the terminals see it. A clone is the same one.
#[derive(Clone)]
pub struct TerminalsPage(Rc<TerminalsParts>);

impl PartialEq for TerminalsPage {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl TerminalsPage {
    #[must_use]
    pub fn new(parts: TerminalsParts) -> Self {
        Self(Rc::new(parts))
    }

    #[must_use]
    pub fn accounts(&self) -> &Accounts {
        &self.0.accounts
    }

    #[must_use]
    pub fn platform(&self) -> &'static str {
        self.0.platform
    }

    #[must_use]
    pub fn find_bars(&self) -> &TerminalFindRegistry {
        &self.0.find_bars
    }

    /// What other crates own of the terminals. `others` is what they own of the board.
    #[must_use]
    pub fn terminals(&self) -> &Rc<dyn TerminalsOthers> {
        &self.0.terminals
    }
}

impl Deref for TerminalsPage {
    type Target = BoardPage;

    fn deref(&self) -> &BoardPage {
        &self.0.board_page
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
