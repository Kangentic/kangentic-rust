//! The browser panes of the window's program, as the core sees them.
//!
//! A pane lives in the program that has the windows, and what drives it lives in the core, which outlives that program.
//! [`RemotePanes`] is the core's end: a [`PaneSystem`](kangentic_browser_pane::PaneSystem) like any other, whose calls
//! go over a line. [`PaneServer`] is the window's end. It gives the calls to the real panes, whichever browser draws
//! them, and sends back what they say.
//!
//! - **To the window** goes one [`PaneAsk`] after another, in the order of the calls.
//! - **To the core** goes one [`PaneNews`] after another. The next one leaves once the last is answered, so everything
//!   arrives in its order: events, the answers of the page, and the questions that the page waits for. The decisions
//!   are the answer to the news.
//!
//! In that program a [`WindowHandle`](kangentic_browser_pane::WindowHandle) is the system's own. Over the line it is
//! the number of a window's page, and [`MAIN_WINDOW`] is the main one.

mod remote;
mod server;
mod wire;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use remote::{Line, RemotePanes};
pub use server::{Back, OwnPages, PaneServer, Saying, Windows};
pub use wire::{
    Decision, MAIN_WINDOW, PaneAct, PaneAsk, PaneAsked, PaneNews, Said, window_of_page,
};

/// Nothing under the locks of this crate can be left half written, so a poisoned one is still good.
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
