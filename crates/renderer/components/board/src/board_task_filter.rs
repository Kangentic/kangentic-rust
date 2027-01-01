//! Which tasks the search field and the filter leave on the board and on the Workflows canvas.

use indexmap::IndexSet;
use kangentic_shared_content::board::ticket_query::{matches_ticket_prefix, parse_ticket_query};
use kangentic_shared_types::{Number, Task};

use kangentic_shared_domain::js;

/// The search and the filter, ready to test tasks with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BoardTaskFilter {
    /// Empty lets every priority through.
    pub priority_filters: Vec<Number>,
    /// A task with one of these passes. Empty lets every task through.
    pub label_filters: IndexSet<String>,
    /// The search, trimmed and in lowercase.
    pub normalized_search: String,
    /// The digits of a `#12` search, which looks at the task's number and not at its text.
    pub ticket_digits: Option<String>,
}

#[must_use]
pub fn board_task_filter(
    query: &str,
    priority_filters: Vec<Number>,
    label_filters: IndexSet<String>,
) -> BoardTaskFilter {
    BoardTaskFilter {
        priority_filters,
        label_filters,
        normalized_search: js::trim(query).to_lowercase(),
        ticket_digits: parse_ticket_query(query).map(str::to_owned),
    }
}

/// Whether every task shows.
#[must_use]
pub fn is_open_filter(filter: &BoardTaskFilter) -> bool {
    filter.priority_filters.is_empty()
        && filter.label_filters.is_empty()
        && filter.ticket_digits.is_none()
        && filter.normalized_search.is_empty()
}

/// What the filter reads of a task.
#[derive(Debug, Clone, Copy)]
pub struct FilterableTask<'a> {
    pub priority: Number,
    pub labels: &'a [String],
    pub title: &'a str,
    pub description: &'a str,
    /// `None` for a task that is only planned.
    pub display_id: Option<Number>,
}

impl<'a> From<&'a Task> for FilterableTask<'a> {
    fn from(task: &'a Task) -> Self {
        Self {
            priority: task.priority,
            labels: &task.labels,
            title: &task.title,
            description: &task.description,
            display_id: Some(task.display_id),
        }
    }
}

#[must_use]
pub fn matches_board_task_filter(task: &FilterableTask<'_>, filter: &BoardTaskFilter) -> bool {
    if !filter.priority_filters.is_empty() && !filter.priority_filters.contains(&task.priority) {
        return false;
    }
    let has_wanted_label = || {
        let mut labels = task.labels.iter();
        labels.any(|label| filter.label_filters.contains(label))
    };
    if !filter.label_filters.is_empty() && !has_wanted_label() {
        return false;
    }
    if let Some(digits) = &filter.ticket_digits {
        return task
            .display_id
            .is_some_and(|display_id| matches_ticket_prefix(display_id, digits));
    }
    let has_text = |text: &str| text.to_lowercase().contains(&filter.normalized_search);
    filter.normalized_search.is_empty() || has_text(task.title) || has_text(task.description)
}
