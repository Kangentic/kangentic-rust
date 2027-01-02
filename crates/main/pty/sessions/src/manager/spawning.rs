//! Starting sessions: the slots, the line of starts, hidden starts, and taking back what a host kept running.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, join_all};
use indexmap::{IndexMap, IndexSet};
use kangentic_activity_tracking::local_time::iso_text;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_host::client::AdoptedSession;
use kangentic_pty_host::protocol::HostCommand;
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::launch_reports::FailureReports;
use kangentic_pty_lifecycle::lifecycle::session_spawn_flow::{RejoinSpawn, SpawnError, SpawnFlow};
use kangentic_pty_lifecycle::pty_handle::PtyHandle;
use kangentic_pty_lifecycle::remote_sessions::RemoteSessions;
use kangentic_pty_lifecycle::session_host::{PtyExit, SpawnSessions};
use kangentic_pty_lifecycle::session_row::{Grid, SessionRow};
use kangentic_pty_lifecycle::spawn::agent_start_refused::{AgentStartRefusedError, StartRefusal};
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_remote_hosts::sessions::rejoin_sessions::RunSoFar;
use kangentic_shared_domain::sessions::{is_shell_pane_session, takes_no_agent_slot};
use kangentic_shared_types::{
    Number, PtyResizeOrigin, Session, SessionResumer, SessionStatus, SessionUsageModel,
    SpawnSessionInput, StartBlockedReason,
};
use kangentic_transition_engine::spawn::column_capacity::ColumnHolder;
use serde_json::json;
use tokio::sync::oneshot;
use uuid::Uuid;

use super::SessionManager;
use super::grids::{DEFAULT_PTY_GRID, MOBILE_USABLE_MIN_ROWS};
use super::link::Link;
use crate::agent::SessionAgent;
use crate::events::{ManagerEvent, SessionResumed};
use crate::queue::{GatedInput, QueueGate, is_column_exempt};
use crate::registry::{ManagedSession, SessionCounts, SuspendedPlaceholderInput};
use crate::reports::launch::facts::label_of;
use crate::reports::launch::{LaunchStep, PreflightFailure};
use crate::reports::logged;
use crate::turns::{Answer, begin, next_turn, settled, within};

/// How long an end waits for the starts it cancelled.
const SPAWN_SETTLE_TIMEOUT: Duration = Duration::from_secs(10);

/// The model and effort a queued start is to have instead.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandSettings {
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// `rebuildCommand`: the same start's command with other settings.
pub type RebuildCommand = Rc<dyn Fn(&CommandSettings) -> Result<String, Caught>>;

/// `SpawnSessionInput`, with what cannot be written down as data.
#[derive(Clone)]
pub struct StartInput {
    pub input: SpawnSessionInput,
    /// `agentParser`. `None` for a plain shell.
    pub agent: Option<Rc<dyn SessionAgent>>,
    pub rebuild_command: Option<RebuildCommand>,
}

impl From<SpawnSessionInput> for StartInput {
    fn from(input: SpawnSessionInput) -> Self {
        Self {
            input,
            agent: None,
            rebuild_command: None,
        }
    }
}

impl StartInput {
    pub(super) fn request(&self) -> SpawnRequest {
        SpawnRequest {
            input: self.input.clone(),
            agent: self.agent.clone().map(|agent| agent as Rc<dyn AgentParser>),
        }
    }
}

/// What a start in the queue has beyond its input.
pub(super) struct QueuedStart {
    agent: Option<Rc<dyn SessionAgent>>,
    rebuild_command: Option<RebuildCommand>,
}

/// `RemoteSessionAdoption`: a session that a host kept running. Its input names the session and the host.
#[derive(Clone)]
pub struct RemoteAdoption {
    pub start: StartInput,
    pub run_so_far: Option<RunSoFar>,
    pub model_so_far: Option<SessionUsageModel>,
    pub occupancy_so_far: Option<f64>,
    /// The command and prompt the agent was started with. An id in them is not its own.
    pub opening_text: Option<String>,
}

/// Why there is no session.
#[derive(Debug, Clone, thiserror::Error)]
pub enum StartError {
    #[error("Cannot spawn session during shutdown")]
    ShuttingDown,
    #[error("No agent slot is free for an early launch")]
    NoSlotForEarlyLaunch,
    /// Taking it over comes before every start, so nobody is meant to see this.
    #[error("The task's agent still works from before the update")]
    AgentWorksOn,
    #[error("{0}")]
    Spawn(Rc<SpawnError>),
    /// The host was not asked, or did not say, whether it still has the session.
    #[error("{0}")]
    Adoption(HostRequestError),
}

impl From<SpawnError> for StartError {
    fn from(error: SpawnError) -> Self {
        Self::Spawn(Rc::new(error))
    }
}

impl StartError {
    /// The agent cannot start like this.
    #[must_use]
    pub fn refusal(&self) -> Option<&AgentStartRefusedError> {
        match self {
            Self::Spawn(error) => match &**error {
                SpawnError::Refused(refusal) => Some(refusal),
                _ => None,
            },
            _ => None,
        }
    }

    /// `isAbortError(error)`: the session was ended while it was being started.
    #[must_use]
    pub fn is_abort(&self) -> bool {
        matches!(self, Self::Spawn(error) if matches!(**error, SpawnError::Ended))
    }
}

impl From<StartError> for Caught {
    fn from(error: StartError) -> Self {
        match &error {
            StartError::Spawn(spawn) => Self::named(spawn.name(), &error.to_string()),
            StartError::Adoption(request) => super::caught(request),
            _ => Self::named("Error", &error.to_string()),
        }
    }
}

/// A start that is under way.
pub(super) struct InFlightSpawn {
    pub(super) task_id: String,
    project_id: String,
    column_exempt: bool,
    cancelled: Cell<bool>,
    /// Set for a terminal that came too late and is being ended.
    abandoned: Cell<Option<LocalBoxFuture<'static, ()>>>,
    /// Stays true once `abandoned` is waited for.
    is_abandoned: Cell<bool>,
    settled: Answer<()>,
}

impl InFlightSpawn {
    /// It was called off and its terminal was ended. It stays under way until that one exits.
    pub(super) const fn is_let_go(&self) -> bool {
        self.cancelled.get() && self.is_abandoned.get()
    }
}

fn whole(side: Number) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cast of a float stops at the ends of the range"
    )]
    let side = side.get() as u32;
    side
}

fn is_row_column_exempt(session: &ManagedSession) -> bool {
    is_column_exempt(&GatedInput {
        task_id: &session.task_id,
        project_id: &session.project_id,
        transient: session.transient,
        workflow_id: session.workflow_id.as_deref(),
        shell_for: session.shell_for.as_ref(),
        design_agent_for: session.design_agent_for.as_deref(),
    })
}

/// `{ ...input, id }` as the row of a start that waits.
fn queued_row(id: &str, start: &StartInput, now_ms: f64) -> ManagedSession {
    let input = &start.input;
    let placeholder = ManagedSession::placeholder();
    ManagedSession {
        id: id.to_owned(),
        task_id: input.task_id.clone(),
        project_id: input.project_id.clone(),
        cwd: input.cwd.clone(),
        command_cwd: input.cwd.clone(),
        started_at: iso_text(now_ms).unwrap_or_default(),
        resuming: input.resuming.unwrap_or_default(),
        transient: input.transient.unwrap_or_default(),
        workflow_id: input.workflow_id.clone().flatten(),
        shell_for: input.shell_for.clone().flatten(),
        design_agent_for: input.design_agent_for.clone().flatten(),
        command_terminal_slot: input.command_terminal_slot.clone().flatten(),
        command_terminal_branch: input.command_terminal_branch.clone().flatten().into(),
        isolated_swimlane_id: input.isolated_swimlane_id.clone(),
        exit_sequence: input
            .exit_sequence
            .clone()
            .unwrap_or_else(|| placeholder.exit_sequence.clone()),
        agent_parser: start
            .agent
            .clone()
            .map(|agent| agent as Rc<dyn AgentParser>),
        agent: start.agent.clone(),
        permission_mode: input.permission_mode.clone().flatten(),
        status: Cell::new(SessionStatus::Queued),
        ..placeholder
    }
}

impl SessionManager {
    /// `setShell(shell)`. `None` and an empty text stand for the system's own.
    pub fn set_shell(&self, shell: Option<String>) {
        *self.configured_shell.borrow_mut() = shell;
    }

    /// `getShell()`
    pub fn shell(&self) -> LocalBoxFuture<'static, String> {
        let configured = self.configured_shell.borrow().clone();
        let shells = self.parts.shells.clone();
        Box::pin(async move {
            // The caller goes on first, also when the shell is known.
            next_turn().await;
            match configured.filter(|shell| !shell.is_empty()) {
                Some(shell) => shell,
                None => shells.default_shell().await,
            }
        })
    }

    pub(super) fn active_count(&self) -> usize {
        self.spawning.get() + self.registry.count_running()
    }

    /// Waits for these starts, which were cancelled, but not for ever.
    pub(super) fn await_spawns_settled(
        &self,
        spawns: Vec<Rc<InFlightSpawn>>,
    ) -> LocalBoxFuture<'static, ()> {
        let main = self.parts.main.clone();
        Box::pin(async move {
            if spawns.is_empty() {
                return;
            }
            let all = join_all(spawns.iter().map(|spawn| spawn.settled.clone()));
            if within(&main, SPAWN_SETTLE_TIMEOUT, all).await.is_none() {
                tracing::warn!(
                    "[SessionManager] a cancelled spawn did not settle in time; its PTY may still hold the working directory"
                );
            }
        })
    }

    pub(super) fn in_flight_spawn(&self, session_id: &str) -> Option<Rc<InFlightSpawn>> {
        self.in_flight.borrow().get(session_id).cloned()
    }

    pub(super) fn in_flight_spawns_of(&self, task_id: &str) -> Vec<Rc<InFlightSpawn>> {
        let in_flight = self.in_flight.borrow();
        let of_task = in_flight.values().filter(|spawn| spawn.task_id == task_id);
        of_task.cloned().collect()
    }

    pub(super) fn cancel_spawn_in_flight(&self, session_id: &str) {
        if let Some(spawn) = self.in_flight_spawn(session_id) {
            self.mark_spawn_cancelled(session_id, &spawn);
        }
    }

    pub(super) fn cancel_task_spawns_in_flight(&self, task_id: &str) {
        let in_flight = self.in_flight.borrow().clone();
        for (session_id, spawn) in in_flight {
            if spawn.task_id == task_id {
                self.mark_spawn_cancelled(&session_id, &spawn);
            }
        }
    }

    fn mark_spawn_cancelled(&self, session_id: &str, spawn: &InFlightSpawn) {
        if !spawn.cancelled.replace(true) {
            self.post(HostCommand::CancelSpawn {
                session_id: session_id.to_owned(),
            });
        }
    }

    #[must_use]
    pub fn queued_count(&self) -> usize {
        self.queue.len()
    }

    #[must_use]
    pub fn agent_slots_in_use(&self) -> usize {
        self.active_count()
    }

    /// How many starts wait for a slot, those that wait for their column aside.
    #[must_use]
    pub fn waiting_for_slot_count(&self) -> usize {
        self.queue.len().saturating_sub(self.queue.blocked_count())
    }

    /// Infinity while the queue is off.
    #[must_use]
    pub fn free_agent_slots(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "nobody runs 2^53 agents")]
        let taken = (self.active_count() + self.waiting_for_slot_count()) as f64;
        (self.queue.max_concurrent_sessions() - taken).max(0.0)
    }

    pub fn set_queue_gate(&self, gate: Rc<dyn QueueGate>) {
        self.queue.set_gate(gate);
    }

    #[must_use]
    pub fn column_blocks(&self, input: &GatedInput<'_>) -> bool {
        self.queue.gate_blocks(input)
    }

    /// Something that held a start back is gone.
    pub fn drain_queue(&self) {
        if self.queue.is_empty() {
            return;
        }
        self.queue.notify_slot_freed();
        self.emit(&ManagerEvent::QueueChanged);
    }

    /// The starts that wait, first to last.
    #[must_use]
    pub fn queued_inputs(&self) -> Vec<SpawnSessionInput> {
        self.queue.entries()
    }

    /// `rebuildQueuedCommand(sessionId, settings)`: whether the start waits and has the new command.
    pub fn rebuild_queued_command(&self, session_id: &str, settings: &CommandSettings) -> bool {
        let rebuild = self
            .queued
            .borrow()
            .get(session_id)
            .and_then(|start| start.rebuild_command.clone());
        match rebuild.map(|rebuild| rebuild(settings)) {
            None => false,
            Some(Ok(command)) => self.queue.replace_command(session_id, &command),
            Some(Err(error)) => {
                self.report(&error, "queued_command_rebuild");
                tracing::error!(
                    "[SessionManager] Could not rebuild the queued command for session {}: {}",
                    label_of(session_id),
                    logged(&error)
                );
                false
            }
        }
    }

    /// `holdColumnSlot(projectId, taskId)`: keeps the task's place in its column while it starts again. The
    /// answer gives the place up.
    pub fn hold_column_slot(&self, project_id: &str, task_id: &str) -> Box<dyn FnOnce()> {
        let holds_slot = self
            .column_holders()
            .iter()
            .any(|holder| holder.project_id == project_id && holder.task_id == task_id);
        if !holds_slot {
            return Box::new(|| {});
        }
        let hold = Rc::new(ColumnHolder {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
            session_id: None,
        });
        self.column_holds.borrow_mut().push(hold.clone());
        let this = self.this.clone();
        Box::new(move || {
            if let Some(manager) = this.upgrade() {
                manager
                    .column_holds
                    .borrow_mut()
                    .retain(|held| !Rc::ptr_eq(held, &hold));
                manager.drain_queue();
            }
        })
    }

    /// `listColumnClaims(projectId)`: the tasks that have a place in their column or wait for one.
    #[must_use]
    pub fn column_claims(&self, project_id: &str) -> IndexSet<String> {
        let holders = self.column_holders().into_iter();
        let mut claims: IndexSet<String> = holders
            .filter(|holder| holder.project_id == project_id)
            .map(|holder| holder.task_id)
            .collect();
        for input in self.queue.entries() {
            if input.project_id == project_id && !is_column_exempt(&GatedInput::from(&input)) {
                claims.insert(input.task_id);
            }
        }
        claims
    }

    /// `listColumnHolders()`: one for each task that takes a place in its column.
    #[must_use]
    pub fn column_holders(&self) -> Vec<ColumnHolder> {
        let mut holders: IndexMap<(String, String), ColumnHolder> = IndexMap::new();
        let mut add = |holder: ColumnHolder| {
            holders.insert((holder.project_id.clone(), holder.task_id.clone()), holder);
        };
        for session in self.registry.values() {
            if session.status.get() == SessionStatus::Running && !is_row_column_exempt(&session) {
                add(ColumnHolder {
                    project_id: session.project_id.clone(),
                    task_id: session.task_id.clone(),
                    session_id: Some(session.id.clone()),
                });
            }
        }
        for (session_id, spawn) in self.in_flight.borrow().iter() {
            if !spawn.cancelled.get() && !spawn.column_exempt {
                add(ColumnHolder {
                    project_id: spawn.project_id.clone(),
                    task_id: spawn.task_id.clone(),
                    session_id: Some(session_id.clone()),
                });
            }
        }
        for hold in self.column_holds.borrow().iter() {
            add((**hold).clone());
        }
        holders.into_values().collect()
    }

    #[must_use]
    pub fn session_counts(&self) -> SessionCounts {
        self.registry.session_counts()
    }

    /// `spawn(input)`: starts a session, or puts it in the line when no slot is free. It goes on whether anybody
    /// waits for the answer or not.
    pub fn spawn(
        self: &Rc<Self>,
        start: impl Into<StartInput>,
    ) -> Answer<Result<Session, StartError>> {
        begin(&self.parts.main, self.clone().run_spawn(start.into()))
    }

    fn release_hold(&self, start: &StartInput, session_id: &str) {
        let agent = start
            .agent
            .as_deref()
            .map(|agent| agent as &dyn AgentParser);
        self.parts
            .holds
            .release(agent, &start.input.cwd, session_id);
    }

    async fn run_spawn(self: Rc<Self>, start: StartInput) -> Result<Session, StartError> {
        let given_id = start.input.id.clone().filter(|id| !id.is_empty());
        if self.is_shutting_down() {
            if let Some(id) = &given_id {
                self.release_hold(&start, id);
            }
            return Err(StartError::ShuttingDown);
        }
        if start.input.shell_for.is_none() && self.is_task_kept(&start.input.task_id) {
            if let Some(id) = &given_id {
                self.release_hold(&start, id);
            }
            return Err(StartError::AgentWorksOn);
        }
        if start.input.input_in_alternate_screen == Some(true)
            && let Some(id) = &given_id
        {
            self.input_in_alternate_screen
                .borrow_mut()
                .insert(id.clone());
        }
        if start.input.hidden_until_adopted == Some(true) {
            return self.spawn_hidden(start).await;
        }
        let has_hidden = !self.hidden.borrow().is_empty();
        if has_hidden && !start.input.task_id.is_empty() {
            self.discard_hidden_of(&start.input.task_id).await;
        }
        if self
            .queue
            .should_queue(Some(&GatedInput::from(&start.input)))
        {
            return Ok(self.enqueue(start));
        }
        let takes_slot = !takes_no_agent_slot(&GatedInput::from(&start.input));
        if takes_slot {
            self.spawning.set(self.spawning.get() + 1);
        }
        let started = self.do_spawn(start.clone(), None).await;
        if let Some(refusal) = started.as_ref().err().and_then(StartError::refusal) {
            if let Some(id) = &given_id {
                self.input_in_alternate_screen.borrow_mut().remove(id);
            }
            self.show_refused_start(&start.input, refusal.reason());
        }
        if takes_slot {
            self.spawning.set(self.spawning.get() - 1);
        }
        self.queue.notify_slot_freed();
        started
    }

    fn enqueue(&self, start: StartInput) -> Session {
        let id = start
            .input
            .id
            .clone()
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let session = self.registry.set(queued_row(&id, &start, self.now()));
        self.queued.borrow_mut().insert(
            id.clone(),
            QueuedStart {
                agent: start.agent,
                rebuild_command: start.rebuild_command,
            },
        );
        self.queue.enqueue(SpawnSessionInput {
            id: Some(id),
            ..start.input
        });
        self.session_changed(&session);
        session.to_session()
    }

    /// The queue lets a start go.
    pub(super) fn spawn_from_queue(
        self: &Rc<Self>,
        input: SpawnSessionInput,
    ) -> LocalBoxFuture<'static, Result<(), Caught>> {
        let manager = self.clone();
        let session_id = input.id.clone().unwrap_or_default();
        let queued = self.queued.borrow_mut().remove(&session_id);
        let start = StartInput {
            input,
            agent: queued.and_then(|start| start.agent),
            rebuild_command: None,
        };
        Box::pin(async move {
            manager.spawning.set(manager.spawning.get() + 1);
            let started = manager.do_spawn(start.clone(), None).await;
            let result = manager.settle_queued_start(&start, &session_id, started);
            manager.spawning.set(manager.spawning.get() - 1);
            result
        })
    }

    fn settle_queued_start(
        &self,
        start: &StartInput,
        session_id: &str,
        started: Result<Session, StartError>,
    ) -> Result<(), Caught> {
        let Err(error) = started else {
            return Ok(());
        };
        if error.is_abort() {
            return Ok(());
        }
        let Some(refusal) = error.refusal().filter(|_| !session_id.is_empty()) else {
            return Err(error.into());
        };
        if matches!(refusal.refusal, StartRefusal::BatchShimUnresolved { .. }) {
            self.parts
                .launches
                .report_preflight_failure(PreflightFailure {
                    cause: "queued_start",
                    error: Some(refusal.clone().into()),
                    agent: start.input.agent_name.as_deref(),
                    agent_cli_version: None,
                    start_path: start.input.start_path,
                    is_already_counted: false,
                });
        }
        self.refuse_queued_start(session_id, refusal);
        Ok(())
    }

    /// The task shows why its agent did not start, on the row it has or on a new one.
    fn show_refused_start(&self, input: &SpawnSessionInput, reason: StartBlockedReason) {
        if input.transient == Some(true) {
            return;
        }
        let placeholder = self.register_suspended_placeholder(SuspendedPlaceholderInput {
            task_id: input.task_id.clone(),
            project_id: input.project_id.clone(),
            cwd: input.cwd.clone(),
            start_blocked_reason: Some(reason),
            suspended_by: None,
        });
        if placeholder.is_some() {
            return;
        }
        let rows = self.registry.list_by_task_id(&input.task_id);
        let mut paused = rows
            .iter()
            .filter(|row| row.status.get() == SessionStatus::Suspended);
        if let Some(paused) = paused.next() {
            self.mark_start_blocked(&paused.id, reason);
        }
    }

    fn refuse_queued_start(&self, session_id: &str, refused: &AgentStartRefusedError) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        tracing::warn!(
            "[SessionManager] Refused to start queued session {}: {refused}",
            label_of(session_id)
        );
        let is_taken_on = !session.transient
            && self.emit(&ManagerEvent::AgentStartRefused {
                session_id: session_id.to_owned(),
                session: Box::new(session.to_session()),
                refused: Rc::new(refused.clone()),
            });
        if !is_taken_on {
            self.retire_refused_start(session_id);
        }
    }

    /// An agent that starts ahead of its task's own start. It never waits in the line.
    async fn spawn_hidden(self: &Rc<Self>, mut start: StartInput) -> Result<Session, StartError> {
        let id = start.input.id.clone();
        let id = id.unwrap_or_else(|| Uuid::new_v4().to_string());
        if self
            .queue
            .should_queue(Some(&GatedInput::from(&start.input)))
        {
            self.release_hold(&start, &id);
            self.input_in_alternate_screen.borrow_mut().remove(&id);
            return Err(StartError::NoSlotForEarlyLaunch);
        }
        self.hidden.borrow_mut().insert(id.clone());
        self.spawning.set(self.spawning.get() + 1);
        start.input.id = Some(id.clone());
        let started = self.do_spawn(start, None).await;
        match &started {
            Ok(session) => {
                if session.status != SessionStatus::Running && self.registry.has(&id) {
                    self.remove(&id);
                }
            }
            Err(_) => {
                let row = self.registry.get(&id);
                let has_terminal = row.as_ref().is_some_and(|row| row.pty.borrow().is_some());
                if has_terminal {
                    self.kill(&id);
                    let exited = self.await_exit(&id);
                    self.remove(&id);
                    exited.await;
                } else if row.is_some() {
                    self.remove(&id);
                } else {
                    self.hidden.borrow_mut().remove(&id);
                }
                self.input_in_alternate_screen.borrow_mut().remove(&id);
            }
        }
        self.spawning.set(self.spawning.get() - 1);
        self.queue.notify_slot_freed();
        started
    }

    /// The task's own start takes the place of an agent nobody took over.
    async fn discard_hidden_of(&self, task_id: &str) {
        let mut exits = Vec::new();
        for session in self.registry.list_by_task_id(task_id) {
            if !self.is_hidden(&session.id) {
                continue;
            }
            tracing::info!(
                "[SessionManager] Ending the hidden early agent {} of task {}: the task's own spawn is starting",
                label_of(&session.id),
                label_of(task_id)
            );
            self.kill(&session.id);
            exits.push(self.await_exit(&session.id));
            self.remove(&session.id);
        }
        join_all(exits).await;
    }

    /// `adoptRemoteSession(input)`: `None` when the host no longer has it.
    pub fn adopt_remote_session(
        self: &Rc<Self>,
        adoption: RemoteAdoption,
    ) -> Answer<Result<Option<Session>, StartError>> {
        let id = adoption.start.input.id.clone().unwrap_or_default();
        let held = self.registry.get(&id);
        if let Some(held) = held.filter(|held| held.status.get() == SessionStatus::Running) {
            return settled(Ok(Some(held.to_session())));
        }
        if let Some(under_way) = self.adoptions.borrow().get(&id) {
            return under_way.clone();
        }
        let (manager, own_id) = (self.clone(), id.clone());
        let taken_back = async move {
            let taken_back = manager.take_back_remote_session(adoption).await;
            manager.adoptions.borrow_mut().remove(&own_id);
            taken_back
        };
        let answer = begin(&self.parts.main, taken_back);
        if answer.peek().is_none() {
            self.adoptions.borrow_mut().insert(id, answer.clone());
        }
        answer
    }

    async fn take_back_remote_session(
        self: &Rc<Self>,
        adoption: RemoteAdoption,
    ) -> Result<Option<Session>, StartError> {
        let mut start = adoption.start;
        let (Some(id), Some(remote)) = (start.input.id.clone(), start.input.remote.clone()) else {
            return Ok(None);
        };
        let restored = start.input.restored_grid.as_ref();
        let grid = restored.map_or(DEFAULT_PTY_GRID, |grid| Grid {
            cols: whole(grid.cols),
            rows: whole(grid.rows),
        });
        let asked = [AdoptedSession {
            session_id: id.clone(),
            columns: grid.cols,
            rows: grid.rows,
        }];
        let adopted = self
            .parts
            .host
            .adopt_remote_sessions(&remote.host_id, &asked);
        let mut adopted = adopted.await.map_err(StartError::Adoption)?;
        let Some(pty) = adopted.swap_remove(&id).flatten() else {
            return Ok(None);
        };
        start.input.command = String::new();
        start.input.resuming = Some(true);
        start.input.seed_idle = Some(true);
        let agent = start.agent.clone();
        let rejoin = RejoinSpawn {
            pty: pty.clone(),
            opening_text: adoption.opening_text,
            carried: None,
        };
        let session = match self.do_spawn(start, Some(rejoin)).await {
            Ok(session) => session,
            Err(error) => {
                self.parts.host.forget_remote_pty(PtyHandle::pty_id(&*pty));
                return Err(error);
            }
        };
        if let Some(run) = adoption.run_so_far {
            self.telemetry.restore_run_totals(
                &session.id,
                &run.tool_breakdown,
                run.compaction_count,
            );
        }
        if let Some(model) = adoption.model_so_far {
            self.telemetry.seed_model_if_unreported(&session.id, model);
        }
        if let Some(occupancy) = adoption.occupancy_so_far {
            self.telemetry
                .seed_occupancy_if_unknown(&session.id, occupancy);
        }
        if let Some(row) = self.registry.get(&session.id) {
            self.set_once(&row.agent_start_observed_at);
            self.mark_agent_ready(&session.id);
        }
        self.seed_usage_from_screen(&session.id, agent.as_deref());
        Ok(Some(session))
    }

    fn seed_usage_from_screen(self: &Rc<Self>, session_id: &str, agent: Option<&dyn SessionAgent>) {
        let Some(read_usage) = agent.and_then(SessionAgent::usage_reader) else {
            return;
        };
        let screen = self.parts.host.scrollback(session_id, false);
        let (manager, id) = (self.clone(), session_id.to_owned());
        self.parts.main.spawn(async move {
            let Ok(screen) = screen.await else {
                return;
            };
            if !manager.registry.has(&id) {
                return;
            }
            if let Some(usage) = read_usage(&screen) {
                manager.telemetry.set_session_usage(&id, usage);
            }
        });
    }

    pub(super) async fn do_spawn(
        self: &Rc<Self>,
        mut start: StartInput,
        rejoin: Option<RejoinSpawn>,
    ) -> Result<Session, StartError> {
        let id = start.input.id.clone();
        let id = id.unwrap_or_else(|| Uuid::new_v4().to_string());
        start.input.id = Some(id.clone());
        let (settle, has_settled) = oneshot::channel::<()>();
        let spawn = Rc::new(InFlightSpawn {
            task_id: start.input.task_id.clone(),
            project_id: start.input.project_id.clone(),
            column_exempt: is_column_exempt(&GatedInput::from(&start.input)),
            cancelled: Cell::default(),
            abandoned: Cell::default(),
            is_abandoned: Cell::default(),
            settled: has_settled.map(drop).boxed_local().shared(),
        });
        self.in_flight
            .borrow_mut()
            .insert(id.clone(), spawn.clone());

        let is_rejoin = rejoin.is_some();
        let started = self.perform_tracked_spawn(&start, rejoin).await;
        match &started {
            Ok(session) => self.follow_up_start(session, &start, is_rejoin),
            Err(_) => {
                let row = self.registry.get(&id);
                if row.is_none_or(|row| row.pty.borrow().is_none()) {
                    self.release_hold(&start, &id);
                }
            }
        }
        let (manager, own) = (self.clone(), spawn.clone());
        let finish = move || {
            let is_own = manager
                .in_flight_spawn(&id)
                .is_some_and(|known| Rc::ptr_eq(&known, &own));
            if is_own {
                manager.in_flight.borrow_mut().shift_remove(&id);
            }
            // Nobody waits when this fails.
            let _ = settle.send(());
        };
        match spawn.abandoned.take() {
            Some(exited) => self.parts.main.spawn(async move {
                exited.await;
                finish();
            }),
            None => finish(),
        }
        started
    }

    /// What follows once the session has its terminal.
    fn follow_up_start(&self, session: &Session, start: &StartInput, is_rejoin: bool) {
        let (id, input) = (&session.id, &start.input);
        if session.status == SessionStatus::Exited {
            self.release_hold(start, id);
        }
        if session.status != SessionStatus::Running {
            return;
        }
        self.reconsider_resting_grid(id);
        if !is_rejoin && !is_shell_pane_session(&GatedInput::from(input)) {
            if let Some(spawned) = self.registry.get(id) {
                self.parts.launches.log_step(&spawned, LaunchStep::Spawned);
            }
            self.arm_agent_ready_ceiling(id);
            self.arm_unjudged_launch_check(id);
            self.arm_launch_start_bound(id);
            self.arm_unrun_line_look(id);
        }
        if input.resuming == Some(true) && input.transient != Some(true) && !is_rejoin {
            let resumed_id = input.agent_session_id.clone().flatten();
            self.announce_resumed(
                id,
                resumed_id,
                input.resumed_by.unwrap_or(SessionResumer::User),
            );
        }
    }

    fn announce_resumed(
        &self,
        session_id: &str,
        resumed_id: Option<String>,
        resumed_by: SessionResumer,
    ) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        let agent_session_id = session.agent_session_id.borrow().clone();
        self.emit(&ManagerEvent::SessionResumed(Box::new(SessionResumed {
            session_id: session_id.to_owned(),
            task_id: session.task_id.clone(),
            project_id: session.project_id.clone(),
            agent_session_id: agent_session_id.or(resumed_id),
            isolated_swimlane_id: session.isolated_swimlane_id.clone().flatten(),
            work_serial: self.telemetry.work_serial(session_id).unwrap_or(0),
            resumed_by,
        })));
    }

    async fn perform_tracked_spawn(
        self: &Rc<Self>,
        start: &StartInput,
        rejoin: Option<RejoinSpawn>,
    ) -> Result<Session, StartError> {
        if let Some(agent) = &start.agent {
            self.registry.note_agent(agent);
        }
        let row = self
            .spawn_flow()
            .perform_spawn(start.request(), rejoin)
            .await?;
        // The registry made the row, so it knows it.
        let session = self.registry.row_of(&row);
        let session = session.or_else(|| self.registry.get(&row.id()));
        let session = session.ok_or(SpawnError::Ended)?;
        self.hear_ready_shell(&session.id);
        Ok(session.to_session())
    }

    /// Everything a start works with.
    pub(super) fn spawn_flow(&self) -> Rc<SpawnFlow> {
        let relay = self.relay.borrow().clone();
        let parts = &self.parts;
        Rc::new(SpawnFlow {
            main: parts.main.clone(),
            rows: self.registry.clone(),
            host: self.ready.clone(),
            sessions: Rc::new(Link(self.this.clone())),
            parts: self.session_parts.clone(),
            reports: FailureReports {
                launches: parts.launches.clone(),
                usage: parts.usage.clone(),
                errors: parts.errors.clone(),
                platform: parts.platform,
                arch: parts.arch,
            },
            reporter: parts.reporter.clone(),
            holds: parts.holds.clone(),
            remote: relay.map(|relay| relay as Rc<dyn RemoteSessions>),
            refusals: self.refusals.borrow().clone(),
            hook_node: parts.hook_node.clone(),
            home: parts.home.clone(),
            gate: parts.gate.clone(),
        })
    }

    fn successor_grid_of(&self, predecessor: &ManagedSession) -> Option<Grid> {
        let status = predecessor.status.get();
        if !matches!(status, SessionStatus::Running | SessionStatus::Suspended)
            || predecessor.intentional_exit.get()
        {
            return None;
        }
        let pending = self.pending_resizes.borrow().get(&predecessor.id).copied();
        let grid = pending.or(predecessor.last_pty_grid.get())?;
        (grid.rows >= MOBILE_USABLE_MIN_ROWS || self.is_held(&predecessor.id)).then_some(grid)
    }
}

impl Link {
    fn row(&self, row: &Rc<dyn SessionRow>) -> Option<(Rc<SessionManager>, Rc<ManagedSession>)> {
        let manager = self.manager()?;
        let session = manager.registry.row_of(row)?;
        Some((manager, session))
    }

    fn with(&self, work: impl FnOnce(&Rc<SessionManager>)) {
        if let Some(manager) = self.manager() {
            work(&manager);
        }
    }
}

impl SpawnSessions for Link {
    fn session_changed(&self, row: &Rc<dyn SessionRow>) {
        if let Some((manager, session)) = self.row(row) {
            manager.session_changed(&session);
        }
    }

    fn exited(&self, session_id: &str, exit_code: i64, intentional: bool) {
        self.with(|manager| {
            manager.emit(&ManagerEvent::Exit {
                session_id: session_id.to_owned(),
                exit_code,
                intentional,
            });
        });
    }

    fn pty_sized_at_spawn(&self, session_id: &str, grid: Grid) {
        self.with(|manager| {
            manager.emit(&ManagerEvent::PtyResize {
                session_id: session_id.to_owned(),
                grid,
                origin: PtyResizeOrigin::Spawn,
            });
        });
    }

    fn branch_pushed(&self, session_id: &str, branch: &str) {
        self.with(|manager| {
            manager.emit(&ManagerEvent::BranchPushed {
                session_id: session_id.to_owned(),
                branch: branch.to_owned(),
            });
        });
    }

    fn pull_request_candidate(&self, session_id: &str, scrollback: &str) {
        self.with(|manager| {
            manager.emit(&ManagerEvent::PullRequestCandidate {
                session_id: session_id.to_owned(),
                scrollback: scrollback.to_owned(),
            });
        });
    }

    fn notify_slot_freed(&self) {
        self.with(|manager| manager.queue.notify_slot_freed());
    }

    fn set_buffer_cols(&self, session_id: &str, cols: u32) {
        self.with(|manager| {
            manager
                .buffer_cols
                .borrow_mut()
                .insert(session_id.to_owned(), cols);
            manager.in_alt_screen.borrow_mut().remove(session_id);
            manager.bracketed_paste.borrow_mut().remove(session_id);
        });
    }

    fn shell_reads(&self, session_id: &str) -> LocalBoxFuture<'static, ()> {
        let Some(manager) = self.manager() else {
            return Box::pin(std::future::pending());
        };
        let session_id = session_id.to_owned();
        Box::pin(async move {
            loop {
                let told = manager.may_take_input.notified();
                if manager.bracketed_paste_mode(&session_id) == Some(true) {
                    return;
                }
                told.await;
            }
        })
    }

    fn shell(&self) -> LocalBoxFuture<'static, Result<String, String>> {
        match self.manager() {
            Some(manager) => Box::pin(manager.shell().map(Ok)),
            None => Box::pin(std::future::ready(Err(
                "The session manager is gone".to_owned()
            ))),
        }
    }

    fn take_pending_resize(&self, session_id: &str) -> Option<Grid> {
        let manager = self.manager()?;
        manager.pending_resizes.borrow_mut().remove(session_id)
    }

    fn discard_pending_resize(&self, session_id: &str) {
        self.with(|manager| {
            manager.pending_resizes.borrow_mut().remove(session_id);
        });
    }

    fn forget_session_grid(&self, session_id: &str) {
        self.with(|manager| manager.forget_grid(session_id));
    }

    fn forget_transcript_anchors(&self, session_id: &str) {
        self.with(|manager| manager.forget_anchors(session_id));
    }

    fn inherited_grid(&self, predecessor: &Rc<dyn SessionRow>) -> Option<Grid> {
        let (manager, session) = self.row(predecessor)?;
        manager.successor_grid_of(&session)
    }

    fn restored_grid(&self, cols: f64, rows: f64) -> Option<Grid> {
        if !cols.is_finite() || !rows.is_finite() {
            return None;
        }
        let grid = Grid {
            cols: whole(Number::new(cols.floor())),
            rows: whole(Number::new(rows.floor())),
        };
        (grid.cols >= 2 && grid.rows >= MOBILE_USABLE_MIN_ROWS).then_some(grid)
    }

    fn load_earlier_runs(&self, session_id: &str) {
        self.with(|manager| manager.load_earlier_runs_of(session_id));
    }

    fn is_spawn_cancelled(&self, session_id: &str) -> bool {
        let spawn = self
            .manager()
            .and_then(|manager| manager.in_flight_spawn(session_id));
        spawn.is_some_and(|spawn| spawn.cancelled.get())
    }

    fn on_spawn_abandoned(&self, session_id: &str, exited: LocalBoxFuture<'static, ()>) {
        let spawn = self
            .manager()
            .and_then(|manager| manager.in_flight_spawn(session_id));
        if let Some(spawn) = spawn {
            spawn.abandoned.set(Some(exited));
            spawn.is_abandoned.set(true);
        }
    }

    fn on_launch_ended(&self, row: &Rc<dyn SessionRow>, exit: PtyExit, intentional: bool) {
        if let Some((manager, session)) = self.row(row) {
            manager.note_launch_ended(&session, exit, intentional);
        }
    }

    fn on_pty_exited(&self, session_id: &str) {
        self.with(|manager| {
            manager.first_output.disarm_ceiling(session_id);
            manager.end_command_terminal_after_exit(session_id);
            manager.end_shell_pane_after_exit(session_id);
        });
    }

    fn is_shutting_down(&self) -> bool {
        self.manager()
            .is_none_or(|manager| manager.is_shutting_down())
    }

    fn trace_skipped_write(&self, session_id: &str, length: usize) {
        self.with(|manager| {
            manager.trace(
                session_id,
                "deferred-write-skipped",
                json!({ "bytes": length }),
            )
        });
    }
}
