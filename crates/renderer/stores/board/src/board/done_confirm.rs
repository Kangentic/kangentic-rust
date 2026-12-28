//! The moves to Done that ask first, because the task's worktree holds work that would be lost.

use kangentic_shared_types::{Task, TaskMoveInput};

use super::Board;
use super::state::{BoardState, CompletingTask, DoneMove, PendingChangesInfo, PendingDoneConfirm};
use crate::Shared;
use crate::flow::Running;
use crate::window::InProject;

impl BoardState {
    /// Asks about a card that was dragged to Done.
    pub fn request_done_confirm_animated(
        &mut self,
        completing: &Shared<CompletingTask>,
        changes: PendingChangesInfo,
    ) {
        self.enqueue_done_confirm(PendingDoneConfirm {
            task: completing.task.clone(),
            how: DoneMove::Animated {
                completing: completing.clone(),
            },
            changes,
        });
    }

    /// Asks about a task that a menu sent to Done.
    pub fn request_done_confirm_direct(
        &mut self,
        task: &Shared<Task>,
        input: TaskMoveInput,
        changes: PendingChangesInfo,
    ) {
        self.enqueue_done_confirm(PendingDoneConfirm {
            task: task.clone(),
            how: DoneMove::Direct { input },
            changes,
        });
    }

    fn enqueue_done_confirm(&mut self, next: PendingDoneConfirm) {
        let next = Shared::new(next);
        if self.pending_done_confirm.is_some() {
            self.pending_done_confirm_queue
                .change(|queue| queue.push(next));
        } else {
            self.pending_done_confirm = Some(next);
        }
    }

    fn advance_done_confirms(&mut self) {
        self.pending_done_confirm = self.pending_done_confirm_queue.first().cloned();
        self.pending_done_confirm_queue = Shared::new(
            self.pending_done_confirm_queue
                .iter()
                .skip(1)
                .cloned()
                .collect(),
        );
    }
}

impl Board {
    /// Answers yes.
    pub fn confirm_pending_done(&self) -> Running<()> {
        let board = self.clone();
        self.start(async move {
            let Some(pending) = board.get().pending_done_confirm.clone() else {
                return;
            };
            board.set(BoardState::advance_done_confirms);
            match &pending.how {
                DoneMove::Animated { completing } => {
                    if board
                        .get()
                        .completion_gates
                        .contains_key(&completing.task_id)
                    {
                        board.approve_completion(&completing.task_id);
                    } else {
                        board.set_completing_task(Some(completing), false);
                    }
                }
                DoneMove::Direct { input } => {
                    let project = InProject::Named(board.window().current_project_id());
                    board.move_task(input.clone(), false, project).await;
                }
            }
        })
    }

    /// Answers no. The card goes back.
    pub fn cancel_pending_done(&self) {
        let Some(pending) = self.get().pending_done_confirm.clone() else {
            return;
        };
        self.set(BoardState::advance_done_confirms);
        match pending.how {
            DoneMove::Animated { .. } => self.cancel_completion(&pending.task.id),
            DoneMove::Direct { .. } => {
                self.set(|state| state.remove_completing_task_id(&pending.task.id));
            }
        }
    }
}
