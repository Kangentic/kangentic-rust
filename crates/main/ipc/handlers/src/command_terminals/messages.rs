//! The messages about Command Terminals. A page can send anything, so an id or a name that is no text is refused.

use std::rc::Rc;

use kangentic_agent_core::adapter::SettingsChangeSpec;
use kangentic_pty_sessions::manager::CommandTerminalEnd;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{
    BoardPromptSendResult, CommandTerminalHistoryEntry, CommandTerminalHistorySearchResult, Is,
    SessionInjectSettingsInput, SessionInjectSettingsResult, SpawnTransientSessionInput,
    SpawnTransientSessionResult,
};
use serde_json::Value;

use super::{CommandTerminalError, CommandTerminals, StartCommandTerminalInput};
use crate::app::Failure;

/// A name to give, where `null` takes the name away. `None` is neither.
fn new_name(name: &Value) -> Option<Option<&str>> {
    match name {
        Value::Null => Some(None),
        Value::String(name) => Some(Some(name)),
        _ => None,
    }
}

impl CommandTerminals {
    /// The id, when it is one of a project. No database is opened for another.
    fn known_project<'a>(&self, project_id: &'a Value) -> Result<Option<&'a str>, Failure> {
        let Some(id) = project_id.as_str() else {
            return Ok(None);
        };
        Ok(self.parts.repos.projects.get(id)?.map(|_| id))
    }

    /// `COMMAND_TERMINAL_HISTORY_LIST`
    ///
    /// # Errors
    /// When the history cannot be read.
    pub async fn history_list(
        &self,
        project_id: &Value,
    ) -> Result<Vec<CommandTerminalHistoryEntry>, Failure> {
        match self.known_project(project_id)? {
            Some(project_id) => self.parts.history.list(project_id).await,
            None => Ok(Vec::new()),
        }
    }

    /// `COMMAND_TERMINAL_HISTORY_RENAME`: whether the conversation has its new name. One that a terminal holds keeps
    /// its own.
    ///
    /// # Errors
    /// When the history cannot be read or written.
    pub fn history_rename(
        &self,
        project_id: &Value,
        agent_session_id: &Value,
        name: &Value,
    ) -> Result<bool, Failure> {
        let (Some(agent_session_id), Some(name)) = (agent_session_id.as_str(), new_name(name))
        else {
            return Ok(false);
        };
        match self.known_project(project_id)? {
            Some(project_id) => self
                .parts
                .history
                .rename(project_id, agent_session_id, name),
            None => Ok(false),
        }
    }

    /// `COMMAND_TERMINAL_HISTORY_REMOVE`: whether the conversation is gone from the list.
    ///
    /// # Errors
    /// When the history cannot be read or written.
    pub fn history_remove(
        &self,
        project_id: &Value,
        agent_session_id: &Value,
    ) -> Result<bool, Failure> {
        let Some(agent_session_id) = agent_session_id.as_str() else {
            return Ok(false);
        };
        match self.known_project(project_id)? {
            Some(project_id) => self.parts.history.remove(project_id, agent_session_id),
            None => Ok(false),
        }
    }

    /// `COMMAND_TERMINAL_HISTORY_SEARCH`: the conversations with the text in them.
    ///
    /// # Errors
    /// When the search fails.
    pub async fn history_search(
        &self,
        project_id: &Value,
        query: &Value,
    ) -> Result<CommandTerminalHistorySearchResult, Failure> {
        if let Some(query) = query.as_str()
            && let Some(project_id) = self.known_project(project_id)?
        {
            return self.parts.history.search_text(project_id, query).await;
        }
        Ok(CommandTerminalHistorySearchResult {
            indexing_off: false,
            hits: Vec::new(),
        })
    }

    /// `COMMAND_TERMINAL_RESTORE_WAIT`: a window asks it before it looks for the project's terminals.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub async fn restore_wait(self: &Rc<Self>, project_id: &Value) -> Result<bool, Failure> {
        Ok(match self.known_project(project_id)? {
            Some(project_id) => self.wait_for_restore(project_id).await,
            None => true,
        })
    }

    /// `SESSION_SPAWN_TRANSIENT`
    ///
    /// # Errors
    /// Those of [`start`](Self::start).
    pub async fn spawn_transient(
        &self,
        input: SpawnTransientSessionInput,
    ) -> Result<SpawnTransientSessionResult, Failure> {
        let input = StartCommandTerminalInput {
            asked: input,
            unattended: false,
        };
        self.start(input, None).await
    }

    /// `SESSION_SET_TRANSIENT_BRANCH`: the branch the window read from the folder.
    pub fn set_transient_branch(&self, session_id: &str, branch: &str) {
        self.parts.sessions.set_branch(session_id, branch);
    }

    /// `SESSION_RENAME_TRANSIENT`: whether there was a terminal to rename.
    #[must_use]
    pub fn rename_transient(&self, session_id: &Value, name: &Value) -> bool {
        match (session_id.as_str(), new_name(name)) {
            (Some(session_id), Some(name)) => self.parts.sessions.rename_terminal(session_id, name),
            _ => false,
        }
    }

    /// `SESSION_SEND_BOARD_PROMPT`: puts a saved prompt into a terminal that runs.
    ///
    /// # Errors
    /// When the prompt is refused.
    pub async fn send_board_prompt(
        &self,
        session_id: &Value,
        prompt_id: &Value,
    ) -> Result<BoardPromptSendResult, Failure> {
        let prompts = &self.parts.prompts;
        prompts.send(session_id.as_str(), prompt_id.as_str()).await
    }

    /// `SESSION_KILL_TRANSIENT`. With `is_respawn` the window starts another terminal in the slot at once, so the
    /// slot keeps its page.
    ///
    /// # Errors
    /// When the session is no Command Terminal.
    pub fn kill_transient(&self, session_id: &str, is_respawn: bool) -> Result<(), Failure> {
        let parts = &self.parts;
        if is_respawn {
            parts.browsers.mark_respawn(session_id);
        }
        let end = parts.sessions.end_terminal(session_id, false);
        if is_respawn {
            parts.browsers.forget_respawn(session_id);
        }
        match end {
            CommandTerminalEnd::NotCommandTerminal => {
                return Err(CommandTerminalError::NotCommandTerminal.into());
            }
            CommandTerminalEnd::NotFound if !is_respawn => {
                self.stop_move(session_id);
            }
            CommandTerminalEnd::NotFound | CommandTerminalEnd::Ended => {}
        }
        Ok(())
    }

    /// `SESSION_INJECT_SETTINGS`: types a new model or effort into the terminal, and keeps both for when its
    /// conversation is resumed.
    #[must_use]
    pub fn inject_settings(
        &self,
        input: &SessionInjectSettingsInput,
    ) -> SessionInjectSettingsResult {
        let parts = &self.parts;
        let failed = |reason: String| SessionInjectSettingsResult::Failed { ok: Is, reason };
        let session_id = &input.session_id;
        let agent_name = parts.sessions.agent_name(session_id);
        let agent_name = agent_name.unwrap_or_else(|| input.agent.clone());
        let Some(agent) = parts.agents.get(&agent_name) else {
            return failed(format!("unknown agent \"{agent_name}\""));
        };
        let Some(session) = parts.sessions.get(session_id) else {
            return failed("session not found".to_owned());
        };
        let settled = |asked: &Option<Option<String>>, current: &Option<Option<String>>| {
            let current = current.clone().flatten();
            match asked {
                Some(asked) => (asked.clone(), *asked != current),
                None => (current, false),
            }
        };
        let (model, model_changed) = settled(&input.model, &input.current_model);
        let (effort, effort_changed) = settled(&input.effort, &input.current_effort);
        if is_command_terminal_session(&session) {
            let [model, effort] =
                [&input.model, &input.effort].map(|asked| asked.as_ref()?.as_deref());
            parts
                .history
                .record_runtime_settings(session_id, model, effort);
        }
        let commands = agent.injection_sequence(&SettingsChangeSpec {
            model,
            model_changed,
            effort,
            effort_changed,
        });
        let injected = !commands.is_empty();
        if injected {
            parts.sessions.schedule_keystrokes(session_id, commands);
        }
        SessionInjectSettingsResult::Ok { ok: Is, injected }
    }
}
