//! A small edit of a JSON file on the host, such as `~/.claude.json`.
//!
//! The app sends what to change and never the file: it holds credentials, and a copy that made the round trip
//! would undo what the CLI wrote meanwhile.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::time::{Instant, sleep};

use super::host_files::{HostFiles, on_disk};
use crate::error::RemoteError;
use crate::host_path::folder_of;
use crate::json;
use crate::lock;
use crate::protocol::messages::{JsonPatchOp, JsonPatchRefusal, JsonPatchRequest, JsonPatchResult};
use kangentic_shared_domain::js::{stringify, stringify_pretty};

/// Keys that reach the prototype of a JavaScript object. No file needs them.
const FORBIDDEN_SEGMENTS: [&str; 3] = ["__proto__", "constructor", "prototype"];

/// The CLI's own lock counts as abandoned after this.
const LOCK_STALE_MS: f64 = 10_000.0;
const LOCK_BUDGET: Duration = Duration::from_millis(12_000);
const LOCK_RETRY_LADDER_MS: [u64; 5] = [50, 100, 200, 400, 800];

/// A patch that cannot be applied to this file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct JsonPatchError(String);

fn assert_safe(pointer: &[String]) -> Result<&str, JsonPatchError> {
    let Some(last) = pointer.last() else {
        return Err(JsonPatchError(
            "A patch path needs at least one key.".to_owned(),
        ));
    };
    let forbidden = pointer
        .iter()
        .find(|segment| FORBIDDEN_SEGMENTS.contains(&segment.as_str()));
    match forbidden {
        Some(segment) => Err(JsonPatchError(format!(
            "The key {segment} cannot be patched."
        ))),
        None => Ok(last),
    }
}

fn not_an_object(segment: &str) -> JsonPatchError {
    JsonPatchError(format!(
        "{segment} is not an object, so the patch cannot go through it."
    ))
}

/// The object the last key is in. Objects on the way that are not there are made.
fn parent_of<'a>(
    root: &'a mut Map<String, Value>,
    pointer: &[String],
) -> Result<&'a mut Map<String, Value>, JsonPatchError> {
    let mut current = root;
    for segment in pointer.iter().take(pointer.len().saturating_sub(1)) {
        current = current
            .entry(segment.as_str())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| not_an_object(segment))?;
    }
    Ok(current)
}

/// The value at a pointer, or `None` where the way to it ends.
fn value_at<'a>(
    root: &'a Map<String, Value>,
    pointer: &[String],
) -> Result<Option<&'a Value>, JsonPatchError> {
    let Some((last, before)) = pointer.split_last() else {
        return Ok(None);
    };
    let mut current = root;
    for segment in before {
        match current.get(segment) {
            None => return Ok(None),
            Some(Value::Object(next)) => current = next,
            Some(_) => return Err(not_an_object(segment)),
        }
    }
    Ok(current.get(last))
}

/// Apply every operation in order, and say whether anything changed.
///
/// # Errors
/// When an operation does not fit the data. The data can be half changed by then.
pub fn apply_json_patch(
    root: &mut Map<String, Value>,
    ops: &[JsonPatchOp],
) -> Result<bool, JsonPatchError> {
    let mut changed = false;
    for op in ops {
        match op {
            JsonPatchOp::Set { at, value } => {
                let key = assert_safe(at)?;
                let parent = parent_of(root, at)?;
                if parent
                    .get(key)
                    .is_some_and(|existing| stringify(existing) == stringify(value))
                {
                    continue;
                }
                parent.insert(key.to_owned(), value.clone());
            }
            JsonPatchOp::SetDefault { at, value } => {
                let key = assert_safe(at)?;
                let parent = parent_of(root, at)?;
                if parent.contains_key(key) {
                    continue;
                }
                parent.insert(key.to_owned(), value.clone());
            }
            JsonPatchOp::AddToArray { at, value } => {
                let key = assert_safe(at)?;
                let list = parent_of(root, at)?
                    .entry(key)
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .ok_or_else(|| {
                        JsonPatchError(format!(
                            "{key} is not an array, so nothing can be added to it."
                        ))
                    })?;
                let added = stringify(value);
                if list.iter().any(|item| stringify(item) == added) {
                    continue;
                }
                list.push(value.clone());
            }
            JsonPatchOp::CopyIfAbsent { from, at, fallback } => {
                let key = assert_safe(at)?;
                assert_safe(from)?;
                if parent_of(root, at)?.contains_key(key) {
                    continue;
                }
                let copied = value_at(root, from)?
                    .filter(|found| found.is_array())
                    .unwrap_or(fallback)
                    .clone();
                parent_of(root, at)?.insert(key.to_owned(), copied);
            }
            JsonPatchOp::Unknown(op) => {
                return Err(JsonPatchError(format!(
                    "Unknown patch operation: {}",
                    stringify(op)
                )));
            }
        }
        changed = true;
    }
    Ok(changed)
}

/// Edits JSON files, one at a time per lock folder.
pub struct JsonFilePatcher {
    files: Arc<dyn HostFiles>,
    process_id: u32,
    /// Stale locks a request here is breaking. Two that saw the same one would otherwise both take it.
    breaking: Arc<Mutex<HashSet<String>>>,
    /// Files staged so far, which gives each a name of its own.
    staged: Arc<AtomicU64>,
}

impl JsonFilePatcher {
    #[must_use]
    pub fn new(files: Arc<dyn HostFiles>, process_id: u32) -> Self {
        Self {
            files,
            process_id,
            breaking: Arc::default(),
            staged: Arc::default(),
        }
    }

    /// Apply a patch to a file, under its lock folder when the request names one.
    ///
    /// # Errors
    /// When the lock folder or the new file cannot be made. Every refusal to patch is an answer.
    pub async fn patch(&self, request: JsonPatchRequest) -> Result<JsonPatchResult, RemoteError> {
        if let Some(lock_folder) = &request.lock_directory
            && !self.acquire(lock_folder).await?
        {
            return Ok(JsonPatchResult::refused(JsonPatchRefusal::Locked));
        }
        let (process_id, staged) = (self.process_id, Arc::clone(&self.staged));
        on_disk(&self.files, move |files| {
            let staging_suffix = || {
                let staged = staged.fetch_add(1, Ordering::Relaxed) + 1;
                format!(".kangentic-{process_id}-{staged}.tmp")
            };
            let answer = patch_file(files, &request, staging_suffix);
            if let Some(lock_folder) = &request.lock_directory {
                // The CLI breaks a lock left behind after ten seconds.
                let _ = files.remove_folder(lock_folder);
            }
            answer
        })
        .await
    }

    async fn acquire(&self, lock_folder: &str) -> Result<bool, RemoteError> {
        let started_at = Instant::now();
        let mut attempt = 0;
        loop {
            let breaking = Arc::clone(&self.breaking);
            let folder = lock_folder.to_owned();
            if on_disk(&self.files, move |files| {
                try_lock(files, &breaking, &folder)
            })
            .await?
            {
                return Ok(true);
            }
            if started_at.elapsed() >= LOCK_BUDGET {
                return Ok(false);
            }
            let step = LOCK_RETRY_LADDER_MS[attempt.min(LOCK_RETRY_LADDER_MS.len() - 1)];
            sleep(Duration::from_millis(step)).await;
            attempt += 1;
        }
    }
}

/// Make the lock folder. `false` when someone else holds it.
fn make_lock(files: &dyn HostFiles, folder: &str) -> Result<bool, RemoteError> {
    match files.make_folder(folder) {
        Ok(()) => Ok(true),
        Err(error) if error.has_code("EEXIST") => Ok(false),
        Err(error) => Err(error),
    }
}

fn is_stale(files: &dyn HostFiles, folder: &str) -> bool {
    files
        .facts(folder)
        .is_ok_and(|facts| files.now_ms() - facts.modified_ms > LOCK_STALE_MS)
}

fn try_lock(
    files: &dyn HostFiles,
    breaking: &Mutex<HashSet<String>>,
    folder: &str,
) -> Result<bool, RemoteError> {
    if make_lock(files, folder)? {
        return Ok(true);
    }
    if !is_stale(files, folder) || !lock(breaking).insert(folder.to_owned()) {
        return Ok(false);
    }
    let taken = take_stale_lock(files, folder);
    lock(breaking).remove(folder);
    taken
}

fn take_stale_lock(files: &dyn HostFiles, folder: &str) -> Result<bool, RemoteError> {
    // Looked at again: another request may have taken it over since.
    if !is_stale(files, folder) {
        return Ok(false);
    }
    match files.remove_folder(folder) {
        Err(error) if !error.has_code("ENOENT") => Ok(false),
        _ => make_lock(files, folder),
    }
}

fn patch_file(
    files: &dyn HostFiles,
    request: &JsonPatchRequest,
    staging_suffix: impl FnOnce() -> String,
) -> Result<JsonPatchResult, RemoteError> {
    let mut data = match files.read(&request.path) {
        Ok(bytes) => match json::parse(&bytes) {
            Ok(Value::Object(data)) => data,
            _ => return Ok(JsonPatchResult::refused(JsonPatchRefusal::NotAnObject)),
        },
        Err(error) if error.has_code("ENOENT") => Map::new(),
        Err(_) => return Ok(JsonPatchResult::refused(JsonPatchRefusal::Unreadable)),
    };
    match apply_json_patch(&mut data, &request.ops) {
        Ok(true) => {}
        Ok(false) => return Ok(JsonPatchResult::applied(false)),
        Err(_) => return Ok(JsonPatchResult::refused(JsonPatchRefusal::BadPatch)),
    }
    // Through a link to the file it names, so a home kept in a dotfiles repo stays linked.
    let target = files
        .real_path(&request.path)
        .unwrap_or_else(|_| request.path.clone());
    let mode = files
        .facts(&target)
        .map_or(0o600, |facts| facts.mode & 0o777);
    files.make_folders(folder_of(&target))?;
    let staging = format!("{target}{}", staging_suffix());
    let written = files
        .write(
            &staging,
            stringify_pretty(&Value::Object(data)).as_bytes(),
            mode,
        )
        .and_then(|()| files.rename(&staging, &target));
    // It is there only when the write or the rename failed.
    let _ = files.remove_file(&staging);
    written.map(|()| JsonPatchResult::applied(true))
}
