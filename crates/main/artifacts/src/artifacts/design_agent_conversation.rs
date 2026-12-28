//! The conversation of a task's Design agent, kept on the task so that the next start goes on in it.

use std::sync::Arc;

use kangentic_agent_common::agent::cli_target::{CliPlace, CliTargets, is_same_cli_place};
use kangentic_agent_launch::launch::can_resume_conversation_by_id;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ReportLevel,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_shared_types::Number;
use serde::Serialize;
use serde_json::Value;

use super::ArtifactError;
use super::outside::{DesignAdapter, ProjectDatabases};

/// The `source` of every report about a Design agent. Its files share one reporter, which sends a failure
/// once for each stage.
pub const REPORT_SOURCE: &str = "design_agent";

/// Reports a failure with the step it happened in.
pub(super) fn report_stage(reporter: &ChokepointReporter, error: &ArtifactError, stage: &str) {
    report_at(reporter, error, stage, ReportLevel::default());
}

/// Reports a failure the user does not see.
pub(super) fn report_warning(reporter: &ChokepointReporter, error: &ArtifactError, stage: &str) {
    report_at(reporter, error, stage, ReportLevel::Warning);
}

fn report_at(
    reporter: &ChokepointReporter,
    error: &ArtifactError,
    stage: &str,
    level: ReportLevel,
) {
    let details = ChokepointDetails {
        tags: [("stage".to_owned(), stage.to_owned())].into(),
        level,
        ..ChokepointDetails::default()
    };
    reporter.report(&error.caught(), details);
}

/// Which conversation it was, and where it ran.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentConversation {
    pub agent_name: String,
    /// The agent's own id for the conversation.
    pub agent_session_id: String,
    /// The app's id of the session that had it last.
    pub session_id: String,
    pub cwd: String,
    /// The text of a session's `cli_target`. `None` is this computer.
    pub cli_target: Option<String>,
    pub account_id: Option<String>,
    pub last_turn_ms: Option<Number>,
}

impl DesignAgentConversation {
    /// `JSON.stringify(conversation)`: what the task keeps.
    pub(super) fn to_text(&self) -> String {
        // Texts and a number always serialize.
        serde_json::to_string(self).unwrap_or_default()
    }

    /// `parseDesignAgentConversation(stored)`: `None` for a text that is damaged or lacks what a resume needs.
    #[must_use]
    pub fn parse(stored: Option<&str>) -> Option<Self> {
        let parsed: Value = serde_json::from_str(stored?).ok()?;
        let text = |name: &str| parsed.get(name)?.as_str().map(str::to_owned);
        let last_turn_ms = parsed.get("lastTurnMs").and_then(Value::as_f64);
        Some(Self {
            agent_name: text("agentName")?,
            agent_session_id: text("agentSessionId")?,
            session_id: text("sessionId")?,
            cwd: text("cwd")?,
            cli_target: text("cliTarget"),
            account_id: text("accountId"),
            last_turn_ms: last_turn_ms
                .filter(|&length| length.is_finite() && length >= 0.0)
                .map(Number::new),
        })
    }
}

/// Keeps the conversations, and says whether one can go on.
pub struct DesignAgentConversations {
    databases: Arc<dyn ProjectDatabases>,
    cli_targets: Arc<CliTargets>,
    reporter: Arc<ChokepointReporter>,
}

impl DesignAgentConversations {
    /// `reporter` is the one of [`REPORT_SOURCE`].
    #[must_use]
    pub fn new(
        databases: Arc<dyn ProjectDatabases>,
        cli_targets: Arc<CliTargets>,
        reporter: Arc<ChokepointReporter>,
    ) -> Self {
        Self {
            databases,
            cli_targets,
            reporter,
        }
    }

    /// `storeDesignAgentConversation(projectId, taskId, conversation)`: `None` forgets it. Whether it was
    /// written.
    pub fn store(
        &self,
        project_id: &str,
        task_id: &str,
        conversation: Option<&DesignAgentConversation>,
    ) -> bool {
        let text = conversation.map(DesignAgentConversation::to_text);
        let written = self.databases.in_existing(project_id, |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            tasks.set_design_agent_conversation(task_id, text.as_deref())
        });
        written.map_or_else(
            |error| {
                let stage = match conversation {
                    Some(_) => "conversation_record",
                    None => "conversation_forget",
                };
                report_stage(&self.reporter, &error, stage);
                tracing::warn!(
                    "[DESIGN-AGENT] Could not write the conversation of a Design agent: {error}"
                );
                false
            },
            |written| written.is_some(),
        )
    }

    /// `canResumeDesignAgentConversation(conversation, adapter, cwd, place)`. What cannot be looked up now
    /// counts as there, because the resume finds out.
    pub async fn can_resume(
        &self,
        conversation: &DesignAgentConversation,
        adapter: &dyn DesignAdapter,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> bool {
        if conversation.agent_name != adapter.name()
            || !can_resume_conversation_by_id(adapter.conversation_resume())
            || !is_same_cli_place(conversation.cli_target.as_deref(), place)
        {
            return false;
        }
        if place.is_some_and(CliPlace::is_ssh)
            || !self.cli_targets.may_read_place_unattended(place).await
        {
            return true;
        }
        let history =
            adapter.locate_session_history_file(&conversation.agent_session_id, cwd, place);
        history.await.map_or_else(
            |error| {
                report_stage(&self.reporter, &error, "history_locate");
                true
            },
            |file| file.is_some(),
        )
    }
}
