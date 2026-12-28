//! What the desktop sends about a session, a board and a diff, and how the phone reads it.
//!
//! The desktop builds these types and writes them as JSON. The parsers are the phone's: they check what
//! arrived, and read a part an older desktop leaves out as its default. Only [`parse_terminal_dimensions`]
//! runs on the desktop too, for a phone that resizes a terminal.
//!
//! Numbers the original only checks for being a number are `f64`, as they are there.

use serde::Serialize;
use serde_json::Value;

use crate::wire::record::{
    Fields, PayloadError, Record, count_from_one, named, record, text, texts, whole,
};

// === Transcript ===

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TranscriptBlock {
    Text {
        text: String,
        #[serde(flatten)]
        unknown: Record,
    },
    Thinking {
        text: String,
        #[serde(flatten)]
        unknown: Record,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
        #[serde(flatten)]
        unknown: Record,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptTurnUsage {
    pub input_tokens: f64,
    pub output_tokens: f64,
    pub cache_creation_input_tokens: f64,
    pub cache_read_input_tokens: f64,
}

wire_enum! {
    TranscriptSystemSubtype {
        Compaction = "compaction",
        Command = "command",
        CommandOutput = "command_output",
        SessionBoundary = "session_boundary",
    }
}

/// One entry of a conversation.
///
/// The original hands on an entry as it came, with members it does not know. They are in `unknown`, and
/// so is an optional member of the wrong type, which the original does not check. Only their place among
/// the other members is lost.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TranscriptEntry {
    User {
        uuid: String,
        ts: f64,
        text: String,
        #[serde(flatten)]
        unknown: Record,
    },
    Assistant {
        uuid: String,
        ts: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        agent_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        usage: Option<TranscriptTurnUsage>,
        blocks: Vec<TranscriptBlock>,
        #[serde(flatten)]
        unknown: Record,
    },
    ToolResult {
        uuid: String,
        ts: f64,
        tool_use_id: String,
        content: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        is_error: Option<bool>,
        #[serde(flatten)]
        unknown: Record,
    },
    System {
        uuid: String,
        ts: f64,
        subtype: TranscriptSystemSubtype,
        text: String,
        #[serde(flatten)]
        unknown: Record,
    },
}

/// Puts `entry` at `index` of the conversation, in place of the one there.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TranscriptUpsert {
    pub index: u64,
    pub entry: TranscriptEntry,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "mode",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum TranscriptEventPayload {
    Delta {
        revision: u64,
        total_entries: u64,
        upserts: Vec<TranscriptUpsert>,
    },
    /// The phone's copy is out of date, and it has to ask again.
    Reset { revision: u64, total_entries: u64 },
}

/// Takes a member out of `rest`, or leaves it there when `read` refuses it.
fn take<T>(rest: &mut Record, field: &str, read: impl FnOnce(&Value) -> Option<T>) -> Option<T> {
    let taken = rest.get(field).and_then(read)?;
    rest.shift_remove(field);
    Some(taken)
}

/// As [`take`], for a text. It is moved and not copied, since it can be a whole tool result.
fn take_text(rest: &mut Record, field: &str) -> Option<String> {
    rest.get(field)?.as_str()?;
    match rest.shift_remove(field) {
        Some(Value::String(text)) => Some(text),
        _ => None,
    }
}

fn transcript_block(value: Value) -> Option<TranscriptBlock> {
    let Value::Object(mut unknown) = value else {
        return None;
    };
    let kind = take_text(&mut unknown, "type")?;
    Some(match kind.as_str() {
        "text" => TranscriptBlock::Text {
            text: take_text(&mut unknown, "text")?,
            unknown,
        },
        "thinking" => TranscriptBlock::Thinking {
            text: take_text(&mut unknown, "text")?,
            unknown,
        },
        "tool_use" => TranscriptBlock::ToolUse {
            id: take_text(&mut unknown, "id")?,
            name: take_text(&mut unknown, "name")?,
            input: unknown.shift_remove("input")?,
            unknown,
        },
        _ => return None,
    })
}

/// Only an object with exactly these members, so nothing it holds is lost.
fn turn_usage(value: &Value) -> Option<TranscriptTurnUsage> {
    let usage = value.as_object().filter(|usage| usage.len() == 4)?;
    Some(TranscriptTurnUsage {
        input_tokens: usage.lenient("inputTokens", Value::as_f64)?,
        output_tokens: usage.lenient("outputTokens", Value::as_f64)?,
        cache_creation_input_tokens: usage.lenient("cacheCreationInputTokens", Value::as_f64)?,
        cache_read_input_tokens: usage.lenient("cacheReadInputTokens", Value::as_f64)?,
    })
}

fn transcript_entry(value: &Value) -> Option<TranscriptEntry> {
    let mut unknown = value.as_object()?.clone();
    let uuid = take_text(&mut unknown, "uuid")?;
    let ts = take(&mut unknown, "ts", Value::as_f64)?;
    let kind = take_text(&mut unknown, "kind")?;
    Some(match kind.as_str() {
        "user" => TranscriptEntry::User {
            uuid,
            ts,
            text: take_text(&mut unknown, "text")?,
            unknown,
        },
        "assistant" => TranscriptEntry::Assistant {
            uuid,
            ts,
            model: take_text(&mut unknown, "model"),
            agent_name: take_text(&mut unknown, "agentName"),
            usage: take(&mut unknown, "usage", turn_usage),
            blocks: match unknown.shift_remove("blocks")? {
                Value::Array(blocks) => blocks
                    .into_iter()
                    .map(transcript_block)
                    .collect::<Option<_>>()?,
                _ => return None,
            },
            unknown,
        },
        "tool_result" => TranscriptEntry::ToolResult {
            uuid,
            ts,
            tool_use_id: take_text(&mut unknown, "toolUseId")?,
            content: take_text(&mut unknown, "content")?,
            is_error: take(&mut unknown, "isError", Value::as_bool),
            unknown,
        },
        "system" => TranscriptEntry::System {
            uuid,
            ts,
            subtype: take(
                &mut unknown,
                "subtype",
                named(TranscriptSystemSubtype::from_wire),
            )?,
            text: take_text(&mut unknown, "text")?,
            unknown,
        },
        _ => return None,
    })
}

/// # Errors
/// When it is not a list, or an entry in it is bad.
pub fn parse_transcript_entries(payload: &Value) -> Result<Vec<TranscriptEntry>, PayloadError> {
    let entries = payload
        .as_array()
        .ok_or_else(|| PayloadError::new("transcript payload must be an array of entries"))?;
    let read = |(index, entry)| {
        transcript_entry(entry).ok_or_else(|| {
            PayloadError::new(format!("transcript payload entry {index} is malformed"))
        })
    };
    entries.iter().enumerate().map(read).collect()
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_transcript_event_payload(
    payload: &Value,
) -> Result<TranscriptEventPayload, PayloadError> {
    let context = "transcript payload";
    let payload = record(payload, context)?;
    payload.number("revision", context)?;
    payload.number("totalEntries", context)?;
    let revision = payload.required(
        "revision",
        whole,
        "transcript payload has an invalid \"revision\"",
    )?;
    let total_entries = payload.required(
        "totalEntries",
        whole,
        "transcript payload has an invalid \"totalEntries\"",
    )?;
    match payload.get("mode").and_then(Value::as_str) {
        Some("reset") => {
            return Ok(TranscriptEventPayload::Reset {
                revision,
                total_entries,
            });
        }
        Some("delta") => {}
        _ => {
            return Err(PayloadError::new(
                "transcript payload has an invalid \"mode\"",
            ));
        }
    }
    let upserts = payload
        .get("upserts")
        .and_then(Value::as_array)
        .ok_or_else(|| PayloadError::new("transcript delta is missing \"upserts\""))?;
    let read = |(position, upsert): (usize, &Value)| {
        let index = upsert.get("index").and_then(whole).ok_or_else(|| {
            PayloadError::new(format!(
                "transcript delta upsert {position} has an invalid \"index\""
            ))
        })?;
        let entry = upsert
            .get("entry")
            .and_then(transcript_entry)
            .ok_or_else(|| {
                PayloadError::new(format!(
                    "transcript delta upsert {position} has a malformed \"entry\""
                ))
            })?;
        Ok(TranscriptUpsert { index, entry })
    };
    Ok(TranscriptEventPayload::Delta {
        revision,
        total_entries,
        upserts: upserts
            .iter()
            .enumerate()
            .map(read)
            .collect::<Result<_, _>>()?,
    })
}

// === Terminal ===

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TerminalDimensions {
    pub cols: u16,
    pub rows: u16,
}

/// # Errors
/// When a side is missing, not whole, or outside 2 to 1000 columns and 1 to 1000 rows.
pub fn parse_terminal_dimensions(payload: &Value) -> Result<TerminalDimensions, PayloadError> {
    let context = "terminal dimensions";
    let dimensions = record(payload, context)?;
    dimensions.number("cols", context)?;
    dimensions.number("rows", context)?;
    let side = |least: u64| {
        move |value: &Value| {
            let side = whole(value).filter(|side| (least..=1000).contains(side))?;
            u16::try_from(side).ok()
        }
    };
    Ok(TerminalDimensions {
        cols: dimensions.required(
            "cols",
            side(2),
            "terminal dimensions have an invalid \"cols\"",
        )?,
        rows: dimensions.required(
            "rows",
            side(1),
            "terminal dimensions have an invalid \"rows\"",
        )?,
    })
}

// === Activity ===

wire_enum! {
    ActivityState {
        Thinking = "thinking",
        Idle = "idle",
        Permission = "permission",
    }
}

wire_enum! {
    /// What an agent that asks for permission waits for.
    PermissionWaitKind {
        Question = "question",
        Approval = "approval",
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

/// Why a session is active or idle. Members the original does not know are in `unknown`, as in
/// [`TranscriptEntry`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ActivityReason {
    Idle {
        #[serde(skip_serializing_if = "Option::is_none")]
        since: Option<f64>,
        /// The user stopped the agent. Written only when it is so.
        #[serde(skip_serializing_if = "is_false")]
        stopped: bool,
        #[serde(flatten)]
        unknown: Record,
    },
    Permission {
        #[serde(skip_serializing_if = "Option::is_none")]
        since: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        wait_kind: Option<PermissionWaitKind>,
        #[serde(flatten)]
        unknown: Record,
    },
    Tool {
        pending_count: f64,
        current_tool: Option<String>,
        #[serde(flatten)]
        unknown: Record,
    },
    Subagent {
        depth: f64,
        #[serde(flatten)]
        unknown: Record,
    },
    BackgroundShell {
        count: f64,
        ids: Vec<String>,
        #[serde(flatten)]
        unknown: Record,
    },
    TurnActive {
        #[serde(flatten)]
        unknown: Record,
    },
}

/// A member that may be missing, or `None` when it is there and is not a number.
fn take_since(rest: &mut Record) -> Option<Option<f64>> {
    match rest.shift_remove("since") {
        None => Some(None),
        Some(since) => since.as_f64().map(Some),
    }
}

/// Reads a reason, or `None` when it is bad.
///
/// A wait kind from a newer desktop is dropped, and so is a `stopped` that is not `true`.
#[must_use]
pub fn parse_activity_reason(value: &Value) -> Option<ActivityReason> {
    let mut unknown = value.as_object()?.clone();
    let kind = take_text(&mut unknown, "kind")?;
    Some(match kind.as_str() {
        "idle" => ActivityReason::Idle {
            since: take_since(&mut unknown)?,
            stopped: unknown.shift_remove("stopped") == Some(Value::Bool(true)),
            unknown,
        },
        "permission" => ActivityReason::Permission {
            since: take_since(&mut unknown)?,
            wait_kind: unknown
                .shift_remove("waitKind")
                .as_ref()
                .and_then(named(PermissionWaitKind::from_wire)),
            unknown,
        },
        "tool" => ActivityReason::Tool {
            pending_count: take(&mut unknown, "pendingCount", Value::as_f64)?,
            current_tool: match unknown.shift_remove("currentTool")? {
                Value::Null => None,
                Value::String(tool) => Some(tool),
                _ => return None,
            },
            unknown,
        },
        "subagent" => ActivityReason::Subagent {
            depth: take(&mut unknown, "depth", Value::as_f64)?,
            unknown,
        },
        "background-shell" => ActivityReason::BackgroundShell {
            count: take(&mut unknown, "count", Value::as_f64)?,
            ids: take(&mut unknown, "ids", texts)?,
            unknown,
        },
        "turn-active" => ActivityReason::TurnActive { unknown },
        _ => return None,
    })
}

/// Whether `value` is a reason. A wait kind that is not known makes it none, where
/// [`parse_activity_reason`] drops that member. Neither minds a `stopped` that is not `true`.
#[must_use]
pub fn is_activity_reason(value: &Value) -> bool {
    let known_wait = || {
        value
            .get("waitKind")
            .is_none_or(|kind| named(PermissionWaitKind::from_wire)(kind).is_some())
    };
    match parse_activity_reason(value) {
        Some(ActivityReason::Permission { .. }) => known_wait(),
        read => read.is_some(),
    }
}

/// What a session is doing. Either part is missing before the desktop knows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Activity {
    pub state: Option<ActivityState>,
    pub reason: Option<ActivityReason>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageContextWindow {
    pub used_percentage: f64,
    pub used_tokens: f64,
    pub cache_tokens: f64,
    pub total_input_tokens: f64,
    pub total_output_tokens: f64,
    pub context_window_size: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageCost {
    pub total_cost_usd: f64,
    pub total_duration_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageModel {
    pub id: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsage {
    pub context_window: UsageContextWindow,
    pub cost: UsageCost,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_count: Option<f64>,
    pub model: UsageModel,
}

/// # Errors
/// When a part it needs is missing or bad.
pub fn parse_session_usage(payload: &Value) -> Result<SessionUsage, PayloadError> {
    let usage = record(payload, "usage payload")?;
    let part = |field: &str| {
        usage
            .get(field)
            .and_then(Value::as_object)
            .ok_or_else(|| PayloadError::new(format!("usage payload is missing \"{field}\"")))
    };
    let (window, cost, model) = (part("contextWindow")?, part("cost")?, part("model")?);
    let tokens = |field: &str| window.number(field, "usage contextWindow");
    Ok(SessionUsage {
        context_window: UsageContextWindow {
            used_percentage: tokens("usedPercentage")?,
            used_tokens: tokens("usedTokens")?,
            cache_tokens: tokens("cacheTokens")?,
            total_input_tokens: tokens("totalInputTokens")?,
            total_output_tokens: tokens("totalOutputTokens")?,
            context_window_size: tokens("contextWindowSize")?,
        },
        cost: UsageCost {
            total_cost_usd: cost.number("totalCostUsd", "usage cost")?,
            total_duration_ms: cost.number("totalDurationMs", "usage cost")?,
        },
        tool_call_count: usage.lenient("toolCallCount", Value::as_f64),
        model: UsageModel {
            id: model.string("id", "usage model")?,
            display_name: model.string("displayName", "usage model")?,
            effort: model.lenient("effort", text),
        },
    })
}

/// What a finished task's sessions came to.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub session_id: String,
    pub total_cost_usd: f64,
    pub total_input_tokens: f64,
    pub total_output_tokens: f64,
    pub model_display_name: String,
    pub duration_ms: f64,
    pub tool_call_count: f64,
    pub compaction_count: f64,
    pub lines_added: f64,
    pub lines_removed: f64,
    pub files_changed: f64,
    pub task_created_at: String,
    pub started_at: String,
    pub exited_at: Option<String>,
    pub exit_code: Option<f64>,
}

/// # Errors
/// When a part it needs is missing or bad.
pub fn parse_session_summary(payload: &Value) -> Result<SessionSummary, PayloadError> {
    let summary = record(payload, "session summary payload")?;
    let string = |field: &str| summary.string(field, "session summary");
    let number = |field: &str| summary.number(field, "session summary");
    Ok(SessionSummary {
        session_id: string("sessionId")?,
        total_cost_usd: number("totalCostUsd")?,
        total_input_tokens: number("totalInputTokens")?,
        total_output_tokens: number("totalOutputTokens")?,
        model_display_name: string("modelDisplayName")?,
        duration_ms: number("durationMs")?,
        tool_call_count: number("toolCallCount")?,
        compaction_count: number("compactionCount")?,
        lines_added: number("linesAdded")?,
        lines_removed: number("linesRemoved")?,
        files_changed: number("filesChanged")?,
        task_created_at: string("taskCreatedAt")?,
        started_at: string("startedAt")?,
        exited_at: summary.lenient("exitedAt", text),
        exit_code: summary.lenient("exitCode", Value::as_f64),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvent {
    pub ts: f64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// # Errors
/// When the time or the type is missing.
pub fn parse_session_event(payload: &Value) -> Result<SessionEvent, PayloadError> {
    let event = record(payload, "session event payload")?;
    Ok(SessionEvent {
        ts: event.number("ts", "session event")?,
        kind: event.string("type", "session event")?,
        tool: event.lenient("tool", text),
        tool_id: event.lenient("toolId", text),
        detail: event.lenient("detail", text),
    })
}

// === Board ===

wire_enum! {
    /// The columns the app treats in a way of their own. Every other column has no role.
    BoardColumnRole {
        Todo = "todo",
        Done = "done",
    }
}

#[must_use]
pub fn is_todo_role(role: Option<&str>) -> bool {
    role == Some(BoardColumnRole::Todo.as_str())
}

#[must_use]
pub fn is_done_role(role: Option<&str>) -> bool {
    role == Some(BoardColumnRole::Done.as_str())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardColumn {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// A [`BoardColumnRole`], or one a newer desktop has.
    pub role: Option<String>,
    pub position: f64,
    pub color: String,
    pub icon: Option<String>,
    pub is_archived: bool,
    pub is_ghost: bool,
    /// Whether a task moved here starts an agent. `None` is an older desktop.
    pub spawns_session: Option<bool>,
}

/// # Errors
/// When a part it needs is missing or bad.
pub fn parse_board_column(value: &Value) -> Result<BoardColumn, PayloadError> {
    let context = "board column";
    let column = record(value, context)?;
    Ok(BoardColumn {
        id: column.string("id", context)?,
        name: column.string("name", context)?,
        description: column.lenient("description", text),
        role: column.lenient("role", text),
        position: column.number("position", context)?,
        color: column.string("color", context)?,
        icon: column.lenient("icon", text),
        is_archived: column.boolean("is_archived", context)?,
        is_ghost: column.boolean("is_ghost", context)?,
        spawns_session: column.lenient("spawns_session", Value::as_bool),
    })
}

wire_enum! {
    /// Who paused a task's session.
    PausedBy {
        Idle = "idle",
        Held = "held",
        System = "system",
    }
}

/// A task's workflow, as its card shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardTaskWorkflow {
    pub id: String,
    pub title: String,
    pub project_id: String,
    pub state: String,
    pub color_slot: f64,
    pub route: Vec<String>,
    pub waiting_for: Vec<String>,
    pub lock_reason: Option<String>,
    pub gate_target_id: Option<String>,
    pub automations_pausable: Option<bool>,
}

/// Where a queued session is in line.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardTaskQueuePlace {
    /// `column` or `global`, or a kind a newer desktop has.
    pub kind: String,
    pub position: u64,
    pub total: u64,
    pub column_name: Option<String>,
    pub max_agents: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardTaskArtifact {
    pub url: String,
    pub name: String,
}

/// The most artifacts the desktop sends for one task.
pub const BOARD_TASK_ARTIFACTS_MAX: usize = 20;
pub const BOARD_TASK_ARTIFACT_URL_MAX_LENGTH: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardTaskIssueLink {
    pub url: String,
    pub tracker: String,
    pub display_id: String,
    pub title: Option<String>,
}

/// The most linked issues the desktop sends for one task.
pub const BOARD_TASK_ISSUE_LINKS_MAX: usize = 20;
pub const BOARD_TASK_ISSUE_LINK_URL_MAX_LENGTH: usize = 2048;

/// A task as its card shows it. For `pr_merge_readiness`, and from `spawn_progress` on, `None` can also mean
/// an older desktop.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardTask {
    pub id: String,
    pub display_id: f64,
    pub title: String,
    pub description: String,
    pub swimlane_id: String,
    pub position: f64,
    pub agent: Option<String>,
    pub session_id: Option<String>,
    pub worktree_path: Option<String>,
    pub branch_name: Option<String>,
    pub pr_number: Option<f64>,
    pub pr_url: Option<String>,
    pub pr_state: Option<String>,
    pub pr_merge_readiness: Option<String>,
    pub base_branch: Option<String>,
    pub labels: Vec<String>,
    pub priority: f64,
    pub attachment_count: f64,
    pub archived_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// What a start in progress is doing.
    pub spawn_progress: Option<String>,
    pub resumable: Option<bool>,
    pub paused: Option<bool>,
    pub paused_session_id: Option<String>,
    /// A [`PausedBy`], or one a newer desktop has.
    pub paused_by: Option<String>,
    pub pausable: Option<bool>,
    pub automations_disabled: Option<bool>,
    pub workflow: Option<BoardTaskWorkflow>,
    pub queue_place: Option<BoardTaskQueuePlace>,
    pub artifacts: Option<Vec<BoardTaskArtifact>>,
    pub issue_links: Option<Vec<BoardTaskIssueLink>>,
    pub start_blocked_reason: Option<String>,
}

/// The labels, none when they are not a list, or an error when a list holds something else.
fn labels(row: &Record, context: &str) -> Result<Vec<String>, PayloadError> {
    match row.get("labels") {
        Some(labels) if labels.is_array() => texts(labels)
            .ok_or_else(|| PayloadError::new(format!("{context} is not a string array"))),
        _ => Ok(Vec::new()),
    }
}

/// # Errors
/// When a part it needs is missing or bad.
pub fn parse_board_task(value: &Value) -> Result<BoardTask, PayloadError> {
    let context = "board task";
    let task = record(value, context)?;
    let string = |field: &str| task.string(field, context);
    let number = |field: &str| task.number(field, context);
    let some_text = |field: &str| task.lenient(field, text);
    let some_flag = |field: &str| task.lenient(field, Value::as_bool);
    Ok(BoardTask {
        id: string("id")?,
        display_id: number("display_id")?,
        title: string("title")?,
        description: some_text("description").unwrap_or_default(),
        swimlane_id: string("swimlane_id")?,
        position: number("position")?,
        agent: some_text("agent"),
        session_id: some_text("session_id"),
        worktree_path: some_text("worktree_path"),
        branch_name: some_text("branch_name"),
        pr_number: task.lenient("pr_number", Value::as_f64),
        pr_url: some_text("pr_url"),
        pr_state: some_text("pr_state"),
        pr_merge_readiness: some_text("pr_merge_readiness"),
        base_branch: some_text("base_branch"),
        labels: labels(task, "board task labels")?,
        priority: task.lenient("priority", Value::as_f64).unwrap_or_default(),
        attachment_count: task
            .lenient("attachment_count", Value::as_f64)
            .unwrap_or_default(),
        archived_at: some_text("archived_at"),
        created_at: string("created_at")?,
        updated_at: string("updated_at")?,
        spawn_progress: some_text("spawn_progress"),
        resumable: some_flag("resumable"),
        paused: some_flag("paused"),
        paused_session_id: some_text("paused_session_id"),
        paused_by: some_text("paused_by"),
        pausable: some_flag("pausable"),
        automations_disabled: some_flag("automations_disabled"),
        workflow: task.lenient("workflow", parse_board_task_workflow),
        queue_place: task.lenient("queue_place", parse_board_task_queue_place),
        artifacts: task.lenient("artifacts", parse_board_task_artifacts),
        issue_links: task.lenient("issue_links", parse_board_task_issue_links),
        start_blocked_reason: some_text("start_blocked_reason"),
    })
}

/// Reads a place in line, or `None` when it makes no sense.
#[must_use]
pub fn parse_board_task_queue_place(value: &Value) -> Option<BoardTaskQueuePlace> {
    let place = value.as_object()?;
    let kind = place.lenient("kind", text)?;
    let position = place.lenient("position", count_from_one)?;
    Some(BoardTaskQueuePlace {
        kind,
        position,
        total: place
            .lenient("total", whole)
            .filter(|total| *total >= position)?,
        column_name: place.lenient("column_name", text),
        max_agents: place.lenient("max_agents", Value::as_f64),
    })
}

/// Reads a task's artifacts. A bad one is dropped alone.
#[must_use]
pub fn parse_board_task_artifacts(value: &Value) -> Option<Vec<BoardTaskArtifact>> {
    let read = |entry: &Value| {
        let entry = entry.as_object()?;
        Some(BoardTaskArtifact {
            url: entry.lenient("url", text)?,
            name: entry.lenient("name", text)?,
        })
    };
    Some(value.as_array()?.iter().filter_map(read).collect())
}

/// Reads a task's linked issues. A bad one is dropped alone.
#[must_use]
pub fn parse_board_task_issue_links(value: &Value) -> Option<Vec<BoardTaskIssueLink>> {
    let read = |entry: &Value| {
        let entry = entry.as_object()?;
        Some(BoardTaskIssueLink {
            url: entry.lenient("url", text)?,
            tracker: entry.lenient("tracker", text)?,
            display_id: entry.lenient("display_id", text)?,
            title: entry.lenient("title", text),
        })
    };
    Some(value.as_array()?.iter().filter_map(read).collect())
}

/// Reads a task's workflow, or `None` when it cannot be named.
#[must_use]
pub fn parse_board_task_workflow(value: &Value) -> Option<BoardTaskWorkflow> {
    let workflow = value.as_object()?;
    let names = |field: &str| {
        let list = workflow.get(field).and_then(Value::as_array);
        list.into_iter().flatten().filter_map(text).collect()
    };
    Some(BoardTaskWorkflow {
        id: workflow.lenient("id", text)?,
        title: workflow.lenient("title", text)?,
        project_id: workflow.lenient("project_id", text)?,
        state: workflow
            .lenient("state", text)
            .unwrap_or_else(|| "running".to_owned()),
        color_slot: workflow.lenient("color_slot", Value::as_f64).unwrap_or(1.0),
        route: names("route"),
        waiting_for: names("waiting_for"),
        lock_reason: workflow.lenient("lock_reason", text),
        gate_target_id: workflow.lenient("gate_target_id", text),
        automations_pausable: workflow.lenient("automations_pausable", Value::as_bool),
    })
}

/// A running Command Terminal.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTerminal {
    pub session_id: String,
    pub project_id: String,
    pub slot: f64,
    pub name: String,
    /// Whether the name is one the user or the agent gave, not the numbered default.
    pub named: bool,
    pub activity: Activity,
}

/// # Errors
/// When a part it needs is missing or bad. A bad activity reads as not known.
pub fn parse_command_terminal(value: &Value) -> Result<CommandTerminal, PayloadError> {
    let context = "command terminal";
    let terminal = record(value, context)?;
    let activity = terminal.get("activity").and_then(Value::as_object);
    Ok(CommandTerminal {
        session_id: terminal.string("sessionId", context)?,
        project_id: terminal.string("projectId", context)?,
        slot: terminal.number("slot", context)?,
        name: terminal.string("name", context)?,
        named: terminal.boolean("named", context)?,
        activity: Activity {
            state: activity
                .and_then(|activity| activity.lenient("state", named(ActivityState::from_wire))),
            reason: activity.and_then(|activity| activity.lenient("reason", parse_activity_reason)),
        },
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BacklogItem {
    pub id: String,
    pub title: String,
    pub description: String,
    pub priority: f64,
    pub labels: Vec<String>,
    pub position: f64,
    pub item_type: Option<String>,
    pub external_url: Option<String>,
    pub attachment_count: f64,
    pub created_at: String,
    pub updated_at: String,
}

/// # Errors
/// When a part it needs is missing or bad.
pub fn parse_backlog_item(value: &Value) -> Result<BacklogItem, PayloadError> {
    let context = "backlog item";
    let item = record(value, context)?;
    Ok(BacklogItem {
        id: item.string("id", context)?,
        title: item.string("title", context)?,
        description: item.lenient("description", text).unwrap_or_default(),
        priority: item.lenient("priority", Value::as_f64).unwrap_or_default(),
        labels: labels(item, "backlog item labels")?,
        position: item.number("position", context)?,
        item_type: item.lenient("item_type", text),
        external_url: item.lenient("external_url", text),
        attachment_count: item
            .lenient("attachment_count", Value::as_f64)
            .unwrap_or_default(),
        created_at: item.string("created_at", context)?,
        updated_at: item.string("updated_at", context)?,
    })
}

// === Diff ===

wire_enum! {
    /// Git's own letters.
    DiffFileStatus {
        Added = "A",
        Modified = "M",
        Deleted = "D",
        Renamed = "R",
        Copied = "C",
        Untracked = "U",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffFile {
    pub path: String,
    pub status: DiffFileStatus,
    pub insertions: f64,
    pub deletions: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub binary: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffFileList {
    pub files: Vec<DiffFile>,
    pub total_insertions: f64,
    pub total_deletions: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffFileContent {
    pub original: String,
    pub modified: String,
    pub language: String,
}

fn diff_file((index, value): (usize, &Value)) -> Result<DiffFile, PayloadError> {
    let context = format!("diff file entry {index}");
    let file = record(value, &context)?;
    let status = file.string("status", &context)?;
    let status = DiffFileStatus::from_wire(&status)
        .ok_or_else(|| PayloadError::new(format!("{context} has an invalid \"status\"")))?;
    Ok(DiffFile {
        path: file.string("path", &context)?,
        status,
        insertions: file.number("insertions", &context)?,
        deletions: file.number("deletions", &context)?,
        old_path: file.lenient("oldPath", text),
        binary: file.boolean("binary", &context)?,
    })
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_diff_file_list(payload: &Value) -> Result<DiffFileList, PayloadError> {
    let context = "diff file list";
    let list = record(payload, context)?;
    let files = list
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| PayloadError::new("diff file list is missing \"files\""))?;
    Ok(DiffFileList {
        files: files
            .iter()
            .enumerate()
            .map(diff_file)
            .collect::<Result<_, _>>()?,
        total_insertions: list.number("totalInsertions", context)?,
        total_deletions: list.number("totalDeletions", context)?,
    })
}

/// # Errors
/// When a part is missing or bad.
pub fn parse_diff_file_content(payload: &Value) -> Result<DiffFileContent, PayloadError> {
    let context = "diff file content";
    let content = record(payload, context)?;
    Ok(DiffFileContent {
        original: content.string("original", context)?,
        modified: content.string("modified", context)?,
        language: content.string("language", context)?,
    })
}
