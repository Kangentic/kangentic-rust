//! The agents' sessions, and the commands agents call.

use kangentic_shared_domain::js;
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::app::CommandOutcome;
use super::ask::{Answer, Ask, string, text};
use super::inspector::Inspector;
use crate::loose::{in_words, is_truthy};
use crate::reply::{Reply, Unexpected};
use crate::{blocking, file_time};

const NO_SESSIONS: &str = "SessionManager is not available.";

/// The files of a session a trace is made of, and whether an older part of it is in `<name>.1`.
const TRACE_FILES: [(&str, bool); 3] = [
    ("events.jsonl", false),
    ("status-deltas.jsonl", true),
    ("pty-chunks.jsonl", true),
];
const TRACE_NOTE: &str = "Bundled by kangentic_devtools_capture_trace. Replay via tests/unit/activity-engine-trace-replay.test.ts:replayBundle.";

/// What `meta.json` of a trace says.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TraceMeta<'trace> {
    captured_at: String,
    session_id: &'trace str,
    kangentic_version: String,
    copied: &'trace [&'static str],
    skipped: &'trace [&'static str],
    note: &'static str,
}

/// `mapKeysToBytes(keys)`: what a terminal gets for a key with a name. Any other text goes as it is.
fn key_bytes(keys: &str) -> &str {
    match keys {
        "Enter" => "\r",
        "Escape" => "\x1b",
        "Tab" => "\t",
        "Backspace" => "\x7f",
        "Ctrl+C" => "\x03",
        "Ctrl+D" => "\x04",
        "Up" => "\x1b[A",
        "Down" => "\x1b[B",
        "Left" => "\x1b[D",
        "Right" => "\x1b[C",
        keys => keys,
    }
}

/// `Buffer.from(text, 'base64')`: takes both alphabets, passes over any other character, and ends at the
/// first `=`.
fn from_base64(text: &str) -> Vec<u8> {
    let sixes = text.bytes().take_while(|byte| *byte != b'=');
    let sixes = sixes.filter_map(|byte| match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    });
    let (mut bytes, mut held, mut bits) = (Vec::new(), 0_u16, 0);
    for six in sixes {
        held = held << 6 | u16::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    bytes
}

fn unknown_project(id: &str) -> Reply {
    let detail = format!("Project {id} is not registered in this preview.");
    Reply::error(404, "unknown-project", &detail)
}

impl Inspector {
    /// `GET /pty-pipeline`
    pub(super) async fn pty_pipeline(&self) -> Answer {
        let sessions = self.sessions("Session manager is not available.")?;
        let ts = self.now();
        let stats = sessions.pipeline_stats().await?;
        Ok(Reply::ok(&json!({ "ts": ts, "sessions": stats })))
    }

    /// `GET /engine-state`, of one session or of each.
    pub(super) fn engine_state(&self, ask: &Ask) -> Answer {
        let sessions = self.sessions(NO_SESSIONS)?;
        if let Some(session_id) = ask.text("sessionId") {
            return Ok(Reply::ok(&sessions.activity_stats(&session_id)));
        }
        let ids = sessions.session_ids().into_iter();
        let states = ids.map(|id| {
            let state = sessions.activity_stats(&id);
            (id, state)
        });
        Ok(Reply::ok(&states.collect::<Map<String, Value>>()))
    }

    /// `POST /command` with `{ command, params, projectId }`
    pub(super) async fn command(&self, body: &Value) -> Answer {
        let Some(command) = string(body, "command") else {
            return Err(Reply::error(
                400,
                "missing-command",
                "`command` is required.",
            ));
        };
        let Some(context) = self.app.context() else {
            let detail = "IPC context is not available yet.";
            return Err(Reply::error(503, "no-ipc-context", detail));
        };
        let project_id = match body.get("projectId").filter(|id| !id.is_null()) {
            // No project has an id that is not text.
            Some(id) if !id.is_string() && is_truthy(Some(id)) => {
                return Err(unknown_project(&in_words(Some(id))));
            }
            Some(id) => id.as_str().map(str::to_owned),
            None => self.app.project_id(),
        };
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            let detail = "Preview has no project open and no projectId was provided.";
            return Err(Reply::error(503, "no-project", detail));
        };
        let params = body.get("params").filter(|params| !params.is_null());
        let params = params.cloned().unwrap_or_else(|| json!({}));
        match context.commands.run(&project_id, command, params).await {
            CommandOutcome::UnknownProject => Err(unknown_project(&project_id)),
            CommandOutcome::UnknownCommand => {
                let detail = format!("Unknown command: {command}.");
                Err(Reply::error(400, "unknown-command", &detail))
            }
            CommandOutcome::Answered(body) => Ok(Reply { status: 200, body }),
            CommandOutcome::Failed(error) => {
                Ok(Reply::ok(&json!({ "success": false, "error": error })))
            }
        }
    }

    /// `POST /pty-input` with `{ sessionId, keys }` or `{ sessionId, bytes }`
    pub(super) fn pty_input(&self, body: &Value) -> Answer {
        let sessions = self.sessions(NO_SESSIONS)?;
        let Some(session_id) = string(body, "sessionId") else {
            return Err(Reply::error(
                400,
                "missing-sessionId",
                "`sessionId` is required.",
            ));
        };
        if let Some(keys) = string(body, "keys") {
            sessions.write(session_id, key_bytes(keys));
        } else if let Some(bytes) = string(body, "bytes") {
            let detail =
                "Raw `bytes` form requires Settings → Developer → Allow Unsafe Operations.";
            self.require_unsafe(detail)?;
            sessions.write(session_id, &String::from_utf8_lossy(&from_base64(bytes)));
        } else {
            return Err(Reply::error(
                400,
                "missing-input",
                "Provide `keys` or `bytes`.",
            ));
        }
        Ok(Reply::ok(&json!({ "ok": true })))
    }

    /// `POST /inject-session-event` with `{ sessionId, event }`
    pub(super) fn inject_session_event(&self, body: &Value) -> Answer {
        let sessions = self.sessions(NO_SESSIONS)?;
        let (Some(session_id), Some(event)) = (string(body, "sessionId"), body.get("event")) else {
            let detail = "`sessionId` and `event` are required.";
            return Err(Reply::error(400, "missing-fields", detail));
        };
        sessions.ingest_event(session_id, event.clone())?;
        Ok(Reply::ok(&json!({ "ok": true })))
    }

    /// `POST /capture-trace` with `{ sessionId }`: copies what a session's agent did to a folder of its own.
    pub(super) async fn capture_trace(&self, body: &Value) -> Answer {
        let Some(session_id) = text(body, "sessionId").map(str::to_owned) else {
            return Err(Reply::error(
                400,
                "missing-sessionId",
                "`sessionId` is required.",
            ));
        };
        if session_id.contains(['/', '\\', '\0']) || session_id.contains("..") {
            let detail = "`sessionId` contains illegal characters.";
            return Err(Reply::error(400, "invalid-sessionId", detail));
        }
        let Some(root) = self.app.project_root().filter(|root| !root.is_empty()) else {
            return Err(Reply::error(
                503,
                "no-project",
                "Preview has no project open.",
            ));
        };
        let sessions = self.sessions(NO_SESSIONS)?;
        let (files, platform) = (self.parts.files.clone(), self.parts.platform);
        let (clock, version) = (self.parts.clock.clone(), self.app.version());
        blocking(move || {
            let source = platform.join(&[&root, ".kangentic", "sessions", &session_id]);
            if !files.exists(&source) {
                let detail = format!("No session directory at {source}.");
                return Err(Reply::error(404, "no-session-dir", &detail));
            }
            let name = format!("{}-{session_id}", file_time(clock.now_ms()));
            let target = platform.join(&[&root, ".kangentic", "traces", &name]);
            let made = files.create_directories(&target);
            made.map_err(|error| Reply::error(500, "mkdir-failed", &error.to_string()))?;
            let (mut copied, mut skipped) = (Vec::new(), Vec::new());
            for (name, has_older) in TRACE_FILES {
                let newer = platform.join(&[&source, name]);
                let older = has_older.then(|| files.read(&format!("{newer}.1")).ok());
                let parts = [older.flatten(), files.read(&newer).ok()];
                let parts: Vec<Vec<u8>> = parts.into_iter().flatten().collect();
                let is_copied = !parts.is_empty()
                    && files
                        .write(&platform.join(&[&target, name]), &parts.concat())
                        .is_ok();
                let list = if is_copied { &mut copied } else { &mut skipped };
                list.push(name);
            }
            let write = |name: &str, value: &Value| {
                let text = js::stringify_pretty(value);
                let written = files.write(&platform.join(&[&target, name]), text.as_bytes());
                written.map_err(Unexpected::from)
            };
            write("transitions.json", &sessions.activity_stats(&session_id))?;
            let meta = TraceMeta {
                captured_at: crate::iso_string(clock.now_ms()),
                session_id: &session_id,
                kangentic_version: version,
                copied: &copied,
                skipped: &skipped,
                note: TRACE_NOTE,
            };
            write("meta.json", &json!(meta))?;
            Ok(Reply::ok(
                &json!({ "path": target, "copied": copied, "skipped": skipped }),
            ))
        })
        .await
    }
}
