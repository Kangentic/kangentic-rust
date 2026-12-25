//! The pages: the connection each has to the terminals, and what each shows.

use std::cell::RefCell;
use std::collections::HashSet;

use super::AppSessions;

/// The pages that something is kept for, until each goes.
#[derive(Default)]
pub(super) struct WatchedPages(RefCell<HashSet<u64>>);

impl AppSessions {
    fn watch(&self, page: u64) {
        self.pages.0.borrow_mut().insert(page);
    }

    /// The page was closed, or its process ended: `destroyed` and `render-process-gone`. Whoever has the windows
    /// tells it of every page.
    pub fn page_left(&self, page: u64) {
        if self.pages.0.borrow_mut().remove(&page) {
            self.parts.sessions.clear_focused(page);
            self.parts.sessions.page_disconnected(page);
        }
    }

    /// `IPC.PTY_PORT_REQUEST`: gives a page a connection to the terminals.
    pub fn connect_page(&self, page: u64) {
        let ports = &self.parts.ports;
        if !ports.is_there(page) {
            return;
        }
        if let Err(error) = ports.post(page) {
            tracing::warn!("[pty-port] could not hand renderer {page} its port: {error}");
            if ports.is_there(page) {
                ports.report_failure();
            }
            return;
        }
        self.parts.sessions.page_connected(page);
        self.watch(page);
    }

    /// `renderer-ports-lost`: the terminals' process started again.
    pub(super) fn connect_again(&self, pages: &[u64]) {
        for page in pages {
            self.connect_page(*page);
        }
    }

    /// `IPC.SESSION_SET_FOCUSED`: the sessions a page shows, whose news no longer wait.
    pub fn set_focused(&self, session_ids: &[String], page: u64) {
        self.parts.sessions.set_focused(session_ids, page);
        self.watch(page);
        self.push_held_back();
    }

    /// `IPC.SESSION_SET_MOUNTED`: the sessions a page has a terminal for.
    pub fn set_mounted(&self, session_ids: &[String], page: u64) {
        self.parts.sessions.set_mounted(session_ids, page);
        self.watch(page);
    }
}
