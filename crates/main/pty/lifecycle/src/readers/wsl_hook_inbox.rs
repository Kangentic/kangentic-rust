//! Takes in what the hooks of a CLI in a WSL distro publish, and answers what they ask.
//!
//! A hook there cannot run a program of this computer, so its script writes a file for each call and changes
//! the `signal` file after it. An event becomes lines of the session's events file, as the event bridge
//! writes them. A request gets a response file, which the script waits for.
//!
//! An event's file is removed only after its lines are in the events file, so nothing is lost when that file
//! cannot be written.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::wsl_hook_transport::{
    WSL_MCP_REQUEST_HEAD, WslHookPaths, WslHookRecord, WslHookReplyKind, parse_wsl_hook_record,
    wsl_hook_paths, wsl_hook_record_time,
};
use kangentic_agent_common::files::is_not_found;
use kangentic_agent_launch::plan_approval::plan_approval_decision_path;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_domain::js;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::file_watcher::{FileWatcher, FileWatcherOptions};
use super::wsl_mcp_relay::McpRelay;
use super::{at_stage, io_failure};
use crate::main_thread::{MainThread, SessionFiles, iso_text};

/// A watch can miss a change in a folder a distro writes to, and an agent waits for its answer.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// One call of a hook that reports an event.
#[derive(Debug, Clone, PartialEq)]
pub struct HookEvent<'a> {
    pub event_type: &'a str,
    /// What to take out of the input, as the hook's command names it.
    pub directives: Vec<&'a str>,
    /// What the CLI gave the hook.
    pub input: &'a str,
    pub now_ms: f64,
}

/// A prompt that a plan approval hook asks about.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanApprovalQuestion<'a> {
    pub encoded_spec: &'a str,
    pub input: &'a str,
    /// The session's decision file. `Null` when it is missing or cannot be read.
    pub decision: &'a Value,
    pub now_ms: f64,
}

/// A prompt that is approved.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanApproval {
    /// Goes into the events file before the reply is given.
    pub marker: Value,
    pub reply: String,
}

/// What the hook programs of this computer say to the same input: the bridges of `src/main/agent/`.
///
/// `None` means the hook prints nothing.
pub trait HookBridges {
    /// `transformHookEvent`: the lines for the events file.
    fn event_lines(&self, event: &HookEvent<'_>, log_error: &dyn Fn(&str)) -> Vec<String>;

    /// `backgroundShellHintReply`
    fn background_shell_hint(&self, encoded_spec: &str, input: &str) -> Option<String>;

    /// `browserPolicyReply`
    fn browser_policy(&self, encoded_spec: &str, input: &str) -> Option<String>;

    /// `designEditReply`
    fn design_edit(&self, encoded_spec: &str, input: &str) -> Option<String>;

    /// `planApprovalAnswer`
    ///
    /// # Errors
    /// When the spec is malformed, or the input lacks what it names.
    fn plan_approval(
        &self,
        question: &PlanApprovalQuestion<'_>,
    ) -> Result<Option<PlanApproval>, Caught>;
}

/// `readFileTracked`: reads a text file, and lets a writer of the same file wait until the read is done.
pub type TrackedRead = Rc<dyn Fn(&str) -> LocalBoxFuture<'static, io::Result<String>>>;

/// What every inbox works with.
#[derive(Clone)]
pub struct WslHooks {
    pub platform: Platform,
    pub bridges: Rc<dyn HookBridges>,
    pub relay: McpRelay,
    pub read_tracked: TrackedRead,
}

/// Whose hooks to take in.
pub struct WslHookInboxOptions {
    pub session_directory: String,
    pub events_output_path: String,
    /// Lines were added to the events file.
    pub on_appended: Box<dyn Fn()>,
}

/// A published event, and the lines it becomes.
struct Entry {
    name: String,
    lines: Vec<String>,
}

/// The inbox of one session. It takes nothing in before [`start`](Self::start) or after
/// [`close`](Self::close).
pub struct WslHookInbox {
    this: Weak<Self>,
    main: MainThread,
    hooks: WslHooks,
    reporter: Arc<ChokepointReporter>,
    options: WslHookInboxOptions,
    paths: WslHookPaths,
    watcher: RefCell<Option<FileWatcher>>,
    closed: CancellationToken,
    draining: Cell<bool>,
    drain_again: Cell<bool>,
    /// Goes up when the events are taken in at once, and drops the ones that are being read.
    generation: Cell<u64>,
    /// The requests whose message the MCP server has. Such a call can run for minutes.
    relays_in_flight: RefCell<HashSet<String>>,
    /// The last failure to write the events file, which is logged once.
    last_ingest_failure: RefCell<Option<String>>,
}

impl WslHookInbox {
    /// `reporter` is the session manager's own.
    #[must_use]
    pub fn new(
        main: MainThread,
        hooks: WslHooks,
        reporter: Arc<ChokepointReporter>,
        options: WslHookInboxOptions,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            main,
            paths: wsl_hook_paths(&options.session_directory, hooks.platform),
            hooks,
            reporter,
            options,
            watcher: RefCell::default(),
            closed: CancellationToken::new(),
            draining: Cell::new(false),
            drain_again: Cell::new(false),
            generation: Cell::new(0),
            relays_in_flight: RefCell::default(),
            last_ingest_failure: RefCell::default(),
        })
    }

    /// Takes in what is there, and then what comes. Nothing happens when the session's folder is not set up
    /// for it.
    pub fn start(&self) {
        if self.is_closed() || self.watcher.borrow().is_some() {
            return;
        }
        if !self.main.files.exists(&self.paths.signal) {
            return;
        }
        let this = self.this.clone();
        let mut options = FileWatcherOptions::new(self.paths.signal.as_str(), move || {
            if let Some(this) = this.upgrade() {
                this.schedule_drain();
            }
        });
        options.debounce = Duration::ZERO;
        options.poll_interval = POLL_INTERVAL;
        let this = self.this.clone();
        options.is_stale = Some(Box::new(move || {
            let this = this.upgrade();
            Box::pin(async move {
                match this {
                    Some(this) => this.has_pending().await,
                    None => false,
                }
            })
        }));
        *self.watcher.borrow_mut() = Some(FileWatcher::new(self.main.clone(), options));
        self.schedule_drain();
    }

    /// Ends the watch and every call to the MCP server.
    pub fn close(&self) {
        self.closed.cancel();
        let watcher = self.watcher.take();
        drop(watcher);
    }

    fn is_closed(&self) -> bool {
        self.closed.is_cancelled()
    }

    /// Takes in every event that is there before it returns, for the session's exit. Requests are left.
    pub fn drain_now(&self) {
        if self.watcher.borrow().is_none() {
            return;
        }
        self.generation.set(self.generation.get() + 1);
        let entries = self.entries_of(published_events(
            &*self.main.files,
            &self.paths.inbox,
            self.hooks.platform,
        ));
        self.commit(&entries);
    }

    fn schedule_drain(&self) {
        if self.is_closed() {
            return;
        }
        if self.draining.replace(true) {
            self.drain_again.set(true);
            return;
        }
        let this = self.this.clone();
        self.main.spawn(async move {
            let Some(this) = this.upgrade() else { return };
            loop {
                this.drain_again.set(false);
                this.answer_requests().await;
                this.ingest_events().await;
                if !this.drain_again.get() || this.is_closed() {
                    break;
                }
            }
            this.draining.set(false);
        });
    }

    async fn has_pending(&self) -> bool {
        let (inbox, requests) = (self.paths.inbox.clone(), self.paths.requests.clone());
        let look = move |files: &dyn SessionFiles| {
            let has_event = !published_names(files, &inbox, ".rec").is_empty();
            (has_event, published_names(files, &requests, ".req"))
        };
        let (has_event, requests) = self.main.with_files(look).await;
        let in_flight = self.relays_in_flight.borrow();
        has_event || requests.iter().any(|name| !in_flight.contains(name))
    }

    async fn ingest_events(&self) {
        let generation = self.generation.get();
        let (inbox, platform) = (self.paths.inbox.clone(), self.hooks.platform);
        let read = move |files: &dyn SessionFiles| published_events(files, &inbox, platform);
        let entries = self.entries_of(self.main.with_files(read).await);
        // Taken in at the session's exit meanwhile.
        if self.is_closed() || generation != self.generation.get() {
            return;
        }
        self.commit(&entries);
    }

    /// Adds the lines to the events file, and then removes the files they came in. Nothing else runs between
    /// the two, so no line is added twice.
    fn commit(&self, entries: &[Entry]) {
        let lines: Vec<&str> = entries
            .iter()
            .flat_map(|entry| &entry.lines)
            .map(String::as_str)
            .collect();
        if !lines.is_empty() {
            let text = format!("{}\n", lines.join("\n"));
            if let Err(error) = self.append_events(&text) {
                let message = error.to_string();
                let last = self.last_ingest_failure.replace(Some(message.clone()));
                if last.as_ref() != Some(&message) {
                    self.log_error("ingest", &message);
                }
                return;
            }
            self.last_ingest_failure.take();
        }
        for entry in entries {
            let file = self.hooks.platform.join(&[&self.paths.inbox, &entry.name]);
            if let Err(error) = remove(&*self.main.files, &file) {
                self.reporter
                    .report(&io_failure(&error), at_stage("wsl_hook_remove"));
                self.log_error(
                    "ingest",
                    &format!("could not remove {}: {error}", entry.name),
                );
            }
        }
        if !lines.is_empty() {
            (self.options.on_appended)();
        }
    }

    /// A failure is reported, unless the session's folder is gone.
    fn append_events(&self, text: &str) -> io::Result<()> {
        let appended = self
            .main
            .files
            .append(&self.options.events_output_path, text.as_bytes());
        appended.inspect_err(|error| self.report_unless_gone(error, "wsl_hook_append"))
    }

    fn report_unless_gone(&self, error: &io::Error, stage: &str) {
        if !is_not_found(error) {
            self.reporter.report(&io_failure(error), at_stage(stage));
        }
    }

    fn entries_of(&self, files: Vec<(String, String)>) -> Vec<Entry> {
        let entry = |(name, content): (String, String)| Entry {
            lines: self.lines_for(&name, &content),
            name,
        };
        files.into_iter().map(entry).collect()
    }

    fn lines_for(&self, name: &str, content: &str) -> Vec<String> {
        let Some(record) = parse_wsl_hook_record(content) else {
            self.log_error("ingest", &format!("not a hook record: {name}"));
            return Vec::new();
        };
        #[expect(clippy::cast_precision_loss, reason = "it has thirteen digits")]
        let published_ms = wsl_hook_record_time(name).map(|time| time as f64);
        let event = HookEvent {
            event_type: if record.head.is_empty() {
                "idle"
            } else {
                &record.head
            },
            directives: record
                .argument
                .split(' ')
                .filter(|directive| !directive.is_empty())
                .collect(),
            input: &record.stdin,
            now_ms: published_ms.unwrap_or_else(|| self.main.timers.now_ms()),
        };
        self.hooks
            .bridges
            .event_lines(&event, &|message| self.log_error(&record.head, message))
    }

    async fn answer_requests(&self) {
        let requests = self.paths.requests.clone();
        let list = move |files: &dyn SessionFiles| published_names(files, &requests, ".req");
        for name in self.main.with_files(list).await {
            if self.is_closed() {
                return;
            }
            if self.relays_in_flight.borrow().contains(&name) {
                continue;
            }
            let file = self.hooks.platform.join(&[&self.paths.requests, &name]);
            let to_read = file.clone();
            let read = move |files: &dyn SessionFiles| files.read_text(&to_read);
            let Ok(content) = self.main.with_files(read).await else {
                continue;
            };
            let record = parse_wsl_hook_record(&content);
            if let Some(message) = record
                .as_ref()
                .filter(|record| record.head == WSL_MCP_REQUEST_HEAD)
            {
                // Removing it says it was taken, and the bridge then waits longer.
                let to_take = file.clone();
                let take = move |files: &dyn SessionFiles| files.remove_file(&to_take);
                if self.main.with_files(take).await.is_err() {
                    continue;
                }
                self.relay(name, file, message.clone());
                continue;
            }
            let reply = self.answer(&name, record).await;
            if self.is_closed() {
                return;
            }
            self.write_response(&name, reply, "reply").await;
            let removed = self
                .main
                .with_files(move |files| remove(files, &file))
                .await;
            if let Err(error) = removed {
                self.reporter
                    .report(&io_failure(&error), at_stage("wsl_hook_remove"));
            }
        }
    }

    /// Passes a message on to the MCP server, beside everything else.
    fn relay(&self, name: String, file: String, record: WslHookRecord) {
        self.relays_in_flight.borrow_mut().insert(name.clone());
        let Some(this) = self.this.upgrade() else {
            return;
        };
        self.main.spawn(async move {
            let relayed = this.hooks.relay.relay(&record.argument, record.stdin);
            if let Some(answer) = this.closed.run_until_cancelled(relayed).await {
                this.write_response(&name, answer, "mcp").await;
            }
            // The file went when the message was taken, so most often there is none. This one was published again under
            // the same name, and nobody waits for a second answer.
            let _ = this
                .main
                .with_files(move |files| remove(files, &file))
                .await;
            this.relays_in_flight.borrow_mut().remove(&name);
        });
    }

    /// Writes the response under a name the script does not look for, and then renames it.
    async fn write_response(&self, request_name: &str, text: String, subject: &str) {
        let name = request_name.strip_suffix(".req").unwrap_or(request_name);
        let inside = |file: &str| self.hooks.platform.join(&[&self.paths.responses, file]);
        let (temporary, response) = (
            inside(&format!(".{name}.res.tmp")),
            inside(&format!("{name}.res")),
        );
        let write = move |files: &dyn SessionFiles| {
            files.write(&temporary, text.as_bytes())?;
            files.rename(&temporary, &response)
        };
        if let Err(error) = self.main.with_files(write).await {
            self.report_unless_gone(&error, "wsl_hook_response");
            self.log_error(subject, &error.to_string());
        }
    }

    /// What the hook prints.
    async fn answer(&self, name: &str, record: Option<WslHookRecord>) -> String {
        let Some(record) = record else {
            self.log_error("reply", &format!("not a hook request: {name}"));
            return String::new();
        };
        let (spec, input) = (record.argument.as_str(), record.stdin.as_str());
        let bridges = &self.hooks.bridges;
        let reply = match reply_kind(&record.head) {
            Some(WslHookReplyKind::BackgroundShellHint) => {
                bridges.background_shell_hint(spec, input)
            }
            Some(WslHookReplyKind::SessionStartContext) => Some(fixed_reply_of(spec)),
            Some(WslHookReplyKind::BrowserPolicy) => bridges.browser_policy(spec, input),
            Some(WslHookReplyKind::DesignEdit) => bridges.design_edit(spec, input),
            Some(WslHookReplyKind::PlanApproval) => self.approve_plan(spec, input).await,
            None => {
                self.log_error("reply", &format!("unknown request kind: {}", record.head));
                None
            }
        };
        reply.unwrap_or_default()
    }

    async fn approve_plan(&self, encoded_spec: &str, input: &str) -> Option<String> {
        let path =
            plan_approval_decision_path(&self.options.session_directory, self.hooks.platform);
        let read = (self.hooks.read_tracked)(&path).await;
        let decision = read.ok().and_then(|raw| parse_json(&raw).ok());
        if self.is_closed() {
            return None;
        }
        let answered = self.hooks.bridges.plan_approval(&PlanApprovalQuestion {
            encoded_spec,
            input,
            decision: &decision.unwrap_or_default(),
            now_ms: self.main.timers.now_ms(),
        });
        let approval = match answered {
            Ok(approval) => approval?,
            Err(error) => {
                self.reporter.report(&error, at_stage("wsl_hook_append"));
                self.log_error("plan-approval", &error.to_string());
                return None;
            }
        };
        // An approval nobody marked would show the task as waiting for the user, so it is not given.
        if let Err(error) = self.append_events(&format!("{}\n", js::stringify(&approval.marker))) {
            self.log_error("plan-approval", &error.to_string());
            return None;
        }
        (self.options.on_appended)();
        Some(approval.reply)
    }

    /// Adds a line to the log the event bridge keeps beside the events file. A failure is left alone.
    fn log_error(&self, subject: &str, message: &str) {
        let platform = self.hooks.platform;
        let folder = platform.dirname(&self.options.events_output_path);
        let path = platform.join(&[&folder, "events-bridge.error.log"]);
        let line = format!(
            "{} {subject} {message}\n",
            iso_text(self.main.timers.now_ms())
        );
        // The work runs whether or not anybody waits for it.
        drop(
            self.main
                .with_files(move |files| files.append(&path, line.as_bytes())),
        );
    }
}

fn reply_kind(head: &str) -> Option<WslHookReplyKind> {
    use WslHookReplyKind::{
        BackgroundShellHint, BrowserPolicy, DesignEdit, PlanApproval, SessionStartContext,
    };
    [
        PlanApproval,
        BackgroundShellHint,
        BrowserPolicy,
        DesignEdit,
        SessionStartContext,
    ]
    .into_iter()
    .find(|kind| kind.as_str() == head)
}

/// The files that are published whole, by name. The script writes under a name that starts with a dot.
fn published_names(files: &dyn SessionFiles, folder: &str, extension: &str) -> Vec<String> {
    let mut names = files.names_in(folder).unwrap_or_default();
    names.retain(|name| !name.starts_with('.') && name.ends_with(extension));
    names.sort_by(|left, right| js::compare_units(left, right));
    names
}

/// The name and the text of each published event. One that cannot be read is left for the next time.
fn published_events(
    files: &dyn SessionFiles,
    inbox: &str,
    platform: Platform,
) -> Vec<(String, String)> {
    let names = published_names(files, inbox, ".rec").into_iter();
    names
        .filter_map(|name| {
            let content = files.read_text(&platform.join(&[inbox, &name])).ok()?;
            Some((name, content))
        })
        .collect()
}

/// `fs.rmSync(path, { force: true })`: a file that is not there is fine.
fn remove(files: &dyn SessionFiles, path: &str) -> io::Result<()> {
    match files.remove_file(path) {
        Err(error) if !is_not_found(&error) => Err(error),
        _ => Ok(()),
    }
}

/// `fixedReplyOf`: the reply a hook's own spec holds, or an empty text for a spec without one.
#[must_use]
pub fn fixed_reply_of(encoded_spec: &str) -> String {
    let decoded = decode_base64(encoded_spec);
    let Ok(spec) = parse_json(&String::from_utf8_lossy(&decoded)) else {
        return String::new();
    };
    match spec.get("reply") {
        Some(reply @ (Value::Object(_) | Value::Array(_))) => js::stringify(reply),
        _ => String::new(),
    }
}

/// `Buffer.from(text, 'base64')`: takes both alphabets, passes over any other character, and ends at the
/// first `=`. It never fails.
fn decode_base64(text: &str) -> Vec<u8> {
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(DecodePaddingMode::RequireNone),
    );
    let mut characters: Vec<u8> = text
        .bytes()
        .take_while(|byte| *byte != b'=')
        .filter_map(|byte| match byte {
            b'-' => Some(b'+'),
            b'_' => Some(b'/'),
            b'+' | b'/' => Some(byte),
            _ => byte.is_ascii_alphanumeric().then_some(byte),
        })
        .collect();
    if characters.len() % 4 == 1 {
        // Six bits, which make no byte.
        characters.pop();
    }
    LENIENT.decode(characters).unwrap_or_default()
}

#[cfg(test)]
mod tests;
