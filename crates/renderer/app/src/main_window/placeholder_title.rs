//! Titles that say nothing: `lib/placeholder-title.ts`.

use kangentic_shared_domain::js::trim;

const PLACEHOLDERS: [&str; 13] = [
    "fix",
    "fix bug",
    "fix it",
    "fixes",
    "wip",
    "tbd",
    "todo",
    "untitled",
    "test",
    "temp",
    "temporary",
    "new task",
    "task",
];

/// Whether a title was only typed to have one, so that an agent may name the task.
#[must_use]
pub fn is_placeholder_title(title: &str, task_id: &str) -> bool {
    let trimmed = trim(title);
    trimmed.is_empty()
        || trimmed == task_id
        || PLACEHOLDERS
            .iter()
            .any(|placeholder| trimmed.eq_ignore_ascii_case(placeholder))
}
