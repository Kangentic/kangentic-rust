//! Runs the Design agent of each task: a hidden session beside the task's own agent, which only draws.
//!
//! It starts when the owner opens the Artifacts view or sends a message, and one task has one. It ends when
//! its task ends, or once nobody needs it, and the next start goes on in the same conversation.

mod launch;
pub mod send;
mod turns;

use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, join_all};
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::artifact_publishing::ArtifactPublishing;
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::launch::ShimLauncher;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{RepositoryError, SwimlaneRepository, TaskRepository};
use kangentic_shared_content::artifacts::design_agent_choice::{
    DesignAgentChoice, design_agent_choice,
};
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_domain::git::{
    resolve_project_root, stored_worktree_choice, task_uses_worktree,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::{SessionOwner as _, is_live_session_status};
use kangentic_shared_types::{ActivityState, Project, Session, SwimlaneRole, Task};
use tokio::runtime::Handle;
use tokio::sync::watch;

use self::turns::TurnWrites;
use super::design_agent_conversation::{
    DesignAgentConversation, DesignAgentConversations, report_stage, report_warning,
};
use super::design_agent_prompt::DesignAgentBriefs;
use super::design_agent_resume_report::DesignAgentResumeReports;
use super::design_agent_usage::DesignAgentUsage;
use super::design_guide_delivery::DesignGuideDeliveries;
use super::outside::{DesignAgentHost, DesignerSessions, Designers, ServedBuilds, SpawnPlaces};
use crate::delivery::AGENT_STARTING_REFUSAL;
use crate::lock;
use kangentic_app_traits::{PartError, ProjectDatabases, Projects, Settings};

/// How often the agents that nobody needs are looked for.
pub const CLOSED_CHECK: Duration = Duration::from_secs(60);

const ENDED_WHILE_STARTING: &str = "The task moved on before its Design agent started.";
const EXITED_AS_IT_STARTED: &str = "The Design agent exited as it started.";
const START_WAITS_ON_YOU: &str = "The Design agent is waiting for an answer in its terminal.";

fn refused(message: impl Into<String>) -> PartError {
    PartError::Refused(message.into())
}

/// The start of an id, as a log line shows it.
fn short(id: &str) -> &str {
    js::first_units(id, 8)
}

/// The task a session draws for.
fn drawn_task(session: &Session) -> Option<&str> {
    session.design_agent_for().filter(|id| !id.is_empty())
}

fn has_user_input(session: &Session) -> bool {
    session.has_user_input == Some(true)
}

/// What asked for a Design agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignAgentStarter {
    /// A message to it.
    Send,
    /// The Artifacts view of its task.
    View,
}

impl DesignAgentStarter {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::View => "view",
        }
    }
}

/// How long a start waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartWaits {
    /// `AGENT_READY_CEILING_MS`: until the agent prints.
    pub agent_ready: Duration,
    /// `OPENING_INPUT_WAIT_MS`: until it shows its input box.
    pub opening_input: Duration,
}

/// What the Design agents are run with.
pub struct DesignAgentParts {
    pub databases: Arc<dyn ProjectDatabases>,
    pub projects: Arc<dyn Projects>,
    pub settings: Arc<dyn Settings>,
    pub sessions: Arc<dyn DesignerSessions>,
    pub designers: Arc<dyn Designers>,
    pub places: Arc<dyn SpawnPlaces>,
    pub builds: Arc<dyn ServedBuilds>,
    pub host: Arc<dyn DesignAgentHost>,
    pub files: Arc<dyn Files>,
    pub shims: Arc<ShimLauncher>,
    pub conversations: Arc<DesignAgentConversations>,
    pub usage: Arc<DesignAgentUsage>,
    pub briefs: Arc<DesignAgentBriefs>,
    pub guides: Arc<DesignGuideDeliveries>,
    pub resume_reports: Arc<DesignAgentResumeReports>,
    /// The one of [`REPORT_SOURCE`](super::design_agent_conversation::REPORT_SOURCE).
    pub reporter: Arc<ChokepointReporter>,
    pub platform: Platform,
    /// Where starts and ends run. The events of a session may come from any thread.
    pub runtime: Handle,
    pub waits: StartWaits,
}

type Outcome = Result<String, PartError>;

/// A start that has not ended. Whoever wants the agent meanwhile waits for the same one.
#[derive(Clone)]
struct Start {
    outcome: watch::Receiver<Option<Outcome>>,
    abort: Arc<watch::Sender<bool>>,
}

impl Start {
    /// The session, once the agent can take a message.
    async fn ended(mut self) -> Outcome {
        let outcome = self.outcome.wait_for(Option::is_some).await;
        // A start that broke off says nothing, and it handed over no agent.
        let outcome = outcome.ok().and_then(|outcome| outcome.clone());
        outcome.unwrap_or_else(|| Err(refused(ENDED_WHILE_STARTING)))
    }
}

/// Whether a start was called off.
#[derive(Clone)]
struct Abort(watch::Receiver<bool>);

impl Abort {
    fn check(&self) -> Result<(), PartError> {
        if *self.0.borrow() {
            return Err(refused(ENDED_WHILE_STARTING));
        }
        Ok(())
    }

    /// `untilEnded(work, signal)`: what `work` answers, unless the start is called off first.
    async fn until_ended<T>(&self, work: impl Future<Output = T>) -> Result<T, PartError> {
        let mut aborted = self.0.clone();
        let called_off = async move {
            if aborted.wait_for(|&is_aborted| is_aborted).await.is_err() {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            biased;
            () = called_off => Err(refused(ENDED_WHILE_STARTING)),
            answer = work => Ok(answer),
        }
    }
}

#[derive(Default)]
struct State {
    starting: HashMap<String, Start>,
    /// The tasks that had a Design agent in this run, with their project.
    designed: IndexMap<String, String>,
    /// The session of a task whose agent has not exited yet.
    ending: HashMap<String, watch::Receiver<bool>>,
    /// Every session whose end began. The list of the sessions still has one for a moment, and by then nobody
    /// may be handed it or end it again.
    ended: HashSet<String>,
    /// How many ends of a task are under way. Nothing starts for it meanwhile.
    stopping: HashMap<String, usize>,
    /// The agents that were started for a view and have had no message, with the choice they were started on.
    warmed: IndexMap<String, String>,
    unwanted_at_last_check: HashSet<String>,
    is_check_running: bool,
}

/// What was written of the conversations.
#[derive(Default)]
struct Recording {
    /// The sessions whose start ended well.
    handed_over: HashSet<String>,
    /// The text written for each session.
    recorded: HashMap<String, String>,
}

/// A task as a start needs it.
struct TaskRow {
    task: Task,
    role: Option<SwimlaneRole>,
}

impl TaskRow {
    /// Reads a task with the role of its column.
    fn read(
        connection: &rusqlite::Connection,
        task_id: &str,
    ) -> Result<Option<Self>, RepositoryError> {
        let Some(task) = TaskRepository::new(connection, &SystemStamps).get_by_id(task_id)? else {
            return Ok(None);
        };
        let lane =
            SwimlaneRepository::new(connection, &SystemStamps).get_by_id(&task.swimlane_id)?;
        let role = lane
            .and_then(|lane| lane.role)
            .and_then(|role| role.known());
        Ok(Some(Self { task, role }))
    }
}

/// The Design agents. The app makes one, and calls it for the events of its sessions.
pub struct DesignAgents {
    parts: DesignAgentParts,
    /// Never held while anything outside this file is asked.
    state: Mutex<State>,
    /// Held while a conversation is written, so that an end waits for a write that began before it. The
    /// sessions are never asked under it, because they call [`DesignAgents::session_changed`].
    recording: Mutex<Recording>,
    turns: TurnWrites,
}

/// The right to end a session, which one caller gets.
struct Ending {
    has_exited: watch::Sender<bool>,
    exit: watch::Receiver<bool>,
}

impl Ending {
    /// Takes the session out of what [`DesignAgents::sessions_of`] answers. A start waits for its exit from
    /// here on. `None` when another caller ends it.
    fn claim(state: &mut State, session_id: &str, task_id: &str) -> Option<Self> {
        if !state.ended.insert(session_id.to_owned()) {
            return None;
        }
        let (has_exited, exit) = watch::channel(false);
        state.ending.insert(task_id.to_owned(), exit.clone());
        Some(Self { has_exited, exit })
    }
}

fn broke_off() -> PartError {
    Caught::named("Error", "The end of a Design agent broke off").into()
}

impl DesignAgents {
    #[must_use]
    pub fn new(parts: DesignAgentParts) -> Arc<Self> {
        Arc::new(Self {
            parts,
            state: Mutex::default(),
            recording: Mutex::default(),
            turns: TurnWrites::default(),
        })
    }

    fn sessions_of(&self, task_id: &str) -> Vec<Session> {
        let mut sessions = self.parts.sessions.list();
        let state = lock(&self.state);
        sessions.retain(|session| {
            drawn_task(session) == Some(task_id) && !state.ended.contains(&session.id)
        });
        sessions
    }

    fn live_of(&self, task_id: &str) -> Option<Session> {
        let mut sessions = self.sessions_of(task_id).into_iter();
        sessions.find(|session| is_live_session_status(session.status))
    }

    /// `designChoiceFor(context, projectId)`
    fn choice(&self, project_id: &str) -> Result<Option<DesignAgentChoice>, PartError> {
        let Some(project) = self.parts.projects.get(project_id)? else {
            return Ok(None);
        };
        let settings = &self.parts.settings;
        let config = settings.effective(Some(resolve_project_root(&project.path)));
        let choice = design_agent_choice(config.artifacts.as_ref());
        let has_agent = choice.agent.as_ref().is_some_and(|agent| !agent.is_empty());
        Ok(has_agent.then_some(choice))
    }

    /// `chosenDesignAgent(context, projectId)`: the choice as a text, to tell one from another.
    fn chosen(&self, project_id: &str) -> Result<Option<String>, PartError> {
        let choice = self.choice(project_id)?;
        // Texts always serialize.
        Ok(choice.map(|choice| serde_json::to_string(&choice).unwrap_or_default()))
    }

    /// `designAgentPublishing(context, projectId)`: how the chosen agent publishes a page, if it can.
    ///
    /// # Errors
    ///
    /// When the project cannot be read.
    pub fn publishing(
        &self,
        project_id: &str,
    ) -> Result<Option<Arc<dyn ArtifactPublishing>>, PartError> {
        let agent = self.choice(project_id)?.and_then(|choice| choice.agent);
        let adapter = agent.and_then(|agent| self.parts.designers.designer(&agent));
        Ok(adapter.and_then(|adapter| adapter.artifact_publishing()))
    }

    /// `designAgentIsSet(context, projectId)`
    ///
    /// # Errors
    ///
    /// When the project cannot be read.
    pub fn is_set(&self, project_id: &str) -> Result<bool, PartError> {
        Ok(self.choice(project_id)?.is_some())
    }

    /// `designAgentIsUp(context, taskId)`: it runs and is past its start.
    pub fn is_up(&self, task_id: &str) -> bool {
        // The session first: a start that ends in between is then read as still under way, never as an agent
        // that is up before its time.
        self.live_of(task_id).is_some() && !self.is_starting(task_id)
    }

    /// `liveDesignAgentSessionId(context, taskId)`
    pub fn live_session(&self, task_id: &str) -> Option<String> {
        self.live_of(task_id).map(|session| session.id)
    }

    /// `designAgentStarting(taskId)`
    pub fn is_starting(&self, task_id: &str) -> bool {
        lock(&self.state).starting.contains_key(task_id)
    }

    /// `designAgentSessionFor(context, projectId, taskId, startedBy)`: the session that takes a message for
    /// the Design agent of a task. Starts it when none runs, and answers `None` when Settings names none.
    ///
    /// # Errors
    ///
    /// When the agent does not start, or waits for an answer in its terminal.
    pub async fn session_for(
        self: &Arc<Self>,
        project_id: &str,
        task_id: &str,
        started_by: DesignAgentStarter,
    ) -> Result<Option<String>, PartError> {
        let started_on = {
            let mut state = lock(&self.state);
            state.unwanted_at_last_check.remove(task_id);
            state.warmed.shift_remove(task_id)
        };
        let Some(chosen) = self.chosen(project_id)? else {
            return Ok(None);
        };
        // The session first. A start that ended in between would otherwise be missed both ways.
        let live = self.live_of(task_id);
        let pending = {
            let state = lock(&self.state);
            if state.stopping.contains_key(task_id) {
                return Err(refused(ENDED_WHILE_STARTING));
            }
            state.starting.get(task_id).cloned()
        };
        if let Some(pending) = pending {
            return pending.ended().await.map(Some);
        }
        let on_other_choice = started_on.is_some_and(|started_on| started_on != chosen);
        let sessions = &self.parts.sessions;
        let live = live.filter(|live| !on_other_choice || has_user_input(live));
        // One whose shell has not run its line is still starting, and is not started again. Asked before the look,
        // because the line can run during it.
        let was_pending = live
            .as_ref()
            .is_some_and(|live| sessions.is_launch_line_pending(&live.id));
        if let Some(live) = live
            && !sessions.has_agent_left(&live.id).await
        {
            let is_stalled = sessions
                .get(&live.id)
                .is_some_and(|live| live.start_stalled == Some(true));
            if is_stalled {
                if !sessions.await_input_ready(&live.id, Duration::ZERO).await {
                    return Err(refused(START_WAITS_ON_YOU));
                }
                sessions.set_start_stalled(&live.id, false);
            }
            if lock(&self.state).stopping.contains_key(task_id) {
                return Err(refused(ENDED_WHILE_STARTING));
            }
            self.parts.builds.ensure(project_id, task_id);
            self.hand_over(&live.id);
            return Ok(Some(live.id));
        }
        if was_pending {
            if lock(&self.state).stopping.contains_key(task_id) {
                return Err(refused(ENDED_WHILE_STARTING));
            }
            return Err(refused(AGENT_STARTING_REFUSAL));
        }
        let start = self.begin_start(project_id, task_id, started_by, None)?;
        start.ended().await.map(Some)
    }

    /// `beginStart(..)`, or the start that is under way. `warmed_on` is the choice of a start for a view.
    fn begin_start(
        self: &Arc<Self>,
        project_id: &str,
        task_id: &str,
        started_by: DesignAgentStarter,
        warmed_on: Option<String>,
    ) -> Result<Start, PartError> {
        let (outcome, waiting) = watch::channel(None);
        let (abort, aborted) = watch::channel(false);
        let start = Start {
            outcome: waiting,
            abort: Arc::new(abort),
        };
        let starts_check = {
            let mut state = lock(&self.state);
            if state.stopping.contains_key(task_id) {
                return Err(refused(ENDED_WHILE_STARTING));
            }
            if let Some(pending) = state.starting.get(task_id) {
                return Ok(pending.clone());
            }
            state.starting.insert(task_id.to_owned(), start.clone());
            state
                .designed
                .insert(task_id.to_owned(), project_id.to_owned());
            if let Some(chosen) = warmed_on {
                state.warmed.insert(task_id.to_owned(), chosen);
                state.unwanted_at_last_check.remove(task_id);
            }
            !std::mem::replace(&mut state.is_check_running, true)
        };
        if starts_check {
            self.run_closed_check();
        }
        let agents = Arc::clone(self);
        let (project_id, task_id) = (project_id.to_owned(), task_id.to_owned());
        // Whoever wants the agent waits for `start`.
        drop(self.begin(async move {
            // Goes before `outcome` does, also when the start panics, so nobody finds a start that is over.
            let under_way = UnderWay {
                agents: &agents,
                task_id: &task_id,
            };
            let began = Instant::now();
            let started = agents.start(&project_id, &task_id, &Abort(aborted)).await;
            match &started {
                Ok(session_id) => {
                    let (took, task, session) = (began.elapsed(), short(&task_id), short(session_id));
                    let (by, took) = (started_by.as_str(), took.as_millis());
                    tracing::info!(
                        "[DESIGN-AGENT] started by {by} in {took} ms (task {task}, session {session})"
                    );
                    if !lock(&agents.state).stopping.contains_key(&task_id) {
                        agents.parts.builds.ensure(&project_id, &task_id);
                    }
                    agents.hand_over(session_id);
                }
                Err(error) => agents.parts.host.report_preflight_failure(error),
            }
            drop(under_way);
            outcome.send_replace(Some(started));
            Ok(())
        }));
        Ok(start)
    }

    /// `awaitsWorktree(context, project, task)`
    fn awaits_worktree(&self, project: &Project, task: &Task) -> bool {
        if task
            .worktree_path
            .as_ref()
            .is_some_and(|path| !path.is_empty())
        {
            return false;
        }
        let project_root = resolve_project_root(&project.path);
        let is_enabled = self
            .parts
            .settings
            .effective(Some(project_root))
            .git
            .worktrees_enabled;
        if project.remote.as_ref().is_some_and(Option::is_some) {
            return task_uses_worktree(is_enabled, stored_worktree_choice(task.use_worktree));
        }
        self.parts
            .host
            .awaits_worktree(task, project_root, is_enabled)
    }

    fn task_row(&self, project_id: &str, task_id: &str) -> Result<Option<TaskRow>, PartError> {
        let mut row = Ok(None);
        let read =
            &mut |connection: &rusqlite::Connection| row = TaskRow::read(connection, task_id);
        self.parts.databases.with_project(project_id, read)?;
        Ok(row?)
    }

    /// `warmDesignAgent(context, projectId, taskId)`: the Artifacts view of a task opened, so its agent starts
    /// before the first message. A start that fails is told by the message that wants it.
    ///
    /// # Errors
    ///
    /// When the project or the task cannot be read.
    pub fn warm(self: &Arc<Self>, project_id: &str, task_id: &str) -> Result<(), PartError> {
        let Some(chosen) = self.chosen(project_id)? else {
            return Ok(());
        };
        let live = self.live_of(task_id);
        let started_on = {
            let state = lock(&self.state);
            if state.starting.contains_key(task_id) || state.stopping.contains_key(task_id) {
                return Ok(());
            }
            state.warmed.get(task_id).cloned()
        };
        let is_replaced = |live: Session| {
            !has_user_input(&live) && started_on.is_some_and(|started_on| started_on != chosen)
        };
        if live.is_some_and(|live| !is_replaced(live)) {
            return Ok(());
        }
        let (project, row) = (
            self.parts.projects.get(project_id)?,
            self.task_row(project_id, task_id)?,
        );
        let (Some(project), Some(TaskRow { task, role })) = (project, row) else {
            return Ok(());
        };
        if role.is_none()
            && !self.awaits_worktree(&project, &task)
            && !self.parts.host.is_memory_low()
        {
            // It says no only for a task that is ending, which wants no agent.
            let _ = self.begin_start(project_id, task_id, DesignAgentStarter::View, Some(chosen));
        }
        Ok(())
    }

    /// Looks for agents nobody needs every [`CLOSED_CHECK`], until there is none left.
    fn run_closed_check(self: &Arc<Self>) {
        let agents = Arc::downgrade(self);
        self.parts.runtime.spawn(async move {
            loop {
                tokio::time::sleep(CLOSED_CHECK).await;
                let goes_on = agents.upgrade().is_some_and(|agents| agents.end_closed());
                if !goes_on {
                    return;
                }
            }
        });
    }

    /// `endClosedDesignAgents(context)`: ends each agent that was never messaged and whose task is closed at
    /// two checks in a row, and each other one that rests while its task is closed. Whether there is anything
    /// left to check. The app has no need to call it.
    pub fn end_closed(self: &Arc<Self>) -> bool {
        let warmed: Vec<String> = lock(&self.state).warmed.keys().cloned().collect();
        for task_id in warmed {
            if let Err(error) = self.end_unused(&task_id) {
                // It ends this round, as in the original, and the next one comes.
                tracing::warn!(
                    "[DESIGN-AGENT] Could not read which Design agent is chosen: {error}"
                );
                return true;
            }
        }
        let designed: Vec<String> = lock(&self.state).designed.keys().cloned().collect();
        for task_id in designed {
            let Some(session) = self.live_of(&task_id).filter(has_user_input) else {
                continue;
            };
            let is_busy = {
                let state = lock(&self.state);
                state.starting.contains_key(&task_id) || state.stopping.contains_key(&task_id)
            };
            if is_busy || !self.may_end_closed(&session.id) {
                continue;
            }
            let (task, id) = (short(&task_id), short(&session.id));
            tracing::info!(
                "[DESIGN-AGENT] ended after its turn: task closed (task {task}, session {id})"
            );
            self.end_and_report(&session.id, "closed_end");
        }
        let is_live = |session: &Session| {
            drawn_task(session).is_some() && is_live_session_status(session.status)
        };
        let any_live = self.parts.sessions.list().iter().any(is_live);
        let mut state = lock(&self.state);
        state.is_check_running = any_live || !state.warmed.is_empty() || !state.starting.is_empty();
        state.is_check_running
    }

    /// The part of [`Self::end_closed`] for an agent that was started for a view.
    fn end_unused(self: &Arc<Self>, task_id: &str) -> Result<(), PartError> {
        let session = self
            .live_of(task_id)
            .filter(|session| !has_user_input(session));
        let is_starting = self.is_starting(task_id);
        let Some(session) = session.filter(|_| !is_starting) else {
            let mut state = lock(&self.state);
            state.unwanted_at_last_check.remove(task_id);
            if !is_starting {
                state.warmed.shift_remove(task_id);
            }
            return Ok(());
        };
        let chosen = self.chosen(&session.project_id)?;
        let is_open = self.parts.sessions.is_task_open(&session.id);
        let (reason, ending) = {
            let mut state = lock(&self.state);
            // A message that came meanwhile has taken the entry, and wants the agent.
            let Some(started_on) = state.warmed.get(task_id) else {
                return Ok(());
            };
            let reason = if Some(started_on) != chosen.as_ref() {
                "choice changed"
            } else if is_open {
                state.unwanted_at_last_check.remove(task_id);
                return Ok(());
            } else {
                "task closed"
            };
            if state.unwanted_at_last_check.insert(task_id.to_owned()) {
                return Ok(());
            }
            state.warmed.shift_remove(task_id);
            state.unwanted_at_last_check.remove(task_id);
            // Under the same lock, so that a message from now on starts another agent.
            (reason, Ending::claim(&mut state, &session.id, task_id))
        };
        let Some(ending) = ending else {
            return Ok(());
        };
        let (task, id) = (short(task_id), short(&session.id));
        tracing::info!("[DESIGN-AGENT] ended unused: {reason} (task {task}, session {id})");
        self.report_end(self.end_claimed(session, task_id, ending), "unused_end");
        Ok(())
    }

    fn may_end_closed(&self, session_id: &str) -> bool {
        lock(&self.recording).recorded.contains_key(session_id)
            && self.parts.sessions.activity(session_id) == Some(ActivityState::Idle)
            && self.may_end_idle(session_id)
    }

    fn may_end_idle(&self, session_id: &str) -> bool {
        let sessions = &self.parts.sessions;
        !sessions.is_task_open(session_id)
            && requires_user_interaction(sessions.activity(session_id))
            && js::trim(&sessions.pending_draft(session_id).unwrap_or_default()).is_empty()
            && !sessions.has_background_shells(session_id)
    }

    /// `session-changed` and `agent-session-id` of the session manager.
    pub fn session_changed(&self, session_id: &str) {
        self.record_conversation(session_id);
    }

    /// `idle-timeout` of the session manager.
    pub fn idle_timeout(self: &Arc<Self>, session_id: &str) {
        let session = self.parts.sessions.get(session_id);
        let Some(task_id) = session.as_ref().and_then(drawn_task) else {
            return;
        };
        if !self.may_end_idle(session_id) {
            return;
        }
        let (task, id) = (short(task_id), short(session_id));
        tracing::info!("[DESIGN-AGENT] ended idle: idle timeout (task {task}, session {id})");
        self.end_and_report(session_id, "idle_end");
    }

    /// `session-removed` of the session manager. `session` is what was removed.
    pub fn session_removed(&self, session_id: &str, session: Option<&Session>) {
        self.parts.usage.forget_effort(session_id);
        self.designer_ended(session_id, session);
    }

    /// `transient-turn-ended` of the session manager.
    pub fn transient_turn_ended(self: &Arc<Self>, session_id: &str) {
        let session = self.parts.sessions.get(session_id);
        if let Some(session) = session.filter(|session| drawn_task(session).is_some()) {
            self.record_turns(&session);
        }
    }

    /// `activity` of the session manager. The page the agent looked at closes when its turn ends.
    pub fn activity_changed(&self, session_id: &str, activity: ActivityState) {
        if activity != ActivityState::Idle {
            return;
        }
        let session = self.parts.sessions.get(session_id);
        if let Some(task_id) = session.as_ref().and_then(drawn_task) {
            self.close_browser(task_id, "browser_turn_end");
        }
    }

    /// `exit` of the session manager.
    pub fn exited(&self, session_id: &str) {
        self.designer_ended(session_id, self.parts.sessions.get(session_id).as_ref());
    }

    /// Closes the page of a Design agent that ended, unless another one of the task may use it.
    fn designer_ended(&self, session_id: &str, session: Option<&Session>) {
        let Some(task_id) = session.and_then(drawn_task) else {
            return;
        };
        let is_another =
            |other: &Session| other.id != session_id && is_live_session_status(other.status);
        if !self.sessions_of(task_id).iter().any(is_another) {
            self.close_browser(task_id, "browser_agent_end");
        }
    }

    fn close_browser(&self, task_id: &str, stage: &str) {
        if let Err(error) = self.parts.host.close_design_browser(task_id) {
            report_warning(&self.parts.reporter, &error, stage);
        }
    }

    /// `handOver(context, sessionId)`: the agent of the session can take a message.
    fn hand_over(&self, session_id: &str) {
        lock(&self.recording)
            .handed_over
            .insert(session_id.to_owned());
        self.record_conversation(session_id);
    }

    /// The conversation of a session as it is now, with its project and its task. `None` before the first
    /// message.
    fn conversation_of(
        &self,
        session_id: &str,
    ) -> Option<(DesignAgentConversation, String, String)> {
        let sessions = &self.parts.sessions;
        let session = sessions.get(session_id).filter(has_user_input)?;
        let task_id = drawn_task(&session)?.to_owned();
        let conversation = DesignAgentConversation {
            agent_name: sessions
                .agent_name(session_id)
                .filter(|name| !name.is_empty())?,
            agent_session_id: session.agent_session_id.filter(|id| !id.is_empty())?,
            session_id: session_id.to_owned(),
            cwd: session.cwd,
            // Texts always serialize.
            cli_target: sessions
                .cli_target(session_id)
                .and_then(|target| serde_json::to_string(&target).ok()),
            account_id: session.account_id,
            last_turn_ms: session.design_agent_last_turn_ms,
        };
        Some((conversation, session.project_id, task_id))
    }

    /// `recordConversation(context, sessionId)`: keeps the conversation of a session on its task.
    fn record_conversation(&self, session_id: &str) {
        if !lock(&self.recording).handed_over.contains(session_id) {
            return;
        }
        // Two events may come at once, and the older reading must not be the one that stays. So whoever wrote
        // reads again.
        while let Some((conversation, project_id, task_id)) = self.conversation_of(session_id) {
            let text = conversation.to_text();
            let mut recording = lock(&self.recording);
            if !recording.handed_over.contains(session_id)
                || recording.recorded.get(session_id) == Some(&text)
                || !self
                    .parts
                    .conversations
                    .store(&project_id, &task_id, Some(&conversation))
            {
                return;
            }
            recording.recorded.insert(session_id.to_owned(), text);
        }
    }

    fn session_folder(&self, project: &Project, session_id: &str) -> String {
        let project_root = resolve_project_root(&project.path);
        self.parts
            .platform
            .join(&[project_root, ".kangentic", "sessions", session_id])
    }

    /// `removeSessionFolder(sessionDirectory)`: a folder that stays costs only its space.
    async fn remove_session_folder(&self, folder: String) {
        let files = Arc::clone(&self.parts.files);
        let removed = tokio::task::spawn_blocking(move || files.remove_tree(&folder));
        // A folder that stays costs only its space.
        let _ = removed.await;
    }

    /// Runs work to its end, also when nobody waits for it any more. Its part before the first wait is done when
    /// this returns, as with a function of the original. Call it with no lock held.
    fn begin(
        &self,
        work: impl Future<Output = Result<(), PartError>> + Send + 'static,
    ) -> BoxFuture<'static, Result<(), PartError>> {
        let work = AssertUnwindSafe(work).catch_unwind();
        let mut work = work
            .map(|done| done.unwrap_or_else(|_| Err(broke_off())))
            .boxed();
        let runtime = &self.parts.runtime;
        let first_part = {
            let _entered = runtime.enter();
            work.as_mut().now_or_never()
        };
        if let Some(done) = first_part {
            return Box::pin(std::future::ready(done));
        }
        let running = runtime.spawn(work);
        Box::pin(async move { running.await.unwrap_or_else(|_| Err(broke_off())) })
    }

    /// Ends a session that nobody waits for.
    fn end_and_report(self: &Arc<Self>, session_id: &str, stage: &'static str) {
        self.report_end(self.end_session(session_id), stage);
    }

    fn report_end(
        self: &Arc<Self>,
        ended: BoxFuture<'static, Result<(), PartError>>,
        stage: &'static str,
    ) {
        let agents = Arc::clone(self);
        self.parts.runtime.spawn(async move {
            if let Err(error) = ended.await {
                report_stage(&agents.parts.reporter, &error, stage);
            }
        });
    }

    /// `endDesignAgentSession(context, sessionId)`: ends one session, and keeps its conversation. The session is
    /// gone from the list when this returns. The future ends once its agent has exited, and goes on when it is
    /// dropped.
    pub fn end_session(
        self: &Arc<Self>,
        session_id: &str,
    ) -> BoxFuture<'static, Result<(), PartError>> {
        let claimed = self.parts.sessions.get(session_id).and_then(|session| {
            let task_id = drawn_task(&session)?.to_owned();
            let ending = Ending::claim(&mut lock(&self.state), session_id, &task_id)?;
            Some(self.end_claimed(session, &task_id, ending))
        });
        claimed.unwrap_or_else(|| Box::pin(std::future::ready(Ok(()))))
    }

    /// Ends the session that `ending` was got for.
    fn end_claimed(
        self: &Arc<Self>,
        session: Session,
        task_id: &str,
        ending: Ending,
    ) -> BoxFuture<'static, Result<(), PartError>> {
        let parts = &self.parts;
        let session_id = session.id.as_str();
        let Ending { has_exited, exit } = ending;
        parts.usage.capture_in_project(&session);
        self.record_turns(&session);
        parts.usage.forget_effort(session_id);
        {
            let mut recording = lock(&self.recording);
            recording.handed_over.remove(session_id);
            recording.recorded.remove(session_id);
        }
        parts.briefs.forget(session_id);
        parts.guides.forget(session_id);
        parts.sessions.kill(session_id);
        let exited = parts.sessions.await_exit(session_id);
        parts.sessions.remove(session_id);
        let (agents, task_id) = (Arc::clone(self), task_id.to_owned());
        self.begin(async move {
            exited.await;
            {
                let mut state = lock(&agents.state);
                let is_ours = |ending: &watch::Receiver<bool>| ending.same_channel(&exit);
                if state.ending.get(&task_id).is_some_and(is_ours) {
                    state.ending.remove(&task_id);
                }
            }
            has_exited.send_replace(true);
            if agents.live_of(&task_id).is_none() && !agents.is_starting(&task_id) {
                agents.parts.builds.stop(&task_id).await;
            }
            if let Some(project) = agents.parts.projects.get(&session.project_id)? {
                let folder = agents.session_folder(&project, &session.id);
                agents.remove_session_folder(folder).await;
            }
            Ok(())
        })
    }

    /// `endDesignAgentFor(context, projectId, taskId)`: the task ended, so its Design agent does, and its
    /// conversation is forgotten. Nothing starts for the task until the future ends. It goes on when it is
    /// dropped.
    pub fn end_for(
        self: &Arc<Self>,
        project_id: Option<&str>,
        task_id: &str,
    ) -> BoxFuture<'static, Result<(), PartError>> {
        let stopping = Stopping::begin(self, task_id);
        let agents = Arc::clone(self);
        let (project_id, task_id) = (project_id.map(str::to_owned), task_id.to_owned());
        self.begin(async move {
            agents.stop_all_of(stopping).await?;
            if let Some(project_id) = project_id.filter(|id| !id.is_empty()) {
                agents
                    .parts
                    .conversations
                    .store(&project_id, &task_id, None);
            }
            Ok(())
        })
    }

    /// `endDesignAgentsOfProject(context, projectId)`: ends the agents of a project that closes. Their
    /// conversations are kept.
    pub fn end_of_project(
        self: &Arc<Self>,
        project_id: &str,
    ) -> BoxFuture<'static, Result<(), PartError>> {
        let designed: Vec<String> = {
            let state = lock(&self.state);
            let of_project = state
                .designed
                .iter()
                .filter(|(_, project)| *project == project_id);
            of_project.map(|(task_id, _)| task_id.clone()).collect()
        };
        let stopping: Vec<_> = designed
            .iter()
            .map(|task_id| Stopping::begin(self, task_id))
            .collect();
        let (agents, project_id) = (Arc::clone(self), project_id.to_owned());
        self.begin(async move {
            let stops = stopping
                .into_iter()
                .map(|stopping| agents.stop_all_of(stopping));
            let (stopped, ()) = tokio::join!(
                join_all(stops),
                agents.parts.builds.stop_of_project(&project_id)
            );
            stopped.into_iter().collect()
        })
    }

    /// `stopDesignAgentsOf(context, taskId)`
    async fn stop_all_of(self: &Arc<Self>, stopping: Stopping) -> Result<(), PartError> {
        let task_id = &stopping.task_id;
        let (is_designed, start) = {
            let state = lock(&self.state);
            (
                state.designed.contains_key(task_id),
                state.starting.get(task_id).cloned(),
            )
        };
        if !is_designed {
            self.parts.builds.stop(task_id).await;
            return Ok(());
        }
        if let Some(start) = start {
            start.abort.send_replace(true);
            // Whoever wanted the agent hears of it.
            let _ = start.ended().await;
        }
        let sessions = self.sessions_of(task_id);
        let ended = join_all(sessions.iter().map(|session| self.end_session(&session.id))).await;
        ended.into_iter().collect::<Result<(), _>>()?;
        self.parts.builds.stop(task_id).await;
        let mut state = lock(&self.state);
        if !state.starting.contains_key(task_id) {
            state.designed.shift_remove(task_id);
        }
        Ok(())
    }
}

/// A start in [`State::starting`], for as long as this lives.
struct UnderWay<'a> {
    agents: &'a DesignAgents,
    task_id: &'a str,
}

impl Drop for UnderWay<'_> {
    fn drop(&mut self) {
        lock(&self.agents.state).starting.remove(self.task_id);
    }
}

/// An end in [`State::stopping`], for as long as this lives.
struct Stopping {
    agents: Weak<DesignAgents>,
    task_id: String,
}

impl Stopping {
    fn begin(agents: &Arc<DesignAgents>, task_id: &str) -> Self {
        *lock(&agents.state)
            .stopping
            .entry(task_id.to_owned())
            .or_default() += 1;
        Self {
            agents: Arc::downgrade(agents),
            task_id: task_id.to_owned(),
        }
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        let Some(agents) = self.agents.upgrade() else {
            return;
        };
        let mut state = lock(&agents.state);
        if let Some(count) = state.stopping.get_mut(&self.task_id) {
            *count -= 1;
            if *count == 0 {
                state.stopping.remove(&self.task_id);
            }
        }
    }
}
