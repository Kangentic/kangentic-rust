//! The moves to To Do that ask first, because the task's worktree holds work that would be lost.

use super::Board;
use super::state::{BoardState, PendingMoveConfirm};
use crate::Shared;
use crate::flow::Running;
use crate::window::InProject;

impl BoardState {
    /// Lines up a question. A second one for the same task takes the place of the first.
    pub fn enqueue_move_confirm(&mut self, pending: PendingMoveConfirm) {
        let pending = Shared::new(pending);
        self.pending_move_confirms.change(|queue| {
            let same_task = queue
                .iter()
                .position(|queued| queued.input.task_id == pending.input.task_id);
            match same_task {
                Some(index) => queue[index] = pending,
                None => queue.push(pending),
            }
        });
        self.pending_move_confirm = self.pending_move_confirms.first().cloned();
    }

    fn shift_move_confirms(&mut self) {
        self.pending_move_confirms =
            Shared::new(self.pending_move_confirms.iter().skip(1).cloned().collect());
        self.pending_move_confirm = self.pending_move_confirms.first().cloned();
    }
}

impl Board {
    /// Answers yes. When the task is somewhere else by now, nothing moves.
    pub fn confirm_pending_move(&self) -> Running<()> {
        let board = self.clone();
        self.start(async move {
            let state = board.get();
            let Some(pending) = state.pending_move_confirm.clone() else {
                return;
            };
            let input = &pending.input;
            let task = state.tasks.iter().find(|task| task.id == input.task_id);
            let is_still_there = task.is_some_and(|task| {
                let pin = state.lane_pins.get(&input.task_id);
                *pin.map_or(&task.swimlane_id, |pin| &pin.lane_id) == input.target_swimlane_id
            });
            if !is_still_there {
                board.set(|state| {
                    state.drop_task_lane_pin(&input.task_id, &input.target_swimlane_id)
                });
                board.set(BoardState::shift_move_confirms);
                board.load_board().await;
                return;
            }
            board.set(BoardState::shift_move_confirms);
            let project = InProject::Named(board.window().current_project_id());
            board.move_task(input.clone(), true, project).await;
        })
    }

    /// Answers no. The card goes back.
    pub fn cancel_pending_move(&self) {
        let pending = self.get().pending_move_confirm.clone();
        self.set(BoardState::shift_move_confirms);
        if let Some(pending) = pending {
            let input = &pending.input;
            self.set(|state| state.drop_task_lane_pin(&input.task_id, &input.target_swimlane_id));
        }
        drop(self.load_board());
    }
}
