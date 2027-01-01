//! `autoSpawnForTask`: gives a task that sits in a column its worktree and its agent, and the agent that starts
//! while the worktree's setup script still runs.

use std::any::Any;
use std::fmt;
use std::rc::Rc;

use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_automations::{AbortController, AbortSignal};
use kangentic_diagnostics::logs::project_log::{ProjectLogTarget, with_project_log};
use kangentic_shared_domain::js;
use kangentic_shared_types::{LaunchStartPath, Swimlane, Task};
use kangentic_transition_engine::resume::held_pause::is_held_pause;
use kangentic_transition_engine::spawn::spawn_preamble::{PreambleFacts, preview_spawn_preamble};
use kangentic_transition_engine::transition_engine::{EarlyStart as EarlyRequest, SpawnOverrides};
use kangentic_workflows::agent::agent_app::Settings;

use super::lane::{resolve_spawn_overrides, setup_still_running_note, starts_agent};
use super::spawn::{AgentSpawns, SettingsLane, SpawnRequest, Stop, defaults_of};
use crate::agents::spawn_failure::{PreflightFailure, SpawnFailureStep, is_abort};
use crate::app::{Failure, TaskLocks};
use crate::automations::automation_agent_deps::automation_agent_config;
use crate::worktrees::task_git::outside::{EarlyStart, TaskWorktrees};
use crate::worktrees::task_git::{
    CheckoutOptions, EnsureOptions, InitScriptMode, LaunchEarly, SharedTask, TaskGit,
};

/// `session-resume-controllers.ts`: the start under way of each task, for whoever has to stop it.
pub trait ResumeControllers {
    /// `registerResumeController`. Dropping the answer is `releaseResumeController`.
    fn register(&self, task_id: &str, controller: &AbortController) -> Box<dyn Any>;
}

/// `resolveInitScriptMode`: what a start does while the project's setup script runs. `None` without a script.
#[must_use]
pub fn resolve_init_script_mode(
    settings: &dyn Settings,
    project_path: Option<&str>,
    launch: LaunchEarly,
) -> Option<InitScriptMode> {
    let project_path = project_path.filter(|path| !path.is_empty())?;
    let config = settings.effective(project_path);
    let script = config.git.init_script.as_deref().unwrap_or_default();
    if js::trim(script).is_empty() {
        return None;
    }
    Some(if config.git.hold_prompt_for_init_script {
        InitScriptMode::HoldPrompt(launch)
    } else {
        InitScriptMode::Background
    })
}

/// `setupStillRunningFor`: what the agent in a new worktree is told of the script that still runs there.
#[must_use]
pub fn setup_still_running_for(
    settings: &dyn Settings,
    worktrees: &dyn TaskWorktrees,
    project_path: Option<&str>,
    mode: Option<&InitScriptMode>,
    created_worktree_path: Option<&str>,
) -> Option<String> {
    let Some(InitScriptMode::Background) = mode else {
        return None;
    };
    let created = created_worktree_path.filter(|path| !path.is_empty())?;
    let project_path = project_path.filter(|path| !path.is_empty())?;
    if !worktrees.is_creation_in_flight(created) {
        return None;
    }
    let config = settings.effective(project_path);
    let script = js::trim(config.git.init_script.as_deref()?);
    (!script.is_empty()).then(|| setup_still_running_note(script))
}

/// `createEarlyAgentLauncher`: starts a task's agent unseen while the setup script of its worktree runs.
#[derive(Clone)]
pub struct EarlyLauncher {
    pub spawns: AgentSpawns,
    pub task_id: String,
    pub to_lane: Swimlane,
    pub settings_lane: SettingsLane,
    pub project_id: String,
    pub project_path: Option<String>,
    pub explicit_start: bool,
    pub start_path: Option<LaunchStartPath>,
    pub signal: AbortSignal,
}

impl EarlyLauncher {
    /// It never fails: an agent that did not start early starts after the script.
    #[must_use]
    pub fn into_launch(self) -> LaunchEarly {
        let launcher = Rc::new(self);
        Rc::new(move |worktree_path| {
            let (launcher, worktree_path) = (launcher.clone(), worktree_path.to_owned());
            Box::pin(async move {
                Ok(launcher.launch(&worktree_path).await.unwrap_or_else(|error| {
                    if !is_abort(&*error) {
                        tracing::warn!(
                            "[spawnAgent] Could not start the agent of task {} during its setup script; it starts \
                             after it: {error}",
                            js::first_units(&launcher.task_id, 8)
                        );
                    }
                    None
                }))
            })
        })
    }

    async fn launch(&self, worktree_path: &str) -> Result<EarlyStart, Failure> {
        let (spawns, project_path) = (&self.spawns, self.project_path.as_deref());
        let (task, latest) = {
            let repos = spawns.repos_of(&self.project_id)?;
            let task = repos.tasks().get_by_id(&self.task_id)?;
            let latest = repos.sessions().get_latest_for_task(&self.task_id)?;
            (task, latest)
        };
        let task = task.filter(|task| task.session_id.as_deref().unwrap_or_default().is_empty());
        let Some(task) = task else {
            return Ok(None);
        };
        let to_lane = spawns.lane_for(&task, &self.to_lane, project_path);
        if !starts_agent(&to_lane, self.explicit_start)
            || (is_held_pause(latest.as_ref()) && !self.explicit_start)
        {
            return Ok(None);
        }
        let engine = spawns.engines.of(&self.project_id, project_path);
        if !engine
            .automations
            .agent_starts_first_on_enter(&to_lane.id)?
        {
            return Ok(None);
        }
        let project = spawns.engines.repos.projects.get(&self.project_id)?;
        let project = project.as_ref().map(defaults_of);
        let facts = PreambleFacts {
            has_session_record: latest.is_some(),
            settings_lane: match &self.settings_lane {
                SettingsLane::Destination => Some(&to_lane),
                SettingsLane::Nowhere => None,
                SettingsLane::Of(lane) => Some(&**lane),
            },
            project: project.as_ref(),
            global_permission_mode: &|| {
                let config = automation_agent_config(&*spawns.engines.settings, project_path);
                config.agent.permission_mode.clone()
            },
        };
        let (task, resolution) = preview_spawn_preamble(&task, &facts, Some(&to_lane));
        if resolution.is_handoff {
            return Ok(None);
        }
        let resolved = resolve_spawn_overrides(&task, Some(&to_lane), project.as_ref());
        let overrides = SpawnOverrides {
            agent: Some(resolved.agent),
            model: resolved.model,
            effort: resolved.effort,
            isolated_swimlane_id: resolved.isolated_swimlane_id,
            force_fresh: resolved.force_fresh,
            ..SpawnOverrides::default()
        };
        let stop = Stop::of(&self.signal);
        // The original asks here whether a host runs the project, and the setup script starts before the answer.
        tokio::task::yield_now().await;
        let started = engine.starts.start_early(EarlyRequest {
            task: &task,
            worktree_path,
            permission_override: to_lane.permission_mode.as_ref(),
            agent_name: &resolution.agent,
            overrides: &overrides,
            start_path: self.start_path,
            signal: &stop.token,
        });
        Ok(started.await?.map(Rc::new))
    }
}

impl fmt::Debug for EarlyLauncher {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EarlyLauncher")
            .field("task_id", &self.task_id)
            .finish_non_exhaustive()
    }
}

/// `AutoSpawnForTaskOptions`
#[derive(Debug, Clone, Copy, Default)]
pub struct AutoSpawnOptions {
    /// The user asked for the agent, so the column need not start agents by itself.
    pub explicit_start: bool,
    pub start_path: Option<LaunchStartPath>,
}

#[derive(Clone)]
pub struct AutoSpawns {
    pub spawns: AgentSpawns,
    pub git: TaskGit,
    pub locks: Rc<dyn TaskLocks>,
    pub resumes: Rc<dyn ResumeControllers>,
}

/// The start of one task.
#[derive(Clone, Copy)]
struct Asked<'a> {
    project_id: &'a str,
    task_id: &'a str,
    title: &'a str,
    swimlane_id: &'a str,
    options: AutoSpawnOptions,
}

/// What a start that may go ahead works with.
struct Plan {
    task: Task,
    to_lane: Swimlane,
    project_path: String,
}

impl AutoSpawns {
    /// `autoSpawnForTask`. A start that fails is reported to the user, and is no error here.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub async fn start(
        &self,
        project_id: &str,
        task_id: &str,
        title: &str,
        swimlane_id: &str,
        options: AutoSpawnOptions,
    ) -> Result<(), Failure> {
        let asked = Asked {
            project_id,
            task_id,
            title,
            swimlane_id,
            options,
        };
        let project = self.spawns.engines.repos.projects.get(project_id)?;
        let name = project
            .map(|project| project.name)
            .filter(|name| !name.is_empty());
        match name {
            Some(name) => {
                with_project_log(ProjectLogTarget::new(&name, None), self.run(asked)).await;
            }
            None => self.run(asked).await,
        }
        Ok(())
    }

    async fn run(&self, asked: Asked<'_>) {
        let controller = AbortController::new();
        let registered = self.resumes.register(asked.task_id, &controller);
        if let Err(error) = Box::pin(self.start_or_fail(asked, controller.signal())).await {
            if is_abort(&*error) {
                tracing::info!(
                    "[auto-spawn] Aborted in-flight spawn for task {} (a suspend, reset, or newer resume took over)",
                    js::first_units(asked.task_id, 8)
                );
            } else {
                self.report_failure(asked, &error);
            }
        }
        drop(registered);
    }

    fn report_failure(&self, asked: Asked<'_>, error: &Failure) {
        tracing::error!("[auto-spawn] Failed: {error}");
        let agent = || -> Option<String> {
            let repos = self.spawns.repos_of(asked.project_id).ok()?;
            repos.tasks().get_by_id(asked.task_id).ok()??.agent_override
        };
        let agent = agent().unwrap_or_else(|| "default".to_owned());
        let facts = [("agent", agent.as_str()), ("reason", "auto_spawn")];
        let facts = facts.map(|(name, value)| (name.to_owned(), value.into()));
        self.spawns
            .usage
            .track_event("spawn_failed", Some(UmamiProps::from_iter(facts)));
        self.spawns.launches.preflight(PreflightFailure {
            cause: "auto_spawn",
            error: &**error,
            agent: Some(&agent),
            start_path: asked.options.start_path.unwrap_or(LaunchStartPath::Board),
            already_counted: true,
        });
    }

    /// `readAutoSpawnGates`: whether the task still waits in the column for an agent.
    fn gates(
        &self,
        asked: Asked<'_>,
        project_path: &str,
    ) -> Result<Option<(Task, Swimlane)>, Failure> {
        let (lane, task) = {
            let repos = self.spawns.repos_of(asked.project_id)?;
            let lane = repos.swimlanes().get_by_id(asked.swimlane_id)?;
            (lane, repos.tasks().get_by_id(asked.task_id)?)
        };
        let (Some(lane), Some(task)) = (lane, task) else {
            return Ok(None);
        };
        let short = js::first_units(&task.id, 8);
        if task.swimlane_id != asked.swimlane_id {
            tracing::info!("[auto-spawn] Task {short} left the column before its spawn - skipping");
            return Ok(None);
        }
        if self.spawns.sessions.find_live_by_task(&task.id).is_some() {
            tracing::info!("[auto-spawn] Task {short} already has a live session - skipping");
            return Ok(None);
        }
        let to_lane = self.spawns.lane_for(&task, &lane, Some(project_path));
        Ok(starts_agent(&to_lane, asked.options.explicit_start).then_some((task, to_lane)))
    }

    async fn start_or_fail(&self, asked: Asked<'_>, signal: &AbortSignal) -> Result<(), Failure> {
        let plan = {
            let _lock = self.locks.lock(asked.task_id).await;
            let project = self.spawns.engines.repos.projects.get(asked.project_id)?;
            let path = project.map(|project| project.path);
            let Some(project_path) = path.filter(|path| !path.is_empty()) else {
                return Ok(());
            };
            let Some((task, to_lane)) = self.gates(asked, &project_path)? else {
                return Ok(());
            };
            Plan {
                task,
                to_lane,
                project_path,
            }
        };
        let mut early = None;
        let started = Box::pin(self.start_plan(asked, plan, signal, &mut early)).await;
        if let Some(early) = early {
            early.discard().await;
        }
        self.spawns.progress.clear(asked.task_id);
        started
    }

    async fn start_plan(
        &self,
        asked: Asked<'_>,
        plan: Plan,
        signal: &AbortSignal,
        early: &mut EarlyStart,
    ) -> Result<(), Failure> {
        let Plan {
            task,
            to_lane,
            project_path,
        } = plan;
        let (project_id, options) = (asked.project_id, asked.options);
        let settings = &*self.spawns.engines.settings;
        let on_progress = self.spawns.progress.callback(asked.task_id);
        let launcher = EarlyLauncher {
            spawns: self.spawns.clone(),
            task_id: task.id.clone(),
            to_lane,
            settings_lane: SettingsLane::Destination,
            project_id: project_id.to_owned(),
            project_path: Some(project_path.clone()),
            explicit_start: options.explicit_start,
            start_path: options.start_path,
            signal: signal.clone(),
        };
        let mode = resolve_init_script_mode(settings, Some(&project_path), launcher.into_launch());
        let had_worktree = task
            .worktree_path
            .as_deref()
            .is_some_and(|path| !path.is_empty());
        let task = SharedTask::new(task.into());
        let stop = Stop::of(signal);
        let ensured = self
            .git
            .ensure_worktree(
                &task,
                &self.spawns.engines.repos.rows(project_id),
                Some(&project_path),
                EnsureOptions {
                    signal: Some(stop.token.clone()),
                    on_progress: Some(on_progress.clone()),
                    on_wait_progress: None,
                    project_id: Some(project_id.to_owned()),
                    init_script: mode.clone(),
                },
            )
            .await;
        match ensured {
            Ok(started) => *early = started,
            Err(error) => {
                return self.blocked(asked, &task, SpawnFailureStep::Worktree, error.into());
            }
        }
        let created = task
            .borrow()
            .worktree_path
            .clone()
            .filter(|_| !had_worktree);
        let setup_still_running = setup_still_running_for(
            settings,
            &*self.git.worktrees,
            Some(&project_path),
            mode.as_ref(),
            created.as_deref(),
        );
        let checkout = CheckoutOptions {
            signal: Some(stop.token.clone()),
            on_progress: Some(on_progress),
            on_wait_progress: None,
            project_id: Some(project_id.to_owned()),
        };
        let placed = task.borrow().clone();
        let checked_out = self
            .git
            .ensure_branch_checkout(&placed, Some(&project_path), &checkout)
            .await;
        if let Err(error) = checked_out {
            return self.blocked(asked, &task, SpawnFailureStep::Checkout, error.into());
        }

        let _lock = self.locks.lock(asked.task_id).await;
        if signal.is_aborted() {
            return Err(kangentic_agent_common::shared::abort_utils::AbortError.into());
        }
        let Some((task, to_lane)) = self.gates(asked, &project_path)? else {
            tracing::info!(
                "[auto-spawn] Task {}: a spawn gate changed during the git phase - skipping",
                js::first_units(asked.task_id, 8)
            );
            return Ok(());
        };
        let column = to_lane.name.clone();
        let request = SpawnRequest {
            signal: signal.clone(),
            explicit_start: options.explicit_start,
            start_path: options.start_path,
            early_agent: early.clone(),
            setup_still_running,
            ..SpawnRequest::new(project_id, Some(&project_path), task, to_lane)
        };
        Box::pin(self.spawns.spawn(request)).await?;
        tracing::info!(
            "[auto-spawn] Spawned agent for \"{}\" in {column}",
            asked.title
        );
        Ok(())
    }

    /// The worktree or the branch could not be had. The user hears of it.
    fn blocked(
        &self,
        asked: Asked<'_>,
        task: &SharedTask,
        step: SpawnFailureStep,
        error: Failure,
    ) -> Result<(), Failure> {
        if is_abort(&*error) {
            return Err(error);
        }
        if step == SpawnFailureStep::Worktree {
            tracing::error!("[auto-spawn] Worktree creation failed: {error}");
        } else {
            tracing::error!("[auto-spawn] Branch checkout failed: {error}");
        }
        self.git.notices.spawn_blocked(
            &task.borrow(),
            step,
            &*error,
            Some(asked.project_id),
            asked.options.start_path.unwrap_or(LaunchStartPath::Board),
        );
        Ok(())
    }
}

impl fmt::Debug for AutoSpawns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AutoSpawns").finish_non_exhaustive()
    }
}
