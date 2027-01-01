//! Pauses a workflow with the agents of its tasks, and brings them back.

use std::collections::HashMap;
use std::rc::Rc;

use futures_util::future::join_all;
use indexmap::{IndexMap, IndexSet};
use kangentic_db_repositories::TaskMoveRepository;
use kangentic_shared_domain::sessions::{resume_block_reason_for_task, task_session_states_of};
use kangentic_shared_domain::workflows::{is_shown_paused_by_tasks, refusals, task_place};
use kangentic_shared_types::{
    Number, Session, SessionRecordStatus, Swimlane, SwimlaneRole, Task, Workflow,
    WorkflowAgentFailure, WorkflowPauseReport, WorkflowReopenedTask, WorkflowResumeReport,
    WorkflowState, WorkflowSummary, WorkflowTaskPlace,
};

use crate::error::{Result, WorkflowError};
use crate::service::home::is_archived;
use crate::service::service_app::PauseOutcome;
use crate::tasks::{WorkflowTask, hidden_boards_of};
use crate::turn::step_condition::{has_role, role_of};
use crate::workflows::Workflows;

#[derive(Debug, Clone, Copy, Default)]
pub struct PauseOptions<'a> {
    /// The session that asked for the pause. When it is one of the workflow's own, it pauses after its turn.
    pub caller_session_id: Option<&'a str>,
    /// The done tasks a person reopened, when that is the reason. Their agents go on.
    pub reopened_tasks: &'a [WorkflowReopenedTask],
}

#[derive(Debug, Clone, PartialEq)]
pub struct PausedWorkflow {
    pub workflow: Workflow,
    pub caller_pauses_after_turn: bool,
    pub report: WorkflowPauseReport,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResumedWorkflow {
    pub workflow: Workflow,
    pub report: WorkflowResumeReport,
}

/// What a resume did for one task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResumeOutcome {
    Resumed,
    Started,
    AlreadyRunning,
    Skipped,
}

/// What a resume does for one task.
enum ResumeStep {
    Live(Box<Session>),
    Skip,
    Resume,
    Start { column_id: String },
}

impl Workflows {
    /// `announceWorkflowBoards`
    pub(super) fn announce_workflow_boards(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<()> {
        let tasks = self.workflow_tasks(home_project_id, workflow_id)?;
        let projects: IndexSet<String> = tasks.into_iter().map(|task| task.project_id).collect();
        for project_id in &projects {
            self.announce_board_change(project_id);
        }
        Ok(())
    }

    /// `pauseWorkflow`. `source` says who asked, for the log.
    ///
    /// # Errors
    /// When it does not run, or a database fails. An agent that cannot be paused is in the report.
    pub async fn pause_workflow(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        source: &str,
        options: PauseOptions<'_>,
    ) -> Result<PausedWorkflow> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let title = &workflow.title;
        if workflow.state != WorkflowState::Running {
            return Err(WorkflowError::request(format!(
                "\"{title}\" is {}, so there is nothing to pause.",
                describe_state(&workflow)
            )));
        }
        let reopened = options.reopened_tasks;
        self.workflows_in(&*self.database(home_project_id)?)
            .set_state(workflow_id, WorkflowState::Paused, Some(reopened))?;
        self.recovery().cancel_workflow(workflow_id);
        self.notify_changed(home_project_id, workflow_id);
        self.announce_workflow_boards(home_project_id, workflow_id)?;
        let mut members = self.workflow_tasks(home_project_id, workflow_id)?;
        members.retain(|member| !reopened.iter().any(|entry| entry.task_id == member.task.id));
        for member in &members {
            self.app.deliveries.supersede_turn_end_work(&member.task.id);
        }
        let caller = options.caller_session_id.filter(|id| !id.is_empty());
        let caller = caller.and_then(|session_id| {
            let mut callers = members.iter();
            let member =
                callers.find(|member| member.task.session_id.as_deref() == Some(session_id))?;
            Some((member, session_id))
        });
        let pauses = members.iter().map(async |member| {
            if caller.is_some_and(|(caller, _)| caller.task.id == member.task.id) {
                return Ok(PauseOutcome::Paused);
            }
            let agents = &self.app.task_agents;
            agents
                .pause(&member.project_id, &member.task.id, None)
                .await
        });
        let outcomes = join_all(pauses).await;
        if let Some((member, session_id)) = caller {
            self.pause_own_session_after_turn(home_project_id, workflow_id, member, session_id);
        }
        let (mut paused, mut not_live, mut failed) = (0_usize, 0_usize, Vec::new());
        for (outcome, member) in outcomes.into_iter().zip(&members) {
            match outcome {
                Ok(PauseOutcome::Paused) => paused += 1,
                Ok(_) => not_live += 1,
                Err(error) => {
                    tracing::warn!(
                        "[WORKFLOW] Could not pause #{}: {error}",
                        member.task.display_id
                    );
                    failed.push(failure_of(member));
                }
            }
        }
        tracing::info!(
            "[WORKFLOW] Paused \"{title}\" from {source}: {paused} {} paused, {not_live} {} had no live agent, {}",
            plural(paused, "agent"),
            plural(not_live, "task"),
            failure_summary(&failed)
        );
        Ok(PausedWorkflow {
            workflow: self.require_workflow(home_project_id, workflow_id)?,
            caller_pauses_after_turn: caller.is_some(),
            report: WorkflowPauseReport {
                paused: paused.into(),
                not_live: not_live.into(),
                failed,
            },
        })
    }

    /// `pauseOwnSessionAfterTurn`: the agent that paused its own workflow still has to hear that it did.
    fn pause_own_session_after_turn(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        member: &WorkflowTask,
        session_id: &str,
    ) {
        let Some(workflows) = self.this.upgrade() else {
            return;
        };
        let own_call = self.app.task_agents.mark_own_call(session_id);
        let (home_project_id, workflow_id) = (home_project_id.to_owned(), workflow_id.to_owned());
        let (member, session_id) = (member.clone(), session_id.to_owned());
        self.detach(async move {
            let paused = workflows
                .pause_after_turn(&home_project_id, &workflow_id, &member, &session_id)
                .await;
            let display_id = member.task.display_id;
            match paused {
                Ok(Some(PauseOutcome::Declined)) => tracing::info!(
                    "[WORKFLOW] #{display_id} runs a newer session than the one that paused its workflow; \
                     left it running."
                ),
                Ok(_) => {}
                Err(error) => {
                    workflows.report(&error, "pause_member");
                    tracing::warn!(
                        "[WORKFLOW] Could not pause #{display_id} after its own pause call: {error}"
                    );
                }
            }
            drop(own_call);
        });
    }

    /// `None` when the workflow is not paused any more.
    async fn pause_after_turn(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        member: &WorkflowTask,
        session_id: &str,
    ) -> Result<Option<PauseOutcome>> {
        let agents = &self.app.task_agents;
        agents
            .wait_for_own_turn(session_id, "paused its own workflow")
            .await?;
        let workflow = self
            .workflows_in(&*self.database(home_project_id)?)
            .get_by_id(workflow_id)?;
        if !workflow.is_some_and(|workflow| workflow.state == WorkflowState::Paused) {
            return Ok(None);
        }
        let paused = agents.pause(&member.project_id, &member.task.id, Some(session_id));
        Ok(Some(paused.await?))
    }

    /// `isShownPausedByItsTasks`
    fn is_shown_paused(&self, home_project_id: &str, workflow: &Workflow) -> Result<bool> {
        let members = self.workflow_tasks(home_project_id, &workflow.id)?;
        let mut by_project: HashMap<String, Rc<[Swimlane]>> = HashMap::new();
        let mut columns_of = |project_id: &str| -> Rc<[Swimlane]> {
            if let Some(columns) = by_project.get(project_id) {
                return Rc::clone(columns);
            }
            let columns: Rc<[Swimlane]> = self.safe_columns(project_id).into();
            by_project.insert(project_id.to_owned(), Rc::clone(&columns));
            columns
        };
        let mut in_progress = 0_usize;
        for member in &members {
            let place = task_place(&columns_of(&member.project_id), &member.task);
            in_progress += usize::from(place == WorkflowTaskPlace::Working);
        }
        // The rest of a summary says nothing about this.
        Ok(is_shown_paused_by_tasks(&WorkflowSummary {
            workflow: workflow.clone(),
            task_count: members.len().into(),
            done_count: Number::ZERO,
            in_progress_count: in_progress.into(),
            queued_count: Number::ZERO,
            blocked_count: Number::ZERO,
            never_started_count: Number::ZERO,
            board_tasks: IndexMap::new(),
            agent: None,
            stalled_tasks: Vec::new(),
            hidden_boards: Vec::new(),
            paused_tasks: self.paused_tasks(&members, columns_of)?,
        }))
    }

    /// `resumeWorkflow`. `source` says who asked, for the log.
    ///
    /// # Errors
    /// When it is not paused, has tasks on a board whose host was removed, or a database fails. An agent that
    /// cannot be brought back is in the report.
    pub async fn resume_workflow(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        source: &str,
    ) -> Result<ResumedWorkflow> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let title = &workflow.title;
        let is_shown_paused = workflow.state == WorkflowState::Running
            && self.is_shown_paused(home_project_id, &workflow)?;
        if workflow.state != WorkflowState::Paused && !is_shown_paused {
            return Err(WorkflowError::request(format!(
                "\"{title}\" is {}, not paused.",
                describe_state(&workflow)
            )));
        }
        let read = self.read_workflow_tasks(home_project_id, workflow_id)?;
        let hidden_boards = hidden_boards_of(&read.hidden_tasks);
        if !hidden_boards.is_empty() {
            let refusal = refusals::hidden_board(title, &hidden_boards.join(", "));
            return Err(WorkflowError::request(refusal.english()));
        }
        if !is_shown_paused {
            self.workflows_in(&*self.database(home_project_id)?)
                .set_state(workflow_id, WorkflowState::Running, None)?;
        }
        self.notify_changed(home_project_id, workflow_id);
        self.announce_workflow_boards(home_project_id, workflow_id)?;
        let members = self.workflow_tasks(home_project_id, workflow_id)?;
        let back = members
            .iter()
            .map(|member| self.bring_back(&member.project_id, &member.task));
        let outcomes = join_all(back).await;
        let (mut resumed, mut started, mut already_running) = (0_usize, 0_usize, 0_usize);
        let mut failed = Vec::new();
        for (outcome, member) in outcomes.into_iter().zip(&members) {
            match outcome {
                Ok(ResumeOutcome::Resumed) => resumed += 1,
                Ok(ResumeOutcome::Started) => started += 1,
                Ok(ResumeOutcome::AlreadyRunning) => already_running += 1,
                Ok(ResumeOutcome::Skipped) => {}
                Err(error) => {
                    tracing::warn!(
                        "[WORKFLOW] Could not resume #{}: {error}",
                        member.task.display_id
                    );
                    failed.push(failure_of(member));
                }
            }
        }
        tracing::info!(
            "[WORKFLOW] Resumed \"{title}\" from {source}: {resumed} resumed, {started} started, \
             {already_running} already running, {}",
            failure_summary(&failed)
        );
        self.wake_engine(Some(workflow_id));
        Ok(ResumedWorkflow {
            workflow: self.require_workflow(home_project_id, workflow_id)?,
            report: WorkflowResumeReport {
                resumed: resumed.into(),
                started: started.into(),
                already_running: already_running.into(),
                failed,
            },
        })
    }

    /// `bringBackTaskAgent`
    async fn bring_back(&self, project_id: &str, task: &Task) -> Result<ResumeOutcome> {
        let columns = self.safe_columns(project_id);
        if is_archived(task) || working_column(&columns, &task.swimlane_id).is_none() {
            return Ok(ResumeOutcome::Skipped);
        }
        let agents = &self.app.task_agents;
        let locked = agents.lock(&task.id).await;
        let step = self.resume_step(project_id, &task.id, &columns);
        drop(locked);
        match step? {
            ResumeStep::Live(session) => {
                self.request_catch_up(&session);
                Ok(ResumeOutcome::AlreadyRunning)
            }
            ResumeStep::Skip => Ok(ResumeOutcome::Skipped),
            ResumeStep::Resume => match agents.resume(project_id, &task.id).await {
                Ok(Some(_)) => Ok(ResumeOutcome::Resumed),
                Ok(None) => Ok(ResumeOutcome::Skipped),
                Err(_) if self.is_resume_refused_now(project_id, &task.id) => {
                    Ok(ResumeOutcome::Skipped)
                }
                Err(error) => Err(error),
            },
            ResumeStep::Start { column_id } => {
                let start = agents.start(project_id, task, &column_id);
                let display_id = task.display_id;
                self.detach(async move {
                    if let Err(error) = start.await {
                        tracing::warn!(
                            "[WORKFLOW] Could not start #{display_id}'s agent on Resume: {error}"
                        );
                    }
                });
                Ok(ResumeOutcome::Started)
            }
        }
    }

    /// What happens to a task's agent, decided while nothing else changes its session.
    fn resume_step(
        &self,
        project_id: &str,
        task_id: &str,
        columns: &[Swimlane],
    ) -> Result<ResumeStep> {
        let agents = &self.app.task_agents;
        let (current, live_session) = agents.reconcile(project_id, task_id)?;
        if let Some(session) = live_session {
            return Ok(ResumeStep::Live(Box::new(session)));
        }
        let column = working_column(columns, &current.swimlane_id);
        let Some(column) = column.filter(|_| !is_archived(&current)) else {
            return Ok(ResumeStep::Skip);
        };
        let database = self.database(project_id)?;
        let latest = self.sessions_in(&database).get_latest_for_task(task_id)?;
        let latest_is_suspended = latest
            .as_ref()
            .is_some_and(|latest| latest.status == SessionRecordStatus::Suspended);
        let mut sessions = self.app.sessions.list();
        sessions.retain(|session| session.task_id == task_id);
        let states = task_session_states_of(&sessions);
        let paused_session_id = states.paused_session_id_by_task_id.get(task_id).copied();
        let project = self.app.projects.get(project_id)?;
        let project_path = project.as_ref().map(|project| project.path.as_str());
        let profiles = &self.app.board_profiles;
        let profile =
            profiles.task_profile(&current.id, current.profile_id.as_deref(), project_path);
        // A profile names its plan exit column by name, which only the columns tell. Nothing here asks for it.
        if profiles
            .with_profile(column, profile.as_ref(), columns)
            .auto_spawn
        {
            return Ok(if paused_session_id.is_some() || latest_is_suspended {
                ResumeStep::Resume
            } else {
                ResumeStep::Start {
                    column_id: column.id.clone(),
                }
            });
        }
        let resume_if = |is_held: bool| {
            if is_held {
                ResumeStep::Resume
            } else {
                ResumeStep::Skip
            }
        };
        if let Some(latest) = latest.as_ref().filter(|_| latest_is_suspended) {
            let suspended_by = latest.suspended_by.as_ref().and_then(|by| by.known());
            return Ok(resume_if(
                suspended_by.is_some_and(|by| agents.is_held_pause(by)),
            ));
        }
        let paused = sessions
            .iter()
            .find(|session| Some(session.id.as_str()) == paused_session_id);
        let paused_by = paused.and_then(|session| session.suspended_by.as_ref()?.as_ref()?.known());
        let entered_at =
            TaskMoveRepository::new(&database).visit_started_at(task_id, &column.id)?;
        let started_before_entry = match (&latest, &entered_at) {
            (Some(latest), Some(entered_at)) => latest.started_at < *entered_at,
            _ => false,
        };
        let is_held = paused_by.is_some_and(|by| agents.is_held_pause(by));
        Ok(resume_if(is_held && !started_before_entry))
    }

    /// `resumeNowRefused`: the task moved on while its agent was brought back, so there is nothing to resume.
    fn is_resume_refused_now(&self, project_id: &str, task_id: &str) -> bool {
        let read = || -> Result<bool> {
            let board = self.board(project_id)?;
            let Some(current) = self.tasks_in(&board.database).get_by_id(task_id)? else {
                return Ok(true);
            };
            let mut columns = board.columns.iter();
            let column = columns.find(|column| column.id == current.swimlane_id);
            Ok(resume_block_reason_for_task(&current, column.and_then(role_of)).is_some())
        };
        // The caller then reports the failure of the resume itself.
        read().unwrap_or(false)
    }
}

/// The column with this id, unless it is To Do or Done.
fn working_column<'a>(columns: &'a [Swimlane], column_id: &str) -> Option<&'a Swimlane> {
    let column = columns.iter().find(|column| column.id == column_id)?;
    let is_an_end = has_role(column, SwimlaneRole::Todo) || has_role(column, SwimlaneRole::Done);
    (!is_an_end).then_some(column)
}

fn failure_of(member: &WorkflowTask) -> WorkflowAgentFailure {
    WorkflowAgentFailure {
        project_id: member.project_id.clone(),
        task_id: member.task.id.clone(),
        display_id: member.task.display_id,
    }
}

fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        noun.to_owned()
    } else {
        format!("{noun}s")
    }
}

/// `failureSummary`
fn failure_summary(failed: &[WorkflowAgentFailure]) -> String {
    if failed.is_empty() {
        return "0 failed".to_owned();
    }
    let labels: Vec<String> = failed
        .iter()
        .map(|failure| format!("#{}", failure.display_id))
        .collect();
    format!("{} failed ({})", failed.len(), labels.join(", "))
}

/// `describeState` of the service, which knows only the state that is stored.
pub(super) fn describe_state(workflow: &Workflow) -> &'static str {
    match workflow.state.known() {
        Some(WorkflowState::Draft) => "not started",
        Some(WorkflowState::Running) => "running",
        Some(WorkflowState::Paused) => "paused",
        Some(WorkflowState::Done) => "complete",
        // What the original's text says of a state of a newer version.
        None => "undefined",
    }
}
