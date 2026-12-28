//! `automation-failures.ts`: tells the main window about each row of a group that failed.

use kangentic_automations::{AutomationFailureNotices, AutomationRunSummary, FailureWindow};
use kangentic_shared_content::automations::manifest::is_exit_agent_row;
use kangentic_shared_types::{
    AutomationRunFailure, AutomationRunFailureStatus, AutomationTrigger, Task,
};

use crate::app::OpenProject;

/// `reportAutomationFailures`
pub fn report_automation_failures(
    notices: &AutomationFailureNotices,
    window: Option<&dyn FailureWindow>,
    open: &dyn OpenProject,
    summary: &AutomationRunSummary,
    task: &Task,
    project_id: Option<&str>,
    trigger: AutomationTrigger,
) {
    for failure in &summary.failures {
        let needs_the_agent_that_left = failure
            .r#type
            .known()
            .is_some_and(|automation_type| is_exit_agent_row(Some(trigger), automation_type));
        let notice = AutomationRunFailure {
            run_id: failure.run_id.clone(),
            automation_id: failure.automation_id.clone(),
            automation_name: failure.name.clone(),
            column_name: failure.column_name.clone(),
            task_id: task.id.clone(),
            task_title: task.title.clone(),
            project_id: project_id
                .map(str::to_owned)
                .or_else(|| open.id())
                .unwrap_or_default(),
            status: AutomationRunFailureStatus::Failed,
            detail: Some(failure.detail.clone()),
            run_again_offered: needs_the_agent_that_left.then_some(false),
        };
        notices.notify(window, project_id, &notice);
    }
}
