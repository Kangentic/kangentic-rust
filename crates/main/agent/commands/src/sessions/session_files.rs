//! The files the app keeps of a session, and the events in them: `session-files-commands.ts`.

use std::collections::HashSet;

use jiff::tz::TimeZone;
use kangentic_agent_common::agent::cli::cli_target::place_of_record;
use kangentic_artifacts::artifacts::design_agent_record::{
    DesignAgentSessionRecord, design_agent_session_records, find_design_agent_session_record,
};
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_remote_link::protocol::messages::PathPresence;
use kangentic_shared_domain::js::parse_date;
use kangentic_shared_types::{Number, ValueLocation};
use kangentic_transition_engine::sessions::session_paths::session_output_paths;
use rusqlite::{OptionalExtension, Row};
use serde_json::{Map, Value, json};

use crate::app::StoredConversation;
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::{is_truthy, rewritten, rounded, to_number};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::sessions::bounded_tail_read::read_bounded_tail;
use crate::sessions::session_folder;
use crate::sessions::transcripts::failed;
use crate::tasks::task_resolver::resolve_task;

const DEFAULT_TAIL: f64 = 200.0;
const MAX_TAIL: f64 = 2000.0;
const MAX_EVENTS_READ_BYTES: u32 = 1024 * 1024;
const COLUMNS: &str = "id, task_id, session_type, agent_session_id, cwd, status, started_at, exited_at, suspended_at, cli_target, transcript_path";

struct SessionRow {
    id: String,
    task_id: String,
    session_type: String,
    agent_session_id: Option<String>,
    cwd: String,
    /// `None` for a Design agent's.
    status: Option<String>,
    started_at: Option<String>,
    exited_at: Option<String>,
    suspended_at: Option<String>,
    cli_target: Option<String>,
    transcript_path: Option<String>,
}

impl SessionRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            task_id: row.get("task_id")?,
            session_type: row.get("session_type")?,
            agent_session_id: row.get("agent_session_id")?,
            cwd: row.get("cwd")?,
            status: row.get("status")?,
            started_at: row.get("started_at")?,
            exited_at: row.get("exited_at")?,
            suspended_at: row.get("suspended_at")?,
            cli_target: row.get("cli_target")?,
            transcript_path: row.get("transcript_path")?,
        })
    }
}

impl From<DesignAgentSessionRecord> for SessionRow {
    fn from(session: DesignAgentSessionRecord) -> Self {
        Self {
            id: session.id,
            task_id: session.task_id,
            session_type: session.session_type,
            agent_session_id: session.agent_session_id,
            cwd: session.cwd,
            status: None,
            started_at: session.started_at,
            exited_at: None,
            suspended_at: None,
            cli_target: session.cli_target,
            transcript_path: None,
        }
    }
}

/// `resolveSession`
fn resolve_session(params: Params<'_>, context: &CommandContext) -> Result<SessionRow> {
    let database = context.database()?;
    let agents = &*context.app.agent_registry;
    let wants_design_agent = params.text("agent") == Some("design");
    if let Some(session_id) = params.filled("sessionId") {
        let sql = format!("SELECT {COLUMNS} FROM sessions WHERE id = ?");
        let row = database.query_row(&sql, [session_id], SessionRow::read);
        if let Some(row) = row.optional()? {
            return Ok(row);
        }
        let session =
            find_design_agent_session_record(&database, agents, session_id, context.project_path());
        return match session.map_err(failed)? {
            Some(session) => Ok(session.into()),
            None => decline(format!("Session \"{session_id}\" not found")),
        };
    }
    let caller = context.caller.task_id.as_deref();
    let caller = caller.filter(|_| wants_design_agent);
    let Some(task_id) = params.text("taskId").or(caller).filter(|id| !id.is_empty()) else {
        return decline("Provide either taskId or sessionId");
    };
    let Some(task) = resolve_task(&context.tasks(&database), task_id)? else {
        return decline(format!("Task \"{task_id}\" not found"));
    };
    let of_design_agent =
        design_agent_session_records(&database, agents, &task.id, context.project_path());
    let of_design_agent = of_design_agent.map_err(failed)?;
    let has_design_agent = !of_design_agent.is_empty();
    let rows: Vec<SessionRow> = if wants_design_agent {
        of_design_agent.into_iter().map(SessionRow::from).collect()
    } else {
        let sql =
            format!("SELECT {COLUMNS} FROM sessions WHERE task_id = ? ORDER BY started_at DESC");
        let mut statement = database.prepare(&sql)?;
        let rows = statement.query_map([&task.id], SessionRow::read)?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if rows.is_empty() {
        if wants_design_agent {
            return decline(format!(
                "Task \"{}\"'s Design agent has not run yet",
                task.title
            ));
        }
        let hint = if has_design_agent {
            ". Its Design agent has one: pass agent \"design\""
        } else {
            ""
        };
        return decline(format!(
            "No sessions found for task \"{}\"{hint}",
            task.title
        ));
    }
    let index = params.given("sessionIndex").and_then(Value::as_f64);
    let index = Number::new(index.unwrap_or(0.0));
    let have = rows.len();
    let picked = index.as_i64().and_then(|index| usize::try_from(index).ok());
    match picked.and_then(|index| rows.into_iter().nth(index)) {
        Some(row) => Ok(row),
        None => decline(format!(
            "sessionIndex {index} out of range (have {have} sessions)"
        )),
    }
}

/// `describeSessionFiles`: where each file is and whether it is there, and why the host did not say.
async fn describe_files(
    local_paths: &[String],
    session: &SessionRow,
    context: &CommandContext,
) -> (Vec<Value>, Option<String>) {
    let (paths, files) = (&context.app.paths, &context.app.session_files);
    if paths.location() == ValueLocation::Local {
        let entries = local_paths.iter().map(
            |path| json!({ "path": path, "exists": files.exists(path), "location": ValueLocation::Local }),
        );
        return (entries.collect(), None);
    }
    let cli_target = session.cli_target.as_deref();
    let host_paths: Vec<String> = local_paths
        .iter()
        .map(|path| paths.session_file_to_agent(path, cli_target))
        .collect();
    let presence = match context.app.remote.host_access() {
        None => Err("This project's host is not available.".to_owned()),
        Some(host) => {
            let presence = host.path_presence(host_paths.clone()).await;
            presence.map_err(|error| error.message().to_owned())
        }
    };
    let entries = local_paths.iter().zip(&host_paths).enumerate();
    let entries = entries.map(|(index, (local_path, path))| {
        let exists = presence
            .as_ref()
            .ok()
            .map(|presence| presence.get(index) == Some(&PathPresence::Present));
        json!({
            "path": path,
            "exists": exists,
            "location": ValueLocation::Host,
            "localPath": local_path,
            "localExists": files.exists(local_path),
        })
    });
    (entries.collect(), presence.err())
}

/// `locateNativeSessionFile`: the file in which the agent keeps the conversation itself.
async fn native_session_file(
    session: &SessionRow,
    context: &CommandContext,
) -> Result<Option<String>> {
    let histories = &context.app.histories;
    let agent_session_id = session
        .agent_session_id
        .as_ref()
        .filter(|id| !id.is_empty());
    let Some(agent_session_id) = agent_session_id else {
        return Ok(None);
    };
    if histories.agent(&session.session_type).is_none() {
        return Ok(None);
    }
    let conversation = StoredConversation {
        agent_session_id: agent_session_id.clone(),
        cwd: session.cwd.clone(),
        place: place_of_record(session.cli_target.as_deref()),
        reported_path: session.transcript_path.clone(),
    };
    let path = histories
        .locate(&session.session_type, &conversation)
        .await?;
    Ok(path.filter(|path| !path.is_empty()))
}

/// `get_session_files`
pub(crate) async fn get_session_files(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let session = resolve_session(params, context)?;
    let (platform, paths) = (context.app.platform, &context.app.paths);
    let folder = session_folder(context, &session.id);
    let output = session_output_paths(platform, &folder);
    let in_folder = |name: &str| platform.join(&[&folder, name]);
    let kept = [
        ("eventsJsonl", output.events_output_path),
        ("statusJson", output.status_output_path),
        ("settingsJson", in_folder("settings.json")),
        ("commandsJsonl", in_folder("commands.jsonl")),
        ("mcpJson", in_folder("mcp.json")),
        ("responsesDir", in_folder("responses")),
    ];
    let native = native_session_file(&session, context).await?;
    let has_native = native.is_some();
    let mut local_paths: Vec<String> = kept.iter().map(|(_, path)| path.clone()).collect();
    local_paths.extend(native);
    let (mut entries, host_error) = describe_files(&local_paths, &session, context).await;
    let native = if has_native { entries.pop() } else { None };
    let names = kept.iter().map(|(name, _)| (*name).to_owned());
    let files: Map<String, Value> = names.zip(entries).collect();
    let host_folder = paths.to_agent(&folder);
    let mut data = Map::new();
    let mut set = |name: &str, value: Value| {
        data.insert(name.to_owned(), value);
    };
    set("sessionId", json!(session.id));
    set("agentSessionId", json!(session.agent_session_id));
    set("taskId", json!(session.task_id));
    set("sessionType", json!(session.session_type));
    set("status", json!(session.status));
    set("cwd", json!(paths.to_agent(&session.cwd)));
    set("startedAt", json!(session.started_at));
    set("exitedAt", json!(session.exited_at));
    set("suspendedAt", json!(session.suspended_at));
    set("sessionDir", json!(host_folder));
    set("location", json!(paths.location()));
    if paths.location() == ValueLocation::Host {
        set("localCwd", json!(session.cwd));
        set("localSessionDir", json!(folder));
    }
    if let Some(error) = host_error.filter(|error| !error.is_empty()) {
        set("hostError", json!(error));
    }
    set("files", Value::Object(files));
    set("nativeSessionFile", json!(native));
    let status = session.status.as_deref().unwrap_or("Design agent");
    Ok(CommandResponse::told(
        format!("Session {} ({status}) at {host_folder}", session.id),
        Value::Object(data),
    ))
}

/// The first of these that is there and not null.
fn first_given<'a>(event: &'a Value, names: &[&str]) -> Option<&'a Value> {
    let mut values = names.iter().filter_map(|name| event.get(name));
    values.find(|value| !value.is_null())
}

/// When it happened, in milliseconds since 1970.
fn time_of(event: &Value) -> Option<f64> {
    match first_given(event, &["timestamp", "ts", "time"])? {
        Value::Number(time) => time.as_f64(),
        Value::String(text) => to_number(text).filter(|time| time.is_finite()).or_else(|| {
            let time = parse_date(text, &TimeZone::system()).filter(|time| *time != 0);
            time.map(|time| Number::from(time).get())
        }),
        _ => None,
    }
}

/// The last ones, as `slice(-tail)` takes them.
fn last(mut events: Vec<Value>, tail: f64) -> Vec<Value> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between 1 and 2000"
    )]
    let kept = tail as usize;
    events.drain(..events.len().saturating_sub(kept));
    events
}

/// `get_session_events`
pub(crate) async fn get_session_events(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let session = resolve_session(params, context)?;
    let platform = context.app.platform;
    let path = platform.join(&[&session_folder(context, &session.id), "events.jsonl"]);
    let is_on_host = context.app.paths.location() == ValueLocation::Host;
    let mut data = Map::new();
    data.insert("sessionId".to_owned(), json!(session.id));
    data.insert("eventsJsonlPath".to_owned(), json!(path));
    data.insert("location".to_owned(), json!(ValueLocation::Local));
    if is_on_host {
        data.insert("copy".to_owned(), json!(true));
    }
    let mut set = |name: &str, value: Value| {
        data.insert(name.to_owned(), value);
    };
    let files = &*context.app.session_files;
    if files.size(&path).await.is_err() {
        set("totalLines", json!(0));
        set("returned", json!(0));
        set("events", json!([]));
        let message = format!("No events.jsonl for session {}", session.id);
        return Ok(CommandResponse::told(message, Value::Object(data)));
    }
    let number = |name: &str| params.given(name).and_then(Value::as_f64);
    let tail = number("tail").unwrap_or(DEFAULT_TAIL).clamp(1.0, MAX_TAIL);
    let since = number("since");
    let types = params.given("eventTypes").and_then(Value::as_array);
    let types: HashSet<&str> = types
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let read = read_bounded_tail(files, &path, MAX_EVENTS_READ_BYTES.into()).await;
    let read = read.map_err(|error| CommandError::App(error.message.into()))?;
    let is_wanted = |event: &Value| {
        // A line of `0` or `""` counts as no event at all.
        if !is_truthy(event) {
            return false;
        }
        if let Some(since) = since
            && time_of(event).is_none_or(|time| time < since)
        {
            return false;
        }
        let kind = first_given(event, &["hook_event_name", "type", "event"]);
        types.is_empty()
            || kind
                .and_then(Value::as_str)
                .is_some_and(|kind| !kind.is_empty() && types.contains(kind))
    };
    let mut total_lines = 0;
    let mut events = Vec::new();
    for line in read.content.split('\n') {
        total_lines += 1;
        let event = parse_json(line).ok();
        events.extend(event.filter(|event| is_wanted(event)));
    }
    let events: Vec<Value> = last(events, tail).iter().map(rewritten).collect();
    let source = if is_on_host {
        "this computer's record of the session (you cannot open this file from the host)"
    } else {
        &path
    };
    let kilobytes = |bytes: f64| rounded(bytes / 1024.0);
    let truncation = if read.truncated {
        format!(
            " (file {}KB; scanned last {}KB)",
            kilobytes(Number::from(read.total_bytes).get()),
            kilobytes(MAX_EVENTS_READ_BYTES.into())
        )
    } else {
        String::new()
    };
    let message = format!("Returned {} events from {source}{truncation}", events.len());
    set("totalLines", json!(total_lines));
    set("returned", json!(events.len()));
    set("truncated", json!(read.truncated));
    set("totalBytes", json!(read.total_bytes));
    set("events", Value::Array(events));
    Ok(CommandResponse::told(message, Value::Object(data)))
}
