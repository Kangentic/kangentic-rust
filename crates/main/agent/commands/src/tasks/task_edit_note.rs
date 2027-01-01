//! What a task's agent is told when somebody else changes its task: `task-edit-note.ts`.

use std::sync::LazyLock;

use kangentic_agent_launch::text::slice_keeping_pairs;
use kangentic_automations::turn_end::turn_app::TaskAgentState;
use kangentic_shared_domain::js::{length, trim, trim_end};
use kangentic_shared_types::{Number, SwimlaneRole, Task};
use regex::Regex;

use crate::MOVE_MESSAGE_MAX_CHARS;

/// `agentCanRun`: whether a task in a column with this role can have an agent.
#[must_use]
pub fn agent_can_run(task: &Task, role: Option<SwimlaneRole>) -> bool {
    let is_archived = task.archived_at.as_ref().is_some_and(|at| !at.is_empty());
    !is_archived && !role.is_some_and(SwimlaneRole::never_auto_spawns)
}

/// What an edit did to a description.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DescriptionChange {
    pub(crate) replaced: bool,
    /// The new text of each place that was edited.
    pub(crate) edited_spans: Vec<String>,
    pub(crate) appended: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct TaskEditNoteInput {
    pub(crate) display_id: Number,
    pub(crate) description: Option<DescriptionChange>,
    pub(crate) attachments_added: usize,
    /// The task of the agent that made the change.
    pub(crate) editor_task_display_id: Option<Number>,
}

const NOTE_SLACK_CHARS: usize = 200;
const MIN_QUOTE_CHARS: isize = 80;
const CUT_MARK: &str = "[cut]";
const PART_SEPARATOR: &str = "\n\n";

fn block(tag: &str, text: &str) -> String {
    format!("<{tag}>\n{text}\n</{tag}>")
}

const fn block_overhead(tag: &str) -> usize {
    tag.len() * 2 + "<>\n\n</>".len()
}

/// Keeps a quoted text from ending its own block.
fn defuse_quote_tags(text: &str) -> String {
    #[expect(
        clippy::expect_used,
        reason = "the pattern is a constant, and the tests use it"
    )]
    static TAGS: LazyLock<Regex> = LazyLock::new(|| {
        // JavaScript's `i` does not fold the long s and the Kelvin sign into ASCII letters.
        Regex::new(r"(?i-u)<(/?)(edited_to|appended|owner_note)\b")
            .expect("a pattern in the source is valid")
    });
    TAGS.replace_all(text, "&lt;$1$2").into_owned()
}

fn signed(count: usize) -> isize {
    isize::try_from(count).unwrap_or(isize::MAX)
}

/// The text, cut to the room there is.
fn quoted_within(text: &str, room: isize) -> String {
    if signed(length(text)) <= room {
        return text.to_owned();
    }
    let kept = slice_keeping_pairs(text, room - signed(CUT_MARK.len()) - 1);
    format!("{}\n{CUT_MARK}", trim_end(kept))
}

#[derive(Debug, Clone)]
pub(crate) struct DesignSaveNoteInput<'a> {
    pub(crate) version: Number,
    pub(crate) artifact_name: &'a str,
    pub(crate) column: &'a str,
    pub(crate) owner_notes: &'a [String],
}

/// `buildDesignSaveNote`: what the task's agent hears when the Design agent saved a version.
pub(crate) fn build_design_save_note(input: &DesignSaveNoteInput<'_>) -> String {
    let head = format!(
        "The Design agent saved v{} of \"{}\" while this task is in {}.",
        input.version, input.artifact_name, input.column
    );
    let closing = "Read it with kangentic_artifact_read before you go on.";
    let notes: Vec<&str> = input
        .owner_notes
        .iter()
        .map(|text| trim(text))
        .filter(|text| !text.is_empty())
        .collect();
    let without_notes = [&head, closing].join(PART_SEPARATOR);
    if notes.is_empty() {
        return without_notes;
    }
    let lead = if notes.len() == 1 {
        "The owner's note behind it:"
    } else {
        "The owner's notes behind it:"
    };
    let taken = NOTE_SLACK_CHARS
        + length(&head)
        + closing.len()
        + lead.len()
        + block_overhead("owner_note")
        + PART_SEPARATOR.len() * 2
        + 1;
    let room = signed(MOVE_MESSAGE_MAX_CHARS) - signed(taken);
    if room < MIN_QUOTE_CHARS {
        return without_notes;
    }
    let shown = quoted_within(&defuse_quote_tags(&notes.join("\n\n")), room);
    let quoted = format!("{lead}\n{}", block("owner_note", &shown));
    [&head, quoted.as_str(), closing].join(PART_SEPARATOR)
}

/// `None` when the edit wrote nothing.
fn change_sentence(change: &DescriptionChange) -> Option<String> {
    let edited = match change.edited_spans.len() {
        0 => None,
        1 => Some("It edited one place".to_owned()),
        edits => Some(format!("It edited {edits} places")),
    };
    let appended = change
        .appended
        .as_ref()
        .is_some_and(|text| !text.is_empty());
    match (edited, appended) {
        (edited, false) => edited,
        (None, true) => Some("It appended text".to_owned()),
        (Some(edited), true) => Some(format!("{edited} and appended text")),
    }
}

/// `buildTaskEditNote`
pub(crate) fn build_task_edit_note(input: &TaskEditNoteInput) -> String {
    let editor = input.editor_task_display_id.map_or_else(
        || "another session".to_owned(),
        |number| format!("task #{number}'s agent"),
    );
    let number = input.display_id;
    let (head, closing) = if input.description.is_none() {
        (
            format!("Task #{number} got new attachments while you work on it, from {editor}."),
            "Read them with kangentic_get_current_task before you go on.",
        )
    } else {
        (
            format!("Task #{number}'s description was changed while you work on it, by {editor}."),
            "Re-read your task with kangentic_get_current_task before you go on, and work from what it says now.",
        )
    };
    let attachments = match input.attachments_added {
        0 => String::new(),
        1 => "It attached a file to the task.".to_owned(),
        files => format!("It attached {files} files to the task."),
    };
    let fixed = joined(&[&head, &attachments, closing]);
    let room = signed(MOVE_MESSAGE_MAX_CHARS) - signed(NOTE_SLACK_CHARS + length(&fixed));
    let middle = match &input.description {
        Some(change) if change.replaced => vec!["The whole description was replaced.".to_owned()],
        Some(change) => quoted_change(change, room),
        None => Vec::new(),
    };
    let mut parts = vec![head.as_str()];
    parts.extend(middle.iter().map(String::as_str));
    parts.extend([attachments.as_str(), closing]);
    joined(&parts)
}

fn joined(parts: &[&str]) -> String {
    let filled: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|part| !part.is_empty())
        .collect();
    filled.join(PART_SEPARATOR)
}

/// What the edit wrote, as far as there is room for it.
fn quoted_change(change: &DescriptionChange, mut room: isize) -> Vec<String> {
    let lead = change_sentence(change).map_or_else(
        || "Its edit wrote nothing new.".to_owned(),
        |sentence| format!("{sentence}. What it wrote:"),
    );
    let separator = signed(PART_SEPARATOR.len());
    room -= signed(length(&lead)) + separator;
    let mut parts = vec![lead];
    let edited = change.edited_spans.iter().map(|span| ("edited_to", span));
    let appended = change.appended.iter().filter(|text| !text.is_empty());
    let mut unquoted = 0;
    for (tag, text) in edited.chain(appended.map(|text| ("appended", text))) {
        let quote_room = room - signed(block_overhead(tag));
        if quote_room < MIN_QUOTE_CHARS {
            unquoted += 1;
            continue;
        }
        let quoted = block(tag, &quoted_within(&defuse_quote_tags(text), quote_room));
        room -= signed(length(&quoted)) + separator;
        parts.push(quoted);
    }
    match unquoted {
        0 => {}
        1 => parts.push("One more change is not quoted here.".to_owned()),
        more => parts.push(format!("{more} more changes are not quoted here.")),
    }
    parts
}

/// `editNoteReply`: what the agent that made the change is told about the task's own agent.
pub(crate) fn edit_note_reply(state: TaskAgentState, column: &str) -> Option<String> {
    let route = match state {
        TaskAgentState::Running => {
            "running, so that agent gets a note about this change when its turn ends"
        }
        TaskAgentState::Suspended => {
            "paused, so a note about this change is held for that agent's next start"
        }
        TaskAgentState::Starting => {
            "starting, so that agent gets a note about this change once it has started"
        }
        TaskAgentState::Queued => {
            "queued, so that agent gets a note about this change once it has started"
        }
        TaskAgentState::None => return None,
    };
    Some(format!(
        "The task is in {column} with its agent {route}. Do not send it one yourself."
    ))
}

/// `editNoteFailedReply`
pub(crate) fn edit_note_failed_reply(display_id: Number) -> String {
    format!(
        "Kangentic could not tell task #{display_id}'s agent about this change. Send it a note yourself with kangentic_send_session_message and taskId \"{display_id}\", asking it to re-read its task with kangentic_get_current_task."
    )
}

/// The word an answer has for the state.
pub(crate) const fn agent_state_name(state: TaskAgentState) -> &'static str {
    match state {
        TaskAgentState::Running => "running",
        TaskAgentState::Starting => "starting",
        TaskAgentState::Queued => "queued",
        TaskAgentState::Suspended => "suspended",
        TaskAgentState::None => "none",
    }
}

/// `columnWithAgentState`: `Executing, agent running`
#[must_use]
pub fn column_with_agent_state(column: &str, state: Option<TaskAgentState>) -> String {
    match state {
        None => column.to_owned(),
        Some(TaskAgentState::None) => format!("{column}, no agent"),
        Some(TaskAgentState::Suspended) => format!("{column}, agent paused"),
        Some(state) => format!("{column}, agent {}", agent_state_name(state)),
    }
}
