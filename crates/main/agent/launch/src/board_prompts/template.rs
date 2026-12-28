//! The `{{variables}}` of a saved prompt.

use std::error::Error;

use kangentic_shared_types::Task;

use crate::prompt::{
    TaskVarsHost, TaskVarsInput, TemplateVars, WorkflowXmlInput, interpolate_task_template,
    resolve_task_template_vars,
};

/// What went wrong in the app while a variable was looked up.
pub type VarsFailure = Box<dyn Error>;

/// The project a prompt is sent in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptProject {
    pub name: String,
    pub path: String,
}

/// What a saved prompt can say about a task.
pub trait PromptVarsHost: TaskVarsHost {
    /// # Errors
    /// When the project cannot be read.
    fn project(&self, project_id: &str) -> Result<Option<PromptProject>, VarsFailure>;

    /// `resolveDefaultBaseBranch`
    fn default_base_branch(&self, project_path: Option<&str>) -> String;

    /// `attachments.getPathsForTask`
    ///
    /// # Errors
    /// When the project's database cannot be read.
    fn attachment_paths(&self, project_id: &str, task_id: &str)
    -> Result<Vec<String>, VarsFailure>;

    /// `getDevPortForTask`
    fn dev_port(&self, task_id: &str) -> Option<u16>;

    /// `readWorkflowPromptFacts`
    fn workflow_facts(&self, task: &Task, project_id: &str) -> Option<WorkflowXmlInput>;

    /// `configuredDesignGuide`
    fn design_guide(&self, project_path: Option<&str>) -> Option<String>;
}

/// The variables of a saved prompt that goes to this task. Those of a move are empty, because it is none.
///
/// # Errors
/// When the project or the task's attachments cannot be read.
pub fn prompt_template_vars_for_task(
    host: &impl PromptVarsHost,
    project_id: &str,
    task: &Task,
) -> Result<TemplateVars, VarsFailure> {
    let project = host.project(project_id)?;
    let project_path = project.as_ref().map(|project| project.path.as_str());
    let workflow = host.workflow_facts(task, project_id);
    let design_guide = host.design_guide(project_path);
    let input = TaskVarsInput {
        task,
        default_base_branch: &host.default_base_branch(project_path),
        attachment_paths: &host.attachment_paths(project_id, &task.id)?,
        dev_port: host.dev_port(&task.id),
        project_path,
        project_name: project.as_ref().map(|project| project.name.as_str()),
        task_move: None,
        agent_reply: None,
        workflow: workflow.as_ref(),
        design_guide: design_guide.as_deref(),
    };
    Ok(resolve_task_template_vars(&input, host))
}

/// The text of a saved prompt for the agent of this task.
///
/// # Errors
/// When the project or the task's attachments cannot be read.
pub fn interpolate_prompt_for_task(
    host: &impl PromptVarsHost,
    project_id: &str,
    task: &Task,
    body: &str,
) -> Result<String, VarsFailure> {
    let vars = prompt_template_vars_for_task(host, project_id, task)?;
    Ok(interpolate_task_template(body, &vars))
}

/// The text of a saved prompt for a Command Terminal, which has no task. Every variable goes.
#[must_use]
pub fn interpolate_prompt_without_task(body: &str) -> String {
    interpolate_task_template(body, &TemplateVars::default())
}
