//! How often the open board uses each label.

use kangentic_shared_content::board::label_usage::{LabelCounts, board_label_usage};
use kangentic_shared_types::AppConfig;
use kangentic_ui_stores::backlog::BacklogState;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::{Rows, Shared, Store};
use kangentic_ui_stores_board::board::BoardState;

use crate::reactive::{use_memo_with, use_store};

/// What carries labels in a project.
#[derive(Clone, PartialEq)]
pub struct LabelledItems {
    backlog: Rows<kangentic_shared_types::BacklogTask>,
    tasks: Rows<kangentic_shared_types::Task>,
    /// The finished cards this window has. Older ones are counted already.
    archived_tasks: Rows<kangentic_shared_types::Task>,
    older_label_counts: Shared<Vec<(String, kangentic_shared_types::Number)>>,
}

impl LabelledItems {
    #[must_use]
    pub fn read(backlog: &BacklogState, board: &BoardState) -> Self {
        Self {
            backlog: backlog.items.clone(),
            tasks: board.tasks.clone(),
            archived_tasks: board.archived_tasks.clone(),
            older_label_counts: board.older_label_counts.clone(),
        }
    }

    /// Counts each label. One that only has a color counts zero.
    #[must_use]
    pub fn label_usage(&self, config: &AppConfig) -> LabelCounts {
        let items = self.backlog.iter().map(|item| Some(item.labels.as_slice()));
        let tasks = self.tasks.iter().chain(self.archived_tasks.iter());
        let tasks = tasks.map(|task| Some(task.labels.as_slice()));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a count of cards from the database"
        )]
        let older = |(label, count): &(String, kangentic_shared_types::Number)| {
            (label.clone(), count.get() as u64)
        };
        let older: Vec<(String, u64)> = self.older_label_counts.iter().map(older).collect();
        let colored = config.backlog.label_colors.keys().map(String::as_str);
        board_label_usage(items.chain(tasks), &older, colored)
    }
}

/// Counts the labels of the stores, and gives what `read` makes of the counts. Counts again only when an item or
/// a setting is another one.
pub(crate) fn use_counted_labels<T: Clone + 'static>(
    backlog: &Store<BacklogState>,
    board: &Store<BoardState>,
    config: &Store<ConfigState>,
    read: impl FnOnce(LabelCounts) -> T,
) -> T {
    let backlog = use_store(backlog, |state| state.items.clone());
    let (tasks, archived_tasks, older_label_counts) = use_store(board, |state| {
        let older_label_counts = state.older_label_counts.clone();
        (
            state.tasks.clone(),
            state.archived_tasks.clone(),
            older_label_counts,
        )
    });
    let config = use_store(config, |state| state.config.clone());
    let items = LabelledItems {
        backlog,
        tasks,
        archived_tasks,
        older_label_counts,
    };
    use_memo_with((items, config), |(items, config)| {
        read(items.label_usage(config))
    })
}

/// The labels of this project, with how many items have each: `useLabelUsage`.
#[must_use]
pub fn use_label_usage(
    backlog: &Store<BacklogState>,
    board: &Store<BoardState>,
    config: &Store<ConfigState>,
) -> LabelCounts {
    use_counted_labels(backlog, board, config, |counts| counts)
}
