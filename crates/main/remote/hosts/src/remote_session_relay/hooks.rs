//! What an agent's hooks write on the host, the MCP requests they carry, and the answers that go back.

use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::oversize_answer;
use kangentic_remote_link::protocol::frame_codec::MAX_FRAME_RAW_BYTES;
use kangentic_remote_link::protocol::messages::{HostFileWrite, PtyEvent};
use kangentic_shared_domain::missing_file::is_not_found;

use super::{CLAIMS, Entry, RESPONSES, Relay, RemoteSessionRelay};
use crate::error::{HostError, Result};
use crate::{blocking, lock};

/// An answer goes in the JSON of a frame up to this size, and in its raw part above it.
const RESPONSE_JSON_LIMIT_BYTES: usize = 100_000;
const RESPONSE_RAW_LIMIT_BYTES: usize = MAX_FRAME_RAW_BYTES - 4096;
const RESPONSE_POLL: Duration = Duration::from_millis(100);
const CLAIM_BATCH: Duration = Duration::from_millis(50);
/// How many records a session remembers it stored.
const STORED_RECORD_LIMIT: usize = 2_000;

/// The folder on the host a hook file was in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookFolder {
    Inbox,
    Requests,
    Status,
}

/// A file a hook wrote on the host: the pty host's `hookFile` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookFileEvent {
    pub session_id: String,
    pub folder: HookFolder,
    pub name: String,
    pub content: String,
    /// The host keeps the file until this computer removes it.
    pub claim: bool,
}

impl HookFileEvent {
    /// `None` for an event that is no whole `hookFile`.
    #[must_use]
    pub fn read(event: &PtyEvent) -> Option<Self> {
        (event.kind() == "hookFile").then_some(())?;
        Some(Self {
            session_id: event.text("sessionId")?.to_owned(),
            folder: match event.text("folder")? {
                "inbox" => HookFolder::Inbox,
                "requests" => HookFolder::Requests,
                "status" => HookFolder::Status,
                _ => return None,
            },
            name: event.text("name")?.to_owned(),
            content: event.text("content")?.to_owned(),
            claim: event.get("claim").and_then(serde_json::Value::as_bool) == Some(true),
        })
    }
}

/// The names the hook script gives its files, by their ending. A host picks no other path on this disk.
fn is_hook_name(name: &str, ending: &str) -> bool {
    static NAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\d{19}-\d+$", ""));
    name.strip_suffix(ending)
        .is_some_and(|name| NAME.is_match(name))
}

impl RemoteSessionRelay {
    /// Stores a file a hook wrote. It writes before it returns, so what a host sent before it answered a
    /// release is stored by the time the release goes on. Call it where a thread may block.
    pub fn deliver(&self, event: HookFileEvent) {
        let relay = &self.0;
        let entry = lock(&relay.sessions).held.get(&event.session_id).cloned();
        let Some(entry) = entry else {
            return;
        };
        let ending = match event.folder {
            HookFolder::Status => {
                if event.name == "status.json" {
                    relay.write_status(&entry, &event.content);
                }
                return;
            }
            HookFolder::Inbox => ".rec",
            HookFolder::Requests => ".req",
        };
        if !is_hook_name(&event.name, ending) {
            relay.log(&format!(
                "dropped a hook file with an unexpected name for {}",
                entry.short_id()
            ));
            return;
        }
        match (event.folder, event.claim) {
            (HookFolder::Requests, true) => {
                let relay = relay.clone();
                // The host is asked now, and the rest follows its answer.
                tokio::spawn(crate::begin(async move {
                    relay.claim_request(entry, event).await
                }));
            }
            (HookFolder::Inbox, true) => {
                let is_stored = lock(&entry.state).stored_records.contains(&event.name);
                if !is_stored {
                    if !relay.write_hook_file(&entry, &entry.local_hooks.inbox, &event) {
                        return;
                    }
                    let mut state = lock(&entry.state);
                    state.stored_records.insert(event.name.clone());
                    if state.stored_records.len() > STORED_RECORD_LIMIT {
                        state.stored_records.shift_remove_index(0);
                    }
                }
                relay.queue_claim(&entry, event.name);
            }
            (HookFolder::Inbox, false) => {
                relay.write_hook_file(&entry, &entry.local_hooks.inbox, &event);
            }
            (HookFolder::Requests | HookFolder::Status, _) => {
                relay.write_hook_file(&entry, &entry.local_hooks.requests, &event);
            }
        }
    }
}

impl Relay {
    fn write_status(&self, entry: &Entry, content: &str) {
        let Err(error) = self.write_atomically(&entry.registration.status_output_path, content)
        else {
            return;
        };
        if !(self.deps.is_rename_onto_held_file)(&error) {
            self.report(&error, "deliver");
        }
        self.log(&format!(
            "could not write a hook file for {}: {}",
            entry.short_id(),
            error.message()
        ));
    }

    fn write_hook_file(&self, entry: &Entry, folder: &str, event: &HookFileEvent) -> bool {
        let target = self.deps.platform.join(&[folder, &event.name]);
        if let Err(error) = self.write_atomically(&target, &event.content) {
            self.report(&error, "hook_write");
            self.log(&format!(
                "could not write a hook file for {}: {}",
                entry.short_id(),
                error.message()
            ));
            return false;
        }
        // The reader looks at the folder by itself too, only later.
        let _ = self
            .deps
            .disk
            .append_with_mode(&entry.local_hooks.signal, b"x", 0o666);
        true
    }

    /// Takes a request's file off the host before anything acts on it. The script that wrote it removes it
    /// to give up, and a file is removed only once, so a call is run or given up on and never both.
    async fn claim_request(self: Arc<Self>, entry: Arc<Entry>, event: HookFileEvent) {
        let host_file = format!("{}/requests/{}", entry.host_hooks_directory, event.name);
        match self
            .deps
            .files
            .remove_files(entry.host_id(), vec![host_file], None)
            .await
        {
            Ok(answer) if answer.removed == 1 => {}
            Ok(_) => return,
            Err(error) => {
                self.log(&format!(
                    "could not claim a request from the host for {}: {}",
                    entry.short_id(),
                    error.message()
                ));
                return;
            }
        }
        if self.is_held(&entry) {
            let write = move || self.write_hook_file(&entry, &entry.local_hooks.requests, &event);
            blocking(write).await;
        }
    }

    /// Takes a record that is stored here off the host, together with the others of the next moment.
    fn queue_claim(self: &Arc<Self>, entry: &Arc<Entry>, name: String) {
        // Held, so that two records of one moment set one timer.
        let mut state = lock(&entry.state);
        state.claim_queue.insert(name);
        if entry.timers.is_armed(CLAIMS) {
            return;
        }
        let (relay, claimed) = (self.clone(), entry.clone());
        entry.timers.arm(CLAIMS, CLAIM_BATCH, move || {
            tokio::spawn(async move { relay.flush_claims(&claimed).await });
        });
    }

    pub(super) async fn flush_claims(&self, entry: &Entry) {
        let names = std::mem::take(&mut lock(&entry.state).claim_queue);
        if names.is_empty() {
            return;
        }
        let on_host = |name: &String| format!("{}/inbox/{name}", entry.host_hooks_directory);
        let paths = names.iter().map(on_host).collect();
        if let Err(error) = self
            .deps
            .files
            .remove_files(entry.host_id(), paths, None)
            .await
        {
            lock(&entry.state).claim_queue.extend(names);
            self.log(&format!(
                "could not remove stored records from the host for {}: {}",
                entry.short_id(),
                error.message()
            ));
        }
    }

    /// Writes beside the file and swaps it in, so no reader sees half of it.
    fn write_atomically(&self, target: &str, content: &str) -> Result<()> {
        let (disk, platform) = (&self.deps.disk, self.deps.platform);
        let folder = platform.dirname(target);
        let number = self.staged.fetch_add(1, Ordering::Relaxed) + 1;
        let name = format!(
            ".{}.{}.{number}.tmp",
            platform.basename(target),
            std::process::id()
        );
        let staging = platform.join(&[&folder, &name]);
        let write = || {
            let made = disk.create_directories(&folder);
            made.map_err(|error| HostError::file(&error, "mkdir", &folder))?;
            let written = disk.write(&staging, content.as_bytes());
            written.map_err(|error| HostError::file(&error, "open", &staging))?;
            let renamed = disk.rename(&staging, target);
            renamed.map_err(|error| HostError::rename(&error, &staging, target))
        };
        let written = write();
        // After a rename there is nothing to remove.
        let _ = disk.remove_file(&staging);
        written
    }

    /// Looks for answers to send, again and again until the session ends.
    pub(super) fn poll_responses(self: &Arc<Self>, entry: &Arc<Entry>) {
        let (relay, polled) = (Arc::downgrade(self), Arc::downgrade(entry));
        // Held, so that a release that begins now cancels the timer this sets.
        let state = lock(&entry.state);
        if state.closed {
            return;
        }
        entry.timers.arm(RESPONSES, RESPONSE_POLL, move || {
            if let (Some(relay), Some(entry)) = (relay.upgrade(), polled.upgrade()) {
                relay.poll_responses(&entry);
                tokio::spawn(async move { relay.forward_responses(&entry).await });
            }
        });
    }

    /// Sends the answers of this computer's MCP server to the scripts that wait for them on the host.
    async fn forward_responses(&self, entry: &Entry) {
        if std::mem::replace(&mut lock(&entry.state).forwarding, true) {
            return;
        }
        let (disk, folder) = (self.deps.disk.clone(), entry.local_hooks.responses.clone());
        // No folder is no answer yet.
        let names = blocking(move || disk.names_in(&folder))
            .await
            .unwrap_or_default();
        let mut names: Vec<_> = names
            .into_iter()
            .filter(|name| is_hook_name(name, ".res"))
            .collect();
        names.sort();
        for name in names {
            match self.forward_response(entry, &name).await {
                Ok(true) => lock(&entry.state).last_failure = None,
                Ok(false) => {}
                Err(error) => {
                    let message = error.message().to_owned();
                    let before = lock(&entry.state).last_failure.replace(message.clone());
                    if before.as_ref() != Some(&message) {
                        self.log(&format!("could not send an answer to the host: {message}"));
                    }
                }
            }
        }
        lock(&entry.state).forwarding = false;
    }

    /// Whether the answer was sent. One that is too large and has no id to answer is dropped.
    async fn forward_response(&self, entry: &Entry, name: &str) -> Result<bool> {
        let file = self
            .deps
            .platform
            .join(&[&entry.local_hooks.responses, name]);
        let (disk, asked) = (self.deps.disk.clone(), file.clone());
        let read = blocking(move || disk.read_text(&asked)).await;
        let mut content = read.map_err(|error| HostError::file(&error, "open", &file))?;
        let target = format!("{}/responses/{name}", entry.host_hooks_directory);
        let raw_bytes = content.len();
        if raw_bytes > RESPONSE_RAW_LIMIT_BYTES {
            let replacement =
                oversize_answer(&content, raw_bytes as u64, RESPONSE_RAW_LIMIT_BYTES as u64);
            self.log(&format!(
                "an answer of {raw_bytes} bytes is too large to send to the host for {}",
                entry.short_id()
            ));
            let Some(replacement) = replacement else {
                self.remove_answer(&file).await?;
                return Ok(false);
            };
            content = replacement;
        }
        let quoted = serde_json::to_string(&content).map_or(usize::MAX, |quoted| quoted.len());
        let (host_id, files) = (entry.host_id(), &self.deps.files);
        if quoted > RESPONSE_JSON_LIMIT_BYTES {
            files
                .write_file_raw(host_id, &target, content, 0o600)
                .await?;
        } else {
            let answer = HostFileWrite {
                path: target,
                content,
                mode: Some(0o600),
                expect: None,
                keep_existing_mode: None,
            };
            files.write_files(host_id, vec![answer], None).await?;
        }
        self.remove_answer(&file).await?;
        Ok(true)
    }

    async fn remove_answer(&self, file: &str) -> Result<()> {
        let (disk, asked) = (self.deps.disk.clone(), file.to_owned());
        match blocking(move || disk.remove_file(&asked)).await {
            Err(error) if !is_not_found(&error) => Err(HostError::file(&error, "unlink", file)),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod unknown_folder {
    use super::*;

    /// The host names the folder, and only the three the hooks write to are read.
    #[test]
    fn a_file_from_another_folder_of_a_host_is_no_hook_file() {
        let event = |folder: &str| -> PtyEvent {
            serde_json::from_value(serde_json::json!({
                "type": "hookFile", "sessionId": "s", "folder": folder,
                "name": "n", "content": "c",
            }))
            .unwrap()
        };
        assert!(HookFileEvent::read(&event("inbox")).is_some());
        assert!(HookFileEvent::read(&event("elsewhere")).is_none());
    }
}
