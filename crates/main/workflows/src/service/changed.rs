//! Tells the windows and main's own listeners that a workflow changed: `workflow-changed.ts`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::TimerId;
use kangentic_shared_types::{Task, WorkflowChangedEvent};

use crate::error::Result;
use crate::service::home::given;
use crate::workflows::Workflows;

/// Changes within this time go out together, one for each workflow.
const COALESCE: Duration = Duration::from_millis(30);

/// Sends `workflow:changed` to the main window and every window that shows it.
pub type ChangedWindow = Rc<dyn Fn(&WorkflowChangedEvent)>;
/// Hears that some workflow changed.
pub type ChangedListener = Rc<dyn Fn() -> Result<()>>;

/// Names a listener, so it can be taken off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ListenerId(u64);

#[derive(Default)]
pub(crate) struct ChangedPushes {
    window: RefCell<Option<ChangedWindow>>,
    pending: RefCell<IndexMap<String, WorkflowChangedEvent>>,
    flush: Cell<Option<TimerId>>,
    listeners: RefCell<IndexMap<ListenerId, ChangedListener>>,
    last_listener: Cell<u64>,
}

impl Workflows {
    /// `setWorkflowChangedWindow`. With `None`, what waits to go out is dropped.
    pub fn set_changed_window(&self, window: Option<ChangedWindow>) {
        let is_gone = window.is_none();
        *self.changed.window.borrow_mut() = window;
        if is_gone {
            self.changed.pending.borrow_mut().clear();
            if let Some(timer) = self.changed.flush.take() {
                self.app.timers.clear(timer);
            }
        }
    }

    /// `onWorkflowChanged`
    pub fn on_changed(&self, listener: ChangedListener) -> ListenerId {
        let id = ListenerId(self.changed.last_listener.get() + 1);
        self.changed.last_listener.set(id.0);
        self.changed.listeners.borrow_mut().insert(id, listener);
        id
    }

    /// What the original's `onWorkflowChanged` hands back.
    pub fn remove_changed_listener(&self, listener: ListenerId) {
        self.changed.listeners.borrow_mut().shift_remove(&listener);
    }

    /// `notifyWorkflowChanged`
    pub fn notify_changed(&self, project_id: &str, workflow_id: &str) {
        let has_window = self.changed.window.borrow().is_some();
        if !has_window && self.changed.listeners.borrow().is_empty() {
            return;
        }
        self.changed.pending.borrow_mut().insert(
            workflow_id.to_owned(),
            WorkflowChangedEvent {
                project_id: project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
            },
        );
        if self.changed.flush.get().is_some() {
            return;
        }
        let this = self.this.clone();
        let timer = self.app.timers.after(COALESCE, move || {
            if let Some(workflows) = this.upgrade() {
                workflows.flush_changed();
            }
        });
        self.changed.flush.set(Some(timer));
    }

    /// `notifyWorkflowOfTask`: nothing for a task in no workflow.
    pub fn notify_workflow_of_task(&self, task: Option<&Task>, project_id: Option<&str>) {
        let Some(task) = task else { return };
        let Some(workflow_id) = given(task.workflow_id.as_ref()) else {
            return;
        };
        let home = task.workflow_project_id.as_deref().or(project_id);
        if let Some(home) = home.filter(|home| !home.is_empty()) {
            self.notify_changed(home, workflow_id);
        }
    }

    fn flush_changed(&self) {
        self.changed.flush.set(None);
        let window = self.changed.window.borrow().clone();
        let events = std::mem::take(&mut *self.changed.pending.borrow_mut());
        let listeners: Vec<ChangedListener> =
            self.changed.listeners.borrow().values().cloned().collect();
        for listener in listeners {
            if let Err(error) = listener() {
                self.report(&error, "changed_listener");
                tracing::error!("[workflow-changed] Main listener threw: {error}");
            }
        }
        if let Some(window) = window {
            events.values().for_each(|event| window(event));
        }
    }
}
