//! The sessions of a task, and what an agent wrote down of one: from `analytics-commands.ts`.

pub(super) mod accounts;
pub(super) mod activity_intervals;
pub(super) mod background;
pub(super) mod bounded_tail_read;
pub(super) mod dev_ports;
pub(super) mod handoffs;
pub(super) mod session_files;
pub(super) mod structured_transcript;
pub(super) mod transcripts;
pub(super) mod usage;

use kangentic_agent_common::agent::cli::cli_target::place_of_record;
use kangentic_shared_domain::js::{first_units, to_fixed};
use kangentic_shared_types::{Number, ValueLocation};
use kangentic_transition_engine::sessions::session_paths::session_output_paths;
use kangentic_usage_stats::{LegReading, leg_deltas};
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::{Map, Value, json};

use crate::app::StoredConversation;
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::{grouped, rounded};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::sessions::bounded_tail_read::read_bounded_tail;
use crate::tasks::task_resolver::resolve_task;

const MAX_HISTORY_BYTES: u32 = 200_000;

struct ListedSession {
    id: String,
    session_type: String,
    agent_session_id: Option<String>,
    cwd: String,
    status: String,
    exit_code: Option<Number>,
    started_at: String,
    suspended_at: Option<String>,
    exited_at: Option<String>,
    suspended_by: Option<String>,
    permission_mode: Option<String>,
    total_cost_usd: Option<Number>,
    total_input_tokens: Option<Number>,
    total_output_tokens: Option<Number>,
    total_duration_ms: Option<Number>,
    tool_call_count: Option<Number>,
}

impl ListedSession {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        let number = |name: &str| {
            let number = row.get::<_, Option<f64>>(name);
            number.map(|number| number.map(Number::new))
        };
        Ok(Self {
            id: row.get("id")?,
            session_type: row.get("session_type")?,
            agent_session_id: row.get("agent_session_id")?,
            cwd: row.get("cwd")?,
            status: row.get("status")?,
            exit_code: number("exit_code")?,
            started_at: row.get("started_at")?,
            suspended_at: row.get("suspended_at")?,
            exited_at: row.get("exited_at")?,
            suspended_by: row.get("suspended_by")?,
            permission_mode: row.get("permission_mode")?,
            total_cost_usd: number("total_cost_usd")?,
            total_input_tokens: number("total_input_tokens")?,
            total_output_tokens: number("total_output_tokens")?,
            total_duration_ms: number("total_duration_ms")?,
            tool_call_count: number("tool_call_count")?,
        })
    }

    fn tokens(&self) -> Option<Number> {
        let (input, output) = (self.total_input_tokens?, self.total_output_tokens?);
        Some(Number::new(input.get() + output.get()))
    }

    fn ended_at(&self) -> Option<&str> {
        self.exited_at.as_deref().or(self.suspended_at.as_deref())
    }
}

fn sessions_of(database: &Connection, task_id: &str) -> Result<Vec<ListedSession>> {
    let mut statement =
        database.prepare("SELECT * FROM sessions WHERE task_id = ? ORDER BY started_at ASC")?;
    let rows = statement.query_map([task_id], ListedSession::read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The folder in which the app keeps the files of a session.
pub(crate) fn session_folder(context: &CommandContext, session_id: &str) -> String {
    let platform = context.app.platform;
    platform.join(&[context.project_path(), ".kangentic", "sessions", session_id])
}

/// `list_sessions`
pub(crate) fn list_sessions(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(task_id) = params.filled("taskId") else {
        return decline("taskId is required");
    };
    let database = context.database()?;
    let Some(task) = resolve_task(&context.tasks(&database), task_id)? else {
        return decline(format!("Task \"{task_id}\" not found"));
    };
    let sessions = sessions_of(&database, &task.id)?;
    if sessions.is_empty() {
        return Ok(CommandResponse::told(
            format!("No sessions for \"{}\".", task.title),
            json!([]),
        ));
    }
    let mut lines = vec![format!(
        "Sessions for \"{}\" ({} session{}):\n",
        task.title,
        sessions.len(),
        if sessions.len() == 1 { "" } else { "s" }
    )];
    // A resumed session counts on from the one before it, so each shows its own share.
    let readings: Vec<LegReading> = sessions
        .iter()
        .map(|session| LegReading {
            record_id: session.id.clone(),
            lineage_id: session.agent_session_id.clone(),
            started_at: session.started_at.clone(),
            cumulative_cost_usd: session.total_cost_usd,
            cumulative_duration_ms: session.total_duration_ms,
        })
        .collect();
    let shares = leg_deltas(&readings);
    let paths = &context.app.paths;
    let mut data = Vec::new();
    for (index, session) in sessions.iter().enumerate() {
        let share = shares.get(&session.id);
        let cost = share.and_then(|share| share.cost_usd);
        let duration = share.and_then(|share| share.duration_ms);
        let mut parts = vec![
            format!("#{}: {}", index + 1, session.status),
            format!("started: {}", session.started_at),
            format!("ended: {}", session.ended_at().unwrap_or("still running")),
        ];
        if let Some(code) = session.exit_code {
            parts.push(format!("exit code: {code}"));
        }
        if let Some(by) = session.suspended_by.as_ref().filter(|by| !by.is_empty()) {
            parts.push(format!("suspended by: {by}"));
        }
        if let Some(mode) = session
            .permission_mode
            .as_ref()
            .filter(|mode| !mode.is_empty())
        {
            parts.push(format!("permissions: {mode}"));
        }
        if let Some(cost) = cost {
            parts.push(format!("cost: ${}", to_fixed(cost.get(), 4)));
        }
        if let Some(tokens) = session.tokens() {
            parts.push(format!("tokens: {}", grouped(tokens.get())));
        }
        if let Some(calls) = session.tool_call_count {
            parts.push(format!("tool calls: {calls}"));
        }
        if let Some(duration) = duration {
            parts.push(format!("runtime: {}s", rounded(duration.get() / 1000.0)));
        }
        lines.push(format!("  {}", parts.join(" | ")));

        let mut entry = Map::new();
        let mut set = |name: &str, value: Value| {
            entry.insert(name.to_owned(), value);
        };
        set("id", json!(session.id));
        set("agentSessionId", json!(session.agent_session_id));
        set("cwd", json!(paths.to_agent(&session.cwd)));
        set("location", json!(paths.location()));
        if paths.location() == ValueLocation::Host {
            set("localCwd", json!(session.cwd));
        }
        let folder = session_folder(context, &session.id);
        let files = session_output_paths(context.app.platform, &folder);
        set("eventsJsonlPath", json!(files.events_output_path));
        set("eventsLocation", json!(ValueLocation::Local));
        set("sessionType", json!(session.session_type));
        set("status", json!(session.status));
        set("exitCode", json!(session.exit_code));
        set("startedAt", json!(session.started_at));
        set("endedAt", json!(session.ended_at()));
        set("suspendedBy", json!(session.suspended_by));
        set("permissionMode", json!(session.permission_mode));
        set("cost", json!(cost));
        set("cumulativeCost", json!(session.total_cost_usd));
        set("tokens", json!(session.tokens()));
        set("toolCalls", json!(session.tool_call_count));
        set("durationMs", json!(duration));
        set("cumulativeDurationMs", json!(session.total_duration_ms));
        data.push(Value::Object(entry));
    }
    Ok(CommandResponse::told(lines.join("\n"), Value::Array(data)))
}

struct CapturedSession {
    session_type: String,
    cli_target: Option<String>,
    conversation: StoredConversation,
}

/// The task's newest session of which the agent's own id is known.
fn captured_session(database: &Connection, task_id: &str) -> Result<Option<CapturedSession>> {
    let sql =
        "SELECT session_type, agent_session_id, cwd, cli_target, transcript_path FROM sessions
         WHERE task_id = ? AND agent_session_id IS NOT NULL
         ORDER BY started_at DESC LIMIT 1";
    let session = database.query_row(sql, [task_id], |row| {
        let cli_target: Option<String> = row.get("cli_target")?;
        Ok(CapturedSession {
            session_type: row.get("session_type")?,
            conversation: StoredConversation {
                agent_session_id: row.get("agent_session_id")?,
                cwd: row.get("cwd")?,
                place: place_of_record(cli_target.as_deref()),
                reported_path: row.get("transcript_path")?,
            },
            cli_target,
        })
    });
    Ok(session.optional()?)
}

/// `get_session_history`
pub(crate) async fn get_session_history(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(task_id) = params.filled("taskId") else {
        return decline("taskId is required");
    };
    let (task, session) = {
        let database = context.database()?;
        let Some(task) = resolve_task(&context.tasks(&database), task_id)? else {
            return decline(format!("Task \"{task_id}\" not found"));
        };
        let session = captured_session(&database, &task.id)?;
        (task, session)
    };
    let Some(CapturedSession {
        session_type,
        cli_target,
        conversation,
    }) = session
    else {
        return Ok(CommandResponse::message(format!(
            "No session with a captured agent session ID for \"{}\".",
            task.title
        )));
    };
    let histories = &context.app.histories;
    let Some(agent) = histories.agent(&session_type) else {
        return decline(format!(
            "No adapter registered for session type \"{session_type}\""
        ));
    };
    let agent_session_id = &conversation.agent_session_id;
    let path = histories.locate(&session_type, &conversation).await?;
    let Some(path) = path.filter(|path| !path.is_empty()) else {
        return Ok(CommandResponse::told(
            format!(
                "Could not locate the native session file for {} session {}.",
                agent.display_name,
                first_units(agent_session_id, 8)
            ),
            json!({ "agentSessionId": agent_session_id, "agent": agent.name, "filePath": null }),
        ));
    };
    let paths = &context.app.paths;
    let is_on_host = paths.location() == ValueLocation::Host;
    let original_path = paths.session_file_to_agent(&path, cli_target.as_deref());
    let kilobytes = |bytes: f64| rounded(bytes / 1024.0);
    let tail =
        read_bounded_tail(&*context.app.session_files, &path, MAX_HISTORY_BYTES.into()).await;
    let content = match tail {
        Ok(tail) if tail.truncated => format!(
            "[Truncated - showing last {}KB of {}KB]\n{}",
            kilobytes(MAX_HISTORY_BYTES.into()),
            kilobytes(Number::from(tail.total_bytes).get()),
            tail.content
        ),
        Ok(tail) => tail.content,
        Err(error) => {
            let reason = error.message;
            return decline(if is_on_host {
                format!(
                    "This computer has no readable copy of {original_path} on the host yet: {reason}"
                )
            } else {
                format!("Failed to read session file at {path}: {reason}")
            });
        }
    };
    let mut data = json!({
        "agentSessionId": agent_session_id,
        "agent": agent.name,
        "filePath": original_path,
        "location": paths.location(),
    });
    if !is_on_host {
        return Ok(CommandResponse::told(content, data));
    }
    data["localFilePath"] = json!(path);
    data["copy"] = json!(true);
    Ok(CommandResponse::told(
        format!("[A copy of {original_path} on the host, as far as it has arrived]\n{content}"),
        data,
    ))
}
