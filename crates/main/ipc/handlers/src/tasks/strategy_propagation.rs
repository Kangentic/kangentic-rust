//! `strategy-propagation.ts`: an edit of a column or a Board Profile, and the sessions that run with what it changed.

use std::borrow::Cow;
use std::fmt;
use std::rc::Rc;

use kangentic_ipc_task_lifecycle::agents::idle_restart::SettingsRestart;
use kangentic_shared_domain::js;
use kangentic_shared_types::{BoardProfile, SessionStatus, Swimlane, Task, ipc};
use kangentic_transition_engine::agent::Agent;
use kangentic_transition_engine::messages::injection_plan::{
    InjectionPlanInput, InjectionRestartReason, prepare_injection_plan, resolve_reported_effort,
    restart_phase_for,
};
use kangentic_transition_engine::spawn::column_strategy::{
    apply_profile_to_lane, find_task_profile,
};
use serde_json::json;

use crate::app::{Background, Failure, Timers};
use crate::register_all::detached::detach;
use crate::register_all::send_to_renderer::Renderer;
use crate::sessions::auto_spawn_reconcile::AutoSpawnReconcile;
use crate::sessions::session_reconcile::{defaults_of, session_of};
use crate::tasks::task_runtime_override::TaskSettings;

/// One task, and its column before and after an edit. The task's profile is laid over both.
#[derive(Debug, Clone, PartialEq)]
pub struct StrategyChange {
    pub task: Task,
    pub before: Option<Swimlane>,
    pub after: Option<Swimlane>,
    /// The name of the column or profile, for the log.
    pub source_name: String,
}

/// What an edit asks of the app.
#[derive(Clone)]
pub struct StrategyPropagation {
    pub settings: TaskSettings,
    pub auto_spawn: AutoSpawnReconcile,
    pub window: Rc<dyn Renderer>,
    pub background: Rc<dyn Background>,
    pub timers: Rc<Timers>,
}

/// A restart that an edit asks for.
struct PlannedRestart {
    project_id: String,
    project_path: String,
    task_id: String,
    session_id: String,
    swimlane_id: String,
    reason: InjectionRestartReason,
    label: String,
    source_name: String,
}

/// Tells the board to read the sessions of its tasks again, without a word to the user.
pub(crate) fn resync_sessions(window: &dyn Renderer, project_id: &str) {
    if window.is_destroyed() {
        return;
    }
    if let Err(error) = window.send(ipc::TASK_SESSION_RESYNC, &[json!(project_id)]) {
        tracing::error!("The board could not be told to read its sessions again: {error}");
    }
}

const fn name_of(reason: InjectionRestartReason) -> &'static str {
    match reason {
        InjectionRestartReason::Model => "model",
        InjectionRestartReason::Effort => "effort",
        InjectionRestartReason::PlanMode => "plan-mode",
    }
}

impl StrategyPropagation {
    /// `propagateStrategyToLiveSessions`: brings an edit to the sessions that run. Only a task whose own settings
    /// changed is touched. Its agent starts again, and nothing is typed. A change of whether a column starts agents
    /// goes to [`AutoSpawnReconcile`].
    ///
    /// # Errors
    /// When the project cannot be read or written.
    pub fn propagate(
        &self,
        label: &str,
        changes: &[StrategyChange],
        project_id: Option<&str>,
    ) -> Result<(), Failure> {
        let settings = &self.settings;
        // A limit that was lifted changes no task, and lets the next ones start.
        settings.sessions.drain_queue();
        if changes.is_empty() {
            return Ok(());
        }
        self.auto_spawn.reconcile(project_id, label, changes)?;

        let project_id = project_id.filter(|id| !id.is_empty());
        if let Some(project_id) = project_id {
            // The original opens the database here, also for an edit that restarts nothing.
            drop(settings.repos.of(Some(project_id))?);
        }
        let project = match project_id {
            Some(project_id) => settings.repos.projects.get(project_id)?,
            None => None,
        };
        let project_path = project.as_ref().map(|project| project.path.clone());
        let project_path = project_path.filter(|path| !path.is_empty());
        let place = project_id.zip(project_path.as_deref());
        let project = project.map(defaults_of);
        let rows = project_id.map(|project_id| settings.repos.rows(project_id));

        for change in changes {
            let (task, after) = (&change.task, change.after.as_ref());
            let Some(before) = &change.before else {
                continue;
            };
            let after_model = after.map(|lane| &lane.model_override);
            let after_effort = after.map(|lane| &lane.effort_override);
            let is_same_effort = after_effort == Some(&before.effort_override);
            if after_model == Some(&before.model_override) && is_same_effort {
                continue;
            }
            let Some(session_id) = session_of(task) else {
                continue;
            };
            let Some(session) = settings.sessions.get(session_id) else {
                continue;
            };
            if session.status == SessionStatus::Queued
                && let Some((project_id, project_path)) = place
            {
                settings.apply_to_queued_start(project_id, project_path, task)?;
                continue;
            }
            if session.status != SessionStatus::Running {
                continue;
            }
            let agent = task.agent.as_deref().filter(|name| !name.is_empty());
            let agent = agent.and_then(|name| settings.agents.get(name));
            let plan = prepare_injection_plan(&InjectionPlanInput {
                agent: agent.as_deref().map(|agent| agent as &dyn Agent),
                rows: rows.as_ref(),
                timers: &self.timers,
                task,
                to_lane: after,
                project: project.as_ref(),
                auto_command: None,
                reported_effort: &resolve_reported_effort(&*settings.sessions, Some(session_id)),
                plan_mode: None,
            })?;
            let Some(reason) = plan.and_then(|plan| plan.restart_reason) else {
                continue;
            };
            // The user set another effort by hand, and this edit was not about that.
            if reason == InjectionRestartReason::Effort && is_same_effort {
                continue;
            }
            let Some((project_id, project_path)) = place else {
                tracing::warn!(
                    "[{label}] Skipping {}-change restart for task {} from \"{}\": no resolved project context.",
                    name_of(reason),
                    js::first_units(&task.id, 8),
                    change.source_name
                );
                continue;
            };
            self.restart(PlannedRestart {
                project_id: project_id.to_owned(),
                project_path: project_path.to_owned(),
                task_id: task.id.clone(),
                session_id: session_id.to_owned(),
                swimlane_id: task.swimlane_id.clone(),
                reason,
                label: label.to_owned(),
                source_name: change.source_name.clone(),
            });
        }
        Ok(())
    }

    /// Nobody waits for it.
    fn restart(&self, planned: PlannedRestart) {
        let place_in_line = self.settings.locks.lock(&planned.task_id);
        let app = self.clone();
        detach(&*self.background, async move {
            let _held = place_in_line.await;
            if let Err(error) = app.restart_locked(&planned).await {
                // The original lets this one go unheard, as a rejection of a promise that nobody holds.
                tracing::error!("[{}] A settings restart failed: {error}", planned.label);
            }
        });
    }

    async fn restart_locked(&self, planned: &PlannedRestart) -> Result<(), Failure> {
        let settings = &self.settings;
        let PlannedRestart {
            project_id,
            project_path,
            task_id,
            session_id,
            label,
            source_name,
            ..
        } = planned;
        let (task, reason) = (js::first_units(task_id, 8), name_of(planned.reason));
        let current = settings
            .repos
            .of(Some(project_id))?
            .tasks()
            .get_by_id(task_id)?;
        let is_as_planned = current.is_some_and(|task| {
            task.session_id.as_ref() == Some(session_id) && task.swimlane_id == planned.swimlane_id
        });
        if !is_as_planned {
            tracing::info!(
                "[{label}] Skipping {reason}-change restart for task {task} from \"{source_name}\": its session or \
                 column changed before the restart ran."
            );
            return Ok(());
        }
        let phase = restart_phase_for(planned.reason);
        let restarted = settings
            .restart_idle(project_id, project_path, task_id, session_id, phase)
            .await?;
        resync_sessions(&*self.window, project_id);
        if let SettingsRestart::Declined(why) = restarted {
            tracing::warn!(
                "[{label}] Could not restart session for task {task} after {reason} change from \
                 \"{source_name}\": {why}"
            );
        }
        Ok(())
    }

    /// `buildColumnStrategyChanges`: what the edit of a column changed for each task in it. Nothing without a
    /// project.
    ///
    /// # Errors
    /// When the project or its profiles cannot be read.
    pub fn column_changes(
        &self,
        project_id: Option<&str>,
        before: Option<&Swimlane>,
        after: &Swimlane,
    ) -> Result<Vec<StrategyChange>, Failure> {
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return Ok(Vec::new());
        };
        let repos = self.settings.repos.of(Some(project_id))?;
        // Those of the open project, as in the original, whichever project this is.
        let profiles = self.settings.profiles.list(None)?;
        let columns = repos.swimlanes().list_all()?;
        let tasks = repos.tasks().list(Some(&after.id))?;
        let changes = tasks.into_iter().map(|task| {
            let profile = find_task_profile(&profiles, task.profile_id.as_deref(), Some(&task.id));
            let folded =
                |lane| apply_profile_to_lane(lane, profile, Some(&columns)).map(Cow::into_owned);
            StrategyChange {
                before: folded(before),
                after: folded(Some(after)),
                source_name: after.name.clone(),
                task,
            }
        });
        Ok(changes.collect())
    }

    /// `propagateBoardProfileChange`: brings an edit of the Board Profiles, which is written already, to the
    /// sessions of the tasks that have one.
    ///
    /// # Errors
    /// When the project cannot be read or written.
    pub fn propagate_profiles(
        &self,
        previous: &[BoardProfile],
        next: &[BoardProfile],
        project_id: Option<&str>,
    ) -> Result<(), Failure> {
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return Ok(());
        };
        let changes: Vec<_> = {
            let repos = self.settings.repos.of(Some(project_id))?;
            let columns = repos.swimlanes().list_all()?;
            let tasks = repos.tasks().list(None)?.into_iter();
            let with_profile = tasks.filter_map(|task| {
                let profile_id = task.profile_id.clone().filter(|id| !id.is_empty())?;
                let lane = columns.iter().find(|lane| lane.id == task.swimlane_id);
                let [before, after] = [previous, next]
                    .map(|profiles| find_task_profile(profiles, Some(&profile_id), Some(&task.id)));
                let folded = |profile| {
                    apply_profile_to_lane(lane, profile, Some(&columns)).map(Cow::into_owned)
                };
                let name = after.or(before).map_or("profile", |profile| &profile.name);
                Some(StrategyChange {
                    before: folded(before),
                    after: folded(after),
                    source_name: name.to_owned(),
                    task,
                })
            });
            with_profile.collect()
        };
        self.propagate("BOARD_PROFILES", &changes, Some(project_id))
    }
}

impl fmt::Debug for StrategyPropagation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StrategyPropagation")
            .finish_non_exhaustive()
    }
}
