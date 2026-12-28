//! `src/main/remote/program-update.ts`: swaps a host's program for this app's version.
//!
//! An older program goes as soon as no agent on the host is in a turn. The agents stop, the program ends, the
//! link installs and starts the new one, and the agents go on. When a step fails, the old program stays and
//! the agents come back.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::SharedAnswer;
use kangentic_analytics::analytics::handled_report::ran_for_bucket;
use kangentic_remote_link::Later;
use kangentic_remote_link::link::remote_link::RemoteLinkState;
use kangentic_remote_link::protocol::messages::{
    HelperMethod, HelperSnapshot, HostCommandRequest, HostCommandResult, HostProgramInfo,
    RemoteSessionRoute, RetireIfIdleResult,
};
use kangentic_shared_domain::release::compare_versions;
use serde::Deserialize;
use tokio::sync::oneshot;

use crate::error::{HostError, Result};
use crate::report::{ReportSource, Reporter};
use crate::timers::Timers;
use crate::{Clock, Log, lock, short_id, start};

mod swap;
#[cfg(test)]
mod tests;

pub const PROGRAM_UPDATE_STEP_ERROR_NAME: &str = "ProgramUpdateStepError";

/// Where an update was when it stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramUpdateStage {
    Hold,
    Suspend,
    Stop,
    Reconnect,
    Resume,
}

impl ProgramUpdateStage {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hold => "hold",
            Self::Suspend => "suspend",
            Self::Stop => "stop",
            Self::Reconnect => "reconnect",
            Self::Resume => "resume",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HeldSessionKind {
    Task,
    CommandTerminal,
    /// A workflow's own agent, which is only waited for.
    Workflow,
    Shell,
}

/// A session on a host that this app has the terminal of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRemoteSession {
    pub session_id: String,
    pub task_id: Option<String>,
    pub project_id: String,
    pub kind: HeldSessionKind,
}

/// Asked again under a task's lock, right before its agent is stopped.
pub type StillEligible = Arc<dyn Fn() -> Result<bool> + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuspendOutcome {
    Paused,
    NotLive,
    /// A turn began meanwhile.
    Declined,
}

/// Whether a Command Terminal can come back in its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Restartability {
    Restart,
    /// Nobody typed into it, so there is nothing to bring back.
    Unused,
    Unresumable,
}

/// A Command Terminal that ended for an update.
pub trait EndedTerminal: Send + Sync {
    fn start_again(&self) -> Later<Result<()>>;
    /// It will not come back.
    fn give_up(&self);
}

pub enum TerminalEnd {
    Ended(Arc<dyn EndedTerminal>),
    /// A turn began meanwhile.
    Deferred,
    Failed,
}

/// The agents to bring back, by project.
pub type SessionsByProject = IndexMap<String, IndexSet<String>>;

/// Ends what it was given for, such as a listener.
pub type Release = Box<dyn FnOnce() + Send + Sync>;

/// What an update asks of the host itself.
pub trait UpdateHost: Send + Sync {
    fn program_info(&self, host_id: &str) -> Later<Result<HostProgramInfo>>;
    fn snapshot(&self, host_id: &str) -> Later<Result<HelperSnapshot>>;
    fn run_command(
        &self,
        host_id: &str,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult>>;
    fn supports(&self, host_id: &str, method: HelperMethod) -> bool;
    fn retire_if_idle(&self, host_id: &str, daemon_pid: i64) -> Later<Result<RetireIfIdleResult>>;
    /// Refuses every start on the host until the answer is called.
    fn hold_starts(&self, host_id: &str) -> Release;
}

/// What an update asks of this app's sessions.
pub trait UpdateSessions: Send + Sync {
    fn live_remote_ptys(&self, host_id: &str) -> Vec<RemoteSessionRoute>;
    fn held_sessions(&self, host_id: &str) -> Vec<HeldRemoteSession>;
    /// Whether nothing is lost when the session stops now.
    fn is_at_safe_point(&self, session: &HeldRemoteSession) -> Result<bool>;
    fn has_start_in_flight(&self) -> bool;
    /// Whether its input box holds words nobody sent yet, read from the screen itself.
    fn has_fresh_draft(&self, session_id: &str) -> Later<Result<bool>>;
    fn suspend_task(
        &self,
        session: &HeldRemoteSession,
        still_eligible: StillEligible,
    ) -> Later<Result<SuspendOutcome>>;
    fn terminal_restartability(&self, session: &HeldRemoteSession) -> Restartability;
    fn end_terminal(
        &self,
        session: &HeldRemoteSession,
        still_eligible: StillEligible,
    ) -> Result<TerminalEnd>;
    fn end_unused_terminal(&self, session: &HeldRemoteSession);
    fn end_shell(&self, session: &HeldRemoteSession) -> Later<Result<()>>;
    fn resume_tasks(&self, sessions: SessionsByProject) -> Later<Result<()>>;
    /// Calls the listener after each change of a session, until the answer is called.
    fn on_session_change(&self, listener: Arc<dyn Fn() + Send + Sync>) -> Release;
}

#[derive(Clone)]
pub struct ProgramUpdaterDeps {
    pub host: Arc<dyn UpdateHost>,
    pub sessions: Arc<dyn UpdateSessions>,
    /// The version of the program this app brings. `None` when it has none.
    pub app_version: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    pub reporter: Arc<dyn Reporter>,
    pub log: Log,
    pub clock: Clock,
    pub timing: ProgramUpdateTiming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgramUpdateTiming {
    /// How long every agent has to stay between turns.
    pub settle: Duration,
    pub empty_bound: Duration,
    pub empty_poll: Duration,
    pub drop_bound: Duration,
    pub reconnect_bound: Duration,
    /// How long the agents get to end when the host cannot say whether they have.
    pub agent_exit_fallback: Duration,
}

impl Default for ProgramUpdateTiming {
    fn default() -> Self {
        Self {
            settle: Duration::from_secs(2),
            empty_bound: Duration::from_secs(10),
            empty_poll: Duration::from_millis(250),
            drop_bound: Duration::from_secs(15),
            reconnect_bound: Duration::from_mins(1),
            agent_exit_fallback: Duration::from_secs(3),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostPhase {
    Idle,
    /// Waits for every agent to be between turns.
    Watching,
    Swapping,
    Done,
    Failed,
}

/// What an update stopped, to bring back.
#[derive(Clone, Default)]
struct SuspendedSet {
    tasks: SessionsByProject,
    terminals: Vec<Arc<dyn EndedTerminal>>,
}

impl SuspendedSet {
    fn is_empty(&self) -> bool {
        self.tasks.is_empty() && self.terminals.is_empty()
    }

    fn give_up_terminals(&mut self) {
        for terminal in self.terminals.drain(..) {
            terminal.give_up();
        }
    }
}

struct HostProgress {
    phase: HostPhase,
    first_connected_at: u64,
    /// Agents that go on once the link is back.
    pending_resume: Option<SuspendedSet>,
}

struct HostState {
    progress: Mutex<HostProgress>,
    settle: Timers,
}

const SETTLE: &str = "settle";

impl HostState {
    fn phase(&self) -> HostPhase {
        lock(&self.progress).phase
    }

    /// Whether the swap may begin, and then it has.
    fn begin_swap(&self) -> bool {
        let mut progress = lock(&self.progress);
        let begins = matches!(progress.phase, HostPhase::Idle | HostPhase::Watching);
        if begins {
            progress.phase = HostPhase::Swapping;
        }
        begins
    }

    /// Whether the wait for its agents may begin, and then it has.
    fn begin_watch(&self) -> bool {
        let mut progress = lock(&self.progress);
        let begins = progress.phase == HostPhase::Idle;
        if begins {
            progress.phase = HostPhase::Watching;
        }
        begins
    }

    /// Nothing waits any more, and nothing comes back.
    fn let_go(&self) {
        self.settle.cancel_all();
        let pending = lock(&self.progress).pending_resume.take();
        if let Some(mut pending) = pending {
            pending.give_up_terminals();
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct LinkCounts {
    is_connected: bool,
    connections: u64,
    drops: u64,
}

/// What a wait for a host's link ends at.
#[derive(Debug, Clone, Copy)]
enum LinkGoal {
    Dropped(LinkCounts),
    Back(LinkCounts),
}

impl LinkGoal {
    fn is_reached(self, now: LinkCounts) -> bool {
        match self {
            Self::Dropped(before) => {
                now.drops > before.drops || now.connections > before.connections
            }
            Self::Back(before) => now.connections > before.connections && now.is_connected,
        }
    }
}

struct LinkWaiter {
    id: u64,
    host_id: String,
    goal: LinkGoal,
    reached: oneshot::Sender<bool>,
}

#[derive(Default)]
struct UpdaterState {
    hosts: IndexMap<String, Arc<HostState>>,
    links: HashMap<String, LinkCounts>,
    waiters: Vec<LinkWaiter>,
    next_waiter: u64,
    is_disposed: bool,
}

struct Updater {
    deps: ProgramUpdaterDeps,
    state: Mutex<UpdaterState>,
    subscription: Mutex<Option<Release>>,
    recheck_queued: AtomicBool,
}

/// `createProgramUpdater(deps)`
#[derive(Clone)]
pub struct ProgramUpdater(Arc<Updater>);

impl ProgramUpdater {
    #[must_use]
    pub fn new(deps: ProgramUpdaterDeps) -> Self {
        Self(Arc::new(Updater {
            deps,
            state: Mutex::default(),
            subscription: Mutex::default(),
            recheck_queued: AtomicBool::new(false),
        }))
    }

    /// Looks whether the host's program is older, and swaps it now or once its agents are between turns. It
    /// goes on when nobody waits for it, and never fails.
    pub fn consider(&self, host_id: &str) -> SharedAnswer<()> {
        let (updater, host_id) = (self.0.clone(), host_id.to_owned());
        let looking = async move {
            if let Err(error) = updater.consider_host(&host_id).await {
                updater.report_check(&host_id, &error);
            }
        };
        let looking = looking.boxed().shared();
        start(&looking);
        looking
    }

    pub fn on_link_state(&self, host_id: &str, link_state: RemoteLinkState) {
        let updater = &self.0;
        let is_connected = link_state == RemoteLinkState::Connected;
        let host = {
            let mut state = lock(&updater.state);
            let counts = state.links.entry(host_id.to_owned()).or_default();
            counts.is_connected = is_connected;
            if is_connected {
                counts.connections += 1;
            } else {
                counts.drops += 1;
            }
            let counts = *counts;
            if is_connected && counts.connections == 1 {
                let now = (updater.deps.clock)();
                let host = updater.host_or_new(&mut state, host_id);
                lock(&host.progress).first_connected_at = now;
            }
            let is_done = |waiter: &mut LinkWaiter| {
                waiter.host_id == host_id && waiter.goal.is_reached(counts)
            };
            for waiter in state.waiters.extract_if(.., is_done) {
                let _ = waiter.reached.send(true);
            }
            state.hosts.get(host_id).cloned()
        };
        let Some(host) = host else {
            return;
        };
        if is_connected {
            let pending = lock(&host.progress).pending_resume.take();
            if let Some(mut pending) = pending {
                let (updater, host, host_id) = (updater.clone(), host.clone(), host_id.to_owned());
                let started_at = (updater.deps.clock)();
                let resuming = async move {
                    updater
                        .resume_suspended(&host_id, &host, &mut pending, started_at)
                        .await;
                };
                start(&resuming.boxed().shared());
            }
        }
        updater.recheck_or_report(host_id);
    }

    /// The host was removed. An update on its way stops at its next step.
    pub fn forget_host(&self, host_id: &str) {
        let host = lock(&self.0.state).hosts.shift_remove(host_id);
        if let Some(host) = host {
            host.let_go();
        }
        self.0.sync_session_listener();
    }

    pub fn dispose(&self) {
        let (hosts, waiters) = {
            let mut state = lock(&self.0.state);
            state.is_disposed = true;
            let hosts: Vec<_> = state.hosts.values().cloned().collect();
            (hosts, std::mem::take(&mut state.waiters))
        };
        self.0.sync_session_listener();
        for host in hosts {
            host.let_go();
        }
        for waiter in waiters {
            let _ = waiter.reached.send(false);
        }
    }
}

impl Updater {
    fn host_or_new(&self, state: &mut UpdaterState, host_id: &str) -> Arc<HostState> {
        let new_host = || {
            Arc::new(HostState {
                progress: Mutex::new(HostProgress {
                    phase: HostPhase::Idle,
                    first_connected_at: (self.deps.clock)(),
                    pending_resume: None,
                }),
                settle: Timers::default(),
            })
        };
        let host = state
            .hosts
            .entry(host_id.to_owned())
            .or_insert_with(new_host);
        host.clone()
    }

    fn host(&self, host_id: &str) -> Option<Arc<HostState>> {
        lock(&self.state).hosts.get(host_id).cloned()
    }

    fn is_disposed(&self) -> bool {
        lock(&self.state).is_disposed
    }

    fn link_of(&self, host_id: &str) -> LinkCounts {
        lock(&self.state)
            .links
            .get(host_id)
            .copied()
            .unwrap_or_default()
    }

    /// Whether the host was neither removed nor removed and added again.
    fn is_current(&self, host_id: &str, host: &Arc<HostState>) -> bool {
        let state = lock(&self.state);
        let current = state.hosts.get(host_id);
        current.is_some_and(|current| Arc::ptr_eq(current, host))
    }

    fn elapsed_since(&self, started_at: u64) -> u64 {
        (self.deps.clock)().saturating_sub(started_at)
    }

    fn log(&self, line: &str) {
        (self.deps.log)(&format!("[remote] {line}"));
    }

    fn report(&self, error: &HostError, stage: ProgramUpdateStage, ran_for_ms: u64) {
        let ran_for = ran_for_bucket(i64::try_from(ran_for_ms).unwrap_or(i64::MAX));
        let source = ReportSource::ProgramUpdate;
        self.deps
            .reporter
            .report(source, error, stage.as_str(), Some(ran_for));
    }

    fn report_check(&self, host_id: &str, error: &HostError) {
        self.report(error, ProgramUpdateStage::Hold, 0);
        self.log(&format!(
            "the program update check of host {} failed: {}",
            short_id(host_id),
            error.name()
        ));
    }

    fn set_phase(self: &Arc<Self>, host: &HostState, phase: HostPhase) {
        lock(&host.progress).phase = phase;
        if phase != HostPhase::Watching {
            host.settle.cancel_all();
        }
        self.sync_session_listener();
    }

    /// Hears of session changes only while a host waits for its agents.
    fn sync_session_listener(self: &Arc<Self>) {
        let mut subscription = lock(&self.subscription);
        let is_watching = {
            let state = lock(&self.state);
            let mut hosts = state.hosts.values();
            !state.is_disposed && hosts.any(|host| host.phase() == HostPhase::Watching)
        };
        if is_watching && subscription.is_none() {
            let updater = Arc::downgrade(self);
            // Many changes in a row are one look.
            *subscription = Some(self.deps.sessions.on_session_change(Arc::new(move || {
                let Some(updater) = updater.upgrade() else {
                    return;
                };
                if !updater.recheck_queued.swap(true, Ordering::SeqCst) {
                    tokio::spawn(async move { updater.recheck_all() });
                }
            })));
        } else if !is_watching && let Some(unsubscribe) = subscription.take() {
            unsubscribe();
        }
    }

    fn recheck_all(self: &Arc<Self>) {
        self.recheck_queued.store(false, Ordering::SeqCst);
        let hosts: Vec<String> = lock(&self.state).hosts.keys().cloned().collect();
        for host_id in hosts {
            self.recheck_or_report(&host_id);
        }
    }

    /// The original lets an error of a look go up here, where nobody catches it. It is reported all the same.
    fn recheck_or_report(self: &Arc<Self>, host_id: &str) {
        if let Err(error) = self.recheck(host_id) {
            self.report_check(host_id, &error);
        }
    }

    /// Starts the wait before a swap when every agent is between turns, and ends it when one is not.
    fn recheck(self: &Arc<Self>, host_id: &str) -> Result<()> {
        let Some(host) = self.host(host_id) else {
            return Ok(());
        };
        if host.phase() != HostPhase::Watching || self.is_disposed() {
            return Ok(());
        }
        if !self.can_swap(host_id)? {
            host.settle.cancel_all();
            return Ok(());
        }
        if host.settle.is_armed(SETTLE) {
            return Ok(());
        }
        let (updater, waiting, id) = (
            Arc::downgrade(self),
            Arc::downgrade(&host),
            host_id.to_owned(),
        );
        host.settle.arm(SETTLE, self.deps.timing.settle, move || {
            let (Some(updater), Some(host)) = (updater.upgrade(), waiting.upgrade()) else {
                return;
            };
            let is_over = updater.is_disposed() || !updater.is_current(&id, &host);
            if host.phase() != HostPhase::Watching || is_over {
                return;
            }
            match updater.can_swap(&id) {
                // The starts are held before this returns.
                Ok(true) => start(&updater.swap(id, host).boxed().shared()),
                Ok(false) => {}
                Err(error) => updater.report_check(&id, &error),
            }
        });
        Ok(())
    }

    fn can_swap(&self, host_id: &str) -> Result<bool> {
        let sessions = &self.deps.sessions;
        if !self.link_of(host_id).is_connected || sessions.has_start_in_flight() {
            return Ok(false);
        }
        for session in sessions.held_sessions(host_id) {
            if !self.is_stoppable(&session) || !sessions.is_at_safe_point(&session)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn is_stoppable(&self, session: &HeldRemoteSession) -> bool {
        match session.kind {
            HeldSessionKind::Workflow => false,
            HeldSessionKind::CommandTerminal => {
                self.deps.sessions.terminal_restartability(session) != Restartability::Unresumable
            }
            HeldSessionKind::Task | HeldSessionKind::Shell => true,
        }
    }

    fn holds_every_live_session(&self, host_id: &str, snapshot: &HelperSnapshot) -> bool {
        let routes = self.deps.sessions.live_remote_ptys(host_id);
        let held: HashSet<&str> = routes
            .iter()
            .map(|route| route.session_id.as_str())
            .collect();
        let mut records = snapshot.sessions.iter();
        records.all(|record| !record.alive || held.contains(record.session_id.as_str()))
    }

    async fn consider_host(self: &Arc<Self>, host_id: &str) -> Result<()> {
        let host = {
            let mut state = lock(&self.state);
            if state.is_disposed {
                return Ok(());
            }
            self.host_or_new(&mut state, host_id)
        };
        if host.phase() != HostPhase::Idle {
            return Ok(());
        }
        let Some(app_version) = (self.deps.app_version)().filter(|version| !version.is_empty())
        else {
            return Ok(());
        };
        let looked = async {
            let info = self.deps.host.program_info(host_id).await?;
            let Some(version) = older_version(info.version, Some(&app_version)) else {
                return Ok(None);
            };
            let snapshot = self.deps.host.snapshot(host_id).await?;
            Ok::<_, HostError>(Some((version, info.live_sessions, snapshot)))
        };
        let (version, live_sessions, snapshot) = match looked.await {
            Ok(Some(found)) => found,
            Ok(None) => {
                self.set_phase(&host, HostPhase::Done);
                return Ok(());
            }
            Err(error) => {
                self.log(&format!(
                    "could not ask host {} about its program: {}",
                    short_id(host_id),
                    error.message()
                ));
                return Ok(());
            }
        };
        if host.phase() != HostPhase::Idle || self.is_disposed() {
            return Ok(());
        }
        let runs = format!(
            "host {} runs program {version}, older than {app_version}",
            short_id(host_id)
        );
        if !self.holds_every_live_session(host_id, &snapshot) {
            self.log(&format!(
                "{runs}, and a terminal this app does not hold yet; a remote project's next cold open looks again"
            ));
            return Ok(());
        }
        let when = if live_sessions == 0 {
            "updating it now"
        } else {
            "updating it once its agents are between turns"
        };
        self.log(&format!("{runs}: {when}"));
        if live_sessions == 0 && self.deps.sessions.held_sessions(host_id).is_empty() {
            let host = self.host_or_new(&mut lock(&self.state), host_id);
            self.clone().swap(host_id.to_owned(), host).await;
            return Ok(());
        }
        if !host.begin_watch() {
            return Ok(());
        }
        self.sync_session_listener();
        self.recheck(host_id)
    }

    async fn wait_for_link(&self, host_id: &str, goal: LinkGoal, bound: Duration) -> bool {
        let (id, reached) = {
            let mut state = lock(&self.state);
            if goal.is_reached(state.links.get(host_id).copied().unwrap_or_default()) {
                return true;
            }
            let (sender, reached) = oneshot::channel();
            state.next_waiter += 1;
            let id = state.next_waiter;
            state.waiters.push(LinkWaiter {
                id,
                host_id: host_id.to_owned(),
                goal,
                reached: sender,
            });
            (id, reached)
        };
        if let Ok(outcome) = tokio::time::timeout(bound, reached).await {
            return outcome.unwrap_or(false);
        }
        lock(&self.state).waiters.retain(|waiter| waiter.id != id);
        false
    }

    /// Brings back what an update stopped, or keeps it until the link is back.
    async fn resume_suspended(
        &self,
        host_id: &str,
        owner: &Arc<HostState>,
        suspended: &mut SuspendedSet,
        started_at: u64,
    ) {
        let next = {
            // Held until what waits is noted: a link that comes back, a removal and a quit each look for it
            // after they took this lock.
            let state = lock(&self.state);
            let is_connected = state
                .links
                .get(host_id)
                .is_some_and(|link| link.is_connected);
            let current = state.hosts.get(host_id);
            let is_current = current.is_some_and(|current| Arc::ptr_eq(current, owner));
            if state.is_disposed || (!is_connected && !is_current) {
                AfterStop::GiveUp
            } else if is_connected {
                lock(&owner.progress).pending_resume = None;
                AfterStop::Resume
            } else {
                lock(&owner.progress).pending_resume = Some(suspended.clone());
                AfterStop::Wait
            }
        };
        match next {
            AfterStop::GiveUp => {
                suspended.give_up_terminals();
                self.log(&format!(
                    "the agents of host {} stay paused: the host was removed or the app is quitting",
                    short_id(host_id)
                ));
                return;
            }
            AfterStop::Wait => {
                self.log(&format!(
                    "the agents of host {} resume once its link is back",
                    short_id(host_id)
                ));
                return;
            }
            AfterStop::Resume => {}
        }
        if !suspended.tasks.is_empty()
            && let Err(error) = self
                .deps
                .sessions
                .resume_tasks(suspended.tasks.clone())
                .await
        {
            self.report(
                &error,
                ProgramUpdateStage::Resume,
                self.elapsed_since(started_at),
            );
            self.log(&format!(
                "could not resume every agent on host {} after its program update: {}",
                short_id(host_id),
                error.name()
            ));
        }
        for terminal in &suspended.terminals {
            if let Err(error) = terminal.start_again().await {
                self.report(
                    &error,
                    ProgramUpdateStage::Resume,
                    self.elapsed_since(started_at),
                );
            }
        }
    }
}

/// What becomes of the agents an update stopped.
enum AfterStop {
    Resume,
    /// Until the link is back.
    Wait,
    GiveUp,
}

/// The host's version, when it is older than the app's.
fn older_version(host_version: Option<String>, app_version: Option<&str>) -> Option<String> {
    host_version
        .filter(|version| app_version.is_some_and(|app| compare_versions(version, app).is_lt()))
}
