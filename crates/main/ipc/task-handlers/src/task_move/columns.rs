//! The automations of the column a task leaves, and of the one it comes to.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::task_move::move_ends_agent::{MoveEndsAgent, exit_agent_ending_reason};
use futures_util::future::LocalBoxFuture;
use kangentic_automations::turn_end::WaitedMessage;
use kangentic_automations::turn_end::turn_app::AgentMessage;
use kangentic_automations::{Call, MessageDelivery, WithRuns, show_automation_notification};
use kangentic_ipc_task_lifecycle::automations::automation_failures::report_automation_failures;
use kangentic_ipc_task_lifecycle::messages::exit_message_carry::{
    CarriedExitMessage, carry_exit_message,
};
use kangentic_ipc_task_lifecycle::messages::exit_message_delivery::EXIT_BUDGET_ABORT_REASON;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::{
    OnMessageOutcome, sent_report,
};
use kangentic_shared_types::{
    AutoCommandMode, AutomationTrigger, NotificationInput, OrUnknown, Swimlane, Task,
};

use super::commit::{Live, Moved};
use super::outside::ColumnGroup;
use super::{Move, TaskMover, short};
use crate::app::{Failure, KeptRepos, ProjectRepos, Repos};
use crate::sessions::launches::TaskProject;

/// The messages of the old column that go to the agent when it is back.
pub(super) type Carried = Rc<RefCell<Vec<CarriedExitMessage>>>;

/// The rows of the new column, which run once the task's lock is free.
pub(super) struct EnterGroup {
    pub(super) project: TaskProject,
    /// The task as it was before the move.
    pub(super) task: Task,
    pub(super) from_lane: Option<Swimlane>,
    pub(super) to_lane: Swimlane,
    /// The row whose message the move has sent, and the run that says so.
    pub(super) delivered: Option<(String, String)>,
    pub(super) is_agent_paused: bool,
}

/// How a message goes to the agent. A mode the app does not know is read as "right away", as the original does.
pub(super) fn mode_of(mode: &OrUnknown<AutoCommandMode>) -> AutoCommandMode {
    mode.known().unwrap_or(AutoCommandMode::Immediate)
}

/// How the tables are reached when a message has arrived.
type ReachRepos = for<'repos> fn(&'repos ProjectRepos, &str) -> Result<Repos<'repos>, Failure>;

/// They are taken only then, and the project is opened for it.
pub(super) fn opened<'repos>(
    repos: &'repos ProjectRepos,
    project_id: &str,
) -> Result<Repos<'repos>, Failure> {
    repos.of(Some(project_id))
}

impl TaskMover {
    fn shows_notification(&self) -> Rc<dyn Fn(NotificationInput) -> Result<(), Failure>> {
        let notices = self.notices.clone();
        Rc::new(move |input| show_automation_notification(&*notices, &input))
    }

    /// `revisingSentRun`: the run that says "Sent" is put right first.
    pub(super) fn revising_sent_run(
        &self,
        project_id: &str,
        run_id: Option<String>,
        reach: ReachRepos,
        on_outcome: OnMessageOutcome,
    ) -> OnMessageOutcome {
        let (repos, project_id) = (self.repos.clone(), project_id.to_owned());
        let with_runs: WithRuns = Box::new(move |work| {
            work(&reach(&repos, &project_id)?.automation_runs());
            Ok(())
        });
        let revise = self.sent_runs.revising(with_runs, run_id, Box::new(|_| {}));
        Rc::new(move |report| {
            revise(&sent_report(&report));
            on_outcome(report)
        })
    }

    /// `reportAutoCommandOutcome`, for a message of this task.
    pub(super) fn reports_outcome(&self, project_id: &str, task: &Task) -> OnMessageOutcome {
        let (outcomes, project_id, task) =
            (self.outcomes.clone(), project_id.to_owned(), task.clone());
        Rc::new(move |report| outcomes.report(&project_id, &task, &report))
    }

    /// Sends a row's message to the agent the task has by then, and waits for nothing.
    fn send_entered(
        &self,
        project_id: &str,
        task: &Task,
        delivery: MessageDelivery,
    ) -> Result<Option<String>, Failure> {
        let current = self.repos.kept(project_id)?.tasks().get_by_id(&task.id)?;
        let Some(session_id) = current
            .and_then(|task| task.session_id)
            .filter(|id| !id.is_empty())
        else {
            return Ok(None);
        };
        let message = AgentMessage {
            task_id: task.id.clone(),
            session_id,
            message: delivery.message,
            mode: mode_of(&delivery.mode),
            verifier: self
                .verifiers
                .for_agent(project_id, task.agent.as_deref(), &task.id),
            freshly_spawned: false,
        };
        let to_card = self.reports_outcome(project_id, task);
        let on_outcome = self.revising_sent_run(
            project_id,
            Some(delivery.run_id),
            ProjectRepos::kept,
            to_card,
        );
        self.in_background.send(message, on_outcome);
        Ok(None)
    }
}

impl Move {
    /// Runs the rows of the column the task leaves. Answers the messages that wait for the agent to come back. A
    /// failure does not stop the move.
    pub(super) async fn run_exit(
        &self,
        moved: &Moved,
        ending: Option<MoveEndsAgent>,
        live: Option<&Live>,
    ) -> Carried {
        let carried = Carried::default();
        let Some(from_lane) = &moved.from_lane else {
            return carried;
        };
        let task = &moved.task;
        let fate = live.map(|live| &live.fate);
        let agent_ending_reason = moved
            .session_id()
            .and_then(|_| exit_agent_ending_reason(ending, Some(&moved.to_lane), fate));
        let running = self.parts.groups.run(ColumnGroup {
            project: moved.project.clone(),
            task: task.clone(),
            lane: from_lane.clone(),
            trigger: AutomationTrigger::Exit,
            from_column: Some(from_lane.clone()),
            to_column: Some(moved.to_lane.clone()),
            signal: self.controller.signal().clone(),
            agent_ending_reason,
            already_delivered: HashMap::new(),
            agent_paused: false,
            deliver_to_agent: self.delivers_before_leaving(moved, live, &carried),
            show_notification: self.parts.shows_notification(),
            on_progress: self.parts.progress.callback(&task.id),
        });
        match running.await {
            Ok(summary) => report_automation_failures(
                &self.parts.failures,
                self.parts.failure_window.as_deref(),
                &*self.parts.repos.open,
                &summary,
                task,
                Some(&moved.project.id),
                AutomationTrigger::Exit,
            ),
            Err(error) => {
                self.parts.report("exit_automations", &*error);
                let short_id = short(self.task_id());
                tracing::error!("[TASK_MOVE] Exit automations failed for task {short_id}: {error}");
            }
        }
        self.parts.progress.clear(&task.id);
        carried
    }

    /// Hands a message of the old column to the agent before it goes, or keeps it for the agent that comes back.
    fn delivers_before_leaving(
        &self,
        moved: &Moved,
        live: Option<&Live>,
        carried: &Carried,
    ) -> Call<MessageDelivery, Option<String>> {
        let (mover, carried) = (self.parts.clone(), carried.clone());
        let session_id = moved.session_id().map(str::to_owned);
        let carrying = live.and_then(|live| live.fate.carrying());
        let (project_id, column) = (moved.project.id.clone(), moved.to_lane.name.clone());
        let (task_id, agent) = (moved.task.id.clone(), moved.task.agent.clone());
        Rc::new(move |delivery| -> LocalBoxFuture<'static, _> {
            let (mover, carried, session_id) = (mover.clone(), carried.clone(), session_id.clone());
            let (project_id, column) = (project_id.clone(), column.clone());
            let (task_id, agent) = (task_id.clone(), agent.clone());
            Box::pin(async move {
                let Some(session_id) = session_id else {
                    return Ok(None);
                };
                if let Some(fate) = carrying {
                    let message = CarriedExitMessage {
                        message: delivery.message,
                        run_id: delivery.run_id,
                    };
                    let detail =
                        carry_exit_message(&mut carried.borrow_mut(), message, fate, &column)?;
                    return Ok(Some(detail));
                }
                let verifier = mover
                    .verifiers
                    .for_agent(&project_id, agent.as_deref(), &task_id);
                let waited = WaitedMessage {
                    message: AgentMessage {
                        task_id,
                        session_id,
                        message: delivery.message,
                        mode: mode_of(&delivery.mode),
                        verifier,
                        freshly_spawned: false,
                    },
                    signal: delivery.signal,
                    always_waits_for_turn: false,
                    abort_reason: EXIT_BUDGET_ABORT_REASON,
                    accept_held: false,
                    idle_without_quiet_ms: None,
                };
                mover.messages.deliver_and_wait(waited).await?;
                Ok(None)
            })
        })
    }

    /// Runs the rows of the new column. A failure is only reported, because the task is there.
    pub(super) async fn run_enter(&self, enter: EnterGroup) {
        let task_id = enter.task.id.clone();
        if !self.is_aborted()
            && let Err(error) = self.enter(enter).await
        {
            self.parts.report("enter_automations", &*error);
            let short_id = short(self.task_id());
            tracing::error!("[TASK_MOVE] Enter automations failed for task {short_id}: {error}");
        }
        self.parts.progress.clear(&task_id);
    }

    async fn enter(&self, enter: EnterGroup) -> Result<(), Failure> {
        let EnterGroup {
            project,
            task,
            from_lane,
            to_lane,
            delivered,
            is_agent_paused,
        } = enter;
        let current = self
            .parts
            .repos
            .of(Some(&project.id))?
            .tasks()
            .get_by_id(&task.id)?;
        let entered = current.unwrap_or_else(|| task.clone());
        let (mover, project_id) = (self.parts.clone(), project.id.clone());
        let deliver_to_agent: Call<MessageDelivery, Option<String>> = Rc::new(move |delivery| {
            let sent = mover.send_entered(&project_id, &task, delivery);
            Box::pin(async move { sent })
        });
        let project_id = project.id.clone();
        let running = self.parts.groups.run(ColumnGroup {
            project,
            task: entered.clone(),
            lane: to_lane.clone(),
            trigger: AutomationTrigger::Enter,
            from_column: from_lane,
            to_column: Some(to_lane),
            signal: self.controller.signal().clone(),
            agent_ending_reason: None,
            already_delivered: delivered.into_iter().collect(),
            agent_paused: is_agent_paused,
            deliver_to_agent,
            show_notification: self.parts.shows_notification(),
            on_progress: self.parts.progress.callback(&entered.id),
        });
        let summary = running.await?;
        report_automation_failures(
            &self.parts.failures,
            self.parts.failure_window.as_deref(),
            &*self.parts.repos.open,
            &summary,
            &entered,
            Some(&project_id),
            AutomationTrigger::Enter,
        );
        Ok(())
    }
}
