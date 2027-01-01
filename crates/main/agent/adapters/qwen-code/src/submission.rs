//! `command-injection-verifier.ts` and `conversation-gone.ts`: what a conversation's file proves.

use std::sync::{Mutex, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, host_path_for_target, place_identity,
};
use kangentic_agent_launch::conversation::{
    SubmittedTextReader, TranscriptTailCache, UserTurnRecord,
};
use kangentic_agent_launch::disk::{Disk, is_confirmed_missing};
use kangentic_agent_launch::folders::{list_project_folders, no_folder_holds};
use kangentic_shared_types::SubmissionContext;
use serde_json::Value;

use super::home::QwenHome;
use crate::js;

/// Finding the file reads two settings files, and the app looks every 25 ms.
const RESOLVED_PATH_TTL_MS: i64 = 5_000;
const RESOLVED_PATH_LIMIT: usize = 32;

/// A place, a working folder and a conversation.
type PathKey = (Option<String>, String, String);
/// A conversation's file, and when it was looked up.
type ResolvedPath = (String, i64);

/// Whether Qwen took a text as a message. The app has one.
#[derive(Default)]
pub struct QwenSubmissions {
    tails: TranscriptTailCache,
    paths: Mutex<IndexMap<PathKey, ResolvedPath>>,
}

impl QwenSubmissions {
    /// `resolveQwenSessionPath(agentSessionId, cwd, place)`
    #[must_use]
    pub fn session_path(
        &self,
        home: &QwenHome,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
        now_ms: i64,
    ) -> String {
        let key = (
            place.map(place_identity),
            cwd.to_owned(),
            agent_session_id.to_owned(),
        );
        let paths = || self.paths.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((path, resolved_at)) = paths().get(&key)
            && now_ms - resolved_at < RESOLVED_PATH_TTL_MS
        {
            return path.clone();
        }
        let path = home.transcript(agent_session_id, cwd, place);
        let mut paths = paths();
        paths.shift_remove(&key);
        paths.insert(key, (path.clone(), now_ms));
        while paths.len() > RESOLVED_PATH_LIMIT {
            paths.shift_remove_index(0);
        }
        path
    }

    /// `createQwenCommandInjectionVerifier()`
    #[must_use]
    pub fn is_submitted(
        &self,
        disk: &dyn Disk,
        home: &QwenHome,
        context: &SubmissionContext,
        now_ms: i64,
    ) -> bool {
        let reader = SubmittedTextReader {
            cache: &self.tails,
            disk,
            resolve_path: &|id, cwd, place| Some(self.session_path(home, id, cwd, place, now_ms)),
            extract_user_turn,
        };
        reader.is_submitted(context, now_ms)
    }
}

/// `extractQwenUserTurn(line)`: the message a line holds, when the user sent it.
#[must_use]
pub fn extract_user_turn(line: &str) -> Option<UserTurnRecord> {
    let record = js::parse_object(js::trim(line))?;
    let text = |name: &str| record.get(name).and_then(Value::as_str);
    if text("type") != Some("user") {
        return None;
    }
    // Qwen also writes what a hook or a task told it as the user's.
    if record.contains_key("provenance") && text("provenance") != Some("real_user") {
        return None;
    }
    let message = record.get("message")?;
    if message.get("role").and_then(Value::as_str) != Some("user") {
        return None;
    }
    let parts = message.get("parts")?.as_array()?.iter();
    Some(UserTurnRecord {
        text: parts
            .filter_map(|part| part.get("text")?.as_str())
            .collect(),
        timestamp_ms: text("timestamp").and_then(js::parse_date),
    })
}

/// `proveQwenConversationGone(params)`: `true` only when the file a hook named is gone, and no folder of a project
/// has it either.
#[must_use]
pub fn is_conversation_gone(
    disk: &dyn Disk,
    platform: Platform,
    home: &QwenHome,
    agent_session_id: &str,
    reported_paths: &[&str],
    cwd: &str,
    place: Option<&CliPlace>,
) -> bool {
    let file_name = format!("{agent_session_id}.jsonl");
    let reported = reported_paths
        .iter()
        .map(|path| host_path_for_target(path, place, platform))
        .find(|path| platform.is_absolute(path) && platform.basename(path) == file_name);
    let Some(reported) = reported else {
        return false;
    };
    let is_missing = |path: &str| is_confirmed_missing(disk, path);
    if !is_missing(&reported) || !is_missing(&home.transcript(agent_session_id, cwd, place)) {
        return false;
    }
    let chats = platform.dirname(&reported);
    let projects = platform.dirname(&platform.dirname(&chats));
    if platform.basename(&chats) != "chats" || platform.basename(&projects) != "projects" {
        return false;
    }
    let folders = list_project_folders(disk, platform, &projects);
    let relative = platform.join(&["chats", &file_name]);
    folders.is_some_and(|folders| no_folder_holds(disk, platform, &folders, &relative))
}
