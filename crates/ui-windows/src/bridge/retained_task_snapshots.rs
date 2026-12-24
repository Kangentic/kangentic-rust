//! The tasks of windows that stay alive while another project is open, whose board no longer has them.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use kangentic_shared_types::Task;
use kangentic_ui_stores_board::Shared;

use crate::store::types::{ManagedWindow, WindowContentKind};

/// A clone is the same one.
#[derive(Clone, Default)]
pub struct RetainedTasks(Rc<RefCell<HashMap<String, Shared<Task>>>>);

impl RetainedTasks {
    /// `captureRetainedTasks`
    pub fn capture(&self, tasks: impl IntoIterator<Item = Shared<Task>>) {
        let tasks = tasks.into_iter().map(|task| (task.id.clone(), task));
        self.0.borrow_mut().extend(tasks);
    }

    /// `getRetainedTask`
    #[must_use]
    pub fn get(&self, task_id: &str) -> Option<Shared<Task>> {
        self.0.borrow().get(task_id).cloned()
    }

    /// `pruneRetainedTasks`
    pub fn prune(&self, retained_task_ids: &HashSet<String>) {
        self.0
            .borrow_mut()
            .retain(|task_id, _| retained_task_ids.contains(task_id));
    }
}

/// What a project switch keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowRetention {
    /// The tasks whose windows go into hiding now.
    pub retain_anchors: Vec<String>,
    /// Those, and the tasks of windows in hiding for another project.
    pub snapshot_task_ids: HashSet<String>,
}

#[must_use]
pub fn plan_window_retention<'a>(
    windows: impl IntoIterator<Item = &'a ManagedWindow>,
    has_mounted_pane: impl Fn(&str) -> bool,
) -> WindowRetention {
    let mut plan = WindowRetention::default();
    for window in windows {
        if window.kind != WindowContentKind::TaskDetail {
            continue;
        }
        if window.retained_project_id.is_none() {
            if !has_mounted_pane(&window.anchor) {
                continue;
            }
            plan.retain_anchors.push(window.anchor.clone());
        }
        plan.snapshot_task_ids.insert(window.anchor.clone());
    }
    plan
}
