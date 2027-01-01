//! Every label a project knows, for the suggestions of a label field.

use kangentic_shared_content::board::label_usage::LabelCounts;
use kangentic_shared_domain::js;
use kangentic_ui_stores::Store;
use kangentic_ui_stores::backlog::BacklogState;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores_board::board::BoardState;

use crate::tasks::use_label_usage::use_counted_labels;

/// The names, in the order of their characters: capital letters first.
#[must_use]
pub fn all_existing_labels(label_usage: &LabelCounts) -> Vec<String> {
    let mut labels: Vec<String> = label_usage.keys().cloned().collect();
    labels.sort_by(|left, right| js::compare_units(left, right));
    labels
}

/// `useAllExistingLabels`
#[must_use]
pub fn use_all_existing_labels(
    backlog: &Store<BacklogState>,
    board: &Store<BoardState>,
    config: &Store<ConfigState>,
) -> Vec<String> {
    use_counted_labels(backlog, board, config, |counts| {
        all_existing_labels(&counts)
    })
}
