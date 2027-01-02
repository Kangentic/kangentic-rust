//! What the drag of the board works with, over a [`BoardPage`].

use std::rc::Rc;

use crate::motion::use_board_drag_drop::{BoardDragPage, BoardDragWindow};
use kangentic_shared_types::{GitPendingChangesInput, GitPendingChangesResult};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::window::{Answer, HooksWindow};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_window_api::messages::git;
use kangentic_window_api::messages::own::ReadyBaseBranch;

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

    fn ready_base_branch(&self, task_id: &str) {
        BoardPage::ready_base_branch(self, Some(task_id.to_owned()));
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
    /// Says that a task of the open project will probably start soon, or that the user is about to write one.
    pub fn ready_base_branch(&self, task_id: Option<String>) {
        if let Some(project_id) = self.project_id() {
            drop(self.ask(ReadyBaseBranch {
                project_id,
                task_id,
            }));
        }
    }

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
