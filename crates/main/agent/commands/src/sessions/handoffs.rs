//! What the last agent of a task left for the next one: `handoff-commands.ts`.

use kangentic_db_repositories::HandoffRepository;
use kangentic_shared_types::ValueLocation;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Map, Value, json};

use crate::board::search::host_note;
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::tasks::task_resolver::resolve_task;

/// Where the session that wrote a file ran.
fn cli_target_of(database: &Connection, session_id: Option<&str>) -> Result<Option<String>> {
    let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    let target = database
        .query_row(
            "SELECT cli_target FROM sessions WHERE id = ?",
            [session_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?;
    Ok(target.flatten())
}

/// `get_handoff_context`
pub(crate) fn get_handoff_context(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(task_id) = params.filled("taskId") else {
        return decline("taskId is required");
    };
    latest_handoff(task_id, context).map_err(|error| match error {
        CommandError::Declined(message) => CommandError::Declined(message),
        error => CommandError::declined(format!("Failed to get handoff context: {error}")),
    })
}

fn latest_handoff(task_id: &str, context: &CommandContext) -> Result<CommandResponse> {
    let database = context.database()?;
    let Some(task) = resolve_task(&context.tasks(&database), task_id)? else {
        return decline(format!("Task not found: {task_id}"));
    };
    let handoffs = HandoffRepository::new(&database, &*context.app.stamps);
    let Some(handoff) = handoffs.get_latest_for_task(&task.id)? else {
        return Ok(CommandResponse::message(
            "No handoff history for this task.".to_owned(),
        ));
    };
    let paths = &context.app.paths;
    let is_on_host = paths.location() == ValueLocation::Host;
    let local_path = handoff.session_history_path.as_deref();
    let history_path = match local_path {
        Some(path) if is_on_host && !path.is_empty() => {
            let target = cli_target_of(&database, handoff.from_session_id.as_deref())?;
            Some(paths.session_file_to_agent(path, target.as_deref()))
        }
        path => path.map(str::to_owned),
    };
    let history_line = match history_path.as_ref().filter(|path| !path.is_empty()) {
        Some(path) => format!("Session history file: {path}{}", host_note(paths)),
        None => "No session history file available for the prior session.".to_owned(),
    };
    let message = format!(
        "Handoff from {} to {} at {}\nTask: {}\n{history_line}",
        handoff.from_agent, handoff.to_agent, handoff.created_at, task.title
    );
    let mut data = Map::new();
    let mut set = |name: &str, value: Value| {
        data.insert(name.to_owned(), value);
    };
    set("handoffId", json!(handoff.id));
    set("fromAgent", json!(handoff.from_agent));
    set("toAgent", json!(handoff.to_agent));
    set("fromSessionId", json!(handoff.from_session_id));
    set("toSessionId", json!(handoff.to_session_id));
    set("sessionHistoryPath", json!(history_path));
    set("location", json!(paths.location()));
    if is_on_host {
        set("localSessionHistoryPath", json!(local_path));
    }
    set("createdAt", json!(handoff.created_at));
    Ok(CommandResponse::told(message, Value::Object(data)))
}
