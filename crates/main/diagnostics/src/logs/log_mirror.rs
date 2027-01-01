//! Keeps what the app prints: on the terminal with the time in front, and in a log file.
//!
//! A line about a project goes to `<project>/.kangentic/logs/<date>.log`, any other to the project that is
//! open, and to `<configDir>/logs/<date>.log` while none is. Errors and warnings are always kept, the rest
//! only when the developer setting for it is on. Each line of a file is a [`LogEntry`] as JSON.
//!
//! The original takes over `console.log` and its siblings. Here the app's crates write `tracing` events, and
//! [`LogMirror`] is a layer that hears them:
//!
//! | event | line |
//! | --- | --- |
//! | `error!`, `warn!`, `debug!` | the same level |
//! | `info!` | `log`, because the original prints nearly all of these with `console.log` |
//! | the message | the first of `args` |
//! | each field, in order | one more of `args`: `name=value`, or the JSON of an error |
//!
//! Events of a library count only when they are a warning or an error. The original hears a library only when
//! it prints.

use std::error::Error;
use std::fmt::{Debug, Write as _};
use std::io::Write as _;
use std::sync::Arc;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_shared_domain::js;
use kangentic_shared_types::{LogEntry, LogEntryLevel, LogEntrySource, OrUnknown};
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;

use crate::clock::{MeasuringClock, iso_string};
use crate::lag::event_loop_lag::LagMonitor;
use crate::lag::span_layer::APP_TARGET_PREFIX;
use crate::logs::append_queue::AppendQueue;
use crate::logs::project_log::current_project_log;

/// What the lag report calls the time keeping a line takes.
const PERSIST_LABEL: &str = "diag:log-persist";
/// The most of one message of a window that is kept.
const MAX_RENDERER_MESSAGE_CHARS: usize = 8 * 1024;

/// Prints one line of a level.
pub type PrintLine = Box<dyn Fn(LogEntryLevel, &str) + Send + Sync>;

/// What the mirror asks the app for. The closures run on whichever thread logs, so they must not wait for a lock
/// that is held while something is logged.
pub struct LogMirrorOptions {
    /// The folder of the open project.
    pub project_root: Box<dyn Fn() -> Option<String> + Send + Sync>,
    /// The setting `developer.persistConsoleLogs`.
    pub persists_info_and_debug: Box<dyn Fn() -> bool + Send + Sync>,
    /// The app's own data folder.
    pub config_directory: String,
    /// The zone of the time in front of a line on the terminal.
    pub time_zone: TimeZone,
    /// Prints a line on the terminal. [`print_to_terminal`] in the app.
    pub echo: PrintLine,
}

/// The mirror. Make one, and add it to the subscriber of the main process.
pub struct LogMirror {
    queue: AppendQueue,
    platform: Platform,
    clock: Arc<dyn MeasuringClock>,
    monitor: Arc<LagMonitor>,
    options: LogMirrorOptions,
}

/// Prints errors and warnings to stderr and the rest to stdout, as Node does. An app with no terminal cannot
/// print, and that is no reason to fail.
pub fn print_to_terminal(level: LogEntryLevel, line: &str) {
    // This is the log itself, so there is no other place to say it.
    let _ = match level {
        LogEntryLevel::Error | LogEntryLevel::Warn => writeln!(std::io::stderr(), "{line}"),
        _ => writeln!(std::io::stdout(), "{line}"),
    };
}

/// `formatLogTimestamp(date)`: `HH:MM:SS.mmm` on the clock of the developer who reads it.
#[must_use]
pub fn format_log_timestamp(time: Timestamp, zone: &TimeZone) -> String {
    let time = zone.to_datetime(time);
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        time.hour(),
        time.minute(),
        time.second(),
        time.millisecond()
    )
}

/// `resolveLogDirectory(projectRoot)`: where the log of a project is, and the app's own without one.
#[must_use]
pub fn resolve_log_directory(
    project_root: Option<&str>,
    config_directory: &str,
    platform: Platform,
) -> String {
    match project_root.filter(|root| !root.is_empty()) {
        Some(root) => platform.join(&[root, ".kangentic", "logs"]),
        None => platform.join(&[config_directory, "logs"]),
    }
}

impl LogMirror {
    #[must_use]
    pub fn new(
        queue: AppendQueue,
        platform: Platform,
        clock: Arc<dyn MeasuringClock>,
        monitor: Arc<LagMonitor>,
        options: LogMirrorOptions,
    ) -> Self {
        Self {
            queue,
            platform,
            clock,
            monitor,
            options,
        }
    }

    /// What `console.<level>(...args)` does: prints the line, and keeps it when its level is kept.
    pub fn write(&self, level: LogEntryLevel, args: Vec<String>) {
        let now_ms = self.clock.now_ms();
        let project = current_project_log();
        let time = Timestamp::from_millisecond(now_ms).unwrap_or_default();
        let mut line = format!("[{}]", format_log_timestamp(time, &self.options.time_zone));
        if let Some(project) = project.as_ref().filter(|project| !project.name.is_empty()) {
            // Writing to a text cannot fail.
            let _ = write!(line, " [{}]", project.name);
        }
        for arg in &args {
            line.push(' ');
            line.push_str(arg);
        }
        (self.options.echo)(level, &line);
        if self.is_kept(level) {
            let root = project
                .and_then(|project| project.path)
                .map(|path| path.to_string());
            let root = root.or_else(|| (self.options.project_root)());
            self.keep(root.as_deref(), now_ms, level, LogEntrySource::Main, args);
        }
    }

    /// `mirrorRendererConsole(contents)`: keeps a line one of the app's own windows printed. `level` is the
    /// browser's word for it. Never call it for a page of the user.
    pub fn write_renderer(&self, level: &str, message: &str) {
        let level = match level {
            "warning" => LogEntryLevel::Warn,
            "error" => LogEntryLevel::Error,
            "debug" => LogEntryLevel::Debug,
            _ => LogEntryLevel::Info,
        };
        if self.is_kept(level) {
            let message = js::first_units(message, MAX_RENDERER_MESSAGE_CHARS).to_owned();
            let root = (self.options.project_root)();
            let now_ms = self.clock.now_ms();
            let source = LogEntrySource::Renderer;
            self.keep(root.as_deref(), now_ms, level, source, vec![message]);
        }
    }

    fn is_kept(&self, level: LogEntryLevel) -> bool {
        matches!(level, LogEntryLevel::Error | LogEntryLevel::Warn)
            || (self.options.persists_info_and_debug)()
    }

    fn keep(
        &self,
        project_root: Option<&str>,
        now_ms: i64,
        level: LogEntryLevel,
        source: LogEntrySource,
        args: Vec<String>,
    ) {
        self.monitor.time_sync_work(PERSIST_LABEL, || {
            let entry = LogEntry {
                ts: iso_string(now_ms),
                level: OrUnknown::Known(level),
                source: OrUnknown::Known(source),
                args,
            };
            let directory =
                resolve_log_directory(project_root, &self.options.config_directory, self.platform);
            let name = format!("{}.log", js::first_units(&entry.ts, 10));
            let file = self.platform.join(&[&directory, &name]);
            let line = js::stringify(&serde_json::to_value(entry).unwrap_or_default());
            self.queue.append(&file, line + "\n");
        });
    }
}

impl<S: Subscriber> Layer<S> for LogMirror {
    fn enabled(&self, metadata: &Metadata<'_>, _: Context<'_, S>) -> bool {
        // Spans belong to other layers, and this answer is for all of them.
        metadata.is_span() || is_heard(metadata)
    }

    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let level = match *event.metadata().level() {
            Level::ERROR => LogEntryLevel::Error,
            Level::WARN => LogEntryLevel::Warn,
            Level::INFO => LogEntryLevel::Log,
            _ => LogEntryLevel::Debug,
        };
        if is_heard(event.metadata()) {
            let mut fields = Fields::default();
            event.record(&mut fields);
            let message = fields.message.into_iter();
            self.write(level, message.chain(fields.others).collect());
        }
    }
}

fn is_heard(metadata: &Metadata<'_>) -> bool {
    let least = if metadata.target().starts_with(APP_TARGET_PREFIX) {
        Level::DEBUG
    } else {
        Level::WARN
    };
    *metadata.level() <= least
}

/// The arguments of an event.
#[derive(Default)]
struct Fields {
    message: Option<String>,
    others: Vec<String>,
}

impl Fields {
    fn add(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = Some(value);
        } else {
            self.others.push(format!("{}={value}", field.name()));
        }
    }
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.add(field, format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.add(field, value.to_owned());
    }

    /// An error has the shape the original gives one. A Rust error has no name and no stack.
    fn record_error(&mut self, _: &Field, value: &(dyn Error + 'static)) {
        let error = json!({ "name": "Error", "message": value.to_string(), "stack": Value::Null });
        self.others.push(js::stringify(&error));
    }
}
