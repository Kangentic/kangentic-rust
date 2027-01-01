//! `auto-spawn-reconcile.ts`: a column that begins to start agents, or stops doing so, and the tasks that are in it.

use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_automations::turn_end::TurnEndPasses;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::{AutoSpawnOptions, AutoSpawns};
use kangentic_ipc_task_lifecycle::app::TaskLocks;
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_shared_domain::js;
use kangentic_shared_types::{OrUnknown, SessionStatus, SuspendedBy, SwimlaneRole};
use kangentic_transition_engine::messages::terminal_submit_scheduler::TerminalSubmitScheduler;

use crate::app::{Background, Failure, HANDLER_STEP, Reports, RestartedSessions};
use crate::register_all::detached::detach;
use crate::register_all::send_to_renderer::Renderer;
use crate::sessions::session_reconcile::{SessionReconcile, session_of};
use crate::tasks::strategy_propagation::{StrategyChange, resync_sessions};

/// `AutoSpawnReconcileSpawn`: a task that gets an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedSpawn {
    pub task_id: String,
    pub task_title: String,
    pub swimlane_id: String,
    /// The column or profile that was edited.
    pub source_name: String,
}

/// `AutoSpawnReconcileSuspend`: a task whose agent is paused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedSuspend {
    pub task_id: String,
    /// The session it had when this was planned.
    pub session_id: String,
    /// A task that left this column since is left alone.
    pub swimlane_id: String,
    pub source_name: String,
}

/// `AutoSpawnReconcilePlan`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoSpawnPlan {
    pub to_spawn: Vec<PlannedSpawn>,
    pub to_suspend: Vec<PlannedSuspend>,
}

fn flips_auto_spawn(change: &StrategyChange) -> bool {
    let both = change.before.as_ref().zip(change.after.as_ref());
    both.is_some_and(|(before, after)| before.auto_spawn != after.auto_spawn)
}

/// `planAutoSpawnReconcile`: which tasks a change starts and stops. A paused task stays paused, and one that has a
/// session keeps it.
#[must_use]
pub fn plan_auto_spawn_reconcile(
    changes: &[StrategyChange],
    is_held: impl Fn(&str) -> bool,
    has_session: impl Fn(&str) -> bool,
) -> AutoSpawnPlan {
    let mut plan = AutoSpawnPlan::default();
    for change in changes.iter().filter(|change| flips_auto_spawn(change)) {
        let Some(after) = &change.after else { continue };
        let task = &change.task;
        if !after.auto_spawn {
            if let Some(session_id) = session_of(task) {
                plan.to_suspend.push(PlannedSuspend {
                    task_id: task.id.clone(),
                    session_id: session_id.to_owned(),
                    swimlane_id: task.swimlane_id.clone(),
                    source_name: change.source_name.clone(),
                });
            }
            continue;
        }
        let role = after.role.as_ref().and_then(OrUnknown::known);
        let runs_no_agent = role.is_some_and(SwimlaneRole::never_auto_spawns);
        if runs_no_agent || is_held(&task.id) || has_session(&task.id) {
            continue;
        }
        plan.to_spawn.push(PlannedSpawn {
            task_id: task.id.clone(),
            task_title: task.title.clone(),
            swimlane_id: task.swimlane_id.clone(),
            source_name: change.source_name.clone(),
        });
    }
    plan
}

/// `autoSpawnForTask`
pub trait TaskStarts {
    fn start(
        &self,
        project_id: &str,
        spawn: &PlannedSpawn,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

impl TaskStarts for AutoSpawns {
    fn start(
        &self,
        project_id: &str,
        spawn: &PlannedSpawn,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (starts, project_id, spawn) = (self.clone(), project_id.to_owned(), spawn.clone());
        Box::pin(async move {
            let PlannedSpawn {
                task_id,
                task_title,
                swimlane_id,
                ..
            } = &spawn;
            let options = AutoSpawnOptions::default();
            Self::start(
                &starts,
                &project_id,
                task_id,
                task_title,
                swimlane_id,
                options,
            )
            .await
        })
    }
}

/// What typed messages of a task are dropped with.
pub trait TypedMessages {
    /// `terminalSubmitScheduler.cancel`
    fn cancel(&self, task_id: &str);
}

impl TypedMessages for TerminalSubmitScheduler {
    fn cancel(&self, task_id: &str) {
        Self::cancel(self, task_id);
    }
}

/// What a changed column asks of the app.
#[derive(Clone)]
pub struct AutoSpawnReconcile {
    pub sessions: Rc<dyn RestartedSessions>,
    pub repos: ProjectRepos,
    pub reconcile: SessionReconcile,
    pub locks: Rc<dyn TaskLocks>,
    pub starts: Rc<dyn TaskStarts>,
    pub typed: Rc<dyn TypedMessages>,
    pub passes: Rc<TurnEndPasses>,
    pub window: Rc<dyn Renderer>,
    pub reports: Rc<dyn Reports>,
    pub background: Rc<dyn Background>,
}

impl AutoSpawnReconcile {
    /// `reconcileAutoSpawnChange`: starts and stops the agents of the tasks that are in an edited column. Nobody
    /// waits for it.
    ///
    /// # Errors
    /// When the project's sessions cannot be read.
    pub fn reconcile(
        &self,
        project_id: Option<&str>,
        label: &str,
        changes: &[StrategyChange],
    ) -> Result<(), Failure> {
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return Ok(());
        };
        if !changes.iter().any(flips_auto_spawn) {
            return Ok(());
        }
        let repos = self.repos.of(Some(project_id))?;
        // One that ended stays in the list, and its task can have a new one.
        let occupied: HashSet<String> = self
            .sessions
            .list()
            .into_iter()
            .filter(|session| {
                session.project_id == project_id && session.status != SessionStatus::Exited
            })
            .map(|session| session.task_id)
            .collect();
        let held = repos.sessions().get_held_paused_task_ids()?;
        drop(repos);
        let plan =
            plan_auto_spawn_reconcile(changes, |id| held.contains(id), |id| occupied.contains(id));
        if plan == AutoSpawnPlan::default() {
            return Ok(());
        }
        let (app, project_id, label) = (self.clone(), project_id.to_owned(), label.to_owned());
        detach(&*self.background, async move {
            app.carry_out(&project_id, &label, &plan).await;
        });
        Ok(())
    }

    fn report(&self, error: &Failure, step: &'static str) {
        let tags = [("area", "auto_spawn"), ("step", step)];
        self.reports.report(HANDLER_STEP, &**error, &tags, &[]);
    }

    async fn carry_out(&self, project_id: &str, label: &str, plan: &AutoSpawnPlan) {
        for entry in &plan.to_suspend {
            let (task, source) = (js::first_units(&entry.task_id, 8), &entry.source_name);
            match self.suspend(project_id, entry).await {
                Ok(false) => {}
                Ok(true) => tracing::info!(
                    "[{label}] Suspended session for task {task} (auto-spawn turned off on \"{source}\")"
                ),
                Err(error) => {
                    self.report(&error, "toggle_suspend");
                    tracing::warn!(
                        "[{label}] Could not suspend session for task {task} after auto-spawn was turned off on \
                         \"{source}\": {error}"
                    );
                }
            }
        }
        // One after the other, because each may check out a worktree.
        for entry in &plan.to_spawn {
            if let Err(error) = self.starts.start(project_id, entry).await {
                self.report(&error, "toggle_spawn");
                tracing::warn!(
                    "[{label}] Could not spawn agent for task {} after auto-spawn was turned on for \"{}\": \
                     {error}",
                    js::first_units(&entry.task_id, 8),
                    entry.source_name
                );
            }
        }
        resync_sessions(&*self.window, project_id);
    }

    /// Whether it was paused.
    async fn suspend(&self, project_id: &str, entry: &PlannedSuspend) -> Result<bool, Failure> {
        let task_id = &*entry.task_id;
        // There will be no agent to type into.
        self.typed.cancel(task_id);
        self.passes.supersede_deliveries(task_id);
        let _held = self.locks.lock(task_id).await;
        let task = self
            .repos
            .of(Some(project_id))?
            .tasks()
            .get_by_id(task_id)?;
        if task.is_none_or(|task| task.swimlane_id != entry.swimlane_id) {
            return Ok(false);
        }
        let reconciled = self
            .reconcile
            .reconcile_task_session_ref(project_id, task_id)?;
        let Some(live) = reconciled.live_session else {
            return Ok(false);
        };
        // By the system, so that a later move may start it again.
        self.reconcile
            .apply_suspend_db_writes(project_id, task_id, SuspendedBy::System)?;
        self.sessions.suspend(&live.id, None).await?;
        Ok(true)
    }
}

impl fmt::Debug for AutoSpawnReconcile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AutoSpawnReconcile")
            .finish_non_exhaustive()
    }
}
