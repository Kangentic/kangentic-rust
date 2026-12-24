//! Sends the records an agent's hooks publish on the host. A record stays there until the app claims it.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use serde_json::{Map, Value};

use super::host_files::{HostFiles, on_disk};
use super::{EventSink, OneAtATime, Repeating};
use crate::host_path::{base_name, join};
use crate::json;
use crate::lock;
use crate::protocol::messages::PtyEvent;
use crate::text::{compare_units, first_units, units};

const DEFAULT_INTERVAL: Duration = Duration::from_millis(100);
/// A record's text as JSON, which has to fit a frame's JSON body with room for the rest of the event.
const DEFAULT_MAX_CONTENT_JSON_BYTES: usize = 200_000;

/// A folder hooks publish into, and what a finished record's name there ends in.
const FOLDERS: [(&str, &str); 2] = [("inbox", ".rec"), ("requests", ".req")];

/// The names of finished records, oldest first. One still being written starts with a dot.
#[must_use]
pub fn published_names(names: &[String], extension: &str) -> Vec<String> {
    let mut published: Vec<String> = names
        .iter()
        .filter(|name| !name.starts_with('.') && name.ends_with(extension))
        .cloned()
        .collect();
    published.sort_by(|left, right| compare_units(left, right));
    published
}

/// How many bytes the text takes as JSON.
fn escaped_bytes(text: &str) -> usize {
    serde_json::to_string(text).map_or(usize::MAX, |json| json.len())
}

/// The record, cut to fit: three header lines, then the hook's JSON with its long texts shortened.
#[must_use]
pub fn fit_hook_record(to_json: fn(&Value) -> String, content: String, max_json_bytes: usize) -> String {
    if escaped_bytes(&content) <= max_json_bytes {
        return content;
    }
    let Some((third_line_end, _)) = content.match_indices('\n').nth(2) else {
        return first_units(&content, max_json_bytes / 6).to_owned();
    };
    let (header, stdin) = content.split_at(third_line_end + 1);
    if let Ok(record) = json::parse(stdin.as_bytes()) {
        for limit in [20_000, 2_000, 200, 20] {
            let mut trimmed = record.clone();
            trim_strings(&mut trimmed, limit);
            let fitted = format!("{header}{}", to_json(&trimmed));
            if escaped_bytes(&fitted) <= max_json_bytes {
                return fitted;
            }
        }
    }
    header.to_owned()
}

fn trim_strings(value: &mut Value, limit: usize) {
    match value {
        Value::String(text) if units(text) > limit => {
            *text = format!("{}...[trimmed]", first_units(text, limit));
        }
        Value::Array(items) => items.iter_mut().for_each(|item| trim_strings(item, limit)),
        Value::Object(members) => members
            .values_mut()
            .for_each(|member| trim_strings(member, limit)),
        _ => {}
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HookWatcherLimits {
    pub interval: Duration,
    pub max_content_json_bytes: usize,
}

impl Default for HookWatcherLimits {
    fn default() -> Self {
        Self {
            interval: DEFAULT_INTERVAL,
            max_content_json_bytes: DEFAULT_MAX_CONTENT_JSON_BYTES,
        }
    }
}

struct Watched {
    directory: String,
    status_file: Option<String>,
    sent: Mutex<Sent>,
    scan: OneAtATime,
}

/// What the app was handed.
#[derive(Default)]
struct Sent {
    /// `inbox/<name>` and `requests/<name>` of every record it has not claimed yet.
    records: HashSet<String>,
    /// When the status file it has was written, and its size.
    status: Option<(f64, u64)>,
}

struct Shared {
    files: Arc<dyn HostFiles>,
    sink: Arc<dyn EventSink>,
    to_json: fn(&Value) -> String,
    limits: HookWatcherLimits,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    watched: IndexMap<String, Arc<Watched>>,
    timer: Option<Repeating>,
    /// No app is connected, so the records wait on the disk, in order.
    held: bool,
}

/// Watches the hook folders of every session that asked. It needs a Tokio runtime.
pub struct HookWatcher {
    shared: Arc<Shared>,
}

impl HookWatcher {
    #[must_use]
    pub fn new(
        files: Arc<dyn HostFiles>,
        sink: Arc<dyn EventSink>,
        to_json: fn(&Value) -> String,
        limits: HookWatcherLimits,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                files,
                sink,
                to_json,
                limits,
                state: Mutex::default(),
            }),
        }
    }

    pub fn set_held(&self, held: bool) {
        lock(&self.shared.state).held = held;
    }

    pub fn watch(&self, session_id: &str, directory: &str, status_file: Option<&str>) {
        let watched = Watched {
            directory: directory.to_owned(),
            status_file: status_file.map(str::to_owned),
            sent: Mutex::default(),
            scan: OneAtATime::default(),
        };
        let mut state = lock(&self.shared.state);
        state.watched.insert(session_id.to_owned(), Arc::new(watched));
        if state.timer.is_none() {
            let shared = Arc::downgrade(&self.shared);
            state.timer = Some(Repeating::start(self.shared.limits.interval, move || {
                scan_all(&shared);
            }));
        }
    }

    /// Send what is published by now, then stop.
    pub fn unwatch(&self, session_id: &str) -> impl Future<Output = ()> + Send + use<> {
        let shared = Arc::clone(&self.shared);
        let session_id = session_id.to_owned();
        let watched = lock(&shared.state).watched.get(&session_id).cloned();
        async move {
            let Some(watched) = watched else { return };
            watched.scan.finished().await;
            start_scan(&shared, &session_id, &watched).await;
            let mut state = lock(&shared.state);
            // As in the original, this also ends a watch that took the session's place during the last look.
            state.watched.shift_remove(&session_id);
            if state.watched.is_empty() {
                state.timer = None;
            }
        }
    }

    pub fn dispose(&self) {
        let mut state = lock(&self.shared.state);
        state.timer = None;
        state.watched.clear();
    }

    #[must_use]
    pub fn watched_count(&self) -> usize {
        lock(&self.shared.state).watched.len()
    }

    #[must_use]
    pub fn is_watching(&self, session_id: &str) -> bool {
        lock(&self.shared.state).watched.contains_key(session_id)
    }

    /// Send every record still on the disk again: what the app was handed was lost.
    pub fn resend_unclaimed(&self) {
        for watched in lock(&self.shared.state).watched.values() {
            *lock(&watched.sent) = Sent::default();
        }
    }
}

fn scan_all(shared: &Weak<Shared>) {
    let Some(shared) = shared.upgrade() else { return };
    let watched = lock(&shared.state).watched.clone();
    for (session_id, watched) in &watched {
        // It runs whether or not anyone waits.
        drop(start_scan(&shared, session_id, watched));
    }
}

fn start_scan(
    shared: &Arc<Shared>,
    session_id: &str,
    watched: &Arc<Watched>,
) -> impl Future<Output = ()> + Send + use<> {
    let shared = Arc::clone(shared);
    let session_id = session_id.to_owned();
    let entry = Arc::clone(watched);
    watched.scan.run(async move {
        if lock(&shared.state).held {
            return;
        }
        for (folder, extension) in FOLDERS {
            scan_folder(&shared, &session_id, &entry, folder, extension).await;
        }
        scan_status(&shared, &session_id, &entry).await;
    })
}

async fn scan_folder(
    shared: &Shared,
    session_id: &str,
    watched: &Watched,
    folder: &'static str,
    extension: &'static str,
) {
    let folder_path = join(&watched.directory, folder);
    let listed = folder_path.clone();
    // A folder that cannot be read holds nothing.
    let names = on_disk(&shared.files, move |files| {
        let entries = files.read_folder(&listed).unwrap_or_default();
        let names: Vec<String> = entries.into_iter().map(|entry| entry.name).collect();
        published_names(&names, extension)
    })
    .await;
    let key_of = |name: &str| format!("{folder}/{name}");
    for name in &names {
        let key = key_of(name);
        if lock(&watched.sent).records.contains(&key) {
            continue;
        }
        let Some(content) = read_text(shared, join(&folder_path, name)).await else {
            continue;
        };
        let content = fit_hook_record(shared.to_json, content, shared.limits.max_content_json_bytes);
        let mut event = hook_event(session_id, folder, name, content);
        event.insert("claim".to_owned(), true.into());
        {
            let mut sent = lock(&watched.sent);
            shared.sink.emit(PtyEvent(event));
            sent.records.insert(key);
        }
        shared.sink.settle();
    }
    // A record that is gone was claimed, so its name can come again.
    let present: HashSet<String> = names.iter().map(|name| key_of(name)).collect();
    lock(&watched.sent)
        .records
        .retain(|key| !key.starts_with(&key_of("")) || present.contains(key));
}

async fn scan_status(shared: &Shared, session_id: &str, watched: &Watched) {
    let Some(status_file) = watched.status_file.clone() else {
        return;
    };
    let path = status_file.clone();
    let Ok(facts) = on_disk(&shared.files, move |files| files.facts(&path)).await else {
        return;
    };
    let signature = Some((facts.modified_ms, facts.size));
    if lock(&watched.sent).status == signature {
        return;
    }
    let Some(content) = read_text(shared, status_file.clone()).await else {
        return;
    };
    let fits = escaped_bytes(&content) <= shared.limits.max_content_json_bytes;
    let event = hook_event(session_id, "status", base_name(&status_file), content);
    {
        let mut sent = lock(&watched.sent);
        sent.status = signature;
        if !fits {
            return;
        }
        shared.sink.emit(PtyEvent(event));
    }
    shared.sink.settle();
}

async fn read_text(shared: &Shared, path: String) -> Option<String> {
    on_disk(&shared.files, move |files| files.read(&path).ok())
        .await
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn hook_event(session_id: &str, folder: &str, name: &str, content: String) -> Map<String, Value> {
    Map::from_iter([
        ("type".to_owned(), Value::from("hookFile")),
        ("sessionId".to_owned(), Value::from(session_id)),
        ("folder".to_owned(), Value::from(folder)),
        ("name".to_owned(), Value::from(name)),
        ("content".to_owned(), Value::from(content)),
    ])
}
