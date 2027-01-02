//! Finds out when a background shell has ended without its agent saying so, and when the agent itself has.
//!
//! Each cycle compares the processes below a session's terminal with what the engine tracks:
//!
//! - A shell whose process id is known has ended when that process is gone. Most agents name no process, so it
//!   is guessed from what is new below the terminal. The end of a guessed one counts only for an agent that
//!   reports no ends itself, because the guess can be another shell's.
//! - Shells without an id are counted. Fewer than expected, two cycles in a row, means that some have ended.
//! - A named shell with no known process still runs while its output file grows. A quiet file says nothing.
//! - The agent's transcript can say that a named shell has ended, whatever the processes say.
//!
//! The hook that tells of a shell can be read seconds after the shell started, when the computer is busy. So a
//! new process becomes a helper on its second look, and can be taken back for [`LATE_START_HOOK_WINDOW_MS`].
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

/// How long after its first look a helper can still turn out to be the shell of a command that was announced late.
pub const LATE_START_HOOK_WINDOW_MS: f64 = 30_000.0;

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

    /// Whether the session's agent reports the end of each shell, in its transcript or through a hook.
    fn reports_shell_ends(&self, session_id: &str) -> bool;

    /// Shells the open-work ledger still holds and the engine does not.
    fn ledger_only_shell_ids(&self, session_id: &str) -> Vec<String>;

    /// Whether the session's agent may be judged as gone.
    fn is_agent_absence_candidate(&self, session_id: &str) -> bool;

    /// End the background work whose own time limit has passed.
    fn end_expired_holders(&self, session_id: &str);

    /// So many shells without an id have ended.
    fn on_natural_exit(&self, session_id: &str, exited_count: u32);

    /// A shell's process is gone. Not told of a guessed one when the agent reports the ends itself.
    fn on_shell_pid_exited(&self, session_id: &str, shell_id: &str);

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
}

/// The process of a named shell.
#[derive(Clone, Copy)]
struct ShellProcess {
    pid: u32,
    /// Nobody named it. It was the one new shell, or that of the tool call that moved to the background.
    is_guess: bool,
}

struct SessionWatch {
    root: RootProcess,
    /// Shells that are no background work, such as an MCP server's. `None` until the first list.
    pre_existing_helpers: Option<u32>,
    helper_pids: HashSet<u32>,
    /// New helpers that could not be told from a shell whose process is still looked for.
    held_back_helper_pids: HashSet<u32>,
    /// New shells that wait for their second look, which makes them helpers.
    unsettled_helper_pids: HashSet<u32>,
    /// When each shell was first seen. One that was there at the first list has no entry.
    first_seen_ms: HashMap<u32, f64>,
    /// Helpers that were taken back for an announced command. One can be its shell, or a real helper that
    /// outlives every command.
    taken_back_pids: HashSet<u32>,
    tracked_shell_pids: IndexMap<String, ShellProcess>,
    /// Shells whose process is looked for, with the cycles left.
    pending_captures: IndexMap<String, u32>,
    /// The new shell of a tool call that runs now. It is the background shell when the agent moves the call to
    /// the background. `None` when the new shells do not say which one it is.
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
            unsettled_helper_pids: HashSet::new(),
            first_seen_ms: HashMap::new(),
            taken_back_pids: HashSet::new(),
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
            .any(|process| process.pid == pid)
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

    /// The process of this shell is found, so it is looked for no longer.
    fn track(&mut self, shell_id: &str, process: ShellProcess) {
        self.pending_captures.shift_remove(shell_id);
        self.tracked_shell_pids.insert(shell_id.to_owned(), process);
    }

    /// Notes when each shell was first seen, and forgets those that are gone.
    fn date_shells(&mut self, tree: &SessionTree, now_ms: f64) {
        self.first_seen_ms.retain(|pid, _| tree.pids.contains(pid));
        self.taken_back_pids.retain(|pid| tree.pids.contains(pid));
        for shell in &tree.topmost_shells {
            if !self.helper_pids.contains(&shell.pid) {
                self.first_seen_ms.entry(shell.pid).or_insert(now_ms);
            }
        }
    }

    /// Takes the helpers back that were first seen since then, and waits for their second look again. Each gives
    /// its place in the count back.
    fn take_back_helpers(&mut self, since_ms: f64) -> Vec<u32> {
        let is_recent = |pid: &u32| {
            let first_seen = self.first_seen_ms.get(pid);
            first_seen.is_some_and(|seen_ms| *seen_ms >= since_ms)
        };
        let mut recent: Vec<u32> = self.helper_pids.iter().copied().filter(is_recent).collect();
        recent.sort_unstable();
        for pid in &recent {
            self.helper_pids.remove(pid);
        }
        self.unsettled_helper_pids.extend(&recent);
        self.taken_back_pids.extend(&recent);
        let taken = u32::try_from(recent.len()).unwrap_or(u32::MAX);
        self.pre_existing_helpers = self
            .pre_existing_helpers
            .map(|helpers| helpers.saturating_sub(taken));
        recent
    }

    /// Which of the new shells is that of the running tool call. A helper that was taken back for this call makes
    /// it unclear only for a while: the one shell that never was a helper and is older than that is the call's.
    fn foreground_shell(&self, new_pids: &[u32], since_ms: f64, reports_ends: bool) -> Option<u32> {
        if let [only] = new_pids {
            return Some(*only);
        }
        if !reports_ends {
            return None;
        }
        let mut lasting = new_pids.iter().filter(|pid| {
            let first_seen = self.first_seen_ms.get(pid);
            !self.taken_back_pids.contains(pid)
                && first_seen.is_some_and(|seen_ms| *seen_ms < since_ms)
        });
        let first = lasting.next().copied();
        first.filter(|_| lasting.next().is_none())
    }

    /// Whether a helper that was taken back can be what fills the place of a shell without an id. That shell would
    /// read as alive for as long as the helper lives, and no notice ends it.
    fn leans_on_taken_back(&self, unnamed_count: u32) -> bool {
        unnamed_count > 0
            && self
                .taken_back_pids
                .iter()
                .any(|pid| !self.helper_pids.contains(pid) && !self.is_tracked_pid(*pid))
    }

    /// Files the new shells as helpers, which the count then expects. No tool runs.
    fn file_new_shells(
        &mut self,
        new_pids: &[u32],
        seen_before: &HashSet<u32>,
        surplus: u32,
        named_ids: &[String],
        unnamed_count: u32,
    ) {
        let helpers = self.pre_existing_helpers.unwrap_or(0);
        let awaits_process = !self.pending_captures.is_empty() || unnamed_count > 0;
        let is_settled = |pid: &u32| seen_before.contains(pid);
        let settled: Vec<u32> = new_pids.iter().copied().filter(is_settled).collect();
        if !awaits_process && settled.len() < new_pids.len() {
            // One on its second look is filed although another is new. Otherwise another short shell at each look
            // would keep it out for good. A named shell without a process can be the settled one, and is counted.
            let is_tracked = |id: &String| self.tracked_shell_pids.contains_key(id);
            if named_ids.iter().all(is_tracked) {
                // Only the unseen ones stay out of the count. A settled one can be a helper that started again, and
                // the count still has its old place.
                let unseen = u32::try_from(new_pids.len() - settled.len()).unwrap_or(u32::MAX);
                let settled_count = u32::try_from(settled.len()).unwrap_or(u32::MAX);
                let more = settled_count.min(surplus.saturating_sub(unseen));
                self.pre_existing_helpers = Some(helpers + more);
                self.helper_pids.extend(settled);
            }
            let waits = new_pids
                .iter()
                .filter(|pid| !self.helper_pids.contains(pid));
            self.unsettled_helper_pids = waits.copied().collect();
            return;
        }
        self.pre_existing_helpers = Some(helpers + surplus);
        // The shell whose process is looked for can be one of these.
        if awaits_process {
            self.held_back_helper_pids.extend(new_pids);
        } else {
            self.helper_pids.extend(new_pids);
        }
    }

    /// Finds the processes of new shells: by the id, when it is a process id, or as the one new shell.
    fn capture_pending(&mut self, session_id: &str, tree: &SessionTree) {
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
            let reported = process_id_of(&shell_id)
                .filter(|pid| tree.pids.contains(pid) && !self.is_tracked_pid(*pid));
            if let Some(pid) = reported {
                if self.helper_pids.remove(&pid) {
                    self.pre_existing_helpers = self
                        .pre_existing_helpers
                        .map(|count| count.saturating_sub(1));
                }
                let is_guess = false;
                self.track(&shell_id, ShellProcess { pid, is_guess });
                log(
                    session_id,
                    &format!("shell {shell_id} is PID {pid}, as the CLI reported"),
                );
                continue;
            }
            // Kept bug: the candidates are from before this loop, so a process the lines above gave to
            // another shell can be given to this one too.
            if let ([only], 1) = (candidates.as_slice(), self.pending_captures.len()) {
                self.track_guess(session_id, &shell_id, *only, "the process tree");
            } else if retries_left <= 1 {
                self.pending_captures.shift_remove(&shell_id);
                let found = candidates.len();
                log(
                    session_id,
                    &format!("shell {shell_id} has no PID: {found} candidates in the process tree"),
                );
            } else {
                self.pending_captures.insert(shell_id, retries_left - 1);
            }
        }
    }

    fn track_guess(&mut self, session_id: &str, shell_id: &str, pid: u32, source: &str) {
        let is_guess = true;
        self.track(shell_id, ShellProcess { pid, is_guess });
        log(
            session_id,
            &format!("shell {shell_id} is PID {pid}, guessed from {source}"),
        );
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

/// One line for each change of what a hold is tied to, and never one for each look. A wrong process leaves no other
/// trace, because the end it causes looks like the command's own.
fn log(session_id: &str, message: &str) {
    let short_id: String = session_id.chars().take(8).collect();
    tracing::debug!("[BG-SHELL] session {short_id}: {message}");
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
        let is_guess = false;
        session
            .borrow_mut()
            .track(shell_id, ShellProcess { pid, is_guess });
        self.reset_poll_backoff();
    }

    /// The agent announced a tool call or a command. Its hook can come seconds after its shell started, and two looks
    /// before it have made that shell a helper. A helper is never taken for the shell of a command, so another one
    /// would be, and its end would end the hold. So the recent helpers are taken back.
    ///
    /// Only for an agent that reports the ends of its shells. A real helper that is taken back leaves the command
    /// without a process, and without a notice nobody would hear of its end.
    pub fn note_command_announced(&self, session_id: &str) {
        let Some(session) = self.session(session_id) else {
            return;
        };
        let may_have_helpers = {
            let session = session.borrow();
            session.pre_existing_helpers.is_some() && !session.helper_pids.is_empty()
        };
        if !may_have_helpers || !self.host.reports_shell_ends(session_id) {
            return;
        }
        let taken = session
            .borrow_mut()
            .take_back_helpers(self.window_start_ms());
        if !taken.is_empty() {
            let pids: Vec<String> = taken.iter().map(u32::to_string).collect();
            let pids = pids.join(", ");
            log(
                session_id,
                &format!("took back recent helper PIDs {pids} for an announced command"),
            );
        }
    }

    /// A shell that was first seen before this is no longer one whose hook can still be on its way.
    fn window_start_ms(&self) -> f64 {
        self.timers.now_ms() - LATE_START_HOOK_WINDOW_MS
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
            session.track_guess(session_id, shell_id, pid, "the foreground call that moved");
            session.candidate_foreground_shell_pid = None;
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
                || !session.unsettled_helper_pids.is_empty()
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

    /// Asks the transcript about the named shells whose process is not known or a guess, and about those only the
    /// ledger holds, in one read, so that the transcript is opened once a cycle.
    fn drain_from_transcript(&self, session_id: &str, session: &RefCell<SessionWatch>) {
        self.host.end_expired_holders(session_id);
        let mut shell_ids = self.host.named_shell_ids(session_id);
        shell_ids.retain(|shell_id| {
            let session = session.borrow();
            let process = session.tracked_shell_pids.get(shell_id);
            process.is_none_or(|process| process.is_guess)
        });
        let ledger_only = self.host.ledger_only_shell_ids(session_id);
        shell_ids.extend(ledger_only.iter().cloned());
        if shell_ids.is_empty() {
            return;
        }
        for shell_id in self
            .host
            .terminated_shells_in_transcript(session_id, &shell_ids)
        {
            {
                // Its process may live on, or end at the next look. Neither may end the shell twice.
                let mut session = session.borrow_mut();
                session.tracked_shell_pids.shift_remove(&shell_id);
                session.pending_captures.shift_remove(&shell_id);
            }
            log(
                session_id,
                &format!("shell {shell_id} ended: its notice is in the transcript"),
            );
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
            session.date_shells(&tree, self.timers.now_ms());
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
        let ended: Vec<(String, ShellProcess)> = {
            let session = session.borrow();
            let tracked = session.tracked_shell_pids.iter();
            tracked
                .filter(|(_, process)| !tree.pids.contains(&process.pid))
                .map(|(shell_id, process)| (shell_id.clone(), *process))
                .collect()
        };
        for (shell_id, ShellProcess { pid, is_guess }) in ended {
            session
                .borrow_mut()
                .tracked_shell_pids
                .shift_remove(&shell_id);
            if is_guess && self.host.reports_shell_ends(session_id) {
                // The short shell of a hook can have been taken for a command that runs on for long. The notice says
                // when the command ends, and until then its process is not known.
                log(
                    session_id,
                    &format!(
                        "PID {pid}, guessed for shell {shell_id}, exited: waiting for the shell's notice"
                    ),
                );
                continue;
            }
            let kind = if is_guess { "guessed" } else { "reported" };
            log(
                session_id,
                &format!("shell {shell_id} ended: its {kind} PID {pid} exited"),
            );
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
            session.capture_pending(session_id, tree);
            session.file_held_back_helpers(tree, unnamed_count);
            let is_alive = |shell_id: &String| {
                let process = session.tracked_shell_pids.get(shell_id);
                process.is_some_and(|process| tree.pids.contains(&process.pid))
            };
            !named_ids.is_empty() && unnamed_count == 0 && named_ids.iter().all(is_alive)
        };
        let observed_alive =
            every_pid_alive || self.has_output_grown(session_id, session, &named_ids);
        if observed_alive {
            self.host.on_shells_observed_alive(session_id);
        }

        let seen_before = std::mem::take(&mut session.borrow_mut().unsettled_helper_pids);
        let shell_count = tree.shell_count();
        if shell_count > expected {
            let reports_ends = tools_run && self.host.reports_shell_ends(session_id);
            let mut session = session.borrow_mut();
            session.consecutive_deficit_cycles = 0;
            let new_pids = session.unaccounted_shell_pids(tree);
            if tools_run {
                // The tool call's own shell ends with the call.
                session.candidate_foreground_shell_pid =
                    session.foreground_shell(&new_pids, self.window_start_ms(), reports_ends);
                // A first look from before the call still counts. An agent that runs one tool after the other rarely
                // leaves two looks in a row without one.
                let waits = new_pids.iter().filter(|pid| seen_before.contains(pid));
                session.unsettled_helper_pids = waits.copied().collect();
                return;
            }
            let surplus = shell_count - expected;
            session.file_new_shells(&new_pids, &seen_before, surplus, &named_ids, unnamed_count);
        } else if shell_count < expected {
            session.borrow_mut().consecutive_deficit_cycles += 1;
            if !tools_run {
                let counts = (shell_count, expected);
                let has_named = !named_ids.is_empty();
                self.on_missing_shells(session_id, session, counts, unnamed_count, has_named);
            }
        } else {
            let leans_on_taken_back = {
                let mut session = session.borrow_mut();
                session.consecutive_deficit_cycles = 0;
                session.leans_on_taken_back(unnamed_count)
            };
            if !observed_alive && tracked > 0 && !leans_on_taken_back {
                self.host.on_shells_observed_alive(session_id);
            }
        }
    }

    /// Fewer shells run than expected. A new shell takes a moment to show, so the first such cycle only counts, and
    /// while a tool runs its own shell blurs the count.
    fn on_missing_shells(
        &self,
        session_id: &str,
        session: &RefCell<SessionWatch>,
        (shell_count, expected): (u32, u32),
        unnamed_count: u32,
        has_named: bool,
    ) {
        if session.borrow().consecutive_deficit_cycles < 2 {
            return;
        }
        let missing = expected - shell_count;
        if unnamed_count > 0 {
            let ended = missing.min(unnamed_count);
            log(
                session_id,
                &format!(
                    "{ended} unnamed shell(s) ended: {shell_count} shells in the process tree, {expected} expected"
                ),
            );
            self.host.on_natural_exit(session_id, ended);
        } else if !has_named {
            let mut session = session.borrow_mut();
            session.pre_existing_helpers = session
                .pre_existing_helpers
                .map(|helpers| helpers.saturating_sub(missing));
        }
        // A command whose process was missed leaves the count short for as long as it runs, and a quiet output file
        // does not tell it from one that ended. So a named shell is not ended here. And the helpers stay as they
        // are, because a lower number would make the count fit and a dead shell look alive.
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
                let output = SampledOutput { file, last: sample };
                session.shell_output_files.insert(shell_id.clone(), output);
            } else if let Some(output) = session.shell_output_files.get_mut(shell_id) {
                grew |= sample.size_bytes > output.last.size_bytes
                    || sample.mtime_ms > output.last.mtime_ms;
                output.last = sample;
            }
        }
        grew
    }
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
