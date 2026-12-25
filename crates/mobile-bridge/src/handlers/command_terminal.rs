//! `command-terminal`: a phone starts, resumes and stops the agents that run at a project's root and on no task,
//! and lists the conversations of theirs that it can go on with.

use std::error::Error;

use kangentic_agent_common::agent::agent_cli_not_found::AgentCliNotFoundError;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_app_messages::command_terminals::CommandTerminalStartError;
use kangentic_automations::app::Failure;
use kangentic_mobile_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_mobile_protocol::wire::messages::CapabilityErrorCode;
use kangentic_mobile_protocol::wire::payloads::{
    AlwaysTrue, CapabilityRequestPayload, CommandTerminalEarlierConversation, CommandTerminalEarlierResponse,
    CommandTerminalRequest, CommandTerminalStartResponse, CommandTerminalStopResponse,
    parse_capability_request_payload,
};
use kangentic_pty_sessions::manager::CommandTerminalEnd;
use kangentic_shared_domain::command_terminal::{
    command_terminal_display_name, command_terminal_history_name, command_terminal_slot_number,
};
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::CommandTerminalHistoryEntry;
use serde_json::Value;

use super::known_project::resolve_known_project;
use crate::app::{Asked, PhoneApp};
use crate::capability_router::Answer;

/// The newest conversations a phone's list has. Nothing else limits how many there are, and 500 of them with
/// long names stay far inside what one message may hold.
pub const PHONE_EARLIER_LIMIT: usize = 500;

/// # Errors
/// When the payload is bad, or the projects or the earlier conversations cannot be read. A start that fails is
/// an answer.
pub async fn command_terminal(app: &PhoneApp, payload: &Value) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::CommandTerminal, payload)?;
    let CapabilityRequestPayload::CommandTerminal(request) = payload else {
        return Ok(Answer::Done(None));
    };
    let (project_id, agent_session_id) = match &request {
        CommandTerminalRequest::Stop { session_id } => return stop(app, session_id),
        CommandTerminalRequest::Resume {
            project_id,
            agent_session_id,
        } => (project_id, Some(agent_session_id.as_str())),
        CommandTerminalRequest::Start { project_id } | CommandTerminalRequest::ListEarlier { project_id } => {
            (project_id, None)
        }
    };
    let Some(project) = resolve_known_project(app.boards.projects(), project_id)? else {
        return Ok(Answer::refused_with(
            CapabilityErrorCode::UnknownProject,
            format!("No such project: {project_id}"),
        ));
    };
    if matches!(request, CommandTerminalRequest::ListEarlier { .. }) {
        let entries = app.actions.terminals.earlier(&project.project_id).await?;
        return Answer::done(&CommandTerminalEarlierResponse {
            ok: AlwaysTrue,
            project_id: project.project_id,
            conversations: entries
                .into_iter()
                .take(PHONE_EARLIER_LIMIT)
                .map(earlier_conversation)
                .collect(),
        });
    }
    match start(app, &project.project_id, agent_session_id).await {
        Ok(started) => Answer::done(&started),
        Err(error) => Ok(refused_start(
            app,
            project_id,
            agent_session_id.is_some(),
            &*error,
        )),
    }
}

/// Ends a Command Terminal, and never the session of a task.
fn stop(app: &PhoneApp, session_id: &str) -> Result<Answer, Failure> {
    let shown = first_units(session_id, 8);
    match app.sessions.end_command_terminal(session_id) {
        CommandTerminalEnd::NotFound => Ok(Answer::refused_with(
            CapabilityErrorCode::UnknownSession,
            format!("No live Command Terminal: {session_id}"),
        )),
        CommandTerminalEnd::NotCommandTerminal => {
            tracing::warn!(
                "[mobile-bridge] Command Terminal stop refused for {shown}: not a Command Terminal"
            );
            Ok(Answer::refused_with(
                CapabilityErrorCode::NotCommandTerminal,
                "That session is not a Command Terminal.",
            ))
        }
        CommandTerminalEnd::Ended => {
            tracing::info!("[mobile-bridge] Command Terminal stopped from a phone: {shown}");
            Answer::done(&CommandTerminalStopResponse { ok: AlwaysTrue })
        }
    }
}

/// With the name its row has on the desktop.
fn earlier_conversation(entry: CommandTerminalHistoryEntry) -> CommandTerminalEarlierConversation {
    let name = command_terminal_history_name(entry.label.as_deref(), entry.first_prompt.as_deref());
    CommandTerminalEarlierConversation {
        name: name.map(str::to_owned),
        agent_session_id: entry.agent_session_id,
        ended_at: entry.ended_at,
    }
}

/// Over once the session is there and before its agent has drawn anything, so the phone sees it arrive.
async fn start(
    app: &PhoneApp,
    project_id: &str,
    agent_session_id: Option<&str>,
) -> Asked<CommandTerminalStartResponse> {
    let terminals = &app.actions.terminals;
    let started = terminals.start(project_id, agent_session_id).await?;
    let slot = command_terminal_slot_number(Some(&started.slot)).and_then(|number| number.as_i64());
    let Some(slot) = slot.and_then(|slot| u64::try_from(slot).ok()) else {
        let message = format!(
            "Command Terminal started with an unnumbered slot: {}",
            started.slot
        );
        return Err(Caught::named("Error", &message).into());
    };
    let verb = if agent_session_id.is_some() {
        "resumed"
    } else {
        "started"
    };
    tracing::info!(
        "[mobile-bridge] Command Terminal {verb} from a phone: {} in slot {slot}",
        first_units(&started.session.id, 8)
    );
    let label = started.session.command_terminal_label.flatten();
    Ok(CommandTerminalStartResponse {
        ok: AlwaysTrue,
        slot,
        name: command_terminal_display_name(
            label.as_deref(),
            Some(&started.slot),
            kangentic_i18n::language(),
        ),
        session_id: started.session.id,
    })
}

/// The router reports only what fails, and this is an answer, so it is reported here.
fn refused_start(app: &PhoneApp, project_id: &str, is_resume: bool, error: &(dyn Error + 'static)) -> Answer {
    app.reports.failed(error, &[("stage", "command_terminal_start")]);
    let action = if is_resume { "resume" } else { "start" };
    tracing::warn!(
        "[mobile-bridge] Command Terminal {action} refused in {}: {error}",
        first_units(project_id, 8)
    );
    Answer::refused_with(refusal_code(error), error.to_string())
}

fn refusal_code(error: &(dyn Error + 'static)) -> CapabilityErrorCode {
    if error.is::<AgentCliNotFoundError>() {
        return CapabilityErrorCode::AgentUnavailable;
    }
    let Some(refused) = error.downcast_ref::<CommandTerminalStartError>() else {
        return CapabilityErrorCode::CommandTerminalStartFailed;
    };
    match refused {
        CommandTerminalStartError::UnknownProject => CapabilityErrorCode::UnknownProject,
        CommandTerminalStartError::Limit => CapabilityErrorCode::CommandTerminalLimit,
        // A phone names no slot, so it never has one that is taken.
        CommandTerminalStartError::SlotTaken(_) | CommandTerminalStartError::SpawnFailed(_) => {
            CapabilityErrorCode::CommandTerminalStartFailed
        }
        CommandTerminalStartError::ConversationGone(_) => CapabilityErrorCode::ConversationGone,
        CommandTerminalStartError::ConversationOpen => CapabilityErrorCode::ConversationOpen,
    }
}
