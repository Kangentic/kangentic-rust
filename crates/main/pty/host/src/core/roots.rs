//! What runs under the shell of a terminal: held on to while it runs, listed before a kill, and ended or
//! waited for after its shell is gone.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_pty_lifecycle::spawn::exited_console_input::{ConsoleInput, write_to_exited_console};
use kangentic_pty_output::buffer::grid::Grid;
use kangentic_pty_output::process_tag::census::{
    CensusLiveRoot, HostMemoryCensus, HostMemoryCensusRequest,
};
use kangentic_pty_output::process_tag::paths;
use kangentic_pty_output::process_tag::reap::{
    FailedLook, ReapError, ReapQueue, StopProcessRequest, StopProcessResult, Surroundings,
    TaggedReapRequest, TaggedReapResult, TaggedReaper, TaskProbeRequest, TaskProbeResult,
};
use kangentic_pty_output::process_tag::scan::{ProcessIdentity, ProcessReader};
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_types::ExitSequenceStep;
use tokio::time::{sleep, timeout};

use super::output::short;
use super::terminal::Terminal;
use super::terminals::SessionPty;
use super::{Core, Mirror};
use crate::handled_errors::HostHandledErrors;
use crate::lock;
use crate::processes::agent_presence::mark_shells_children;
use crate::processes::dead_root_orphans::{
    DeadRoot, OrphanApi, OrphanResult, PinnedRoot, end_dead_root_orphans,
};
use crate::processes::exited_root_wait::{
    AGENT_EXIT_WAIT_MS, AgentExitWait, ExitedRoot, KILL_SNAPSHOT_CAP_MS, RootDescendant,
    SPAWN_CLOCK_SLACK_MS, WaitSteps, agent_descendants_of, prune_exited_roots,
    wait_for_exited_root_trees,
};
use crate::protocol::{HandledErrorCode, HostProcessInfo, QueuedMethod};

/// `RootPinHolder`: the shell of a terminal.
pub(super) struct Root {
    pub terminal: Rc<dyn Terminal>,
    /// The clock just before it was started.
    pub spawned_at_ms: i64,
    pub has_exited: Cell<bool>,
    /// It was sent a kill, so its exit is no surprise.
    pub is_killed: Cell<bool>,
    pin: RefCell<Option<Box<dyn PinnedRoot>>>,
    /// When Windows says it was made.
    started_at_ms: Cell<Option<i64>>,
}

impl Root {
    pub(super) fn new(terminal: Rc<dyn Terminal>, spawned_at_ms: i64) -> Self {
        Self {
            terminal,
            spawned_at_ms,
            has_exited: Cell::default(),
            is_killed: Cell::default(),
            pin: RefCell::default(),
            started_at_ms: Cell::default(),
        }
    }
}

/// A list of processes that several kills share.
#[derive(Clone)]
pub(super) struct SharedListing {
    number: u64,
    rows: Shared<LocalBoxFuture<'static, Rc<[ProcessInfo]>>>,
}

type Descendants = Shared<LocalBoxFuture<'static, Rc<[RootDescendant]>>>;

/// The processes that carry a task's tag. Every call blocks until its answer is there.
pub trait TaggedProcesses: Send + Sync {
    fn reap(&self, request: TaggedReapRequest) -> TaggedReapResult;
    fn stop(&self, request: &StopProcessRequest) -> StopProcessResult;
    fn check_running(&self, identities: &[ProcessIdentity]) -> Vec<Option<bool>>;
    fn probe(&self, request: &TaskProbeRequest) -> TaskProbeResult;
    fn census(&self, request: &HostMemoryCensusRequest) -> HostMemoryCensus;
}

impl<Reader, Around> TaggedProcesses for TaggedReaper<Reader, Around>
where
    Reader: ProcessReader + Send + Sync,
    Around: Surroundings + Send + Sync,
{
    fn reap(&self, request: TaggedReapRequest) -> TaggedReapResult {
        self.request(request)
    }

    fn stop(&self, request: &StopProcessRequest) -> StopProcessResult {
        Self::stop(self, request)
    }

    fn check_running(&self, identities: &[ProcessIdentity]) -> Vec<Option<bool>> {
        Self::check_running(self, identities)
    }

    fn probe(&self, request: &TaskProbeRequest) -> TaskProbeResult {
        Self::probe(self, request)
    }

    fn census(&self, request: &HostMemoryCensusRequest) -> HostMemoryCensus {
        Self::census(self, request)
    }
}

pub(super) type Reaper = Arc<dyn TaggedProcesses>;

/// `createTaggedProcessReader`: `None` when this computer's processes cannot be read. It is asked again then.
pub type CreateReaper = Box<dyn Fn(ReaperSurroundings) -> Option<Reaper>>;

/// What a [`TaggedReaper`] of this core knows besides the processes.
#[derive(Clone)]
pub struct ReaperSurroundings {
    platform: Platform,
    own_pid: u32,
    mirror: Arc<Mirror>,
    errors: Arc<HostHandledErrors>,
    batch_started: Arc<dyn Fn(QueuedMethod) + Send + Sync>,
}

impl Surroundings for ReaperSurroundings {
    fn platform(&self) -> paths::Platform {
        match self.platform {
            Platform::Windows => paths::Platform::Windows,
            Platform::MacOs => paths::Platform::MacOs,
            Platform::Linux => paths::Platform::Linux,
        }
    }

    fn own_pid(&self) -> u32 {
        self.own_pid
    }

    fn home_directory(&self) -> Result<String, String> {
        let home = std::env::home_dir().filter(|home| !home.as_os_str().is_empty());
        home.map(|home| home.to_string_lossy().into_owned())
            .ok_or_else(|| "the home directory is not known".to_owned())
    }

    fn live_roots(&self) -> Vec<CensusLiveRoot> {
        lock(&self.mirror.live_roots).clone()
    }

    fn wait(&self, milliseconds: u64) {
        std::thread::sleep(Duration::from_millis(milliseconds));
    }

    fn batch_started(&self, queue: ReapQueue) {
        (self.batch_started)(match queue {
            ReapQueue::Reap => QueuedMethod::ReapTaggedProcesses,
            ReapQueue::Stop => QueuedMethod::StopReportedProcess,
        });
    }

    fn report(&self, look: FailedLook, error: &ReapError) {
        let code = match look {
            FailedLook::TaskTreeProbe => HandledErrorCode::TaskTreeProbe,
            FailedLook::HostMemoryCensus => HandledErrorCode::HostMemoryCensus,
        };
        self.errors
            .report(code, &RemoteError::new(error.to_string()));
    }
}

/// The input of a console whose shell has ended.
struct Console(Rc<dyn Terminal>);

impl ConsoleInput for Console {
    fn is_open(&self) -> bool {
        self.0.is_open()
    }

    fn write(&mut self, data: &str) -> std::io::Result<()> {
        self.0.write(data)
    }
}

/// `writeToExitedConsole(pty, steps)`. The keys after a pause are typed in their time.
fn ask_to_exit(pty: &Rc<SessionPty>) -> bool {
    let mut console = Console(Rc::clone(&pty.root.terminal));
    let steps = &pty.exit_sequence;
    let Some(rest) = write_to_exited_console(&mut console, steps).map(<[_]>::len) else {
        return false;
    };
    if rest > 0 {
        let pty = Rc::clone(pty);
        tokio::task::spawn_local(async move {
            for step in &pty.exit_sequence[pty.exit_sequence.len() - rest..] {
                match step {
                    ExitSequenceStep::Pause(pause) => {
                        let wait = Duration::try_from_secs_f64(pause.delay_ms.get() / 1_000.0);
                        sleep(wait.unwrap_or_default()).await;
                    }
                    // A best effort, as in the original.
                    ExitSequenceStep::Keys(keys) => drop(console.write(keys)),
                }
            }
        });
    }
    true
}

fn log_orphans(session_id: &str, result: &OrphanResult) {
    let asked = if result.asked {
        "asked it to exit"
    } else {
        "could not ask it to exit"
    };
    let names = match result.terminated.as_slice() {
        [] => String::new(),
        names => format!(" ({})", names.join(", ")),
    };
    tracing::info!(
        "[pty-host] session {session_id}'s shell exited on its own, leaving {} running; {asked}; exited by \
         themselves: {}; terminated after the grace: {}{names}",
        result.found.join(", "),
        result.exited_by_themselves.len(),
        result.terminated.len(),
    );
    if result.not_terminated > 0 {
        tracing::warn!(
            "[pty-host] session {session_id}: {} process(es) its exited shell left running could not be \
             terminated",
            result.not_terminated
        );
    }
}

struct AgentExitSteps<'a, G>(&'a Core<G>);

impl<G> WaitSteps for AgentExitSteps<'_, G> {
    fn clock(&self) -> &dyn Clock {
        &*self.0.deps.clock
    }

    fn is_stopping(&self) -> bool {
        self.0.is_shutting_down.get()
    }

    fn is_alive(&self, pid: u32) -> bool {
        (self.0.deps.is_alive)(pid)
    }
}

impl<G: Grid + 'static> Core<G> {
    /// `ensureOrphanApi()`. One that did not load is tried again at the next use.
    pub(super) fn ensure_orphan_api(&self) -> Option<Rc<dyn OrphanApi>> {
        let load = self.deps.load_orphan_api.as_ref()?;
        if let Some(api) = &*self.orphan_api.borrow() {
            return Some(Rc::clone(api));
        }
        match load() {
            Ok(api) => {
                *self.orphan_api.borrow_mut() = Some(Rc::clone(&api));
                Some(api)
            }
            Err(error) => {
                self.deps
                    .errors
                    .report(HandledErrorCode::OrphanApiLoad, &error);
                if !self.has_logged_orphan_api.replace(true) {
                    let message = &error.message;
                    tracing::warn!("[pty-host] could not load the Windows process API: {message}");
                }
                None
            }
        }
    }

    /// `pinRootOf(holder)`: holds on to the shell, so that its pid names nothing else while it is asked about.
    pub(super) fn pin_root_of(&self, root: &Root) {
        if !self.on_windows() {
            return;
        }
        let Some(api) = self.ensure_orphan_api() else {
            return;
        };
        let not_before_ms = root.spawned_at_ms - SPAWN_CLOCK_SLACK_MS;
        let pin = || api.pin_root(root.terminal.pid(), not_before_ms);
        if let Some(pin) = self.deps.monitor.time_sync_work("pty:pinRoot", pin) {
            root.started_at_ms.set(Some(pin.started_at_ms()));
            *root.pin.borrow_mut() = Some(pin);
        }
    }

    /// `unpinRoot(holder)`: lets go of it, and answers when it ended.
    pub(super) fn unpin_root(&self, root: &Root) -> Option<i64> {
        root.pin.borrow_mut().take()?.exited_at_ms()
    }

    /// `liveRoots()`
    pub(super) fn live_roots(&self) -> Vec<CensusLiveRoot> {
        lock(&self.mirror.live_roots).clone()
    }

    /// Keeps the list of open terminals that other threads read.
    pub(super) fn mirror_live_roots(&self) {
        let (ptys, raw_ptys) = (self.ptys.borrow(), self.raw_ptys.borrow());
        let sessions = ptys.values().filter(|pty| !pty.root.has_exited.get());
        let sessions = sessions.map(|pty| CensusLiveRoot {
            pid: pty.root.terminal.pid(),
            task_id: pty.task_id.clone(),
        });
        let raw = raw_ptys.values().map(|pty| CensusLiveRoot {
            pid: pty.root.terminal.pid(),
            task_id: None,
        });
        *lock(&self.mirror.live_roots) = sessions.chain(raw).collect();
    }

    /// `isLedgerRoot(entry)`: whether a reap may have to wait for what this terminal leaves running.
    fn task_to_wait_for<'a>(&self, pty: &'a SessionPty) -> Option<&'a str> {
        pty.task()
            .filter(|_| !self.is_shutting_down.get() && !pty.is_wsl)
    }

    /// `listDescendantsBeforeKill(entry)`: away from Windows, the agent of a shell about to be killed.
    pub(super) fn list_descendants_before_kill(
        self: &Rc<Self>,
        pty: &SessionPty,
    ) -> Option<Descendants> {
        let list = self
            .deps
            .list_before_kill
            .as_ref()
            .filter(|_| !self.on_windows())?;
        self.task_to_wait_for(pty)?;
        let shared = self.pre_kill_listing.borrow().clone();
        let listing = shared.unwrap_or_else(|| self.share_listing(list()));
        let root_pid = pty.root.terminal.pid();
        let descendants = async move {
            let cap = Duration::from_millis(KILL_SNAPSHOT_CAP_MS);
            let rows = timeout(cap, listing.rows).await.unwrap_or_default();
            agent_descendants_of(&rows, root_pid).into()
        };
        Some(descendants.boxed_local().shared())
    }

    /// Starts a list that every kill until its end shares.
    fn share_listing(
        self: &Rc<Self>,
        listing: LocalBoxFuture<'static, Vec<ProcessInfo>>,
    ) -> SharedListing {
        let number = self.listings_started.get() + 1;
        self.listings_started.set(number);
        let core = Rc::downgrade(self);
        let rows = async move {
            let rows: Rc<[ProcessInfo]> = listing.await.into();
            if let Some(core) = core.upgrade() {
                let mut shared = core.pre_kill_listing.borrow_mut();
                if shared
                    .as_ref()
                    .is_some_and(|shared| shared.number == number)
                {
                    *shared = None;
                }
            }
            rows
        };
        let rows = rows.boxed_local().shared();
        let shared = SharedListing { number, rows };
        *self.pre_kill_listing.borrow_mut() = Some(shared.clone());
        tokio::task::spawn_local(shared.rows.clone());
        shared
    }

    /// `listProcessesFor(shellPid)`
    pub(super) fn list_processes_for(
        self: &Rc<Self>,
        shell_pid: Option<u32>,
    ) -> LocalBoxFuture<'static, Vec<HostProcessInfo>> {
        let listing = (self.deps.list_processes)();
        let is_shared = self.deps.list_before_kill.is_some()
            && !self.on_windows()
            && self.pre_kill_listing.borrow().is_none()
            && !self.is_shutting_down.get();
        let listing = if is_shared {
            let shared = self.share_listing(listing);
            shared.rows.map(|rows| rows.to_vec()).boxed_local()
        } else {
            listing
        };
        let shell = shell_pid
            .filter(|_| self.on_windows())
            .and_then(|shell_pid| {
                let ptys = self.ptys.borrow();
                let shell = ptys
                    .values()
                    .find(|pty| pty.root.terminal.pid() == shell_pid)?;
                let started_at_ms = shell.root.started_at_ms.get()?;
                Some((shell_pid, started_at_ms, self.orphan_api.borrow().clone()?))
            });
        let monitor = Arc::clone(&self.deps.monitor);
        async move {
            let rows = listing.await;
            let mut rows: Vec<HostProcessInfo> =
                rows.into_iter().map(HostProcessInfo::from).collect();
            if let Some((shell_pid, started_at_ms, api)) = shell {
                let started_of = |pid| Some(api.identity_of(pid)?.started_at_ms);
                monitor.time_sync_work("listing:shellChildren", || {
                    mark_shells_children(&mut rows, shell_pid, started_at_ms, started_of);
                });
            }
            rows
        }
        .boxed_local()
    }

    /// `recordKilledRoot(entry, descendants)`. It is on the list before the kill, so a wait that is asked for right
    /// after the kill finds it.
    pub(super) fn record_killed_root(&self, pty: &SessionPty, descendants: Option<Descendants>) {
        let can_be_found = if self.on_windows() {
            self.deps.load_orphan_api.is_some()
        } else {
            descendants.is_some()
        };
        if let Some(task_id) = self.task_to_wait_for(pty).filter(|_| can_be_found) {
            self.record_root(pty, task_id, None, descendants);
        }
    }

    pub(super) fn record_orphaned_root(
        &self,
        pty: &SessionPty,
        cleanup: Shared<LocalBoxFuture<'static, ()>>,
    ) {
        if let Some(task_id) = pty.task() {
            self.record_root(pty, task_id, Some(cleanup), None);
        }
    }

    fn record_root(
        &self,
        pty: &SessionPty,
        task_id: &str,
        orphan_cleanup: Option<Shared<LocalBoxFuture<'static, ()>>>,
        descendants: Option<Descendants>,
    ) {
        let now = self.deps.clock.now_ms();
        let mut roots = self.exited_roots.borrow_mut();
        prune_exited_roots(&mut roots, now);
        roots.push(ExitedRoot {
            task_id: task_id.to_owned(),
            root_pid: pty.root.terminal.pid(),
            spawned_at_ms: pty.root.spawned_at_ms,
            root_started_at_ms: pty.root.started_at_ms.get(),
            exited_at_ms: now,
            orphan_cleanup,
            descendants,
        });
    }

    /// `awaitAgentExit(taskIds)`. Which shells it waits for is settled in this call.
    pub(super) fn await_agent_exit(
        self: &Rc<Self>,
        task_ids: &[String],
    ) -> impl Future<Output = AgentExitWait> + 'static {
        let mut roots = self.exited_roots.borrow_mut();
        prune_exited_roots(&mut roots, self.deps.clock.now_ms());
        let wanted = roots.iter().filter(|root| task_ids.contains(&root.task_id));
        let wanted: Vec<ExitedRoot> = wanted.cloned().collect();
        drop(roots);
        let core = Rc::clone(self);
        async move {
            if wanted.is_empty() || core.is_shutting_down.get() {
                return AgentExitWait::default();
            }
            let needs_parentage =
                |root: &ExitedRoot| root.orphan_cleanup.is_none() && root.descendants.is_none();
            let api = wanted
                .iter()
                .any(needs_parentage)
                .then(|| core.ensure_orphan_api());
            wait_for_exited_root_trees(
                api.flatten().as_deref(),
                &wanted,
                &core.protected_pids(),
                &AgentExitSteps(&*core),
                AGENT_EXIT_WAIT_MS,
            )
            .await
        }
    }

    /// `endOrphansOf(entry)`: ends what a shell that exited on its own left running, on Windows. `None` when there
    /// is nothing to end, or no way to tell what it is.
    pub(super) fn end_orphans_of(
        self: &Rc<Self>,
        pty: &Rc<SessionPty>,
        exited_at_ms: Option<i64>,
    ) -> Option<Shared<LocalBoxFuture<'static, ()>>> {
        if self.deps.load_orphan_api.is_none()
            || !self.on_windows()
            || pty.root.is_killed.get()
            || self.is_shutting_down.get()
            || pty.is_wsl
        {
            return None;
        }
        let api = self.orphan_api.borrow().clone();
        let lifetime = pty.root.started_at_ms.get().zip(exited_at_ms);
        let (Some(api), Some((started_at_ms, exited_at_ms))) = (api, lifetime) else {
            Self::log_unread_lifetime(pty);
            return None;
        };
        let (core, pty) = (Rc::clone(self), Rc::clone(pty));
        let cleanup = async move {
            let protected_pids = core.protected_pids();
            let root = DeadRoot {
                pid: pty.root.terminal.pid(),
                started_at_ms,
                exited_at_ms,
                protected_pids: &protected_pids,
            };
            let is_stopping = || core.is_shutting_down.get();
            let clock = &*core.deps.clock;
            let result =
                end_dead_root_orphans(&*api, root, clock, || ask_to_exit(&pty), is_stopping).await;
            if !result.found.is_empty() {
                log_orphans(short(&pty.session_id), &result);
            }
            core.release_terminal(&*pty.root.terminal);
        };
        let cleanup = cleanup.boxed_local().shared();
        tokio::task::spawn_local(cleanup.clone());
        Some(cleanup)
    }

    fn ensure_reaper(&self) -> Option<Reaper> {
        if let Some(reaper) = self.reaper.get() {
            return Some(Arc::clone(reaper));
        }
        let reaper = self.deps.create_reaper.as_ref()?(ReaperSurroundings {
            platform: self.deps.platform,
            own_pid: std::process::id(),
            mirror: Arc::clone(&self.mirror),
            errors: Arc::clone(&self.deps.errors),
            batch_started: Arc::clone(&self.deps.batch_started),
        })?;
        Some(Arc::clone(self.reaper.get_or_init(|| reaper)))
    }

    /// Asks the reaper on another thread, because it blocks. `otherwise` is the answer without one.
    pub(super) fn ask_reaper<T: Send + 'static>(
        &self,
        otherwise: T,
        ask: impl FnOnce(&dyn TaggedProcesses) -> T + Send + 'static,
    ) -> impl Future<Output = Result<T, RemoteError>> + 'static {
        let asked = self
            .ensure_reaper()
            .map(|reaper| tokio::task::spawn_blocking(move || ask(&*reaper)));
        async move {
            match asked {
                Some(asked) => asked
                    .await
                    .map_err(|error| RemoteError::new(error.to_string())),
                None => Ok(otherwise),
            }
        }
    }
}
