//! The counts of a workflow as text.

use kangentic_i18n::{ListForm, join_list, language, t};
use kangentic_shared_types::{Number, WorkflowSummary};

/// A count, for a text.
#[must_use]
pub fn count(number: Number) -> i64 {
    number.as_i64().unwrap_or(0)
}

#[must_use]
pub fn tasks_text(task_count: Number) -> String {
    t!(
        "{taskCount, plural, one {# task} other {# tasks}}",
        taskCount = count(task_count)
    )
}

#[must_use]
pub fn counts_line(summary: &WorkflowSummary) -> String {
    let mut parts = Vec::new();
    let in_progress = count(summary.in_progress_count);
    let queued = count(summary.queued_count);
    let blocked = count(summary.blocked_count);
    if in_progress > 0 {
        parts.push(t!(
            "{inProgressCount} in progress",
            inProgressCount = in_progress
        ));
    }
    if queued > 0 {
        parts.push(t!("{queuedCount} queued", queuedCount = queued));
    }
    if blocked > 0 {
        parts.push(t!("{blockedCount} blocked", blockedCount = blocked));
    }
    join_list(language(), ListForm::Short, &parts)
}

#[must_use]
pub fn progress_text(done_count: Number, task_count: Number) -> String {
    t!(
        "{doneCount} of {taskCount} done",
        doneCount = count(done_count),
        taskCount = count(task_count)
    )
}

#[must_use]
pub fn progress_bar_title(progress: &str, counts: &str) -> String {
    if counts.is_empty() {
        t!("{progress}.", progress = progress)
    } else {
        t!(
            "{progress}. {counts}.",
            progress = progress,
            counts = counts
        )
    }
}
