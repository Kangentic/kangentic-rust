//! `command-terminal-background-session.ts`: the background session of its own that an agent's CLI can move a
//! Command Terminal's conversation into. It is stopped before the conversation is resumed or its folder is swept.

use std::error::Error;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::agent_session_id::is_plausible_agent_session_id;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, place_from_stored};
use kangentic_shared_domain::js;
use kangentic_shared_types::{SessionStatus, StoredCliTarget};
use kangentic_workflows::agent::agent_app::Settings;

use crate::app::{Agents, Failure, ServiceAgent, Sessions};

/// `stopBackgroundSessionOnAccount`
pub trait BackgroundStops {
    /// Stops a background session on the login it ran on, or on each one when nobody knows which. Whether one was
    /// stopped.
    fn stop<'a>(
        &'a self,
        agent: &'a dyn ServiceAgent,
        agent_session_id: &'a str,
        cli_path: &'a str,
        account_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<bool, Failure>>;
}

/// Finds the agent's CLI. `None` when it is not installed.
pub type ResolveCliPath<'a> = &'a dyn Fn() -> LocalBoxFuture<'a, Result<Option<String>, Failure>>;

#[derive(Clone, Copy)]
pub struct CommandTerminalConversation<'a> {
    pub agent: &'a dyn ServiceAgent,
    pub agent_session_id: &'a str,
    pub cwd: &'a str,
    pub place: Option<&'a CliPlace>,
    pub resolve_cli_path: ResolveCliPath<'a>,
    /// Whether a terminal that runs holds that conversation.
    pub is_held_live: &'a dyn Fn(&str) -> bool,
    /// The login it ran on, when somebody knows.
    pub account_id: Option<&'a str>,
}

/// `heldByLiveSession`
#[must_use]
pub fn held_by_live_session(sessions: &dyn Sessions, agent_session_id: &str) -> bool {
    sessions.list().iter().any(|session| {
        session.agent_session_id.as_deref() == Some(agent_session_id)
            && session.status != SessionStatus::Exited
    })
}

/// `stopCommandTerminalBackgroundSession`: the background session the conversation is in, whether or not it could be
/// stopped. A look that fails is none.
pub async fn stop_command_terminal_background_session(
    accounts: &dyn BackgroundStops,
    conversation: &CommandTerminalConversation<'_>,
) -> Option<String> {
    let CommandTerminalConversation {
        agent, cwd, place, ..
    } = *conversation;
    let short_id = js::first_units(conversation.agent_session_id, 8);
    if !agent.stops_background_sessions() {
        return None;
    }
    let found = agent.background_session_of(conversation.agent_session_id, cwd, place)?;
    let background_id = match found.await {
        Ok(background_id) => background_id.filter(|id| !id.is_empty())?,
        Err(error) => {
            warn(
                &format!("could not check whether {short_id} is in a background session"),
                &error,
            );
            return None;
        }
    };
    let short_background_id = js::first_units(&background_id, 8);
    if (conversation.is_held_live)(&background_id) {
        tracing::info!(
            "[COMMAND_TERMINAL] the background session {short_background_id} is held by a live terminal; not stopped"
        );
        return Some(background_id);
    }
    let stop = async {
        let cli_path = (conversation.resolve_cli_path)().await?;
        let Some(cli_path) = cli_path.filter(|path| !path.is_empty()) else {
            return Ok(false);
        };
        accounts
            .stop(agent, &background_id, &cli_path, conversation.account_id)
            .await
    };
    match stop.await {
        Ok(true) => tracing::info!(
            "[COMMAND_TERMINAL] stopped the background session {short_background_id} holding {short_id}"
        ),
        Ok(false) => {}
        Err(error) => warn(
            &format!("could not stop the background session {short_background_id}"),
            &*error,
        ),
    }
    Some(background_id)
}

/// `settleCommandTerminalResume`: the conversation that a resume opens, once its background session is stopped.
pub async fn settle_command_terminal_resume(
    accounts: &dyn BackgroundStops,
    conversation: &CommandTerminalConversation<'_>,
) -> String {
    let CommandTerminalConversation {
        agent, cwd, place, ..
    } = *conversation;
    let agent_session_id = conversation.agent_session_id;
    let background_id = stop_command_terminal_background_session(accounts, conversation).await;
    if background_id.as_deref() != Some(agent_session_id) {
        return agent_session_id.to_owned();
    }
    let Some(resolving) = agent.resolve_resumable_session_id(agent_session_id, cwd, place) else {
        return agent_session_id.to_owned();
    };
    let short_id = js::first_units(agent_session_id, 8);
    match resolving.await {
        Ok(resolved)
            if resolved != agent_session_id && is_plausible_agent_session_id(&resolved) =>
        {
            tracing::info!(
                "[COMMAND_TERMINAL] {short_id} moved into a background session and took no turn there, so it resumes as {}, the conversation it continued.",
                js::first_units(&resolved, 8)
            );
            resolved
        }
        Ok(_) => agent_session_id.to_owned(),
        Err(error) => {
            warn(
                &format!("could not resolve which id resumes {short_id}"),
                &error,
            );
            agent_session_id.to_owned()
        }
    }
}

/// A Command Terminal that is gone, as it was.
#[derive(Debug, Clone, PartialEq)]
pub struct EndedCommandTerminal {
    pub agent_name: Option<String>,
    pub agent_session_id: Option<String>,
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    pub account_id: Option<String>,
}

#[derive(Clone)]
pub struct EndedCommandTerminals {
    pub agents: Rc<dyn Agents>,
    pub settings: Rc<dyn Settings>,
    pub sessions: Rc<dyn Sessions>,
    pub accounts: Rc<dyn BackgroundStops>,
}

impl EndedCommandTerminals {
    /// `stopEndedCommandTerminalBackgroundSession`
    pub async fn stop_background_session(&self, ended: &EndedCommandTerminal) {
        let given = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
        let (Some(agent_name), Some(agent_session_id)) =
            (given(&ended.agent_name), given(&ended.agent_session_id))
        else {
            return;
        };
        let Some(agent) = self.agents.get(&agent_name) else {
            return;
        };
        let place = ended.cli_target.as_ref().and_then(place_from_stored);
        let conversation = CommandTerminalConversation {
            agent: &*agent,
            agent_session_id: &agent_session_id,
            cwd: &ended.cwd,
            place: place.as_ref(),
            resolve_cli_path: &|| Box::pin(self.cli_path(&*agent, &ended.cwd)),
            is_held_live: &|background_id| held_by_live_session(&*self.sessions, background_id),
            account_id: ended.account_id.as_deref(),
        };
        stop_command_terminal_background_session(&*self.accounts, &conversation).await;
    }

    async fn cli_path(
        &self,
        agent: &dyn ServiceAgent,
        cwd: &str,
    ) -> Result<Option<String>, Failure> {
        let config = self.settings.effective(cwd);
        let chosen = config.agent.cli_paths.get(agent.name()).cloned().flatten();
        let detection = agent.detect(chosen.as_deref()).await?;
        Ok(detection.path.filter(|_| detection.found))
    }
}

impl fmt::Debug for CommandTerminalConversation<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandTerminalConversation")
            .field("agent_session_id", &self.agent_session_id)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for EndedCommandTerminals {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EndedCommandTerminals")
            .finish_non_exhaustive()
    }
}

fn warn(what: &str, error: &(dyn Error + 'static)) {
    tracing::warn!("[COMMAND_TERMINAL] {what} (non-fatal): {error}");
}
