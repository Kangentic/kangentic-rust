//! What each verb's request and answer hold.
//!
//! The desktop reads every request through [`parse_capability_request_payload`], since a phone wrote it.
//! The answers have parsers too, for the phone's side. Both sides refuse a bad part, and the parsers drop
//! what they do not know, so one side can be newer than the other.

use std::fmt;

use indexmap::IndexMap;
use serde::{Serialize, Serializer};
use serde_json::Value;

use super::base64url::base64_url_decode;
use super::record::{
    Fields, PayloadError, Record, count_from_one, filled_text, named, record, required_list,
    safe_whole, text, texts, whole,
};
use crate::capabilities::verbs::CapabilityVerb;
use crate::crypto::primitives::AEAD_KEY_LENGTH;
use crate::crypto::push::PushCategory;
use crate::events::payloads::{
    Activity, ActivityState, BacklogItem, BoardColumn, BoardTask, CommandTerminal, DiffFileContent,
    DiffFileList, SessionSummary, SessionUsage, TerminalDimensions, TranscriptEntry,
    parse_activity_reason, parse_backlog_item, parse_board_column, parse_board_task,
    parse_command_terminal, parse_diff_file_content, parse_diff_file_list, parse_session_summary,
    parse_session_usage, parse_terminal_dimensions, parse_transcript_entries,
};

/// An `ok` that is always `true`. A refusal is a failed response, never a payload.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AlwaysTrue;

impl Serialize for AlwaysTrue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(true)
    }
}

fn always_true(value: &Value) -> Option<AlwaysTrue> {
    (value == &Value::Bool(true)).then_some(AlwaysTrue)
}

/// Reads `null` as `None`, and anything else with `read`.
fn nullable<T>(read: impl FnOnce(&Value) -> Option<T>) -> impl FnOnce(&Value) -> Option<Option<T>> {
    move |value| {
        if value.is_null() {
            Some(None)
        } else {
            read(value).map(Some)
        }
    }
}

fn list<T>(
    values: &[Value],
    read: impl FnMut(&Value) -> Result<T, PayloadError>,
) -> Result<Vec<T>, PayloadError> {
    values.iter().map(read).collect()
}

fn optional_list<'a>(
    payload: &'a Record,
    field: &str,
    error: &str,
) -> Result<Option<&'a [Value]>, PayloadError> {
    payload
        .get(field)
        .map(|_| required_list(payload, field, error))
        .transpose()
}

// === read-stream ===

wire_enum! {
    ReadStreamAction {
        Subscribe = "subscribe",
        Unsubscribe = "unsubscribe",
        TranscriptWindow = "transcript-window",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadStreamRequest {
    pub session_id: String,
    pub action: ReadStreamAction,
    /// Asks for the entries before this one. Without it, for the newest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_index: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    /// `false` leaves the terminal's output out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<bool>,
}

fn parse_read_stream_request(payload: &Value) -> Result<ReadStreamRequest, PayloadError> {
    let payload = record(payload, "read-stream payload")?;
    Ok(ReadStreamRequest {
        session_id: payload.required(
            "sessionId",
            text,
            "read-stream payload missing \"sessionId\"",
        )?,
        action: payload.required(
            "action",
            named(ReadStreamAction::from_wire),
            "read-stream payload has an invalid \"action\"",
        )?,
        before_index: payload.optional(
            "beforeIndex",
            whole,
            "read-stream payload has an invalid \"beforeIndex\"",
        )?,
        limit: payload.optional(
            "limit",
            count_from_one,
            "read-stream payload has an invalid \"limit\"",
        )?,
        terminal: payload.optional(
            "terminal",
            Value::as_bool,
            "read-stream payload has an invalid \"terminal\"",
        )?,
    })
}

wire_enum! {
    SessionStatus {
        Running = "running",
        Queued = "queued",
        Suspended = "suspended",
        Exited = "exited",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadStreamResponse {
    pub scrollback: String,
    pub activity: Activity,
    pub usage: Option<SessionUsage>,
    pub awaited_prompt_id: Option<String>,
    /// Left out by an older desktop, and `null` when no labels were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub awaited_prompt_options: Option<Option<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pty_dimensions: Option<TerminalDimensions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_status: Option<SessionStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resuming: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resumable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_on_open_offered: Option<bool>,
}

/// # Errors
/// When a part it needs is missing or bad.
pub fn parse_read_stream_response(payload: &Value) -> Result<ReadStreamResponse, PayloadError> {
    let payload = record(payload, "read-stream response")?;
    let flag = |field: &str| {
        payload.optional(
            field,
            Value::as_bool,
            &format!("read-stream response has an invalid \"{field}\""),
        )
    };
    let scrollback = payload.required(
        "scrollback",
        text,
        "read-stream response is missing \"scrollback\"",
    )?;
    let activity = payload
        .get("activity")
        .and_then(Value::as_object)
        .ok_or_else(|| PayloadError::new("read-stream response is missing \"activity\""))?;
    let activity = Activity {
        state: activity.required(
            "state",
            nullable(named(ActivityState::from_wire)),
            "read-stream response has an invalid activity \"state\"",
        )?,
        reason: activity.required(
            "reason",
            nullable(parse_activity_reason),
            "read-stream response has an invalid activity \"reason\"",
        )?,
    };
    let awaited_prompt_id = payload.required(
        "awaitedPromptId",
        nullable(text),
        "read-stream response has an invalid \"awaitedPromptId\"",
    )?;
    let usage = payload.get("usage").filter(|usage| !usage.is_null());
    Ok(ReadStreamResponse {
        scrollback,
        activity,
        usage: usage.map(parse_session_usage).transpose()?,
        awaited_prompt_id,
        awaited_prompt_options: payload.optional(
            "awaitedPromptOptions",
            nullable(texts),
            "read-stream response has an invalid \"awaitedPromptOptions\"",
        )?,
        pty_dimensions: payload
            .get("ptyDimensions")
            .map(parse_terminal_dimensions)
            .transpose()?,
        session_status: payload.optional(
            "sessionStatus",
            named(SessionStatus::from_wire),
            "read-stream response has an invalid \"sessionStatus\"",
        )?,
        resuming: flag("resuming")?,
        resumable: flag("resumable")?,
        resume_on_open_offered: flag("resumeOnOpenOffered")?,
    })
}

/// One stretch of a conversation, for [`ReadStreamAction::TranscriptWindow`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptWindowResponse {
    pub revision: u64,
    pub total_entries: u64,
    pub start_index: u64,
    pub entries: Vec<TranscriptEntry>,
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_transcript_window_response(
    payload: &Value,
) -> Result<TranscriptWindowResponse, PayloadError> {
    let payload = record(payload, "transcript-window response")?;
    let number = |field: &str| {
        payload.required(
            field,
            whole,
            &format!("transcript-window response has an invalid \"{field}\""),
        )
    };
    Ok(TranscriptWindowResponse {
        revision: number("revision")?,
        total_entries: number("totalEntries")?,
        start_index: number("startIndex")?,
        entries: parse_transcript_entries(payload.get("entries").unwrap_or(&Value::Null))?,
    })
}

// === read-board ===

wire_enum! {
    /// `Sessions` is the short form: only the tasks with an agent, with one starting, or paused with an offer
    /// to resume, and a count for each column.
    ReadBoardView {
        Full = "full",
        Sessions = "sessions",
    }
}

wire_enum! {
    ReadBoardAction {
        Subscribe = "subscribe",
        Unsubscribe = "unsubscribe",
        /// One page of finished tasks.
        Archived = "archived",
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadBoardRequest {
    /// Without it, the answer is the list of projects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<ReadBoardAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<ReadBoardView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
}

fn parse_read_board_request(payload: &Value) -> Result<ReadBoardRequest, PayloadError> {
    let payload = record(payload, "read-board payload")?;
    Ok(ReadBoardRequest {
        project_id: payload.optional(
            "projectId",
            text,
            "read-board payload has a non-string \"projectId\"",
        )?,
        action: payload.optional(
            "action",
            named(ReadBoardAction::from_wire),
            "read-board payload has an invalid \"action\"",
        )?,
        view: payload.optional(
            "view",
            named(ReadBoardView::from_wire),
            "read-board payload has an invalid \"view\"",
        )?,
        limit: payload.optional(
            "limit",
            count_from_one,
            "read-board payload has an invalid \"limit\"",
        )?,
        offset: payload.optional(
            "offset",
            whole,
            "read-board payload has an invalid \"offset\"",
        )?,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReadBoardProjectGroup {
    pub id: String,
    pub name: String,
    pub position: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadBoardProject {
    pub id: String,
    pub name: String,
    /// `#rrggbb`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The desktop writes `null` for a project in no group. Reading leaves it out, as the original does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadBoardProjectList {
    pub projects: Vec<ReadBoardProject>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<ReadBoardProjectGroup>>,
    /// Whether the desktop holds a push key for this phone. Left out, it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_registered: Option<bool>,
}

/// One board of a project that has several. Two boards may have columns of one name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReadBoardProjectBoard {
    pub id: String,
    pub name: String,
    pub columns: Vec<BoardColumn>,
}

/// One priority of the board's scale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PriorityLevel {
    pub label: String,
    pub color: String,
}

/// The color of a priority whose own cannot be read.
pub const PRIORITY_FALLBACK_COLOR: &str = "#6b7280";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadBoardSnapshot {
    pub project_id: String,
    /// Those of the first board. A phone that does not read `boards` shows that one alone.
    pub columns: Vec<BoardColumn>,
    /// Every board in the desktop's order, the first one included. Left out, the project has one board, and `columns`
    /// is all of it. A task is on the board that has its column.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boards: Option<Vec<ReadBoardProjectBoard>>,
    /// The tasks of every board, so one can be in a column that `columns` does not have. A phone takes a task that is
    /// missing from the full view for closed.
    pub tasks: Vec<BoardTask>,
    /// Only an older desktop sends it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backlog: Option<Vec<BacklogItem>>,
    /// `#rrggbb`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_ticket_numbers: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_task_priority: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_task_labels: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_task_artifacts: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_task_issues: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_task_pull_requests: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<ReadBoardView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_counts_by_column_id: Option<IndexMap<String, u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_terminals: Option<Vec<CommandTerminal>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_terminals_offered: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub earlier_conversations_offered: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_on_open_offered: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachments_offered: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull_request_checks_offered: Option<bool>,
    /// What this phone may do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub granted_capabilities: Option<Vec<CapabilityVerb>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priorities: Option<Vec<PriorityLevel>>,
}

/// One page of finished tasks.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadBoardArchived {
    pub project_id: String,
    pub archived_tasks: Vec<BoardTask>,
    pub archived_total_count: f64,
    pub summaries_by_task_id: IndexMap<String, SessionSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ReadBoardResponse {
    Projects(ReadBoardProjectList),
    Snapshot(Box<ReadBoardSnapshot>),
    Archived(ReadBoardArchived),
}

fn accent_color(value: &Value) -> Option<String> {
    let color = value.as_str()?;
    let digits = color.strip_prefix('#')?;
    let valid = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    valid.then(|| color.to_owned())
}

fn optional_accent_color(
    payload: &Record,
    field: &str,
    context: &str,
) -> Result<Option<String>, PayloadError> {
    let error = format!("{context} has an invalid accent color (expected \"#rrggbb\")");
    payload.optional(field, accent_color, &error)
}

fn parse_project((index, value): (usize, &Value)) -> Result<ReadBoardProject, PayloadError> {
    let context = format!("read-board project {index}");
    let named = || {
        let project = value.as_object()?;
        Some((
            project,
            project.lenient("id", text)?,
            project.lenient("name", text)?,
        ))
    };
    let (project, id, name) =
        named().ok_or_else(|| PayloadError::new(format!("{context} is malformed")))?;
    Ok(ReadBoardProject {
        id,
        name,
        color: optional_accent_color(project, "color", &context)?,
        group_id: project.lenient("groupId", text).map(Some),
        position: project.lenient("position", Value::as_f64),
    })
}

fn project_group(value: &Value) -> Option<ReadBoardProjectGroup> {
    let group = value.as_object()?;
    Some(ReadBoardProjectGroup {
        id: group.lenient("id", text)?,
        name: group.lenient("name", text)?,
        position: group.lenient("position", Value::as_f64)?,
    })
}

fn project_board((index, value): (usize, &Value)) -> Result<ReadBoardProjectBoard, PayloadError> {
    let parts = || {
        let board = value.as_object()?;
        Some((
            board.lenient("id", text)?,
            board.lenient("name", text)?,
            board.get("columns")?.as_array()?,
        ))
    };
    let (id, name, columns) = parts()
        .ok_or_else(|| PayloadError::new(format!("read-board board {index} is malformed")))?;
    Ok(ReadBoardProjectBoard {
        id,
        name,
        columns: list(columns, parse_board_column)?,
    })
}

/// As strict as the columns beside it.
fn project_boards(payload: &Record) -> Result<Option<Vec<ReadBoardProjectBoard>>, PayloadError> {
    let boards = optional_list(
        payload,
        "boards",
        "read-board response has a non-array \"boards\"",
    )?;
    boards
        .map(|boards| boards.iter().enumerate().map(project_board).collect())
        .transpose()
}

fn priority_level((index, value): (usize, &Value)) -> PriorityLevel {
    let level = value.as_object();
    PriorityLevel {
        label: level
            .and_then(|level| level.lenient("label", text))
            .unwrap_or_else(|| format!("P{index}")),
        color: level
            .and_then(|level| level.lenient("color", accent_color))
            .unwrap_or_else(|| PRIORITY_FALLBACK_COLOR.to_owned()),
    }
}

/// Counts by column. A count that is not a whole number from 0 is dropped alone.
fn task_counts(value: &Value) -> Option<IndexMap<String, u64>> {
    let counts = value.as_object()?.iter();
    Some(
        counts
            .filter_map(|(column, count)| Some((column.clone(), whole(count)?)))
            .collect(),
    )
}

/// Summaries by task. A bad one is dropped alone.
fn summaries(value: &Value) -> Option<IndexMap<String, SessionSummary>> {
    let summaries = value.as_object()?.iter();
    let read = |(task, summary): (&String, &Value)| {
        Some((task.clone(), parse_session_summary(summary).ok()?))
    };
    Some(summaries.filter_map(read).collect())
}

fn parse_archived(payload: &Record, tasks: &[Value]) -> Result<ReadBoardArchived, PayloadError> {
    Ok(ReadBoardArchived {
        project_id: payload.required(
            "projectId",
            text,
            "read-board archived response is missing \"projectId\"",
        )?,
        archived_total_count: payload.required(
            "archivedTotalCount",
            Value::as_f64,
            "read-board archived response is missing \"archivedTotalCount\"",
        )?,
        archived_tasks: list(tasks, parse_board_task)?,
        summaries_by_task_id: payload
            .optional(
                "summariesByTaskId",
                summaries,
                "read-board archived response has a non-object \"summariesByTaskId\"",
            )?
            .unwrap_or_default(),
    })
}

fn parse_snapshot(payload: &Record) -> Result<ReadBoardSnapshot, PayloadError> {
    let flag = |field: &str| {
        payload.optional(
            field,
            Value::as_bool,
            &format!("read-board response has a non-boolean \"{field}\""),
        )
    };
    let project_id = payload.required(
        "projectId",
        text,
        "read-board response is missing \"projectId\"",
    )?;
    let columns = required_list(
        payload,
        "columns",
        "read-board response is missing \"columns\"",
    )?;
    let tasks = required_list(payload, "tasks", "read-board response is missing \"tasks\"")?;
    let backlog = optional_list(
        payload,
        "backlog",
        "read-board response has a non-array \"backlog\"",
    )?;
    let show_ticket_numbers = flag("showTicketNumbers")?;
    let show_task_priority = flag("showTaskPriority")?;
    let show_task_artifacts = flag("showTaskArtifacts")?;
    let show_task_issues = flag("showTaskIssues")?;
    let show_task_pull_requests = flag("showTaskPullRequests")?;
    let show_task_labels = flag("showTaskLabels")?;
    let view = payload.optional(
        "view",
        named(ReadBoardView::from_wire),
        "read-board response has an invalid \"view\"",
    )?;
    let command_terminals = optional_list(
        payload,
        "commandTerminals",
        "read-board response has a non-array \"commandTerminals\"",
    )?;
    let command_terminals_offered = flag("commandTerminalsOffered")?;
    let earlier_conversations_offered = flag("earlierConversationsOffered")?;
    let resume_on_open_offered = flag("resumeOnOpenOffered")?;
    let attachments_offered = flag("attachmentsOffered")?;
    let pull_request_checks_offered = flag("pullRequestChecksOffered")?;
    let granted_capabilities = payload.optional(
        "grantedCapabilities",
        texts,
        "read-board response has an invalid \"grantedCapabilities\"",
    )?;
    let priorities = optional_list(
        payload,
        "priorities",
        "read-board response has a non-array \"priorities\"",
    )?;
    Ok(ReadBoardSnapshot {
        project_id,
        columns: list(columns, parse_board_column)?,
        boards: project_boards(payload)?,
        tasks: list(tasks, parse_board_task)?,
        backlog: backlog
            .map(|items| list(items, parse_backlog_item))
            .transpose()?,
        project_color: optional_accent_color(payload, "projectColor", "read-board snapshot")?,
        show_ticket_numbers,
        show_task_priority,
        show_task_labels,
        show_task_artifacts,
        show_task_issues,
        show_task_pull_requests,
        view,
        task_counts_by_column_id: payload.optional(
            "taskCountsByColumnId",
            task_counts,
            "read-board response has a non-object \"taskCountsByColumnId\"",
        )?,
        command_terminals: command_terminals
            .map(|terminals| list(terminals, parse_command_terminal))
            .transpose()?,
        command_terminals_offered,
        earlier_conversations_offered,
        resume_on_open_offered,
        attachments_offered,
        pull_request_checks_offered,
        granted_capabilities: granted_capabilities.map(|names| {
            names
                .iter()
                .filter_map(|name| CapabilityVerb::from_wire(name))
                .collect()
        }),
        priorities: priorities
            .map(|levels| levels.iter().enumerate().map(priority_level).collect()),
    })
}

/// Reads any of the three answers. What it holds says which one it is.
///
/// # Errors
/// When a part it needs is missing or bad.
pub fn parse_read_board_response(payload: &Value) -> Result<ReadBoardResponse, PayloadError> {
    let payload = record(payload, "read-board response")?;
    // An archived page has a projectId as well, so it is asked for first.
    if let Some(tasks) = payload.get("archivedTasks").and_then(Value::as_array) {
        return parse_archived(payload, tasks).map(ReadBoardResponse::Archived);
    }
    if let Some(projects) = payload.get("projects").and_then(Value::as_array) {
        return Ok(ReadBoardResponse::Projects(ReadBoardProjectList {
            projects: projects
                .iter()
                .enumerate()
                .map(parse_project)
                .collect::<Result<_, _>>()?,
            groups: payload
                .get("groups")
                .and_then(Value::as_array)
                .map(|groups| groups.iter().filter_map(project_group).collect()),
            push_registered: payload.lenient("pushRegistered", Value::as_bool),
        }));
    }
    Ok(ReadBoardResponse::Snapshot(Box::new(parse_snapshot(
        payload,
    )?)))
}

// === read-diff ===

wire_enum! {
    ReadDiffScope {
        Working = "working",
        Staged = "staged",
        Branch = "branch",
    }
}

wire_enum! {
    ReadDiffAction {
        Subscribe = "subscribe",
        Unsubscribe = "unsubscribe",
        PullRequestChecks = "pull-request-checks",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadDiffRequest {
    /// Without it, the diff is of the project's own folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub project_id: String,
    /// Asks for one file's two texts. Without it, for the list of files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<ReadDiffScope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<ReadDiffAction>,
}

fn parse_read_diff_request(payload: &Value) -> Result<ReadDiffRequest, PayloadError> {
    let payload = record(payload, "read-diff payload")?;
    let request = ReadDiffRequest {
        task_id: payload.optional(
            "taskId",
            text,
            "read-diff payload has a non-string \"taskId\"",
        )?,
        project_id: payload.required(
            "projectId",
            text,
            "read-diff payload missing \"projectId\"",
        )?,
        file_path: payload.optional(
            "filePath",
            text,
            "read-diff payload has a non-string \"filePath\"",
        )?,
        scope: payload.optional(
            "scope",
            named(ReadDiffScope::from_wire),
            "read-diff payload has an invalid \"scope\"",
        )?,
        action: payload.optional(
            "action",
            named(ReadDiffAction::from_wire),
            "read-diff payload has an invalid \"action\"",
        )?,
    };
    let names_no_task = request.task_id.as_deref().unwrap_or_default().is_empty();
    if request.action == Some(ReadDiffAction::PullRequestChecks) && names_no_task {
        return Err(PayloadError::new(
            "read-diff pull-request-checks payload missing \"taskId\"",
        ));
    }
    Ok(request)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ReadDiffResponse {
    Files(DiffFileList),
    Content(DiffFileContent),
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_read_diff_response(payload: &Value) -> Result<ReadDiffResponse, PayloadError> {
    if record(payload, "read-diff response")?.contains_key("files") {
        parse_diff_file_list(payload).map(ReadDiffResponse::Files)
    } else {
        parse_diff_file_content(payload).map(ReadDiffResponse::Content)
    }
}

/// How long the desktop answers more than one phone from the same read of the checks.
pub const PULL_REQUEST_CHECKS_SHARED_READ_MS: u64 = 10_000;
pub const PULL_REQUEST_CHECKS_POLL_MS: u64 = 30_000;
pub const PULL_REQUEST_CHECKS_TIMEOUT_MS: u64 = 60_000;

wire_enum! {
    PullRequestCheckStatus {
        Passed = "passed",
        Failed = "failed",
        Pending = "pending",
        Skipped = "skipped",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PullRequestCheck {
    pub id: String,
    pub name: String,
    pub group: Option<String>,
    pub url: String,
    pub status: PullRequestCheckStatus,
}

/// Where the desktop has to sign in before it can read the checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignInRequired {
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestChecks {
    pub checks: Vec<PullRequestCheck>,
    pub checks_page_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in_required: Option<SignInRequired>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestChecksResponse {
    /// `None` when the task has no pull request to read.
    pub pull_request_checks: Option<PullRequestChecks>,
}

fn pull_request_check(value: &Value) -> Option<PullRequestCheck> {
    let check = value.as_object()?;
    Some(PullRequestCheck {
        id: check.lenient("id", text)?,
        name: check.lenient("name", text)?,
        group: check.lenient("group", nullable(text))?,
        url: check.lenient("url", text)?,
        status: check.lenient("status", named(PullRequestCheckStatus::from_wire))?,
    })
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_pull_request_checks_response(
    payload: &Value,
) -> Result<PullRequestChecksResponse, PayloadError> {
    let payload = record(payload, "pull-request-checks response")?;
    let no_checks = "pull-request-checks response is missing \"checks\"";
    let listed = match payload.get("pullRequestChecks") {
        Some(Value::Null) => {
            return Ok(PullRequestChecksResponse {
                pull_request_checks: None,
            });
        }
        Some(Value::Object(listed)) => listed,
        _ => return Err(PayloadError::new(no_checks)),
    };
    let checks = required_list(listed, "checks", no_checks)?;
    let checks_page_url = listed.required(
        "checksPageUrl",
        nullable(text),
        "pull-request-checks response has an invalid \"checksPageUrl\"",
    )?;
    let sign_in_required = listed.optional(
        "signInRequired",
        |sign_in| {
            Some(SignInRequired {
                host: sign_in.as_object()?.lenient("host", text)?,
            })
        },
        "pull-request-checks response has an invalid \"signInRequired\"",
    )?;
    let read = |(index, check)| {
        pull_request_check(check).ok_or_else(|| {
            PayloadError::new(format!(
                "pull-request-checks response check {index} is malformed"
            ))
        })
    };
    Ok(PullRequestChecksResponse {
        pull_request_checks: Some(PullRequestChecks {
            checks: checks
                .iter()
                .enumerate()
                .map(read)
                .collect::<Result<_, _>>()?,
            checks_page_url,
            sign_in_required,
        }),
    })
}

// === send-user-message ===

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserMessage {
    pub session_id: String,
    pub text: String,
    /// Files uploaded before, which go in with the message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_ids: Option<Vec<String>>,
}

/// Asks the desktop to send the task's agent the problems of its pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "action",
    rename = "pull-request-problems",
    rename_all = "camelCase"
)]
pub struct SendPullRequestProblems {
    pub task_id: String,
    pub project_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum SendUserMessageRequest {
    Message(UserMessage),
    PullRequestProblems(SendPullRequestProblems),
}

fn parse_send_user_message_request(
    payload: &Value,
) -> Result<SendUserMessageRequest, PayloadError> {
    let payload = record(payload, "send-user-message payload")?;
    if payload.contains_key("action") {
        return parse_pull_request_problems(payload)
            .map(SendUserMessageRequest::PullRequestProblems);
    }
    Ok(SendUserMessageRequest::Message(UserMessage {
        session_id: payload.required(
            "sessionId",
            text,
            "send-user-message payload missing \"sessionId\"",
        )?,
        text: payload.required("text", text, "send-user-message payload missing \"text\"")?,
        upload_ids: payload
            .get("uploadIds")
            .map(|ids| upload_ids(Some(ids), "send-user-message"))
            .transpose()?,
    }))
}

fn parse_pull_request_problems(payload: &Record) -> Result<SendPullRequestProblems, PayloadError> {
    if payload.get("action").and_then(Value::as_str) != Some("pull-request-problems") {
        return Err(PayloadError::new(
            "send-user-message payload has an invalid \"action\"",
        ));
    }
    let of_a_message = ["sessionId", "text", "uploadIds"];
    if let Some(field) = of_a_message
        .into_iter()
        .find(|field| payload.contains_key(*field))
    {
        return Err(PayloadError::new(format!(
            "send-user-message pull-request-problems payload must not carry \"{field}\""
        )));
    }
    let id = |field: &str| {
        payload.required(
            field,
            filled_text,
            &format!("send-user-message pull-request-problems payload missing \"{field}\""),
        )
    };
    Ok(SendPullRequestProblems {
        task_id: id("taskId")?,
        project_id: id("projectId")?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SendUserMessageResponse {
    pub delivered: bool,
}

/// How long the phone waits for the problems to be read and sent.
pub const PULL_REQUEST_PROBLEMS_TIMEOUT_MS: u64 = 150_000;

wire_enum! {
    PullRequestProblemsOutcome {
        Sent = "sent",
        /// Kept for the task's next agent.
        Held = "held",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SendPullRequestProblemsResponse {
    pub outcome: PullRequestProblemsOutcome,
    pub count: f64,
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_send_pull_request_problems_response(
    payload: &Value,
) -> Result<SendPullRequestProblemsResponse, PayloadError> {
    let payload = record(payload, "pull-request-problems response")?;
    Ok(SendPullRequestProblemsResponse {
        outcome: payload.required(
            "outcome",
            named(PullRequestProblemsOutcome::from_wire),
            "pull-request-problems response has an invalid \"outcome\"",
        )?,
        count: payload.required(
            "count",
            Value::as_f64,
            "pull-request-problems response is missing \"count\"",
        )?,
    })
}

// === move-task ===

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveTaskRequest {
    pub task_id: String,
    pub target_swimlane_id: String,
    pub target_position: f64,
    pub project_id: String,
    /// The person has seen that work would be lost.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm_unsaved_work: Option<bool>,
}

fn parse_move_task_request(payload: &Value) -> Result<MoveTaskRequest, PayloadError> {
    let payload = record(payload, "move-task payload")?;
    let id = |field: &str| {
        payload.required(
            field,
            text,
            &format!("move-task payload missing \"{field}\""),
        )
    };
    Ok(MoveTaskRequest {
        task_id: id("taskId")?,
        target_swimlane_id: id("targetSwimlaneId")?,
        target_position: payload.required(
            "targetPosition",
            Value::as_f64,
            "move-task payload missing \"targetPosition\"",
        )?,
        project_id: id("projectId")?,
        confirm_unsaved_work: payload.optional(
            "confirmUnsavedWork",
            Value::as_bool,
            "move-task payload has a non-boolean \"confirmUnsavedWork\"",
        )?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MoveTaskResponse {
    pub ok: bool,
}

/// What a refused move would lose. It comes with the `unsaved-work` code.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnsavedWorkRefusal {
    pub uncommitted_file_count: f64,
    pub unpushed_commit_count: f64,
}

/// # Errors
/// When a count is missing.
pub fn parse_unsaved_work_refusal(
    payload: Option<&Value>,
) -> Result<UnsavedWorkRefusal, PayloadError> {
    let payload = record(
        payload.unwrap_or(&Value::Null),
        "unsaved-work refusal payload",
    )?;
    let count = |field: &str| {
        payload.required(
            field,
            Value::as_f64,
            &format!("unsaved-work refusal payload missing \"{field}\""),
        )
    };
    Ok(UnsavedWorkRefusal {
        uncommitted_file_count: count("uncommittedFileCount")?,
        unpushed_commit_count: count("unpushedCommitCount")?,
    })
}

// === start-session and pause-session ===

wire_enum! {
    StartSessionTrigger {
        /// The person only opened the task, so the desktop starts nothing that costs money.
        Open = "open",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartSessionRequest {
    pub task_id: String,
    pub project_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger: Option<StartSessionTrigger>,
}

fn parse_start_session_request(payload: &Value) -> Result<StartSessionRequest, PayloadError> {
    let payload = record(payload, "start-session payload")?;
    Ok(StartSessionRequest {
        task_id: payload.required("taskId", text, "start-session payload missing \"taskId\"")?,
        project_id: payload.required(
            "projectId",
            text,
            "start-session payload missing \"projectId\"",
        )?,
        // Refused when unknown. Dropped, it would read as a plain start, which costs money.
        trigger: payload.optional(
            "trigger",
            named(StartSessionTrigger::from_wire),
            "start-session payload has an invalid \"trigger\"",
        )?,
    })
}

wire_enum! {
    StartSessionOutcome {
        Starting = "starting",
        Live = "live",
        NotEligible = "not-eligible",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartSessionResponse {
    pub ok: bool,
    pub outcome: StartSessionOutcome,
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_start_session_response(payload: &Value) -> Result<StartSessionResponse, PayloadError> {
    let payload = record(payload, "start-session response")?;
    Ok(StartSessionResponse {
        ok: payload.required(
            "ok",
            Value::as_bool,
            "start-session response missing \"ok\"",
        )?,
        outcome: payload.required(
            "outcome",
            named(StartSessionOutcome::from_wire),
            "start-session response has an invalid \"outcome\"",
        )?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseSessionRequest {
    pub task_id: String,
    pub project_id: String,
}

fn parse_pause_session_request(payload: &Value) -> Result<PauseSessionRequest, PayloadError> {
    let payload = record(payload, "pause-session payload")?;
    Ok(PauseSessionRequest {
        task_id: payload.required("taskId", text, "pause-session payload missing \"taskId\"")?,
        project_id: payload.required(
            "projectId",
            text,
            "pause-session payload missing \"projectId\"",
        )?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PauseSessionResponse {
    pub ok: bool,
}

/// # Errors
/// When `ok` is missing.
pub fn parse_pause_session_response(payload: &Value) -> Result<PauseSessionResponse, PayloadError> {
    let payload = record(payload, "pause-session response")?;
    Ok(PauseSessionResponse {
        ok: payload.required(
            "ok",
            Value::as_bool,
            "pause-session response missing \"ok\"",
        )?,
    })
}

// === command-terminal ===

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "action",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum CommandTerminalRequest {
    Start {
        project_id: String,
    },
    Resume {
        project_id: String,
        agent_session_id: String,
    },
    ListEarlier {
        project_id: String,
    },
    Stop {
        session_id: String,
    },
}

fn parse_command_terminal_request(payload: &Value) -> Result<CommandTerminalRequest, PayloadError> {
    let payload = record(payload, "command-terminal payload")?;
    let action = payload
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let id = |field: &str, read: fn(&Value) -> Option<String>| {
        payload.required(
            field,
            read,
            &format!("command-terminal {action} payload missing \"{field}\""),
        )
    };
    Ok(match action {
        "start" => CommandTerminalRequest::Start {
            project_id: id("projectId", text)?,
        },
        "resume" => CommandTerminalRequest::Resume {
            project_id: id("projectId", text)?,
            agent_session_id: id("agentSessionId", filled_text)?,
        },
        "list-earlier" => CommandTerminalRequest::ListEarlier {
            project_id: id("projectId", text)?,
        },
        "stop" => CommandTerminalRequest::Stop {
            session_id: id("sessionId", text)?,
        },
        _ => {
            return Err(PayloadError::new(
                "command-terminal payload has an invalid \"action\"",
            ));
        }
    })
}

/// Answers a start and a resume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTerminalStartResponse {
    pub ok: AlwaysTrue,
    pub session_id: String,
    pub slot: u64,
    pub name: String,
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_command_terminal_start_response(
    payload: &Value,
) -> Result<CommandTerminalStartResponse, PayloadError> {
    let payload = record(payload, "command-terminal start response")?;
    Ok(CommandTerminalStartResponse {
        ok: payload.required(
            "ok",
            always_true,
            "command-terminal start response missing \"ok\"",
        )?,
        session_id: payload.required(
            "sessionId",
            text,
            "command-terminal start response missing \"sessionId\"",
        )?,
        slot: payload.required(
            "slot",
            count_from_one,
            "command-terminal start response has an invalid \"slot\"",
        )?,
        name: payload.required(
            "name",
            text,
            "command-terminal start response missing \"name\"",
        )?,
    })
}

/// A conversation that ended and can be started again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTerminalEarlierConversation {
    pub agent_session_id: String,
    pub name: Option<String>,
    pub ended_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTerminalEarlierResponse {
    pub ok: AlwaysTrue,
    pub project_id: String,
    pub conversations: Vec<CommandTerminalEarlierConversation>,
}

fn earlier_conversation(value: &Value) -> Option<CommandTerminalEarlierConversation> {
    let conversation = value.as_object()?;
    Some(CommandTerminalEarlierConversation {
        agent_session_id: conversation.lenient("agentSessionId", filled_text)?,
        name: conversation.lenient("name", nullable(text))?,
        ended_at: conversation.lenient("endedAt", text)?,
    })
}

/// Reads the earlier conversations. A bad one is dropped alone.
///
/// # Errors
/// When a part is missing or bad.
pub fn parse_command_terminal_earlier_response(
    payload: &Value,
) -> Result<CommandTerminalEarlierResponse, PayloadError> {
    let payload = record(payload, "command-terminal list-earlier response")?;
    Ok(CommandTerminalEarlierResponse {
        ok: payload.required(
            "ok",
            always_true,
            "command-terminal list-earlier response missing \"ok\"",
        )?,
        project_id: payload.required(
            "projectId",
            text,
            "command-terminal list-earlier response missing \"projectId\"",
        )?,
        conversations: required_list(
            payload,
            "conversations",
            "command-terminal list-earlier response missing \"conversations\"",
        )?
        .iter()
        .filter_map(earlier_conversation)
        .collect(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandTerminalStopResponse {
    pub ok: AlwaysTrue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum CommandTerminalResponse {
    Start(CommandTerminalStartResponse),
    Stop(CommandTerminalStopResponse),
    Earlier(CommandTerminalEarlierResponse),
}

// === upload-attachment ===

pub const UPLOAD_ATTACHMENT_MAX_BYTES: u64 = 10 * 1024 * 1024;
pub const UPLOAD_PIECE_MAX_BYTES: u64 = 256 * 1024;
pub const UPLOAD_IDS_PER_REQUEST_MAX: usize = 10;

/// The steps of an upload. The phone sends pieces in order, and the desktop picks where the file goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "action",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum UploadAttachmentRequest {
    Begin {
        project_id: String,
        filename: String,
        media_type: String,
        size_bytes: u64,
    },
    Piece {
        upload_id: String,
        offset: u64,
        /// Base64url.
        data: String,
    },
    Status {
        upload_id: String,
    },
    Finish {
        upload_id: String,
    },
    Discard {
        upload_id: String,
    },
    /// Types the files' paths into a session.
    Paste {
        session_id: String,
        upload_ids: Vec<String>,
    },
}

fn upload_ids(value: Option<&Value>, verb: &str) -> Result<Vec<String>, PayloadError> {
    let ids = value
        .and_then(Value::as_array)
        .filter(|ids| !ids.is_empty())
        .ok_or_else(|| {
            PayloadError::new(format!(
                "{verb} payload has an empty or malformed \"uploadIds\""
            ))
        })?;
    if ids.len() > UPLOAD_IDS_PER_REQUEST_MAX {
        return Err(PayloadError::new(format!(
            "{verb} payload names more than {UPLOAD_IDS_PER_REQUEST_MAX} \"uploadIds\""
        )));
    }
    let read: Option<Vec<String>> = ids.iter().map(filled_text).collect();
    read.ok_or_else(|| PayloadError::new(format!("{verb} payload has a malformed \"uploadIds\"")))
}

fn parse_upload_attachment_request(
    payload: &Value,
) -> Result<UploadAttachmentRequest, PayloadError> {
    let payload = record(payload, "upload-attachment payload")?;
    let action = payload
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let part = |field: &str, read: fn(&Value) -> Option<String>| {
        payload.required(
            field,
            read,
            &format!("upload-attachment {action} \"{field}\" missing"),
        )
    };
    let size = |field: &str| {
        payload.required(
            field,
            safe_whole,
            &format!("upload-attachment {action} has an invalid \"{field}\""),
        )
    };
    let upload_id = || part("uploadId", filled_text);
    Ok(match action {
        "begin" => UploadAttachmentRequest::Begin {
            project_id: part("projectId", filled_text)?,
            filename: part("filename", filled_text)?,
            media_type: part("mediaType", text)?,
            size_bytes: size("sizeBytes")?,
        },
        "piece" => UploadAttachmentRequest::Piece {
            upload_id: upload_id()?,
            offset: size("offset")?,
            data: part("data", filled_text)?,
        },
        "status" => UploadAttachmentRequest::Status {
            upload_id: upload_id()?,
        },
        "finish" => UploadAttachmentRequest::Finish {
            upload_id: upload_id()?,
        },
        "discard" => UploadAttachmentRequest::Discard {
            upload_id: upload_id()?,
        },
        "paste" => UploadAttachmentRequest::Paste {
            session_id: part("sessionId", filled_text)?,
            upload_ids: upload_ids(payload.get("uploadIds"), "upload-attachment paste")?,
        },
        _ => {
            return Err(PayloadError::new(
                "upload-attachment payload has an invalid \"action\"",
            ));
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadBeginResponse {
    pub upload_id: String,
    /// The most bytes one piece may hold.
    pub piece_bytes: u64,
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_upload_begin_response(payload: &Value) -> Result<UploadBeginResponse, PayloadError> {
    let payload = record(payload, "upload-attachment begin response")?;
    let upload_id = payload.required(
        "uploadId",
        filled_text,
        "upload-attachment begin response \"uploadId\" missing",
    )?;
    let piece_bytes = payload.required(
        "pieceBytes",
        |bytes| safe_whole(bytes).filter(|bytes| *bytes > 0),
        "upload-attachment begin response has an invalid \"pieceBytes\"",
    )?;
    Ok(UploadBeginResponse {
        upload_id,
        piece_bytes: piece_bytes.min(UPLOAD_PIECE_MAX_BYTES),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadPieceResponse {
    pub received_bytes: u64,
}

fn received_bytes(payload: &Value, action: &str) -> Result<u64, PayloadError> {
    payload
        .get("receivedBytes")
        .and_then(safe_whole)
        .ok_or_else(|| {
            PayloadError::new(format!(
                "upload-attachment {action} response has an invalid \"receivedBytes\""
            ))
        })
}

/// # Errors
/// When the count is missing or bad.
pub fn parse_upload_piece_response(payload: &Value) -> Result<UploadPieceResponse, PayloadError> {
    Ok(UploadPieceResponse {
        received_bytes: received_bytes(payload, "piece")?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadStatusResponse {
    pub received_bytes: u64,
    pub finished: bool,
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_upload_status_response(payload: &Value) -> Result<UploadStatusResponse, PayloadError> {
    let received_bytes = received_bytes(payload, "status")?;
    let finished = payload
        .get("finished")
        .and_then(Value::as_bool)
        .ok_or_else(|| {
            PayloadError::new("upload-attachment status response missing \"finished\"")
        })?;
    Ok(UploadStatusResponse {
        received_bytes,
        finished,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadFinishResponse {
    pub upload_id: String,
    pub size_bytes: u64,
    pub media_type: String,
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_upload_finish_response(payload: &Value) -> Result<UploadFinishResponse, PayloadError> {
    let payload = record(payload, "upload-attachment finish response")?;
    Ok(UploadFinishResponse {
        upload_id: payload.required(
            "uploadId",
            filled_text,
            "upload-attachment finish response \"uploadId\" missing",
        )?,
        size_bytes: payload.required(
            "sizeBytes",
            safe_whole,
            "upload-attachment finish response has an invalid \"sizeBytes\"",
        )?,
        media_type: payload.required(
            "mediaType",
            text,
            "upload-attachment finish response missing \"mediaType\"",
        )?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadDiscardResponse {
    pub discarded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UploadPasteResponse {
    pub pasted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum UploadAttachmentResponse {
    Begin(UploadBeginResponse),
    Piece(UploadPieceResponse),
    Status(UploadStatusResponse),
    Finish(UploadFinishResponse),
    Discard(UploadDiscardResponse),
    Paste(UploadPasteResponse),
}

// === answer-permission-prompt ===

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerPermissionPromptRequest {
    pub session_id: String,
    /// The desktop drops an answer to a prompt that is no longer open.
    pub prompt_id: String,
    pub keystrokes: String,
}

fn parse_answer_permission_prompt_request(
    payload: &Value,
) -> Result<AnswerPermissionPromptRequest, PayloadError> {
    let payload = record(payload, "answer-permission-prompt payload")?;
    let part = |field: &str| {
        payload.required(
            field,
            text,
            &format!("answer-permission-prompt payload missing \"{field}\""),
        )
    };
    Ok(AnswerPermissionPromptRequest {
        session_id: part("sessionId")?,
        prompt_id: part("promptId")?,
        keystrokes: part("keystrokes")?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnswerPermissionPromptResponse {
    pub answered: bool,
}

// === interactive-terminal ===

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub enum InteractiveTerminalAction {
    /// What a request that names no action means.
    Write {
        data: String,
    },
    Resize {
        dimensions: TerminalDimensions,
    },
    /// Gives the terminal's size back to the desktop.
    ReleaseSize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractiveTerminalRequest {
    pub session_id: String,
    #[serde(flatten)]
    pub action: InteractiveTerminalAction,
}

fn parse_interactive_terminal_request(
    payload: &Value,
) -> Result<InteractiveTerminalRequest, PayloadError> {
    let payload = record(payload, "interactive-terminal payload")?;
    let session_id = payload.required(
        "sessionId",
        text,
        "interactive-terminal payload missing \"sessionId\"",
    )?;
    let action = payload.optional(
        "action",
        text,
        "interactive-terminal payload has an invalid \"action\"",
    )?;
    let action = match action.as_deref().unwrap_or("write") {
        "write" => InteractiveTerminalAction::Write {
            data: payload.required(
                "data",
                text,
                "interactive-terminal payload missing \"data\"",
            )?,
        },
        "resize" => InteractiveTerminalAction::Resize {
            dimensions: parse_terminal_dimensions(
                payload.get("dimensions").unwrap_or(&Value::Null),
            )?,
        },
        "release-size" => InteractiveTerminalAction::ReleaseSize,
        _ => {
            return Err(PayloadError::new(
                "interactive-terminal payload has an invalid \"action\"",
            ));
        }
    };
    Ok(InteractiveTerminalRequest { session_id, action })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum InteractiveTerminalResponse {
    Write { written: bool },
    Resize { resized: bool, cols_changed: bool },
    ReleaseSize { released: bool },
}

// === board-tool-read and board-tool-write ===

/// Names one of the desktop's own task and board commands. No agent and no MCP is involved.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardToolRequest {
    /// Checked against the verb's own list by the desktop, not here.
    pub tool: String,
    pub params: Value,
}

fn parse_board_tool_request(payload: &Value) -> Result<BoardToolRequest, PayloadError> {
    let payload = record(payload, "board-tool payload")?;
    Ok(BoardToolRequest {
        tool: payload.required("tool", text, "board-tool payload missing \"tool\"")?,
        params: payload.required(
            "params",
            |params| Some(params.clone()),
            "board-tool payload missing a JSON \"params\"",
        )?,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardToolResponse {
    pub result: Value,
}

// === register-push ===

wire_enum! {
    RegisterPushAction {
        Register = "register",
        Unregister = "unregister",
    }
}

wire_enum! {
    PushPlatform {
        Android = "android",
        Ios = "ios",
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterPushRequest {
    pub action: RegisterPushAction,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expo_push_token: Option<String>,
    /// The key the desktop seals this phone's notifications with, as base64url. It holds 32 bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_key_base64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<PushPlatform>,
    /// What to notify about. Without it, everything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<PushCategory>>,
    /// The phone can remove a notification that is settled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accepts_clears: Option<bool>,
}

/// Leaves the token and the key out, so they cannot reach a log.
impl fmt::Debug for RegisterPushRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RegisterPushRequest")
            .field("action", &self.action)
            .field("platform", &self.platform)
            .field("categories", &self.categories)
            .field("accepts_clears", &self.accepts_clears)
            .finish_non_exhaustive()
    }
}

/// # Errors
/// When a part is bad, or a registration has no token or no key.
pub fn parse_register_push_request(payload: &Value) -> Result<RegisterPushRequest, PayloadError> {
    let payload = record(payload, "register-push payload")?;
    let action = payload.required(
        "action",
        named(RegisterPushAction::from_wire),
        "register-push payload has an invalid \"action\"",
    )?;
    let expo_push_token = payload.optional(
        "expoPushToken",
        text,
        "register-push payload has a non-string \"expoPushToken\"",
    )?;
    let push_key_base64 = payload.optional(
        "pushKeyBase64",
        text,
        "register-push payload has a non-string \"pushKeyBase64\"",
    )?;
    if let Some(key) = &push_key_base64 {
        let decoded = base64_url_decode(key).map_err(|_| {
            PayloadError::new("register-push payload has a malformed \"pushKeyBase64\"")
        })?;
        if decoded.len() != AEAD_KEY_LENGTH {
            return Err(PayloadError::new(format!(
                "register-push payload \"pushKeyBase64\" must decode to {AEAD_KEY_LENGTH} bytes"
            )));
        }
    }
    let platform = payload.optional(
        "platform",
        named(PushPlatform::from_wire),
        "register-push payload has an invalid \"platform\"",
    )?;
    let categories = payload.optional(
        "categories",
        texts,
        "register-push payload has a malformed \"categories\"",
    )?;
    let accepts_clears = payload.optional(
        "acceptsClears",
        Value::as_bool,
        "register-push payload has a non-boolean \"acceptsClears\"",
    )?;
    if action == RegisterPushAction::Register {
        let missing = if expo_push_token.is_none() {
            Some("expoPushToken")
        } else if push_key_base64.is_none() {
            Some("pushKeyBase64")
        } else {
            None
        };
        if let Some(field) = missing {
            return Err(PayloadError::new(format!(
                "register-push register payload missing \"{field}\""
            )));
        }
    }
    Ok(RegisterPushRequest {
        action,
        expo_push_token,
        push_key_base64,
        platform,
        // A category from a newer phone is dropped, so it can still register.
        categories: categories.map(|names| {
            names
                .iter()
                .filter_map(|name| PushCategory::from_wire(name))
                .collect()
        }),
        accepts_clears,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RegisterPushResponse {
    pub registered: bool,
}

// === every request ===

/// A request that was checked, by its verb.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum CapabilityRequestPayload {
    ReadStream(ReadStreamRequest),
    ReadBoard(ReadBoardRequest),
    ReadDiff(ReadDiffRequest),
    SendUserMessage(SendUserMessageRequest),
    MoveTask(MoveTaskRequest),
    AnswerPermissionPrompt(AnswerPermissionPromptRequest),
    InteractiveTerminal(InteractiveTerminalRequest),
    BoardToolRead(BoardToolRequest),
    BoardToolWrite(BoardToolRequest),
    RegisterPush(RegisterPushRequest),
    StartSession(StartSessionRequest),
    PauseSession(PauseSessionRequest),
    CommandTerminal(CommandTerminalRequest),
    UploadAttachment(UploadAttachmentRequest),
}

/// Checks what a phone sent for `verb`. Nothing may act on a payload before this.
///
/// # Errors
/// When a part is missing or bad. The text goes back to the phone.
pub fn parse_capability_request_payload(
    verb: CapabilityVerb,
    payload: &Value,
) -> Result<CapabilityRequestPayload, PayloadError> {
    use CapabilityRequestPayload as Request;
    use CapabilityVerb as Verb;
    match verb {
        Verb::ReadStream => parse_read_stream_request(payload).map(Request::ReadStream),
        Verb::ReadBoard => parse_read_board_request(payload).map(Request::ReadBoard),
        Verb::ReadDiff => parse_read_diff_request(payload).map(Request::ReadDiff),
        Verb::SendUserMessage => {
            parse_send_user_message_request(payload).map(Request::SendUserMessage)
        }
        Verb::MoveTask => parse_move_task_request(payload).map(Request::MoveTask),
        Verb::AnswerPermissionPrompt => {
            parse_answer_permission_prompt_request(payload).map(Request::AnswerPermissionPrompt)
        }
        Verb::InteractiveTerminal => {
            parse_interactive_terminal_request(payload).map(Request::InteractiveTerminal)
        }
        Verb::BoardToolRead => parse_board_tool_request(payload).map(Request::BoardToolRead),
        Verb::BoardToolWrite => parse_board_tool_request(payload).map(Request::BoardToolWrite),
        Verb::RegisterPush => parse_register_push_request(payload).map(Request::RegisterPush),
        Verb::StartSession => parse_start_session_request(payload).map(Request::StartSession),
        Verb::PauseSession => parse_pause_session_request(payload).map(Request::PauseSession),
        Verb::CommandTerminal => {
            parse_command_terminal_request(payload).map(Request::CommandTerminal)
        }
        Verb::UploadAttachment => {
            parse_upload_attachment_request(payload).map(Request::UploadAttachment)
        }
    }
}
