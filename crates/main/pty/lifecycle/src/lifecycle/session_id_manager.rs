//! Finding out the agent's own id for a session, which a later resume needs.
//!
//! The agent's output, its hook and a file it wrote are all read, and the first id wins. A file is the one
//! place that can name another session's conversation, because a scan finds any file of the agent in a folder.
//! So an id from a file is dropped when another session could own it: a session without an id starts a new
//! conversation, and one with a wrong id opens somebody else's.
//!
//! A scan whose files carry a time asks about each file while it looks
//! ([`FolderScan::may_be_another_sessions`]) and waits for a clear answer. The other scans are judged by
//! their result.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::{SessionIdCaptureSource, TimerId, Timers};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_escapes;
use kangentic_shared_types::StoredCliTarget;
use serde::Serialize;

use super::agent_output_tracker::UNRUN_LINE_CEILING_MS;
use super::deferred_kill::KILL_GRACE_MS;
use super::quoted_session_ids::match_unquoted_session_id;
use crate::Platform;
use crate::agent_parser::AgentParser;
use crate::readers::short;

/// Twice what Windows sends in one chunk, in UTF-16 units, so that an id cut between two chunks is whole.
const BUFFER_MAX: usize = 8192;

/// How long after its start a session may take to give its id before the miss is noted.
pub const SESSION_ID_CAPTURE_WINDOW_MS: u64 = 30_000;

/// How long after its start an id still counts as a late one. After that the session is reported without.
pub const SESSION_ID_CAPTURE_CEILING_MS: f64 = 5.0 * 60_000.0;

/// A session of the same agent in the same folder that started this close makes a found file ambiguous.
const FOLDER_SCAN_AMBIGUITY_MS: f64 = 60_000.0;

/// How far before a session's start the time in its own file may lie.
const STAMP_SLACK_MS: f64 = 1_000.0;

/// Finds a session id in a terminal's output, also one that is cut between two chunks.
#[derive(Debug)]
pub struct SessionIdScanner {
    buffer: String,
    buffer_max: usize,
}

impl Default for SessionIdScanner {
    fn default() -> Self {
        Self::new(BUFFER_MAX)
    }
}

impl SessionIdScanner {
    /// Keeps the last `buffer_max` UTF-16 units.
    #[must_use]
    pub const fn new(buffer_max: usize) -> Self {
        Self {
            buffer: String::new(),
            buffer_max,
        }
    }

    /// Reads the next chunk. `from_output` is the agent's own search. `quoted_session_ids` are the ids Kangentic
    /// sent, which are passed over. They stay in the buffer, so one that is only half in is judged again with the
    /// next chunk.
    pub fn scan_chunk(
        &mut self,
        data: &str,
        from_output: impl Fn(&str) -> Option<String>,
        quoted_session_ids: &[String],
    ) -> Option<String> {
        self.buffer.push_str(data);
        if js::length(&self.buffer) > self.buffer_max {
            let kept = js::last_units(&self.buffer, self.buffer_max);
            // The original keeps the second half of a character that the cut goes through.
            let is_cut_through = js::length(kept) < self.buffer_max;
            self.buffer = if is_cut_through {
                format!("\u{FFFD}{kept}")
            } else {
                kept.to_owned()
            };
        }
        let text = strip_ansi_escapes(&self.buffer);
        match_unquoted_session_id(&text, from_output, quoted_session_ids)
    }

    pub fn reset(&mut self) {
        self.buffer.clear();
    }
}

/// Reads a whole scrollback once, and passes over the ids Kangentic sent.
pub fn scan_scrollback(
    scrollback: &str,
    from_output: impl Fn(&str) -> Option<String>,
    quoted_session_ids: &[String],
) -> Option<String> {
    let text = strip_ansi_escapes(scrollback);
    match_unquoted_session_id(&text, from_output, quoted_session_ids)
}

/// The ways an agent gives its session id (`runtime.sessionId` of its adapter).
pub trait SessionIdStrategy {
    /// The agent's hook can name the id. The hook itself is read elsewhere.
    fn reads_hook(&self) -> bool {
        false
    }

    /// The agent prints the id, and [`Self::find_in_output`] finds it.
    fn reads_output(&self) -> bool {
        false
    }

    /// The id in a piece of output (`fromOutput`).
    fn find_in_output(&self, _text: &str) -> Option<String> {
        None
    }

    /// The agent writes a file that names the id, and [`Self::scan_folder`] finds it.
    fn scans_folder(&self) -> bool {
        false
    }

    /// Looks for the agent's file, for as long as the adapter sees fit (`fromFilesystem`). Call `done` once,
    /// and after this call has returned, because the original waits on a promise here.
    fn scan_folder(&self, _scan: FolderScan, _done: FolderScanDone) {}

    /// The scan finds only a session that started within a minute of its own.
    fn filesystem_match_within_spawn_window(&self) -> bool {
        false
    }

    /// The agent writes nothing before its first prompt.
    fn conversation_starts_at_first_prompt(&self) -> bool {
        false
    }
}

/// Takes the id a scan found, `None` when it gave up, or why it failed.
pub type FolderScanDone = Box<dyn FnOnce(Result<Option<String>, Box<dyn Error>>)>;

/// The session manager, to the [`SessionIdManager`]. A call may call the manager again.
///
/// The manager holds this for as long as it lives, so an owner gives it an object that points back weakly.
pub trait SessionIdHost {
    /// This run has reported an id.
    fn has_agent_session_id(&self, session_id: &str) -> bool;

    fn notify_agent_session_id(
        &self,
        session_id: &str,
        agent_session_id: &str,
        source: SessionIdCaptureSource,
    );

    /// The session has a row.
    fn session_exists(&self, session_id: &str) -> bool;

    /// The id on the session's row, which a resume has before this run reports one.
    fn agent_session_id_of(&self, session_id: &str) -> Option<String>;

    /// The agent session ids the other sessions of this run hold or held.
    fn claimed_session_ids_besides(&self, session_id: &str) -> HashSet<String>;

    /// When the session's shell ran the typed line, in milliseconds since 1970.
    fn typed_line_ran_at(&self, session_id: &str) -> Option<f64>;

    /// `false` only when nothing was typed or sent into the session since its start.
    fn may_have_been_prompted(&self, session_id: &str) -> bool;

    /// No id came within [`SESSION_ID_CAPTURE_WINDOW_MS`]. One can still come.
    fn on_capture_window_passed(&self, session_id: &str);

    /// How a session past the window ended.
    fn on_capture_outcome(&self, session_id: &str, outcome: SessionIdCaptureOutcome);
}

/// What the search for the agent's file did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderScanOutcome {
    /// The agent has no such search.
    None,
    Pending,
    Found,
    /// It gave up.
    Empty,
    /// It found an id that another session could own.
    Dropped,
    Failed,
}

/// Why a session is reported without an id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NeverSettledBy {
    /// Its row went.
    Removed,
    /// [`SESSION_ID_CAPTURE_CEILING_MS`] passed.
    Ceiling,
}

/// The end of a session that had no id when the window passed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum SessionIdCaptureOutcome {
    Late {
        captured_after_ms: f64,
        captured_at: f64,
        captured_by: SessionIdCaptureSource,
        filesystem_scan: FolderScanOutcome,
    },
    Never {
        settled_by: NeverSettledBy,
        settled_at: f64,
        filesystem_scan: FolderScanOutcome,
    },
}

/// A file a scan found, and when its conversation started.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderScanCandidate {
    pub agent_session_id: String,
    pub started_at_ms: f64,
}

/// What a scan was last told about a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// No other session's.
    Own,
    /// This session's, or another's.
    InDoubt,
    /// Seen once, before any prompt here.
    Unprompted,
    /// It was there before this session's first prompt. That is final.
    NotOwn,
}

#[derive(Debug, Clone, Copy)]
struct Candidate {
    verdict: Verdict,
    /// The drop was logged.
    warned: bool,
}

/// What a session's row said when the session was removed.
#[derive(Debug, Clone, Copy)]
struct Departure {
    at_ms: f64,
    /// The latest moment its agent can have written a file.
    last_stamp_at_ms: f64,
    typed_line_ran_at_ms: Option<f64>,
    never_prompted: bool,
}

/// One start of a session. A second start under the same id is another one, and `Rc::ptr_eq` tells them apart.
struct Spawn {
    session_id: String,
    folder: String,
    agent_name: String,
    spawned_at_ms: f64,
    filesystem_scan: Cell<FolderScanOutcome>,
    match_within_spawn_window: bool,
    starts_at_first_prompt: bool,
    exited: Cell<bool>,
    /// It had an id, kept for a removal that comes after its row is gone.
    identified: Cell<bool>,
    departure: Cell<Option<Departure>>,
    candidates: RefCell<HashMap<String, Candidate>>,
}

struct PastWindow {
    spawned_at_ms: f64,
    ceiling: TimerId,
}

/// What a scan knows about its session, and what it may ask.
pub struct FolderScan {
    pub spawned_at_ms: f64,
    pub cwd: String,
    /// Where the CLI runs when it is not this computer.
    pub cli_target: Option<StoredCliTarget>,
    manager: Weak<SessionIdManager>,
    spawn: Rc<Spawn>,
}

impl FolderScan {
    /// Whether an id would still be used. A scan asks between its reads, and stops at a no.
    #[must_use]
    pub fn should_continue(&self) -> bool {
        let session_id = &self.spawn.session_id;
        self.manager.upgrade().is_some_and(|manager| {
            manager.is_current(&self.spawn)
                && !self.spawn.exited.get()
                && manager.host.session_exists(session_id)
                && !(manager.host.has_agent_session_id(session_id)
                    && manager.holds_agent_session_id(session_id))
        })
    }

    /// The ids of the other sessions, as they are now.
    #[must_use]
    pub fn claimed_session_ids(&self) -> HashSet<String> {
        self.manager
            .upgrade()
            .map(|manager| {
                manager
                    .host
                    .claimed_session_ids_besides(&self.spawn.session_id)
            })
            .unwrap_or_default()
    }

    /// When the shell ran the typed line, once it has.
    #[must_use]
    pub fn typed_line_ran_at_ms(&self) -> Option<f64> {
        let manager = self.manager.upgrade()?;
        if !manager.is_current(&self.spawn) {
            return None;
        }
        manager.typed_line_ran_at(&self.spawn)
    }

    /// Whether this file may be another session's. On a yes the scan leaves it and asks again on its next
    /// pass. Always `false` for a CLI on another system, whose clock can differ from this one's.
    #[must_use]
    pub fn may_be_another_sessions(&self, file: &FolderScanCandidate) -> bool {
        self.cli_target.is_none()
            && self
                .manager
                .upgrade()
                .is_some_and(|manager| manager.may_be_another_sessions(&self.spawn, file))
    }
}

/// A session at its start.
pub struct SessionIdStart<'a> {
    pub session_id: &'a str,
    pub agent_parser: Option<&'a dyn AgentParser>,
    pub cwd: &'a str,
    pub agent_name: &'a str,
    /// The app chose the id itself, so a miss needs no warning.
    pub has_known_agent_session_id: bool,
    pub cli_target: Option<StoredCliTarget>,
    /// When the agent started, for one that another app started. Otherwise it starts now.
    pub started_at_ms: Option<f64>,
}

/// Collects the agent's session id of every session.
pub struct SessionIdManager {
    this: Weak<Self>,
    timers: Rc<Timers>,
    host: Rc<dyn SessionIdHost>,
    platform: Platform,
    scanners: RefCell<HashMap<String, SessionIdScanner>>,
    diagnostic_timers: RefCell<HashMap<String, TimerId>>,
    /// The current start of each session.
    spawns: RefCell<IndexMap<String, Rc<Spawn>>>,
    /// Sessions removed without an id, for as long as a scan could still find a file of theirs.
    departed: RefCell<Vec<Rc<Spawn>>>,
    /// Sessions without an id after the window.
    past_window: RefCell<HashMap<String, PastWindow>>,
}

impl SessionIdManager {
    #[must_use]
    pub fn new(timers: Rc<Timers>, host: Rc<dyn SessionIdHost>, platform: Platform) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            timers,
            host,
            platform,
            scanners: RefCell::default(),
            diagnostic_timers: RefCell::default(),
            spawns: RefCell::default(),
            departed: RefCell::default(),
            past_window: RefCell::default(),
        })
    }

    /// Starts to look for the id. Call it once for each start of a session.
    pub fn init(&self, start: SessionIdStart<'_>) {
        let session_id = start.session_id;
        // An earlier start under this id ended without one. This start may hold an id already, which must not
        // read as the earlier one's.
        if self.past_window.borrow().contains_key(session_id) {
            self.report_never(session_id, NeverSettledBy::Removed);
        }
        let Some(strategy) = start.agent_parser.and_then(AgentParser::session_id) else {
            return;
        };
        let spawned_at_ms = start.started_at_ms.unwrap_or_else(|| self.timers.now_ms());
        let spawn = Rc::new(Spawn {
            session_id: session_id.to_owned(),
            folder: self.folder_key(start.cwd),
            agent_name: start.agent_name.to_owned(),
            spawned_at_ms,
            filesystem_scan: Cell::new(if strategy.scans_folder() {
                FolderScanOutcome::Pending
            } else {
                FolderScanOutcome::None
            }),
            match_within_spawn_window: strategy.filesystem_match_within_spawn_window(),
            starts_at_first_prompt: strategy.conversation_starts_at_first_prompt(),
            exited: Cell::new(false),
            identified: Cell::new(start.has_known_agent_session_id),
            departure: Cell::new(None),
            candidates: RefCell::default(),
        });
        self.spawns
            .borrow_mut()
            .insert(session_id.to_owned(), spawn.clone());

        let has_capture_path =
            strategy.reads_hook() || strategy.reads_output() || strategy.scans_folder();
        if has_capture_path && !start.has_known_agent_session_id {
            self.arm_diagnostic(&spawn);
        }
        if strategy.scans_folder() {
            let scan = FolderScan {
                spawned_at_ms,
                cwd: start.cwd.to_owned(),
                cli_target: start.cli_target,
                manager: self.this.clone(),
                spawn: spawn.clone(),
            };
            let this = self.this.clone();
            strategy.scan_folder(
                scan,
                Box::new(move |found| {
                    if let Some(this) = this.upgrade() {
                        this.finish_folder_scan(&spawn, found);
                    }
                }),
            );
        }
    }

    /// A folder, compared the way the file system compares it.
    fn folder_key(&self, cwd: &str) -> String {
        let resolved = self.platform.resolve(&[cwd]);
        if self.platform == Platform::Linux {
            resolved
        } else {
            resolved.to_lowercase()
        }
    }

    fn arm_diagnostic(&self, spawn: &Rc<Spawn>) {
        let (this, armed_for) = (self.this.clone(), spawn.clone());
        let window = Duration::from_millis(SESSION_ID_CAPTURE_WINDOW_MS);
        let timer = self.timers.after(window, move || {
            if let Some(this) = this.upgrade() {
                this.pass_window(&armed_for);
            }
        });
        // A timer of an earlier start under this id goes on, as in the original.
        self.diagnostic_timers
            .borrow_mut()
            .insert(spawn.session_id.clone(), timer);
    }

    fn pass_window(&self, spawn: &Spawn) {
        let session_id = &spawn.session_id;
        self.diagnostic_timers.borrow_mut().remove(session_id);
        if self.holds_agent_session_id(session_id) {
            return;
        }
        tracing::warn!(
            "[session-manager] {} session ID not captured after {}s for session {} - --resume will not work.",
            spawn.agent_name,
            SESSION_ID_CAPTURE_WINDOW_MS / 1000,
            short(session_id),
        );
        if self.host.session_exists(session_id) {
            self.mark_past_window(session_id, spawn.spawned_at_ms);
        }
    }

    fn finish_folder_scan(&self, spawn: &Rc<Spawn>, found: Result<Option<String>, Box<dyn Error>>) {
        let session_id = &spawn.session_id;
        let captured_id = match found {
            Ok(captured_id) => captured_id.filter(|captured_id| !captured_id.is_empty()),
            Err(error) => {
                spawn.filesystem_scan.set(FolderScanOutcome::Failed);
                tracing::warn!(
                    "[session-manager] fromFilesystem capture failed for session={}: {error}",
                    short(session_id),
                );
                return;
            }
        };
        let Some(captured_id) = captured_id else {
            spawn
                .filesystem_scan
                .set(if self.waits_on_another_session(spawn) {
                    FolderScanOutcome::Dropped
                } else {
                    FolderScanOutcome::Empty
                });
            return;
        };
        spawn.filesystem_scan.set(FolderScanOutcome::Found);
        if !self.is_current(spawn)
            || self.host.has_agent_session_id(session_id)
            || !self.host.session_exists(session_id)
        {
            return;
        }
        let agent_name = &spawn.agent_name;
        if let Some(conflict) = self.folder_match_conflict(spawn, &captured_id) {
            spawn.filesystem_scan.set(FolderScanOutcome::Dropped);
            tracing::warn!(
                "[{agent_name}] Dropped a session ID found in the folder for {}: {conflict}.",
                short(session_id),
            );
            return;
        }
        tracing::info!(
            "[{agent_name}] Captured session ID from filesystem: {}...",
            js::first_units(&captured_id, 16),
        );
        self.host.notify_agent_session_id(
            session_id,
            &captured_id,
            SessionIdCaptureSource::Filesystem,
        );
    }

    /// The session has its id. Call it for every way an id can come.
    pub fn note_captured(&self, session_id: &str, source: SessionIdCaptureSource) {
        if let Some(spawn) = self.current(session_id) {
            spawn.identified.set(true);
        }
        let Some(pending) = self.settle_past_window(session_id) else {
            return;
        };
        let captured_at = self.timers.now_ms();
        let outcome = SessionIdCaptureOutcome::Late {
            captured_after_ms: captured_at - pending.spawned_at_ms,
            captured_at,
            captured_by: source,
            filesystem_scan: self.filesystem_scan_of(session_id),
        };
        self.host.on_capture_outcome(session_id, outcome);
    }

    fn current(&self, session_id: &str) -> Option<Rc<Spawn>> {
        self.spawns.borrow().get(session_id).cloned()
    }

    fn is_current(&self, spawn: &Rc<Spawn>) -> bool {
        self.current(&spawn.session_id)
            .is_some_and(|current| Rc::ptr_eq(&current, spawn))
    }

    fn holds_agent_session_id(&self, session_id: &str) -> bool {
        self.host.agent_session_id_of(session_id).is_some()
    }

    fn typed_line_ran_at(&self, spawn: &Spawn) -> Option<f64> {
        if let Some(departure) = spawn.departure.get() {
            return departure.typed_line_ran_at_ms;
        }
        // A time from before the start is an earlier start's.
        self.host
            .typed_line_ran_at(&spawn.session_id)
            .filter(|ran_at| ran_at.is_finite() && *ran_at >= spawn.spawned_at_ms)
    }

    fn filesystem_scan_of(&self, session_id: &str) -> FolderScanOutcome {
        let Some(spawn) = self.current(session_id) else {
            return FolderScanOutcome::None;
        };
        let outcome = spawn.filesystem_scan.get();
        if outcome == FolderScanOutcome::Pending && self.waits_on_another_session(&spawn) {
            return FolderScanOutcome::Dropped;
        }
        outcome
    }

    fn mark_past_window(&self, session_id: &str, spawned_at_ms: f64) {
        self.host.on_capture_window_passed(session_id);
        let until_ceiling =
            (spawned_at_ms + SESSION_ID_CAPTURE_CEILING_MS - self.timers.now_ms()).max(0.0);
        let (this, waited_for) = (self.this.clone(), session_id.to_owned());
        let ceiling =
            self.timers
                .after(Duration::from_secs_f64(until_ceiling / 1000.0), move || {
                    if let Some(this) = this.upgrade() {
                        this.settle_never(&waited_for, NeverSettledBy::Ceiling);
                    }
                });
        let pending = PastWindow {
            spawned_at_ms,
            ceiling,
        };
        self.past_window
            .borrow_mut()
            .insert(session_id.to_owned(), pending);
    }

    fn settle_past_window(&self, session_id: &str) -> Option<PastWindow> {
        let pending = self.past_window.borrow_mut().remove(session_id)?;
        self.timers.clear(pending.ceiling);
        Some(pending)
    }

    fn settle_never(&self, session_id: &str, settled_by: NeverSettledBy) {
        if !self.past_window.borrow().contains_key(session_id) {
            return;
        }
        if self.holds_agent_session_id(session_id) {
            self.note_captured(session_id, SessionIdCaptureSource::Unknown);
        } else {
            self.report_never(session_id, settled_by);
        }
    }

    fn report_never(&self, session_id: &str, settled_by: NeverSettledBy) {
        self.settle_past_window(session_id);
        let outcome = SessionIdCaptureOutcome::Never {
            settled_by,
            settled_at: self.timers.now_ms(),
            filesystem_scan: self.filesystem_scan_of(session_id),
        };
        self.host.on_capture_outcome(session_id, outcome);
    }

    /// Looks for the id in a chunk of the terminal's output.
    pub fn on_data(&self, session_id: &str, data: &str, agent_parser: Option<&dyn AgentParser>) {
        let Some(strategy) = self.output_strategy(session_id, agent_parser) else {
            return;
        };
        let captured_id = {
            let mut scanners = self.scanners.borrow_mut();
            let scanner = scanners.entry(session_id.to_owned()).or_default();
            let captured_id = scanner
                .scan_chunk(data, |text| strategy.find_in_output(text), &[])
                .filter(|captured_id| !captured_id.is_empty());
            if captured_id.is_some() {
                scanner.reset();
            }
            captured_id
        };
        if let Some(captured_id) = captured_id {
            self.host.notify_agent_session_id(
                session_id,
                &captured_id,
                SessionIdCaptureSource::Output,
            );
        }
    }

    /// Looks for the id in all that the terminal itself printed, when the session is paused. `quoted_session_ids` are
    /// the ids Kangentic sent to the session.
    pub fn scan_scrollback(
        &self,
        session_id: &str,
        agent_parser: Option<&dyn AgentParser>,
        raw_scrollback: &str,
        quoted_session_ids: &[String],
    ) {
        let captured_id = self
            .output_strategy(session_id, agent_parser)
            .and_then(|strategy| {
                let from_output = |text: &str| strategy.find_in_output(text);
                scan_scrollback(raw_scrollback, from_output, quoted_session_ids)
            })
            .filter(|captured_id| !captured_id.is_empty());
        if let Some(captured_id) = captured_id {
            self.host.notify_agent_session_id(
                session_id,
                &captured_id,
                SessionIdCaptureSource::Scrollback,
            );
        }
    }

    /// The search in the output, for a session that still needs its id.
    fn output_strategy<'a>(
        &self,
        session_id: &str,
        agent_parser: Option<&'a dyn AgentParser>,
    ) -> Option<&'a dyn SessionIdStrategy> {
        let strategy = agent_parser?.session_id()?;
        let is_needed = strategy.reads_output() && !self.host.has_agent_session_id(session_id);
        is_needed.then_some(strategy)
    }

    /// The session's terminal exited.
    pub fn note_exited(&self, session_id: &str) {
        if let Some(spawn) = self.current(session_id) {
            spawn.exited.set(true);
            return;
        }
        let now_ms = self.timers.now_ms();
        for departed in self.departed.borrow().iter() {
            let Some(mut departure) = departed.departure.get() else {
                continue;
            };
            if departed.session_id == session_id {
                departure.last_stamp_at_ms = departure.last_stamp_at_ms.min(now_ms);
                departed.departure.set(Some(departure));
            }
        }
    }

    /// Takes back the warning of a session without an id.
    pub fn clear_diagnostic(&self, session_id: &str) {
        let timer = self.diagnostic_timers.borrow_mut().remove(session_id);
        if let Some(timer) = timer {
            self.timers.clear(timer);
        }
    }

    pub fn remove_session(&self, session_id: &str) {
        self.settle_never(session_id, NeverSettledBy::Removed);
        if let Some(spawn) = self.current(session_id) {
            self.note_departed(&spawn);
        }
        self.clear_diagnostic(session_id);
        self.scanners.borrow_mut().remove(session_id);
        self.spawns.borrow_mut().shift_remove(session_id);
    }

    fn note_departed(&self, spawn: &Rc<Spawn>) {
        let now_ms = self.timers.now_ms();
        let longest_wait = SESSION_ID_CAPTURE_CEILING_MS + KILL_GRACE_MS + STAMP_SLACK_MS;
        self.departed.borrow_mut().retain(|other| {
            other
                .departure
                .get()
                .is_some_and(|departure| now_ms - departure.at_ms <= longest_wait)
        });
        if spawn.identified.get() || self.holds_agent_session_id(&spawn.session_id) {
            return;
        }
        spawn.departure.set(Some(Departure {
            at_ms: now_ms,
            last_stamp_at_ms: if spawn.exited.get() {
                now_ms
            } else {
                now_ms + KILL_GRACE_MS
            },
            typed_line_ran_at_ms: self.typed_line_ran_at(spawn),
            never_prompted: self.never_prompted(spawn),
        }));
        self.departed.borrow_mut().push(spawn.clone());
    }

    /// Why an id from a file could be another session's.
    fn folder_match_conflict(&self, own: &Spawn, captured_id: &str) -> Option<String> {
        let is_cleared = own
            .candidates
            .borrow()
            .get(captured_id)
            .is_some_and(|candidate| candidate.verdict == Verdict::Own);
        for other in self.registered_spawns_sharing_folder(own) {
            let other_id = self.host.agent_session_id_of(&other.session_id);
            if other_id.as_deref() == Some(captured_id) {
                return Some(format!(
                    "session {} already holds it",
                    short(&other.session_id)
                ));
            }
            if is_cleared || other.agent_name != own.agent_name || other_id.is_some() {
                continue;
            }
            if let Some(conflict) = self.sibling_conflict(own, &other) {
                return Some(conflict);
            }
        }
        None
    }

    fn registered_spawns_sharing_folder(&self, own: &Spawn) -> Vec<Rc<Spawn>> {
        let sharing: Vec<Rc<Spawn>> = self
            .spawns
            .borrow()
            .values()
            .filter(|other| other.session_id != own.session_id && other.folder == own.folder)
            .cloned()
            .collect();
        sharing
            .into_iter()
            .filter(|other| self.host.session_exists(&other.session_id))
            .collect()
    }

    /// Why `other`, a session of the same agent without an id, could own what `own` found, by when the two
    /// started.
    fn sibling_conflict(&self, own: &Spawn, other: &Spawn) -> Option<String> {
        let own_launched_at = self.typed_line_ran_at(own).unwrap_or(own.spawned_at_ms);
        let window_start = own.spawned_at_ms - FOLDER_SCAN_AMBIGUITY_MS;
        let window_end = own_launched_at + FOLDER_SCAN_AMBIGUITY_MS;
        let now_ms = self.timers.now_ms();
        let (earliest, latest) = self.possible_launch_of(other, now_ms);
        if latest >= window_start && earliest <= window_end {
            return Some(format!(
                "session {} of the same agent launched in the same folder at nearly the same time",
                short(&other.session_id),
            ));
        }
        // A scan that waits for a first message can find a session however far apart the two started.
        if other.match_within_spawn_window {
            return None;
        }
        let is_still_scanning = match other.filesystem_scan.get() {
            FolderScanOutcome::Pending => true,
            FolderScanOutcome::Dropped => {
                now_ms - other.spawned_at_ms < SESSION_ID_CAPTURE_CEILING_MS
            }
            _ => false,
        };
        is_still_scanning.then(|| {
            format!(
                "session {} of the same agent in the same folder is still waiting for its id",
                short(&other.session_id),
            )
        })
    }

    fn may_be_another_sessions(&self, own: &Spawn, file: &FolderScanCandidate) -> bool {
        let seen_before = own.candidates.borrow().get(&file.agent_session_id).copied();
        if seen_before.is_some_and(|seen| seen.verdict == Verdict::NotOwn) {
            return true;
        }
        let mut warned = seen_before.is_some_and(|seen| seen.warned);
        let verdict = if self.never_prompted(own) {
            // Nobody prompted this session, so it made no conversation, and its first prompt later does not
            // make this file its own.
            if seen_before.is_some() {
                Verdict::NotOwn
            } else {
                Verdict::Unprompted
            }
        } else {
            let (verdict, conflict) = self.judge_by_siblings(own, file, seen_before.is_some());
            if let Some(conflict) = conflict.filter(|_| !warned) {
                warned = true;
                tracing::warn!(
                    "[{}] Dropped a session ID found in the folder for {}: {conflict}. The scan asks again on \
                     each pass.",
                    own.agent_name,
                    short(&own.session_id),
                );
            }
            verdict
        };
        let candidate = Candidate { verdict, warned };
        own.candidates
            .borrow_mut()
            .insert(file.agent_session_id.clone(), candidate);
        verdict != Verdict::Own
    }

    /// That another session was never prompted settles a file only from its second pass on, because the news
    /// of a prompt can still be on its way at the first.
    fn judge_by_siblings(
        &self,
        own: &Spawn,
        file: &FolderScanCandidate,
        is_seen_before: bool,
    ) -> (Verdict, Option<String>) {
        let mut verdict = Verdict::Own;
        let mut first_conflict = None;
        for other in self.possible_owners_besides(own, file) {
            let Some(conflict) = self.sibling_conflict(own, &other) else {
                continue;
            };
            let never_prompted = self.never_prompted(&other);
            if never_prompted && is_seen_before {
                continue;
            }
            verdict = Verdict::InDoubt;
            if !never_prompted {
                first_conflict.get_or_insert(conflict);
            }
        }
        (verdict, first_conflict)
    }

    /// The sessions of the same agent in this folder without an id, removed ones too, that ran when the file
    /// was written.
    fn possible_owners_besides(&self, own: &Spawn, file: &FolderScanCandidate) -> Vec<Rc<Spawn>> {
        let mut owners = self.registered_spawns_sharing_folder(own);
        owners.retain(|other| !self.holds_agent_session_id(&other.session_id));
        let departed = self.departed.borrow();
        owners.extend(
            departed
                .iter()
                .filter(|other| other.folder == own.folder)
                .cloned(),
        );
        owners.retain(|other| {
            let last_stamp_at_ms = other
                .departure
                .get()
                .map_or(f64::INFINITY, |departure| departure.last_stamp_at_ms);
            other.agent_name == own.agent_name
                && file.started_at_ms >= other.spawned_at_ms - STAMP_SLACK_MS
                && file.started_at_ms <= last_stamp_at_ms
        });
        owners
    }

    fn never_prompted(&self, spawn: &Spawn) -> bool {
        match spawn.departure.get() {
            Some(departure) => departure.never_prompted,
            None => {
                spawn.starts_at_first_prompt && !self.host.may_have_been_prompted(&spawn.session_id)
            }
        }
    }

    /// The scan left a file to another session, and nobody has claimed it since.
    fn waits_on_another_session(&self, spawn: &Spawn) -> bool {
        let claimed = self.host.claimed_session_ids_besides(&spawn.session_id);
        spawn
            .candidates
            .borrow()
            .iter()
            .any(|(id, candidate)| candidate.verdict == Verdict::InDoubt && !claimed.contains(id))
    }

    /// The earliest and the latest moment a session's agent can have started.
    fn possible_launch_of(&self, spawn: &Spawn, now_ms: f64) -> (f64, f64) {
        if let Some(ran_at) = self.typed_line_ran_at(spawn) {
            return (ran_at, ran_at);
        }
        let spawned_at = spawn.spawned_at_ms;
        let until = spawn
            .departure
            .get()
            .map_or(now_ms, |departure| departure.at_ms);
        // For as long as the shell may still run the line, its agent may already be there without a sign.
        let may_have_run = until - spawned_at < UNRUN_LINE_CEILING_MS;
        (
            spawned_at,
            if may_have_run {
                until.max(spawned_at)
            } else {
                spawned_at
            },
        )
    }
}

#[cfg(test)]
mod tests;
