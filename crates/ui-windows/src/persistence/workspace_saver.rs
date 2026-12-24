//! Saves a layout a little after it settled.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_shared_types::SerializedWorkspace;
use kangentic_ui_helpers_text::page::{TimerId, Timers};

pub const WORKSPACE_SAVE_DEBOUNCE_MS: f64 = 500.0;

/// Where a layout comes from and goes to.
pub trait WorkspaceTarget {
    /// Nothing is saved without one.
    fn project_id(&self) -> Option<String>;
    fn workspace(&self) -> SerializedWorkspace;
    fn save(&self, project_id: &str, workspace: SerializedWorkspace);
    /// It is saved when this returns.
    fn save_now(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.save(project_id, workspace);
    }
}

struct Inner {
    target: Box<dyn WorkspaceTarget>,
    timers: Rc<dyn Timers>,
    waits: Cell<Option<TimerId>>,
}

impl Inner {
    fn call_off(&self) -> bool {
        let waited = self.waits.take();
        if let Some(timer) = waited {
            self.timers.clear_timeout(timer);
        }
        waited.is_some()
    }

    /// The project and its layout are read together, so a layout is never saved under another project.
    fn persist(&self, save: impl FnOnce(&dyn WorkspaceTarget, &str, SerializedWorkspace)) {
        if let Some(project_id) = self.target.project_id() {
            save(&*self.target, &project_id, self.target.workspace());
        }
    }
}

impl Drop for Inner {
    /// `dispose`
    fn drop(&mut self) {
        self.call_off();
    }
}

/// `createWorkspaceSaver`. A clone is the same one. A save that still waits when the last one is dropped is not
/// made.
#[derive(Clone)]
pub struct WorkspaceSaver(Rc<Inner>);

impl WorkspaceSaver {
    #[must_use]
    pub fn new(target: impl WorkspaceTarget + 'static, timers: Rc<dyn Timers>) -> Self {
        Self(Rc::new(Inner {
            target: Box::new(target),
            timers,
            waits: Cell::default(),
        }))
    }

    /// Saves the layout once nothing has changed for a while.
    pub fn on_change(&self) {
        self.0.call_off();
        let inner = Rc::downgrade(&self.0);
        let save = move || {
            if let Some(inner) = inner.upgrade() {
                inner.waits.set(None);
                inner.persist(|target, project_id, workspace| target.save(project_id, workspace));
            }
        };
        let timer = self
            .0
            .timers
            .set_timeout(WORKSPACE_SAVE_DEBOUNCE_MS, Box::new(save));
        self.0.waits.set(Some(timer));
    }

    /// Saves the layout before this returns, even when no change waits: a save that is under way must not be the
    /// last word when the window closes.
    pub fn flush(&self) {
        self.0.call_off();
        self.0
            .persist(|target, project_id, workspace| target.save_now(project_id, workspace));
    }

    /// Saves a change that still waits.
    pub fn flush_pending(&self) {
        if self.0.call_off() {
            self.0
                .persist(|target, project_id, workspace| target.save(project_id, workspace));
        }
    }
}
