//! Goes on with the sessions that a quit, a crash or a lost process cut off.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::{Either, join_all, select};
use futures_util::pin_mut;
use indexmap::IndexMap;
use kangentic_config::databases::recorded_pty_grid;
use kangentic_db_repositories::{
    AppliedSettings, OwedMessage, RepositoryError, SessionInput, SessionRepository,
    SwimlaneRepository, TaskRepository,
};
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::report::Reporter;
use kangentic_remote_hosts::sessions::rejoin_sessions::{
    RecordAdopter, RecordAdopterHost, RejoinDeps, RejoinOutcome, SnapshotOfHost,
    rejoin_running_remote_sessions,
};
use kangentic_remote_hosts::sessions::remote_launch::RemoteLaunchResolver;
use kangentic_shared_content::automations::manifest::can_task_run_automations;
use kangentic_shared_domain::sessions::RESUME_HIDDEN_ROLES;
use kangentic_shared_types::{
    AppConfig, ConversationExpiredNotice, OrUnknown, SessionRecord, SessionRecordStatus,
    SessionResumer, SessionStatus, SpawnSessionInputRestoredGrid, StartBlockedReason, SuspendedBy,
    Swimlane, Task, TaskUpdateInput, WorkflowState,
};
use kangentic_transition_engine::messages::owed_messages::owed_messages_of;
use kangentic_transition_engine::messages::owed_queued_prompt::owed_queued_prompt_of;
use kangentic_transition_engine::resume::held_pause::is_held_pause;
use kangentic_transition_engine::sessions::session_isolation::resolve_isolated_swimlane_id;
use kangentic_transition_engine::sessions::session_lifecycle::SessionRows;
use kangentic_transition_engine::spawn::column_capacity::order_by_column_line;
use kangentic_transition_engine::spawn::column_strategy::{
    apply_profile_to_lane, find_task_profile,
};
use kangentic_transition_engine::spawn::spawn_intent::is_resume_eligible;
use kangentic_transition_engine::transition_engine::StartOverReason;
use tokio::sync::{mpsc, oneshot};

use super::auto_spawn::never_auto_spawns;
use super::error::StartupError;
use super::missing_worktree::{demote_missing_worktree, is_worktree_missing};
use super::outside::{
    PreflightCause, PreflightFailure, Recap, StartupParts, StartupProject, SuspendedPlaceholder,
};
use super::prepare::{
    PrepareInput, PrepareRefusal, PreparedSpawn, StartupResume, prepare_agent_spawn, short,
};
use super::timing::StartupTimer;
use kangentic_accounts::login::identity::filled;

/// A message of the column that went out with the command line of a resume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwedPromptReplay {
    pub project_id: String,
    pub task_id: String,
    pub session_id: String,
    pub prompt: String,
}

/// Messages that the session before it never got.
#[derive(Debug, Clone, PartialEq)]
pub struct MessagesOwed {
    pub project_id: String,
    pub task_id: String,
    pub session_id: String,
    pub messages: Vec<OwedMessage>,
}

/// How the agents that still run on a host are taken back.
pub struct RemoteRejoin {
    pub snapshot: SnapshotOfHost,
    pub host: Arc<dyn RecordAdopterHost>,
    pub resolver: Option<RemoteLaunchResolver>,
    pub reporter: Arc<dyn Reporter>,
}

#[derive(Default)]
pub struct ResumeSuspendedOptions<'a> {
    /// Only these records, after the process that runs the terminals ended.
    pub only_session_ids: Option<&'a HashSet<String>>,
    pub on_conversation_expired: Option<&'a dyn Fn(ConversationExpiredNotice)>,
    pub board_default_base_branch: Option<&'a str>,
    pub rejoin_remote: Option<&'a RemoteRejoin>,
    /// Resumes [`only_session_ids`](Self::only_session_ids) whatever the settings say, and also in a column that starts
    /// no agent by itself. To Do and Done never run one.
    pub resume_regardless: bool,
    pub on_owed_prompt_replayed: Option<&'a dyn Fn(OwedPromptReplay)>,
    pub on_messages_owed: Option<&'a dyn Fn(MessagesOwed)>,
}

/// A task has one session on its main track, and one on each column that keeps its own.
type TrackKey = (String, Option<String>);

fn track_of(record: &SessionRecord) -> TrackKey {
    (record.task_id.clone(), record.isolated_swimlane_id.clone())
}

struct Interrupted {
    record: SessionRecord,
    task: Task,
}

struct SpawnInput {
    record: SessionRecord,
    task: Task,
    prepared: PreparedSpawn,
}

/// What came of the agents on the hosts.
#[derive(Default)]
struct TakenBack {
    keep_running: HashSet<String>,
    held_task_ids: HashSet<String>,
    track_starts: HashMap<TrackKey, String>,
}

/// `resumeSuspendedSessions`. It does nothing until it is awaited, which every caller of the original does at once.
///
/// # Errors
/// When the board, the settings or the shell cannot be read, or a session that stays paused cannot be shown. One whose
/// start fails is reported, and the rest go on.
pub async fn resume_suspended_sessions(
    parts: &StartupParts,
    project: &StartupProject,
    options: ResumeSuspendedOptions<'_>,
) -> Result<(), StartupError> {
    let is_regardless = options.resume_regardless && options.only_session_ids.is_some();
    if parts.app.is_shutting_down() {
        return Ok(());
    }
    let clock = &*parts.clock;
    let timer = StartupTimer::start(
        clock,
        parts.is_packaged,
        "resumeSuspendedSessions",
        &project.id,
        "resumed",
    );
    let taken_back = match options
        .rejoin_remote
        .filter(|_| options.only_session_ids.is_none())
    {
        Some(rejoin) => take_back(parts, project, rejoin).await?,
        None => TakenBack::default(),
    };
    let live = parts.sessions.sessions().into_iter();
    let live = live.filter(|session| {
        matches!(
            session.status,
            SessionStatus::Running | SessionStatus::Queued
        )
    });
    let (live_task_ids, live_ids): (HashSet<String>, HashSet<String>) =
        live.map(|session| (session.task_id, session.id)).unzip();
    if options.only_session_ids.is_none() {
        parts.rows.read(|connection, _| {
            let mut sweep = parts.interval_sweep.borrow_mut();
            sweep.run(&project.id, connection, &live_ids, &parts.time_zone);
            Ok(())
        })?;
        parts.rows.sessions(|sessions| {
            if live_task_ids.is_empty() && taken_back.keep_running.is_empty() {
                sessions.mark_all_running_as_orphaned()
            } else {
                sessions
                    .mark_running_as_orphaned_excluding(&live_task_ids, &taken_back.keep_running)
            }
        })?;
    }
    let records = gather(parts, options.only_session_ids, &taken_back)?;
    if records.is_empty() {
        timer.done(clock, 0);
        return Ok(());
    }
    let (lanes, tasks) = parts.rows.read(|connection, stamps| {
        let lanes = SwimlaneRepository::new(connection, stamps).list_all()?;
        let tasks = TaskRepository::new(connection, stamps).list(None)?;
        Ok((lanes, tasks))
    })?;
    let pass = Pass {
        parts,
        project,
        options,
        lanes,
        is_regardless,
        live_task_ids,
        skipped: Cell::new(0),
    };
    let tasks: HashMap<String, Task> = tasks
        .into_iter()
        .map(|task| (task.id.clone(), task))
        .collect();
    let record_count = records.len();
    let latest = pass.latest_of_each_track(records)?;
    let to_recover = pass.on_target_track(latest, &tasks)?;
    let recover_count = to_recover.len();
    let to_process = pass.choose(to_recover, &tasks)?;
    if to_process.is_empty() {
        let skipped = pass.skipped.get();
        if skipped > 0 {
            tracing::info!(
                "[SESSION_RECOVERY] Skipped {skipped} of {recover_count} task(s) -- non-auto-spawn columns, deleted, held paused, or auto-resume disabled"
            );
        }
        timer.done(clock, 0);
        return Ok(());
    }
    let inputs = pass.prepare_all(to_process).await?;
    if parts.app.is_shutting_down() {
        for input in &inputs {
            input.prepared.release(parts);
        }
        timer.done(clock, 0);
        return Ok(());
    }
    let recovered = pass.spawn_all(inputs).await?;
    let skipped = pass.skipped.get();
    if recovered > 0 || skipped > 0 {
        tracing::info!(
            "[SESSION_RECOVERY] Resumed {recovered}, skipped {skipped} (of {recover_count} unique tasks, {record_count} total records)"
        );
    }
    timer.done(clock, recovered);
    Ok(())
}

/// Asks the hosts for the agents that still run there.
async fn take_back(
    parts: &StartupParts,
    project: &StartupProject,
    rejoin: &RemoteRejoin,
) -> Result<TakenBack, StartupError> {
    let running = parts
        .rows
        .sessions(|sessions| sessions.get_running_remote())?;
    if running.is_empty() {
        return Ok(TakenBack::default());
    }
    let lanes = parts
        .rows
        .read(|connection, stamps| SwimlaneRepository::new(connection, stamps).list_all())?;
    let may_adopt = |record: &SessionRecord| -> Result<bool, RepositoryError> {
        let task = parts.rows.read(|connection, stamps| {
            TaskRepository::new(connection, stamps).get_by_id(&record.task_id)
        })?;
        Ok(task.is_some_and(|task| {
            let lane = lanes.iter().find(|lane| lane.id == task.swimlane_id);
            filled(task.archived_at.as_deref()).is_none() && !lane.is_some_and(never_auto_spawns)
        }))
    };
    // The hosts answer on any thread, and the rows are read on this one. So each record comes here to be asked about.
    let (ask, mut asked) =
        mpsc::unbounded_channel::<(SessionRecord, oneshot::Sender<Result<bool, HostError>>)>();
    let adopter = RecordAdopter {
        host: Arc::clone(&rejoin.host),
        resolver: rejoin.resolver.clone(),
        platform: parts.platform(),
        project_id: project.id.clone(),
        project_path: project.path.clone(),
    };
    let deps = RejoinDeps {
        snapshot: Arc::clone(&rejoin.snapshot),
        adopt: Arc::new(move |record| {
            let (ask, adopter) = (ask.clone(), adopter.clone());
            Box::pin(async move {
                let (answer, may_adopt) = oneshot::channel();
                // Both ends live as long as the rejoin does.
                let is_asked = ask.send((record.clone(), answer)).is_ok();
                if !is_asked || !may_adopt.await.unwrap_or(Ok(false))? {
                    return Ok(None);
                }
                adopter.adopt(record).await
            })
        }),
        reporter: Arc::clone(&rejoin.reporter),
        log: Arc::new(|line| tracing::info!("{line}")),
    };
    let outcomes = {
        let rejoining = rejoin_running_remote_sessions(&running, &deps);
        pin_mut!(rejoining);
        loop {
            let next = asked.recv();
            pin_mut!(next);
            match select(rejoining.as_mut(), next).await {
                Either::Left((outcomes, _)) => break outcomes,
                Either::Right((Some((record, answer)), _)) => {
                    let allowed =
                        may_adopt(&record).map_err(|error| HostError::new(error.to_string()));
                    // The answer is dropped when nobody waits for it any more.
                    let _ = answer.send(allowed);
                }
                Either::Right((None, _)) => break rejoining.await,
            }
        }
    };
    let mut taken_back = TakenBack::default();
    for record in &running {
        let is_rejoined = match outcomes.get(&record.id) {
            None | Some(RejoinOutcome::Gone) => continue,
            Some(RejoinOutcome::Pending) => false,
            Some(RejoinOutcome::Rejoined) => true,
        };
        taken_back.keep_running.insert(record.id.clone());
        taken_back.held_task_ids.insert(record.task_id.clone());
        if is_rejoined {
            taken_back
                .track_starts
                .insert(track_of(record), record.started_at.clone());
        }
    }
    let kept = taken_back.keep_running.len();
    if kept > 0 {
        let is_pending = |outcome: &&RejoinOutcome| matches!(outcome, RejoinOutcome::Pending);
        let pending = outcomes.values().filter(is_pending).count();
        tracing::info!(
            "[SESSION_RECOVERY] {} agent(s) taken back from a host, {pending} waiting for their host",
            kept.saturating_sub(pending)
        );
    }
    Ok(taken_back)
}

/// The records that can go on, without those of a task whose agent still runs on a host.
fn gather(
    parts: &StartupParts,
    only: Option<&HashSet<String>>,
    taken_back: &TakenBack,
) -> Result<Vec<SessionRecord>, StartupError> {
    let mut gathered = parts.rows.sessions(|sessions| {
        let mut gathered = sessions.get_resumable()?;
        gathered.extend(sessions.get_orphaned()?);
        gathered.extend(sessions.get_interrupted_exited()?);
        Ok(gathered)
    })?;
    if let Some(only) = only {
        gathered.retain(|record| only.contains(&record.id));
    }
    let is_held = |record: &SessionRecord| taken_back.held_task_ids.contains(&record.task_id);
    let (held, records): (Vec<_>, Vec<_>) = gathered.into_iter().partition(is_held);
    let mut retired = 0;
    for record in &held {
        let start = taken_back.track_starts.get(&track_of(record));
        if start.is_some_and(|start| record.started_at < *start) && retire(parts, &record.id)? {
            retired += 1;
        }
    }
    if !held.is_empty() {
        tracing::info!(
            "[SESSION_RECOVERY] Left {} record(s) of tasks whose agent is still running on a host, {retired} of them retired behind a taken-back agent",
            held.len()
        );
    }
    Ok(records)
}

fn with_marks<Answer>(
    parts: &StartupParts,
    mark: impl FnOnce(&SessionRows<'_>) -> Result<Answer, RepositoryError>,
) -> Result<Answer, StartupError> {
    let answer = parts.rows.read(|connection, stamps| {
        let sessions = SessionRepository::new(connection, stamps);
        mark(&SessionRows {
            sessions: &sessions,
            stamps,
        })
    })?;
    Ok(answer)
}

fn retire(parts: &StartupParts, record_id: &str) -> Result<bool, StartupError> {
    with_marks(parts, |marks| marks.retire(record_id))
}

fn mark_suspended(parts: &StartupParts, record_id: &str) -> Result<bool, StartupError> {
    with_marks(parts, |marks| {
        marks.mark_suspended(record_id, SuspendedBy::System)
    })
}

/// Whether the record's agent ended without anybody asking for it.
fn is_cut_off(record: &SessionRecord) -> bool {
    record.status == SessionRecordStatus::Orphaned || record.status == SessionRecordStatus::Exited
}

fn hides_resume(lane: &Swimlane) -> bool {
    let role = lane.role.as_ref().and_then(OrUnknown::known);
    role.is_some_and(|role| RESUME_HIDDEN_ROLES.contains(&role))
}

struct Pass<'a> {
    parts: &'a StartupParts,
    project: &'a StartupProject,
    options: ResumeSuspendedOptions<'a>,
    lanes: Vec<Swimlane>,
    is_regardless: bool,
    live_task_ids: HashSet<String>,
    skipped: Cell<usize>,
}

impl Pass<'_> {
    fn skip(&self) {
        self.skipped.set(self.skipped.get() + 1);
    }

    fn lane(&self, id: &str) -> Option<&Swimlane> {
        self.lanes.iter().find(|lane| lane.id == id)
    }

    /// The task's column, with what its profile changes there.
    fn lane_for(&self, task: &Task) -> Option<Cow<'_, Swimlane>> {
        let profile = find_task_profile(
            &self.project.profiles,
            task.profile_id.as_deref(),
            Some(&task.id),
        );
        apply_profile_to_lane(self.lane(&task.swimlane_id), profile, Some(&self.lanes))
    }

    fn placeholder(
        &self,
        record: &SessionRecord,
        task: &Task,
        reason: Option<StartBlockedReason>,
    ) -> Result<(), StartupError> {
        let missing = || {
            let is_missing = is_worktree_missing(&*self.parts.disk.files, task);
            is_missing.then_some(OrUnknown::Known(StartBlockedReason::WorktreeMissing))
        };
        let reason = reason.map(OrUnknown::Known);
        let reason = reason
            .or_else(|| record.start_blocked_reason.clone())
            .or_else(missing);
        let suspended_by = record
            .suspended_by
            .clone()
            .filter(|_| record.status == SessionRecordStatus::Suspended);
        self.parts
            .sessions
            .register_suspended_placeholder(SuspendedPlaceholder {
                task_id: record.task_id.clone(),
                project_id: self.project.id.clone(),
                cwd: record.cwd.clone(),
                start_blocked_reason: reason,
                suspended_by: Some(suspended_by.unwrap_or(OrUnknown::Known(SuspendedBy::System))),
            })?;
        Ok(())
    }

    fn set_session(&self, task_id: &str, session_id: Option<&str>) -> Result<(), StartupError> {
        let update = TaskUpdateInput {
            session_id: Some(session_id.map(str::to_owned)),
            ..TaskUpdateInput::no_change(task_id)
        };
        self.parts
            .rows
            .read(|connection, stamps| TaskRepository::new(connection, stamps).update(update))?;
        Ok(())
    }

    /// Shows the session as paused, and the task points at no session.
    fn show_paused(
        &self,
        record: &SessionRecord,
        task: &Task,
        reason: Option<StartBlockedReason>,
    ) -> Result<(), StartupError> {
        self.placeholder(record, task, reason)?;
        if filled(task.session_id.as_deref()).is_some() {
            self.set_session(&task.id, None)?;
        }
        Ok(())
    }

    fn keep_resumable(
        &self,
        record: &SessionRecord,
        task: &Task,
        reason: Option<StartBlockedReason>,
    ) -> Result<bool, StartupError> {
        if is_cut_off(record) && !mark_suspended(self.parts, &record.id)? {
            return Ok(false);
        }
        self.show_paused(record, task, reason)?;
        Ok(true)
    }

    fn keep_resumable_if_unchanged(
        &self,
        record: &SessionRecord,
        task: &Task,
        reason: Option<StartBlockedReason>,
    ) -> Result<bool, StartupError> {
        let (current, record_now) = self.now_of(record, task)?;
        let (Some(current), Some(record_now)) = (current, record_now) else {
            return Ok(false);
        };
        if record_now.id != record.id
            || record_now.status != record.status
            || current.session_id != task.session_id
            || self.parts.sessions.has_live_session(&task.id)
        {
            return Ok(false);
        }
        if current.swimlane_id != task.swimlane_id {
            let lane = self.lane_for(&current);
            if lane.is_none_or(|lane| lane.auto_spawn || hides_resume(&lane)) {
                return Ok(false);
            }
        }
        self.keep_resumable(&record_now, &current, reason)
    }

    fn now_of(
        &self,
        record: &SessionRecord,
        task: &Task,
    ) -> Result<(Option<Task>, Option<SessionRecord>), StartupError> {
        let now = self.parts.rows.read(|connection, stamps| {
            let task = TaskRepository::new(connection, stamps).get_by_id(&task.id)?;
            let record = SessionRepository::new(connection, stamps).find_by_any_id(&record.id)?;
            Ok((task, record))
        })?;
        Ok(now)
    }

    async fn keep_in_turn(
        &self,
        record: &SessionRecord,
        task: &Task,
        reason: Option<StartBlockedReason>,
    ) -> Result<bool, StartupError> {
        let _lock = self.parts.app.lock_task(&task.id).await;
        self.keep_resumable_if_unchanged(record, task, reason)
    }

    /// The last session of each track. The ones before it are retired.
    fn latest_of_each_track(
        &self,
        records: Vec<SessionRecord>,
    ) -> Result<Vec<SessionRecord>, StartupError> {
        let mut latest: IndexMap<TrackKey, SessionRecord> = IndexMap::new();
        let mut retired = 0;
        for record in records {
            match latest.get_mut(&track_of(&record)) {
                None => {
                    latest.insert(track_of(&record), record);
                }
                Some(existing) => {
                    let mut older = record;
                    if older.started_at > existing.started_at {
                        std::mem::swap(existing, &mut older);
                    }
                    retire(self.parts, &older.id)?;
                    retired += 1;
                }
            }
        }
        if retired > 0 {
            tracing::info!("[SESSION_RECOVERY] Retired {retired} duplicate record(s)");
        }
        Ok(latest.into_values().collect())
    }

    /// The sessions of the track that their task is on now. The others are kept for later.
    fn on_target_track(
        &self,
        records: Vec<SessionRecord>,
        tasks: &HashMap<String, Task>,
    ) -> Result<Vec<SessionRecord>, StartupError> {
        let mut on_target = Vec::new();
        let mut preserved = 0;
        for record in records {
            let Some(task) = tasks.get(&record.task_id) else {
                retire(self.parts, &record.id)?;
                continue;
            };
            let lane = self.lane_for(task);
            if record.isolated_swimlane_id.as_deref()
                == resolve_isolated_swimlane_id(lane.as_deref())
            {
                on_target.push(record);
                continue;
            }
            if is_cut_off(&record) {
                mark_suspended(self.parts, &record.id)?;
            }
            preserved += 1;
        }
        if preserved > 0 {
            tracing::info!(
                "[SESSION_RECOVERY] Preserved {preserved} non-target session(s) for later resume"
            );
        }
        Ok(on_target)
    }

    /// The sessions that start now. The others are shown as paused, or retired.
    fn choose(
        &self,
        records: Vec<SessionRecord>,
        tasks: &HashMap<String, Task>,
    ) -> Result<Vec<Interrupted>, StartupError> {
        let resumes_by_itself = self
            .parts
            .settings
            .load()?
            .agent
            .auto_resume_sessions_on_restart;
        let mut chosen = Vec::new();
        for record in records {
            // Every record here has a task: the ones without were retired with their track.
            let task = tasks.get(&record.task_id);
            let Some(task) = task.filter(|task| !self.live_task_ids.contains(&task.id)) else {
                self.skip();
                continue;
            };
            if self.stays_paused(&record, task, resumes_by_itself)? {
                self.skip();
                continue;
            }
            let task = task.clone();
            chosen.push(Interrupted { record, task });
        }
        Ok(chosen)
    }

    fn stays_paused(
        &self,
        record: &SessionRecord,
        task: &Task,
        resumes_by_itself: bool,
    ) -> Result<bool, StartupError> {
        let runs_none =
            |lane: &Swimlane| (!lane.auto_spawn && !self.is_regardless) || never_auto_spawns(lane);
        if let Some(lane) = self.lane_for(task).filter(|lane| runs_none(lane)) {
            if record.status == SessionRecordStatus::Exited {
                if !mark_suspended(self.parts, &record.id)? {
                    return Ok(true);
                }
            } else if record.status != SessionRecordStatus::Suspended {
                retire(self.parts, &record.id)?;
                return Ok(true);
            }
            if !hides_resume(&lane) {
                self.show_paused(record, task, None)?;
            }
            return Ok(true);
        }
        if !resumes_by_itself && !self.is_regardless {
            self.keep_resumable(record, task, None)?;
            return Ok(true);
        }
        if is_held_pause(Some(record)) && !self.is_running_workflow_memory_pause(record, task) {
            self.show_paused(record, task, None)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// A session that was paused to free memory goes on when its workflow runs.
    fn is_running_workflow_memory_pause(&self, record: &SessionRecord, task: &Task) -> bool {
        let is_memory_pause =
            record.suspended_by.as_ref().and_then(OrUnknown::known) == Some(SuspendedBy::LowMemory);
        if !is_memory_pause || can_task_run_automations(task.automations_disabled).is_err() {
            return false;
        }
        match self
            .parts
            .workflows
            .workflow_of_task(task, &self.project.id)
        {
            Ok(workflow) => {
                workflow.is_some_and(|workflow| workflow.state == WorkflowState::Running)
            }
            Err(error) => {
                tracing::warn!(
                    "[RESUME_SUSPENDED] Could not read the workflow of task {}: {error}",
                    short(&task.id)
                );
                false
            }
        }
    }

    async fn prepare_all(&self, chosen: Vec<Interrupted>) -> Result<Vec<SpawnInput>, StartupError> {
        let config = self.parts.settings.effective(&self.project.path)?;
        let shell = self.parts.sessions.shell().await?;
        let recap = (self.parts.recap_of_project)(&self.project.id);
        let mut inputs = Vec::new();
        for Interrupted { record, mut task } in chosen {
            let mut can_resume = false;
            let prepared = self
                .prepare(&record, &mut task, &mut can_resume, &config, &shell, &recap)
                .await;
            match prepared {
                Ok(Some(prepared)) => inputs.push(SpawnInput {
                    record,
                    task,
                    prepared: *prepared,
                }),
                Ok(None) => self.skip(),
                Err(error) => {
                    tracing::error!(
                        "[SESSION_RECOVERY] Preparation failed for session {} (task {}); {}: {error}",
                        record.id,
                        record.task_id,
                        give_up_outcome(can_resume)
                    );
                    self.report(PreflightCause::Prepare, Some(&error), None);
                    if let Err(error) = self.give_up(&record, &task, can_resume).await {
                        tracing::error!(
                            "[SESSION_RECOVERY] Failed to settle session {} after its preparation failed: {error}",
                            record.id
                        );
                    }
                    self.skip();
                }
            }
        }
        Ok(inputs)
    }

    async fn prepare(
        &self,
        record: &SessionRecord,
        task: &mut Task,
        can_resume: &mut bool,
        config: &AppConfig,
        shell: &str,
        recap: &Recap,
    ) -> Result<Option<Box<PreparedSpawn>>, StartupError> {
        let (parts, project) = (self.parts, self.project);
        let own = parts.rows.sessions(|sessions| {
            let track = record.isolated_swimlane_id.as_deref();
            sessions.get_latest_for_task_by_type_and_isolation(
                &record.task_id,
                &record.session_type,
                track,
            )
        })?;
        *can_resume = is_resume_eligible(own.as_ref());
        if !parts.exists(&record.cwd) {
            self.settle_missing_folder(record, task, config).await?;
            return Ok(None);
        }
        if parts.worktrees.is_taken(&record.cwd, task).await? {
            let reason = Some(StartBlockedReason::WorktreeTaken);
            let left = if self.keep_in_turn(record, task, reason).await? {
                "left not running"
            } else {
                "left as it is, since it changed meanwhile"
            };
            tracing::warn!(
                "[SESSION_RECOVERY] Worktree {} on its host is not task {}'s. The task is {left}",
                record.cwd,
                task.id
            );
            return Ok(None);
        }
        let resume = StartupResume::of(own.as_ref()).map(|resume| StartupResume {
            owed_prompt: owed_queued_prompt_of(own.as_ref(), &task.swimlane_id).map(str::to_owned),
            ..resume
        });
        let input = PrepareInput {
            swimlane: self.lane(&task.swimlane_id),
            task,
            cwd: &record.cwd,
            project,
            config,
            shell,
            resume,
            recap,
            board_default_base_branch: self.options.board_default_base_branch,
            has_session_record: true,
        };
        let refusal = match prepare_agent_spawn(parts, input).await? {
            Ok(prepared) => return Ok(Some(prepared)),
            Err(refusal) => refusal,
        };
        let cause = match refusal {
            PrepareRefusal::UnknownAgent => "Unknown agent",
            PrepareRefusal::CliNotFound => "CLI not found",
            PrepareRefusal::OwedPromptTyped => "Owed column message cannot ride the resume command",
        };
        tracing::warn!(
            "[SESSION_RECOVERY] {cause} for task {}; {}",
            short(&task.id),
            give_up_outcome(*can_resume)
        );
        if refusal == PrepareRefusal::UnknownAgent {
            self.report(PreflightCause::UnknownAgent, None, None);
        }
        self.give_up(record, task, *can_resume).await?;
        Ok(None)
    }

    async fn settle_missing_folder(
        &self,
        record: &SessionRecord,
        task: &Task,
        config: &AppConfig,
    ) -> Result<(), StartupError> {
        let (parts, project) = (self.parts, self.project);
        if is_worktree_missing(&*parts.disk.files, task) {
            let lane = self.lane_for(task);
            let can_recreate =
                parts.can_recreate_unless_changed(project, task, lane.as_deref(), config);
            let can_recreate = can_recreate.await?;
            if can_recreate != Some(false) {
                let is_left =
                    can_recreate.is_some() && self.keep_in_turn(record, task, None).await?;
                let left = if is_left {
                    "left not running for Resume to recreate"
                } else {
                    "left as it is: it changed meanwhile"
                };
                tracing::info!(
                    "[SESSION_RECOVERY] Worktree {} missing -- {left}",
                    task.worktree_path.as_deref().unwrap_or_default()
                );
                return Ok(());
            }
            demote_missing_worktree(&*parts.worktrees, &*parts.rows, task, &project.path).await?;
        }
        tracing::info!(
            "[SESSION_RECOVERY] CWD {} missing -- marking exited",
            record.cwd
        );
        retire(parts, &record.id)?;
        Ok(())
    }

    async fn give_up(
        &self,
        record: &SessionRecord,
        task: &Task,
        can_resume: bool,
    ) -> Result<(), StartupError> {
        if !can_resume {
            retire(self.parts, &record.id)?;
            return Ok(());
        }
        if !self.keep_in_turn(record, task, None).await? {
            tracing::info!(
                "[SESSION_RECOVERY] Left session {} (task {}) as it is: it changed while its resume was prepared",
                record.id,
                task.id
            );
        }
        Ok(())
    }

    fn report(
        &self,
        cause: PreflightCause,
        error: Option<&StartupError>,
        prepared: Option<&PreparedSpawn>,
    ) {
        self.parts.app.report_preflight_failure(PreflightFailure {
            cause,
            error: error.map(StartupError::caught),
            agent: prepared.map(|prepared| prepared.adapter.name().to_owned()),
            agent_cli_version: prepared.and_then(|prepared| prepared.agent_cli_version.clone()),
        });
    }

    /// Answers how many started.
    async fn spawn_all(&self, inputs: Vec<SpawnInput>) -> Result<usize, StartupError> {
        let inputs: Vec<Rc<SpawnInput>> = inputs.into_iter().map(Rc::new).collect();
        let capped = self.parts.rows.read(|connection, stamps| {
            TaskRepository::new(connection, stamps).list_capped_column_tasks()
        })?;
        let was_waiting = |input: &Rc<SpawnInput>| {
            let record = &input.record;
            filled(record.queued_at.as_deref()).is_some()
                || filled(record.agent_never_ran_at.as_deref()).is_some()
        };
        let in_line =
            order_by_column_line(inputs.clone(), &capped, |input| &input.task.id, was_waiting);
        let results = join_all(in_line.iter().map(|input| self.spawn_in_turn(input))).await;
        let mut recovered = 0;
        // Kept from the original: the results are in the order of the line, and the inputs are not. When the line changed
        // the order, a failed start is told as that of another task, and that task's record is settled for it.
        for (result, input) in results.into_iter().zip(&inputs) {
            match result {
                Ok(true) => recovered += 1,
                Ok(false) => {}
                Err(error) => self.settle_failed(input, &error).await,
            }
        }
        Ok(recovered)
    }

    async fn settle_failed(&self, input: &SpawnInput, error: &StartupError) {
        let SpawnInput {
            record,
            task,
            prepared,
        } = input;
        let is_abort = error.is_abort();
        if is_abort {
            tracing::info!(
                "[SESSION_RECOVERY] Spawn cancelled for session {} (task {}): the session was ended while it spawned",
                record.id,
                record.task_id
            );
        } else {
            tracing::error!(
                "[SESSION_RECOVERY] Spawn failed for session {} (task {}): {error}",
                record.id,
                record.task_id
            );
            self.report(PreflightCause::Spawn, Some(error), Some(prepared));
        }
        let has_something_to_go_on_with =
            prepared.resumed || prepared.owed_prompt_replayed || prepared.remote.is_some();
        let settled = if has_something_to_go_on_with && !is_abort {
            self.keep_in_turn(record, task, None).await
        } else {
            retire(self.parts, &record.id)
        };
        if let Err(error) = settled {
            tracing::error!(
                "[SESSION_RECOVERY] Failed to settle session {} after its spawn failed: {error}",
                record.id
            );
        }
    }

    /// Whether it started one.
    async fn spawn_in_turn(&self, input: &SpawnInput) -> Result<bool, StartupError> {
        let _lock = self.parts.app.lock_task(&input.task.id).await;
        match self.unchanged(input) {
            Ok(Some((current, record_now))) => {
                self.spawn(input, &current, &record_now).await?;
                Ok(true)
            }
            Ok(None) => {
                input.prepared.release(self.parts);
                Ok(false)
            }
            Err(error) => {
                input.prepared.release(self.parts);
                Err(error)
            }
        }
    }

    /// The task and the record as they are now. `None` when they changed, and then the session is kept if it can be.
    fn unchanged(&self, input: &SpawnInput) -> Result<Option<(Task, SessionRecord)>, StartupError> {
        let SpawnInput { record, task, .. } = input;
        let (current, record_now) = self.now_of(record, task)?;
        let current = current.filter(|current| {
            current.swimlane_id == task.swimlane_id && current.session_id == task.session_id
        });
        let record_now =
            record_now.filter(|now| now.id == record.id && now.status == record.status);
        if let (Some(current), Some(record_now)) = (current, record_now)
            && !self.parts.sessions.has_live_session(&task.id)
        {
            return Ok(Some((current, record_now)));
        }
        self.keep_resumable_if_unchanged(record, task, None)?;
        tracing::info!(
            "[SESSION_RECOVERY] Skipped session {} (task {}): it changed while its resume was prepared",
            record.id,
            task.id
        );
        self.skip();
        Ok(None)
    }

    async fn spawn(
        &self,
        input: &SpawnInput,
        current: &Task,
        record_now: &SessionRecord,
    ) -> Result<(), StartupError> {
        let SpawnInput {
            record,
            task,
            prepared,
        } = input;
        let (parts, project_id, task_id) = (self.parts, &self.project.id, &task.id);
        let track = record.isolated_swimlane_id.as_deref();
        let prompt = filled(prepared.prompt.as_deref());
        let now = parts.stamps.now();
        let mut request = prepared.request(project_id, task_id, track);
        let grid = recorded_pty_grid(record.last_pty_cols, record.last_pty_rows);
        request.input.resuming = Some(prepared.resumed);
        request.input.seed_idle = Some(prompt.is_none());
        request.input.resumed_by = Some(SessionResumer::Recovery);
        request.input.restored_grid = grid.map(|grid| SpawnSessionInputRestoredGrid {
            cols: grid.cols,
            rows: grid.rows,
        });
        let started = parts.sessions.spawn(request).await?;
        let is_queued = started.status == SessionStatus::Queued;
        let has_expired = prepared.start_over == Some(StartOverReason::Expired);
        retire(parts, &record.id)?;
        if let Some(rematched) = filled(prepared.rematched_record_id.as_deref()) {
            retire(parts, rematched)?;
        }
        parts.rows.sessions(|sessions| {
            sessions.insert(SessionInput {
                prompt: prepared.prompt.clone(),
                start_head_sha: record.start_head_sha.clone(),
                ..prepared.row(&started, task_id, track, now)
            })?;
            if prepared.never_ran(&started) {
                sessions.mark_agent_never_ran(&started.id)?;
            }
            Ok(())
        })?;
        if let Some(prompt) = prompt {
            parts.turns.note_typed(project_id, &started.id, prompt);
        }
        let owed_messages = if has_expired {
            Vec::new()
        } else {
            owed_messages_of(record_now.owed_messages.as_deref(), &current.swimlane_id)
        };
        parts.rows.sessions(|sessions| {
            if prepared.owed_prompt_replayed && is_queued {
                sessions.mark_prompt_owed(&started.id, &task.swimlane_id)?;
            }
            if !owed_messages.is_empty() && is_queued {
                sessions.mark_messages_owed(&started.id, &current.swimlane_id, &owed_messages)?;
            }
            Ok(())
        })?;
        parts.rows.sessions(|sessions| {
            parts
                .turns
                .carry_interrupted_turn(sessions, &record.id, &started.id);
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
        self.set_session(task_id, Some(&started.id))?;
        if let (true, Some(prompt), Some(tell)) = (
            prepared.owed_prompt_replayed,
            prompt,
            self.options.on_owed_prompt_replayed,
        ) {
            tell(OwedPromptReplay {
                project_id: project_id.clone(),
                task_id: task_id.clone(),
                session_id: started.id.clone(),
                prompt: prompt.to_owned(),
            });
        }
        if let Some(tell) = self
            .options
            .on_messages_owed
            .filter(|_| !owed_messages.is_empty())
        {
            tell(MessagesOwed {
                project_id: project_id.clone(),
                task_id: task_id.clone(),
                session_id: started.id.clone(),
                messages: owed_messages,
            });
        }
        if has_expired {
            parts.turns.mark_recap(&started.id);
            if let Some(tell) = self.options.on_conversation_expired {
                tell(ConversationExpiredNotice {
                    project_id: project_id.clone(),
                    task_id: task_id.clone(),
                    task_title: task.title.clone(),
                    last_active_at: prepared.expired_last_active_at.clone(),
                });
            }
        }
        Ok(())
    }
}

const fn give_up_outcome(can_resume: bool) -> &'static str {
    if can_resume {
        "keeping its session resumable"
    } else {
        "retiring its record"
    }
}
