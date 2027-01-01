//! `createTransitionEngine`: the starts of a project's agents, and the automations of its columns. The rows run in
//! `kangentic-automations`, and [`RowRunner`] is what brings the two crates together.

use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::agent::cli::cli_target::CliTargets;
use kangentic_agent_common::node_path::WorkingDirectory;
use kangentic_agent_launch::launch::ShimLauncher;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations as rows;
use kangentic_automations::turn_end::turn_app::InjectionVerifiers;
use kangentic_automations::turn_end::{ColumnEngine, EngineCheck, EngineRun, EngineSubject};
use kangentic_automations::{
    AbortSignal, AutomationContext, AutomationRunOutcome, AutomationRunSummary, Call,
    ConditionAnswer, ConditionCheckCall, ConditionCheckGapCause, ConditionCheckJob,
    ConditionCheckLimits, ConditionCheckOutcome, ConditionChecks, ConditionPromptInput,
    ConditionPromptRow, JoinedCondition, MessageDelivery, MoveRequest, OnProgress, RunAutomations,
    StartAgent,
};
use kangentic_db_repositories::RepositoryError;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_shared_content::artifacts::design_guide_changes::design_guide_in_effect;
use kangentic_shared_content::automations::final_line_match::UserMessageRead;
use kangentic_shared_domain::browser::resolve_browser_automation_config;
use kangentic_shared_types::{
    AutomationConfig, AutomationTrigger, DEFAULT_AGENT, NotificationInput,
};
use kangentic_transition_engine::messages::injection_plan::build_command_injection_verifier;
use kangentic_transition_engine::resume::resume_prompt_delivery::IsSlashCommand;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_transition_engine::transition_engine::{
    AgentStarts, AutomationGroup, AutomationRunner, ColumnAutomations, ConditionCall, ConditionGap,
    ConditionGapCause, ConditionInput, ConditionsUnchecked, GroupColumns, GroupOptions, HeldRow,
    LaunchAgent, StartAccounts, StartApp, StartHosts, StartParts, StartSessions,
    TransitionEngineConfig, condition_input,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::Settings;

use crate::agents::spawn_failure::is_abort;
use crate::app::{Agents, Failure, ToolServer};
use crate::automations::automation_agent_deps::automation_agent_config;
use crate::projects::project_repos::ProjectRepos;

/// `boardConfigManager`, for the project that is open.
pub trait OpenBoard {
    /// `getDefaultBaseBranch()`
    fn default_base_branch(&self) -> Option<String>;
}

/// What the starts of a project's agents ask of the app.
pub trait StartApps {
    fn of(&self, project_id: &str) -> Rc<dyn StartApp>;
}

/// What the start of an agent works with, whatever its project is.
#[derive(Clone)]
pub struct StartServices {
    pub timers: Rc<Timers>,
    pub agents: Rc<dyn Agents>,
    pub sessions: Rc<dyn StartSessions>,
    pub accounts: Rc<dyn StartAccounts>,
    pub hosts: Rc<dyn StartHosts>,
    pub apps: Rc<dyn StartApps>,
    pub holds: Rc<CommandHolds>,
    pub is_slash_command: Rc<IsSlashCommand>,
    pub shims: Arc<ShimLauncher>,
    pub cli_targets: Arc<CliTargets>,
    pub disk: SessionDisk,
    pub app_folder: Rc<dyn WorkingDirectory>,
}

/// Makes the engine of a project.
#[derive(Clone)]
pub struct ProjectEngines {
    pub repos: ProjectRepos,
    pub settings: Rc<dyn Settings>,
    pub board: Rc<dyn OpenBoard>,
    pub tools: Rc<dyn ToolServer>,
    pub starts: StartServices,
    pub runner: rows::AutomationRunner,
    /// One for the whole app, because it counts the questions that are asked at once.
    pub checks: ConditionChecks,
}

/// The `TransitionEngine` of one project.
#[derive(Clone)]
pub struct ProjectEngine {
    pub starts: AgentStarts,
    pub automations: Rc<ColumnAutomations<RowRunner>>,
}

impl ProjectEngines {
    /// `createTransitionEngine`
    #[must_use]
    pub fn of(&self, project_id: &str, project_path: Option<&str>) -> ProjectEngine {
        let services = &self.starts;
        let agents = services.agents.clone();
        let starts = AgentStarts::new(StartParts {
            config: self.config_of(project_id, project_path),
            rows: self.repos.rows(project_id),
            stamps: self.repos.stamps.clone(),
            timers: services.timers.clone(),
            agents: Rc::new(move |name| agents.get(name).map(|agent| agent as Rc<dyn LaunchAgent>)),
            sessions: services.sessions.clone(),
            accounts: services.accounts.clone(),
            hosts: services.hosts.clone(),
            app: services.apps.of(project_id),
            holds: services.holds.clone(),
            is_slash_command: services.is_slash_command.clone(),
            shims: services.shims.clone(),
            cli_targets: services.cli_targets.clone(),
            disk: services.disk.clone(),
            app_folder: services.app_folder.clone(),
        });
        let runner = RowRunner {
            runner: self.runner.clone(),
            checks: self.checks.clone(),
            settings: self.settings.clone(),
            sessions: services.sessions.clone(),
            repos: self.repos.clone(),
            project_id: project_id.to_owned(),
            project_path: project_path.map(str::to_owned),
        };
        let log = self.repos.failure_log.clone();
        ProjectEngine {
            automations: Rc::new(ColumnAutomations::new(starts.clone(), Rc::new(runner), log)),
            starts,
        }
    }

    /// The project and its settings, read anew each time. The base branch is the one of the board that is open,
    /// whichever project this is, as in the original.
    fn config_of(
        &self,
        project_id: &str,
        project_path: Option<&str>,
    ) -> Rc<dyn Fn() -> Result<TransitionEngineConfig, RepositoryError>> {
        let services = self.clone();
        let (project_id, project_path) = (project_id.to_owned(), project_path.map(str::to_owned));
        Rc::new(move || {
            let config = automation_agent_config(&*services.settings, project_path.as_deref());
            let project = services.repos.projects.get(&project_id);
            let project = project.map_err(|error| match error {
                WorkflowError::Repository(error) => error,
                other => RepositoryError::Failed(other.to_string()),
            })?;
            let board_branch = services.board.default_base_branch();
            let artifacts = config.artifacts.as_ref();
            let guide_changes =
                artifacts.and_then(|artifacts| artifacts.design_guide_changes.as_deref());
            let connection = services.tools.connection(&project_id);
            let (url, token) = connection.map(|server| (server.url, server.token)).unzip();
            Ok(TransitionEngineConfig {
                permission_mode: config.agent.permission_mode.clone(),
                project_path: project_path.clone(),
                project_id: project_id.clone(),
                project_name: project.as_ref().map(|project| project.name.clone()),
                design_guide: design_guide_in_effect(guide_changes.unwrap_or_default()),
                default_base_branch: board_branch
                    .filter(|branch| !branch.is_empty())
                    .unwrap_or_else(|| config.git.default_base_branch.clone()),
                mcp_server_enabled: Some(config.mcp_server.enabled),
                browser_automation_enabled: Some(
                    resolve_browser_automation_config(config.browser_automation.as_ref()).enabled,
                ),
                mcp_server_url: url,
                mcp_server_token: token,
                default_agent: project
                    .map_or_else(|| DEFAULT_AGENT.to_owned(), |project| project.default_agent),
                cli_path_overrides: config.agent.cli_paths.clone(),
                execution_servers: config.agent.execution_servers.clone(),
                execution: config.agent.execution.clone(),
                launch_options: config.agent.launch_options.clone(),
            })
        })
    }

    fn engine_of(&self, subject: &EngineSubject) -> ProjectEngine {
        self.of(&subject.project_id, subject.project_path.as_deref())
    }
}

impl fmt::Debug for ProjectEngines {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectEngines")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ProjectEngine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectEngine")
            .finish_non_exhaustive()
    }
}

/// `resolveInjectionVerifier`: looks a message up in the conversation of a task's agent.
#[derive(Clone)]
pub struct ProjectVerifiers {
    pub repos: ProjectRepos,
    pub agents: Rc<dyn Agents>,
    pub timers: Rc<Timers>,
}

impl ProjectVerifiers {
    /// `None` for no agent, for one the app does not know, and for one whose messages cannot be found.
    ///
    /// # Errors
    /// When the session's row cannot be read.
    pub fn resolve(
        &self,
        project_id: &str,
        agent: Option<&str>,
        task_id: &str,
    ) -> Result<Option<CommandVerifier>, Failure> {
        let agent = agent.filter(|name| !name.is_empty());
        let Some(agent) = agent.and_then(|name| self.agents.get(name)) else {
            return Ok(None);
        };
        let rows = self.repos.rows(project_id);
        Ok(build_command_injection_verifier(
            &*agent,
            &rows,
            &self.timers,
            task_id,
            None,
        )?)
    }
}

impl InjectionVerifiers for ProjectVerifiers {
    fn for_agent(
        &self,
        project_id: &str,
        agent: Option<&str>,
        task_id: &str,
    ) -> Option<CommandVerifier> {
        // After a start of the app, this can be the first to open the project.
        let opened = self.repos.of(Some(project_id)).map(drop);
        let verifier = opened.and_then(|()| self.resolve(project_id, agent, task_id));
        verifier.unwrap_or_else(|error| {
            tracing::error!("[spawnAgent] A message's delivery cannot be looked up: {error}");
            None
        })
    }
}

impl fmt::Debug for ProjectVerifiers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectVerifiers")
            .finish_non_exhaustive()
    }
}

/// What a caller tells the rows of a group: the members of [`RunAutomations`] and [`AutomationContext`] that the
/// engine does not fill in.
pub struct RowOptions {
    pub signal: AbortSignal,
    pub start_agent: Option<StartAgent>,
    pub suppress_agent_messages: bool,
    pub agent_paused: bool,
    pub agent_ending_reason: Option<String>,
    pub group_budget_ms: Option<f64>,
    pub join_condition: Option<JoinedCondition>,
    pub condition_unavailable_reason: Option<String>,
    pub condition_unavailable_call_id: Option<String>,
    pub user_message: Option<UserMessageRead>,
    pub reports_user_messages: Option<bool>,
    pub hold_moves: Option<String>,
    pub release_held_moves: HashSet<String>,
    pub deliver_to_agent: Call<MessageDelivery, Option<String>>,
    pub show_notification: Rc<dyn Fn(NotificationInput) -> Result<(), Failure>>,
    pub legacy_spawn_agent: Option<Call<AutomationConfig, ()>>,
    pub move_task: Option<Call<MoveRequest, String>>,
    pub on_progress: Option<OnProgress>,
}

impl RowOptions {
    /// For rows that are told nothing but how to reach the agent and the user.
    #[must_use]
    pub fn new(
        signal: AbortSignal,
        deliver_to_agent: Call<MessageDelivery, Option<String>>,
        show_notification: Rc<dyn Fn(NotificationInput) -> Result<(), Failure>>,
    ) -> Self {
        Self {
            signal,
            deliver_to_agent,
            show_notification,
            start_agent: None,
            suppress_agent_messages: false,
            agent_paused: false,
            agent_ending_reason: None,
            group_budget_ms: None,
            join_condition: None,
            condition_unavailable_reason: None,
            condition_unavailable_call_id: None,
            user_message: None,
            reports_user_messages: None,
            hold_moves: None,
            release_held_moves: HashSet::new(),
            legacy_spawn_agent: None,
            move_task: None,
            on_progress: None,
        }
    }
}

impl fmt::Debug for RowOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("RowOptions").finish_non_exhaustive()
    }
}

/// Runs the rows of one project's columns.
pub struct RowRunner {
    runner: rows::AutomationRunner,
    checks: ConditionChecks,
    settings: Rc<dyn Settings>,
    sessions: Rc<dyn StartSessions>,
    repos: ProjectRepos,
    project_id: String,
    project_path: Option<String>,
}

pub(super) fn unchecked(gap: ConditionsUnchecked) -> rows::ConditionsUnchecked {
    rows::ConditionsUnchecked {
        reason: gap.reason,
        call_id: gap.call_id,
    }
}

/// An error as the engine passes it on. One of a move that was called off still says so.
fn caught(error: Failure) -> Caught {
    if is_abort(&*error) {
        return Caught::named("AbortError", &error.to_string());
    }
    match error.downcast::<Caught>() {
        Ok(caught) => *caught,
        Err(error) => kangentic_git_worktrees::error::caught(&*error),
    }
}

fn prompt_input(input: ConditionInput, extra: Vec<ConditionPromptRow>) -> ConditionPromptInput {
    let rows = input.rows.into_iter().map(|row| ConditionPromptRow {
        automation_id: row.automation_id,
        name: row.name,
        condition: row.condition,
    });
    ConditionPromptInput {
        task: rows::ConditionTask {
            title: input.task.title,
            description: input.task.description,
            labels: input.task.labels,
            pr_url: input.task.pr_url,
            pr_state: input.task.pr_state,
            pr_merge_readiness: input.task.pr_merge_readiness,
        },
        column: input.column,
        trigger: input.trigger,
        r#move: input.r#move.map(|columns| rows::ConditionMove {
            from_column: columns.from_column,
            to_column: columns.to_column,
        }),
        agent_reply: input.agent_reply,
        rows: rows.chain(extra).collect(),
    }
}

fn check_call(call: ConditionCall) -> ConditionCheckCall {
    ConditionCheckCall {
        project_id: Some(call.project_id),
        task_id: Some(call.task_id),
        swimlane_id: Some(call.swimlane_id),
        job: ConditionCheckJob::ConditionCheck,
    }
}

impl RowRunner {
    /// What each row of the group works with.
    fn context_of(&self, group: &mut AutomationGroup<Self>) -> AutomationContext {
        let sessions = self.sessions.clone();
        let options = &group.options;
        AutomationContext {
            task: group.task.clone(),
            column: Rc::new(group.column.clone()),
            from_column: group.from_column.take().map(Rc::new),
            to_column: group.to_column.take().map(Rc::new),
            trigger: group.trigger,
            cwd: std::mem::take(&mut group.cwd),
            project_id: std::mem::take(&mut group.project_id),
            project_path: group.project_path.take(),
            project_name: group.project_name.take(),
            template_vars: (*group.template_vars).clone(),
            run_on_host: group.run_on_host.take().map(|runner| {
                let run = move |script| {
                    let runner = runner.clone();
                    Box::pin(async move { Ok(runner.run(script).await?) })
                        as LocalBoxFuture<'static, _>
                };
                Rc::new(run) as Call<_, _>
            }),
            shell: Rc::new(move |()| {
                let sessions = sessions.clone();
                Box::pin(async move { Ok(sessions.shell().await?) })
            }),
            deliver_to_agent: options.deliver_to_agent.clone(),
            show_notification: options.show_notification.clone(),
            legacy_spawn_agent: options.legacy_spawn_agent.clone(),
            move_task: options.move_task.clone(),
            on_progress: options.on_progress.clone(),
        }
    }
}

impl AutomationRunner for RowRunner {
    type Options = RowOptions;
    type Limits = ConditionCheckLimits;
    type Answers = IndexMap<String, ConditionAnswer>;
    type Summary = AutomationRunSummary;

    const SENT_WITH_THE_MOVE: &'static str = rows::SENT_WITH_THE_MOVE;

    fn run(
        &self,
        mut group: AutomationGroup<Self>,
    ) -> LocalBoxFuture<'_, Result<AutomationRunSummary, Caught>> {
        let context = self.context_of(&mut group);
        let AutomationGroup {
            automations,
            agent_reply,
            already_delivered,
            condition_answers,
            check_conditions,
            options,
            ..
        } = group;
        let check_conditions = check_conditions.map(|check| {
            let check = move |rows, limits| {
                let answered = check(rows, limits);
                Box::pin(async move { Ok(answered.await.map_err(unchecked)) })
                    as LocalBoxFuture<'static, _>
            };
            Rc::new(check) as rows::CheckConditions
        });
        let run = RunAutomations {
            start_agent: options.start_agent,
            group_budget_ms: options.group_budget_ms,
            already_delivered,
            suppress_agent_messages: options.suppress_agent_messages,
            agent_paused: options.agent_paused,
            agent_ending_reason: options.agent_ending_reason,
            condition_answers: condition_answers.unwrap_or_default(),
            check_conditions,
            join_condition: options.join_condition,
            condition_unavailable_reason: options.condition_unavailable_reason,
            condition_unavailable_call_id: options.condition_unavailable_call_id,
            agent_reply,
            user_message: options.user_message,
            reports_user_messages: options.reports_user_messages,
            hold_moves: options.hold_moves,
            release_held_moves: options.release_held_moves,
            ..RunAutomations::new(automations, Rc::new(context), options.signal)
        };
        Box::pin(async move { self.runner.run(run).await.map_err(caught) })
    }

    fn held(&self, rows: Vec<HeldRow>) -> AutomationRunSummary {
        let outcomes = rows.into_iter().map(|row| AutomationRunOutcome {
            run_id: row.run_id,
            automation_id: row.automation.id,
            name: row.automation.name,
            r#type: row.automation.r#type,
            column_name: row.column_name,
            status: row.status,
            detail: row.detail,
        });
        AutomationRunSummary {
            outcomes: outcomes.collect(),
            ..AutomationRunSummary::default()
        }
    }

    fn apply_parked_revision(&self, run_id: &str) {
        match self.repos.kept(&self.project_id) {
            Ok(repos) => {
                let sent_runs = &self.runner.sent_runs;
                sent_runs.apply_parked(&repos.automation_runs(), run_id);
            }
            Err(error) => {
                tracing::error!("[automations] The run of a sent message cannot be read: {error}")
            }
        }
    }

    fn check_conditions(
        &self,
        input: ConditionInput,
        limits: ConditionCheckLimits,
        call: ConditionCall,
    ) -> LocalBoxFuture<'static, Result<Self::Answers, ConditionGap>> {
        let checks = self.checks.clone();
        let config = automation_agent_config(&*self.settings, self.project_path.as_deref());
        let (input, call) = (prompt_input(input, Vec::new()), check_call(call));
        Box::pin(async move {
            let checked = checks.check(config, input, limits, call).await;
            checked
                .map(|checked| checked.answers)
                .map_err(|gap| ConditionGap {
                    reason: gap.reason,
                    cause: match gap.cause {
                        ConditionCheckGapCause::Unavailable => ConditionGapCause::Unavailable,
                        ConditionCheckGapCause::Failed => ConditionGapCause::Failed,
                        ConditionCheckGapCause::Stopped => ConditionGapCause::Stopped,
                    },
                    call_id: gap.call_id,
                })
        })
    }
}

impl fmt::Debug for RowRunner {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RowRunner")
            .field("project_id", &self.project_id)
            .finish_non_exhaustive()
    }
}

impl ColumnEngine for ProjectEngines {
    fn check(
        &self,
        check: EngineCheck,
    ) -> LocalBoxFuture<'static, Result<ConditionCheckOutcome, Failure>> {
        let this = self.clone();
        Box::pin(async move {
            let EngineSubject {
                task,
                column,
                project_path,
                ..
            } = &check.subject;
            let automations = this.engine_of(&check.subject).automations;
            let trigger = AutomationTrigger::TurnEnd;
            let (columns, reply) = (GroupColumns::default(), check.agent_reply.as_deref());
            let vars = automations.template_vars(task, column, trigger, columns, reply)?;
            let input = condition_input(task, column, trigger, &check.rows, &vars, columns, reply);
            let limits = ConditionCheckLimits {
                signal: Some(check.signal),
                timeout_ms: None,
            };
            let call = check_call(automations.condition_call(task, column)?);
            let config = automation_agent_config(&*this.settings, project_path.as_deref());
            let input = prompt_input(input, check.extra);
            Ok(this.checks.check(config, input, limits, call).await)
        })
    }

    fn run(
        &self,
        run: EngineRun,
    ) -> LocalBoxFuture<'static, Result<AutomationRunSummary, Failure>> {
        let automations = self.engine_of(&run.subject).automations;
        let rest = RowOptions {
            user_message: run.user_message,
            reports_user_messages: run.reports_user_messages,
            condition_unavailable_reason: run.condition_unavailable_reason,
            condition_unavailable_call_id: run.condition_unavailable_call_id,
            hold_moves: run.hold_moves,
            release_held_moves: run.release_held_moves,
            move_task: Some(run.move_task),
            on_progress: Some(run.on_progress),
            ..RowOptions::new(run.signal, run.deliver_to_agent, run.show_notification)
        };
        let (subject, only_ids) = (run.subject, run.only_ids);
        let (agent_reply, condition_answers) = (run.agent_reply, run.condition_answers);
        Box::pin(async move {
            let options = GroupOptions {
                only_ids: Some(&only_ids),
                agent_reply: Some(agent_reply),
                condition_answers: Some(condition_answers),
                ..GroupOptions::new(rest)
            };
            let trigger = AutomationTrigger::TurnEnd;
            Ok(automations
                .run(&subject.task, &subject.column, trigger, options)
                .await?)
        })
    }
}

#[cfg(test)]
mod tests;
