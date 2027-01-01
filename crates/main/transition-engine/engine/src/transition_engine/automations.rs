//! Runs a column's automations: which of its rows run, and what they are told of the task and its move.
//!
//! How a row runs is the app's [`AutomationRunner`].

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_launch::prompt::{TemplateMove, TemplateVars, interpolate_task_template};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_db_repositories::{
    AutomationRepository, AutomationRunRepository, FailureLog, RepositoryError, RunAutomation,
    StartRunInput, TaskRepository,
};
use kangentic_remote_hosts::files::host_script::HostScriptRunner;
use kangentic_shared_content::automations::manifest::{
    automation_needs_agent, can_task_run_automations,
};
use kangentic_shared_types::{
    AutomationRunStatus, AutomationTrigger, ColumnAutomation, OrUnknown, PRMergeReadiness, PRState,
    Swimlane, Task,
};
use serde::Serialize;

use super::AgentStarts;
use crate::spawn::agent_cwd::{agent_cwd_for, automation_task_view};

/// What a check of conditions reads of the task.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionTask {
    pub title: String,
    pub description: String,
    pub labels: Vec<String>,
    pub pr_url: Option<String>,
    pub pr_state: Option<OrUnknown<PRState>>,
    pub pr_merge_readiness: Option<OrUnknown<PRMergeReadiness>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionMove {
    pub from_column: Option<String>,
    pub to_column: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionRow {
    pub automation_id: String,
    pub name: String,
    /// Its variables are filled in.
    pub condition: String,
}

/// `ConditionPromptInput`: the conditions of some rows, and what they are judged on.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionInput {
    pub task: ConditionTask,
    pub column: String,
    pub trigger: AutomationTrigger,
    /// `None` at the end of a turn, when nothing moves.
    pub r#move: Option<ConditionMove>,
    pub agent_reply: Option<String>,
    pub rows: Vec<ConditionRow>,
}

/// `ConditionCheckCall`: whose check it is, for its record. Its job is always `condition_check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionCall {
    pub project_id: String,
    pub task_id: String,
    pub swimlane_id: String,
}

/// `ConditionCheckGapCause`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionGapCause {
    /// The user has to set something up.
    Unavailable,
    /// A later try may work.
    Failed,
    /// The task moved on.
    Stopped,
}

/// Why a check gave no answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionGap {
    pub reason: String,
    pub cause: ConditionGapCause,
    /// The call that was made and did not answer.
    pub call_id: Option<String>,
}

/// What the rows of a group are told when a check gave no answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionsUnchecked {
    pub reason: String,
    pub call_id: Option<String>,
}

impl From<ConditionGap> for ConditionsUnchecked {
    fn from(gap: ConditionGap) -> Self {
        Self {
            reason: gap.reason,
            call_id: gap.call_id,
        }
    }
}

/// A row that did not run, because the task's automations are off. One that went out with the move was sent.
#[derive(Debug, Clone, PartialEq)]
pub struct HeldRow {
    pub run_id: String,
    pub automation: ColumnAutomation,
    pub column_name: String,
    pub status: AutomationRunStatus,
    pub detail: String,
}

/// Answers the conditions of the rows it is given, with one call.
pub type CheckConditions<R> = Rc<
    dyn Fn(
        Vec<ColumnAutomation>,
        <R as AutomationRunner>::Limits,
    ) -> LocalBoxFuture<
        'static,
        Result<<R as AutomationRunner>::Answers, ConditionsUnchecked>,
    >,
>;

/// The rows to run, and all they see.
pub struct AutomationGroup<R: AutomationRunner + ?Sized> {
    pub automations: Vec<ColumnAutomation>,
    /// As the rows see it, so with no worktree in Done.
    pub task: Rc<Task>,
    /// The column the rows are of.
    pub column: Swimlane,
    pub from_column: Option<Swimlane>,
    pub to_column: Option<Swimlane>,
    pub trigger: AutomationTrigger,
    pub cwd: String,
    /// `None` for a project on this computer.
    pub run_on_host: Option<HostScriptRunner>,
    pub project_id: String,
    pub project_path: Option<String>,
    pub project_name: Option<String>,
    pub template_vars: Rc<TemplateVars>,
    /// See [`GroupOptions::agent_reply`].
    pub agent_reply: Option<Option<String>>,
    pub already_delivered: HashMap<String, String>,
    pub condition_answers: Option<R::Answers>,
    /// `None` when the caller has asked them already.
    pub check_conditions: Option<CheckConditions<R>>,
    pub options: R::Options,
}

/// The app's automations (`runAutomations`), and what checks their conditions.
pub trait AutomationRunner: 'static {
    /// What a caller tells the rows that is none of the engine's business, such as how a message is delivered.
    type Options;
    /// `ConditionCheckLimits`
    type Limits: 'static;
    /// What a check answered, by row.
    type Answers: 'static;
    /// `AutomationRunSummary`
    type Summary;

    /// `SENT_WITH_THE_MOVE`: what the run of a row says when the move itself sent its message.
    const SENT_WITH_THE_MOVE: &'static str;

    fn run(
        &self,
        group: AutomationGroup<Self>,
    ) -> LocalBoxFuture<'_, Result<Self::Summary, Caught>>;

    /// A summary of rows that did not run. With none it is the empty one.
    fn held(&self, rows: Vec<HeldRow>) -> Self::Summary;

    /// `applyParkedRevision`: how the message of a run ended, when that was known before the run was written.
    fn apply_parked_revision(&self, run_id: &str);

    /// `checkConditions`: asks the Automation agent.
    fn check_conditions(
        &self,
        input: ConditionInput,
        limits: Self::Limits,
        call: ConditionCall,
    ) -> LocalBoxFuture<'static, Result<Self::Answers, ConditionGap>>;
}

/// The two columns of a move.
#[derive(Debug, Clone, Copy, Default)]
pub struct GroupColumns<'a> {
    pub from: Option<&'a Swimlane>,
    pub to: Option<&'a Swimlane>,
}

/// `AutomationGroupOptions`, of which the engine reads all but `rest`.
pub struct GroupOptions<'a, R: AutomationRunner> {
    /// Runs only these rows of the column.
    pub only_ids: Option<&'a HashSet<String>>,
    /// Runs only the rows that need the agent.
    pub only_rows_needing_agent: bool,
    pub columns: GroupColumns<'a>,
    /// What the agent said last. `Some(None)` could not be read, and `None` is for a move, which has no such text.
    pub agent_reply: Option<Option<String>>,
    /// The runs of the rows that went out with the move, by row.
    pub already_delivered: HashMap<String, String>,
    /// The answers of a caller that checked the conditions itself. Then nothing more is asked, even if some are
    /// missing.
    pub condition_answers: Option<R::Answers>,
    pub rest: R::Options,
}

impl<R: AutomationRunner> GroupOptions<'_, R> {
    /// For a whole group that runs with nothing known of it.
    pub fn new(rest: R::Options) -> Self {
        Self {
            only_ids: None,
            only_rows_needing_agent: false,
            columns: GroupColumns::default(),
            agent_reply: None,
            already_delivered: HashMap::new(),
            condition_answers: None,
            rest,
        }
    }
}

/// Why a group did not run.
#[derive(Debug, thiserror::Error)]
pub enum GroupError {
    #[error(transparent)]
    Rows(#[from] RepositoryError),
    #[error(transparent)]
    Failed(#[from] Caught),
}

/// Runs the automations of a project's columns.
pub struct ColumnAutomations<R> {
    starts: AgentStarts,
    runner: Rc<R>,
    log: Rc<dyn FailureLog>,
}

fn needs_agent(row: &ColumnAutomation) -> bool {
    // A type of a later version needs none.
    matches!(&row.r#type, OrUnknown::Known(kind) if automation_needs_agent(*kind))
}

impl<R: AutomationRunner> ColumnAutomations<R> {
    pub fn new(starts: AgentStarts, runner: Rc<R>, log: Rc<dyn FailureLog>) -> Self {
        Self {
            starts,
            runner,
            log,
        }
    }

    /// `executeTransition`: runs what the column does on this trigger.
    ///
    /// # Errors
    /// When the rows cannot be read, a run cannot be written, or the move is called off.
    pub async fn run(
        &self,
        task: &Task,
        column: &Swimlane,
        trigger: AutomationTrigger,
        options: GroupOptions<'_, R>,
    ) -> Result<R::Summary, GroupError> {
        let mut automations = self.rows_for(&column.id, trigger)?;
        automations.retain(|row| {
            options.only_ids.is_none_or(|ids| ids.contains(&row.id))
                && (!options.only_rows_needing_agent || needs_agent(row))
        });
        if automations.is_empty() {
            return Ok(self.runner.held(Vec::new()));
        }
        // Read now, because the user can have switched them off since the caller read the task.
        let stored = self.starts.parts.rows.read(|connection, stamps| {
            TaskRepository::new(connection, stamps).get_by_id(&task.id)
        })?;
        let is_off = stored.as_ref().unwrap_or(task).automations_disabled;
        if let Err(reason) = can_task_run_automations(is_off) {
            let held = self.hold(
                automations,
                task,
                column,
                &reason.english(),
                &options.already_delivered,
            )?;
            return Ok(self.runner.held(held));
        }
        self.run_group(automations, task, column, trigger, options)
            .await
    }

    /// `executeSingleAutomation`: runs one row again, for the task as it is now. No move is under way, so none is
    /// named.
    ///
    /// # Errors
    /// See [`run`](Self::run).
    pub async fn run_one(
        &self,
        task: &Task,
        column: &Swimlane,
        automation: ColumnAutomation,
        trigger: AutomationTrigger,
        agent_reply: Option<Option<String>>,
        options: R::Options,
    ) -> Result<R::Summary, GroupError> {
        let options = GroupOptions {
            agent_reply,
            ..GroupOptions::new(options)
        };
        self.run_group(vec![automation], task, column, trigger, options)
            .await
    }

    /// `agentStartsFirstOnEnter`: whether nothing runs in the column before the agent does.
    ///
    /// # Errors
    /// When the rows cannot be read.
    pub fn agent_starts_first_on_enter(&self, swimlane_id: &str) -> Result<bool, RepositoryError> {
        let rows = self.rows_for(swimlane_id, AutomationTrigger::Enter)?;
        Ok(rows.first().is_none_or(needs_agent))
    }

    /// `resolveGroupTemplateVars`: what the variables of the column's rows stand for.
    ///
    /// # Errors
    /// When the task's attachments cannot be read.
    pub fn template_vars(
        &self,
        task: &Task,
        column: &Swimlane,
        trigger: AutomationTrigger,
        columns: GroupColumns<'_>,
        agent_reply: Option<&str>,
    ) -> Result<TemplateVars, RepositoryError> {
        let task_move = TemplateMove {
            column: column.name.clone(),
            from_column: columns.from.map(|column| column.name.clone()),
            to_column: columns.to.map(|column| column.name.clone()),
            trigger,
        };
        self.starts
            .template_vars(task, Some(&task_move), agent_reply)
    }

    /// `conditionCheckCall`
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn condition_call(
        &self,
        task: &Task,
        column: &Swimlane,
    ) -> Result<ConditionCall, RepositoryError> {
        Ok(ConditionCall {
            project_id: (self.starts.parts.config)()?.project_id,
            task_id: task.id.clone(),
            swimlane_id: column.id.clone(),
        })
    }

    /// `checkRowConditions`: answers the conditions of some rows outside a group.
    ///
    /// # Errors
    /// When the task's attachments cannot be read. The answer itself says why nothing was checked.
    pub async fn check_rows(
        &self,
        task: &Task,
        column: &Swimlane,
        trigger: AutomationTrigger,
        rows: &[ColumnAutomation],
        columns: GroupColumns<'_>,
        limits: R::Limits,
    ) -> Result<Result<R::Answers, ConditionsUnchecked>, RepositoryError> {
        let view = automation_task_view(task, column.role.as_ref(), trigger);
        let vars = self.template_vars(&view, column, trigger, columns, None)?;
        let input = condition_input(&view, column, trigger, rows, &vars, columns, None);
        let call = self.condition_call(task, column)?;
        let answered = self.runner.check_conditions(input, limits, call).await;
        Ok(answered.map_err(ConditionsUnchecked::from))
    }

    /// The rows that are switched on, in their order.
    fn rows_for(
        &self,
        swimlane_id: &str,
        trigger: AutomationTrigger,
    ) -> Result<Vec<ColumnAutomation>, RepositoryError> {
        self.starts.parts.rows.read(|connection, stamps| {
            AutomationRepository::new(connection, stamps, &*self.log)
                .get_for_trigger(swimlane_id, trigger)
        })
    }

    /// `recordTaskHeld`: writes why each row did not run.
    fn hold(
        &self,
        automations: Vec<ColumnAutomation>,
        task: &Task,
        column: &Swimlane,
        reason: &str,
        already_delivered: &HashMap<String, String>,
    ) -> Result<Vec<HeldRow>, RepositoryError> {
        let parts = &self.starts.parts;
        let hold = |automation: ColumnAutomation| {
            let delivered = already_delivered.get(&automation.id);
            let run_id = delivered.cloned().unwrap_or_else(|| parts.stamps.new_id());
            let (status, detail) = match delivered {
                Some(_) => (AutomationRunStatus::Succeeded, R::SENT_WITH_THE_MOVE),
                None => (AutomationRunStatus::Skipped, reason),
            };
            let run = StartRunInput {
                id: &run_id,
                automation: RunAutomation::from(&automation),
                task_id: &task.id,
                condition: None,
                final_line: None,
                background_call_id: None,
            };
            parts.rows.read(|connection, stamps| {
                let runs = AutomationRunRepository::new(connection, stamps);
                match delivered {
                    Some(_) => runs.record_delivered_by_caller(&run, detail),
                    None => runs.record_skipped(&run, detail),
                }
            })?;
            if delivered.is_some() {
                self.runner.apply_parked_revision(&run_id);
            }
            Ok(HeldRow {
                run_id,
                automation,
                column_name: column.name.clone(),
                status,
                detail: detail.to_owned(),
            })
        };
        automations.into_iter().map(hold).collect()
    }

    /// `runAutomationGroup`
    async fn run_group(
        &self,
        automations: Vec<ColumnAutomation>,
        task: &Task,
        column: &Swimlane,
        trigger: AutomationTrigger,
        options: GroupOptions<'_, R>,
    ) -> Result<R::Summary, GroupError> {
        let parts = &self.starts.parts;
        let config = (parts.config)()?;
        let columns = options.columns;
        let agent_reply = options.agent_reply.clone().flatten();
        let view = Rc::new(automation_task_view(task, column.role.as_ref(), trigger).into_owned());
        let vars =
            Rc::new(self.template_vars(&view, column, trigger, columns, agent_reply.as_deref())?);
        let project_path = config.project_path.as_deref();
        let cwd = agent_cwd_for(
            view.worktree_path.as_deref(),
            project_path,
            &*parts.app_folder,
        );
        let is_unchecked = options.condition_answers.is_none();
        let call = is_unchecked
            .then(|| self.condition_call(task, column))
            .transpose()?;
        let check_conditions = call.map(|call| {
            let (view, vars, column) = (Rc::clone(&view), Rc::clone(&vars), column.clone());
            let (from, to) = (columns.from.cloned(), columns.to.cloned());
            let runner = Rc::clone(&self.runner);
            let check = move |rows: Vec<ColumnAutomation>, limits: R::Limits| {
                let columns = GroupColumns {
                    from: from.as_ref(),
                    to: to.as_ref(),
                };
                let reply = agent_reply.as_deref();
                let input = condition_input(&view, &column, trigger, &rows, &vars, columns, reply);
                let answered = runner.check_conditions(input, limits, call.clone());
                Box::pin(async move { answered.await.map_err(ConditionsUnchecked::from) })
                    as LocalBoxFuture<_>
            };
            Rc::new(check) as CheckConditions<R>
        });
        let group = AutomationGroup {
            automations,
            run_on_host: parts.hosts.script_runner(project_path, &cwd)?,
            task: view,
            column: column.clone(),
            from_column: columns.from.cloned(),
            to_column: columns.to.cloned(),
            trigger,
            cwd,
            project_id: config.project_id,
            project_path: config.project_path,
            project_name: config.project_name,
            template_vars: vars,
            agent_reply: options.agent_reply,
            already_delivered: options.already_delivered,
            condition_answers: options.condition_answers,
            check_conditions,
            options: options.rest,
        };
        Ok(self.runner.run(group).await?)
    }
}

/// `conditionCheckInput`
#[must_use]
pub fn condition_input(
    task: &Task,
    column: &Swimlane,
    trigger: AutomationTrigger,
    rows: &[ColumnAutomation],
    template_vars: &TemplateVars,
    columns: GroupColumns<'_>,
    agent_reply: Option<&str>,
) -> ConditionInput {
    let row = |row: &ColumnAutomation| ConditionRow {
        automation_id: row.id.clone(),
        name: row.name.clone(),
        condition: interpolate_task_template(
            row.condition.as_deref().unwrap_or_default(),
            template_vars,
        ),
    };
    ConditionInput {
        task: ConditionTask {
            title: task.title.clone(),
            description: task.description.clone(),
            labels: task.labels.clone(),
            pr_url: task.pr_url.clone(),
            pr_state: task.pr_state.clone(),
            pr_merge_readiness: task.pr_merge_readiness.clone(),
        },
        column: column.name.clone(),
        trigger,
        r#move: (trigger != AutomationTrigger::TurnEnd).then(|| ConditionMove {
            from_column: columns.from.map(|column| column.name.clone()),
            to_column: columns.to.map(|column| column.name.clone()),
        }),
        agent_reply: agent_reply.map(str::to_owned),
        rows: rows.iter().map(row).collect(),
    }
}
