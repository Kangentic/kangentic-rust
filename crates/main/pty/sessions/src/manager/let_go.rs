//! Terminals on SSH hosts that no session uses any more and that were not heard to have exited.
//!
//! A pause or a kill lets go of its terminal at once, and the host ends it later or never. One that lives on holds the
//! next start of its task, so whoever settles that start asks here what was let go, and ends it.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_pty_host::client::remote_pty::RemotePty;
use kangentic_pty_lifecycle::lifecycle::pty_kill::safe_kill_pty;
use kangentic_pty_lifecycle::pty_handle::{PtyHandle, PtyId};
use kangentic_pty_lifecycle::remote_sessions::LetGoTerminal;

use super::SessionManager;

/// How long a terminal its host says is gone has for its own exit to come, behind the session's last hook records.
const GONE_TERMINAL_EXIT_WAIT: Duration = Duration::from_secs(2);

impl SessionManager {
    /// `letGoRemoteTerminals(hostId)`, by session, with what is known of their end.
    #[must_use]
    pub fn let_go_remote_terminals(&self, host_id: &str) -> IndexMap<String, LetGoTerminal> {
        let let_go = self.let_go_remote_ptys(host_id).into_iter();
        let_go
            .map(|pty| {
                let terminal = LetGoTerminal {
                    kill_sent_at_ms: pty.kill_sent_at_ms(),
                    parked: self.deferred_kills.is_parked(pty.pty_id()),
                };
                (pty.session_id().to_owned(), terminal)
            })
            .collect()
    }

    /// No row has such a terminal, and no start and no return of its session is under way, whose terminal is there
    /// before the row has it. A session with a newer terminal does not count either: the host is told to end a session,
    /// and would end that one.
    fn let_go_remote_ptys(&self, host_id: &str) -> Vec<Rc<RemotePty>> {
        let mut live = self.parts.host.live_remote_ptys_of(host_id);
        if live.is_empty() {
            return live;
        }
        let rows = self.registry.values();
        let in_use: HashSet<PtyId> = rows
            .iter()
            .filter_map(|row| row.pty.borrow().as_ref().map(|pty| pty.pty_id()))
            .collect();
        live.retain(|pty| {
            let session_id = pty.session_id();
            let row = self.registry.get(session_id);
            let is_starting = self
                .in_flight_spawn(session_id)
                .is_some_and(|spawn| !spawn.is_let_go());
            !in_use.contains(&pty.pty_id())
                && row.is_none_or(|row| row.pty.borrow().is_none())
                && !is_starting
                && !self.adoptions.borrow().contains_key(session_id)
        });
        live
    }

    /// `killLetGoRemoteTerminal(hostId, sessionId)`: sends the ordinary kill to one that was let go of without it. One
    /// that still has time to exit by itself is left alone.
    pub fn kill_let_go_remote_terminal(&self, host_id: &str, session_id: &str) {
        for pty in self.let_go_remote_ptys(host_id) {
            if pty.session_id() == session_id && !self.deferred_kills.is_parked(pty.pty_id()) {
                safe_kill_pty(&*pty);
            }
        }
    }

    /// `settleGoneRemoteTerminal(hostId, sessionId, exitCode)`: the host says that one is gone. It ends here when its
    /// own exit does not come in [`GONE_TERMINAL_EXIT_WAIT`]. The host counts a terminal as gone before it sends the
    /// exit, and an end ahead of the session's last hook records would lose them.
    pub fn settle_gone_remote_terminal(
        &self,
        host_id: &str,
        session_id: &str,
        exit_code: Option<i64>,
    ) {
        for pty in self.let_go_remote_ptys(host_id) {
            let pty_id = pty.pty_id();
            let is_waiting = self.gone_terminal_timers.borrow().contains_key(&pty_id);
            if pty.session_id() != session_id || is_waiting {
                continue;
            }
            let host_id = host_id.to_owned();
            let timer = self.after(GONE_TERMINAL_EXIT_WAIT, move |manager| {
                manager.gone_terminal_timers.borrow_mut().remove(&pty_id);
                // Not one that has exited since, or that a session uses again.
                let mut let_go = manager.let_go_remote_ptys(&host_id).into_iter();
                if let Some(pty) = let_go.find(|pty| pty.pty_id() == pty_id) {
                    manager.parts.host.settle_gone_remote_pty(&pty, exit_code);
                }
            });
            self.gone_terminal_timers.borrow_mut().insert(pty_id, timer);
        }
    }
}
