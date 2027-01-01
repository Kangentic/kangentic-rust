//! What is known of a Design agent's sessions after they ended. They have no row in `sessions`, so this
//! puts one together from the usage they left and the conversation on the task.

use kangentic_database::SystemStamps;
use kangentic_db_repositories::{DesignAgentUsageRepository, SessionRepository, TaskRepository};
use rusqlite::Connection;
use serde::Serialize;

use super::design_agent_conversation::DesignAgentConversation;
use super::outside::Agents;
use kangentic_app_traits::PartError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentSessionRecord {
    pub id: String,
    /// The task it drew for.
    pub task_id: String,
    pub session_type: String,
    pub agent_session_id: Option<String>,
    pub cwd: String,
    /// The text of a session's `cli_target`. `None` is this computer.
    pub cli_target: Option<String>,
    /// `None` for a session that left no usage.
    pub started_at: Option<String>,
}

/// `designAgentSessionRecords(database, taskId, projectPath)`: a task's sessions, newest first.
///
/// # Errors
///
/// When the database cannot be read.
pub fn design_agent_session_records(
    connection: &Connection,
    agents: &dyn Agents,
    task_id: &str,
    project_path: &str,
) -> Result<Vec<DesignAgentSessionRecord>, PartError> {
    let tasks = TaskRepository::new(connection, &SystemStamps);
    let stored = tasks.get_design_agent_conversation(task_id)?;
    let conversation = DesignAgentConversation::parse(stored.as_deref());
    let mut usage =
        DesignAgentUsageRepository::new(connection, &SystemStamps).list_for_task(task_id)?;
    usage.reverse();
    if conversation.is_none() && usage.is_empty() {
        return Ok(Vec::new());
    }
    let sessions =
        SessionRepository::new(connection, &SystemStamps).list_for_task_newest_first(task_id)?;
    let (cwd, cli_target) = if let Some(conversation) = &conversation {
        (conversation.cwd.clone(), conversation.cli_target.clone())
    } else if let Some(session) = sessions.into_iter().next() {
        (session.cwd, session.cli_target)
    } else {
        let worktree = tasks
            .get_by_id(task_id)?
            .and_then(|task| task.worktree_path);
        (worktree.unwrap_or_else(|| project_path.to_owned()), None)
    };

    // A session of an agent the app does not know is left out.
    let record =
        |id: String, agent: &str, agent_session_id: Option<String>, started_at: Option<String>| {
            Some(DesignAgentSessionRecord {
                id,
                task_id: task_id.to_owned(),
                session_type: agents.get(agent)?.session_type(),
                agent_session_id,
                cwd: cwd.clone(),
                cli_target: cli_target.clone(),
                started_at,
            })
        };
    let left_no_usage = conversation.as_ref().filter(|conversation| {
        !usage
            .iter()
            .any(|row| row.usage.session_id == conversation.session_id)
    });
    let first = left_no_usage.and_then(|conversation| {
        record(
            conversation.session_id.clone(),
            &conversation.agent_name,
            Some(conversation.agent_session_id.clone()),
            None,
        )
    });
    let current = |session_id: &str| {
        let conversation = conversation
            .as_ref()
            .filter(|conversation| conversation.session_id == session_id)?;
        Some(conversation.agent_session_id.clone())
    };
    let rest = usage.into_iter().filter_map(|row| {
        let usage = row.usage;
        let agent_session_id = usage.conversation_id.or_else(|| current(&usage.session_id));
        record(
            usage.session_id,
            &usage.agent?,
            agent_session_id,
            Some(usage.session_started_at),
        )
    });
    Ok(first.into_iter().chain(rest).collect())
}

/// `findDesignAgentSessionRecord(database, anyId, projectPath)`: by the id of the session, or of its
/// conversation.
///
/// # Errors
///
/// When the database cannot be read.
pub fn find_design_agent_session_record(
    connection: &Connection,
    agents: &dyn Agents,
    any_id: &str,
    project_path: &str,
) -> Result<Option<DesignAgentSessionRecord>, PartError> {
    let mut task_id =
        DesignAgentUsageRepository::new(connection, &SystemStamps).task_of_session(any_id)?;
    if task_id.is_none() {
        let conversations =
            TaskRepository::new(connection, &SystemStamps).list_design_agent_conversations()?;
        let is_asked_for = |stored: &str| {
            DesignAgentConversation::parse(Some(stored)).is_some_and(|conversation| {
                conversation.session_id == any_id || conversation.agent_session_id == any_id
            })
        };
        task_id = conversations
            .into_iter()
            .find(|row| is_asked_for(&row.conversation))
            .map(|row| row.task_id);
    }
    let Some(task_id) = task_id.filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    let records = design_agent_session_records(connection, agents, &task_id, project_path)?;
    Ok(records
        .into_iter()
        .find(|record| record.id == any_id || record.agent_session_id.as_deref() == Some(any_id)))
}
