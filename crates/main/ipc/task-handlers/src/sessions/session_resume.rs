//! `session-resume.ts`: goes on with the agent of a paused task, where the task is.

use std::borrow::Cow;
use std::cell::RefCell;
use std::error::Error;
use std::fmt;
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, ready};
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_automations::app::InjectionOutcome;
use kangentic_automations::held_messages::{
    HeldClaim, HeldMessages, OpeningMessage, OpeningRemainder,
};
use kangentic_automations::turn_end::RecapTurns;
use kangentic_automations::turn_end::turn_app::{AgentSessions, InjectionVerifiers, OnReport};
use kangentic_automations::{
    AbortController, AbortSignal, FirstMessageGateInput, FirstMessageTask,
    create_first_message_gate,
};
use kangentic_db_repositories::{OwedMessage, SessionRepository, TaskMoveRepository};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_core::worktree::worktree_errors::worktree_failure_cause;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::OwedDelivery;
use kangentic_ipc_task_lifecycle::worktrees::worktree_setup_error::WorktreeSetupError;
use kangentic_shared_domain::js;
use kangentic_shared_domain::project_boards::board_of_column;
use kangentic_shared_domain::sessions::resume_block_reason_for_task;
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_domain::workflows::done_column;
use kangentic_shared_types::{
    LaunchStartPath, Session, SessionRecord, SessionRecordStatus, Swimlane, Task,
};
use kangentic_transition_engine::messages::owed_messages::owed_messages_of;
use kangentic_transition_engine::messages::owed_queued_prompt::owed_queued_prompt_of;
use kangentic_transition_engine::resume::resume_conversation_guard::{
    owed_prompt_of, resolve_resume_lineage,
};
use kangentic_transition_engine::resume::resume_prompt_delivery::text_left_to_type;
use kangentic_transition_engine::spawn::column_strategy::apply_profile_to_lane;
use kangentic_transition_engine::spawn::spawn_progress::{SpawnProgress, SpawnProgressClaim};
use kangentic_transition_engine::transition_engine::{SpawnOutcome, SpawnOverrides};

use crate::app::{
    Failure, HANDLER_STEP, Held, KeptRepos, ProjectRepos, Reports, TaskSessions, filled,
};
use crate::sessions::launches::{
    AgentLaunches, ConversationStart, EntryStart, OwedToAgents, StartFailures, TaskProject,
    is_abort, thrown,
};
use crate::sessions::session_resume_controllers::ResumesInFlight;

/// `ResumeAcceptance`: what a resume is about to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeAcceptance {
    /// The task's agent runs already.
    Live,
    Resuming,
}

/// `ResumeWithoutStart`: why a resume that did not fail started no agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeWithoutStart {
    Live,
    StartFailed,
}

/// Told the step, the error and the task.
pub type OnResumeFailed =
    Rc<dyn Fn(SpawnFailureStep, &(dyn Error + 'static), &Task) -> Result<(), Failure>>;

/// Told something. When it fails, so does the resume.
pub type Hook<Told> = Rc<dyn Fn(Told) -> Result<(), Failure>>;

/// Whether a resume may still go on with the task.
pub type StillEligible = Rc<dyn Fn(&Task) -> Result<bool, Failure>>;

/// A resume under way, which answers with the task's session.
pub type Resuming = LocalBoxFuture<'static, Result<Option<Session>, Failure>>;

/// `plainResume`: a resume that sends the agent nothing. It starts nothing when it would have to.
#[derive(Clone)]
pub struct PlainResume {
    pub still_eligible: StillEligible,
    pub on_declined: Rc<dyn Fn() -> Result<(), Failure>>,
}

/// `ResumeTaskSessionOptions`
#[derive(Clone, Default)]
pub struct ResumeOptions {
    /// The open project without it.
    pub project_id: Option<String>,
    /// What the user has to say to the agent.
    pub resume_prompt: Option<String>,
    pub on_accepted: Option<Hook<ResumeAcceptance>>,
    pub on_failed: Option<OnResumeFailed>,
    pub on_nothing_started: Option<Hook<ResumeWithoutStart>>,
    pub start_path: Option<LaunchStartPath>,
    pub plain: Option<PlainResume>,
}

/// What `columnEnteredWhilePaused` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnteredWhilePaused {
    pub from_swimlane_id: Option<String>,
}

#[derive(Debug, thiserror::Error)]
enum ResumeError {
    #[error("Session resume failed - no session_id on task")]
    NoSessionOnTask,
    #[error("Session resume failed - session not in manager")]
    NoSuchSession,
}

#[derive(Clone)]
pub struct SessionResumes {
    pub repos: ProjectRepos,
    pub sessions: Rc<dyn AgentSessions>,
    pub tasks: Rc<dyn TaskSessions>,
    pub resumes: ResumesInFlight,
    pub progress: Rc<SpawnProgress>,
    pub held: Rc<HeldMessages>,
    pub recaps: Rc<RecapTurns>,
    pub verifiers: Rc<dyn InjectionVerifiers>,
    pub launches: Rc<dyn AgentLaunches>,
    pub owed: Rc<dyn OwedToAgents>,
    pub failures: Rc<dyn StartFailures>,
    pub reports: Rc<dyn Reports>,
}

impl SessionResumes {
    /// Reads a project's sessions.
    pub(crate) fn with_sessions<Answer>(
        &self,
        project_id: &str,
        read: impl FnOnce(
            &SessionRepository<'_>,
        ) -> Result<Answer, kangentic_db_repositories::RepositoryError>,
    ) -> Result<Answer, Failure> {
        let database = self.repos.databases.get(project_id)?;
        Ok(read(&SessionRepository::new(
            &database,
            &*self.repos.stamps,
        ))?)
    }

    /// `columnEnteredWhilePaused`: the task came to its column after its agent was paused. `None` when it was there
    /// before.
    ///
    /// # Errors
    /// When the project's rows cannot be read.
    pub fn entered_while_paused(
        &self,
        project_id: &str,
        task: &Task,
    ) -> Result<Option<EnteredWhilePaused>, Failure> {
        let database = self.repos.databases.get(project_id)?;
        let latest =
            SessionRepository::new(&database, &*self.repos.stamps).get_latest_for_task(&task.id)?;
        let paused = latest.filter(|record| record.status == SessionRecordStatus::Suspended);
        let Some(paused_at) = paused
            .and_then(|record| record.suspended_at)
            .filter(|at| !at.is_empty())
        else {
            return Ok(None);
        };
        let visit =
            TaskMoveRepository::new(&database).current_visit(&task.id, &task.swimlane_id)?;
        Ok(visit
            .filter(|visit| visit.at > paused_at)
            .map(|visit| EnteredWhilePaused {
                from_swimlane_id: visit.from_swimlane_id,
            }))
    }

    /// `resumeRefusalBeforeLock`: why the task cannot be resumed, when that is plain without its lock.
    #[must_use]
    pub fn refusal_before_lock(&self, project_id: &str, task_id: &str) -> Option<String> {
        let read = || -> Result<Option<String>, Failure> {
            let repos = self.repos.of(Some(project_id))?;
            let Some(task) = repos.tasks().get_by_id(task_id)? else {
                return Ok(None);
            };
            if self.sessions.find_live_by_task(task_id).is_some() {
                return Ok(None);
            }
            let lane = repos.swimlanes().get_by_id(&task.swimlane_id)?;
            Ok(refusal_of(&task, lane.as_ref()))
        };
        // What cannot be read here is read again under the lock.
        read().ok().flatten()
    }

    /// `resumeTaskSession`. When this returns it has called off an earlier resume of the task, and has its place in
    /// line for the task. The answer is `None` when it was called off, or when nothing was started.
    ///
    /// The answer has to be waited for: dropping it stops the resume.
    #[must_use]
    pub fn resume(&self, task_id: &str, options: ResumeOptions) -> Resuming {
        let short_id = js::first_units(task_id, 8);
        let meant = options.project_id.clone().or_else(|| self.repos.open.id());
        let refusal =
            filled(meant.as_deref()).and_then(|project| self.refusal_before_lock(project, task_id));
        if let Some(refusal) = refusal {
            tracing::info!(
                "[SESSION_RESUME] Refused resume for task {short_id} before the task lock: {refusal}"
            );
            return Box::pin(ready(Err(RefusalError::new(refusal).into())));
        }
        self.resumes.abort(task_id);
        let controller = AbortController::new();
        let signal = controller.signal().clone();
        let in_flight = self.resumes.register(task_id, controller);
        let project = match self.project(options.project_id.as_deref()) {
            Ok(project) => project,
            Err(error) => return Box::pin(ready(Err(error))),
        };
        let lock = self.tasks.lock(task_id);
        let resume = Resume {
            parts: self.clone(),
            project,
            task_id: task_id.to_owned(),
            options,
            signal,
        };
        Box::pin(async move {
            let _in_flight = in_flight;
            match resume.run(lock).await {
                Err(error) if is_abort(&*error) => {
                    let task = js::first_units(&resume.task_id, 8);
                    tracing::info!("[SESSION_RESUME] Aborted stale resume for task {task}");
                    Ok(None)
                }
                ended => ended,
            }
        })
    }

    fn project(&self, project_id: Option<&str>) -> Result<TaskProject, Failure> {
        let context = self.repos.context(project_id)?;
        let id = context
            .project_id
            .ok_or_else(|| RefusalError::new("No project is currently open"))?;
        // A project that cannot be read fails before the lock.
        self.repos.of(Some(&id))?;
        Ok(TaskProject {
            id,
            path: context.project_path,
        })
    }
}

/// `resumeBlockReasonForTask` in words.
pub(crate) fn refusal_of(task: &Task, lane: Option<&Swimlane>) -> Option<String> {
    let role = lane.and_then(|lane| lane.role.as_ref()?.known());
    resume_block_reason_for_task(task, role).map(|reason| reason.message().english())
}

/// What the resume found once it had the task's lock.
enum Planned {
    Declined,
    Live(Box<Session>),
    Start(Box<Task>),
}

/// What the agent opens on, together with the messages held for it.
#[derive(Clone)]
struct Openings {
    messages: Rc<HeldMessages>,
    held_text: Option<String>,
}

impl Openings {
    /// `openingLedBy`. A lead that has the held text in it already is not given it twice.
    fn led_by(&self, lead: Option<&str>) -> OpeningMessage {
        let held = self.held_text.as_deref();
        let is_in_lead = |text: &&str| -> bool { lead.is_some_and(|lead| lead.contains(*text)) };
        self.messages
            .compose_opening(lead, held.filter(|text| !is_in_lead(text)))
    }
}

/// What a start in the task's own conversation says to the agent.
struct Conversation {
    openings: Openings,
    opening: OpeningMessage,
    /// Which message it opens on is settled already.
    is_decided_elsewhere: bool,
    owed_messages: Vec<OwedMessage>,
    overrides: SpawnOverrides,
}

/// One resume.
struct Resume {
    parts: SessionResumes,
    project: TaskProject,
    task_id: String,
    options: ResumeOptions,
    signal: AbortSignal,
}

impl Resume {
    fn throw_if_called_off(&self) -> Result<(), Failure> {
        if self.signal.is_aborted() {
            return Err(AbortError.into());
        }
        Ok(())
    }

    fn short_id(&self) -> &str {
        js::first_units(&self.task_id, 8)
    }

    /// The task as it is now.
    fn task(&self) -> Result<Option<Task>, Failure> {
        let repos = self.parts.repos.kept(&self.project.id)?;
        Ok(repos.tasks().get_by_id(&self.task_id)?)
    }

    /// The task's column. A refusal when it has no Resume.
    fn lane_of(&self, task: &Task) -> Result<Option<Swimlane>, Failure> {
        let repos = self.parts.repos.kept(&self.project.id)?;
        let lane = repos.swimlanes().get_by_id(&task.swimlane_id)?;
        match refusal_of(task, lane.as_ref()) {
            Some(refusal) => Err(RefusalError::new(refusal).into()),
            None => Ok(lane),
        }
    }

    fn is_still_eligible(&self, task: &Task) -> Result<bool, Failure> {
        let plain = self.options.plain.as_ref();
        plain.map_or(Ok(true), |plain| (plain.still_eligible)(task))
    }

    fn accepted(&self, acceptance: ResumeAcceptance) -> Result<(), Failure> {
        let tell = self.options.on_accepted.as_ref();
        tell.map_or(Ok(()), |tell| tell(acceptance))
    }

    fn nothing_started(&self, reason: ResumeWithoutStart) -> Result<(), Failure> {
        let tell = self.options.on_nothing_started.as_ref();
        tell.map_or(Ok(()), |tell| tell(reason))
    }

    fn report_failure(&self, step: SpawnFailureStep, error: &(dyn Error + 'static), task: &Task) {
        let error = thrown(error);
        let cause = match step {
            SpawnFailureStep::Worktree => worktree_failure_cause(error).as_str(),
            // A resume checks out no branch, so the step is never `Checkout`.
            SpawnFailureStep::Agent | SpawnFailureStep::Checkout => "resume",
        };
        let agent = task.agent_override.as_deref().or(task.agent.as_deref());
        let start_path = self.options.start_path.unwrap_or(LaunchStartPath::Board);
        self.parts
            .failures
            .preflight(cause, error, agent, start_path);
        let told = self
            .options
            .on_failed
            .as_ref()
            .map(|tell| tell(step, error, task));
        if let Some(Err(error)) = told {
            let tags = [("area", "session_resume"), ("step", "caller_hook")];
            self.parts.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::warn!("[SESSION_RESUME] onFailed hook threw: {error}");
        }
    }

    async fn run(&self, lock: LocalBoxFuture<'static, Held>) -> Result<Option<Session>, Failure> {
        let task = match self.plan(lock).await? {
            Planned::Declined => return Ok(None),
            Planned::Live(session) => {
                tracing::info!(
                    "[SESSION_RESUME] Self-heal: returning live session for task {} (renderer view was stale)",
                    self.short_id()
                );
                self.accepted(ResumeAcceptance::Live)?;
                self.nothing_started(ResumeWithoutStart::Live)?;
                return Ok(Some(*session));
            }
            Planned::Start(task) => task,
        };
        self.accepted(ResumeAcceptance::Resuming)?;
        let progress = self.parts.progress.claim(&self.task_id);
        (progress.on_progress)("resuming");
        let started = self.start(&task, &progress).await;
        progress.release();
        started
    }

    async fn plan(&self, lock: LocalBoxFuture<'static, Held>) -> Result<Planned, Failure> {
        let _lock = lock.await;
        self.throw_if_called_off()?;
        let (task, live_session) = self
            .parts
            .tasks
            .reconcile(&self.project.id, &self.task_id)?;
        if let Some(session) = live_session {
            return Ok(Planned::Live(Box::new(session)));
        }
        self.lane_of(&task)?;
        if !self.is_still_eligible(&task)? {
            return Ok(Planned::Declined);
        }
        Ok(Planned::Start(Box::new(task)))
    }

    /// Makes the worktree without the task's lock, and starts the agent with it.
    async fn start(
        &self,
        planned: &Task,
        progress: &SpawnProgressClaim,
    ) -> Result<Option<Session>, Failure> {
        let (show, signal) = (progress.on_progress.clone(), self.signal.clone());
        let on_progress = Rc::new(move |phase: &str| {
            if !signal.is_aborted() {
                show(phase);
            }
        });
        let worktree =
            self.parts
                .launches
                .ensure_worktree(&self.project, planned, on_progress, &self.signal);
        if let Err(error) = worktree.await {
            if is_abort(&*error) {
                return Err(error);
            }
            self.report_failure(SpawnFailureStep::Worktree, &*error, planned);
            return Err(WorktreeSetupError::new(error).into());
        }
        let _lock = self.parts.tasks.lock(&self.task_id).await;
        self.throw_if_called_off()?;
        let (current, live_session) = self
            .parts
            .tasks
            .reconcile(&self.project.id, &self.task_id)?;
        if let Some(session) = live_session {
            self.nothing_started(ResumeWithoutStart::Live)?;
            return Ok(Some(session));
        }
        let row = self.lane_of(&current)?;
        if !self.is_still_eligible(&current)? {
            return Ok(None);
        }
        let started = self.start_agent(&current, row.as_ref()).await;
        if let Err(error) = &started
            && !is_abort(&**error)
        {
            self.report_failure(SpawnFailureStep::Agent, &**error, &current);
        }
        started
    }

    async fn start_agent(
        &self,
        task: &Task,
        row: Option<&Swimlane>,
    ) -> Result<Option<Session>, Failure> {
        let profile = self.parts.launches.profile(&self.project, task);
        let lane = apply_profile_to_lane(row, profile.as_ref(), None);
        let starts_agents = lane.as_ref().is_some_and(|lane| lane.auto_spawn);
        let entered = match row.filter(|_| starts_agents) {
            Some(row) => {
                let entered = self.parts.entered_while_paused(&self.project.id, task)?;
                entered.map(|entered| (row, entered))
            }
            None => None,
        };
        let has_started = match entered {
            Some((row, entered)) => self.enter(task, row, entered).await?,
            None => self.go_on(task, lane.as_ref().map(Cow::as_ref)).await?,
        };
        if !has_started {
            return Ok(None);
        }
        let session_id = self.session_id()?.ok_or(ResumeError::NoSessionOnTask)?;
        let session = self.parts.sessions.get(&session_id);
        Ok(Some(session.ok_or(ResumeError::NoSuchSession)?))
    }

    fn session_id(&self) -> Result<Option<String>, Failure> {
        let session_id = self.task()?.and_then(|task| task.session_id);
        Ok(session_id.filter(|id| !id.is_empty()))
    }

    /// The start that the task's entry into its column did not make, because it was paused.
    async fn enter(
        &self,
        task: &Task,
        row: &Swimlane,
        entered: EnteredWhilePaused,
    ) -> Result<bool, Failure> {
        let is_from_done = match entered.from_swimlane_id.as_deref() {
            Some(from) => {
                let columns = self
                    .parts
                    .repos
                    .kept(&self.project.id)?
                    .swimlanes()
                    .list_all()?;
                let columns = board_of_column(&columns, Some(from));
                done_column(&columns).is_some_and(|done| done.id == from)
            }
            None => false,
        };
        let start = EntryStart {
            project: self.project.clone(),
            task: task.clone(),
            from_swimlane_id: entered.from_swimlane_id,
            to_lane: row.clone(),
            suppress_auto_command: is_from_done,
            continuation_prompt: self.options.resume_prompt.clone(),
            start_path: self.options.start_path,
            signal: self.signal.clone(),
        };
        self.parts.launches.enter(start).await?;
        let after = self.task()?;
        let session_id = after
            .as_ref()
            .and_then(|task| filled(task.session_id.as_deref()));
        if session_id.is_some() {
            return Ok(true);
        }
        tracing::info!(
            "[SESSION_RESUME] Task {}: the column's start after its entry while paused did not start an agent",
            self.short_id()
        );
        if after.is_some() && !self.signal.is_aborted() {
            self.nothing_started(ResumeWithoutStart::StartFailed)?;
        }
        Ok(false)
    }

    /// Goes on with the task's conversation. `false` when nothing was started.
    async fn go_on(&self, task: &Task, lane: Option<&Swimlane>) -> Result<bool, Failure> {
        let is_plain = self.options.plain.is_some();
        let project = self.parts.repos.projects.get(&self.project.id)?;
        let overrides = SpawnOverrides {
            force_fresh: false,
            keep_session_mode: true,
            start_path: self.options.start_path,
            resume_only: is_plain,
            ..self.parts.launches.overrides(task, lane, project.as_ref())
        };
        let held = if is_plain {
            None
        } else {
            self.parts.held.claim(&self.project.id, &self.task_id)
        };
        // Like the original, a failure from here to the start leaves the claimed messages claimed.
        let Some(conversation) = self.conversation(task, overrides, held.as_deref())? else {
            return Ok(false);
        };
        let mut is_held_handed_off = false;
        let started = self
            .open(
                task,
                lane,
                conversation,
                held.as_ref(),
                &mut is_held_handed_off,
            )
            .await;
        if let Some(held) = held.filter(|_| !is_held_handed_off) {
            held.release(false);
        }
        started
    }

    /// What to say to the agent. `None` for a plain resume that would have to say something.
    fn conversation(
        &self,
        task: &Task,
        overrides: SpawnOverrides,
        held: Option<&HeldClaim>,
    ) -> Result<Option<Conversation>, Failure> {
        let resume_prompt = self.options.resume_prompt.as_deref();
        let records = self.parts.with_sessions(&self.project.id, |sessions| {
            sessions.list_for_task_newest_first(&self.task_id)
        })?;
        let latest = records.first();
        let owed_column_prompt = owed_queued_prompt_of(latest, &task.swimlane_id);
        let owed_messages = if filled(resume_prompt).is_some() {
            Vec::new()
        } else {
            let stored = latest.and_then(|record| record.owed_messages.as_deref());
            owed_messages_of(stored, &task.swimlane_id)
        };
        if let Some(plain) = &self.options.plain
            && (owed_column_prompt.is_some() || !owed_messages.is_empty())
        {
            (plain.on_declined)()?;
            return Ok(None);
        }
        let failed_launch =
            latest.filter(|record| filled(record.launch_failed_at.as_deref()).is_some());
        let owed_prompt: Option<Cow<'_, str>> = match failed_launch {
            Some(failed) => prompt_owed_by_lineage(&records, failed).map(Cow::Owned),
            None => owed_column_prompt.map(Cow::Borrowed),
        };
        let openings = Openings {
            messages: self.parts.held.clone(),
            held_text: held.map(|held| held.text().to_owned()),
        };
        Ok(Some(Conversation {
            opening: openings.led_by(resume_prompt.or(owed_prompt.as_deref())),
            openings,
            is_decided_elsewhere: failed_launch.is_some() || owed_column_prompt.is_some(),
            owed_messages,
            overrides,
        }))
    }

    /// The column's first message for this start, or `None` for no message.
    async fn first_message(
        &self,
        task: &Task,
        lane: Option<&Swimlane>,
        skip: bool,
    ) -> Result<Option<String>, Failure> {
        let Some(lane) = lane else {
            return Ok(Some(DEFAULT_SPAWN_PROMPT_TEMPLATE.to_owned()));
        };
        let gate = create_first_message_gate(FirstMessageGateInput {
            column: lane,
            task: FirstMessageTask {
                id: task.id.clone(),
                priority: task.priority,
                labels: task.labels.clone(),
            },
            skip,
            check_alone: self
                .parts
                .launches
                .condition_check(&self.project, task, lane),
            signal: Some(self.signal.clone()),
            now: self.parts.repos.stamps.now(),
        });
        Ok(gate.resolve().await?)
    }

    async fn open(
        &self,
        task: &Task,
        lane: Option<&Swimlane>,
        conversation: Conversation,
        held: Option<&Rc<HeldClaim>>,
        is_held_handed_off: &mut bool,
    ) -> Result<bool, Failure> {
        let Conversation {
            openings,
            opening,
            is_decided_elsewhere,
            owed_messages,
            mut overrides,
        } = conversation;
        // What a new conversation opened on, when the old one was gone.
        let replayed: Rc<RefCell<Option<OpeningMessage>>> = Rc::default();
        if self.options.plain.is_none() {
            let (replayed, resume_prompt) = (replayed.clone(), self.options.resume_prompt.clone());
            overrides.owed_prompt_opening = Some(Rc::new(move |owed| {
                let opening = openings.led_by(resume_prompt.as_deref().or(owed));
                let prompt = opening.prompt.clone();
                *replayed.borrow_mut() = Some(opening);
                prompt
            }));
        }
        let first_message = self.first_message(task, lane, is_decided_elsewhere).await?;
        self.throw_if_called_off()?;
        let skip_prompt_template = is_decided_elsewhere || first_message.is_none();
        overrides.first_message = first_message;
        let start = ConversationStart {
            project: self.project.clone(),
            task: task.clone(),
            permission_mode: lane.and_then(|lane| lane.permission_mode.clone()),
            skip_prompt_template,
            resume_prompt: opening.prompt.clone(),
            overrides,
            signal: self.signal.clone(),
        };
        let outcome = self.parts.launches.resume_suspended(start).await?;
        if outcome.declined {
            if let Some(plain) = &self.options.plain {
                (plain.on_declined)()?;
            }
            return Ok(false);
        }
        let opening = replayed.take().unwrap_or(opening);
        let Some(session_id) = self.session_id()? else {
            return Ok(true);
        };
        if self.options.plain.is_some() {
            self.parts.held.defer_until_turn_end(&session_id);
        }
        if outcome.recap_only {
            self.type_after_recap(&session_id, outcome)?;
        } else {
            self.send_the_rest(task, &session_id, &outcome, &opening, held, owed_messages)?;
            *is_held_handed_off = true;
        }
        Ok(true)
    }

    fn remainder(
        &self,
        session_id: &str,
        unsent_prompt: Option<String>,
    ) -> Result<OpeningRemainder, Failure> {
        let agent = self.task()?.and_then(|task| task.agent);
        let verifiers = &self.parts.verifiers;
        Ok(OpeningRemainder {
            task_id: self.task_id.clone(),
            session_id: session_id.to_owned(),
            unsent_prompt,
            held: None,
            is_held_in_prompt: false,
            is_held_after_turn: false,
            verifier: verifiers.for_agent(&self.project.id, agent.as_deref(), &self.task_id),
            on_report: None,
        })
    }

    /// The agent opened on a recap, which its opening message follows.
    fn type_after_recap(&self, session_id: &str, outcome: SpawnOutcome) -> Result<(), Failure> {
        let Some(typed_opening) = outcome.typed_opening.filter(|text| !text.is_empty()) else {
            return Ok(());
        };
        let (recaps, resumed) = (self.parts.recaps.clone(), session_id.to_owned());
        let forgets_recap: OnReport = Box::new(move |report| {
            let is_typed = matches!(
                report.outcome,
                InjectionOutcome::Confirmed | InjectionOutcome::Unconfirmed
            );
            if !is_typed {
                recaps.forget(&resumed, true);
            }
        });
        let remainder = self.remainder(session_id, Some(typed_opening))?;
        self.parts.held.deliver_opening_remainder(OpeningRemainder {
            on_report: Some(forgets_recap),
            ..remainder
        });
        Ok(())
    }

    /// What the agent's command line did not carry, and then the column's messages that it is owed.
    fn send_the_rest(
        &self,
        task: &Task,
        session_id: &str,
        outcome: &SpawnOutcome,
        opening: &OpeningMessage,
        held: Option<&Rc<HeldClaim>>,
        owed_messages: Vec<OwedMessage>,
    ) -> Result<(), Failure> {
        let unsent = text_left_to_type(
            outcome.typed_opening.as_deref(),
            outcome.unsent_prompt.as_deref(),
        );
        let has_text = unsent
            .as_deref()
            .is_some_and(|text| !js::trim(text).is_empty());
        let types_prompt_first = has_text && !owed_messages.is_empty();
        let mut remainder = self.remainder(session_id, unsent)?;
        self.parts.owed.owe_while_queued(
            &self.project.id,
            session_id,
            &task.swimlane_id,
            &owed_messages,
        )?;
        let delivery = OwedDelivery {
            project_id: self.project.id.clone(),
            task_id: self.task_id.clone(),
            session_id: session_id.to_owned(),
            messages: owed_messages,
            verifier: remainder.verifier.clone(),
        };
        remainder.held = held.cloned();
        remainder.is_held_in_prompt = held.is_some() && !opening.is_held_after_turn;
        remainder.is_held_after_turn = opening.is_held_after_turn;
        if types_prompt_first {
            let owed = self.parts.owed.clone();
            remainder.on_report = Some(Box::new(move |report| {
                if report.outcome == InjectionOutcome::Cancelled {
                    return;
                }
                if let Err(error) = owed.deliver(delivery) {
                    tracing::error!("[TerminalSubmitScheduler] onOutcome handler threw: {error}");
                }
            }));
            self.parts.held.deliver_opening_remainder(remainder);
            return Ok(());
        }
        self.parts.held.deliver_opening_remainder(remainder);
        self.parts.owed.deliver(delivery)
    }
}

/// The prompt that a conversation whose launch failed never got.
fn prompt_owed_by_lineage(records: &[SessionRecord], failed: &SessionRecord) -> Option<String> {
    let conversation = failed.agent_session_id.as_ref().unwrap_or(&failed.id);
    let lineage = resolve_resume_lineage(records, Some(&failed.id), conversation).lineage;
    owed_prompt_of(&lineage).map(str::to_owned)
}

impl fmt::Debug for ResumeOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResumeOptions")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for PlainResume {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PlainResume")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for SessionResumes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionResumes")
            .finish_non_exhaustive()
    }
}
