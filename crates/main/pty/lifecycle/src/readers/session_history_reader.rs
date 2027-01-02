//! Reads the history file an agent keeps of its own conversation, for the model, the tokens and the activity
//! its hooks do not give.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::files::is_not_found;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointReporter, is_defect_or_environment_failure,
};
use kangentic_diagnostics::lag::event_loop_lag::time_sync_work;
use kangentic_shared_types::{Activity, SessionEvent, SessionUsagePatch, StoredCliTarget};
use serde::Deserialize;

use super::file_watcher::{FileWatcher, FileWatcherOptions};
use super::{ReadFrom, at_stage, logged, short};
use crate::main_thread::{MainThread, SessionFiles};

/// Between two looks for a file that is not there yet.
const WAIT_FOR_FILE_RETRY: Duration = Duration::from_millis(1_000);

/// How much is read at once to find where the last whole line ended.
const LINE_LOOK_BACK: u64 = 64 * 1024;

/// How much of the file a text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryRead {
    /// All of it.
    Full,
    /// What was added since the last read.
    Append,
}

/// Whose history file to look for.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryLookup {
    pub agent_session_id: String,
    pub cwd: String,
    /// Where the CLI runs when it is not this computer.
    pub cli_target: Option<StoredCliTarget>,
}

/// What a text told (`SessionHistoryParseResult`). The original's type says that the usage is whole, and its
/// parsers cast one that is not: what a history file does not say must not replace what a status line said.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct HistoryReading {
    pub usage: Option<SessionUsagePatch>,
    pub events: Vec<SessionEvent>,
    pub activity: Option<Activity>,
}

/// Reads one file's text. It may remember what it read before.
pub type HistoryParser = Box<dyn FnMut(&str, HistoryRead) -> Result<HistoryReading, Caught>>;

/// How an agent's history file is found and read (`runtime.sessionHistory` of its adapter).
pub trait SessionHistoryHook {
    /// Looks for the file, for as long as the adapter sees fit. `None` when there is none. A path it gives is
    /// one of a file that is there.
    fn locate(
        &self,
        lookup: HistoryLookup,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>>;

    /// A parser for one file: `createParse`, or `parse` of an adapter that needs no memory.
    fn parser(&self, reports_background_commands: bool) -> HistoryParser;

    /// The agent writes the whole file again each time, and does not only add to it.
    fn is_full_rewrite(&self) -> bool;
}

/// Takes what was read. A call may call the reader again.
///
/// The reader holds this for as long as it lives, so an owner gives it an object that points back weakly.
pub trait SessionHistoryHost {
    fn on_usage_update(&self, session_id: &str, usage: SessionUsagePatch);
    fn on_events(&self, session_id: &str, events: Vec<SessionEvent>);
    fn on_activity(&self, session_id: &str, activity: Activity);

    /// The first text of this attachment was read, whatever was in it.
    fn on_first_telemetry(&self, session_id: &str);
}

/// Passes on what a parser found.
pub fn dispatch_session_history_result(
    session_id: &str,
    result: HistoryReading,
    host: &dyn SessionHistoryHost,
) {
    if let Some(usage) = result.usage {
        host.on_usage_update(session_id, usage);
    }
    if !result.events.is_empty() {
        host.on_events(session_id, result.events);
    }
    if let Some(activity) = result.activity {
        host.on_activity(session_id, activity);
    }
}

/// A session whose history is to be read.
pub struct SessionHistoryAttach {
    pub session_id: String,
    pub agent_session_id: String,
    pub cwd: String,
    pub hook: Rc<dyn SessionHistoryHook>,
    /// For the log.
    pub agent_name: Option<String>,
    pub cli_target: Option<StoredCliTarget>,
    pub reports_background_commands: bool,
    /// [`ReadFrom::End`] for a resumed conversation. A file that the agent writes whole each time is always read whole.
    pub start: ReadFrom,
    /// While this answers yes, a file that is not found is looked for again.
    pub wait_for_file: Option<Box<dyn Fn() -> bool>>,
}

/// One attachment. A session attached again gets another, and `Rc::ptr_eq` tells them apart.
struct Attached {
    session_id: String,
    file_path: String,
    watcher: RefCell<Option<FileWatcher>>,
    /// How far the file was read.
    cursor: Cell<u64>,
    handoff_done: Cell<bool>,
    parser: RefCell<HistoryParser>,
    is_full_rewrite: bool,
    /// Something in it was old news at the start.
    skips_old_part: bool,
    /// The file's end could not be told at the start, so the first read finds it and passes nothing on.
    defer_eof_init: Cell<bool>,
    /// Reads asked for. They run one after another.
    reads_waiting: Cell<usize>,
    reading: Cell<bool>,
    /// The first read has begun.
    was_read: Cell<bool>,
}

impl Attached {
    fn close(&self) {
        // Taken out first, since a drop can run any code.
        let watcher = self.watcher.take();
        drop(watcher);
    }
}

/// Reads the history file of every session that has one.
pub struct SessionHistoryReader {
    this: Weak<Self>,
    main: MainThread,
    host: Rc<dyn SessionHistoryHost>,
    reporter: Arc<ChokepointReporter>,
    sessions: RefCell<HashMap<String, Rc<Attached>>>,
    /// The sessions whose file is looked for, and which look it is.
    pending: RefCell<HashMap<String, u64>>,
    attaches_so_far: Cell<u64>,
}

impl SessionHistoryReader {
    /// `reporter` is the session manager's own.
    #[must_use]
    pub fn new(
        main: MainThread,
        host: Rc<dyn SessionHistoryHost>,
        reporter: Arc<ChokepointReporter>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            main,
            host,
            reporter,
            sessions: RefCell::default(),
            pending: RefCell::default(),
            attaches_so_far: Cell::new(0),
        })
    }

    /// Looks for the session's file and starts to read it. Nothing happens when that is under way already.
    pub fn attach(&self, options: SessionHistoryAttach) {
        let session_id = options.session_id.clone();
        if self.is_attached(&session_id) || self.pending.borrow().contains_key(&session_id) {
            return;
        }
        let number = self.attaches_so_far.get() + 1;
        self.attaches_so_far.set(number);
        self.pending.borrow_mut().insert(session_id.clone(), number);
        let located = Self::locate(&options);
        let this = self.this.clone();
        self.main.spawn(async move {
            let Some(this) = this.upgrade() else { return };
            this.find_and_read(options, number, located).await;
            if this.is_pending(&session_id, number) {
                this.pending.borrow_mut().remove(&session_id);
            }
        });
    }

    fn locate(
        options: &SessionHistoryAttach,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        options.hook.locate(HistoryLookup {
            agent_session_id: options.agent_session_id.clone(),
            cwd: options.cwd.clone(),
            cli_target: options.cli_target.clone(),
        })
    }

    fn is_pending(&self, session_id: &str, number: u64) -> bool {
        self.pending.borrow().get(session_id) == Some(&number)
    }

    async fn find_and_read(
        &self,
        options: SessionHistoryAttach,
        number: u64,
        mut located: LocalBoxFuture<'static, Result<Option<String>, Caught>>,
    ) {
        let session_id = options.session_id.as_str();
        let found = loop {
            let found = match located.await {
                Ok(found) => found.filter(|path| !path.is_empty()),
                Err(error) => {
                    if is_defect_or_environment_failure(&error) {
                        self.reporter.report(&error, at_stage("history_locate"));
                    }
                    tracing::warn!(
                        "[session-history] locate threw for session={}: {}",
                        short(session_id),
                        logged(&error)
                    );
                    return;
                }
            };
            if !self.is_pending(session_id, number) {
                return;
            }
            let waits = options.wait_for_file.as_ref().is_some_and(|waits| waits());
            if found.is_some() || !waits {
                break found;
            }
            self.main.sleep(WAIT_FOR_FILE_RETRY).await;
            if !self.is_pending(session_id, number) {
                return;
            }
            located = Self::locate(&options);
        };
        let Some(file_path) = found else {
            tracing::info!(
                "[session-history] no history file found for session={} agent={} - falling back to PTY activity tracker",
                short(session_id),
                options.agent_name.as_deref().unwrap_or("unknown")
            );
            return;
        };

        let is_full_rewrite = options.hook.is_full_rewrite();
        let start = if is_full_rewrite {
            ReadFrom::Beginning
        } else {
            options.start
        };
        let mut cursor = match start {
            ReadFrom::At(position) => position,
            ReadFrom::Beginning | ReadFrom::End => 0,
        };
        let mut defer_eof_init = false;
        if start == ReadFrom::End {
            let path = file_path.clone();
            match self.main.with_files(move |files| files.stat(&path)).await {
                Ok(stat) => cursor = stat.size,
                Err(error) => {
                    tracing::warn!(
                        "[session-history] stat failed for startAtEnd resume of session={} - deferring EOF cursor to first change: {error}",
                        short(session_id)
                    );
                    defer_eof_init = true;
                }
            }
        }
        let parser = options.hook.parser(options.reports_background_commands);
        if !self.is_pending(session_id, number) {
            return;
        }
        self.start_reading(Attached {
            session_id: session_id.to_owned(),
            file_path,
            watcher: RefCell::default(),
            cursor: Cell::new(cursor),
            handoff_done: Cell::new(false),
            parser: RefCell::new(parser),
            is_full_rewrite,
            skips_old_part: start != ReadFrom::Beginning,
            defer_eof_init: Cell::new(defer_eof_init),
            reads_waiting: Cell::new(0),
            was_read: Cell::default(),
            reading: Cell::new(false),
        });
    }

    fn start_reading(&self, attached: Attached) {
        let attached = Rc::new(attached);
        let (this, weak) = (self.this.clone(), Rc::downgrade(&attached));
        let options = FileWatcherOptions::new(attached.file_path.as_str(), move || {
            if let (Some(this), Some(attached)) = (this.upgrade(), weak.upgrade()) {
                this.schedule_read(attached);
            }
        });
        *attached.watcher.borrow_mut() = Some(FileWatcher::new(self.main.clone(), options));
        self.sessions
            .borrow_mut()
            .insert(attached.session_id.clone(), attached.clone());
        self.schedule_read(attached);
    }

    /// How far the session's file was read, for the app that goes on with it: the end of a whole line, because the
    /// parser can have kept the start of one. `None` while there is no file, or when it cannot be read.
    #[must_use]
    pub fn hand_over(&self, session_id: &str) -> Option<u64> {
        let attached = self.sessions.borrow().get(session_id).cloned()?;
        let mut end = attached.cursor.get();
        while end > 0 {
            let start = end.saturating_sub(LINE_LOOK_BACK);
            let contents = self
                .main
                .files
                .read_at(&attached.file_path, start, end - start)
                .ok()?;
            if let Some(newline) = contents.iter().rposition(|byte| *byte == b'\n') {
                return Some(start + newline as u64 + 1);
            }
            end = start;
        }
        Some(0)
    }

    /// Stops the reads, or the search for the file.
    pub fn detach(&self, session_id: &str) {
        self.pending.borrow_mut().remove(session_id);
        let attached = self.sessions.borrow_mut().remove(session_id);
        if let Some(attached) = attached {
            attached.close();
        }
    }

    pub fn dispose_all(&self) {
        let sessions = std::mem::take(&mut *self.sessions.borrow_mut());
        for attached in sessions.values() {
            attached.close();
        }
        self.pending.borrow_mut().clear();
    }

    /// Whether its file was found and is read.
    pub fn is_attached(&self, session_id: &str) -> bool {
        self.sessions.borrow().contains_key(session_id)
    }

    fn is_current(&self, attached: &Rc<Attached>) -> bool {
        let sessions = self.sessions.borrow();
        sessions
            .get(&attached.session_id)
            .is_some_and(|current| Rc::ptr_eq(current, attached))
    }

    fn schedule_read(&self, attached: Rc<Attached>) {
        attached.reads_waiting.set(attached.reads_waiting.get() + 1);
        if attached.reading.replace(true) {
            return;
        }
        let this = self.this.clone();
        self.main.spawn(async move {
            while let waiting @ 1.. = attached.reads_waiting.get() {
                attached.reads_waiting.set(waiting - 1);
                let Some(this) = this.upgrade() else { return };
                let label = if attached.was_read.replace(true) {
                    "history:change"
                } else {
                    "history:initial"
                };
                this.process_change(&attached, label).await;
            }
            attached.reading.set(false);
        });
    }

    /// The parse and what it passes on are timed under `label`.
    async fn process_change(&self, attached: &Rc<Attached>, label: &str) {
        let session_id = &attached.session_id;
        match self.read_change(attached).await {
            Ok(Some((contents, read))) if self.is_current(attached) && !contents.is_empty() => {
                let is_read = time_sync_work(label, || {
                    self.dispatch(attached, &String::from_utf8_lossy(&contents), read)
                });
                if is_read && !attached.handoff_done.replace(true) {
                    self.host.on_first_telemetry(session_id);
                }
            }
            Ok(_) => {}
            Err(error) if is_not_found(&error) => {
                if !self.is_current(attached) {
                    return;
                }
                tracing::warn!(
                    "[session-history] {} disappeared for session={}, closing watcher",
                    attached.file_path,
                    short(session_id)
                );
                self.detach(session_id);
            }
            Err(error) => {
                tracing::warn!(
                    "[session-history] processChange failed for session={}: {error}",
                    short(session_id)
                );
            }
        }
    }

    /// What is new in the file, or `None` when nothing is.
    async fn read_change(
        &self,
        attached: &Rc<Attached>,
    ) -> std::io::Result<Option<(Vec<u8>, HistoryRead)>> {
        let path = attached.file_path.clone();
        if attached.is_full_rewrite {
            let contents = self.main.with_files(move |files| files.read(&path)).await?;
            return Ok(Some((contents, HistoryRead::Full)));
        }
        let to_stat = path.clone();
        let size = self
            .main
            .with_files(move |files| files.stat(&to_stat))
            .await?
            .size;
        if !self.is_current(attached) {
            return Ok(None);
        }
        if attached.defer_eof_init.replace(false) {
            attached.cursor.set(size);
            return Ok(None);
        }
        let cursor = attached.cursor.get();
        if size < cursor {
            let reset_to = if attached.skips_old_part { size } else { 0 };
            tracing::warn!(
                "[session-history] {path} shrank from {cursor} to {size} bytes for session={} - resetting cursor to {reset_to}",
                short(&attached.session_id)
            );
            attached.cursor.set(reset_to);
        }
        let from = attached.cursor.get();
        if size <= from {
            return Ok(None);
        }
        let read = move |files: &dyn SessionFiles| files.read_at(&path, from, size - from);
        let contents = self.main.with_files(read).await?;
        attached.cursor.set(size);
        Ok(Some((contents, HistoryRead::Append)))
    }

    /// Whether the parser could read it.
    fn dispatch(&self, attached: &Attached, text: &str, read: HistoryRead) -> bool {
        let session_id = &attached.session_id;
        let parsed = (attached.parser.borrow_mut())(text, read);
        match parsed {
            Ok(result) => {
                dispatch_session_history_result(session_id, result, &*self.host);
                true
            }
            Err(error) => {
                self.reporter.report(&error, at_stage("history_parse"));
                tracing::warn!(
                    "[session-history] processChange failed for session={}: {}",
                    short(session_id),
                    logged(&error)
                );
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;
