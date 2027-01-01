//! `automation-run-again.ts`: runs one automation of a column again, because the user asked for it.

use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_automations::app::AutomationNotices;
use kangentic_automations::runner::row_guards::needs_agent_reply;
use kangentic_automations::turn_end::turn_app::AgentMessage;
use kangentic_automations::turn_end::{AGENT_REPLY_TIMEOUT_MS, MoveFromRow, TurnOfSession};
use kangentic_automations::{
    AbortController, AbortSignal, AutomationRunSummary, Call, MessageDelivery, MoveRequest,
    show_automation_notification,
};
use kangentic_shared_content::automations::manifest::{automation_moves_task, is_exit_agent_row};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AutoCommandMode, AutomationRunAgainResult, AutomationTrigger, ColumnAutomation, Is, Swimlane,
    Task,
};
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;

use crate::agents::agent_spawn::{FinalReplies, ProjectEngines, ProjectVerifiers, RowOptions};
use crate::app::{Failure, HANDLER_STEP, Reports, TaskLocks};
use crate::messages::auto_command_outcome::{AutoCommandOutcomes, MessagedTask};
use crate::messages::owed_message_delivery::BackgroundMessages;

const RUN_AGAIN_BUDGET: Duration = Duration::from_mins(5);
const TASK_IS_GONE: &str = "That task no longer exists.";

#[derive(Clone)]
pub struct AutomationsAgain {
    pub engines: ProjectEngines,
    pub verifiers: ProjectVerifiers,
    pub locks: Rc<dyn TaskLocks>,
    pub replies: Rc<dyn FinalReplies>,
    pub messages: Rc<dyn BackgroundMessages>,
    pub outcomes: AutoCommandOutcomes,
    pub notices: Rc<dyn AutomationNotices>,
    pub progress: Rc<SpawnProgress>,
    pub reports: Rc<dyn Reports>,
    /// `moveTaskFromRow`: [`MovesFromRows::move_task`](kangentic_automations::turn_end::MovesFromRows::move_task).
    pub move_task: Call<MoveFromRow, String>,
}

/// What the task's agent said last, and in which session.
struct LatestReply {
    session_id: String,
    text: Option<String>,
}

/// The row to run again.
#[derive(Clone, Copy)]
struct Row<'a> {
    project_id: &'a str,
    column: &'a Swimlane,
    automation: &'a ColumnAutomation,
}

fn failed(error: impl Into<String>) -> AutomationRunAgainResult {
    AutomationRunAgainResult::Failed {
        ok: Is,
        error: error.into(),
    }
}

impl Row<'_> {
    fn moves_task(self) -> bool {
        self.automation
            .r#type
            .known()
            .is_some_and(automation_moves_task)
    }

    fn is_at_turn_end(self) -> bool {
        self.automation.trigger == AutomationTrigger::TurnEnd
    }
}

impl AutomationsAgain {
    /// `runAutomationAgain`
    ///
    /// # Errors
    /// When the project's board cannot be read. Everything else is in the answer.
    pub async fn run(
        &self,
        project_id: &str,
        task_id: &str,
        automation_id: &str,
    ) -> Result<AutomationRunAgainResult, Failure> {
        let (automation, column, session_id) = {
            let repos = self.engines.repos.of(Some(project_id))?;
            let mut rows = repos.automations().list_all()?.into_iter();
            let Some(automation) = rows.find(|row| row.id == automation_id) else {
                return Ok(failed(
                    "That automation no longer exists. It was probably deleted or renamed in the Column Manager.",
                ));
            };
            let Some(column) = repos.swimlanes().get_by_id(&automation.swimlane_id)? else {
                let column = js::first_units(&automation.swimlane_id, 8);
                return Ok(failed(format!(
                    "The column \"{column}\" this automation belongs to no longer exists."
                )));
            };
            let task = repos.tasks().get_by_id(task_id)?;
            (automation, column, task.and_then(|task| task.session_id))
        };
        let row = Row {
            project_id,
            column: &column,
            automation: &automation,
        };
        let is_exit_row = |kind| is_exit_agent_row(automation.trigger.known(), kind);
        if automation.r#type.known().is_some_and(is_exit_row) {
            let name = &column.name;
            return Ok(failed(format!(
                "An On task exit message is for the agent the task left {name} with, so it is not sent again. Move \
                 the task back to {name} and out again to send it."
            )));
        }
        // A reply can take a while to read, so the task is not locked meanwhile.
        let reply = if row.is_at_turn_end() && needs_agent_reply(&automation) {
            self.latest_reply(project_id, session_id).await
        } else {
            None
        };
        let lock = self.locks.lock(task_id).await;
        let task = self
            .engines
            .repos
            .kept(project_id)?
            .tasks()
            .get_by_id(task_id)?;
        let Some(task) = task else {
            return Ok(failed(TASK_IS_GONE));
        };
        if row.moves_task() {
            // The move takes the lock itself.
            drop(lock);
            if task.swimlane_id != column.id {
                return Ok(failed(format!(
                    "The task is no longer in {}, so this row cannot move it. Drag the card instead.",
                    column.name
                )));
            }
            return self.run_row(row, task, reply).await;
        }
        let answer = self.run_row(row, task, reply).await;
        drop(lock);
        answer
    }

    /// `readLatestReply`
    async fn latest_reply(
        &self,
        project_id: &str,
        session_id: Option<String>,
    ) -> Option<LatestReply> {
        let session_id = session_id.filter(|id| !id.is_empty())?;
        let turn = TurnOfSession {
            project_id: project_id.to_owned(),
            session_id: session_id.clone(),
            agent_session_id: None,
            transcript_anchor: None,
        };
        let text = self.replies.read(turn, AGENT_REPLY_TIMEOUT_MS).await;
        Some(LatestReply { session_id, text })
    }

    /// `runRowAgain`
    async fn run_row(
        &self,
        row: Row<'_>,
        task: Task,
        reply: Option<LatestReply>,
    ) -> Result<AutomationRunAgainResult, Failure> {
        // A reply of another session than the task has now is as good as unreadable.
        let of_this_session =
            |reply: &LatestReply| Some(&reply.session_id) == task.session_id.as_ref();
        let agent_reply = row
            .is_at_turn_end()
            .then(|| reply.filter(of_this_session).and_then(|reply| reply.text));
        let project = self.engines.repos.projects.get(row.project_id)?;
        let project_path = project.map(|project| project.path);
        let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
            return Ok(failed("That project is not open."));
        };
        let budget = AbortController::new();
        let timers = &self.engines.starts.timers;
        let ran_out = budget.clone();
        let timer = timers.after(RUN_AGAIN_BUDGET, move || {
            ran_out.abort_with("The operation was aborted due to timeout");
        });
        let ran = self
            .execute(
                row,
                &task,
                &project_path,
                agent_reply,
                budget.signal().clone(),
            )
            .await;
        timers.clear(timer);
        let answer = match ran {
            Ok(summary) => match summary.outcomes.into_iter().next() {
                Some(outcome) => AutomationRunAgainResult::Ok {
                    ok: Is,
                    run_id: outcome.run_id,
                    automation_name: outcome.name,
                    column_name: outcome.column_name,
                    status: outcome.status.into(),
                    detail: Some(outcome.detail),
                },
                None => failed(
                    "The automation did not run. It may be switched off, or its column may no longer be able to run it.",
                ),
            },
            Err(error) => {
                let tags = [("area", "task_crud"), ("step", "automation_run_again")];
                self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
                failed(format!("The automation could not be run: {error}"))
            }
        };
        self.progress.clear(&task.id);
        Ok(answer)
    }

    async fn execute(
        &self,
        row: Row<'_>,
        task: &Task,
        project_path: &str,
        agent_reply: Option<Option<String>>,
        signal: AbortSignal,
    ) -> Result<AutomationRunSummary, Failure> {
        let notices = self.notices.clone();
        #[expect(clippy::cast_precision_loss, reason = "five minutes")]
        let budget_ms = RUN_AGAIN_BUDGET.as_millis() as f64;
        let options = RowOptions {
            group_budget_ms: Some(budget_ms),
            on_progress: Some(self.progress.callback(&task.id)),
            move_task: row
                .moves_task()
                .then(|| self.mover(row, task, project_path)),
            ..RowOptions::new(
                signal,
                self.deliverer(row.project_id, task),
                Rc::new(move |input| show_automation_notification(&*notices, &input)),
            )
        };
        let Some(trigger) = row.automation.trigger.known() else {
            // The original would run a row of a later version's trigger. No such row can be read here.
            return Ok(AutomationRunSummary::default());
        };
        let engine = self.engines.of(row.project_id, Some(project_path));
        let ran = engine.automations.run_one(
            task,
            row.column,
            row.automation.clone(),
            trigger,
            agent_reply,
            options,
        );
        Ok(ran.await?)
    }

    /// Sends a row's message to the agent that the task has now. Without one it goes nowhere.
    fn deliverer(&self, project_id: &str, task: &Task) -> Call<MessageDelivery, Option<String>> {
        let (this, project_id, task) = (self.clone(), project_id.to_owned(), Rc::new(task.clone()));
        Rc::new(move |delivery| {
            let (this, project_id, task) = (this.clone(), project_id.clone(), task.clone());
            let deliver = async move { this.deliver(&project_id, &task, delivery).map(|()| None) };
            Box::pin(deliver) as LocalBoxFuture<'static, _>
        })
    }

    fn deliver(
        &self,
        project_id: &str,
        task: &Rc<Task>,
        delivery: MessageDelivery,
    ) -> Result<(), Failure> {
        let Some(session_id) = task.session_id.clone().filter(|id| !id.is_empty()) else {
            return Ok(());
        };
        let message = AgentMessage {
            task_id: task.id.clone(),
            session_id,
            message: delivery.message,
            mode: delivery.mode.known().unwrap_or(AutoCommandMode::Immediate),
            verifier: self
                .verifiers
                .resolve(project_id, task.agent.as_deref(), &task.id)?,
            freshly_spawned: false,
        };
        let (outcomes, project_id, task) =
            (self.outcomes.clone(), project_id.to_owned(), task.clone());
        let on_outcome = move |report| {
            let task = MessagedTask {
                project_id: Some(&project_id),
                id: &task.id,
                title: &task.title,
            };
            outcomes.report(task, &report)
        };
        self.messages.send(message, Rc::new(on_outcome));
        Ok(())
    }

    fn mover(&self, row: Row<'_>, task: &Task, project_path: &str) -> Call<MoveRequest, String> {
        let move_task = self.move_task.clone();
        let (project_id, project_path) = (row.project_id.to_owned(), project_path.to_owned());
        let (task, from_column) = (task.clone(), row.column.clone());
        Rc::new(move |request| {
            move_task(MoveFromRow {
                project_id: project_id.clone(),
                project_path: Some(project_path.clone()),
                task: task.clone(),
                from_column: from_column.clone(),
                request,
                from_turn_end_group: false,
            })
        })
    }
}

impl fmt::Debug for AutomationsAgain {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AutomationsAgain")
            .finish_non_exhaustive()
    }
}
