//! `spawnAgent`: starts or resumes a task's agent in its column, and runs what the column does when a task enters.
//! What comes before the start is here. `run.rs` has the start itself, and `handoff.rs` the one after another agent.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_automations::app::AutomationNotices;
use kangentic_automations::held_messages::{HeldClaim, HeldMessages};
use kangentic_automations::turn_end::turn_app::{AgentSessions, PromptVariables};
use kangentic_automations::turn_end::{AgentMessages, RecapTurns, TurnEndPasses};
use kangentic_automations::{
    AbortListener, AbortSignal, AutomationFailureNotices, CheckConditions, FailureWindow,
    FirstMessageGate, FirstMessageGateInput, FirstMessageTask, create_first_message_gate,
    show_automation_notification,
};
use kangentic_diagnostics::logs::project_log::{ProjectLogTarget, with_project_log};
use kangentic_git_core::Git;
use kangentic_git_core::worktree::worktree_head::CommitsSince;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AutomationTrigger, LaunchStartPath, NotificationInput, Project, Swimlane, Task,
};
use kangentic_transition_engine::resume::held_pause::is_held_pause;
use kangentic_transition_engine::spawn::column_strategy::apply_profile_to_lane;
use kangentic_transition_engine::spawn::early_agent::EarlyAgentHandle;
use kangentic_transition_engine::spawn::spawn_preamble::{
    PreambleFacts, SpawnPreambleProjectDefaults, run_spawn_preamble,
};
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_transition_engine::transition_engine::{GroupColumns, GroupOptions};
use kangentic_workflows::agent::agent_app::Background;
use tokio_util::sync::CancellationToken;

use super::engine::{ProjectEngine, ProjectEngines, ProjectVerifiers, RowOptions, unchecked};
use super::lane::starts_agent;
use super::run::SpawnRun;
use super::{FinalReplies, StartServices};
use crate::agents::idle_pause_lift::{IDLE_PAUSE_LIFT, WorkflowHolds, is_liftable_idle_pause};
use crate::agents::spawn_failure::{LaunchReports, is_abort};
use crate::app::{Failure, HANDLER_STEP, Reports};
use crate::automations::automation_agent_deps::automation_agent_config;
use crate::automations::automation_failures::report_automation_failures;
use crate::messages::owed_message_delivery::{BackgroundMessages, OwedMessages};
use crate::projects::project_repos::Repos;
use crate::tasks::task_profile::{BoardProfileList, load_task_profile};
use crate::worktrees::task_git::notices::SpawnNotices;

/// `readCommitsSince`
pub trait CommitReads {
    /// `None` when they cannot be read.
    fn since(
        &self,
        folder: &str,
        from_sha: &str,
        limit: u32,
    ) -> LocalBoxFuture<'static, Option<CommitsSince>>;
}

impl CommitReads for Git {
    fn since(
        &self,
        folder: &str,
        from_sha: &str,
        limit: u32,
    ) -> LocalBoxFuture<'static, Option<CommitsSince>> {
        let (git, folder, from_sha) = (self.clone(), folder.to_owned(), from_sha.to_owned());
        Box::pin(async move {
            git.read_commits_since(&folder, &from_sha, limit.into())
                .await
        })
    }
}

/// What the starts of tasks' agents work with.
#[derive(Clone)]
pub struct AgentSpawns {
    pub engines: ProjectEngines,
    pub verifiers: ProjectVerifiers,
    pub variables: Rc<dyn PromptVariables>,
    pub profiles: Rc<dyn BoardProfileList>,
    pub workflows: Rc<dyn WorkflowHolds>,
    pub sessions: Rc<dyn AgentSessions>,
    pub held: Rc<HeldMessages>,
    /// Types an opening prompt, and pastes what goes out after a turn.
    pub typing: Rc<AgentMessages>,
    pub messages: Rc<dyn BackgroundMessages>,
    pub owed: OwedMessages,
    pub passes: Rc<TurnEndPasses>,
    pub recaps: Rc<RecapTurns>,
    pub replies: Rc<dyn FinalReplies>,
    pub commits: Rc<dyn CommitReads>,
    pub notices: Rc<dyn AutomationNotices>,
    pub failures: Rc<AutomationFailureNotices>,
    pub failure_window: Rc<dyn FailureWindow>,
    pub blocked: Rc<SpawnNotices>,
    pub launches: Rc<dyn LaunchReports>,
    pub usage: Arc<dyn UsageEvents>,
    pub progress: Rc<SpawnProgress>,
    pub background: Rc<dyn Background>,
    pub reports: Rc<dyn Reports>,
}

/// `settingsSourceLane`: the column whose settings the task leaves behind.
#[derive(Debug, Clone, Default)]
pub enum SettingsLane {
    /// It was not said, so it is the column the task goes to.
    #[default]
    Destination,
    /// There is none.
    Nowhere,
    Of(Box<Swimlane>),
}

/// `AgentSpawnOptions`
#[expect(clippy::struct_excessive_bools, reason = "each is a choice of its own")]
#[derive(Clone)]
pub struct SpawnRequest {
    pub task: Task,
    pub project_id: String,
    pub project_path: Option<String>,
    /// `None` is `'*'`: the task comes from no column.
    pub from_swimlane_id: Option<String>,
    pub to_lane: Swimlane,
    pub settings_lane: SettingsLane,
    /// The agent gets no first message of the column.
    pub skip_prompt_template: bool,
    pub signal: AbortSignal,
    pub start_path: Option<LaunchStartPath>,
    /// What a conversation that goes on is told, when nothing else opens it.
    pub continuation_prompt: Option<String>,
    pub suppress_auto_command: bool,
    /// The move brings a message of its own.
    pub move_carries_message: bool,
    /// The user asked for this start.
    pub explicit_start: bool,
    /// The task entered while it was paused, and its rows that need no agent have run.
    pub resumes_entry: bool,
    /// The owner moved the task, which ends a pause of the idle timeout.
    pub lifts_idle_pause: bool,
    pub early_agent: Option<Rc<EarlyAgentHandle>>,
    /// What the agent is told of a setup script that still runs.
    pub setup_still_running: Option<String>,
}

impl SpawnRequest {
    #[must_use]
    pub fn new(
        project_id: &str,
        project_path: Option<&str>,
        task: Task,
        to_lane: Swimlane,
    ) -> Self {
        Self {
            task,
            project_id: project_id.to_owned(),
            project_path: project_path.map(str::to_owned),
            from_swimlane_id: None,
            to_lane,
            settings_lane: SettingsLane::Destination,
            skip_prompt_template: false,
            signal: AbortSignal::default(),
            start_path: None,
            continuation_prompt: None,
            suppress_auto_command: false,
            move_carries_message: false,
            explicit_start: false,
            resumes_entry: false,
            lifts_idle_pause: false,
            early_agent: None,
            setup_still_running: None,
        }
    }

    pub(super) fn short_id(&self) -> &str {
        js::first_units(&self.task.id, 8)
    }

    fn source_lane(&self) -> Option<&Swimlane> {
        match &self.settings_lane {
            SettingsLane::Of(lane) => Some(lane),
            SettingsLane::Destination | SettingsLane::Nowhere => None,
        }
    }

    /// `throwIfAborted`
    pub(super) fn check_called_off(&self) -> Result<(), Failure> {
        if self.signal.is_aborted() {
            return Err(AbortError.into());
        }
        Ok(())
    }
}

impl fmt::Debug for SpawnRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SpawnRequest")
            .field("project_id", &self.project_id)
            .field("task_id", &self.task.id)
            .finish_non_exhaustive()
    }
}

/// The messages that were held for the task, and whether something else sees to them now.
#[derive(Default)]
pub(super) struct HeldState {
    pub(super) claim: RefCell<Option<Rc<HeldClaim>>>,
    pub(super) is_handed_off: Cell<bool>,
}

impl HeldState {
    pub(super) fn claim(&self) -> Option<Rc<HeldClaim>> {
        self.claim.borrow().clone()
    }
}

/// The signal of a start, as the parts that run on tokio take it.
pub(super) struct Stop {
    pub(super) token: CancellationToken,
    _listener: AbortListener,
}

impl Stop {
    pub(super) fn of(signal: &AbortSignal) -> Self {
        let token = CancellationToken::new();
        if signal.is_aborted() {
            token.cancel();
        }
        let stopped = token.clone();
        Self {
            token,
            _listener: signal.on_abort(move || stopped.cancel()),
        }
    }
}

pub(super) fn defaults_of(project: &Project) -> SpawnPreambleProjectDefaults {
    SpawnPreambleProjectDefaults {
        default_agent: Some(project.default_agent.clone()),
        default_model: project.default_model.clone(),
        default_effort: project.default_effort.clone(),
    }
}

impl AgentSpawns {
    pub(super) const fn services(&self) -> &StartServices {
        &self.engines.starts
    }

    pub(super) fn repos_of(&self, project_id: &str) -> Result<Repos<'_>, Failure> {
        self.engines.repos.of(Some(project_id))
    }

    pub(super) fn is_slash_command(&self, text: &str) -> bool {
        (self.services().is_slash_command)(text)
    }

    pub(super) fn report_step(&self, error: &Failure, area: &'static str, step: &'static str) {
        let tags = [("area", area), ("step", step)];
        self.reports.report(HANDLER_STEP, &**error, &tags, &[]);
    }

    pub(super) fn notifier(&self) -> Rc<dyn Fn(NotificationInput) -> Result<(), Failure>> {
        let notices = self.notices.clone();
        Rc::new(move |input| show_automation_notification(&*notices, &input))
    }

    /// The lane as the task's board profile changes it.
    pub(super) fn lane_for(
        &self,
        task: &Task,
        lane: &Swimlane,
        project_path: Option<&str>,
    ) -> Swimlane {
        let profile = load_task_profile(
            &*self.profiles,
            &task.id,
            task.profile_id.as_deref(),
            project_path,
        );
        apply_profile_to_lane(Some(lane), profile.as_ref(), None)
            .map_or_else(|| lane.clone(), std::borrow::Cow::into_owned)
    }

    /// `resolveFromColumn`
    pub(super) fn column_it_left(&self, request: &SpawnRequest) -> Option<Swimlane> {
        if let Some(lane) = request.source_lane() {
            return Some(lane.clone());
        }
        let from = request.from_swimlane_id.as_deref()?;
        let read = || -> Result<_, Failure> {
            let repos = self.repos_of(&request.project_id)?;
            Ok(repos.swimlanes().get_by_id(from)?)
        };
        read().unwrap_or_else(|error| {
            self.report_step(&error, "spawn", "from_column_read");
            None
        })
    }

    /// `spawnAgent`
    ///
    /// # Errors
    /// When the start was called off, and when the project cannot be read. An agent that did not start has been
    /// reported, and is no error here.
    pub async fn spawn(&self, mut request: SpawnRequest) -> Result<(), Failure> {
        request.to_lane = self.lane_for(
            &request.task,
            &request.to_lane,
            request.project_path.as_deref(),
        );
        let project = self.engines.repos.projects.get(&request.project_id)?;
        let name = project.as_ref().map(|project| project.name.clone());
        let early = request.early_agent.clone();
        let held = Rc::<HeldState>::default();
        // On the heap: a start holds a lot, and the main thread of Windows has 1 MB.
        let work = Box::pin(async {
            let ran = Box::pin(self.run(request, project, held.clone())).await;
            if !held.is_handed_off.get()
                && let Some(claim) = held.claim()
            {
                claim.release(true);
            }
            if let Some(early) = early {
                early.discard().await;
            }
            ran
        });
        match name.filter(|name| !name.is_empty()) {
            Some(name) => with_project_log(ProjectLogTarget::new(&name, None), work).await,
            None => work.await,
        }
    }

    async fn run(
        &self,
        mut request: SpawnRequest,
        project: Option<Project>,
        held: Rc<HeldState>,
    ) -> Result<(), Failure> {
        if !starts_agent(&request.to_lane, request.explicit_start) {
            return Ok(());
        }
        let latest = {
            let repos = self.repos_of(&request.project_id)?;
            repos.sessions().get_latest_for_task(&request.task.id)?
        };
        let owner_lifts_pause = request.lifts_idle_pause
            && is_liftable_idle_pause(
                &*self.workflows,
                &*self.reports,
                &request.task,
                &request.project_id,
                latest.as_ref(),
            );
        let engine = self
            .engines
            .of(&request.project_id, request.project_path.as_deref());
        if is_held_pause(latest.as_ref())
            && !request.explicit_start
            && !request.resumes_entry
            && !owner_lifts_pause
        {
            tracing::info!(
                "[spawnAgent] Skipping auto-spawn for task {} (paused until the user resumes it)",
                request.short_id()
            );
            if request.lifts_idle_pause {
                self.run_rows_while_paused(&request, &engine).await?;
            }
            return Ok(());
        }
        let project = project.as_ref().map(defaults_of);
        let settings_lane = match &request.settings_lane {
            SettingsLane::Destination => Some(&request.to_lane),
            SettingsLane::Nowhere => None,
            SettingsLane::Of(lane) => Some(&**lane),
        };
        let resolution = {
            let repos = self.repos_of(&request.project_id)?;
            let facts = PreambleFacts {
                has_session_record: latest.is_some(),
                settings_lane,
                project: project.as_ref(),
                global_permission_mode: &|| {
                    let config = automation_agent_config(
                        &*self.engines.settings,
                        request.project_path.as_deref(),
                    );
                    config.agent.permission_mode.clone()
                },
            };
            run_spawn_preamble(
                &mut request.task,
                &facts,
                Some(&request.to_lane),
                |update| repos.tasks().update(update).map(drop),
            )?
        };
        let (target_agent, is_handoff) = (resolution.agent, resolution.is_handoff);
        let request = Rc::new(request);
        // As in the original, the look for an earlier session here never finds that there is none.
        let has_context = request.to_lane.handoff_context && is_handoff;
        if has_context {
            self.repos_of(&request.project_id)?
                .sessions()
                .get_latest_for_task(&request.task.id)?;
        }
        tracing::info!(
            "[spawnAgent] task={} targetAgent={target_agent} isHandoff={is_handoff} hasHandoffContext={has_context}",
            request.short_id()
        );
        let run = Rc::new(SpawnRun {
            gate: self.first_message_gate(&request, &engine),
            stop: Stop::of(&request.signal),
            app: self.clone(),
            request,
            engine,
            project,
            target_agent,
            is_handoff,
            held,
            joins_next_message: Cell::default(),
            goes_after_lead_turn: Cell::default(),
            has_started: Cell::default(),
            continuation: RefCell::default(),
            recap: RefCell::default(),
            recap_turn: RefCell::default(),
            deferred_opening: RefCell::default(),
            task_command: RefCell::default(),
            taken_from_row: RefCell::default(),
            legacy_report: RefCell::default(),
        });
        if has_context {
            run.hand_off().await
        } else {
            run.enter().await
        }
    }

    fn first_message_gate(
        &self,
        request: &Rc<SpawnRequest>,
        engine: &ProjectEngine,
    ) -> FirstMessageGate {
        let (app, asked, automations) = (self.clone(), request.clone(), engine.automations.clone());
        let check_alone: CheckConditions = Rc::new(move |rows, limits| {
            let (app, asked, automations) = (app.clone(), asked.clone(), automations.clone());
            Box::pin(async move {
                let (from, to) = (app.column_it_left(&asked), &asked.to_lane);
                let columns = GroupColumns {
                    from: from.as_ref(),
                    to: Some(to),
                };
                let checked = automations
                    .check_rows(
                        &asked.task,
                        to,
                        AutomationTrigger::Enter,
                        &rows,
                        columns,
                        limits,
                    )
                    .await?;
                Ok(checked.map_err(unchecked))
            })
        });
        create_first_message_gate(FirstMessageGateInput {
            column: &request.to_lane,
            task: FirstMessageTask {
                id: request.task.id.clone(),
                priority: request.task.priority,
                labels: request.task.labels.clone(),
            },
            skip: request.skip_prompt_template,
            check_alone,
            signal: Some(request.signal.clone()),
            now: self.engines.repos.stamps.now(),
        })
    }

    /// `runEnterRowsWithAgentPaused`: the agent stays paused, so only the rows that need none run.
    async fn run_rows_while_paused(
        &self,
        request: &SpawnRequest,
        engine: &ProjectEngine,
    ) -> Result<(), Failure> {
        let rest = RowOptions {
            agent_paused: true,
            on_progress: Some(self.progress.callback(&request.task.id)),
            ..RowOptions::new(
                request.signal.clone(),
                Rc::new(|_| Box::pin(async { Ok(None) })),
                self.notifier(),
            )
        };
        let options = GroupOptions {
            columns: GroupColumns {
                from: request.source_lane(),
                to: Some(&request.to_lane),
            },
            ..GroupOptions::new(rest)
        };
        let ran = engine
            .automations
            .run(
                &request.task,
                &request.to_lane,
                AutomationTrigger::Enter,
                options,
            )
            .await;
        match ran {
            Ok(summary) => self.report_failed_rows(request, &summary),
            Err(error) => {
                let error = Failure::from(error);
                if is_abort(&*error) {
                    return Err(error);
                }
                tracing::error!(
                    "[spawnAgent] Enter automations failed after a declined idle-pause lift: {error}"
                );
                self.reports.report(IDLE_PAUSE_LIFT, &*error, &[], &[]);
            }
        }
        Ok(())
    }

    pub(super) fn report_failed_rows(
        &self,
        request: &SpawnRequest,
        summary: &kangentic_automations::AutomationRunSummary,
    ) {
        report_automation_failures(
            &self.failures,
            Some(&*self.failure_window),
            &*self.engines.repos.open,
            summary,
            &request.task,
            Some(&request.project_id),
            AutomationTrigger::Enter,
        );
    }
}

impl fmt::Debug for AgentSpawns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentSpawns")
            .finish_non_exhaustive()
    }
}
