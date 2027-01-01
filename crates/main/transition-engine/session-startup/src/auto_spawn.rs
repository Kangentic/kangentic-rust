//! Starts an agent for each task that sits in a column that runs one, and has none.

use std::collections::HashSet;
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, join_all};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_db_repositories::{
    AppliedSettings, AutomationRunRepository, SessionRepository, SwimlaneRepository,
    TaskMoveRepository, TaskRepository,
};
use kangentic_remote_hosts::hosting::record_host::host_of_record;
use kangentic_shared_types::{
    SessionRecordStatus, StartBlockedReason, Swimlane, Task, TaskUpdateInput,
};
use kangentic_transition_engine::sessions::session_isolation::resolve_isolated_swimlane_id;
use kangentic_transition_engine::spawn::column_capacity::order_by_column_line;
use kangentic_transition_engine::spawn::column_strategy::{
    apply_profile_to_lane, find_task_profile,
};

use super::error::StartupError;
use super::missing_worktree::{demote_missing_worktree, folder_of, is_worktree_missing};
use super::outside::{
    PreflightCause, PreflightFailure, Recap, StartupParts, StartupProject, SuspendedPlaceholder,
};
use super::prepare::{PrepareInput, PrepareRefusal, PreparedSpawn, prepare_agent_spawn, short};
use super::timing::StartupTimer;
use kangentic_accounts::login::identity::filled;

/// The sessions that ended with the process that ran them, and their tasks.
#[derive(Debug, Clone, Default)]
pub struct LostSessionScope {
    pub task_ids: HashSet<String>,
    pub lost_session_ids: HashSet<String>,
}

/// A task that never had an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstAgent {
    pub task_id: String,
    pub title: String,
    pub swimlane_id: String,
}

/// Starts a task's first agent as a move on the board does.
pub type FirstAgentStarter = dyn Fn(FirstAgent) -> LocalBoxFuture<'static, Result<(), Caught>>;

#[derive(Default)]
pub struct AutoSpawnOptions<'a> {
    /// Only these tasks, after the process that runs the terminals ended.
    pub lost_scope: Option<&'a LostSessionScope>,
    /// Without it a task that never had an agent gets none.
    pub start_first_agent: Option<&'a FirstAgentStarter>,
}

struct Candidate {
    lane: Swimlane,
    task: Task,
}

struct SpawnInput {
    task: Task,
    isolated_swimlane_id: Option<String>,
    prepared: PreparedSpawn,
}

struct Pass<'a> {
    parts: &'a StartupParts,
    project: &'a StartupProject,
    lost_scope: Option<&'a LostSessionScope>,
}

/// What a look at the board found.
struct Found {
    candidates: Vec<Candidate>,
    first_agents: Vec<FirstAgentCandidate>,
}

struct FirstAgentCandidate {
    task: Task,
    swimlane_id: String,
}

/// `autoSpawnTasks`. It does nothing until it is awaited, which every caller of the original does at once.
///
/// # Errors
/// When the board, the settings or the shell cannot be read, or a task that stays paused cannot be shown. One whose
/// start fails is reported, and the rest go on.
pub async fn auto_spawn_tasks(
    parts: &StartupParts,
    project: &StartupProject,
    options: AutoSpawnOptions<'_>,
) -> Result<(), StartupError> {
    if parts.app.is_shutting_down() {
        return Ok(());
    }
    if options
        .lost_scope
        .is_some_and(|scope| scope.task_ids.is_empty())
    {
        return Ok(());
    }
    let pass = Pass {
        parts,
        project,
        lost_scope: options.lost_scope,
    };
    let clock = &*parts.clock;
    let timer = StartupTimer::start(
        clock,
        parts.is_packaged,
        "autoSpawnTasks",
        &project.id,
        "spawned",
    );
    let Some(found) = pass.look(options.start_first_agent.is_some())? else {
        timer.done(clock, 0);
        return Ok(());
    };
    if found.candidates.is_empty() {
        timer.done(clock, 0);
    } else {
        let inputs = pass.prepare_all(found.candidates).await?;
        if parts.app.is_shutting_down() {
            for input in &inputs {
                input.prepared.release(parts);
            }
            timer.done(clock, 0);
            return Ok(());
        }
        let spawned = pass.spawn_all(inputs).await?;
        if spawned > 0 {
            tracing::info!("[AUTO_SPAWN] Spawned {spawned} session(s) for tasks without agents");
        }
        timer.done(clock, spawned);
    }
    if let Some(start) = options.start_first_agent {
        pass.hand_off(&found.first_agents, start).await;
    }
    Ok(())
}

impl Pass<'_> {
    fn has_session(&self, task_id: &str) -> bool {
        let sessions = &self.parts.sessions;
        match self.lost_scope {
            Some(scope) => sessions.sessions().iter().any(|session| {
                session.task_id == task_id && !scope.lost_session_ids.contains(&session.id)
            }),
            None => sessions.has_session_for_task(task_id),
        }
    }

    /// `None` when no column runs an agent.
    fn look(&self, starts_first_agents: bool) -> Result<Option<Found>, StartupError> {
        let rows = &self.parts.rows;
        let lanes =
            rows.read(|connection, stamps| SwimlaneRepository::new(connection, stamps).list_all())?;
        let some_profile_enables = |lane: &Swimlane| {
            let entry =
                |columns: &indexmap::IndexMap<_, kangentic_shared_types::BoardProfileEntry>| {
                    columns
                        .get(&lane.id)
                        .is_some_and(|entry| entry.auto_spawn == Some(true))
                };
            self.project
                .profiles
                .iter()
                .any(|profile| entry(&profile.columns))
        };
        let scanned: Vec<&Swimlane> = lanes
            .iter()
            .filter(|lane| lane.auto_spawn || some_profile_enables(lane))
            .filter(|lane| !never_auto_spawns(lane))
            .collect();
        if scanned.is_empty() {
            return Ok(None);
        }
        let mut found = Found {
            candidates: Vec::new(),
            first_agents: Vec::new(),
        };
        for lane in scanned {
            let tasks = rows.read(|connection, stamps| {
                TaskRepository::new(connection, stamps).list(Some(&lane.id))
            })?;
            for task in tasks {
                self.look_at(&lanes, lane, task, starts_first_agents, &mut found);
            }
        }
        Ok(Some(found))
    }

    fn look_at(
        &self,
        lanes: &[Swimlane],
        lane: &Swimlane,
        task: Task,
        starts_first_agents: bool,
        found: &mut Found,
    ) {
        if self
            .lost_scope
            .is_some_and(|scope| !scope.task_ids.contains(&task.id))
            || self.has_session(&task.id)
        {
            return;
        }
        let profile = find_task_profile(
            &self.project.profiles,
            task.profile_id.as_deref(),
            Some(&task.id),
        );
        let task_lane = apply_profile_to_lane(Some(lane), profile, Some(lanes));
        let task_lane = task_lane.map_or_else(|| lane.clone(), std::borrow::Cow::into_owned);
        if !task_lane.auto_spawn {
            return;
        }
        let task_id = &task.id;
        if self.parts.app.is_board_spawn_in_flight(task_id) {
            tracing::info!(
                "[AUTO_SPAWN] Skipped task {task_id}: a move or a resume is working on it, and starts its agent"
            );
            return;
        }
        if self.lost_scope.is_none()
            && self
                .parts
                .workflows
                .is_task_held_by_pause(&task, &self.project.id)
        {
            tracing::info!(
                "[AUTO_SPAWN] Skipped task {task_id}: its workflow is paused, and the workflow's Resume starts its agent"
            );
            return;
        }
        match self.wants(&task, lane, starts_first_agents) {
            Ok(Wants::Nothing) => {}
            Ok(Wants::FirstAgent) => found.first_agents.push(FirstAgentCandidate {
                swimlane_id: lane.id.clone(),
                task,
            }),
            Ok(Wants::NewAgent) => found.candidates.push(Candidate {
                lane: task_lane,
                task,
            }),
            Err(error) => {
                tracing::error!("[AUTO_SPAWN] Discovery failed for task {task_id}: {error}");
                self.report(PreflightCause::Discovery, &error);
            }
        }
    }

    fn wants(
        &self,
        task: &Task,
        lane: &Swimlane,
        starts_first_agents: bool,
    ) -> Result<Wants, StartupError> {
        let task_id = &task.id;
        let rows = &self.parts.rows;
        let latest = rows.sessions(|sessions| sessions.get_latest_for_task(task_id))?;
        if let Some(latest) = latest {
            if self.lost_scope.is_none()
                && latest.status == SessionRecordStatus::Running
                && host_of_record(latest.cli_target.as_deref()).is_some()
            {
                tracing::info!(
                    "[AUTO_SPAWN] Skipped task {task_id}: its agent is still running on its host and has not been taken back yet"
                );
                return Ok(Wants::Nothing);
            }
            return Ok(Wants::NewAgent);
        }
        if !starts_first_agents {
            tracing::info!(
                "[AUTO_SPAWN] Skipped task {task_id}: it never had an agent, and this pass starts none through the board path"
            );
            return Ok(Wants::Nothing);
        }
        let ran_already = rows.read(|connection, stamps| {
            let since = TaskMoveRepository::new(connection).visit_started_at(task_id, &lane.id)?;
            let runs = AutomationRunRepository::new(connection, stamps);
            runs.has_enter_run_since(task_id, &lane.id, since.as_deref())
        })?;
        if ran_already {
            tracing::warn!(
                "[AUTO_SPAWN] Skipped task {task_id}: it never had an agent, but its column's enter automations already ran this visit, so its agent failed to start. Leaving it alone so they do not run again."
            );
            return Ok(Wants::Nothing);
        }
        Ok(Wants::FirstAgent)
    }

    fn report(&self, cause: PreflightCause, error: &StartupError) {
        self.parts.app.report_preflight_failure(PreflightFailure {
            cause,
            error: Some(error.caught()),
            agent: None,
            agent_cli_version: None,
        });
    }

    fn placeholder(
        &self,
        task_id: &str,
        cwd: &str,
        reason: Option<StartBlockedReason>,
    ) -> Result<(), StartupError> {
        self.parts
            .sessions
            .register_suspended_placeholder(SuspendedPlaceholder {
                task_id: task_id.to_owned(),
                project_id: self.project.id.clone(),
                cwd: cwd.to_owned(),
                start_blocked_reason: reason.map(Into::into),
                suspended_by: None,
            })?;
        Ok(())
    }

    async fn prepare_all(
        &self,
        candidates: Vec<Candidate>,
    ) -> Result<Vec<SpawnInput>, StartupError> {
        let parts = self.parts;
        let shell = parts.sessions.shell().await?;
        let config = parts.settings.effective(&self.project.path)?;
        let held = parts
            .rows
            .sessions(|sessions| sessions.get_held_paused_task_ids())?;
        let recap = (parts.recap_of_project)(&self.project.id);
        let mut inputs = Vec::new();
        for Candidate { lane, mut task } in candidates {
            if self.has_session(&task.id) {
                continue;
            }
            if held.contains(&task.id) {
                self.placeholder(&task.id, folder_of(&task, &self.project.path), None)?;
                continue;
            }
            let prepared = self
                .prepare(&lane, &mut task, &shell, &config, &recap)
                .await;
            match prepared {
                Ok(None) => {}
                Ok(Some(prepared)) => inputs.push(SpawnInput {
                    isolated_swimlane_id: resolve_isolated_swimlane_id(Some(&lane))
                        .map(str::to_owned),
                    prepared: *prepared,
                    task,
                }),
                Err(error) => {
                    tracing::error!(
                        "[AUTO_SPAWN] Preparation failed for task {}: {error}",
                        task.id
                    );
                    self.report(PreflightCause::Prepare, &error);
                }
            }
        }
        Ok(inputs)
    }

    async fn prepare(
        &self,
        lane: &Swimlane,
        task: &mut Task,
        shell: &str,
        config: &kangentic_shared_types::AppConfig,
        recap: &Recap,
    ) -> Result<Option<Box<PreparedSpawn>>, StartupError> {
        let (parts, project) = (self.parts, self.project);
        let mut cwd = folder_of(task, &project.path).to_owned();
        if is_worktree_missing(&*parts.disk.files, task) {
            let can_recreate = parts.can_recreate_unless_changed(project, task, Some(lane), config);
            let Some(can_recreate) = can_recreate.await? else {
                tracing::info!(
                    "[AUTO_SPAWN] Worktree missing for task {}, which changed meanwhile -- leaving it as it is",
                    task.id
                );
                return Ok(None);
            };
            if can_recreate {
                tracing::info!(
                    "[AUTO_SPAWN] Worktree missing for task {} -- leaving it not running for Resume to recreate",
                    task.id
                );
                self.placeholder(&task.id, &cwd, Some(StartBlockedReason::WorktreeMissing))?;
                return Ok(None);
            }
            tracing::info!(
                "[AUTO_SPAWN] Worktree missing for task {} -- falling back to project path",
                task.id
            );
            demote_missing_worktree(&*parts.worktrees, &*parts.rows, task, &project.path).await?;
            cwd.clone_from(&project.path);
        }
        if !parts.exists(&cwd) {
            tracing::info!(
                "[AUTO_SPAWN] CWD {cwd} missing -- skipping task {}",
                task.id
            );
            return Ok(None);
        }
        if parts.worktrees.is_taken(&cwd, task).await? {
            let is_left = self.leave_not_running(task, &cwd).await?;
            let left = if is_left {
                "left not running"
            } else {
                "left as it is, since it changed meanwhile"
            };
            tracing::warn!(
                "[AUTO_SPAWN] Worktree {cwd} on its host is not task {}'s. The task is {left}",
                task.id
            );
            return Ok(None);
        }
        let input = PrepareInput {
            task,
            swimlane: Some(lane),
            cwd: &cwd,
            project,
            config,
            shell,
            resume: None,
            recap,
            board_default_base_branch: None,
            has_session_record: true,
        };
        let task_id = input.task.id.clone();
        match prepare_agent_spawn(parts, input).await? {
            Ok(prepared) => Ok(Some(prepared)),
            Err(PrepareRefusal::UnknownAgent) => {
                tracing::warn!(
                    "[AUTO_SPAWN] Unknown agent for task {} -- skipping",
                    short(&task_id)
                );
                Ok(None)
            }
            Err(PrepareRefusal::CliNotFound | PrepareRefusal::OwedPromptTyped) => {
                tracing::warn!(
                    "[AUTO_SPAWN] CLI not found for task {} -- skipping",
                    short(&task_id)
                );
                Ok(None)
            }
        }
    }

    /// Whether the task still is as it was when it was looked at, and nobody else starts its agent.
    fn is_unchanged(&self, task: &Task, cwd: &str) -> Result<bool, StartupError> {
        let current = self.parts.rows.read(|connection, stamps| {
            TaskRepository::new(connection, stamps).get_by_id(&task.id)
        })?;
        let is_same = current.is_some_and(|current| {
            current.swimlane_id == task.swimlane_id
                && current.session_id == task.session_id
                && folder_of(&current, &self.project.path) == cwd
        });
        Ok(is_same)
    }

    fn is_taken_meanwhile(&self, task_id: &str) -> bool {
        self.has_session(task_id) || self.parts.app.is_board_spawn_in_flight(task_id)
    }

    async fn leave_not_running(&self, task: &Task, cwd: &str) -> Result<bool, StartupError> {
        let _lock = self.parts.app.lock_task(&task.id).await;
        if !self.is_unchanged(task, cwd)? || self.is_taken_meanwhile(&task.id) {
            return Ok(false);
        }
        self.placeholder(&task.id, cwd, Some(StartBlockedReason::WorktreeTaken))?;
        Ok(true)
    }

    /// Answers how many started.
    async fn spawn_all(&self, inputs: Vec<SpawnInput>) -> Result<usize, StartupError> {
        let inputs: Vec<Rc<SpawnInput>> = inputs.into_iter().map(Rc::new).collect();
        let capped = self.parts.rows.read(|connection, stamps| {
            TaskRepository::new(connection, stamps).list_capped_column_tasks()
        })?;
        let in_line =
            order_by_column_line(inputs.clone(), &capped, |input| &input.task.id, |_| false);
        let results = join_all(in_line.iter().map(|input| self.spawn(input))).await;
        let mut spawned = 0;
        // Kept from the original: the results are in the order of the line, and the inputs are not. When the line changed
        // the order, a failed start is told as that of another task.
        for (result, input) in results.into_iter().zip(&inputs) {
            match result {
                Ok(true) => spawned += 1,
                Ok(false) => {}
                Err(error) if error.is_abort() => tracing::info!(
                    "[AUTO_SPAWN] Spawn cancelled for task {}: the session was ended while it spawned",
                    input.task.id
                ),
                Err(error) => {
                    tracing::error!(
                        "[AUTO_SPAWN] Spawn failed for task {}: {error}",
                        input.task.id
                    );
                    self.parts.app.report_preflight_failure(PreflightFailure {
                        cause: PreflightCause::Spawn,
                        error: Some(error.caught()),
                        agent: Some(input.prepared.adapter.name().to_owned()),
                        agent_cli_version: input.prepared.agent_cli_version.clone(),
                    });
                }
            }
        }
        Ok(spawned)
    }

    /// Whether it started one.
    async fn spawn(&self, input: &SpawnInput) -> Result<bool, StartupError> {
        let _lock = self.parts.app.lock_task(&input.task.id).await;
        let is_unchanged = match self.is_unchanged(&input.task, &input.prepared.cwd) {
            Ok(is_unchanged) => is_unchanged,
            Err(error) => {
                input.prepared.release(self.parts);
                return Err(error);
            }
        };
        if !is_unchanged
            || !self.parts.exists(&input.prepared.cwd)
            || self.is_taken_meanwhile(&input.task.id)
        {
            tracing::info!(
                "[AUTO_SPAWN] Skipped task {}: it changed while its spawn was prepared",
                input.task.id
            );
            input.prepared.release(self.parts);
            return Ok(false);
        }
        let (parts, prepared, task_id) = (self.parts, &input.prepared, &input.task.id);
        let track = input.isolated_swimlane_id.as_deref();
        let now = parts.stamps.now();
        let request = prepared.request(&self.project.id, task_id, track);
        let started = parts.sessions.spawn(request).await?;
        parts.rows.read(|connection, stamps| {
            TaskRepository::new(connection, stamps).update(TaskUpdateInput {
                session_id: Some(Some(started.id.clone())),
                agent: Some(Some(prepared.agent.clone())),
                ..TaskUpdateInput::no_change(task_id)
            })?;
            let sessions = SessionRepository::new(connection, stamps);
            sessions.insert(prepared.row(&started, task_id, track, now))?;
            if prepared.never_ran(&started) {
                sessions.mark_agent_never_ran(&started.id)?;
            }
            Ok(())
        })?;
        parts.sessions.reannounce_open_turn(&started.id)?;
        parts.rows.sessions(|sessions| {
            let applied = AppliedSettings {
                model: Some(prepared.applied_model.as_deref()),
                effort: Some(prepared.applied_effort.as_deref()),
            };
            sessions.update_applied_settings(&started.id, applied)
        })?;
        Ok(true)
    }

    async fn hand_off(&self, first_agents: &[FirstAgentCandidate], start: &FirstAgentStarter) {
        let mut handed_off = 0;
        for FirstAgentCandidate { task, swimlane_id } in first_agents {
            if self.parts.app.is_shutting_down() {
                return;
            }
            if self.parts.app.is_board_spawn_in_flight(&task.id) {
                tracing::info!(
                    "[AUTO_SPAWN] Skipped task {}: a move or a resume took it before its first agent started",
                    task.id
                );
                continue;
            }
            match self.start_first_agent(task, swimlane_id, start).await {
                Ok(()) => handed_off += 1,
                Err(error) => {
                    tracing::error!(
                        "[AUTO_SPAWN] First agent failed for task {}: {error}",
                        task.id
                    );
                    self.report(PreflightCause::FirstAgent, &error);
                }
            }
        }
        if handed_off > 0 {
            tracing::info!(
                "[AUTO_SPAWN] Handed {handed_off} task(s) with no agent history to the board path"
            );
        }
    }

    async fn start_first_agent(
        &self,
        task: &Task,
        swimlane_id: &str,
        start: &FirstAgentStarter,
    ) -> Result<(), StartupError> {
        if filled(task.session_id.as_deref()).is_some() {
            self.clear_stale_session_pointer(&task.id).await?;
        }
        start(FirstAgent {
            task_id: task.id.clone(),
            title: task.title.clone(),
            swimlane_id: swimlane_id.to_owned(),
        })
        .await?;
        Ok(())
    }

    async fn clear_stale_session_pointer(&self, task_id: &str) -> Result<(), StartupError> {
        let _lock = self.parts.app.lock_task(task_id).await;
        let has_session = || self.parts.sessions.has_session_for_task(task_id);
        self.parts.rows.read(|connection, stamps| {
            let tasks = TaskRepository::new(connection, stamps);
            let current = tasks.get_by_id(task_id)?;
            if filled(current.as_ref().and_then(|task| task.session_id.as_deref())).is_none() {
                return Ok(());
            }
            let sessions = SessionRepository::new(connection, stamps);
            if has_session() || sessions.get_latest_for_task(task_id)?.is_some() {
                return Ok(());
            }
            tracing::info!(
                "[AUTO_SPAWN] Cleared the session pointer of task {task_id}: no record or session backs it"
            );
            tasks.update(TaskUpdateInput {
                session_id: Some(None),
                ..TaskUpdateInput::no_change(task_id)
            })?;
            Ok(())
        })?;
        Ok(())
    }
}

enum Wants {
    Nothing,
    NewAgent,
    FirstAgent,
}

/// `NEVER_AUTO_SPAWN_ROLES.has(lane.role)`
pub(super) fn never_auto_spawns(lane: &Swimlane) -> bool {
    let role = lane.role.as_ref().and_then(|role| role.known());
    role.is_some_and(kangentic_shared_types::SwimlaneRole::never_auto_spawns)
}
