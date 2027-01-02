//! Finds out when a background shell has ended without its agent saying so, and when the agent itself has.
//!
//! Each cycle compares the processes below a session's terminal with what the engine tracks:
//!
//! - A shell whose process id is known has ended when that process is gone.
//! - The others are counted. Fewer shells than expected, two cycles in a row, means that some have ended.
//! - A named shell with no known process still runs while its output file grows. When the file was quiet for
//!   [`NAMED_SHELL_QUIESCENT_RECLAIM_CYCLES`] and shells are missing too, it has ended.
//! - The agent's transcript can say that a named shell has ended, whatever the processes say.
//!
//! The same list also shows a terminal with nothing below its shell: the agent has ended and the terminal
//! has not. That is looked at once a minute, or at once after [`BgShellWatcher::request_agent_absence_check`].
//!
//! Listing every process is slow, so a cycle in which no session needs the list only checks the terminals.
//!
//! A session on an SSH host has a terminal and no process here. So nothing above holds for it but the
//! transcript and the time limits of its shells. Its ids and numbers say nothing about this computer's processes.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::{Duration, UNIX_EPOCH};

use indexmap::IndexMap;
use kangentic_shared_domain::js;

use super::process_tree::{
    ProcessIndexByParent, ProcessInfo, has_no_non_console_descendants, topmost_shells,
};
use crate::timers::{TimerId, Timers};

/// How many cycles a named shell's output has to be quiet before it can count as ended.
pub const NAMED_SHELL_QUIESCENT_RECLAIM_CYCLES: u32 = 30;

/// After this many cycles in a row that listed the processes, the next ones come half as often.
pub const POLL_BACKOFF_STAGE_ONE_TREE_CYCLES: u32 = 5;

/// And after this many, a third as often.
pub const POLL_BACKOFF_STAGE_TWO_TREE_CYCLES: u32 = 15;

/// How many looks in a row have to find no agent.
pub const AGENT_ABSENCE_CONFIRM_CYCLES: u32 = 2;

/// How many looks a requested check gets. The agent only begins to end when it is requested.
pub const AGENT_ABSENCE_REQUEST_CYCLES: u32 = 5;

/// How many cycles are spent on finding a new shell's process.
const PID_CAPTURE_RETRY_CYCLES: u32 = 3;

/// Where the shell of a session's terminal runs. The agent runs below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootProcess {
    /// On this computer, with this process id.
    Here(u32),
    /// On an SSH host, so this computer has no process of it.
    OnHost,
}

impl RootProcess {
    const fn pid_here(self) -> Option<u32> {
        match self {
            Self::Here(pid) => Some(pid),
            Self::OnHost => None,
        }
    }
}

/// The list of processes, as the watcher asks for it.
pub trait ProcessProbe {
    fn is_alive(&self, pid: u32) -> bool;

    /// Lists every process and hands the list to `done`, on this thread and exactly once. An empty list says
    /// that it failed.
    fn list_all(&self, done: Box<dyn FnOnce(Vec<ProcessInfo>)>);

    fn dispose(&self);
}

/// An output file at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputFileSample {
    pub size_bytes: u64,
    pub mtime_ms: f64,
}

/// Looks at a background shell's output file.
pub trait OutputFiles {
    /// `None` when the file cannot be read.
    fn sample(&self, file: &Path) -> Option<OutputFileSample>;
}

/// The files on the disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemOutputFiles;

impl OutputFiles for SystemOutputFiles {
    fn sample(&self, file: &Path) -> Option<OutputFileSample> {
        let metadata = fs::metadata(file).ok()?;
        // A time before 1970 is negative.
        let modified = match metadata.modified().ok()?.duration_since(UNIX_EPOCH) {
            Ok(after) => after.as_secs_f64(),
            Err(before) => -before.duration().as_secs_f64(),
        };
        Some(OutputFileSample {
            size_bytes: metadata.len(),
            mtime_ms: modified * 1000.0,
        })
    }
}

/// What the watcher asks its owner, and tells it. A call may call the watcher again.
pub trait BgShellHost {
    /// `None` for a session without a terminal.
    fn root_process(&self, session_id: &str) -> Option<RootProcess>;

    /// How many background shells the engine tracks.
    fn active_shell_count(&self, session_id: &str) -> u32;

    /// Those of them that have an id.
    fn named_shell_ids(&self, session_id: &str) -> Vec<String>;

    /// How many tool calls run now.
    fn pending_tool_count(&self, session_id: &str) -> u32;

    /// Where the agent writes a shell's output.
    fn shell_output_file(&self, session_id: &str, shell_id: &str) -> Option<PathBuf>;

    /// Which of these shells have ended, by the agent's transcript.
    fn terminated_shells_in_transcript(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Vec<String>;

    /// Shells the open-work ledger still holds and the engine does not.
    fn ledger_only_shell_ids(&self, session_id: &str) -> Vec<String>;

    /// Whether the session's agent may be judged as gone.
    fn is_agent_absence_candidate(&self, session_id: &str) -> bool;

    /// End the background work whose own time limit has passed.
    fn end_expired_holders(&self, session_id: &str);

    /// So many shells without an id have ended.
    fn on_natural_exit(&self, session_id: &str, exited_count: u32);

    /// A shell's process is gone.
    fn on_shell_pid_exited(&self, session_id: &str, shell_id: &str);

    /// A named shell was quiet for long, and shells are missing.
    fn on_named_shell_likely_exited(&self, session_id: &str, shell_id: &str);

    /// The transcript says that a named shell has ended.
    fn on_named_shell_terminated(&self, session_id: &str, shell_id: &str);

    /// The transcript says so of a shell only the ledger holds.
    fn on_ledger_shell_terminated(&self, session_id: &str, shell_id: &str);

    /// The terminal itself has ended.
    fn on_root_process_died(&self, session_id: &str);

    /// The terminal runs, and its agent does not.
    fn on_agent_process_absent(&self, session_id: &str);

    /// Every background shell still runs.
    fn on_shells_observed_alive(&self, session_id: &str);
}

/// How often the watcher looks.
#[derive(Debug, Clone, Copy)]
pub struct BgShellWatcherOptions {
    pub poll_interval: Duration,
    pub agent_absence_sweep_interval: Duration,
}

impl Default for BgShellWatcherOptions {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_secs(2),
            agent_absence_sweep_interval: Duration::from_secs(60),
        }
    }
}

struct SampledOutput {
    file: PathBuf,
    last: OutputFileSample,
    quiescent_cycles: u32,
}

struct SessionWatch {
    root: RootProcess,
    /// Shells that are no background work, such as an MCP server's. `None` until the first list.
    pre_existing_helpers: Option<u32>,
    helper_pids: HashSet<u32>,
    /// New helpers that could not be told from a shell whose process is still looked for.
    held_back_helper_pids: HashSet<u32>,
    tracked_shell_pids: IndexMap<String, u32>,
    /// Shells whose process is looked for, with the cycles left.
    pending_captures: IndexMap<String, u32>,
    /// The one new shell of a tool call that runs now. It is the background shell when the agent moves the
    /// call to the background.
    candidate_foreground_shell_pid: Option<u32>,
    consecutive_deficit_cycles: u32,
    shell_output_files: HashMap<String, SampledOutput>,
    agent_absent_observations: u32,
}

impl SessionWatch {
    fn new(root: RootProcess) -> Self {
        Self {
            root,
            pre_existing_helpers: None,
            helper_pids: HashSet::new(),
            held_back_helper_pids: HashSet::new(),
            tracked_shell_pids: IndexMap::new(),
            pending_captures: IndexMap::new(),
            candidate_foreground_shell_pid: None,
            consecutive_deficit_cycles: 0,
            shell_output_files: HashMap::new(),
            agent_absent_observations: 0,
        }
    }

    fn is_tracked_pid(&self, pid: u32) -> bool {
        self.tracked_shell_pids
            .values()
            .any(|tracked| *tracked == pid)
    }

    /// The topmost shells that are neither a helper nor tracked, and run below none of each other and below
    /// no tracked shell. A build starts shells of its own, and one of those must not pass for the build.
    fn unaccounted_shell_pids(&self, tree: &SessionTree) -> Vec<u32> {
        let unaccounted: Vec<u32> = tree
            .topmost_shells
            .iter()
            .map(|shell| shell.pid)
            .filter(|pid| !self.helper_pids.contains(pid) && !self.is_tracked_pid(*pid))
            .collect();
        let parents: HashMap<u32, u32> = tree
            .descendants
            .iter()
            .map(|info| (info.pid, info.ppid))
            .collect();
        let is_nested = |pid: &u32| {
            std::iter::successors(parents.get(pid), |ancestor| parents.get(ancestor))
                .any(|ancestor| unaccounted.contains(ancestor) || self.is_tracked_pid(*ancestor))
        };
        let nested: HashSet<u32> = unaccounted.iter().copied().filter(is_nested).collect();
        unaccounted
            .into_iter()
            .filter(|pid| !nested.contains(pid))
            .collect()
    }

    /// Finds the processes of new shells: by the id, when it is a process id, or as the one new shell.
    fn capture_pending(&mut self, tree: &SessionTree) {
        if self.pending_captures.is_empty() {
            return;
        }
        let candidates = self.unaccounted_shell_pids(tree);
        let pending: Vec<(String, u32)> = self
            .pending_captures
            .iter()
            .map(|(id, left)| (id.clone(), *left))
            .collect();
        for (shell_id, retries_left) in pending {
            if self.tracked_shell_pids.contains_key(&shell_id) {
                self.pending_captures.shift_remove(&shell_id);
                continue;
            }
            let reported = process_id_of(&shell_id)
                .filter(|pid| tree.pids.contains(pid) && !self.is_tracked_pid(*pid));
            if let Some(pid) = reported {
                if self.helper_pids.remove(&pid) {
                    self.pre_existing_helpers = self
                        .pre_existing_helpers
                        .map(|count| count.saturating_sub(1));
                }
                self.tracked_shell_pids.insert(shell_id.clone(), pid);
                self.pending_captures.shift_remove(&shell_id);
                continue;
            }
            // Kept bug: the candidates are from before this loop, so a process the lines above gave to
            // another shell can be given to this one too.
            if let ([only], 1) = (candidates.as_slice(), self.pending_captures.len()) {
                self.tracked_shell_pids.insert(shell_id.clone(), *only);
                self.pending_captures.shift_remove(&shell_id);
            } else if retries_left <= 1 {
                self.pending_captures.shift_remove(&shell_id);
            } else {
                self.pending_captures.insert(shell_id, retries_left - 1);
            }
        }
    }

    /// Files the helpers that were held back, once no shell waits for its process.
    fn file_held_back_helpers(&mut self, tree: &SessionTree, unnamed_count: u32) {
        if self.pending_captures.is_empty() && unnamed_count == 0 {
            for pid in std::mem::take(&mut self.held_back_helper_pids) {
                if tree.pids.contains(&pid) && !self.is_tracked_pid(pid) {
                    self.helper_pids.insert(pid);
                }
            }
        }
    }
}

/// The processes below one session's terminal.
struct SessionTree<'list> {
    descendants: Vec<&'list ProcessInfo>,
    topmost_shells: Vec<&'list ProcessInfo>,
    pids: HashSet<u32>,
}

impl<'list> SessionTree<'list> {
    fn new(by_parent: &ProcessIndexByParent<'list>, root_pid: u32) -> Self {
        let descendants = by_parent.descendants(root_pid);
        Self {
            topmost_shells: topmost_shells(&descendants),
            pids: descendants.iter().map(|info| info.pid).collect(),
            descendants,
        }
    }

    fn shell_count(&self) -> u32 {
        u32::try_from(self.topmost_shells.len()).unwrap_or(u32::MAX)
    }
}

/// Some agents name a background shell by its process id.
fn process_id_of(shell_id: &str) -> Option<u32> {
    let is_number = js::is_digits(shell_id) && !shell_id.starts_with('0');
    is_number.then(|| shell_id.parse().ok()).flatten()
}

fn count(items: &[String]) -> u32 {
    u32::try_from(items.len()).unwrap_or(u32::MAX)
}

/// One watcher for all sessions.
pub struct BgShellWatcher {
    this: Weak<Self>,
    timers: Rc<Timers>,
    host: Rc<dyn BgShellHost>,
    probe: Rc<dyn ProcessProbe>,
    files: Rc<dyn OutputFiles>,
    options: BgShellWatcherOptions,
    /// A cycle keeps a session's entry while the owner may forget the session.
    sessions: RefCell<IndexMap<String, Rc<RefCell<SessionWatch>>>>,
    timer: Cell<Option<TimerId>>,
    polling: Cell<bool>,
    disposed: Cell<bool>,
    consecutive_tree_cycles: Cell<u32>,
    last_absence_sweep_ms: Cell<f64>,
    /// The looks left for each requested check.
    absence_check_requests: RefCell<IndexMap<String, u32>>,
}

impl BgShellWatcher {
    #[must_use]
    pub fn new(
        timers: Rc<Timers>,
        host: Rc<dyn BgShellHost>,
        probe: Rc<dyn ProcessProbe>,
        files: Rc<dyn OutputFiles>,
        options: BgShellWatcherOptions,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            timers,
            host,
            probe,
            files,
            options,
            sessions: RefCell::default(),
            timer: Cell::default(),
            polling: Cell::default(),
            disposed: Cell::default(),
            consecutive_tree_cycles: Cell::default(),
            last_absence_sweep_ms: Cell::default(),
            absence_check_requests: RefCell::default(),
        })
    }

    fn session(&self, session_id: &str) -> Option<Rc<RefCell<SessionWatch>>> {
        self.sessions.borrow().get(session_id).cloned()
    }

    /// The session, when its processes are on this computer.
    fn session_here(&self, session_id: &str) -> Option<Rc<RefCell<SessionWatch>>> {
        self.session(session_id)
            .filter(|session| session.borrow().root != RootProcess::OnHost)
    }

    /// Starts to watch a session once its terminal runs. A session that is watched gets its new terminal.
    pub fn register_session(&self, session_id: &str) {
        if self.disposed.get() {
            return;
        }
        let root = self.host.root_process(session_id);
        let Some(root) = root.filter(|root| *root != RootProcess::Here(0)) else {
            return;
        };
        self.reset_poll_backoff();
        if let Some(session) = self.session(session_id) {
            let mut session = session.borrow_mut();
            session.root = root;
            session.agent_absent_observations = 0;
            return;
        }
        let session = Rc::new(RefCell::new(SessionWatch::new(root)));
        self.sessions
            .borrow_mut()
            .insert(session_id.to_owned(), session);
        if self.timer.get().is_none() {
            self.schedule_cycle(self.options.poll_interval);
        }
    }

    pub fn unregister_session(&self, session_id: &str) {
        self.sessions.borrow_mut().shift_remove(session_id);
        self.absence_check_requests
            .borrow_mut()
            .shift_remove(session_id);
        if self.sessions.borrow().is_empty() {
            self.stop_polling();
        }
    }

    /// Looks for the session's agent in the next cycles, and not only at the next minute.
    pub fn request_agent_absence_check(&self, session_id: &str) {
        if self.disposed.get() || self.session_here(session_id).is_none() {
            return;
        }
        self.absence_check_requests
            .borrow_mut()
            .insert(session_id.to_owned(), AGENT_ABSENCE_REQUEST_CYCLES);
        self.reset_poll_backoff();
    }

    /// The agent started again, so it is not looked for.
    pub fn cancel_agent_absence_check(&self, session_id: &str) {
        self.absence_check_requests
            .borrow_mut()
            .shift_remove(session_id);
    }

    /// Notes a shell's process id.
    pub fn register_shell_pid(&self, session_id: &str, shell_id: &str, pid: u32) {
        if self.disposed.get() || pid == 0 {
            return;
        }
        let Some(session) = self.session_here(session_id) else {
            return;
        };
        session
            .borrow_mut()
            .tracked_shell_pids
            .insert(shell_id.to_owned(), pid);
        self.reset_poll_backoff();
    }

    /// The agent started a named shell. `moved_from_foreground` says that it was a running tool call before.
    pub fn note_background_shell_started(
        &self,
        session_id: &str,
        shell_id: &str,
        moved_from_foreground: bool,
    ) {
        if self.disposed.get() {
            return;
        }
        let Some(session) = self.session_here(session_id) else {
            return;
        };
        if session.borrow().tracked_shell_pids.contains_key(shell_id) {
            return;
        }
        self.reset_poll_backoff();
        let is_alive = |pid: &u32| self.probe.is_alive(*pid);
        // An id that is a running process is most likely this shell's, and the next cycle checks that.
        let reported = process_id_of(shell_id).filter(is_alive);
        let moved = session
            .borrow()
            .candidate_foreground_shell_pid
            .filter(|pid| reported.is_none() && moved_from_foreground && is_alive(pid));
        let mut session = session.borrow_mut();
        if let Some(pid) = moved {
            session.tracked_shell_pids.insert(shell_id.to_owned(), pid);
            session.candidate_foreground_shell_pid = None;
            session.pending_captures.shift_remove(shell_id);
        } else {
            session
                .pending_captures
                .insert(shell_id.to_owned(), PID_CAPTURE_RETRY_CYCLES);
        }
    }

    pub fn dispose(&self) {
        if self.disposed.replace(true) {
            return;
        }
        self.stop_polling();
        self.sessions.borrow_mut().clear();
        self.probe.dispose();
    }

    fn schedule_cycle(&self, delay: Duration) {
        let this = self.this.clone();
        let timer = self.timers.after(delay, move || {
            if let Some(watcher) = this.upgrade() {
                watcher.timer.set(None);
                watcher.run_cycle();
            }
        });
        self.timer.set(Some(timer));
    }

    fn stop_polling(&self) {
        if let Some(timer) = self.timer.take() {
            self.timers.clear(timer);
        }
    }

    fn next_delay(&self) -> Duration {
        let slower = match self.consecutive_tree_cycles.get() {
            POLL_BACKOFF_STAGE_TWO_TREE_CYCLES.. => 3,
            POLL_BACKOFF_STAGE_ONE_TREE_CYCLES.. => 2,
            _ => 1,
        };
        self.options.poll_interval * slower
    }

    /// Something changed, so the next cycle comes at the usual pace again.
    fn reset_poll_backoff(&self) {
        self.consecutive_tree_cycles.set(0);
        if self.timer.get().is_some() {
            self.stop_polling();
            self.schedule_cycle(self.options.poll_interval);
        }
    }

    fn run_cycle(&self) {
        if self.disposed.get() || self.sessions.borrow().is_empty() {
            return;
        }
        // A list that is still on its way, from before every session was forgotten and a new one came.
        if self.polling.get() {
            self.schedule_cycle(self.next_delay());
            return;
        }
        self.polling.set(true);
        // The sessions on a host come first, so that a slow or a failed list holds none of them up.
        let session_ids = self.check_host_sessions();
        if session_ids.is_empty() {
            self.consecutive_tree_cycles.set(0);
            self.end_cycle();
            return;
        }
        let needs_list = session_ids
            .iter()
            .any(|session_id| self.needs_list(session_id));
        if !needs_list && !self.is_absence_sweep_due(&session_ids) {
            self.consecutive_tree_cycles.set(0);
            for session_id in &session_ids {
                self.check_without_list(session_id);
            }
            self.end_cycle();
            return;
        }
        if needs_list {
            self.consecutive_tree_cycles
                .set(self.consecutive_tree_cycles.get() + 1);
        }
        self.last_absence_sweep_ms.set(self.timers.now_ms());
        let this = self.this.clone();
        self.probe.list_all(Box::new(move |all| {
            if let Some(watcher) = this.upgrade() {
                watcher.check_with_list(&session_ids, &all);
                watcher.end_cycle();
            }
        }));
    }

    /// Looks at each session on an SSH host, and gives back the ids of the others. No process here tells that
    /// such a session is over, so one without a terminal is forgotten. Whoever ended it has settled its state.
    fn check_host_sessions(&self) -> Vec<String> {
        let all: Vec<(String, Rc<RefCell<SessionWatch>>)> = self
            .sessions
            .borrow()
            .iter()
            .map(|(session_id, session)| (session_id.clone(), session.clone()))
            .collect();
        let mut here = Vec::new();
        for (session_id, session) in all {
            if session.borrow().root != RootProcess::OnHost {
                here.push(session_id);
            } else if self.host.root_process(&session_id).is_none() {
                self.unregister_session(&session_id);
            } else {
                self.drain_from_transcript(&session_id, &session);
            }
        }
        here
    }

    fn end_cycle(&self) {
        self.polling.set(false);
        let done = self.disposed.get() || self.sessions.borrow().is_empty();
        if !done && self.timer.get().is_none() {
            self.schedule_cycle(self.next_delay());
        }
    }

    /// Whether a session has shells to follow. One with helpers does too: a helper that ended unseen would
    /// later read as a background shell that did.
    fn needs_list(&self, session_id: &str) -> bool {
        let Some(session) = self.session(session_id) else {
            return false;
        };
        let has_shells = {
            let session = session.borrow();
            session.pre_existing_helpers != Some(0)
                || !session.pending_captures.is_empty()
                || !session.tracked_shell_pids.is_empty()
        };
        has_shells
            || self.host.active_shell_count(session_id) > 0
            || self.host.pending_tool_count(session_id) > 0
    }

    fn is_absence_sweep_due(&self, session_ids: &[String]) -> bool {
        let requested: Vec<String> = self
            .absence_check_requests
            .borrow()
            .keys()
            .cloned()
            .collect();
        let is_candidate = |session_id: &String| self.host.is_agent_absence_candidate(session_id);
        if requested.iter().any(is_candidate) {
            return true;
        }
        let since_last_ms = self.timers.now_ms() - self.last_absence_sweep_ms.get();
        since_last_ms >= self.options.agent_absence_sweep_interval.as_secs_f64() * 1000.0
            && session_ids.iter().any(is_candidate)
    }

    /// Says when the terminal has ended, and forgets the session then.
    fn has_root_died(&self, session_id: &str, root_pid: u32) -> bool {
        let died = !self.probe.is_alive(root_pid);
        if died {
            self.host.on_root_process_died(session_id);
            self.unregister_session(session_id);
        }
        died
    }

    fn check_without_list(&self, session_id: &str) {
        let Some(session) = self.session(session_id) else {
            return;
        };
        let Some(root_pid) = session.borrow().root.pid_here() else {
            return;
        };
        session.borrow_mut().candidate_foreground_shell_pid = None;
        if !self.has_root_died(session_id, root_pid) {
            self.drain_from_transcript(session_id, &session);
        }
    }

    /// Asks the transcript about the named shells with no known process, and about those only the ledger
    /// holds, in one read, so that the transcript is opened once a cycle.
    fn drain_from_transcript(&self, session_id: &str, session: &RefCell<SessionWatch>) {
        self.host.end_expired_holders(session_id);
        let mut shell_ids = self.host.named_shell_ids(session_id);
        shell_ids.retain(|shell_id| !session.borrow().tracked_shell_pids.contains_key(shell_id));
        let ledger_only = self.host.ledger_only_shell_ids(session_id);
        shell_ids.extend(ledger_only.iter().cloned());
        if shell_ids.is_empty() {
            return;
        }
        for shell_id in self
            .host
            .terminated_shells_in_transcript(session_id, &shell_ids)
        {
            if ledger_only.contains(&shell_id) {
                self.host.on_ledger_shell_terminated(session_id, &shell_id);
            } else {
                session.borrow_mut().shell_output_files.remove(&shell_id);
                self.host.on_named_shell_terminated(session_id, &shell_id);
            }
        }
    }

    fn check_with_list(&self, session_ids: &[String], all: &[ProcessInfo]) {
        let all_pids: HashSet<u32> = all.iter().map(|info| info.pid).collect();
        let by_parent = ProcessIndexByParent::new(all);
        for session_id in session_ids {
            self.check_session(session_id, &by_parent, &all_pids);
        }
        self.absence_check_requests
            .borrow_mut()
            .retain(|_, looks_left| {
                *looks_left -= 1;
                *looks_left > 0
            });
        let has_deficit = session_ids.iter().any(|session_id| {
            self.session(session_id)
                .is_some_and(|session| session.borrow().consecutive_deficit_cycles > 0)
        });
        if has_deficit {
            self.reset_poll_backoff();
        }
    }

    fn check_session(
        &self,
        session_id: &str,
        by_parent: &ProcessIndexByParent,
        all_pids: &HashSet<u32>,
    ) {
        let Some(session) = self.session(session_id) else {
            return;
        };
        let Some(root_pid) = session.borrow().root.pid_here() else {
            return;
        };
        if self.has_root_died(session_id, root_pid) {
            return;
        }
        self.drain_from_transcript(session_id, &session);
        // The terminal runs, so a list without it is a failed one.
        let root_pid = session.borrow().root.pid_here();
        let Some(root_pid) = root_pid.filter(|pid| all_pids.contains(pid)) else {
            return;
        };
        let tree = SessionTree::new(by_parent, root_pid);
        if self.is_agent_gone(session_id, &session, &tree) {
            return;
        }

        let tracked = self.host.active_shell_count(session_id);
        {
            let mut session = session.borrow_mut();
            if session.pre_existing_helpers.is_none() {
                session.pre_existing_helpers = Some(tree.shell_count().saturating_sub(tracked));
                session.helper_pids = tree.topmost_shells.iter().map(|shell| shell.pid).collect();
                return;
            }
            // Windows gives a process id to another program soon.
            session.helper_pids.retain(|pid| tree.pids.contains(pid));
        }
        self.drain_ended_pids(session_id, &session, &tree);
        self.compare_counts(session_id, &session, &tree);
    }

    /// Whether the agent was gone at two looks in a row. The session is forgotten then.
    fn is_agent_gone(
        &self,
        session_id: &str,
        session: &RefCell<SessionWatch>,
        tree: &SessionTree,
    ) -> bool {
        let absent = self.host.is_agent_absence_candidate(session_id)
            && has_no_non_console_descendants(tree.descendants.iter().copied());
        let observations = if absent {
            session.borrow().agent_absent_observations + 1
        } else {
            0
        };
        let gone = observations >= AGENT_ABSENCE_CONFIRM_CYCLES;
        session.borrow_mut().agent_absent_observations = if gone { 0 } else { observations };
        if gone {
            self.host.on_agent_process_absent(session_id);
            self.unregister_session(session_id);
        }
        gone
    }

    fn drain_ended_pids(
        &self,
        session_id: &str,
        session: &RefCell<SessionWatch>,
        tree: &SessionTree,
    ) {
        let ended: Vec<String> = {
            let session = session.borrow();
            let tracked = session.tracked_shell_pids.iter();
            tracked
                .filter(|(_, pid)| !tree.pids.contains(*pid))
                .map(|(shell_id, _)| shell_id.clone())
                .collect()
        };
        for shell_id in ended {
            session
                .borrow_mut()
                .tracked_shell_pids
                .shift_remove(&shell_id);
            self.host.on_shell_pid_exited(session_id, &shell_id);
        }
    }

    fn compare_counts(
        &self,
        session_id: &str,
        session: &RefCell<SessionWatch>,
        tree: &SessionTree,
    ) {
        let tracked = self.host.active_shell_count(session_id);
        let expected = session.borrow().pre_existing_helpers.unwrap_or(0) + tracked;
        let tools_run = self.host.pending_tool_count(session_id) > 0;
        let named_ids = self.host.named_shell_ids(session_id);
        let unnamed_count = tracked.saturating_sub(count(&named_ids));

        let every_pid_alive = {
            let mut session = session.borrow_mut();
            if !tools_run {
                session.candidate_foreground_shell_pid = None;
            }
            session.capture_pending(tree);
            session.file_held_back_helpers(tree, unnamed_count);
            let is_alive = |shell_id: &String| {
                let pid = session.tracked_shell_pids.get(shell_id);
                pid.is_some_and(|pid| tree.pids.contains(pid))
            };
            !named_ids.is_empty() && unnamed_count == 0 && named_ids.iter().all(is_alive)
        };
        let observed_alive =
            every_pid_alive || self.has_output_grown(session_id, session, &named_ids);
        if observed_alive {
            self.host.on_shells_observed_alive(session_id);
        }

        let shell_count = tree.shell_count();
        if shell_count > expected {
            let mut session = session.borrow_mut();
            session.consecutive_deficit_cycles = 0;
            let new_pids = session.unaccounted_shell_pids(tree);
            if tools_run {
                // A tool call's own shell. It ends with the call.
                session.candidate_foreground_shell_pid = match new_pids.as_slice() {
                    [only] => Some(*only),
                    _ => None,
                };
                return;
            }
            let helpers = session.pre_existing_helpers.unwrap_or(0);
            session.pre_existing_helpers = Some(helpers + (shell_count - expected));
            // The shell whose process is looked for can be one of these.
            if !session.pending_captures.is_empty() || unnamed_count > 0 {
                session.held_back_helper_pids.extend(new_pids);
            } else {
                session.helper_pids.extend(new_pids);
            }
        } else if shell_count < expected {
            let missing = expected - shell_count;
            self.on_missing_shells(
                session_id,
                session,
                missing,
                tools_run,
                unnamed_count,
                &named_ids,
            );
        } else {
            session.borrow_mut().consecutive_deficit_cycles = 0;
            if !observed_alive && tracked > 0 {
                self.host.on_shells_observed_alive(session_id);
            }
        }
    }

    /// Fewer shells run than expected. A new shell takes a moment to show, so the first such cycle only
    /// counts, and while a tool runs its own shell blurs the count.
    fn on_missing_shells(
        &self,
        session_id: &str,
        session: &RefCell<SessionWatch>,
        missing: u32,
        tools_run: bool,
        unnamed_count: u32,
        named_ids: &[String],
    ) {
        {
            let mut session = session.borrow_mut();
            session.consecutive_deficit_cycles += 1;
            if session.consecutive_deficit_cycles < 2 || tools_run {
                return;
            }
        }
        if unnamed_count > 0 {
            self.host
                .on_natural_exit(session_id, missing.min(unnamed_count));
        } else if named_ids.is_empty() {
            let mut session = session.borrow_mut();
            session.pre_existing_helpers = session
                .pre_existing_helpers
                .map(|helpers| helpers.saturating_sub(missing));
        } else {
            let quiet = quiet_shells(&session.borrow(), named_ids, missing);
            for shell_id in quiet {
                session.borrow_mut().shell_output_files.remove(&shell_id);
                self.host
                    .on_named_shell_likely_exited(session_id, &shell_id);
            }
        }
        session.borrow_mut().consecutive_deficit_cycles = 0;
    }

    /// Looks at each named shell's output file, and says whether one grew since the last cycle. The first
    /// look at a file only notes its size.
    fn has_output_grown(
        &self,
        session_id: &str,
        session: &RefCell<SessionWatch>,
        named_ids: &[String],
    ) -> bool {
        session
            .borrow_mut()
            .shell_output_files
            .retain(|shell_id, _| named_ids.contains(shell_id));
        let mut grew = false;
        for shell_id in named_ids {
            let known = session
                .borrow()
                .shell_output_files
                .get(shell_id)
                .map(|output| output.file.clone());
            let is_new = known.is_none();
            let Some(file) = known.or_else(|| self.host.shell_output_file(session_id, shell_id))
            else {
                continue;
            };
            let sample = self.files.sample(&file);
            let mut session = session.borrow_mut();
            let Some(sample) = sample else {
                session.shell_output_files.remove(shell_id);
                continue;
            };
            if is_new {
                let output = SampledOutput {
                    file,
                    last: sample,
                    quiescent_cycles: 0,
                };
                session.shell_output_files.insert(shell_id.clone(), output);
            } else if let Some(output) = session.shell_output_files.get_mut(shell_id) {
                if sample.size_bytes > output.last.size_bytes
                    || sample.mtime_ms > output.last.mtime_ms
                {
                    grew = true;
                    output.quiescent_cycles = 0;
                } else {
                    output.quiescent_cycles += 1;
                }
                output.last = sample;
            }
        }
        grew
    }
}

/// The named shells with no known process whose output was quiet for long, the quietest first, and no more
/// than are missing.
fn quiet_shells(session: &SessionWatch, named_ids: &[String], missing: u32) -> Vec<String> {
    let mut quiet: Vec<(u32, &String)> = named_ids
        .iter()
        .filter(|shell_id| !session.tracked_shell_pids.contains_key(*shell_id))
        .filter_map(|shell_id| {
            Some((
                session.shell_output_files.get(shell_id)?.quiescent_cycles,
                shell_id,
            ))
        })
        .filter(|(cycles, _)| *cycles >= NAMED_SHELL_QUIESCENT_RECLAIM_CYCLES)
        .collect();
    quiet.sort_by_key(|(cycles, _)| std::cmp::Reverse(*cycles));
    quiet.truncate(missing as usize);
    quiet
        .into_iter()
        .map(|(_, shell_id)| shell_id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_dated_before_1970_has_a_negative_time() {
        let path = std::env::temp_dir().join(format!("output-{}", uuid::Uuid::new_v4()));
        let file = fs::File::create(&path).unwrap();
        let moments = [Duration::from_millis(1500), Duration::ZERO].map(|before| {
            file.set_modified(UNIX_EPOCH - before).unwrap();
            SystemOutputFiles.sample(&path).unwrap().mtime_ms
        });
        drop(file);
        fs::remove_file(&path).unwrap();
        assert_eq!(moments, [-1500.0, 0.0]);
        assert_eq!(SystemOutputFiles.sample(&path), None);
    }
}
