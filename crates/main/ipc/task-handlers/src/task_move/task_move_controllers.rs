//! `task-move-controllers.ts`: the last move of each task that is under way, so that the next one can call it off.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_automations::AbortController;

#[derive(Debug, Default)]
struct Running {
    count: u64,
    by_task: HashMap<String, (u64, AbortController)>,
}

/// A clone is the same one.
#[derive(Debug, Clone, Default)]
pub struct MovesInFlight(Rc<RefCell<Running>>);

/// One move, until this is dropped (`releaseMoveController`). A later move of the task stays.
#[derive(Debug)]
#[must_use = "the move is over when this is dropped"]
pub struct MoveInFlight {
    moves: MovesInFlight,
    task_id: String,
    number: u64,
}

impl MovesInFlight {
    /// `registerMoveController`, in the place of the task's last one.
    pub fn register(&self, task_id: &str, controller: AbortController) -> MoveInFlight {
        let mut running = self.0.borrow_mut();
        running.count += 1;
        let number = running.count;
        running
            .by_task
            .insert(task_id.to_owned(), (number, controller));
        MoveInFlight {
            moves: self.clone(),
            task_id: task_id.to_owned(),
            number,
        }
    }

    /// `abortInFlightMove`
    pub fn abort(&self, task_id: &str) {
        let last = self.0.borrow().by_task.get(task_id).cloned();
        if let Some((_, controller)) = last {
            controller.abort();
        }
    }

    /// `isMoveInFlight`
    #[must_use]
    pub fn is_in_flight(&self, task_id: &str) -> bool {
        self.0.borrow().by_task.contains_key(task_id)
    }
}

impl MoveInFlight {
    /// The move ended without its `releaseMoveController`, so it counts as under way until the task's next one.
    pub(crate) fn leave(mut self) {
        // No move has this number.
        self.number = 0;
    }
}

impl Drop for MoveInFlight {
    fn drop(&mut self) {
        let mut running = self.moves.0.borrow_mut();
        let last = running.by_task.get(&self.task_id);
        if last.is_some_and(|(number, _)| *number == self.number) {
            running.by_task.remove(&self.task_id);
        }
    }
}
