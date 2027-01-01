//! The line of agents that wait for a slot, as the windows show it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use kangentic_ipc_task_lifecycle::agents::queue_snapshot::empty_queue_snapshot;
use kangentic_shared_types::{QueueSnapshot, ipc};
use serde_json::json;

use super::AppSessions;

/// `QUEUE_PUSH_COALESCE_MS`
const COALESCED_FOR: Duration = Duration::from_millis(100);

/// What the windows were told last.
pub(super) struct QueuePush {
    last: RefCell<QueueSnapshot>,
    has_timer: Cell<bool>,
}

impl Default for QueuePush {
    fn default() -> Self {
        Self {
            last: RefCell::new(empty_queue_snapshot()),
            has_timer: Cell::new(false),
        }
    }
}

impl AppSessions {
    /// `scheduleQueuePush`: many changes at once are one message.
    pub(super) fn push_queue_soon(self: &Rc<Self>) {
        if self.queue_push.has_timer.replace(true) {
            return;
        }
        let app = self.clone();
        self.parts.timers.after(COALESCED_FOR, move || {
            app.queue_push.has_timer.set(false);
            app.push_queue();
        });
    }

    fn push_queue(&self) {
        let parts = &self.parts;
        if parts.app.is_shutting_down() || parts.windows.is_closed() {
            return;
        }
        let snapshot = match parts.queue.snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.report("queue_snapshot", &*error);
                tracing::warn!("[SESSION] Could not read the agent queue: {error}");
                return;
            }
        };
        if *self.queue_push.last.borrow() == snapshot {
            return;
        }
        let told = json!(snapshot);
        self.queue_push.last.replace(snapshot);
        parts.windows.broadcast(ipc::SESSION_QUEUE_CHANGED, &[told]);
    }
}
