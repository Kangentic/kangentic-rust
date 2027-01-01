//! Taking sessions out of the app: one, a task's, a Command Terminal or a shell pane.

use std::rc::Rc;

use futures_util::future::join_all;
use kangentic_pty_host::protocol::HostCommand;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::dispose_adapter_attachment;
use kangentic_shared_domain::sessions::{
    find_live_shell_pane_session, is_command_terminal_session, is_shell_pane_session,
};
use kangentic_shared_types::{Session, SessionStatus, ShellPaneOwner};

use super::SessionManager;
use crate::events::ManagerEvent;
use crate::registry::{ManagedSession, SuspendedPlaceholderInput};
use crate::turns::{Answer, begin, settled};

/// How a Command Terminal ends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EndCommandTerminal {
    /// Its agent gets no time to exit by itself.
    pub immediate: bool,
    /// Another one starts in its slot.
    pub respawn: bool,
}

/// What came of `endCommandTerminal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommandTerminalEnd {
    Ended,
    NotFound,
    NotCommandTerminal,
}

impl SessionManager {
    /// `path.join(commandCwd, '.kangentic', 'sessions', id)`
    fn command_terminal_directory(&self, session: &ManagedSession) -> String {
        let parts = [&session.command_cwd, ".kangentic", "sessions", &session.id];
        self.parts.platform.join(&parts)
    }

    fn remove_directory(&self, directory: String) -> impl Future<Output = ()> + 'static {
        let removed = self
            .parts
            .main
            .with_files(move |files| files.remove_tree(&directory));
        async move {
            // The session is over, and what is left of its folder only costs its space.
            let _ = removed.await;
        }
    }

    fn emit_removed(&self, session: &ManagedSession) {
        self.emit(&ManagerEvent::SessionRemoved {
            session_id: session.id.clone(),
            session: Box::new(session.to_session()),
        });
    }

    /// `remove(sessionId)`: ends it, tells of its last state, and forgets it.
    pub fn remove(&self, session_id: &str) {
        let session = self.registry.get(session_id);
        self.session_ids.remove_session(session_id);
        if let Some(session) = &session {
            dispose_adapter_attachment(&**session);
        }
        self.kill(session_id);
        self.session_files.detach_and_delete(session_id);
        if let Some(session) = &session {
            self.emit_removed(session);
        }
        self.registry.delete(session_id);
        // The exit of a terminal that still ends on a host removes the session there. Without it an older program of
        // the host would let a second agent of the task start beside this one. An app that quits before that exit
        // never sends the removal, and the host keeps the ended session's output until its program starts again.
        let at_exit = session.as_ref();
        let at_exit = at_exit.filter(|_| self.parts.host.has_live_remote_pty(session_id));
        if let Some(session) = at_exit {
            session.remove_from_host_at_exit.set(true);
        } else {
            self.remove_from_host(session_id);
        }
        self.clear_session_caches(session_id);
        // One that still runs stays hidden until its exit.
        if session.is_none_or(|session| session.status.get() != SessionStatus::Running) {
            self.hidden.borrow_mut().remove(session_id);
        }
    }

    fn remove_from_host(&self, session_id: &str) {
        self.post(HostCommand::RemoveSession {
            session_id: session_id.to_owned(),
        });
    }

    fn clear_session_caches(&self, session_id: &str) {
        self.telemetry.remove_session(session_id);
        self.first_output.remove_session(session_id);
        self.in_alt_screen.borrow_mut().remove(session_id);
        self.bracketed_paste.borrow_mut().remove(session_id);
        self.input_in_alternate_screen
            .borrow_mut()
            .remove(session_id);
        self.took_prompt.borrow_mut().remove(session_id);
        self.buffer_cols.borrow_mut().remove(session_id);
        self.forget_anchors(session_id);
        self.cancel_agent_end(session_id);
    }

    /// `listShellPanes(owner, projectId)`
    #[must_use]
    pub fn shell_panes(
        &self,
        owner: &ShellPaneOwner,
        project_id: Option<&str>,
    ) -> Vec<Rc<ManagedSession>> {
        let mut sessions = self.registry.values();
        sessions.retain(|session| {
            session.shell_for.as_ref() == Some(owner)
                && project_id.is_none_or(|project_id| session.project_id == project_id)
        });
        sessions
    }

    #[must_use]
    pub fn shell_panes_of_task(&self, task_id: &str) -> Vec<Rc<ManagedSession>> {
        let owner = ShellPaneOwner::Task {
            task_id: task_id.to_owned(),
        };
        self.shell_panes(&owner, None)
    }

    #[must_use]
    pub fn live_shell_pane(&self, project_id: &str, owner: &ShellPaneOwner) -> Option<Session> {
        let sessions = self.registry.list_sessions();
        find_live_shell_pane_session(&sessions, project_id, owner).cloned()
    }

    /// `endShellPane(sessionId)`: done once its shell is gone.
    pub fn end_shell_pane(&self, session_id: &str) -> Answer<()> {
        let session = self.registry.get(session_id);
        if session.is_none_or(|session| !is_shell_pane_session(&*session)) {
            return settled(());
        }
        let exited = self.await_row_exit(session_id);
        self.remove(session_id);
        exited
    }

    /// `killByTaskId(taskId)`
    pub fn kill_by_task_id(&self, task_id: &str) {
        self.cancel_task_spawns_in_flight(task_id);
        for session in self.registry.list_by_task_id(task_id) {
            self.kill(&session.id);
        }
    }

    /// `removeByTaskId(taskId, options)`: done once every terminal of the task is gone, one that was still
    /// starting included.
    pub fn remove_by_task_id(&self, task_id: &str, keep_shell_panes: bool) -> Answer<()> {
        self.cancel_task_spawns_in_flight(task_id);
        self.stopped_tasks.borrow_mut().remove(task_id);
        let mut exits = Vec::new();
        for session in self.registry.list_by_task_id(task_id) {
            exits.push(self.await_row_exit(&session.id));
            self.remove(&session.id);
        }
        if !keep_shell_panes {
            for shell in self.shell_panes_of_task(task_id) {
                exits.push(self.await_row_exit(&shell.id));
                self.remove(&shell.id);
            }
        }
        // A removal can have let another start go.
        self.cancel_task_spawns_in_flight(task_id);
        let settled = self.await_spawns_settled(self.in_flight_spawns_of(task_id));
        begin(&self.parts.main, async move {
            futures_util::future::join(settled, join_all(exits)).await;
        })
    }

    /// `announceSessionEnded(sessionId)`
    pub fn announce_session_ended(&self, session_id: &str) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        if session.is_live() {
            session.status.set(SessionStatus::Exited);
            if session.exit_code.get().is_none() {
                session.exit_code.set(Some(-1));
            }
        }
        self.session_changed(&session);
    }

    /// `endCommandTerminal(sessionId, options)`
    pub fn end_command_terminal(
        &self,
        session_id: &str,
        options: EndCommandTerminal,
    ) -> CommandTerminalEnd {
        let Some(session) = self.registry.get(session_id) else {
            return CommandTerminalEnd::NotFound;
        };
        if !is_command_terminal_session(&*session) {
            return CommandTerminalEnd::NotCommandTerminal;
        }
        session.command_terminal_respawn.set(options.respawn);
        let directory = self.command_terminal_directory(&session);
        if options.immediate {
            self.kill_now(session_id);
        } else {
            self.kill(session_id);
        }
        let exited = self.await_exit(session_id);
        self.session_files.detach_preserving_files(session_id);
        self.remove(session_id);
        let this = self.this.clone();
        self.parts.main.spawn(async move {
            exited.await;
            if let Some(manager) = this.upgrade() {
                manager.remove_directory(directory).await;
            }
        });
        CommandTerminalEnd::Ended
    }

    pub(super) fn end_command_terminal_after_exit(&self, session_id: &str) {
        let session = self.registry.get(session_id);
        let session = session.filter(|session| is_command_terminal_session(&**session));
        if let Some(session) = session.filter(|_| !self.is_shutting_down()) {
            let directory = self.command_terminal_directory(&session);
            self.remove(session_id);
            self.parts.main.spawn(self.remove_directory(directory));
        }
    }

    pub(super) fn end_shell_pane_after_exit(&self, session_id: &str) {
        let session = self.registry.get(session_id);
        let is_shell_pane = session.is_some_and(|session| is_shell_pane_session(&*session));
        if is_shell_pane && !self.is_shutting_down() {
            self.remove(session_id);
        }
    }

    /// `registerSuspendedPlaceholder(input)`: a row for a paused task. `None` when the task has a row already
    /// that did not exit.
    pub fn register_suspended_placeholder(
        &self,
        input: SuspendedPlaceholderInput,
    ) -> Option<Session> {
        let mut exited = self.registry.list_by_task_id(&input.task_id);
        exited.retain(|row| row.status.get() == SessionStatus::Exited);
        let session = self
            .registry
            .register_suspended_placeholder(input, self.now())?;
        for row in exited {
            self.session_ids.remove_session(&row.id);
            dispose_adapter_attachment(&*row);
            self.session_files.remove_session(&row.id);
            self.remove_from_host(&row.id);
            self.clear_session_caches(&row.id);
            self.emit_removed(&row);
        }
        self.session_changed(&session);
        Some(session.to_session())
    }
}
