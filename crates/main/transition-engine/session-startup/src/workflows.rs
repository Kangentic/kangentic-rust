//! The workflows of the app, as a start asks for them.

use std::rc::Rc;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{Task, Workflow};
use kangentic_workflows::Workflows;

use super::outside::StartupWorkflows;
use kangentic_accounts::report::caught_of;

impl StartupWorkflows for Rc<Workflows> {
    fn is_task_held_by_pause(&self, task: &Task, project_id: &str) -> bool {
        Workflows::is_task_held_by_pause(self, task, project_id)
    }

    fn workflow_of_task(&self, task: &Task, project_id: &str) -> Result<Option<Workflow>, Caught> {
        Workflows::workflow_of_task(self, task, project_id).map_err(|error| caught_of(&error))
    }
}
