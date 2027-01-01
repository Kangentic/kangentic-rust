//! `task-windows.ts`: the windows and hidden browsers of a task whose work is over.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexSet;
use kangentic_browser_sessions::drive::passkeys::PasskeyGuard;
use kangentic_browser_sessions::lanes::LaneManager;
use kangentic_browser_sessions::lanes::design_browser::DesignBrowser;
use kangentic_browser_sessions::registry::PaneUnregisterReason;
use kangentic_pop_out::PopOutWindowManager;
use kangentic_shared_domain::js;
use kangentic_shared_domain::pop_out::parse_pop_out_instance_key;
use kangentic_shared_types::{PopOutDescriptor, PopOutTaskParams};

use crate::app::{Failure, HANDLER_STEP, Reports};

/// `popOutWindowManager`
pub trait PopOutWindows {
    /// `closeForTask`: how many windows closed.
    ///
    /// # Errors
    /// When a window does not close.
    fn close_for_task(&self, project_id: &str, task_id: &str) -> Result<usize, Failure>;

    /// `listOpenKeys`
    fn open_keys(&self) -> Vec<String>;

    /// `has('browser', owner)`: whether the owner's browser is in a window of its own.
    fn has_browser(&self, project_id: &str, owner_key: &str) -> bool;

    /// `close('browser', owner)`
    ///
    /// # Errors
    /// When the window does not close.
    fn close_browser(&self, project_id: &str, owner_key: &str) -> Result<(), Failure>;
}

fn browser_of(project_id: &str, owner_key: &str) -> PopOutDescriptor {
    PopOutDescriptor::Browser(PopOutTaskParams {
        project_id: project_id.to_owned(),
        task_id: owner_key.to_owned(),
    })
}

impl PopOutWindows for PopOutWindowManager {
    fn close_for_task(&self, project_id: &str, task_id: &str) -> Result<usize, Failure> {
        Ok(Self::close_for_task(self, project_id, task_id))
    }

    fn open_keys(&self) -> Vec<String> {
        self.list_open_keys()
    }

    fn has_browser(&self, project_id: &str, owner_key: &str) -> bool {
        self.has(&browser_of(project_id, owner_key))
    }

    fn close_browser(&self, project_id: &str, owner_key: &str) -> Result<(), Failure> {
        self.close(&browser_of(project_id, owner_key));
        Ok(())
    }
}

/// The browsers that agents of a task drive.
pub trait TaskBrowsers {
    /// `forgetAgentControl`
    fn forget_agent_control(&self, project_id: Option<&str>, task_id: &str);

    /// `destroyLanesForTask`: how many hidden browsers of the task closed.
    fn destroy_lanes(&self, task_id: &str) -> usize;

    /// `forgetDesignBrowser`: how many hidden pages of its Design agent closed.
    fn forget_design_browser(&self, task_id: &str) -> usize;
}

/// The real [`TaskBrowsers`].
#[derive(Clone)]
pub struct SessionBrowsers {
    pub passkeys: Arc<PasskeyGuard>,
    pub lanes: Arc<LaneManager>,
    pub design: Arc<DesignBrowser>,
}

impl TaskBrowsers for SessionBrowsers {
    fn forget_agent_control(&self, project_id: Option<&str>, task_id: &str) {
        self.passkeys.forget_agent_control(project_id, task_id);
    }

    fn destroy_lanes(&self, task_id: &str) -> usize {
        self.lanes
            .destroy_for_owner(task_id, PaneUnregisterReason::LaneDestroyed)
    }

    fn forget_design_browser(&self, task_id: &str) -> usize {
        self.design.forget(task_id)
    }
}

impl fmt::Debug for SessionBrowsers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionBrowsers")
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct TaskWindows {
    pub pop_outs: Rc<dyn PopOutWindows>,
    pub browsers: Rc<dyn TaskBrowsers>,
    pub reports: Rc<dyn Reports>,
}

impl TaskWindows {
    /// `closeTaskWindows`. A window that stays open does not stop the caller.
    ///
    /// Only for a task whose work is over, and after its sessions ended: a page that closes while its agent runs
    /// gets a hidden browser in its place.
    pub fn close(&self, project_id: Option<&str>, task_id: &str) {
        // Before what can fail, because it has to happen.
        self.browsers.forget_agent_control(project_id, task_id);
        let short_id = js::first_units(task_id, 8);
        let project = project_id.filter(|id| !id.is_empty());
        match project.map_or(Ok(0), |project| {
            self.pop_outs.close_for_task(project, task_id)
        }) {
            Ok(pop_outs) => {
                let lanes = self.browsers.destroy_lanes(task_id)
                    + self.browsers.forget_design_browser(task_id);
                if pop_outs > 0 || lanes > 0 {
                    tracing::info!(
                        "[TASK_WINDOWS] Closed {pop_outs} pop-out(s) and {lanes} lane(s) for task {short_id}"
                    );
                }
            }
            Err(error) => {
                let tags = [("area", "task_windows"), ("step", "close_windows")];
                self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
                tracing::warn!(
                    "[TASK_WINDOWS] Closing windows failed for task {short_id} (non-fatal): {error}"
                );
            }
        }
    }

    /// `closeProjectTaskWindows`: the same for every task of a project that has a window open.
    pub fn close_of_project(&self, project_id: &str) {
        let keys = self.pop_outs.open_keys();
        let owners = keys
            .iter()
            .filter_map(|key| parse_pop_out_instance_key(key));
        let task_ids: IndexSet<&str> = owners
            .filter(|owner| owner.project_id == project_id)
            .map(|owner| owner.task_id)
            .collect();
        for task_id in task_ids {
            self.close(Some(project_id), task_id);
        }
    }
}

impl fmt::Debug for TaskWindows {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskWindows")
            .finish_non_exhaustive()
    }
}
