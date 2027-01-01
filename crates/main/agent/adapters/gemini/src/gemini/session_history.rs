//! `session-history-parser.ts`: finds a session's chat file, and reads how full its context is.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, place_from_stored};
use kangentic_agent_common::js_regex::{self, JsRegex};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, RemoteTranscriptSearch, SessionUsageModel, SessionUsagePatch,
    SessionUsagePatchContextWindow, StoredCliTarget,
};
use serde_json::Value;

use super::answer_stream::as_gemini_message;
use super::home::{gemini_chats_directory, gemini_home_directory};
use super::model_name::gemini_model_display_name;
use crate::disk::{modified_ms, names_in};
use crate::json::{Record, list, object, parse, parse_record, text};
use crate::text::lines;
use crate::{Machine, SessionIdSearch, SessionReading, blocking, lock};

const LOOK_AGAIN: Duration = Duration::from_millis(500);
/// How far a chat's start may be from the launch it belongs to.
const LAUNCH_MARGIN_MS: i64 = 30_000;
const CAPTURE_ATTEMPTS: u32 = 60;
const LOCATE_ATTEMPTS: u32 = 10;
/// How deep under `tmp` a chat file is on a host: `<project>/chats/<file>`.
const HOST_CHAT_DEPTH: f64 = 2.0;

fn escaped_short_id(agent_session_id: &str) -> String {
    js_regex::escape(js::first_units(agent_session_id, 8))
}

/// `geminiChatFilePattern(agentSessionId)`: the names Gemini gives a session's chat file. `None` for an id that is
/// empty, which no file has.
pub(super) struct ChatFileName(Option<JsRegex>);

impl ChatFileName {
    pub(super) fn of(agent_session_id: &str) -> Self {
        let pattern = || {
            let short_id = escaped_short_id(agent_session_id);
            JsRegex::new(&format!(r"^session-.*{short_id}\.jsonl?$"), "i")
        };
        Self((!agent_session_id.is_empty()).then(pattern))
    }

    pub(super) fn is_match(&self, name: &str) -> bool {
        self.0
            .as_ref()
            .is_some_and(|pattern| pattern.is_match(name))
    }
}

/// `geminiHostChatSearch(agentSessionId, cwd, place)`: how an SSH host is asked for a chat file.
#[must_use]
pub fn gemini_host_chat_search(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: &CliPlace,
) -> RemoteTranscriptSearch {
    let platform = machine.platform;
    let short_id = js::first_units(agent_session_id, 8);
    let chats = gemini_chats_directory(machine, cwd, Some(place));
    RemoteTranscriptSearch {
        directory: platform.join(&[&gemini_home_directory(machine, Some(place)), "tmp"]),
        depth: Number::new(HOST_CHAT_DEPTH),
        file_name: format!(r"^session-.*{}\.jsonl$", escaped_short_id(agent_session_id)),
        local_path: platform.join(&[&chats, &format!("session-copy-{short_id}.jsonl")]),
    }
}

/// `findMatchingFile(directory, pattern)`
pub(super) fn find_chat_file(
    machine: &Machine,
    folder: &str,
    name: &ChatFileName,
) -> Option<String> {
    let names = names_in(&*machine.disk, machine.platform, folder).ok()?;
    let found = names.iter().find(|entry| name.is_match(entry))?;
    Some(machine.platform.join(&[folder, found]))
}

/// Which chat file to wait for: the options of `GeminiSessionHistoryParser.locate`.
#[derive(Debug, Clone)]
pub struct ChatFileSearch {
    pub agent_session_id: String,
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    /// How often to look, every half second. `None` is ten times.
    pub max_attempts: Option<u32>,
}

/// The chat files of this computer, with the ones a look for a new session came by.
pub struct GeminiSessions {
    machine: Machine,
    /// `discoveredSessionPaths`. Shared with the threads that read the disk.
    discovered: Arc<Mutex<HashMap<String, String>>>,
}

impl GeminiSessions {
    #[must_use]
    pub fn new(machine: Machine) -> Self {
        Self {
            machine,
            discovered: Arc::default(),
        }
    }

    /// `captureSessionIdFromFilesystem(options)`: the session of a launch, by when its chat file says it began.
    pub async fn capture_session_id(&self, search: &SessionIdSearch) -> Option<String> {
        if matches!(
            search.cli_target,
            Some(StoredCliTarget::StoredSshCliTarget(_))
        ) {
            return None;
        }
        let place = search.cli_target.as_ref().and_then(place_from_stored);
        let folder = gemini_chats_directory(&self.machine, &search.cwd, place.as_ref());
        let max_attempts = search.max_attempts.unwrap_or(CAPTURE_ATTEMPTS);
        for attempt in 0..max_attempts {
            let (machine, folder) = (self.machine.clone(), folder.clone());
            let spawned_at_ms = search.spawned_at_ms;
            let scanned = folder.clone();
            let look =
                blocking(move || session_started_near(&machine, &folder, spawned_at_ms)).await;
            if attempt == 0 && look.is_empty {
                tracing::info!(
                    "[gemini] captureSessionId: scanning {scanned} (no matching files yet)"
                );
            }
            if let Some((session_id, path)) = look.found {
                lock(&self.discovered).insert(session_id.clone(), path);
                let short_id = js::first_units(&session_id, 8);
                tracing::info!(
                    "[gemini] captureSessionId: found session {short_id} on attempt {attempt}"
                );
                return Some(session_id);
            }
            tokio::time::sleep(LOOK_AGAIN).await;
        }
        let seconds = js::round(f64::from(max_attempts) * 500.0 / 1000.0);
        tracing::warn!(
            "[gemini] captureSessionId: no matching session file found after {seconds}s in {folder}"
        );
        None
    }

    /// `locate(options)`: waits for a session's chat file.
    pub async fn locate(&self, search: &ChatFileSearch) -> Option<String> {
        if matches!(
            search.cli_target,
            Some(StoredCliTarget::StoredSshCliTarget(_))
        ) {
            return None;
        }
        let place = search.cli_target.as_ref().and_then(place_from_stored);
        let folder = gemini_chats_directory(&self.machine, &search.cwd, place.as_ref());
        // Taken out in either case, so a file that went away is not asked for again.
        let discovered = lock(&self.discovered).remove(&search.agent_session_id);
        if let Some(discovered) = discovered {
            let (machine, path) = (self.machine.clone(), discovered.clone());
            if blocking(move || machine.disk.exists(&path)).await {
                return Some(discovered);
            }
        }
        for _ in 0..search.max_attempts.unwrap_or(LOCATE_ATTEMPTS) {
            let (machine, folder) = (self.machine.clone(), folder.clone());
            let agent_session_id = search.agent_session_id.clone();
            let found = blocking(move || {
                let name = ChatFileName::of(&agent_session_id);
                find_chat_file(&machine, &folder, &name).or_else(|| {
                    let plain = [".jsonl", ".json"].map(|extension| {
                        let name = format!("session-{agent_session_id}{extension}");
                        machine.platform.join(&[&folder, &name])
                    });
                    plain.into_iter().find(|path| machine.disk.exists(path))
                })
            });
            if let Some(found) = found.await {
                return Some(found);
            }
            tokio::time::sleep(LOOK_AGAIN).await;
        }
        None
    }
}

/// What one look for a new session came by.
struct LaunchLook {
    /// No chat file is as new as the launch.
    is_empty: bool,
    /// A session's id and its file.
    found: Option<(String, String)>,
}

/// One look for a chat that began within half a minute of the launch.
fn session_started_near(machine: &Machine, folder: &str, spawned_at_ms: i64) -> LaunchLook {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let floor_ms = spawned_at_ms - LAUNCH_MARGIN_MS;
    let is_chat = |name: &str| {
        let name = name.strip_prefix("session-").unwrap_or_default();
        name.ends_with(".json") || name.ends_with(".jsonl")
    };
    let mut paths = names_in(disk, platform, folder).unwrap_or_default();
    paths.retain(|name| is_chat(name) && !name.contains(['\n', '\r', '\u{2028}', '\u{2029}']));
    let paths = paths.iter().map(|name| platform.join(&[folder, name]));
    let recent: Vec<String> = paths
        .filter(|path| {
            disk.stat(path)
                .is_ok_and(|stat| modified_ms(&stat) >= floor_ms as f64)
        })
        .collect();
    let is_empty = recent.is_empty();
    let is_near =
        |started_at_ms: i64| (floor_ms..=spawned_at_ms + LAUNCH_MARGIN_MS).contains(&started_at_ms);
    let found = recent.into_iter().find_map(|path| {
        let (session_id, started_at_ms) = read_session_start(machine, &path)?;
        is_near(started_at_ms).then_some((session_id, path))
    });
    LaunchLook { is_empty, found }
}

/// `readGeminiSessionMeta(filePath)`: a session's id and its start, from the whole document or from its first line.
fn read_session_start(machine: &Machine, path: &str) -> Option<(String, i64)> {
    let content = machine.disk.read_text(path).ok()?;
    let first_line = lines(&content).next().unwrap_or_default();
    [content.as_str(), first_line]
        .into_iter()
        .find_map(|candidate| {
            let record = parse_record(candidate)?;
            let started_at_ms = js::parse_date(text(&record, "startTime")?, &machine.time_zone)?;
            Some((text(&record, "sessionId")?.to_owned(), started_at_ms))
        })
}

fn finite(tokens: Option<&Record>, key: &str) -> Number {
    let count = tokens.and_then(|tokens| tokens.get(key)?.as_f64());
    Number::new(count.unwrap_or(0.0))
}

/// `parse(content)`: the tokens and the model of the last answer. Gemini does not tell how much its context holds.
#[must_use]
pub fn parse_gemini_session_history(content: &str) -> SessionReading {
    let messages = collect_messages(content).unwrap_or_default();
    let Some(answer) = messages.iter().rev().flatten().find_map(as_gemini_message) else {
        return SessionReading::default();
    };
    let model = text(answer, "model").unwrap_or_default();
    let tokens = object(answer, "tokens");
    let (input, output) = (finite(tokens, "input"), finite(tokens, "output"));
    SessionReading {
        usage: Some(SessionUsagePatch {
            context_window: Some(SessionUsagePatchContextWindow {
                used_percentage: Some(Number::ZERO),
                used_tokens: Some(input),
                cache_tokens: Some(finite(tokens, "cached")),
                total_input_tokens: Some(input),
                total_output_tokens: Some(output),
                context_window_size: Some(Number::ZERO),
            }),
            model: Some(SessionUsageModel {
                id: model.to_owned(),
                display_name: gemini_model_display_name(model).unwrap_or_else(|| model.to_owned()),
                effort: None,
                reported_by_agent: None,
            }),
            ..SessionUsagePatch::default()
        }),
        ..SessionReading::default()
    }
}

/// The messages of a chat, as the records of its file left them.
#[derive(Default)]
struct Messages {
    /// A message that was taken out or moved leaves its place empty.
    ordered: Vec<Option<Value>>,
    place_by_id: HashMap<String, usize>,
    has_any: bool,
}

impl Messages {
    fn add(&mut self, message: Value) {
        let Some(record) = message.as_object() else {
            return;
        };
        self.has_any = true;
        let id = text(record, "id").map(str::to_owned);
        let place = id.as_ref().and_then(|id| self.place_by_id.get(id));
        if let Some(place) = place {
            self.ordered[*place] = Some(message);
            return;
        }
        if let Some(id) = id {
            self.place_by_id.insert(id, self.ordered.len());
        }
        self.ordered.push(Some(message));
    }

    fn rewind_to(&mut self, id: &str) {
        let kept = self.place_by_id.get(id).copied().unwrap_or(0);
        self.ordered.truncate(kept);
        self.place_by_id.retain(|_, place| *place < kept);
    }

    fn patch(&mut self, patch: &Record) {
        let ids = |key| {
            list(patch, key)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
        };
        for id in ids("removeIds") {
            if let Some(place) = self.place_by_id.remove(id) {
                self.ordered[place] = None;
            }
        }
        for id in ids("orderIds") {
            let end = self.ordered.len();
            if let Some(place) = self.place_by_id.get_mut(id) {
                let message = self.ordered[*place].take();
                *place = end;
                self.ordered.push(message);
            }
        }
    }

    fn add_line(&mut self, line: &str) {
        let line = js::trim(line);
        let Some(mut entry) = parse_record(line) else {
            return;
        };
        if let Some(Value::Object(set)) = entry.get_mut("$set")
            && let Some(Value::Array(messages)) = set.get_mut("messages")
        {
            for message in std::mem::take(messages) {
                self.add(message);
            }
        } else if let Some(id) = text(&entry, "$rewindTo") {
            self.rewind_to(id);
        } else if let Some(patch) = object(&entry, "$patch") {
            self.patch(patch);
        } else if text(&entry, "type").is_some() {
            self.add(Value::Object(entry));
        }
    }
}

/// `collectGeminiMessages(content)`: from the one document older versions wrote, or from the lines of the newer ones.
fn collect_messages(content: &str) -> Option<Vec<Option<Value>>> {
    if let Some(Value::Object(mut document)) = parse(content)
        && let Some(Value::Array(messages)) = document.get_mut("messages")
    {
        return Some(std::mem::take(messages).into_iter().map(Some).collect());
    }
    let mut messages = Messages::default();
    lines(content).for_each(|line| messages.add_line(line));
    messages.has_any.then_some(messages.ordered)
}
