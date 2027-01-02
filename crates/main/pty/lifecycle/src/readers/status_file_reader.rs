//! Reads the two files an agent's hooks write for a session: `status.json`, which each write replaces, and
//! `events.jsonl`, which only grows.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use kangentic_activity_tracking::TraceRecorder;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_diagnostics::lag::event_loop_lag::time_sync_work;
use kangentic_shared_domain::js;
use kangentic_shared_types::{SessionEvent, SessionUsage};

use super::file_watcher::{FileWatcher, FileWatcherOptions};
use super::wsl_hook_inbox::{WslHookInbox, WslHookInboxOptions, WslHooks};
use super::{ReadFrom, at_stage, lines_of, logged, parent_folder, short};
use crate::main_thread::{MainThread, SessionFiles};

const STATUS_DEBOUNCE: Duration = Duration::from_millis(100);
const EVENTS_DEBOUNCE: Duration = Duration::from_millis(50);

/// How an agent's status and events are read (`runtime.statusFile` of its adapter).
pub trait StatusFileHook {
    /// The usage in a status write. `None` when it has none, or was read half written.
    ///
    /// # Errors
    /// When the adapter fails on it, which is reported.
    fn parse_status(&self, raw: &str) -> Result<Option<SessionUsage>, Caught>;

    /// The event in a line. `None` when it is not one.
    ///
    /// # Errors
    /// When the adapter fails on it, which is reported and drops the lines read with it.
    fn parse_event(&self, line: &str) -> Result<Option<SessionEvent>, Caught>;

    /// What a status write says that no hook does, against the write before it. `None` when the write cannot
    /// be read, and then it is not what the next one is compared with. An agent without such events answers
    /// `None` always.
    ///
    /// # Errors
    /// When the adapter fails on it, which is reported.
    fn parse_status_events(
        &self,
        _raw: &str,
        _previous_raw: Option<&str>,
        _now_ms: f64,
    ) -> Result<Option<Vec<SessionEvent>>, Caught> {
        Ok(None)
    }
}

/// Takes what was read. A call may call the reader again.
///
/// The reader holds this for as long as it lives, so an owner gives it an object that points back weakly.
pub trait StatusFileHost {
    fn on_usage_parsed(&self, session_id: &str, usage: SessionUsage);

    /// The lines as they are in the file, and the events in them. Events of a status write have no lines.
    fn on_events_parsed(&self, session_id: &str, raw_lines: &[String], events: Vec<SessionEvent>);

    /// The first usage of this attachment, right after [`Self::on_usage_parsed`].
    fn on_first_status(&self, session_id: &str);
}

/// A session at its start.
pub struct StatusFileAttach<'a> {
    pub session_id: &'a str,
    pub status_output_path: Option<&'a str>,
    pub events_output_path: Option<&'a str>,
    /// [`ReadFrom::End`] for an agent taken back from a host, whose earlier events the app handled before it was
    /// closed.
    pub events_from: ReadFrom,
    /// The last status write that another app compared with the one before it.
    pub last_status: Option<String>,
    /// Without one the lines are passed on, and no status is read.
    pub hook: Option<Rc<dyn StatusFileHook>>,
    /// The session's folder, for a CLI in a WSL distro: its hooks publish files there and do not write to the
    /// events file.
    pub wsl_hook_session_directory: Option<&'a str>,
}

/// How far the files of a session were read, for the app that goes on with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusFilePosition {
    /// The end of a whole line.
    pub events_read: u64,
    pub last_status: Option<String>,
    /// See [`StatusFileReader::has_received_status`].
    pub has_received_status: bool,
}

/// Empties both files before the agent starts, and creates one that is not there. A failure is left alone.
///
/// An emptied file is there to be watched. One that was removed would have its folder watched instead.
pub async fn reset_status_files(
    main: &MainThread,
    status_output_path: Option<&str>,
    events_output_path: Option<&str>,
) {
    let paths = [status_output_path, events_output_path]
        .into_iter()
        .flatten();
    let paths: Vec<String> = paths
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect();
    main.with_files(move |files| {
        for path in paths {
            // The folder may not be there yet. The agent makes the file later.
            let _ = files.write(&path, b"");
        }
    })
    .await;
}

/// One attachment. A session attached again gets another, and `Rc::ptr_eq` tells them apart.
struct Attached {
    session_id: String,
    status_output_path: Option<String>,
    events_output_path: Option<String>,
    hook: Option<Rc<dyn StatusFileHook>>,
    status_watcher: RefCell<Option<FileWatcher>>,
    events_watcher: RefCell<Option<FileWatcher>>,
    wsl_inbox: RefCell<Option<Rc<WslHookInbox>>>,
    /// How far the events file was read.
    events_offset: Cell<u64>,
    first_status_delivered: Cell<bool>,
    /// The last status read that was started. An earlier one that lands later is dropped.
    status_read_sequence: Cell<u64>,
    /// The last status write that could be read.
    last_status_raw: RefCell<Option<String>>,
    status_events_failure_logged: Cell<bool>,
    /// Reads of the events file asked for. They run one after another.
    events_reads_waiting: Cell<usize>,
    events_reading: Cell<bool>,
    /// Goes up at an exit's own read, and drops the read that was under way.
    events_generation: Cell<u64>,
}

impl Attached {
    /// Ends the watches. They are taken out first, since a drop can run any code.
    fn close_watchers(&self) {
        let watchers = (self.status_watcher.take(), self.events_watcher.take());
        drop(watchers);
        let inbox = self.wsl_inbox.take();
        if let Some(inbox) = inbox {
            inbox.close();
        }
    }
}

/// Reads the status and events files of every session.
pub struct StatusFileReader {
    this: Weak<Self>,
    main: MainThread,
    host: Rc<dyn StatusFileHost>,
    traces: Rc<TraceRecorder>,
    reporter: Arc<ChokepointReporter>,
    wsl_hooks: WslHooks,
    sessions: RefCell<HashMap<String, Rc<Attached>>>,
}

fn not_empty(path: Option<&str>) -> Option<String> {
    path.filter(|path| !path.is_empty()).map(str::to_owned)
}

impl StatusFileReader {
    /// `reporter` is the session manager's own.
    #[must_use]
    pub fn new(
        main: MainThread,
        host: Rc<dyn StatusFileHost>,
        traces: Rc<TraceRecorder>,
        reporter: Arc<ChokepointReporter>,
        wsl_hooks: WslHooks,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            main,
            host,
            traces,
            reporter,
            wsl_hooks,
            sessions: RefCell::default(),
        })
    }

    fn find(&self, session_id: &str) -> Option<Rc<Attached>> {
        self.sessions.borrow().get(session_id).cloned()
    }

    fn is_current(&self, attached: &Rc<Attached>) -> bool {
        self.find(&attached.session_id)
            .is_some_and(|current| Rc::ptr_eq(&current, attached))
    }

    /// Starts to read the session's files. Nothing happens when it is attached, or has neither file.
    pub fn attach(&self, options: StatusFileAttach<'_>) {
        let status_output_path = not_empty(options.status_output_path);
        let events_output_path = not_empty(options.events_output_path);
        if self.is_attached(options.session_id)
            || (status_output_path.is_none() && events_output_path.is_none())
        {
            return;
        }
        let events_offset = match options.events_from {
            ReadFrom::Beginning => 0,
            ReadFrom::At(position) => position,
            ReadFrom::End => events_output_path
                .as_deref()
                // No file yet, so its start is its end.
                .and_then(|path| self.main.files.stat(path).ok())
                .map_or(0, |stat| stat.size),
        };
        let attached = Rc::new(Attached {
            session_id: options.session_id.to_owned(),
            status_output_path,
            events_output_path,
            hook: options.hook,
            status_watcher: RefCell::default(),
            events_watcher: RefCell::default(),
            wsl_inbox: RefCell::default(),
            events_offset: Cell::new(events_offset),
            first_status_delivered: Cell::new(false),
            status_read_sequence: Cell::new(0),
            last_status_raw: RefCell::new(options.last_status),
            status_events_failure_logged: Cell::new(false),
            events_reads_waiting: Cell::new(0),
            events_reading: Cell::new(false),
            events_generation: Cell::new(0),
        });
        self.sessions
            .borrow_mut()
            .insert(options.session_id.to_owned(), attached.clone());

        if let Some(path) = &attached.status_output_path
            && attached.hook.is_some()
        {
            let watcher = self.watch(path, STATUS_DEBOUNCE, &attached, Self::on_status_change);
            *attached.status_watcher.borrow_mut() =
                Some(FileWatcher::new(self.main.clone(), watcher));
            self.on_status_change(options.session_id);
        }
        if let Some(path) = &attached.events_output_path {
            let mut watcher = self.watch(path, EVENTS_DEBOUNCE, &attached, Self::on_events_change);
            let (this, weak) = (self.this.clone(), Rc::downgrade(&attached));
            watcher.is_stale = Some(Box::new(move || {
                let (this, attached) = (this.upgrade(), weak.upgrade());
                Box::pin(async move {
                    let (Some(this), Some(attached)) = (this, attached) else {
                        return false;
                    };
                    this.has_new_events(&attached).await
                })
            }));
            *attached.events_watcher.borrow_mut() =
                Some(FileWatcher::new(self.main.clone(), watcher));

            if let Some(session_directory) = not_empty(options.wsl_hook_session_directory) {
                let inbox = self.wsl_inbox(session_directory, path, options.session_id);
                *attached.wsl_inbox.borrow_mut() = Some(inbox.clone());
                inbox.start();
            }
            if matches!(options.events_from, ReadFrom::At(_)) {
                // No change of the file may tell of what was written meanwhile.
                self.on_events_change(options.session_id);
            }
        }
    }

    fn wsl_inbox(
        &self,
        session_directory: String,
        events_path: &str,
        session_id: &str,
    ) -> Rc<WslHookInbox> {
        let (this, session_id) = (self.this.clone(), session_id.to_owned());
        let options = WslHookInboxOptions {
            session_directory,
            events_output_path: events_path.to_owned(),
            on_appended: Box::new(move || {
                if let Some(this) = this.upgrade() {
                    this.on_events_change(&session_id);
                }
            }),
        };
        let hooks = self.wsl_hooks.clone();
        WslHookInbox::new(self.main.clone(), hooks, self.reporter.clone(), options)
    }

    fn watch(
        &self,
        path: &str,
        debounce: Duration,
        attached: &Attached,
        on_change: fn(&Self, &str),
    ) -> FileWatcherOptions {
        let (this, session_id) = (self.this.clone(), attached.session_id.clone());
        let mut options = FileWatcherOptions::new(path, move || {
            if let Some(this) = this.upgrade() {
                on_change(&this, &session_id);
            }
        });
        options.debounce = debounce;
        options
    }

    async fn has_new_events(&self, attached: &Attached) -> bool {
        let Some(path) = attached.events_output_path.clone() else {
            return false;
        };
        match self.main.with_files(move |files| files.stat(&path)).await {
            Ok(stat) => stat.size > attached.events_offset.get(),
            Err(_) => {
                self.repair_missing_events_folder(&attached.session_id);
                false
            }
        }
    }

    /// Stops reading, and deletes both files.
    pub fn detach(&self, session_id: &str) {
        let Some(attached) = self.take(session_id) else {
            return;
        };
        let paths = [&attached.status_output_path, &attached.events_output_path];
        for path in paths.into_iter().flatten() {
            // It may never have been written.
            let _ = self.main.files.remove_file(path);
        }
    }

    /// Stops reading, and leaves the files for a resume.
    pub fn detach_without_cleanup(&self, session_id: &str) {
        self.take(session_id);
    }

    fn take(&self, session_id: &str) -> Option<Rc<Attached>> {
        let attached = self.sessions.borrow_mut().remove(session_id)?;
        attached.close_watchers();
        Some(attached)
    }

    /// Stops every read, and leaves the files.
    pub fn dispose_all(&self) {
        let sessions = std::mem::take(&mut *self.sessions.borrow_mut());
        for attached in sessions.values() {
            attached.close_watchers();
        }
    }

    pub fn is_attached(&self, session_id: &str) -> bool {
        self.sessions.borrow().contains_key(session_id)
    }

    /// Whether this attachment has read a usage from the status file.
    pub fn has_received_status(&self, session_id: &str) -> bool {
        self.find(session_id)
            .is_some_and(|attached| attached.first_status_delivered.get())
    }

    /// Reads what is there now, and says where another app goes on. `None` for a session without such files. A line
    /// that is only half written is left for that app.
    #[must_use]
    pub fn hand_over(&self, session_id: &str) -> Option<StatusFilePosition> {
        let attached = self.find(session_id)?;
        self.read_rest(&attached, true);
        Some(StatusFilePosition {
            events_read: attached.events_offset.get(),
            last_status: attached.last_status_raw.borrow().clone(),
            has_received_status: attached.first_status_delivered.get(),
        })
    }

    /// The status file of a session that is read.
    #[must_use]
    pub fn status_output_path(&self, session_id: &str) -> Option<String> {
        self.find(session_id)?.status_output_path.clone()
    }

    /// Reads the rest of the events now, at the session's exit, before anybody asks what it did last. It
    /// takes the place of a read under way.
    pub fn flush_pending_events(&self, session_id: &str) {
        if let Some(attached) = self.find(session_id) {
            self.read_rest(&attached, false);
        }
    }

    fn read_rest(&self, attached: &Attached, whole_lines: bool) {
        let Some(path) = &attached.events_output_path else {
            return;
        };
        let inbox = attached.wsl_inbox.borrow().clone();
        if let Some(inbox) = inbox {
            inbox.drain_now();
        }
        attached
            .events_generation
            .set(attached.events_generation.get() + 1);
        let Ok(stat) = self.main.files.stat(path) else {
            return;
        };
        let offset = attached.events_offset.get();
        let from = if stat.size < offset { 0 } else { offset };
        if stat.size <= from {
            return;
        }
        let Ok(mut contents) = self.main.files.read_at(path, from, stat.size - from) else {
            return;
        };
        let mut read_to = stat.size;
        if whole_lines {
            let end = contents.iter().rposition(|byte| *byte == b'\n');
            contents.truncate(end.map_or(0, |end| end + 1));
            read_to = from + contents.len() as u64;
        }
        attached.events_offset.set(read_to);
        if let Err(error) = self.dispatch_events(attached, &contents) {
            self.reporter.report(&error, at_stage("events_flush"));
            tracing::error!(
                "[status-file-reader] Events for {} failed to dispatch at exit {}",
                short(&attached.session_id),
                logged(&error)
            );
        }
    }

    fn on_status_change(&self, session_id: &str) {
        let Some(attached) = self.find(session_id) else {
            return;
        };
        let (Some(path), Some(hook)) = (attached.status_output_path.clone(), attached.hook.clone())
        else {
            return;
        };
        let sequence = attached.status_read_sequence.get() + 1;
        attached.status_read_sequence.set(sequence);
        let read = self.main.with_files(move |files| files.read(&path));
        let this = self.this.clone();
        self.main.spawn(async move {
            let contents = read.await;
            let Some(this) = this.upgrade() else { return };
            // The file is gone or cannot be read, and the next write tells again.
            let Ok(contents) = contents else { return };
            if !this.is_current(&attached) || sequence != attached.status_read_sequence.get() {
                return;
            }
            let raw = String::from_utf8_lossy(&contents);
            time_sync_work("status-file:status", || {
                this.dispatch_status_usage(&attached, &*hook, &raw);
                this.dispatch_status_events(&attached, &*hook, &raw);
            });
        });
    }

    fn dispatch_status_usage(&self, attached: &Attached, hook: &dyn StatusFileHook, raw: &str) {
        let session_id = &attached.session_id;
        match hook.parse_status(raw) {
            Ok(Some(usage)) => {
                self.traces.status(session_id, &usage);
                self.host.on_usage_parsed(session_id, usage);
                if !attached.first_status_delivered.replace(true) {
                    self.host.on_first_status(session_id);
                }
            }
            Ok(None) => {}
            Err(error) => {
                self.reporter
                    .report(&error, at_stage("status_usage_dispatch"));
            }
        }
    }

    fn dispatch_status_events(&self, attached: &Attached, hook: &dyn StatusFileHook, raw: &str) {
        let session_id = &attached.session_id;
        if js::trim(raw).is_empty() {
            return;
        }
        let previous = attached.last_status_raw.borrow().clone();
        let events = match hook.parse_status_events(
            raw,
            previous.as_deref(),
            self.main.timers.now_ms(),
        ) {
            Ok(Some(events)) => events,
            Ok(None) => return,
            Err(error) => {
                self.reporter.report(&error, at_stage("status_parse"));
                if !attached.status_events_failure_logged.replace(true) {
                    tracing::error!(
                        "[status-file-reader] Status events for {session_id} could not be read {}",
                        logged(&error)
                    );
                }
                return;
            }
        };
        *attached.last_status_raw.borrow_mut() = Some(raw.to_owned());
        if !events.is_empty() {
            self.host.on_events_parsed(session_id, &[], events);
        }
    }

    /// Makes the session's folder again when it is gone, so that the agent's hooks can write.
    fn repair_missing_events_folder(&self, session_id: &str) -> bool {
        let Some(attached) = self.find(session_id) else {
            return false;
        };
        let Some(path) = &attached.events_output_path else {
            return false;
        };
        let folder = parent_folder(path);
        if self.main.files.exists(folder) {
            return false;
        }
        match self.main.files.create_directories(folder) {
            Ok(()) => {
                attached.events_offset.set(0);
                tracing::warn!(
                    "[status-file] recreated vanished session dir for session={} - activity feed self-healing",
                    short(session_id)
                );
                true
            }
            Err(error) => {
                tracing::warn!(
                    "[status-file] failed to recreate session dir for session={}: {error}",
                    short(session_id)
                );
                false
            }
        }
    }

    fn on_events_change(&self, session_id: &str) {
        let Some(attached) = self.find(session_id) else {
            return;
        };
        if attached.events_output_path.is_none() {
            return;
        }
        attached
            .events_reads_waiting
            .set(attached.events_reads_waiting.get() + 1);
        if attached.events_reading.replace(true) {
            return;
        }
        let this = self.this.clone();
        self.main.spawn(async move {
            while let waiting @ 1.. = attached.events_reads_waiting.get() {
                attached.events_reads_waiting.set(waiting - 1);
                let Some(this) = this.upgrade() else { return };
                this.read_new_events(&attached).await;
            }
            attached.events_reading.set(false);
        });
    }

    async fn read_new_events(&self, attached: &Rc<Attached>) {
        let session_id = &attached.session_id;
        let generation = attached.events_generation.get();
        let is_wanted =
            || self.is_current(attached) && generation == attached.events_generation.get();
        let Some(path) = attached.events_output_path.clone().filter(|_| is_wanted()) else {
            return;
        };
        let to_stat = path.clone();
        // A read that fails is made again by the next poll.
        let Ok(stat) = self
            .main
            .with_files(move |files| files.stat(&to_stat))
            .await
        else {
            return;
        };
        if !is_wanted() {
            return;
        }
        let mut from = attached.events_offset.get();
        if stat.size < from {
            tracing::warn!(
                "[status-file] {path} shrank from {from} to {} bytes for session={} - resetting cursor",
                stat.size,
                short(session_id)
            );
            from = 0;
            attached.events_offset.set(0);
        }
        if stat.size <= from {
            return;
        }
        let length = stat.size - from;
        let read = move |files: &dyn SessionFiles| files.read_at(&path, from, length);
        let Ok(contents) = self.main.with_files(read).await else {
            return;
        };
        if !is_wanted() {
            return;
        }
        attached.events_offset.set(stat.size);
        let dispatched = time_sync_work("status-file:events", || {
            self.dispatch_events(attached, &contents)
        });
        if let Err(error) = dispatched {
            self.reporter.report(&error, at_stage("events_dispatch"));
            tracing::error!(
                "[status-file-reader] Events for {} failed to dispatch {}",
                short(session_id),
                logged(&error)
            );
        }
    }

    fn dispatch_events(&self, attached: &Attached, contents: &[u8]) -> Result<(), Caught> {
        let raw_lines = lines_of(&String::from_utf8_lossy(contents));
        if raw_lines.is_empty() {
            return Ok(());
        }
        let mut events = Vec::new();
        if let Some(hook) = &attached.hook {
            for line in &raw_lines {
                events.extend(hook.parse_event(line)?);
            }
        }
        self.host
            .on_events_parsed(&attached.session_id, &raw_lines, events);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
