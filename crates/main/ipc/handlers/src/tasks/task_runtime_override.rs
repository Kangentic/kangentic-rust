//! `task-runtime-override.ts`: the model and effort of one task, and how its session gets them.

use std::fmt;
use std::rc::Rc;

use kangentic_automations::turn_end::RecapTurns;
use kangentic_db_repositories::{AppliedSettings, TaskOverrides, resolve_own_session_record};
use kangentic_ipc_task_lifecycle::agents::idle_restart::{
    SettingsRestart, restart_idle_keeping_recap,
};
use kangentic_ipc_task_lifecycle::app::{Agents, TaskLocks};
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_ipc_task_lifecycle::tasks::task_profile::{BoardProfileList, load_task_profile};
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{
    SenderPage, TaskBoardChange, TaskWriteAnnouncer,
};
use kangentic_protocol::events::event::BoardChange;
use kangentic_pty_sessions::manager::CommandSettings;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Is, SessionStatus, Task, TaskSetRuntimeOverrideInput, TaskSetRuntimeOverrideResult,
    TaskSetRuntimeOverrideResultOkMode,
};
use kangentic_transition_engine::messages::injection_plan::{
    RestartInput, SourceEffortInput, TargetSettings, resolve_reported_effort,
    resolve_restart_reason, resolve_source_effort, resolve_target_settings, restart_phase_for,
};
use kangentic_transition_engine::spawn::column_strategy::apply_profile_to_lane;
use kangentic_transition_engine::spawn::spawn_progress::SpawnPhase;

use crate::app::{Failure, RestartedSessions};
use crate::sessions::session_reconcile::{
    RestartRequest, SessionReconcile, defaults_of, session_of,
};

/// `SettingsFieldsChanged`: which settings a write was about. The session keeps the other one, also when it is not
/// the task's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsFieldsChanged {
    pub model: bool,
    pub effort: bool,
}

/// What a change of a task's settings asks of the app.
#[derive(Clone)]
pub struct TaskSettings {
    pub sessions: Rc<dyn RestartedSessions>,
    pub repos: ProjectRepos,
    pub profiles: Rc<dyn BoardProfileList>,
    pub agents: Rc<dyn Agents>,
    pub reconcile: SessionReconcile,
    pub recaps: Rc<RecapTurns>,
    pub locks: Rc<dyn TaskLocks>,
    pub announcer: TaskWriteAnnouncer,
}

fn persisted() -> TaskSetRuntimeOverrideResult {
    TaskSetRuntimeOverrideResult::Ok {
        ok: Is::<true>,
        mode: TaskSetRuntimeOverrideResultOkMode::Persisted,
    }
}

fn refused(reason: String) -> TaskSetRuntimeOverrideResult {
    TaskSetRuntimeOverrideResult::Failed {
        ok: Is::<false>,
        reason,
    }
}

impl TaskSettings {
    /// `resolveTaskTargets`: what the task runs with, as its row and its profile say now.
    fn targets(
        &self,
        project_id: &str,
        project_path: &str,
        task: &Task,
    ) -> Result<TargetSettings, Failure> {
        let lane = {
            let repos = self.repos.of(Some(project_id))?;
            repos.swimlanes().get_by_id(&task.swimlane_id)?
        };
        let profile_id = task.profile_id.as_deref();
        let profile = load_task_profile(&*self.profiles, &task.id, profile_id, Some(project_path));
        let lane = apply_profile_to_lane(lane.as_ref(), profile.as_ref(), None);
        let project = self.repos.projects.get(project_id)?.map(defaults_of);
        Ok(resolve_target_settings(
            task,
            lane.as_deref(),
            project.as_ref(),
        ))
    }

    /// `applyTaskSettingsToQueuedStart`: a session that waits for its turn starts with the task's settings. One the
    /// queue has no command for any more keeps its own, and they hold from its next start.
    ///
    /// # Errors
    /// When the project cannot be read or written.
    pub fn apply_to_queued_start(
        &self,
        project_id: &str,
        project_path: &str,
        task: &Task,
    ) -> Result<(), Failure> {
        let Some(session_id) = session_of(task) else {
            return Ok(());
        };
        let targets = self.targets(project_id, project_path, task)?;
        let settings = CommandSettings {
            model: targets.target_model,
            effort: targets.target_effort,
        };
        if !self.sessions.rebuild_queued_command(session_id, &settings) {
            tracing::info!(
                "[TASK_RUNTIME_OVERRIDE] Queued session {} keeps its command; its settings apply from its next \
                 spawn.",
                js::first_units(session_id, 8)
            );
            return Ok(());
        }
        let applied = AppliedSettings {
            model: Some(settings.model.as_deref()),
            effort: Some(settings.effort.as_deref()),
        };
        let repos = self.repos.of(Some(project_id))?;
        repos
            .sessions()
            .update_applied_settings(session_id, applied)?;
        Ok(())
    }

    /// `applyTaskSettingsToLiveSession`: brings a task's settings, which are written already, to its session. It
    /// starts again when it runs with others. The caller holds the task's lock.
    ///
    /// # Errors
    /// When the project cannot be read or written.
    pub async fn apply_to_live_session(
        &self,
        project_id: &str,
        project_path: &str,
        task_id: &str,
        changed: SettingsFieldsChanged,
    ) -> Result<TaskSetRuntimeOverrideResult, Failure> {
        let reconciled = self
            .reconcile
            .reconcile_task_session_ref(project_id, task_id)?;
        let task = reconciled.task;
        let Some(session_id) = session_of(&task) else {
            return Ok(persisted());
        };
        let live = reconciled.live_session;
        if live.is_some_and(|session| session.status == SessionStatus::Queued) {
            self.apply_to_queued_start(project_id, project_path, &task)?;
            return Ok(persisted());
        }
        let Some(phase) =
            self.restart_phase(project_id, project_path, &task, session_id, changed)?
        else {
            return Ok(persisted());
        };
        let restarted = self
            .restart_idle(project_id, project_path, task_id, session_id, phase)
            .await?;
        Ok(match restarted {
            SettingsRestart::Restarted => TaskSetRuntimeOverrideResult::Ok {
                ok: Is::<true>,
                mode: TaskSetRuntimeOverrideResultOkMode::Restart,
            },
            SettingsRestart::Declined(reason) => refused(reason),
        })
    }

    /// `restartIdleKeepingRecap`, with the restart that it does.
    pub(crate) async fn restart_idle(
        &self,
        project_id: &str,
        project_path: &str,
        task_id: &str,
        session_id: &str,
        phase: SpawnPhase,
    ) -> Result<SettingsRestart, Failure> {
        let restart = async || {
            let request = RestartRequest::idle(phase);
            let reconcile = &self.reconcile;
            Ok(reconcile
                .restart_for_settings_change(project_id, project_path, task_id, request)
                .await)
        };
        let from = Some(session_id);
        restart_idle_keeping_recap(
            &self.recaps,
            &self.repos,
            project_id,
            task_id,
            from,
            restart,
        )
        .await
    }

    /// `None` when the session can go on as it is.
    fn restart_phase(
        &self,
        project_id: &str,
        project_path: &str,
        task: &Task,
        session_id: &str,
        changed: SettingsFieldsChanged,
    ) -> Result<Option<SpawnPhase>, Failure> {
        let targets = self.targets(project_id, project_path, task)?;
        let (target_model, target_effort) = (
            targets.target_model.as_deref(),
            targets.target_effort.as_deref(),
        );
        let record = {
            let repos = self.repos.of(Some(project_id))?;
            resolve_own_session_record(&repos.sessions(), Some(session_id), &task.id)?
        };
        let applied = record.as_ref();
        let source_model = if changed.model {
            applied.and_then(|record| record.applied_model.as_deref())
        } else {
            target_model
        };
        let reported = resolve_reported_effort(&*self.sessions, Some(session_id));
        let source_effort = if changed.effort {
            resolve_source_effort(&SourceEffortInput {
                // What was just written, and not what the agent works at.
                task_effort_override: None,
                live_effort: reported.live_effort.as_deref(),
                first_reported_effort: reported.first_reported_effort.as_deref(),
                applied_effort: applied.and_then(|record| record.applied_effort.as_deref()),
                target_effort,
            })
        } else {
            target_effort
        };
        let agent = task
            .agent
            .clone()
            .or_else(|| self.sessions.agent_name(session_id));
        let agent = agent
            .filter(|name| !name.is_empty())
            .and_then(|name| self.agents.get(&name));
        let reason = resolve_restart_reason(&RestartInput {
            source_model,
            target_model,
            source_effort,
            target_effort,
            source_plan_mode: None,
            target_plan_mode: None,
            resume_keeps_session_model: agent
                .is_some_and(|agent| agent.resume_keeps_session_model()),
        });
        Ok(reason.map(restart_phase_for))
    }

    /// `TASK_SET_RUNTIME_OVERRIDE`: the model or effort the user picked for a task. It is written first, so it holds
    /// from the next start also when the session does not come back.
    ///
    /// # Errors
    /// When the project cannot be read or written.
    pub async fn set_runtime_override(
        &self,
        sender: Option<SenderPage>,
        input: &TaskSetRuntimeOverrideInput,
        project_id: Option<&str>,
    ) -> Result<TaskSetRuntimeOverrideResult, Failure> {
        let context = self.repos.context(project_id)?;
        let project_path = context.project_path.filter(|path| !path.is_empty());
        let (Some(project_id), Some(project_path)) = (context.project_id, project_path) else {
            return Ok(refused("no project is currently open".to_owned()));
        };
        let result = {
            let _held = self.locks.lock(&input.task_id).await;
            self.override_settings(&project_id, &project_path, input)
                .await
        };
        // Also of a failed restart, because the settings are written.
        let change = TaskBoardChange {
            change: BoardChange::TaskUpdated,
            ids: vec![input.task_id.clone()],
        };
        self.announcer
            .task_write(sender, Some(&project_id), Some(&change));
        result
    }

    async fn override_settings(
        &self,
        project_id: &str,
        project_path: &str,
        input: &TaskSetRuntimeOverrideInput,
    ) -> Result<TaskSetRuntimeOverrideResult, Failure> {
        let task_id = &*input.task_id;
        let is_there = {
            let repos = self.repos.of(Some(project_id))?;
            repos.tasks().get_by_id(task_id)?.is_some()
        };
        if !is_there {
            return Ok(refused("task not found".to_owned()));
        }
        let task = self
            .reconcile
            .reconcile_task_session_ref(project_id, task_id)?
            .task;
        // A task without an agent of its own may still run one.
        let agent = task.agent.clone();
        let agent = agent.or_else(|| self.sessions.agent_name(session_of(&task)?));
        let named = agent.as_deref().filter(|name| !name.is_empty());
        let is_known = named.is_some_and(|name| self.agents.get(name).is_some());
        if !is_known && session_of(&task).is_some() {
            let name = agent.as_deref().unwrap_or("(none)");
            return Ok(refused(format!("unknown agent \"{name}\"")));
        }
        let is_detached = {
            let repos = self.repos.of(Some(project_id))?;
            let tasks = repos.tasks();
            let picked = |pick: &Option<Option<String>>, own: &Option<String>| {
                pick.as_ref().unwrap_or(own).clone()
            };
            let model = picked(&input.model, &task.model_override);
            let effort = picked(&input.effort, &task.effort_override);
            let overrides = TaskOverrides {
                model_override: Some(model.as_deref()),
                effort_override: Some(effort.as_deref()),
            };
            tasks.update_overrides(task_id, overrides)?;
            // A pick takes the task off its profile, which can change the other setting too.
            let now = tasks.get_by_id(task_id)?;
            task.profile_id.is_some() && now.is_none_or(|task| task.profile_id.is_none())
        };
        let changed = SettingsFieldsChanged {
            model: input.model.is_some() || is_detached,
            effort: input.effort.is_some() || is_detached,
        };
        self.apply_to_live_session(project_id, project_path, task_id, changed)
            .await
    }
}

impl fmt::Debug for TaskSettings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskSettings")
            .finish_non_exhaustive()
    }
}
