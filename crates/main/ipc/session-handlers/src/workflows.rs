//! `workflows.ts`: what the Workflows page asks.
//!
//! While a workflow's own agent works on the plan, a person cannot change what is in it. The page's other changes
//! (a name, plan approval, where a card is drawn, a pause) go through at any time.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_pty_sessions::events::{EventKind, Events, ManagerEvent, Subscription};
use kangentic_shared_domain::workflows::refusals;
use kangentic_shared_types::{
    ActivityState, Number, PlanApproval, Workflow, WorkflowAgentStatus, WorkflowCanvasPosition,
    WorkflowDeleteFailure, WorkflowDeleteOptions, WorkflowDeleteReport, WorkflowDetail,
    WorkflowDraftLink, WorkflowFinishedTakeIn, WorkflowJoinCandidate, WorkflowListEntry,
    WorkflowPauseReport, WorkflowResumeReport, WorkflowStartReport, WorkflowSummary,
    WorkflowSupersession,
};
use kangentic_workflows::{
    AgentGrid, NeverStartedDeletion, PauseOptions, ReleasedWorkflowTask, TaskOnBoard,
    ViewTaskInput, WorkflowError, Workflows,
};
use serde::Deserialize;
use serde_json::Value;

/// Who a pause or a resume is said to come from.
const SOURCE: &str = "the Workflows page";

type Answer<T> = Result<T, WorkflowError>;
type Later<'a, T> = LocalBoxFuture<'a, Answer<T>>;

/// A workflow, by the project it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkflowPlace<'a> {
    pub project_id: &'a str,
    pub workflow_id: &'a str,
}

/// What the page's messages ask of workflows: `workflow-service.ts`, `workflow-view-service.ts` and
/// `workflow-agent.ts`.
///
/// # Errors
/// Each method answers why it did not do what it was asked.
#[expect(clippy::missing_errors_doc, reason = "said once above for all of them")]
pub trait WorkflowRequests {
    /// `requireWorkflowAgentIdle`
    fn require_agent_idle(&self, workflow_id: &str) -> Answer<()>;
    /// `listWorkflowSummaries`
    fn list(&self, project_id: &str) -> Answer<Vec<WorkflowSummary>>;
    /// `listAllWorkflowSummaries`
    fn list_all(&self) -> Answer<Vec<WorkflowListEntry>>;
    /// `listWorkflowSupersessions`
    fn list_supersessions(&self, project_id: &str) -> Answer<Vec<WorkflowSupersession>>;
    /// `readWorkflowDetail`
    fn detail(&self, place: WorkflowPlace<'_>) -> Answer<WorkflowDetail>;
    /// `createWorkflowForView`
    fn create(&self, project_id: &str, source_task_id: Option<&str>) -> Answer<Workflow>;
    /// `renameWorkflow`
    fn rename(&self, place: WorkflowPlace<'_>, title: &str) -> Answer<Workflow>;
    /// `setViewPlanApproval`
    fn set_plan_approval(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        approval: Option<PlanApproval>,
    ) -> Answer<()>;
    /// `deleteWorkflow`: the tasks that were in it.
    fn delete(&self, place: WorkflowPlace<'_>) -> Answer<Vec<ReleasedWorkflowTask>>;
    /// `deleteNeverStartedTasks`: how many are gone, and which are not.
    fn delete_never_started(
        &self,
        released: Vec<ReleasedWorkflowTask>,
    ) -> LocalBoxFuture<'_, (usize, Vec<WorkflowDeleteFailure>)>;
    /// `startWorkflow`
    fn start<'a>(
        &'a self,
        place: WorkflowPlace<'a>,
        reset_task_ids: &'a [String],
    ) -> Later<'a, Vec<WorkflowFinishedTakeIn>>;
    /// `pauseWorkflow`
    fn pause<'a>(
        &'a self,
        place: WorkflowPlace<'a>,
        source: &'a str,
    ) -> Later<'a, WorkflowPauseReport>;
    /// `resumeWorkflow`
    fn resume<'a>(
        &'a self,
        place: WorkflowPlace<'a>,
        source: &'a str,
    ) -> Later<'a, WorkflowResumeReport>;
    /// `addViewTask`: the new task's key.
    fn add_task(&self, place: WorkflowPlace<'_>, input: ViewTaskInput) -> Answer<String>;
    /// `updatePlannedTask`
    fn update_task(&self, place: WorkflowPlace<'_>, key: &str, input: ViewTaskInput) -> Answer<()>;
    /// `removeViewTask`
    fn remove_task(&self, place: WorkflowPlace<'_>, key: &str) -> Answer<()>;
    /// `setViewLink`
    fn set_link(
        &self,
        place: WorkflowPlace<'_>,
        link: &WorkflowDraftLink,
        linked: bool,
    ) -> Answer<()>;
    /// `listJoinCandidates`
    fn join_candidates(
        &self,
        place: WorkflowPlace<'_>,
        board_project_id: &str,
    ) -> Answer<Vec<WorkflowJoinCandidate>>;
    /// `addCardBlocker`
    fn add_card_blocker(
        &self,
        place: WorkflowPlace<'_>,
        blocked_key: &str,
        card: TaskOnBoard<'_>,
    ) -> Answer<()>;
    /// `setViewRoute`
    fn set_route(&self, place: WorkflowPlace<'_>, key: &str, column_ids: &[String]) -> Answer<()>;
    /// `setViewWait`
    fn set_wait(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        column_ids: Option<&[String]>,
    ) -> Answer<()>;
    /// `setViewPositions`
    fn set_positions(
        &self,
        place: WorkflowPlace<'_>,
        positions: Option<&[WorkflowCanvasPosition]>,
    ) -> Answer<()>;
    /// `openWorkflowAgent`
    fn open_agent(
        &self,
        place: WorkflowPlace<'_>,
        grid: AgentGrid,
    ) -> Later<'static, WorkflowAgentStatus>;
    /// `resumeWorkflowAgent`
    fn resume_agent(
        &self,
        place: WorkflowPlace<'_>,
        grid: AgentGrid,
    ) -> Later<'static, WorkflowAgentStatus>;
    /// `pauseWorkflowAgent`
    fn pause_agent<'a>(&'a self, workflow_id: &'a str) -> Later<'a, ()>;
}

impl WorkflowRequests for Rc<Workflows> {
    fn require_agent_idle(&self, workflow_id: &str) -> Answer<()> {
        Workflows::require_agent_idle(self, workflow_id)
    }

    fn list(&self, project_id: &str) -> Answer<Vec<WorkflowSummary>> {
        self.list_workflow_summaries(project_id)
    }

    fn list_all(&self) -> Answer<Vec<WorkflowListEntry>> {
        self.list_all_workflow_summaries()
    }

    fn list_supersessions(&self, project_id: &str) -> Answer<Vec<WorkflowSupersession>> {
        self.list_workflow_supersessions(project_id)
    }

    fn detail(&self, place: WorkflowPlace<'_>) -> Answer<WorkflowDetail> {
        self.read_workflow_detail(place.project_id, place.workflow_id)
    }

    fn create(&self, project_id: &str, source_task_id: Option<&str>) -> Answer<Workflow> {
        self.create_workflow_for_view(project_id, source_task_id)
    }

    fn rename(&self, place: WorkflowPlace<'_>, title: &str) -> Answer<Workflow> {
        self.rename_workflow(place.project_id, place.workflow_id, title)
    }

    fn set_plan_approval(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        approval: Option<PlanApproval>,
    ) -> Answer<()> {
        self.set_view_plan_approval(place.project_id, place.workflow_id, key, approval)
    }

    fn delete(&self, place: WorkflowPlace<'_>) -> Answer<Vec<ReleasedWorkflowTask>> {
        let deleted = self.delete_workflow(place.project_id, place.workflow_id)?;
        Ok(deleted.released)
    }

    fn delete_never_started(
        &self,
        released: Vec<ReleasedWorkflowTask>,
    ) -> LocalBoxFuture<'_, (usize, Vec<WorkflowDeleteFailure>)> {
        Box::pin(async move { told(Workflows::delete_never_started(self, released).await) })
    }

    fn start<'a>(
        &'a self,
        place: WorkflowPlace<'a>,
        reset_task_ids: &'a [String],
    ) -> Later<'a, Vec<WorkflowFinishedTakeIn>> {
        Box::pin(async move {
            let started = self.start_workflow(place.project_id, place.workflow_id, reset_task_ids);
            Ok(started.await?.counted_finished)
        })
    }

    fn pause<'a>(
        &'a self,
        place: WorkflowPlace<'a>,
        source: &'a str,
    ) -> Later<'a, WorkflowPauseReport> {
        Box::pin(async move {
            let options = PauseOptions::default();
            let paused = self.pause_workflow(place.project_id, place.workflow_id, source, options);
            Ok(paused.await?.report)
        })
    }

    fn resume<'a>(
        &'a self,
        place: WorkflowPlace<'a>,
        source: &'a str,
    ) -> Later<'a, WorkflowResumeReport> {
        Box::pin(async move {
            let resumed = self.resume_workflow(place.project_id, place.workflow_id, source);
            Ok(resumed.await?.report)
        })
    }

    fn add_task(&self, place: WorkflowPlace<'_>, input: ViewTaskInput) -> Answer<String> {
        self.add_view_task(place.project_id, place.workflow_id, input)
    }

    fn update_task(&self, place: WorkflowPlace<'_>, key: &str, input: ViewTaskInput) -> Answer<()> {
        self.update_planned_task(place.project_id, place.workflow_id, key, input)
    }

    fn remove_task(&self, place: WorkflowPlace<'_>, key: &str) -> Answer<()> {
        self.remove_view_task(place.project_id, place.workflow_id, key)
    }

    fn set_link(
        &self,
        place: WorkflowPlace<'_>,
        link: &WorkflowDraftLink,
        linked: bool,
    ) -> Answer<()> {
        self.set_view_link(place.project_id, place.workflow_id, link, linked)
    }

    fn join_candidates(
        &self,
        place: WorkflowPlace<'_>,
        board_project_id: &str,
    ) -> Answer<Vec<WorkflowJoinCandidate>> {
        self.list_join_candidates(place.project_id, place.workflow_id, board_project_id)
    }

    fn add_card_blocker(
        &self,
        place: WorkflowPlace<'_>,
        blocked_key: &str,
        card: TaskOnBoard<'_>,
    ) -> Answer<()> {
        Workflows::add_card_blocker(self, place.project_id, place.workflow_id, blocked_key, card)
    }

    fn set_route(&self, place: WorkflowPlace<'_>, key: &str, column_ids: &[String]) -> Answer<()> {
        self.set_view_route(place.project_id, place.workflow_id, key, column_ids)
    }

    fn set_wait(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        column_ids: Option<&[String]>,
    ) -> Answer<()> {
        self.set_view_wait(place.project_id, place.workflow_id, key, column_ids)
    }

    fn set_positions(
        &self,
        place: WorkflowPlace<'_>,
        positions: Option<&[WorkflowCanvasPosition]>,
    ) -> Answer<()> {
        self.set_view_positions(place.project_id, place.workflow_id, positions)
    }

    fn open_agent(
        &self,
        place: WorkflowPlace<'_>,
        grid: AgentGrid,
    ) -> Later<'static, WorkflowAgentStatus> {
        Workflows::open_agent(self, place.project_id, place.workflow_id, grid)
    }

    fn resume_agent(
        &self,
        place: WorkflowPlace<'_>,
        grid: AgentGrid,
    ) -> Later<'static, WorkflowAgentStatus> {
        Workflows::resume_agent(self, place.project_id, place.workflow_id, grid)
    }

    fn pause_agent<'a>(&'a self, workflow_id: &'a str) -> Later<'a, ()> {
        Box::pin(Workflows::pause_agent(self, workflow_id))
    }
}

/// What the page is told of the tasks that were to be deleted: how many are gone, and which are not.
fn told(ended: NeverStartedDeletion) -> (usize, Vec<WorkflowDeleteFailure>) {
    let failed = ended
        .failed
        .into_iter()
        .map(|failed| WorkflowDeleteFailure {
            project_id: failed.task.project_id,
            task_id: failed.task.task_id,
            display_id: failed.task.display_id,
            reason: failed.reason,
        });
    (ended.deleted.len(), failed.collect())
}

/// What a workflow does when its own agent's session changes.
pub trait WorkflowAgentNews {
    fn absent(&self, session_id: &str);
    fn activity(&self, session_id: &str, activity: ActivityState);
    fn exited(&self, session_id: &str, exit_code: i64, is_intentional: bool);
    fn idle_timeout(&self, session_id: &str);
    fn session_removed(&self, session_id: &str);
    fn reported_conversation(&self, session_id: &str, project_id: &str, agent_session_id: &str);
}

impl WorkflowAgentNews for Rc<Workflows> {
    fn absent(&self, session_id: &str) {
        self.agent_absent(session_id);
    }

    fn activity(&self, session_id: &str, activity: ActivityState) {
        self.agent_activity(session_id, activity);
    }

    fn exited(&self, session_id: &str, exit_code: i64, is_intentional: bool) {
        self.agent_exited(session_id, exit_code, is_intentional);
    }

    fn idle_timeout(&self, session_id: &str) {
        self.agent_idle_timeout(session_id);
    }

    fn session_removed(&self, session_id: &str) {
        self.agent_session_removed(session_id);
    }

    fn reported_conversation(&self, session_id: &str, project_id: &str, agent_session_id: &str) {
        self.agent_reported_conversation(session_id, project_id, agent_session_id);
    }
}

/// `registerWorkflowAgentLifecycle`: tells workflows what the sessions of their agents do, for as long as the
/// answer is held.
#[must_use]
pub fn follow_workflow_agents(
    events: &Events,
    workflows: &Rc<dyn WorkflowAgentNews>,
) -> Vec<Subscription> {
    let kinds = [
        EventKind::AgentAbsent,
        EventKind::Activity,
        EventKind::Exit,
        EventKind::IdleTimeout,
        EventKind::SessionRemoved,
        EventKind::AgentSessionId,
    ];
    let listen = |kind| {
        let workflows = workflows.clone();
        events.on(kind, move |event| tell(&*workflows, event))
    };
    kinds.into_iter().map(listen).collect()
}

fn tell(workflows: &dyn WorkflowAgentNews, event: &ManagerEvent) {
    match event {
        ManagerEvent::AgentAbsent { session_id, .. } => workflows.absent(session_id),
        ManagerEvent::Activity {
            session_id,
            activity,
            ..
        } => workflows.activity(session_id, *activity),
        ManagerEvent::Exit {
            session_id,
            exit_code,
            intentional,
        } => workflows.exited(session_id, *exit_code, *intentional),
        ManagerEvent::IdleTimeout { session_id, .. } => workflows.idle_timeout(session_id),
        ManagerEvent::SessionRemoved { session_id, .. } => workflows.session_removed(session_id),
        ManagerEvent::AgentSessionId {
            session_id,
            project_id,
            agent_session_id,
            ..
        } => workflows.reported_conversation(session_id, project_id, agent_session_id),
        _ => {}
    }
}

/// `gridSize`: a whole number above zero.
fn grid_size(value: &Value) -> Option<Number> {
    let size = value
        .as_f64()
        .filter(|size| size.fract() == 0.0 && *size > 0.0);
    size.map(Number::new)
}

/// Where the page put the cards. The last entry of a card counts, and one that names no place leaves the card where
/// it is.
fn places_on_canvas(positions: &[Value]) -> Answer<Vec<WorkflowCanvasPosition>> {
    let mut places = IndexMap::new();
    for position in positions {
        if position.is_null() {
            return Err(WorkflowError::App(
                "Cannot read properties of null (reading 'key')".into(),
            ));
        }
        let key = position.get("key").and_then(Value::as_str);
        places.insert(key, WorkflowCanvasPosition::deserialize(position).ok());
    }
    Ok(places.into_values().flatten().collect())
}

/// The size of the terminal a page has for the agent, as far as it says one.
fn grid(cols: &Value, rows: &Value) -> AgentGrid {
    AgentGrid {
        cols: grid_size(cols),
        rows: grid_size(rows),
    }
}

/// `registerWorkflowHandlers`. Its last part is [`follow_workflow_agents`].
#[derive(Clone)]
pub struct WorkflowMessages {
    pub workflows: Rc<dyn WorkflowRequests>,
}

/// # Errors
/// Each message answers why it was refused, or what failed.
#[expect(clippy::missing_errors_doc, reason = "said once above for all of them")]
impl WorkflowMessages {
    /// `IPC.WORKFLOW_LIST`
    pub fn list(&self, project_id: &str) -> Answer<Vec<WorkflowSummary>> {
        self.workflows.list(project_id)
    }

    /// `IPC.WORKFLOW_LIST_ALL`
    pub fn list_all(&self) -> Answer<Vec<WorkflowListEntry>> {
        self.workflows.list_all()
    }

    /// `IPC.WORKFLOW_LIST_SUPERSESSIONS`
    pub fn list_supersessions(&self, project_id: &str) -> Answer<Vec<WorkflowSupersession>> {
        self.workflows.list_supersessions(project_id)
    }

    /// `IPC.WORKFLOW_GET`
    pub fn detail(&self, place: WorkflowPlace<'_>) -> Answer<WorkflowDetail> {
        self.workflows.detail(place)
    }

    /// `IPC.WORKFLOW_CREATE`
    pub fn create(&self, project_id: &str, source_task_id: Option<&str>) -> Answer<Workflow> {
        self.workflows.create(project_id, source_task_id)
    }

    /// `IPC.WORKFLOW_RENAME`
    pub fn rename(&self, place: WorkflowPlace<'_>, title: &str) -> Answer<Workflow> {
        self.workflows.rename(place, title)
    }

    /// `IPC.WORKFLOW_SET_TASK_PLAN_APPROVAL`. `null` follows the workflow, and a value that is missing is refused.
    pub fn set_task_plan_approval(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        plan_approval: Option<&Value>,
    ) -> Answer<()> {
        let approval = plan_approval.and_then(|value| Option::deserialize(value).ok());
        let approval = approval.ok_or_else(|| {
            let reason = refusals::plan_approval_value();
            WorkflowError::Request(reason.english().to_string())
        })?;
        self.workflows.set_plan_approval(place, key, approval)
    }

    /// `IPC.WORKFLOW_DELETE`
    pub async fn delete(
        &self,
        place: WorkflowPlace<'_>,
        options: Option<&WorkflowDeleteOptions>,
    ) -> Answer<WorkflowDeleteReport> {
        let released = self.workflows.delete(place)?;
        let deletes = options.is_some_and(|options| options.delete_never_started == Some(true));
        let (deleted, failed) = if deletes {
            self.workflows.delete_never_started(released).await
        } else {
            (0, Vec::new())
        };
        Ok(WorkflowDeleteReport {
            deleted: deleted.into(),
            failed,
        })
    }

    /// `IPC.WORKFLOW_START`
    pub async fn start(
        &self,
        place: WorkflowPlace<'_>,
        reset_task_ids: &[String],
    ) -> Answer<WorkflowStartReport> {
        self.workflows.require_agent_idle(place.workflow_id)?;
        let counted_finished = self.workflows.start(place, reset_task_ids).await?;
        Ok(WorkflowStartReport { counted_finished })
    }

    /// `IPC.WORKFLOW_PAUSE`
    pub async fn pause(&self, place: WorkflowPlace<'_>) -> Answer<WorkflowPauseReport> {
        self.workflows.pause(place, SOURCE).await
    }

    /// `IPC.WORKFLOW_RESUME`
    pub async fn resume(&self, place: WorkflowPlace<'_>) -> Answer<WorkflowResumeReport> {
        self.workflows.resume(place, SOURCE).await
    }

    /// `IPC.WORKFLOW_ADD_TASK`
    pub fn add_task(&self, place: WorkflowPlace<'_>, input: ViewTaskInput) -> Answer<String> {
        self.workflows.require_agent_idle(place.workflow_id)?;
        self.workflows.add_task(place, input)
    }

    /// `IPC.WORKFLOW_UPDATE_TASK`
    pub fn update_task(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        input: ViewTaskInput,
    ) -> Answer<()> {
        self.workflows.require_agent_idle(place.workflow_id)?;
        self.workflows.update_task(place, key, input)
    }

    /// `IPC.WORKFLOW_REMOVE_TASK`
    pub fn remove_task(&self, place: WorkflowPlace<'_>, key: &str) -> Answer<()> {
        self.workflows.require_agent_idle(place.workflow_id)?;
        self.workflows.remove_task(place, key)
    }

    /// `IPC.WORKFLOW_SET_LINK`
    pub fn set_link(
        &self,
        place: WorkflowPlace<'_>,
        link: &WorkflowDraftLink,
        linked: bool,
    ) -> Answer<()> {
        self.workflows.require_agent_idle(place.workflow_id)?;
        self.workflows.set_link(place, link, linked)
    }

    /// `IPC.WORKFLOW_LIST_JOIN_CANDIDATES`
    pub fn join_candidates(
        &self,
        place: WorkflowPlace<'_>,
        board_project_id: &str,
    ) -> Answer<Vec<WorkflowJoinCandidate>> {
        self.workflows.join_candidates(place, board_project_id)
    }

    /// `IPC.WORKFLOW_ADD_CARD_BLOCKER`
    pub fn add_card_blocker(
        &self,
        place: WorkflowPlace<'_>,
        blocked_key: &str,
        card: TaskOnBoard<'_>,
    ) -> Answer<()> {
        self.workflows.require_agent_idle(place.workflow_id)?;
        self.workflows.add_card_blocker(place, blocked_key, card)
    }

    /// `IPC.WORKFLOW_SET_ROUTE`. What is no list counts as an empty one.
    pub fn set_route(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        column_ids: Option<&[String]>,
    ) -> Answer<()> {
        self.workflows.require_agent_idle(place.workflow_id)?;
        self.workflows
            .set_route(place, key, column_ids.unwrap_or_default())
    }

    /// `IPC.WORKFLOW_SET_WAIT`. What is no list is `None`.
    pub fn set_wait(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        column_ids: Option<&[String]>,
    ) -> Answer<()> {
        self.workflows.require_agent_idle(place.workflow_id)?;
        self.workflows.set_wait(place, key, column_ids)
    }

    /// `IPC.WORKFLOW_SET_POSITIONS`. `null` clears them, and a list that is missing is refused.
    pub fn set_positions(&self, place: WorkflowPlace<'_>, positions: Option<&Value>) -> Answer<()> {
        let positions = match positions {
            Some(Value::Null) => None,
            Some(Value::Array(positions)) => Some(places_on_canvas(positions)?),
            _ => {
                let reason = "Card places must be a list, or null to clear them.";
                return Err(WorkflowError::Request(reason.to_owned()));
            }
        };
        self.workflows.set_positions(place, positions.as_deref())
    }

    /// `IPC.WORKFLOW_AGENT_OPEN`
    pub async fn open_agent(
        &self,
        place: WorkflowPlace<'_>,
        cols: &Value,
        rows: &Value,
    ) -> Answer<WorkflowAgentStatus> {
        self.workflows.open_agent(place, grid(cols, rows)).await
    }

    /// `IPC.WORKFLOW_AGENT_RESUME`
    pub async fn resume_agent(
        &self,
        place: WorkflowPlace<'_>,
        cols: &Value,
        rows: &Value,
    ) -> Answer<WorkflowAgentStatus> {
        self.workflows.resume_agent(place, grid(cols, rows)).await
    }

    /// `IPC.WORKFLOW_AGENT_PAUSE`
    pub async fn pause_agent(&self, workflow_id: &str) -> Answer<()> {
        self.workflows.pause_agent(workflow_id).await
    }
}

impl fmt::Debug for WorkflowMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkflowMessages")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::Number;
    use kangentic_workflows::{FailedDeletion, NeverStartedDeletion, ReleasedWorkflowTask};
    use serde_json::json;

    use super::told;

    fn task(task_id: &str, display_id: u32) -> ReleasedWorkflowTask {
        ReleasedWorkflowTask {
            project_id: "project".to_owned(),
            task_id: task_id.to_owned(),
            display_id: Number::new(f64::from(display_id)),
            other_project: None,
            never_started: true,
        }
    }

    /// `workflows.ts`, `WORKFLOW_DELETE`: a task that was kept is neither counted nor named as a failure.
    #[test]
    fn the_page_hears_how_many_tasks_are_gone_and_which_stayed_and_why() {
        let (deleted, failed) = told(NeverStartedDeletion {
            deleted: vec![task("a", 1), task("b", 2)],
            kept: vec![task("c", 3)],
            failed: vec![FailedDeletion {
                task: task("d", 4),
                reason: "It is busy".to_owned(),
            }],
        });
        assert_eq!(deleted, 2);
        assert_eq!(
            json!(failed),
            json!([{ "projectId": "project", "taskId": "d", "displayId": 4, "reason": "It is busy" }])
        );
    }
}
