//! Reads the whole board from the main process.

use futures_util::future::try_join3;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{BoardArchivedPreview, Swimlane, Task};

use super::Board;
use super::archived_tasks::ARCHIVED_PREVIEW_LIMIT;
use super::state::BoardState;
use super::structural_sharing::{
    keep_if_same_json, keep_if_unchanged, share_swimlanes, share_tasks,
};
use crate::flow::Running;
use crate::rows;

struct BoardAnswer {
    tasks: Vec<Task>,
    swimlanes: Vec<Swimlane>,
    archive: BoardArchivedPreview,
}

impl BoardState {
    /// `keep_full` leaves the whole archive in place while a screen shows it. `saved_board` is the board the
    /// project was last left on.
    fn hydrate(&mut self, answer: BoardAnswer, keep_full: bool, saved_board: Option<String>) {
        // A saved board that was deleted is no pick. With none ever picked, the board on the screen stays when an
        // order puts another one first.
        let saved_board = saved_board.filter(|board_id| {
            answer
                .swimlanes
                .iter()
                .any(|lane| lane.board_id == *board_id)
        });
        self.open_board_id = saved_board.or_else(|| self.open_board().map(str::to_owned));
        self.apply_task_list(rows(answer.tasks));
        self.swimlanes = share_swimlanes(&self.swimlanes, rows(answer.swimlanes));
        let archive = answer.archive;
        if !keep_full {
            let shared = share_tasks(&self.archived_tasks, rows(archive.tasks));
            self.archived_tasks = keep_if_unchanged(&self.archived_tasks, shared);
        }
        self.archived_fully_loaded = keep_full;
        self.archived_total_count = archive.total_count;
        let (older, older_by_board) = if keep_full {
            Default::default()
        } else {
            (archive.older_label_counts, archive.older_count_by_board)
        };
        self.older_label_counts = keep_if_same_json(&self.older_label_counts, older);
        self.older_count_by_board = keep_if_same_json(&self.older_count_by_board, older_by_board);
        self.loading = false;
        self.hydrated = true;
    }
}

impl Board {
    /// Reads the board of the open project again.
    ///
    /// When another project opened meanwhile it takes nothing over, and `loading` stays as it is: the load of
    /// that other project ends it. The original does the same.
    pub fn load_board(&self) -> Running<()> {
        let board = self.clone();
        self.start(async move {
            let project_id = board.window().current_project_id();
            board.set(|state| state.loading = true);
            match board.read_board().await {
                Ok(answer) => {
                    if !board.is_open(project_id.as_deref()) {
                        return;
                    }
                    drop(board.load_board_profiles());
                    drop(board.load_automations());
                    let state = board.get();
                    let keep_full = state.archive_viewers > 0 && state.archived_fully_loaded;
                    let saved_board =
                        project_id.and_then(|id| board.window().saved_open_board(&id));
                    board.set(|state| state.hydrate(answer, keep_full, saved_board));
                    if keep_full {
                        board.refresh_full_archive();
                    }
                }
                Err(error) => {
                    board.window().report_failure("board", "load", &error);
                    board.set(|state| {
                        state.loading = false;
                        state.hydrated = true;
                    });
                }
            }
            drop(board.load_shortcuts());
        })
    }

    async fn read_board(&self) -> Result<BoardAnswer, CaughtError> {
        let window = self.window();
        let (tasks, swimlanes, archive) = try_join3(
            window.list_tasks(),
            window.list_swimlanes(),
            window.list_archived_preview(ARCHIVED_PREVIEW_LIMIT),
        )
        .await?;
        let icons: Vec<Option<String>> = swimlanes.iter().map(|lane| lane.icon.clone()).collect();
        if let Some(icons) = window.ensure_icons(&icons) {
            icons.await;
        }
        Ok(BoardAnswer {
            tasks,
            swimlanes,
            archive,
        })
    }

    fn refresh_full_archive(&self) {
        let board = self.clone();
        drop(self.start(async move {
            if let Err(error) = board.load_archived_tasks().await {
                board
                    .window()
                    .report_failure("board", "archived_refresh", &error);
            }
        }));
    }

    pub fn load_shortcuts(&self) -> Running<()> {
        let board = self.clone();
        self.start(async move {
            let window = board.window();
            let project_id = window.current_project_id();
            let shortcuts = match window.shortcuts().await {
                Ok(shortcuts) => shortcuts,
                Err(error) => {
                    window.report_failure("board", "shortcuts", &error);
                    return;
                }
            };
            let icons: Vec<Option<String>> = shortcuts
                .iter()
                .map(|shortcut| shortcut.icon.clone())
                .collect();
            if let Some(icons) = window.ensure_icons(&icons) {
                icons.await;
            }
            if board.is_open(project_id.as_deref()) {
                board.set(|state| state.shortcuts = keep_if_same_json(&state.shortcuts, shortcuts));
            }
        })
    }
}
