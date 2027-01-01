//! What is sent to a task's agent goes one at a time and in order, or two pastes would mix in its prompt.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use tokio::sync::oneshot;

use crate::lock;

/// A project and a task.
type TaskKey = (String, String);

struct Line {
    /// Ends once everything in the line so far is over.
    all_over: Shared<BoxFuture<'static, ()>>,
    /// How many are in the line, with the one that has its turn.
    length: usize,
}

type Lines = Arc<Mutex<HashMap<TaskKey, Line>>>;

/// A delivery's turn. It lasts until this is dropped.
#[must_use = "the turn ends when it is dropped"]
pub struct DeliveryTurn {
    lines: Lines,
    key: TaskKey,
    /// Closed when the turn ends.
    _ends: oneshot::Sender<()>,
}

impl Drop for DeliveryTurn {
    fn drop(&mut self) {
        let mut lines = lock(&self.lines);
        if let Some(line) = lines.get_mut(&self.key) {
            line.length -= 1;
            if line.length == 0 {
                lines.remove(&self.key);
            }
        }
    }
}

/// The line each task's deliveries wait in. The app has one, and a clone is the same one.
#[derive(Clone, Default)]
pub struct DeliveryOrder {
    lines: Lines,
}

impl DeliveryOrder {
    /// The waiting half of `inDeliveryOrder(projectId, taskId, deliver)`. The place in the line is taken at the
    /// call, and not when the future is polled. A failed delivery ends its turn like any other.
    pub fn take_turn(&self, project_id: &str, task_id: &str) -> BoxFuture<'static, DeliveryTurn> {
        let key = (project_id.to_owned(), task_id.to_owned());
        let (ends, ended) = oneshot::channel();
        let mut lines = lock(&self.lines);
        let before = lines.remove(&key);
        let length = before.as_ref().map_or(0, |line| line.length) + 1;
        let before = before.map(|line| line.all_over);
        let wait = before.clone();
        let all_over = async move {
            if let Some(before) = before {
                before.await;
            }
            // It only ever closes.
            let _ = ended.await;
        };
        let all_over = all_over.boxed().shared();
        lines.insert(key.clone(), Line { all_over, length });
        drop(lines);
        let turn = DeliveryTurn {
            lines: Arc::clone(&self.lines),
            key,
            _ends: ends,
        };
        async move {
            if let Some(wait) = wait {
                wait.await;
            }
            turn
        }
        .boxed()
    }

    /// `inDeliveryOrder(projectId, taskId, deliver)`: does the work after every delivery that was asked for before
    /// it.
    pub fn run<Work: Future + Send>(
        &self,
        project_id: &str,
        task_id: &str,
        work: Work,
    ) -> impl Future<Output = Work::Output> + Send + use<Work> {
        let turn = self.take_turn(project_id, task_id);
        async move {
            let _turn = turn.await;
            work.await
        }
    }

    /// `deliveryInFlight(projectId, taskId)`: a delivery waits for its turn, starts the agent, or pastes.
    #[must_use]
    pub fn is_in_flight(&self, project_id: &str, task_id: &str) -> bool {
        lock(&self.lines).contains_key(&(project_id.to_owned(), task_id.to_owned()))
    }
}
