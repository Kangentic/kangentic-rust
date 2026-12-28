//! The Shell pane beside an agent's terminal: a plain shell in the same folder.

use kangentic_i18n::t;
use kangentic_shared_domain::sessions::find_live_shell_pane_session;
use kangentic_shared_types::{Session, ShellPaneOwner};

use super::Sessions;
use super::state::{PaneViewMode, SessionState};
use crate::Shared;
use crate::flow::Running;

/// The name a pane's state is kept under: the task's id, or the project and slot of a Command Terminal.
#[must_use]
pub fn shell_pane_entity_id(project_id: &str, owner: &ShellPaneOwner) -> String {
    match owner {
        ShellPaneOwner::Task { task_id } => task_id.clone(),
        ShellPaneOwner::CommandTerminal { slot } => format!("shell::{project_id}::{slot}"),
    }
}

/// The live shell of a pane.
#[must_use]
pub fn select_shell_pane_session<'a>(
    sessions: &'a [Shared<Session>],
    project_id: Option<&str>,
    owner: Option<&ShellPaneOwner>,
) -> Option<&'a Shared<Session>> {
    find_live_shell_pane_session(sessions, project_id.filter(|id| !id.is_empty())?, owner?)
}

/// Whether the pane shows: it is open, and its shell lives.
#[must_use]
pub fn select_shell_pane_open(
    state: &SessionState,
    project_id: Option<&str>,
    owner: &ShellPaneOwner,
) -> bool {
    let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
        return false;
    };
    state
        .shell_open_entities
        .contains(&shell_pane_entity_id(project_id, owner))
        && select_shell_pane_session(&state.sessions, Some(project_id), Some(owner)).is_some()
}

/// The sessions with a pane on screen, sorted. The original joins them to one text, so that a screen can
/// compare it.
#[must_use]
pub fn mounted_shell_pane_ids(state: &SessionState) -> Vec<String> {
    let mut ids: Vec<String> = state.mounted_shell_panes.keys().cloned().collect();
    ids.sort_by(|first, second| kangentic_shared_domain::js::compare_units(first, second));
    ids
}

impl SessionState {
    pub fn register_shell_pane_mount(&mut self, session_id: &str) {
        self.mounted_shell_panes
            .change(|panes| *panes.entry(session_id.to_owned()).or_default() += 1);
    }

    pub fn release_shell_pane_mount(&mut self, session_id: &str) {
        let Some(count) = self.mounted_shell_panes.get(session_id).copied() else {
            return;
        };
        self.mounted_shell_panes.change(|panes| {
            if count <= 1 {
                panes.shift_remove(session_id);
            } else {
                panes.insert(session_id.to_owned(), count - 1);
            }
        });
    }

    /// Opens or closes a pane. A closed one forgets that it filled the window.
    pub fn set_shell_open(&mut self, entity_id: &str, open: bool) {
        if self.shell_open_entities.contains(entity_id) == open {
            return;
        }
        self.shell_open_entities.change(|entities| {
            if open {
                entities.insert(entity_id.to_owned());
            } else {
                entities.shift_remove(entity_id);
            }
        });
        self.shell_view_mode.change(|modes| {
            if !open {
                modes.shift_remove(entity_id);
            }
        });
    }

    pub fn set_shell_view_mode(&mut self, entity_id: &str, mode: PaneViewMode) {
        let shown = self.shell_view_mode.get(entity_id).copied();
        if shown.unwrap_or(PaneViewMode::Split) != mode {
            self.shell_view_mode.change(|modes| {
                modes.insert(entity_id.to_owned(), mode);
            });
        }
    }
}

impl Sessions {
    /// Opens a pane, and starts its shell when it has none. Gives back whether there is a shell.
    pub fn show_shell(&self, project_id: &str, owner: &ShellPaneOwner) -> Running<bool> {
        let (sessions, project_id, owner) = (self.clone(), project_id.to_owned(), owner.clone());
        self.start(async move {
            let entity_id = shell_pane_entity_id(&project_id, &owner);
            let existing = select_shell_pane_session(
                &sessions.get().sessions,
                Some(&project_id),
                Some(&owner),
            )
            .map(|session| session.id.clone());
            if let Some(existing) = &existing {
                sessions.window().claim_arrival_focus(existing);
            }
            sessions.set(|state| state.set_shell_open(&entity_id, true));
            if existing.is_some() {
                return true;
            }
            let started = sessions.window().start_shell(&project_id, &owner);
            match started.await {
                Ok(session) => {
                    // The pane may have been closed while the shell started.
                    if sessions.get().shell_open_entities.contains(&entity_id) {
                        sessions.window().claim_arrival_focus(&session.id);
                    }
                    sessions.window().upsert_session(&Shared::new(session));
                    true
                }
                Err(error) => {
                    sessions.set(|state| state.set_shell_open(&entity_id, false));
                    sessions
                        .window()
                        .toast_failure(t!("Couldn't start shell"), &error, Some(""));
                    false
                }
            }
        })
    }
}
