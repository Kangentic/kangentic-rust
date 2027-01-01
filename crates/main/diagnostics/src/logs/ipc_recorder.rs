//! Writes down every message between the app and its windows, when the developer setting for it is on.
//!
//! The lines go to `<project>/.kangentic/logs/ipc-<date>.jsonl`. Any message can carry a prompt, a setting
//! or a password, so only the channels listed here are written in full. Of every other one the log has the
//! name, the time and the error.
//!
//! The original puts itself between Electron and each handler. Here the code that runs a handler asks
//! [`IpcRecorder::begin`] first and [`IpcRecorder::finish`] after.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    IpcLogEntry, IpcLogEntryArgs, IpcLogEntryArgsObject, IpcLogEntryDirection, IpcLogEntryError,
    IpcPayloadTruncated, Is, Number,
};
use serde_json::{Map, Value};

use crate::clock::{MeasuringClock, iso_string};
use crate::lag::event_loop_lag::LagMonitor;
use crate::lock;
use crate::logs::append_queue::AppendQueue;

/// Channels that only read what an agent on the board can see anyway.
pub const SAFE_CHANNELS: [&str; 19] = [
    "project:list",
    "project:getCurrent",
    "projectGroup:list",
    "task:list",
    "task:list-archived",
    "swimlane:list",
    "session:list",
    "session:getActivity",
    "session:getActivityReason",
    "session:getActivityReasons",
    "session:getActivityStats",
    "session:getEvents",
    "session:getEventsCache",
    "session:getUsage",
    "session:getFirstOutput",
    "task:getSpawnProgress",
    "backlog:list",
    "search:everything",
    "system:getAppVersion",
];

/// Messages to a window that carry no more than ids, titles and labels of the board.
pub const SAFE_PUSH_CHANNELS: [&str; 10] = [
    "task:createdByAgent",
    "task:updatedByAgent",
    "task:deletedByAgent",
    "task:sessionResync",
    "task:prLinkChanged",
    "task:changedInOtherWindow",
    "swimlane:updatedByAgent",
    "backlog:changedByAgent",
    "backlog:labelColorsChanged",
    "task:spawnProgress",
];

/// The longest JSON of one payload, in UTF-16 units.
pub const MAX_SERIALIZED_PAYLOAD_CHARS: usize = 32 * 1024;
const TRUNCATION_PREVIEW_CHARS: usize = 2 * 1024;
const IPC_LOG_MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// A log older than this many days is deleted.
pub const IPC_LOG_RETENTION_DAYS: i64 = 7;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const MAX_MEASURE_DEPTH: usize = 32;
const PRIMITIVE_CHARS: i64 = 8;
/// What the lag report calls the time recording takes.
const RECORD_LABEL: &str = "diag:ipc-record";

/// What the recorder asks the app for.
pub struct IpcRecorderOptions {
    pub project_root: Box<dyn Fn() -> Option<String> + Send + Sync>,
    pub is_enabled: Box<dyn Fn() -> bool + Send + Sync>,
    /// How long a day's file gets before it is turned over. 64 MB unless a test says otherwise.
    pub max_log_file_bytes: Option<u64>,
}

/// A call that is recorded and has not ended.
pub struct RecordedCall {
    ts: String,
    started_ms: f64,
}

/// The recorder of one app.
pub struct IpcRecorder {
    queue: AppendQueue,
    platform: Platform,
    clock: Arc<dyn MeasuringClock>,
    monitor: Arc<LagMonitor>,
    options: IpcRecorderOptions,
    pruned: Mutex<HashSet<String>>,
}

impl IpcRecorder {
    #[must_use]
    pub fn new(
        queue: AppendQueue,
        platform: Platform,
        clock: Arc<dyn MeasuringClock>,
        monitor: Arc<LagMonitor>,
        options: IpcRecorderOptions,
    ) -> Self {
        Self {
            queue,
            platform,
            clock,
            monitor,
            options,
            pruned: Mutex::default(),
        }
    }

    /// Call it before a handler runs. `None` means that nothing is recorded, and then there is no
    /// [`Self::finish`].
    #[must_use]
    pub fn begin(&self) -> Option<RecordedCall> {
        (self.options.is_enabled)().then(|| RecordedCall {
            ts: iso_string(self.clock.now_ms()),
            started_ms: self.clock.elapsed_ms(),
        })
    }

    /// Records a call that ended. `payload` gives the arguments, and the answer when there is one. It is
    /// asked only for a channel that is written in full.
    pub fn finish(
        &self,
        call: RecordedCall,
        channel: &str,
        payload: impl FnOnce() -> (Vec<Value>, Option<Value>),
        error: Option<IpcLogEntryError>,
    ) {
        let duration_ms = Number::new(self.clock.elapsed_ms() - call.started_ms);
        let (args, result) = if SAFE_CHANNELS.contains(&channel) {
            let (args, result) = payload();
            (IpcLogEntryArgs::List(args), result)
        } else {
            let placeholder = serde_json::to_value(redacted(channel)).unwrap_or_default();
            (redacted(channel), Some(placeholder))
        };
        self.write(IpcLogEntry {
            ts: call.ts,
            channel: channel.to_owned(),
            direction: None,
            args,
            result: result.filter(|_| error.is_none()),
            duration_ms,
            error,
        });
    }

    /// `recordPush(channel, args, outcome)`: records a message to a window. `is_dropped` when the window was
    /// gone and nothing was sent.
    pub fn record_push(&self, channel: &str, args: impl FnOnce() -> Vec<Value>, is_dropped: bool) {
        if !(self.options.is_enabled)() {
            return;
        }
        let is_safe = SAFE_PUSH_CHANNELS.contains(&channel);
        self.write(IpcLogEntry {
            ts: iso_string(self.clock.now_ms()),
            channel: channel.to_owned(),
            direction: Some(IpcLogEntryDirection::Out),
            args: if is_safe {
                IpcLogEntryArgs::List(args())
            } else {
                redacted(channel)
            },
            result: None,
            duration_ms: Number::ZERO,
            error: is_dropped.then(|| IpcLogEntryError {
                name: "PushDropped".to_owned(),
                message: "mainWindow destroyed; push not delivered".to_owned(),
            }),
        });
    }

    fn write(&self, entry: IpcLogEntry) {
        let project_root = (self.options.project_root)();
        if let Some(project_root) = project_root.filter(|root| !root.is_empty()) {
            self.monitor.time_sync_work(RECORD_LABEL, || {
                self.serialize_and_queue(&project_root, entry);
            });
        }
    }

    /// `serializeAndQueue(projectRoot, entry)`
    fn serialize_and_queue(&self, project_root: &str, entry: IpcLogEntry) {
        let logs = (self.platform).join(&[project_root, ".kangentic", "logs"]);
        self.prune_old_logs(project_root, &logs);
        let file = format!("ipc-{}.jsonl", js::first_units(&entry.ts, 10));
        let file = self.platform.join(&[&logs, &file]);
        let line = entry_line(entry) + "\n";
        let max_bytes = (self.options.max_log_file_bytes).unwrap_or(IPC_LOG_MAX_FILE_BYTES);
        self.queue.append_with_rotation(&file, line, max_bytes);
    }

    /// Deletes logs that are too old, once per project and run. A failure is ignored: what stays is an old
    /// log, and the next start tries again.
    fn prune_old_logs(&self, project_root: &str, logs: &str) {
        if !lock(&self.pruned).insert(project_root.to_owned()) {
            return;
        }
        let cutoff = iso_string(self.clock.now_ms() - IPC_LOG_RETENTION_DAYS * DAY_MS);
        let (files, logs) = (Arc::clone(self.queue.files()), logs.to_owned());
        let platform = self.platform;
        self.queue.runtime().spawn_blocking(move || {
            for name in files.names_in(&logs).unwrap_or_default() {
                if log_date(&name).is_some_and(|date| date < js::first_units(&cutoff, 10)) {
                    // One that stays is tried again at the next start.
                    let _ = files.remove_file(&platform.join(&[&logs, &name]));
                }
            }
        });
    }
}

/// The date in the name of a recorder's log or of its copy that was turned over.
fn log_date(name: &str) -> Option<&str> {
    let (date, ending) = name.strip_prefix("ipc-")?.split_at_checked(10)?;
    let is_date = date.bytes().enumerate().all(|(index, byte)| match index {
        4 | 7 => byte == b'-',
        _ => byte.is_ascii_digit(),
    });
    (is_date && matches!(ending, ".jsonl" | ".jsonl.1")).then_some(date)
}

fn redacted(channel: &str) -> IpcLogEntryArgs {
    IpcLogEntryArgs::IpcLogEntryArgsObject(IpcLogEntryArgsObject {
        redacted: Is::<true>,
        channel: channel.to_owned(),
    })
}

/// The line of an entry, with a marker in place of each payload that is too long.
///
/// The original also has a marker for a payload JSON cannot hold. A [`Value`] always has a JSON form.
fn entry_line(mut entry: IpcLogEntry) -> String {
    // What is far too long is only counted, never written out whole.
    entry.args = replace_args(entry.args, bound_oversized_payload);
    entry.result = entry
        .result
        .map(|result| replace(result, bound_oversized_payload));
    let line = line_of(&entry);
    if js::length(&line) <= MAX_SERIALIZED_PAYLOAD_CHARS {
        return line;
    }
    // The count is the least a payload can take, so one can still be too long.
    entry.args = replace_args(entry.args, cap_oversized_payload);
    entry.result = entry
        .result
        .map(|result| replace(result, cap_oversized_payload));
    line_of(&entry)
}

fn line_of(entry: &IpcLogEntry) -> String {
    js::stringify(&serde_json::to_value(entry).unwrap_or_default())
}

fn replace(value: Value, marker: fn(&Value) -> Option<IpcPayloadTruncated>) -> Value {
    let marker = marker(&value).and_then(|marker| serde_json::to_value(marker).ok());
    marker.unwrap_or(value)
}

fn replace_args(
    args: IpcLogEntryArgs,
    marker: fn(&Value) -> Option<IpcPayloadTruncated>,
) -> IpcLogEntryArgs {
    let IpcLogEntryArgs::List(list) = args else {
        return args;
    };
    let list = Value::Array(list);
    match (marker(&list), list) {
        (Some(marker), _) => IpcLogEntryArgs::IpcPayloadTruncated(marker),
        (None, Value::Array(list)) => IpcLogEntryArgs::List(list),
        (None, _) => IpcLogEntryArgs::List(Vec::new()),
    }
}

/// The fewest characters the JSON of `value` can have. It stops once it is past `limit`, so its cost does
/// not grow with the payload.
fn serialized_chars_up_to(value: &Value, limit: usize) -> usize {
    fn visit(node: &Value, depth: usize, limit: usize, counted: &mut usize) {
        match node {
            Value::String(text) => *counted += js::length(text) + 2,
            Value::Number(_) => *counted += 1,
            Value::Null | Value::Bool(_) => *counted += 4,
            Value::Array(items) => {
                *counted += 2;
                if depth >= MAX_MEASURE_DEPTH {
                    return;
                }
                for (index, item) in items.iter().enumerate() {
                    if *counted > limit {
                        break;
                    }
                    *counted += usize::from(index > 0);
                    visit(item, depth + 1, limit, counted);
                }
            }
            Value::Object(members) => {
                *counted += 2;
                if depth >= MAX_MEASURE_DEPTH {
                    return;
                }
                for (index, (key, member)) in js::in_property_order(members).into_iter().enumerate()
                {
                    if *counted > limit {
                        return;
                    }
                    *counted += js::length(key) + if index == 0 { 3 } else { 4 };
                    visit(member, depth + 1, limit, counted);
                }
            }
        }
    }
    let mut counted = 0;
    visit(value, 0, limit, &mut counted);
    counted
}

/// A copy of `value` with about `budget` characters of it, for the preview.
fn prune_to_budget(value: &Value, budget: i64) -> Value {
    fn units(text: &str) -> i64 {
        i64::try_from(js::length(text)).unwrap_or(i64::MAX)
    }
    fn visit(node: &Value, depth: usize, remaining: &mut i64) -> Value {
        match node {
            Value::String(text) => {
                let clipped = js::first_units(text, usize::try_from(*remaining).unwrap_or(0));
                *remaining -= units(clipped) + 2;
                Value::from(clipped)
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {
                *remaining -= PRIMITIVE_CHARS;
                node.clone()
            }
            Value::Array(items) => {
                *remaining -= 2;
                let mut kept = Vec::new();
                if depth < MAX_MEASURE_DEPTH {
                    for item in items {
                        if *remaining <= 0 {
                            break;
                        }
                        kept.push(visit(item, depth + 1, remaining));
                    }
                }
                Value::Array(kept)
            }
            Value::Object(members) => {
                *remaining -= 2;
                let mut kept = Map::new();
                if depth < MAX_MEASURE_DEPTH {
                    for (key, member) in js::in_property_order(members) {
                        if *remaining <= 0 {
                            break;
                        }
                        *remaining -= units(key) + 4;
                        kept.insert(key.clone(), visit(member, depth + 1, remaining));
                    }
                }
                Value::Object(kept)
            }
        }
    }
    let mut remaining = budget;
    visit(value, 0, &mut remaining)
}

#[expect(clippy::cast_precision_loss, reason = "a length fits a double")]
fn marker(chars: usize, at_least: Option<bool>, json: &str) -> IpcPayloadTruncated {
    IpcPayloadTruncated {
        truncated: Is::<true>,
        serialized_chars: Number::new(chars as f64),
        at_least,
        preview: js::first_units(json, TRUNCATION_PREVIEW_CHARS).to_owned(),
    }
}

/// `boundOversizedPayload(value)`: the marker of a payload that is over the limit by the count alone.
fn bound_oversized_payload(value: &Value) -> Option<IpcPayloadTruncated> {
    let counted = serialized_chars_up_to(value, MAX_SERIALIZED_PAYLOAD_CHARS);
    if counted <= MAX_SERIALIZED_PAYLOAD_CHARS {
        return None;
    }
    let budget = i64::try_from(TRUNCATION_PREVIEW_CHARS * 2).unwrap_or(i64::MAX);
    let preview = js::stringify(&prune_to_budget(value, budget));
    Some(marker(counted, Some(true), &preview))
}

/// `capOversizedPayload(value)`: the marker of a payload whose JSON is over the limit.
fn cap_oversized_payload(value: &Value) -> Option<IpcPayloadTruncated> {
    let json = js::stringify(value);
    let chars = js::length(&json);
    (chars > MAX_SERIALIZED_PAYLOAD_CHARS).then(|| marker(chars, None, &json))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A payload that nests without end costs no more than one that is small.
    #[test]
    fn nothing_below_the_depth_limit_is_counted_or_kept() {
        let mut value = serde_json::json!("x".repeat(10_000));
        for _ in 0..=MAX_MEASURE_DEPTH {
            value = serde_json::json!({ "a": value });
        }
        assert!(serialized_chars_up_to(&value, 100_000) < 10_000);
        let kept = prune_to_budget(&value, 100_000).to_string();
        assert!(!kept.contains('x'), "{kept}");
    }
}
