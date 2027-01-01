//! What the commands about workflows ask of `workflow-service.ts` and the files around it.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{Task, Workflow, WorkflowStartedWaiter, WorkflowSummary};
use kangentic_workflows::{
    AddedTaskInput, DeletedWorkflow, LinkEndSelector, LinkedTasks, LinkedTasksInput,
    NeverStartedDeletion, PauseOptions, PausedWorkflow, PlanInput, PlannedTaskInput, ProjectAccess,
    ReleasedWorkflowTask, ResumedWorkflow, SentBackTask, StartResult, TaskRouteInput,
    WorkflowRemoval, WorkflowView, Workflows,
};

pub use kangentic_workflows::TaskToSendBack as SendBack;

use crate::error::CommandError;

/// The workflows of every project, as an agent changes them. `home` is the project a workflow belongs to.
///
/// Each call fails when what it is asked cannot be done, or when a database cannot be read or written.
pub trait WorkflowCalls {
    /// `requireWorkflowRuntimeContext`
    ///
    /// # Errors
    /// When the app has not started its workflows yet.
    fn ready(&self) -> Result<(), CommandError>;

    /// `readWorkflow`
    fn read(&self, home: &str, workflow_id: &str) -> Result<WorkflowView, CommandError>;

    /// `summarizeWorkflow`
    fn summarize(&self, home: &str, workflow: Workflow) -> Result<WorkflowSummary, CommandError>;

    /// `checkPlannedModels`
    fn check_models<'a>(
        &'a self,
        home: &'a str,
        tasks: &'a [PlannedTaskInput],
    ) -> LocalBoxFuture<'a, Result<(), CommandError>>;

    /// `checkPlannedModel`. A refusal starts with `label`.
    fn check_model<'a>(
        &'a self,
        home: &'a str,
        task: &'a PlannedTaskInput,
        label: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), CommandError>>;

    /// `describeAutomationAgentForReply`: what to tell the user when no agent can judge the steps in these projects.
    /// Empty when one can.
    fn automation_agent_for_reply<'a>(
        &'a self,
        project_ids: &'a [String],
    ) -> LocalBoxFuture<'a, Result<String, CommandError>>;

    /// `savePlan`
    fn save_plan(
        &self,
        home: &str,
        workflow_id: &str,
        plan: &PlanInput,
    ) -> Result<Workflow, CommandError>;

    /// `createWorkflowWithPlan`
    fn create(
        &self,
        home: &str,
        brief: Option<&str>,
        plan: &PlanInput,
    ) -> Result<Workflow, CommandError>;

    /// `startWorkflow`. `reset_task_ids` are the tasks in progress that may go back to To Do.
    fn start<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        reset_task_ids: &'a [String],
    ) -> LocalBoxFuture<'a, Result<StartResult, CommandError>>;

    /// `pauseWorkflow`. `source` says who asked.
    fn pause<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        source: &'a str,
        caller_session_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<PausedWorkflow, CommandError>>;

    /// `resumeWorkflow`
    fn resume<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        source: &'a str,
    ) -> LocalBoxFuture<'a, Result<ResumedWorkflow, CommandError>>;

    /// `renameWorkflow`
    fn rename(&self, home: &str, workflow_id: &str, title: &str) -> Result<Workflow, CommandError>;

    /// `addWorkflowTask`
    fn add_task(
        &self,
        home: &str,
        workflow_id: &str,
        input: AddedTaskInput,
    ) -> Result<Task, CommandError>;

    /// `linkTasks`
    fn link(
        &self,
        home: &str,
        workflow_id: &str,
        input: &LinkedTasksInput,
    ) -> Result<LinkedTasks, CommandError>;

    /// `unlinkTasks`. Whether there was a link.
    fn unlink(
        &self,
        home: &str,
        workflow_id: &str,
        input: &LinkedTasksInput,
    ) -> Result<bool, CommandError>;

    /// `setTaskRoute`
    fn set_route(
        &self,
        home: &str,
        workflow_id: &str,
        input: &TaskRouteInput,
    ) -> Result<Task, CommandError>;

    /// `removeFromWorkflow`
    fn remove(
        &self,
        home: &str,
        workflow_id: &str,
        task: &LinkEndSelector,
    ) -> Result<WorkflowRemoval, CommandError>;

    /// `sendWorkflowTaskToTodo`
    fn send_back<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        task: &'a LinkEndSelector,
    ) -> LocalBoxFuture<'a, Result<SentBackTask, CommandError>>;

    /// `deleteWorkflow`
    fn delete(&self, home: &str, workflow_id: &str) -> Result<DeletedWorkflow, CommandError>;

    /// `deleteNeverStartedTasks`
    fn delete_never_started(
        &self,
        released: Vec<ReleasedWorkflowTask>,
    ) -> LocalBoxFuture<'_, NeverStartedDeletion>;

    /// `requestWorkflowAgentProjectAccess`
    fn request_project_access(
        self: Rc<Self>,
        home: &str,
        workflow_id: &str,
        project_id: &str,
    ) -> Result<ProjectAccess, CommandError>;
}

impl WorkflowCalls for Workflows {
    fn ready(&self) -> Result<(), CommandError> {
        Ok(self.require_ready()?)
    }

    fn read(&self, home: &str, workflow_id: &str) -> Result<WorkflowView, CommandError> {
        Ok(self.read_workflow(home, workflow_id)?)
    }

    fn summarize(&self, home: &str, workflow: Workflow) -> Result<WorkflowSummary, CommandError> {
        Ok(self.summarize_workflow(home, workflow)?)
    }

    fn check_models<'a>(
        &'a self,
        home: &'a str,
        tasks: &'a [PlannedTaskInput],
    ) -> LocalBoxFuture<'a, Result<(), CommandError>> {
        Box::pin(async move { Ok(self.check_planned_models(home, tasks).await?) })
    }

    fn check_model<'a>(
        &'a self,
        home: &'a str,
        task: &'a PlannedTaskInput,
        label: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), CommandError>> {
        Box::pin(async move { Ok(self.check_planned_model(home, task, label).await?) })
    }

    fn automation_agent_for_reply<'a>(
        &'a self,
        project_ids: &'a [String],
    ) -> LocalBoxFuture<'a, Result<String, CommandError>> {
        Box::pin(async move { Ok(self.automation_agent_for_reply(project_ids).await?) })
    }

    fn save_plan(
        &self,
        home: &str,
        workflow_id: &str,
        plan: &PlanInput,
    ) -> Result<Workflow, CommandError> {
        Ok(Self::save_plan(self, home, workflow_id, plan)?)
    }

    fn create(
        &self,
        home: &str,
        brief: Option<&str>,
        plan: &PlanInput,
    ) -> Result<Workflow, CommandError> {
        Ok(self.create_workflow_with_plan(home, brief, plan)?)
    }

    fn start<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        reset_task_ids: &'a [String],
    ) -> LocalBoxFuture<'a, Result<StartResult, CommandError>> {
        Box::pin(async move {
            Ok(self
                .start_workflow(home, workflow_id, reset_task_ids)
                .await?)
        })
    }

    fn pause<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        source: &'a str,
        caller_session_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<PausedWorkflow, CommandError>> {
        let options = PauseOptions {
            caller_session_id,
            reopened_tasks: &[],
        };
        Box::pin(async move {
            Ok(self
                .pause_workflow(home, workflow_id, source, options)
                .await?)
        })
    }

    fn resume<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        source: &'a str,
    ) -> LocalBoxFuture<'a, Result<ResumedWorkflow, CommandError>> {
        Box::pin(async move { Ok(self.resume_workflow(home, workflow_id, source).await?) })
    }

    fn rename(&self, home: &str, workflow_id: &str, title: &str) -> Result<Workflow, CommandError> {
        Ok(self.rename_workflow(home, workflow_id, title)?)
    }

    fn add_task(
        &self,
        home: &str,
        workflow_id: &str,
        input: AddedTaskInput,
    ) -> Result<Task, CommandError> {
        Ok(self.add_workflow_task(home, workflow_id, input)?)
    }

    fn link(
        &self,
        home: &str,
        workflow_id: &str,
        input: &LinkedTasksInput,
    ) -> Result<LinkedTasks, CommandError> {
        Ok(self.link_tasks(home, workflow_id, input)?)
    }

    fn unlink(
        &self,
        home: &str,
        workflow_id: &str,
        input: &LinkedTasksInput,
    ) -> Result<bool, CommandError> {
        Ok(self.unlink_tasks(home, workflow_id, input)?)
    }

    fn set_route(
        &self,
        home: &str,
        workflow_id: &str,
        input: &TaskRouteInput,
    ) -> Result<Task, CommandError> {
        Ok(self.set_task_route(home, workflow_id, input)?)
    }

    fn remove(
        &self,
        home: &str,
        workflow_id: &str,
        task: &LinkEndSelector,
    ) -> Result<WorkflowRemoval, CommandError> {
        Ok(self.remove_from_workflow(home, workflow_id, task)?)
    }

    fn send_back<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        task: &'a LinkEndSelector,
    ) -> LocalBoxFuture<'a, Result<SentBackTask, CommandError>> {
        Box::pin(async move { Ok(self.send_task_to_todo(home, workflow_id, task).await?) })
    }

    fn delete(&self, home: &str, workflow_id: &str) -> Result<DeletedWorkflow, CommandError> {
        Ok(self.delete_workflow(home, workflow_id)?)
    }

    fn delete_never_started(
        &self,
        released: Vec<ReleasedWorkflowTask>,
    ) -> LocalBoxFuture<'_, NeverStartedDeletion> {
        Box::pin(self.delete_never_started(released))
    }

    fn request_project_access(
        self: Rc<Self>,
        home: &str,
        workflow_id: &str,
        project_id: &str,
    ) -> Result<ProjectAccess, CommandError> {
        Ok(self.request_agent_project_access(home, workflow_id, project_id)?)
    }
}

/// What `kangentic-workflows` works out before it acts.
pub trait WorkflowChecks {
    /// `planStart`: the tasks in progress that a start sends back to To Do.
    ///
    /// # Errors
    /// Why the workflow cannot start.
    fn start_resets(
        &self,
        home: &str,
        workflow_id: &str,
    ) -> Result<Vec<WorkflowStartedWaiter>, CommandError>;

    /// `resolveSendBack`
    ///
    /// # Errors
    /// Why the task cannot go back.
    fn send_back(
        &self,
        home: &str,
        workflow_id: &str,
        task: &LinkEndSelector,
    ) -> Result<SendBack, CommandError>;

    /// `resolveProjectId`: the project with this id or name.
    ///
    /// # Errors
    /// When there is none.
    fn project_id(&self, home: &str, selector: &str) -> Result<String, CommandError>;
}

impl WorkflowChecks for Workflows {
    fn start_resets(
        &self,
        home: &str,
        workflow_id: &str,
    ) -> Result<Vec<WorkflowStartedWaiter>, CommandError> {
        Ok(self.tasks_a_start_resets(home, workflow_id)?)
    }

    fn send_back(
        &self,
        home: &str,
        workflow_id: &str,
        task: &LinkEndSelector,
    ) -> Result<SendBack, CommandError> {
        Ok(self.task_to_send_back(home, workflow_id, task)?)
    }

    fn project_id(&self, home: &str, selector: &str) -> Result<String, CommandError> {
        Ok(self.resolve_project_id(home, Some(selector))?)
    }
}
