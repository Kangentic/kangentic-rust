//! The Command Terminal: up to four agents per project that belong to no task, each in a slot of the panel.

use std::cell::RefCell;
use std::collections::HashMap;

use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::activity_engine::{is_active, requires_user_interaction};
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{
    ActivityState, Number, Session, SessionInjectSettingsInput, SessionInjectSettingsResult,
    SessionStatus, SpawnTransientSessionInput, SpawnTransientSessionResult,
};
use serde::Serialize;

use super::Sessions;
use super::session_index::remove_sessions;
use super::state::{
    CommandTerminalPromptLaunch, CommandTerminalResume, CommandTerminalReveal,
    CommandTerminalWindowAction, RequestedWindowAction, SessionState, TransientSessionEntry,
};
use crate::flow::Running;
use crate::window::{Toast, ToastVariant};
use crate::{ById, Shared};

/// The projects whose branch is being read, and whether to read it once more afterwards.
pub(super) type HeadRefreshes = RefCell<HashMap<String, bool>>;

/// The name of a slot of a project's panel, in every map of the Command Terminal.
#[must_use]
pub fn transient_key(project_id: &str, slot: &str) -> String {
    format!("{project_id}::{slot}")
}

#[must_use]
pub fn build_transient_session_entry(
    project_id: &str,
    slot: &str,
    session: &Session,
) -> TransientSessionEntry {
    TransientSessionEntry {
        project_id: project_id.to_owned(),
        slot: slot.to_owned(),
        session_id: session.id.clone(),
        branch: session.command_terminal_branch.clone().flatten(),
    }
}

/// The slots of a project with a terminal that has not ended.
#[must_use]
pub fn select_live_command_terminal_slots(
    sessions: &[Shared<Session>],
    project_id: Option<&str>,
) -> IndexSet<String> {
    let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
        return IndexSet::new();
    };
    sessions
        .iter()
        .filter(|session| {
            is_command_terminal_session(*session)
                && session.project_id == project_id
                && session.status != SessionStatus::Exited
        })
        .filter_map(|session| session.command_terminal_slot.clone().flatten())
        .filter(|slot| !slot.is_empty())
        .collect()
}

/// The sessions of a project's panel.
#[must_use]
pub fn select_current_project_transient_session_ids(
    transient_sessions: &IndexMap<String, Shared<TransientSessionEntry>>,
    project_id: Option<&str>,
) -> Vec<String> {
    let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
        return Vec::new();
    };
    transient_sessions
        .values()
        .filter(|entry| entry.project_id == project_id)
        .map(|entry| entry.session_id.clone())
        .collect()
}

/// How the panel's icon looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandTerminalTone {
    #[default]
    Rest,
    Thinking,
    Idle,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct CommandTerminalSummary {
    pub count: usize,
    pub tone: CommandTerminalTone,
}

/// How many of a project's Command Terminals run, and whether one works or waits for the person.
#[must_use]
pub fn select_command_terminal_summary(
    sessions: &[Shared<Session>],
    session_activity: &IndexMap<String, ActivityState>,
    project_id: Option<&str>,
) -> CommandTerminalSummary {
    let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
        return CommandTerminalSummary::default();
    };
    let running: Vec<Option<ActivityState>> = sessions
        .iter()
        .filter(|session| {
            is_command_terminal_session(*session)
                && session.status == SessionStatus::Running
                && session.project_id == project_id
        })
        .map(|session| session_activity.get(&session.id).copied())
        .collect();
    let tone = if running.iter().any(|activity| is_active(*activity)) {
        CommandTerminalTone::Thinking
    } else if running
        .iter()
        .any(|activity| requires_user_interaction(*activity))
    {
        CommandTerminalTone::Idle
    } else {
        CommandTerminalTone::Rest
    };
    CommandTerminalSummary {
        count: running.len(),
        tone,
    }
}

/// Forgets what waits for a slot of this project that has no window.
fn drop_orphaned_slots<T: Clone>(
    pending: &mut ById<T>,
    project_id: &str,
    window_slots: &IndexSet<String>,
) {
    let prefix = transient_key(project_id, "");
    let is_kept = |key: &str| {
        key.strip_prefix(&prefix)
            .is_none_or(|slot| window_slots.contains(slot))
    };
    if !pending.keys().all(|key| is_kept(key)) {
        pending.change(|pending| pending.retain(|key, _| is_kept(key)));
    }
}

impl SessionState {
    pub fn request_hide_command_bar(&mut self) {
        self.command_bar_hide_nonce += 1;
    }

    /// Asks the window of a slot to take up an ended conversation.
    pub fn request_command_terminal_resume(
        &mut self,
        project_id: &str,
        slot: &str,
        agent_session_id: &str,
    ) {
        let key = transient_key(project_id, slot);
        let nonce = self
            .pending_command_terminal_resumes
            .get(&key)
            .map_or(1, |pending| pending.nonce + 1);
        self.pending_command_terminal_resumes.change(|pending| {
            pending.insert(
                key,
                Shared::new(CommandTerminalResume {
                    agent_session_id: agent_session_id.to_owned(),
                    nonce,
                }),
            );
        });
    }

    pub fn drop_command_terminal_resumes_except(
        &mut self,
        project_id: &str,
        window_slots: &IndexSet<String>,
    ) {
        drop_orphaned_slots(
            &mut self.pending_command_terminal_resumes,
            project_id,
            window_slots,
        );
    }

    /// Asks for a new terminal that starts with a saved prompt.
    pub fn request_command_terminal_prompt_launch(&mut self, project_id: &str, prompt_id: &str) {
        self.command_terminal_prompt_launches.change(|launches| {
            launches.push(Shared::new(CommandTerminalPromptLaunch {
                project_id: project_id.to_owned(),
                prompt_id: prompt_id.to_owned(),
            }));
        });
    }

    pub fn request_command_terminal_prompt(
        &mut self,
        project_id: &str,
        slot: &str,
        prompt_id: &str,
    ) {
        self.pending_command_terminal_prompts.change(|pending| {
            pending.insert(transient_key(project_id, slot), prompt_id.to_owned());
        });
    }

    pub fn drop_command_terminal_prompts_except(
        &mut self,
        project_id: &str,
        window_slots: &IndexSet<String>,
    ) {
        drop_orphaned_slots(
            &mut self.pending_command_terminal_prompts,
            project_id,
            window_slots,
        );
    }

    pub fn request_command_terminal_window_action(
        &mut self,
        project_id: &str,
        slot: &str,
        action: CommandTerminalWindowAction,
    ) {
        let key = transient_key(project_id, slot);
        let nonce = self
            .pending_command_terminal_window_actions
            .get(&key)
            .map_or(1, |pending| pending.nonce + 1);
        self.pending_command_terminal_window_actions
            .change(|pending| {
                pending.insert(key, Shared::new(RequestedWindowAction { action, nonce }));
            });
    }

    /// Puts a session that runs already in a slot.
    pub fn adopt_transient_session(&mut self, project_id: &str, slot: &str, session: &Session) {
        self.transient_sessions.change(|entries| {
            entries.insert(
                transient_key(project_id, slot),
                Shared::new(build_transient_session_entry(project_id, slot, session)),
            );
        });
    }

    pub fn clear_command_terminal_reveal(&mut self, session_id: &str) {
        if self
            .command_terminal_reveal
            .as_ref()
            .is_some_and(|reveal| reveal.session_id == session_id)
        {
            self.command_terminal_reveal = None;
        }
    }

    /// Takes a Command Terminal's session out of its slot and out of the state.
    pub fn clear_transient_session_by_id(&mut self, session_id: &str) {
        remove_sessions(self, &[session_id.to_owned()]);
        self.transient_sessions.change(|entries| {
            if let Some(index) = entries
                .values()
                .position(|entry| entry.session_id == session_id)
            {
                entries.shift_remove_index(index);
            }
        });
    }
}

/// How a new Command Terminal starts.
#[derive(Default)]
pub struct TransientSpawnOptions {
    pub branch: Option<String>,
    /// The size of the terminal, in columns and rows.
    pub grid: Option<(Number, Number)>,
    pub resume_agent_session_id: Option<String>,
    pub board_prompt_id: Option<String>,
    /// Whether the window that asked wants something else by now. Then it stores nothing.
    pub has_moved_on: Option<Box<dyn Fn() -> bool>>,
}

/// Why no Command Terminal started.
#[derive(Debug, thiserror::Error)]
pub enum TransientSpawnError {
    #[error(transparent)]
    Refused(#[from] RefusalError),
    #[error("{}", .0.message)]
    Failed(CaughtError),
}

/// What became of a request to end a Command Terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransientKillOutcome {
    Killed,
    NoSession,
    Failed,
}

impl Sessions {
    /// Starts an agent in a slot of the open project's panel.
    pub fn spawn_transient_session(
        &self,
        slot: &str,
        options: TransientSpawnOptions,
    ) -> Running<Result<SpawnTransientSessionResult, TransientSpawnError>> {
        let (sessions, slot) = (self.clone(), slot.to_owned());
        self.start(async move {
            let Some(project_id) = sessions.window().current_project_id() else {
                return Err(RefusalError::new(t!("No project is currently open")).into());
            };
            let has_text = |text: &String| !text.is_empty();
            let answer = sessions
                .window()
                .spawn_transient(SpawnTransientSessionInput {
                    project_id: project_id.clone(),
                    slot: Some(slot.clone()),
                    branch: options.branch,
                    cols: options.grid.map(|(columns, _)| columns),
                    rows: options.grid.map(|(_, rows)| rows),
                    resume_agent_session_id: options.resume_agent_session_id.filter(has_text),
                    board_prompt_id: options.board_prompt_id.filter(has_text),
                });
            let result = answer.await.map_err(TransientSpawnError::Failed)?;
            if options
                .has_moved_on
                .is_some_and(|has_moved_on| has_moved_on())
            {
                return Ok(result);
            }
            sessions
                .window()
                .upsert_session(&Shared::new(result.session.clone()));
            sessions.set(|state| {
                state.transient_sessions.change(|entries| {
                    entries.insert(
                        transient_key(&project_id, &slot),
                        Shared::new(TransientSessionEntry {
                            project_id: project_id.clone(),
                            slot: slot.clone(),
                            session_id: result.session.id.clone(),
                            branch: Some(result.branch.clone()),
                        }),
                    );
                });
            });
            Ok(result)
        })
    }

    /// The conversation a slot's window should take up, once.
    #[must_use]
    pub fn take_command_terminal_resume(&self, project_id: &str, slot: &str) -> Option<String> {
        let key = transient_key(project_id, slot);
        let pending = self
            .get()
            .pending_command_terminal_resumes
            .get(&key)
            .cloned()?;
        self.set(|state| {
            state.pending_command_terminal_resumes.change(|pending| {
                pending.shift_remove(&key);
            });
        });
        Some(pending.agent_session_id.clone())
    }

    /// The next prompt that wants a new terminal, once. Of any project when `project_id` is `None`.
    #[must_use]
    pub fn take_command_terminal_prompt_launch(
        &self,
        project_id: Option<&str>,
    ) -> Option<Shared<CommandTerminalPromptLaunch>> {
        let launches = self.get().command_terminal_prompt_launches.clone();
        let taken = launches
            .iter()
            .find(|launch| project_id.is_none_or(|project_id| launch.project_id == project_id))?;
        self.set(|state| {
            state.command_terminal_prompt_launches = Shared::new(
                launches
                    .iter()
                    .filter(|launch| *launch != taken)
                    .cloned()
                    .collect(),
            );
        });
        Some(taken.clone())
    }

    /// The saved prompt a slot's new terminal should start with, once.
    #[must_use]
    pub fn take_command_terminal_prompt(&self, project_id: &str, slot: &str) -> Option<String> {
        let key = transient_key(project_id, slot);
        let prompt_id = self
            .get()
            .pending_command_terminal_prompts
            .get(&key)
            .filter(|prompt_id| !prompt_id.is_empty())
            .cloned()?;
        self.set(|state| {
            state.pending_command_terminal_prompts.change(|pending| {
                pending.shift_remove(&key);
            });
        });
        Some(prompt_id)
    }

    /// What the rail asked a slot's window to do, once.
    #[must_use]
    pub fn take_command_terminal_window_action(
        &self,
        project_id: &str,
        slot: &str,
    ) -> Option<CommandTerminalWindowAction> {
        let key = transient_key(project_id, slot);
        let action = self
            .get()
            .pending_command_terminal_window_actions
            .get(&key)
            .map(|pending| pending.action)?;
        self.set(|state| {
            state
                .pending_command_terminal_window_actions
                .change(|pending| {
                    pending.shift_remove(&key);
                });
        });
        Some(action)
    }

    /// Brings a Command Terminal to the front, one this window may not know yet.
    pub fn request_command_terminal_reveal(&self, session: &Shared<Session>) {
        let Some(slot) = session
            .command_terminal_slot
            .clone()
            .flatten()
            .filter(|slot| !slot.is_empty())
        else {
            return;
        };
        self.window().upsert_session(session);
        self.set(|state| {
            state.adopt_transient_session(&session.project_id, &slot, session);
            state.command_terminal_reveal = Some(Shared::new(CommandTerminalReveal {
                project_id: session.project_id.clone(),
                session_id: session.id.clone(),
            }));
        });
    }

    /// Ends the terminal in a slot. It leaves the state before the main process answers.
    pub fn kill_transient_session_by_slot(
        &self,
        project_id: &str,
        slot: &str,
        respawn: bool,
    ) -> Running<TransientKillOutcome> {
        let (sessions, key) = (self.clone(), transient_key(project_id, slot));
        self.start(async move {
            let Some(entry) = sessions.get().transient_sessions.get(&key).cloned() else {
                return TransientKillOutcome::NoSession;
            };
            sessions.set(|state| state.clear_transient_session_by_id(&entry.session_id));
            match sessions
                .window()
                .kill_transient(&entry.session_id, respawn)
                .await
            {
                Ok(()) => TransientKillOutcome::Killed,
                Err(_) => TransientKillOutcome::Failed,
            }
        })
    }

    /// Ends every Command Terminal of a project, one after the other.
    pub fn kill_transient_session_for_project(&self, project_id: &str) -> Running<()> {
        let (sessions, project_id) = (self.clone(), project_id.to_owned());
        self.start(async move {
            let session_ids = select_current_project_transient_session_ids(
                &sessions.get().transient_sessions,
                Some(&project_id),
            );
            if session_ids.is_empty() {
                return;
            }
            for session_id in &session_ids {
                // One that is gone already is no reason to keep the others.
                let _ = sessions.window().kill_transient(session_id, false).await;
            }
            sessions.set(|state| {
                remove_sessions(state, &session_ids);
                state
                    .transient_sessions
                    .change(|entries| entries.retain(|_, entry| entry.project_id != project_id));
            });
        })
    }

    /// Reads which branch the project's folder is on, for the title of its terminals.
    ///
    /// A call while one is under way makes that one read again, because the branch may have changed since.
    pub fn refresh_transient_branches_from_head(
        &self,
        project_id: &str,
        project_path: &str,
    ) -> Running<()> {
        let (sessions, project_id, project_path) =
            (self.clone(), project_id.to_owned(), project_path.to_owned());
        self.start(async move {
            let has_entry = sessions
                .get()
                .transient_sessions
                .values()
                .any(|entry| entry.project_id == project_id);
            if !has_entry {
                return;
            }
            let refreshes = &sessions.0.head_refreshes;
            if let Some(again) = refreshes.borrow_mut().get_mut(&project_id) {
                *again = true;
                return;
            }
            loop {
                refreshes.borrow_mut().insert(project_id.clone(), false);
                let Ok(head) = sessions.window().worktree_head(&project_path).await else {
                    break;
                };
                let short_sha = || Some(head.sha.as_ref()?.chars().take(7).collect::<String>());
                let value = head.branch.clone().or_else(short_sha);
                if let Some(value) = value.filter(|value| !value.is_empty()) {
                    sessions.set_transient_branches(&project_id, &value);
                }
                if refreshes.borrow().get(&project_id) != Some(&true) {
                    break;
                }
            }
            refreshes.borrow_mut().remove(&project_id);
        })
    }

    fn set_transient_branches(&self, project_id: &str, branch: &str) {
        let stale: Vec<(String, Shared<TransientSessionEntry>)> = self
            .get()
            .transient_sessions
            .iter()
            .filter(|(_, entry)| {
                entry.project_id == project_id && entry.branch.as_deref() != Some(branch)
            })
            .map(|(key, entry)| (key.clone(), entry.clone()))
            .collect();
        if stale.is_empty() {
            return;
        }
        self.set(|state| {
            state.transient_sessions.change(|entries| {
                for (key, entry) in &stale {
                    entries.insert(
                        key.clone(),
                        entry.with(|entry| entry.branch = Some(branch.to_owned())),
                    );
                }
            });
        });
        for (_, entry) in stale {
            // Nobody waits for it: the main process only keeps a copy.
            drop(
                self.window()
                    .set_transient_branch(&entry.session_id, branch),
            );
        }
    }

    /// Changes the model or the effort of a Command Terminal that runs.
    pub fn inject_transient_settings(&self, input: SessionInjectSettingsInput) -> Running<()> {
        let sessions = self.clone();
        self.start(async move {
            let window = sessions.window();
            match window.inject_settings(input).await {
                Ok(SessionInjectSettingsResult::Ok { .. }) => {}
                Ok(SessionInjectSettingsResult::Failed { reason, .. }) => {
                    window.add_toast(Toast::new(
                        ToastVariant::Error,
                        t!("Couldn't apply model or effort"),
                        window.as_sentence(&reason),
                    ))
                }
                Err(error) => {
                    window.toast_failure(t!("Couldn't apply model or effort"), &error, Some(""))
                }
            }
        })
    }
}
