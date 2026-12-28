//! What the drag of the board works with, over a [`BoardPage`].

use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::git;
use kangentic_shared_types::{GitPendingChangesInput, GitPendingChangesResult};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::use_board_drag_drop::{BoardDragPage, BoardDragWindow};
use kangentic_ui_hooks::window::{Answer, HooksWindow};
use kangentic_ui_stores::toasts::NewToast;

use crate::board_page::BoardPage;
use crate::browser_page::{BrowserFrames, BrowserPage};

impl HooksWindow for BoardPage {
    fn current_project_id(&self) -> Option<String> {
        self.project_id()
    }

    fn add_toast(&self, toast: NewToast) {
        self.toasts.add_toast(toast);
    }

    fn open_task(&self, project_id: &str, task_id: &str) {
        BoardPage::open_task(self, project_id, task_id);
    }
}

impl BoardDragWindow for BoardPage {
    fn prefetch_remotes(&self, worktree_path: &str) {
        drop(self.ask(git::PrefetchRemotes {
            check_path: worktree_path.to_owned(),
        }));
    }

    fn check_pending_changes(
        &self,
        input: &GitPendingChangesInput,
    ) -> Answer<GitPendingChangesResult> {
        let checked = self.ask(git::CheckPendingChanges {
            input: input.clone(),
        });
        Box::pin(checked)
    }

    fn is_auto_cleanup_on(&self) -> bool {
        self.configs.get().config.git.auto_cleanup
    }

    fn expand_column(&self, project_id: &str, lane_id: &str) {
        self.configs
            .set_column_collapsed(project_id, lane_id, false);
    }

    fn clear_workflow_links(&self) {
        self.workflows.clear_links();
    }
}

impl BoardPage {
    /// Call it where the screens run.
    #[must_use]
    pub fn drag_page(&self) -> BoardDragPage {
        let page = Rc::new(self.clone());
        BoardDragPage {
            window: page.clone(),
            elements: Rc::new(BrowserPage),
            timers: Rc::new(PageTimers::default()),
            frames: Rc::new(BrowserFrames::here()),
            board: Rc::new(self.board.clone()),
            sessions: self.sessions.store().clone(),
            workflows: self.workflows.store().clone(),
            workflow_stores: page.clone(),
            toasts: page,
            updates: self.session_updates.clone(),
        }
    }
}
