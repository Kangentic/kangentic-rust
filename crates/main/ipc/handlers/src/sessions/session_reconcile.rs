//! `session-reconcile.ts`: what a pause writes down, how a session starts again with new settings, and which session
//! a task really has.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::shared::abort_utils::is_abort_error;
use kangentic_automations::turn_end::turn_app::AgentMessage;
use kangentic_db_repositories::resolve_own_session_record;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::{
    OpenBoard, ProjectEngines, ProjectVerifiers, resolve_spawn_overrides,
};
use kangentic_ipc_task_lifecycle::agents::idle_restart::SettingsRestart;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::BackgroundMessages;
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_ipc_task_lifecycle::tasks::task_profile::{BoardProfileList, load_task_profile};
use kangentic_pty_sessions::registry::{
    SuspendDbAction, decide_suspend_db_action, is_live_session,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AutoCommandMode, Project, Session, SuspendedBy, Task, TaskUpdateInput,
};
use kangentic_transition_engine::StoredMode;
use kangentic_transition_engine::messages::terminal_submit_scheduler::ReportOutcome;
use kangentic_transition_engine::resume::resume_prompt_delivery::text_left_to_type;
use kangentic_transition_engine::sessions::session_lifecycle::{
    BrowserHolds, QueuedFreshStartFate, SessionRows,
};
use kangentic_transition_engine::spawn::column_strategy::apply_profile_to_lane;
use kangentic_transition_engine::spawn::spawn_preamble::SpawnPreambleProjectDefaults;
use kangentic_transition_engine::spawn::spawn_progress::{SpawnPhase, SpawnProgress};
use kangentic_transition_engine::transition_engine::{
    SpawnOutcome, SpawnOverrides, StartError, StartOptions,
};
use kangentic_workflows::agent::agent_app::Settings;
use tokio_util::sync::CancellationToken;

use crate::app::{Failure, HANDLER_STEP, KeptRepos as _, Reports, RestartedSessions};
use crate::sessions::session_metrics::SessionMetrics;
use crate::tasks::git_stats_capture::{GitStatsCapture, resolve_default_base_branch};

/// One start of a paused session, which stays in its column.
#[derive(Clone)]
pub struct ResumeRequest {
    pub task: Task,
    /// The mode of the task's column.
    pub permission_override: Option<StoredMode>,
    pub resume_prompt: Option<String>,
    pub overrides: SpawnOverrides,
}

/// `createTransitionEngine(...).resumeSuspendedSession`, without the first message of the column.
pub trait Resumes {
    fn resume(
        &self,
        project_id: &str,
        project_path: &str,
        request: ResumeRequest,
    ) -> LocalBoxFuture<'static, Result<SpawnOutcome, StartError>>;
}

impl Resumes for ProjectEngines {
    fn resume(
        &self,
        project_id: &str,
        project_path: &str,
        request: ResumeRequest,
    ) -> LocalBoxFuture<'static, Result<SpawnOutcome, StartError>> {
        let starts = self.of(project_id, Some(project_path)).starts;
        Box::pin(async move {
            let options = StartOptions {
                permission_override: request.permission_override.as_ref(),
                resume_prompt: request.resume_prompt.as_deref(),
                agent_override: None,
                handoff_prompt_prefix: None,
                overrides: &request.overrides,
                signal: &CancellationToken::new(),
            };
            starts.start(&request.task, true, options).await
        })
    }
}

/// What a restart does besides stopping the agent and starting it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestartRequest {
    /// What the card and the phone show meanwhile.
    pub phase: SpawnPhase,
    /// The message the agent goes on with. It does nothing without one.
    pub resume_prompt: Option<String>,
    /// The login the session comes back on. The list of logins decides without one.
    pub account_id: Option<String>,
    /// What the agent is told as it starts, with no turn of its own.
    pub session_start_context: Option<String>,
}

impl RestartRequest {
    /// For a restart that leaves the agent idle.
    #[must_use]
    pub const fn idle(phase: SpawnPhase) -> Self {
        Self {
            phase,
            resume_prompt: None,
            account_id: None,
            session_start_context: None,
        }
    }
}

/// What pauses and restarts ask of the app.
#[derive(Clone)]
pub struct SessionReconcileParts {
    pub sessions: Rc<dyn RestartedSessions>,
    pub repos: ProjectRepos,
    pub metrics: Rc<SessionMetrics>,
    pub churn: Rc<GitStatsCapture>,
    pub board: Rc<dyn OpenBoard>,
    pub profiles: Rc<dyn BoardProfileList>,
    pub settings: Rc<dyn Settings>,
    pub browser: Rc<dyn BrowserHolds>,
    pub progress: Rc<SpawnProgress>,
    pub resumes: Rc<dyn Resumes>,
    pub verifiers: ProjectVerifiers,
    pub messages: Rc<dyn BackgroundMessages>,
    pub reports: Rc<dyn Reports>,
}

/// Keeps a task and its session in step. Whoever calls it holds the task's lock.
#[derive(Clone)]
pub struct SessionReconcile {
    parts: Rc<SessionReconcileParts>,
}

/// `reconcileTaskSessionRef`'s answer.
#[derive(Debug, Clone, PartialEq)]
pub struct ReconciledTask {
    pub task: Task,
    /// It runs, or waits to.
    pub live_session: Option<Session>,
}

/// Something a restart does at its end, also when it is dropped half way.
struct AtEnd<Work: FnOnce()>(Option<Work>);

impl<Work: FnOnce()> Drop for AtEnd<Work> {
    fn drop(&mut self) {
        if let Some(work) = self.0.take() {
            work();
        }
    }
}

/// A project's own agent, model and effort.
pub(crate) fn defaults_of(project: Project) -> SpawnPreambleProjectDefaults {
    SpawnPreambleProjectDefaults {
        default_agent: Some(project.default_agent),
        default_model: project.default_model,
        default_effort: project.default_effort,
    }
}

pub(crate) fn session_of(task: &Task) -> Option<&str> {
    task.session_id.as_deref().filter(|id| !id.is_empty())
}

fn short(id: &str) -> &str {
    js::first_units(id, 8)
}

impl SessionReconcile {
    #[must_use]
    pub fn new(parts: SessionReconcileParts) -> Self {
        Self {
            parts: Rc::new(parts),
        }
    }

    /// `applySuspendDbWrites`: what a session used is written down, its record is marked as paused, and the task
    /// lets go of it. Nothing happens for a task without a session. One that waited for its turn keeps its prompt.
    ///
    /// # Errors
    /// When the project's database cannot be read or written.
    pub fn apply_suspend_db_writes(
        &self,
        project_id: &str,
        task_id: &str,
        source: SuspendedBy,
    ) -> Result<(), Failure> {
        let parts = &*self.parts;
        let repos = parts.repos.of(Some(project_id))?;
        let Some(task) = repos.tasks().get_by_id(task_id)? else {
            return Ok(());
        };
        let Some(session_id) = session_of(&task) else {
            return Ok(());
        };
        let sessions = repos.sessions();
        let rows = SessionRows {
            sessions: &sessions,
            stamps: &*parts.repos.stamps,
        };
        let record = resolve_own_session_record(&sessions, Some(session_id), task_id)?;
        match (decide_suspend_db_action(record.as_ref()), record) {
            (SuspendDbAction::Suspend, Some(record)) => {
                let metrics = &parts.metrics;
                metrics.capture_session_metrics(
                    project_id,
                    session_id,
                    &record.id,
                    &record.started_at,
                    Some(&record.session_type),
                );
                metrics.refine_transcript_tokens(project_id, session_id, &record.id);
                metrics.refine_transcript_tool_counts(project_id, session_id, &record.id);
                // Now, while its worktree is there and its branch is not merged.
                let project_path = parts
                    .repos
                    .projects
                    .get(project_id)?
                    .map(|project| project.path);
                let project_path = project_path.as_deref();
                let base_branch =
                    resolve_default_base_branch(&*parts.board, &*parts.settings, project_path);
                let base_branch = Some(&*base_branch);
                let churn = &parts.churn;
                churn.capture_git_churn(&task, project_id, &record.id, project_path, base_branch);
                rows.mark_suspended(&record.id, source)?;
            }
            (SuspendDbAction::ExitQueued, Some(record)) => {
                rows.settle_queued(&*parts.browser, &record, source, QueuedFreshStartFate::Keep)?;
            }
            _ => {}
        }
        let mut change = TaskUpdateInput::no_change(task_id);
        change.session_id = Some(None);
        repos.tasks().update(change)?;
        Ok(())
    }

    fn report(&self, error: &(dyn std::error::Error + 'static), step: &'static str) {
        let tags = [("area", "session_reconcile"), ("step", step)];
        self.parts.reports.report(HANDLER_STEP, error, &tags, &[]);
    }

    /// `restartSessionForSettingsChange`: pauses a task's session and starts it again where it is, so that the
    /// settings it has now hold. The settings are written before. The agent's turn is cut and its conversation goes
    /// on, idle unless there is a message for it.
    ///
    /// It never fails. A session that did not come back stays paused, and the user can resume it.
    pub async fn restart_for_settings_change(
        &self,
        project_id: &str,
        project_path: &str,
        task_id: &str,
        request: RestartRequest,
    ) -> SettingsRestart {
        let restarted = self
            .restart(project_id, project_path, task_id, request)
            .await;
        restarted.unwrap_or_else(|error| {
            self.report(&*error, "reconcile_read");
            SettingsRestart::Declined(format!("restart failed: {error}"))
        })
    }

    async fn restart(
        &self,
        project_id: &str,
        project_path: &str,
        task_id: &str,
        request: RestartRequest,
    ) -> Result<SettingsRestart, Failure> {
        let parts = &*self.parts;
        let task = parts
            .repos
            .of(Some(project_id))?
            .tasks()
            .get_by_id(task_id)?;
        let Some(session_id) = task.as_ref().and_then(session_of) else {
            return Ok(SettingsRestart::Restarted);
        };
        parts.progress.emit(task_id, request.phase);
        // The next in line would take the column from an agent that only gets new settings.
        let release_slot = parts.sessions.hold_column_slot(project_id, task_id);
        let _ended = AtEnd(Some(|| {
            release_slot();
            parts.progress.clear(task_id);
        }));

        let written = self.apply_suspend_db_writes(project_id, task_id, SuspendedBy::System);
        let suspended = match written {
            Ok(()) => parts.sessions.suspend(session_id, None).await,
            Err(error) => Err(error),
        };
        if let Err(error) = suspended {
            self.report(&*error, "settings_suspend");
            return Ok(SettingsRestart::Declined(format!(
                "suspend failed: {error}"
            )));
        }

        // As it is now, because it may have moved meanwhile.
        let Some(resume) = self.resume_request(project_id, project_path, task_id, &request)? else {
            let gone = "task disappeared during restart".to_owned();
            return Ok(SettingsRestart::Declined(gone));
        };
        let resumed = parts.resumes.resume(project_id, project_path, resume).await;
        let resumed = resumed.map_err(|error| match error {
            StartError::CalledOff(aborted) => Failure::from(aborted),
            error => error.into(),
        });
        let has_prompt = request
            .resume_prompt
            .is_some_and(|prompt| !prompt.is_empty());
        let resumed = resumed
            .and_then(|outcome| self.after_resume(project_id, task_id, has_prompt, &outcome));
        Ok(match resumed {
            Ok(()) => SettingsRestart::Restarted,
            Err(error) if is_abort_error(&*error) => {
                SettingsRestart::Declined("respawn aborted".to_owned())
            }
            Err(error) => {
                self.report(&*error, "settings_respawn");
                SettingsRestart::Declined(format!("respawn failed: {error}"))
            }
        })
    }

    /// `None` when the task is gone.
    fn resume_request(
        &self,
        project_id: &str,
        project_path: &str,
        task_id: &str,
        request: &RestartRequest,
    ) -> Result<Option<ResumeRequest>, Failure> {
        let parts = &*self.parts;
        let repos = parts.repos.kept(project_id)?;
        let Some(task) = repos.tasks().get_by_id(task_id)? else {
            return Ok(None);
        };
        let lane = repos.swimlanes().get_by_id(&task.swimlane_id)?;
        let profile_id = task.profile_id.as_deref();
        let profile = load_task_profile(&*parts.profiles, &task.id, profile_id, Some(project_path));
        let lane = apply_profile_to_lane(lane.as_ref(), profile.as_ref(), None);
        let project = parts.repos.projects.get(project_id)?.map(defaults_of);
        let resolved = resolve_spawn_overrides(&task, lane.as_deref(), project.as_ref());
        let given = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
        Ok(Some(ResumeRequest {
            permission_override: lane.and_then(|lane| lane.permission_mode.clone()),
            resume_prompt: request.resume_prompt.clone(),
            overrides: SpawnOverrides {
                agent: Some(resolved.agent),
                model: resolved.model,
                effort: resolved.effort,
                isolated_swimlane_id: resolved.isolated_swimlane_id,
                // A column that always starts anew does so for a task that enters it.
                force_fresh: false,
                keep_session_mode: true,
                account_id: given(&request.account_id),
                session_start_context: given(&request.session_start_context),
                ..SpawnOverrides::default()
            },
            task,
        }))
    }

    fn after_resume(
        &self,
        project_id: &str,
        task_id: &str,
        has_prompt: bool,
        outcome: &SpawnOutcome,
    ) -> Result<(), Failure> {
        let parts = &*self.parts;
        let task = parts.repos.kept(project_id)?.tasks().get_by_id(task_id)?;
        let Some(session_id) = task.as_ref().and_then(session_of) else {
            return Ok(());
        };
        // The CLI loads its conversation again, which looks like work and is none.
        if !has_prompt {
            parts.sessions.mark_idle_authoritative(session_id);
        }
        // What the command line could not carry is typed.
        let left = text_left_to_type(
            outcome.typed_opening.as_deref(),
            outcome.unsent_prompt.as_deref(),
        );
        let Some(message) = left else { return Ok(()) };
        let agent = task.as_ref().and_then(|task| task.agent.as_deref());
        let message = AgentMessage {
            task_id: task_id.to_owned(),
            session_id: session_id.to_owned(),
            message,
            mode: AutoCommandMode::Immediate,
            verifier: parts.verifiers.resolve(project_id, agent, task_id)?,
            freshly_spawned: true,
        };
        let task_id = task_id.to_owned();
        let on_outcome = Rc::new(
            move |report: kangentic_transition_engine::messages::terminal_submit_scheduler::InjectionReport| {
                if !matches!(
                    report.outcome,
                    ReportOutcome::Confirmed | ReportOutcome::Unconfirmed
                ) {
                    let outcome = if report.outcome == ReportOutcome::Failed {
                        "failed"
                    } else {
                        "cancelled"
                    };
                    tracing::warn!(
                        "[restart] The resume prompt for task {} was not typed in: {}",
                        short(&task_id),
                        report.reason.as_deref().unwrap_or(outcome)
                    );
                }
                Ok(())
            },
        );
        parts.messages.send(message, on_outcome);
        Ok(())
    }

    /// `reconcileTaskSessionRef`: the task as it is now, and its live session. A task that points at a session that
    /// ended gets the one that runs for it, or none.
    ///
    /// # Errors
    /// A refusal when there is no such task. Otherwise why its project cannot be read or written.
    pub fn reconcile_task_session_ref(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<ReconciledTask, Failure> {
        let sessions = &self.parts.sessions;
        let repos = self.parts.repos.of(Some(project_id))?;
        let tasks = repos.tasks();
        let not_found = || format!("Task {task_id} not found");
        let task = tasks
            .get_by_id(task_id)?
            .ok_or_else(|| RefusalError::new(not_found()))?;
        let relink = |session_id: Option<&str>| -> Result<Task, Failure> {
            let mut change = TaskUpdateInput::no_change(task_id);
            change.session_id = Some(session_id.map(str::to_owned));
            tasks.update(change)?;
            // It was there a line ago, so this is a defect and no refusal.
            tasks.get_by_id(task_id)?.ok_or_else(|| not_found().into())
        };

        let existing = session_of(&task).and_then(|id| sessions.get(id));
        if is_live_session(existing.as_ref()) {
            return Ok(ReconciledTask {
                task,
                live_session: existing,
            });
        }
        if let Some(live) = sessions.live_of_task(task_id) {
            if task.session_id.as_ref() == Some(&live.id) {
                return Ok(ReconciledTask {
                    task,
                    live_session: Some(live),
                });
            }
            tracing::info!(
                "[SESSION_RECONCILE] Re-linked task.session_id for task {} -> live session {} (was: {})",
                short(task_id),
                short(&live.id),
                session_of(&task).map_or("null", short)
            );
            return Ok(ReconciledTask {
                task: relink(Some(&live.id))?,
                live_session: Some(live),
            });
        }
        if session_of(&task).is_none() {
            return Ok(ReconciledTask {
                task,
                live_session: None,
            });
        }
        tracing::info!(
            "[SESSION_RECONCILE] Cleared stale task.session_id for task {} (registry status: {})",
            short(task_id),
            existing.map_or("missing", |session| session.status.as_str())
        );
        Ok(ReconciledTask {
            task: relink(None)?,
            live_session: None,
        })
    }
}

impl fmt::Debug for SessionReconcile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionReconcile")
            .finish_non_exhaustive()
    }
}
