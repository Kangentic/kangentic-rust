//! Turns the app's rows into what a phone reads.
//!
//! The phone gets only the fields it knows. A new one in the app's row stays here until the protocol has it.

use kangentic_protocol::events::payloads::{
    self as wire, BOARD_TASK_ARTIFACT_URL_MAX_LENGTH, BOARD_TASK_ARTIFACTS_MAX,
    BOARD_TASK_ISSUE_LINK_URL_MAX_LENGTH, BOARD_TASK_ISSUE_LINKS_MAX, BoardTaskQueuePlace,
    PausedBy,
};
use kangentic_protocol::wire::payloads::{
    PullRequestCheck, PullRequestCheckStatus, PullRequestChecks, SignInRequired,
};
use kangentic_shared_content::artifacts::task_artifacts::artifact_display_name;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::QueuePlace;
use kangentic_shared_domain::terminal::strip_ansi_control_codes;
use kangentic_shared_types::{
    ActivityReason, BacklogTask, Number, OrUnknown, PRChecks, SessionEvent, SessionSummary,
    SessionUsage, StartBlockedReason, SuspendedBy, Swimlane, Task, TaskArtifact, TaskIssueLink,
    TranscriptBlock, TranscriptEntry,
};
use serde::Serialize;
use serde_json::{Map, Value, json};

fn number(value: Option<Number>) -> Option<f64> {
    value.map(Number::get)
}

#[must_use]
pub fn pull_request_checks_wire(listed: PRChecks) -> PullRequestChecks {
    let checks = listed.checks.into_iter().map(|check| PullRequestCheck {
        // The app's own connectors know no other status.
        status: PullRequestCheckStatus::from_wire(check.status.as_str())
            .unwrap_or(PullRequestCheckStatus::Pending),
        id: check.id,
        name: check.name,
        group: check.group,
        url: check.url,
    });
    PullRequestChecks {
        checks: checks.collect(),
        checks_page_url: listed.checks_page_url,
        sign_in_required: listed
            .sign_in_required
            .map(|needed| SignInRequired { host: needed.host }),
    }
}

/// How long `JSON.stringify` makes it.
fn json_length(value: &impl Serialize) -> usize {
    json_text(value).1
}

/// `JSON.stringify(value)` and its length.
pub(crate) fn json_text(value: &impl Serialize) -> (String, usize) {
    // A transcript has only texts, numbers and lists, which JSON always holds.
    let text = js::stringify(&serde_json::to_value(value).unwrap_or_default());
    let length = js::length(&text);
    (text, length)
}

/// A tool input past this is sent as its beginning. A write of a large file would fill a frame alone.
const TOOL_INPUT_MAX: usize = 32 * 1024;
const TOOL_INPUT_PREVIEW: usize = 2 * 1024;

fn clamp_tool_input(input: &Value) -> Value {
    let (serialized, length) = json_text(input);
    if length <= TOOL_INPUT_MAX {
        return input.clone();
    }
    json!({
        "truncated": true,
        "originalChars": length,
        "preview": js::first_units(&serialized, TOOL_INPUT_PREVIEW),
    })
}

/// The blocks of one answer past this are left out.
const ENTRY_BLOCKS_MAX: usize = 128 * 1024;

fn clamp_blocks(blocks: Vec<wire::TranscriptBlock>) -> Vec<wire::TranscriptBlock> {
    let count = blocks.len();
    let mut total = 0;
    let mut kept = Vec::with_capacity(count);
    for block in blocks {
        total += json_length(&block);
        if total > ENTRY_BLOCKS_MAX {
            let left_out = count - kept.len();
            kept.push(wire::TranscriptBlock::Text {
                text: format!(
                    "[{left_out} more block(s) omitted: this entry exceeded the per-entry size budget]"
                ),
                unknown: Map::new(),
            });
            break;
        }
        kept.push(block);
    }
    kept
}

/// `None` for a block only another version of the app knows.
fn transcript_block_wire(block: &TranscriptBlock) -> Option<wire::TranscriptBlock> {
    let unknown = Map::new();
    Some(match block {
        TranscriptBlock::Text { text } => wire::TranscriptBlock::Text {
            text: text.clone(),
            unknown,
        },
        TranscriptBlock::Thinking { text } => wire::TranscriptBlock::Thinking {
            text: text.clone(),
            unknown,
        },
        TranscriptBlock::ToolUse {
            id, name, input, ..
        } => wire::TranscriptBlock::ToolUse {
            id: id.clone(),
            name: name.clone(),
            input: clamp_tool_input(input),
            unknown,
        },
        TranscriptBlock::Unknown(_) => return None,
    })
}

#[must_use]
pub fn transcript_entry_wire(entry: &TranscriptEntry) -> wire::TranscriptEntry {
    let unknown = Map::new();
    match entry {
        TranscriptEntry::User { uuid, ts, text, .. } => wire::TranscriptEntry::User {
            uuid: uuid.clone(),
            ts: ts.get(),
            text: text.clone(),
            unknown,
        },
        TranscriptEntry::Assistant {
            uuid,
            ts,
            model,
            agent_name,
            usage,
            blocks,
            ..
        } => wire::TranscriptEntry::Assistant {
            uuid: uuid.clone(),
            ts: ts.get(),
            model: model.clone(),
            agent_name: agent_name.clone(),
            usage: usage.as_ref().map(|usage| wire::TranscriptTurnUsage {
                input_tokens: usage.input_tokens.get(),
                output_tokens: usage.output_tokens.get(),
                cache_creation_input_tokens: usage.cache_creation_input_tokens.get(),
                cache_read_input_tokens: usage.cache_read_input_tokens.get(),
            }),
            blocks: clamp_blocks(blocks.iter().filter_map(transcript_block_wire).collect()),
            unknown,
        },
        TranscriptEntry::ToolResult {
            uuid,
            ts,
            tool_use_id,
            content,
            is_error,
            ..
        } => wire::TranscriptEntry::ToolResult {
            uuid: uuid.clone(),
            ts: ts.get(),
            tool_use_id: tool_use_id.clone(),
            content: content.clone(),
            is_error: *is_error,
            unknown,
        },
        TranscriptEntry::System {
            uuid,
            ts,
            subtype,
            text,
            ..
        } => wire::TranscriptEntry::System {
            uuid: uuid.clone(),
            ts: ts.get(),
            // The protocol has no word for `truncated`, which a phone would refuse the whole answer for.
            subtype: wire::TranscriptSystemSubtype::from_wire(subtype.as_str())
                .unwrap_or(wire::TranscriptSystemSubtype::SessionBoundary),
            text: text.clone(),
            unknown,
        },
        // Only another version of the app writes one. It keeps its place, because the phone counts entries.
        TranscriptEntry::Unknown(_) => wire::TranscriptEntry::System {
            uuid: entry.key().into_owned(),
            ts: 0.0,
            subtype: wire::TranscriptSystemSubtype::SessionBoundary,
            text: String::new(),
            unknown,
        },
    }
}

#[must_use]
pub fn activity_reason_wire(reason: &ActivityReason) -> wire::ActivityReason {
    let unknown = Map::new();
    match reason {
        ActivityReason::Idle { since, stopped, .. } => wire::ActivityReason::Idle {
            since: Some(since.get()),
            stopped: *stopped == Some(true),
            unknown,
        },
        ActivityReason::Permission { since, wait_kind } => wire::ActivityReason::Permission {
            since: Some(since.get()),
            wait_kind: wait_kind
                .as_ref()
                .and_then(|kind| wire::PermissionWaitKind::from_wire(kind.as_str())),
            unknown,
        },
        ActivityReason::Tool {
            pending_count,
            current_tool,
        } => wire::ActivityReason::Tool {
            pending_count: pending_count.get(),
            current_tool: current_tool.clone(),
            unknown,
        },
        ActivityReason::Subagent { depth } => wire::ActivityReason::Subagent {
            depth: depth.get(),
            unknown,
        },
        ActivityReason::BackgroundShell { count, ids } => wire::ActivityReason::BackgroundShell {
            count: count.get(),
            ids: ids.clone(),
            unknown,
        },
        ActivityReason::TurnActive => wire::ActivityReason::TurnActive { unknown },
    }
}

#[must_use]
pub fn session_usage_wire(usage: &SessionUsage) -> wire::SessionUsage {
    let (window, cost, model) = (&usage.context_window, &usage.cost, &usage.model);
    wire::SessionUsage {
        context_window: wire::UsageContextWindow {
            used_percentage: window.used_percentage.get(),
            used_tokens: window.used_tokens.get(),
            cache_tokens: window.cache_tokens.get(),
            total_input_tokens: window.total_input_tokens.get(),
            total_output_tokens: window.total_output_tokens.get(),
            context_window_size: window.context_window_size.get(),
        },
        cost: wire::UsageCost {
            total_cost_usd: cost.total_cost_usd.get(),
            total_duration_ms: cost.total_duration_ms.get(),
        },
        tool_call_count: number(usage.tool_call_count),
        model: wire::UsageModel {
            id: model.id.clone(),
            display_name: model.display_name.clone(),
            effort: model.effort.clone(),
        },
    }
}

#[must_use]
pub fn session_summary_wire(summary: SessionSummary) -> wire::SessionSummary {
    wire::SessionSummary {
        session_id: summary.session_id,
        total_cost_usd: summary.total_cost_usd.get(),
        total_input_tokens: summary.total_input_tokens.get(),
        total_output_tokens: summary.total_output_tokens.get(),
        model_display_name: summary.model_display_name,
        duration_ms: summary.duration_ms.get(),
        tool_call_count: summary.tool_call_count.get(),
        compaction_count: summary.compaction_count.get(),
        lines_added: summary.lines_added.get(),
        lines_removed: summary.lines_removed.get(),
        files_changed: summary.files_changed.get(),
        task_created_at: summary.task_created_at,
        started_at: summary.started_at,
        exited_at: summary.exited_at,
        exit_code: number(summary.exit_code),
    }
}

#[must_use]
pub fn session_event_wire(event: &SessionEvent) -> wire::SessionEvent {
    wire::SessionEvent {
        ts: event.ts.get(),
        kind: event.r#type.as_str().to_owned(),
        tool: event.tool.clone(),
        tool_id: event.tool_id.clone(),
        detail: event.detail.clone(),
    }
}

/// Whether a task that comes into the column gets an agent. To Do and Done start none, whatever they say.
#[must_use]
fn column_spawns_session(column: &Swimlane) -> bool {
    let has_role = column.role.as_ref().and_then(OrUnknown::known).is_some();
    column.auto_spawn && !has_role
}

#[must_use]
pub fn board_column_wire(column: Swimlane) -> wire::BoardColumn {
    wire::BoardColumn {
        spawns_session: Some(column_spawns_session(&column)),
        id: column.id,
        name: column.name,
        description: column.description,
        role: column.role.map(|role| role.as_str().to_owned()),
        position: column.position.get(),
        color: column.color,
        icon: column.icon,
        is_archived: column.is_archived,
        is_ghost: column.is_ghost,
    }
}

/// How many characters of a label a phone gets.
const SPAWN_PROGRESS_LABEL_MAX_LENGTH: usize = 120;
const CUT_MARK: &str = "...";

const fn is_line_break(character: char) -> bool {
    matches!(character, '\t'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// Characters that show nothing and change how the ones around them are drawn. The joiners of a word or an
/// emoji stay.
const fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{AD}'
            | '\u{61C}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// The flags of England, Scotland and Wales, which are written with tag characters.
const TAG_FLAGS: [&str; 3] = [
    "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
    "\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}",
    "\u{1F3F4}\u{E0067}\u{E0062}\u{E0077}\u{E006C}\u{E0073}\u{E007F}",
];

/// Leaves out the tag characters, which can carry a hidden text, except those of a flag.
fn strip_tag_characters(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        let flag = TAG_FLAGS.into_iter().find(|flag| rest.starts_with(flag));
        let taken = flag.map_or(character.len_utf8(), str::len);
        if flag.is_some() || !matches!(character, '\u{E0000}'..='\u{E007F}') {
            kept.push_str(&rest[..taken]);
        }
        rest = &rest[taken..];
    }
    kept
}

/// The words on a starting task on one line, with nothing in them that is not seen. `None` when none are left.
#[must_use]
pub fn spawn_progress_label_wire(label: &str) -> Option<String> {
    let mut spaced = String::with_capacity(label.len());
    let mut after_break = false;
    for character in label.chars() {
        let is_break = is_line_break(character);
        if !is_break {
            spaced.push(character);
        } else if !after_break {
            spaced.push(' ');
        }
        after_break = is_break;
    }
    let mut visible = strip_ansi_control_codes(&spaced);
    visible.retain(|character| !is_invisible(character));
    let mut cleaned = strip_tag_characters(&visible);
    let mut after_space = false;
    cleaned.retain(|character| {
        let is_space = character == ' ';
        let is_kept = !(is_space && after_space);
        after_space = is_space;
        is_kept
    });
    let cleaned = js::trim(&cleaned);
    if cleaned.is_empty() {
        return None;
    }
    if cleaned
        .chars()
        .nth(SPAWN_PROGRESS_LABEL_MAX_LENGTH)
        .is_none()
    {
        return Some(cleaned.to_owned());
    }
    let head = cleaned
        .chars()
        .take(SPAWN_PROGRESS_LABEL_MAX_LENGTH - CUT_MARK.len());
    // The cut can fall inside a flag.
    let head = strip_tag_characters(&head.collect::<String>());
    Some(format!("{}{CUT_MARK}", js::trim_end(&head)))
}

/// What a task's card says of its sessions, which its row does not hold.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BoardTaskSessionFacts {
    pub paused_session_id: Option<String>,
    pub paused_by: Option<SuspendedBy>,
    pub resumable: bool,
    pub pausable: bool,
    pub queue_place: Option<BoardTaskQueuePlace>,
    pub start_blocked_reason: Option<StartBlockedReason>,
}

#[must_use]
pub fn board_task_wire(
    task: Task,
    spawn_progress_label: Option<&str>,
    facts: BoardTaskSessionFacts,
    workflow: Option<wire::BoardTaskWorkflow>,
) -> wire::BoardTask {
    let is_paused = facts.paused_session_id.is_some();
    wire::BoardTask {
        artifacts: Some(task_artifacts_wire(&task.artifacts)),
        issue_links: Some(task_issue_links_wire(&task.issue_links)),
        id: task.id,
        display_id: task.display_id.get(),
        title: task.title,
        description: task.description,
        swimlane_id: task.swimlane_id,
        position: task.position.get(),
        agent: task.agent,
        session_id: task.session_id,
        worktree_path: task.worktree_path,
        branch_name: task.branch_name,
        pr_number: number(task.pr_number),
        pr_url: task.pr_url,
        pr_state: task.pr_state.map(|state| state.as_str().to_owned()),
        pr_merge_readiness: task
            .pr_merge_readiness
            .map(|readiness| readiness.as_str().to_owned()),
        base_branch: task.base_branch,
        labels: task.labels,
        priority: task.priority.get(),
        attachment_count: task.attachment_count.get(),
        archived_at: task.archived_at,
        created_at: task.created_at,
        updated_at: task.updated_at,
        spawn_progress: spawn_progress_label.and_then(spawn_progress_label_wire),
        resumable: Some(facts.resumable),
        paused: Some(is_paused),
        paused_session_id: facts.paused_session_id,
        paused_by: is_paused.then(|| paused_by_wire(facts.paused_by).as_str().to_owned()),
        pausable: Some(facts.pausable),
        automations_disabled: Some(task.automations_disabled),
        workflow,
        queue_place: facts.queue_place,
        start_blocked_reason: facts
            .start_blocked_reason
            .map(|reason| reason.as_str().to_owned()),
    }
}

/// Who paused a session, as a phone tells it: the idle timer, somebody, or the app.
#[must_use]
pub const fn paused_by_wire(suspended_by: Option<SuspendedBy>) -> PausedBy {
    match suspended_by {
        Some(SuspendedBy::Auto) => PausedBy::Idle,
        Some(SuspendedBy::User | SuspendedBy::LowMemory) => PausedBy::Held,
        Some(SuspendedBy::System) | None => PausedBy::System,
    }
}

/// Where a queued task is in line. `global_max_agents` is the limit the line of all projects waits under. A
/// column has its own.
#[must_use]
pub fn queue_place_wire(
    place: &QueuePlace<'_>,
    global_max_agents: Option<f64>,
) -> BoardTaskQueuePlace {
    let count = |count: usize| u64::try_from(count).unwrap_or(u64::MAX);
    match place {
        QueuePlace::Column {
            position,
            total,
            line,
        } => BoardTaskQueuePlace {
            kind: "column".to_owned(),
            position: count(*position),
            total: count(*total),
            column_name: Some(line.column_name.clone()),
            max_agents: Some(line.max_agents.get()),
        },
        QueuePlace::Global {
            position, total, ..
        } => BoardTaskQueuePlace {
            kind: "global".to_owned(),
            position: count(*position),
            total: count(*total),
            column_name: None,
            max_agents: global_max_agents,
        },
    }
}

/// A phone refuses a task with too many of them, or with an address that is too long.
#[must_use]
fn task_artifacts_wire(artifacts: &[TaskArtifact]) -> Vec<wire::BoardTaskArtifact> {
    let fitting = artifacts
        .iter()
        .filter(|artifact| js::length(&artifact.url) <= BOARD_TASK_ARTIFACT_URL_MAX_LENGTH);
    fitting
        .take(BOARD_TASK_ARTIFACTS_MAX)
        .map(|artifact| wire::BoardTaskArtifact {
            url: artifact.url.clone(),
            name: artifact_display_name(artifact),
        })
        .collect()
}

/// As [`task_artifacts_wire`].
#[must_use]
fn task_issue_links_wire(links: &[TaskIssueLink]) -> Vec<wire::BoardTaskIssueLink> {
    let fitting = links
        .iter()
        .filter(|link| js::length(&link.url) <= BOARD_TASK_ISSUE_LINK_URL_MAX_LENGTH);
    fitting
        .take(BOARD_TASK_ISSUE_LINKS_MAX)
        .map(|link| wire::BoardTaskIssueLink {
            url: link.url.clone(),
            tracker: link.tracker.as_str().to_owned(),
            display_id: link.display_id.clone(),
            title: link.title.clone(),
        })
        .collect()
}

#[must_use]
pub fn backlog_item_wire(item: BacklogTask) -> wire::BacklogItem {
    wire::BacklogItem {
        id: item.id,
        title: item.title,
        description: item.description,
        priority: item.priority.get(),
        labels: item.labels,
        position: item.position.get(),
        item_type: item.item_type,
        external_url: item.external_url,
        attachment_count: item.attachment_count.get(),
        created_at: item.created_at,
        updated_at: item.updated_at,
    }
}
