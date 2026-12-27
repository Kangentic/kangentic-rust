//! The shell that is opened before a Command Terminal is asked for. It has no row, so nobody sees it before a session
//! takes it.

use std::rc::Rc;

use kangentic_pty_host::protocol::HostEvent;
use kangentic_pty_output::process_tag::tag::parse_wsl_shell_spec;

use super::{SessionManager, StartError, StartInput};

/// The session of something the host tells only once, or only when it changes. A session that takes the shell later has
/// to hear it then.
fn told_once(event: &HostEvent) -> Option<&str> {
    match event {
        HostEvent::FirstOutput { session_id, .. }
        | HostEvent::AltScreen { session_id, .. }
        | HostEvent::PasteMode { session_id, .. } => Some(session_id),
        _ => None,
    }
}

impl SessionManager {
    /// Opens the shell that this start would open, and types nothing. A start with the same id gets it when it still
    /// asks for the same shell. One that nobody takes ends by itself.
    ///
    /// # Errors
    /// When the start itself would be refused.
    pub async fn open_ready_shell(&self, start: StartInput) -> Result<(), StartError> {
        let shell = start.input.shell.as_deref();
        let is_elsewhere =
            start.input.remote.is_some() || shell.is_some_and(|shell| parse_wsl_shell_spec(shell).is_some());
        if self.is_shutting_down() || is_elsewhere {
            return Ok(());
        }
        let params = self.spawn_flow().params_ahead(&start.request()).await?;
        // The app can have begun to quit meanwhile.
        if self.is_shutting_down() {
            return Ok(());
        }
        {
            let mut events = self.ready_events.borrow_mut();
            events.retain(|session_id, _| self.in_flight_spawn(session_id).is_some());
            events.insert(params.session_id.clone(), Vec::new());
        }
        self.ready.open(params);
        Ok(())
    }

    /// Whether the shell for this session still waits.
    #[must_use]
    pub fn is_shell_ready(&self, session_id: &str) -> bool {
        self.ready.is_ready(session_id)
    }

    /// Ends the shell that waits, if there is one.
    pub fn end_ready_shell(&self) {
        self.ready.end();
    }

    /// Keeps what the host tells once of a shell that no session has yet. Whether it was kept.
    pub(super) fn keep_for_ready_shell(&self, event: &HostEvent) -> bool {
        let Some(session_id) = told_once(event) else {
            return false;
        };
        if self.registry.has(session_id) {
            return false;
        }
        let mut events = self.ready_events.borrow_mut();
        let kept = events.get_mut(session_id);
        kept.map(|kept| kept.push(event.clone())).is_some()
    }

    /// Tells a session that got the shell what the host said of it before.
    pub(super) fn hear_ready_shell(self: &Rc<Self>, session_id: &str) {
        let events = self.ready_events.borrow_mut().remove(session_id);
        if self.ready.was_taken_by(session_id) {
            for event in events.into_iter().flatten() {
                self.handle_host_event(event);
            }
        }
    }
}
