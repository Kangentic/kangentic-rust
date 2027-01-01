//! `command-injection-verifier.ts`: whether Codex took a command the app typed.
//!
//! Codex writes a message to its rollout when it is sent, about a tenth of a second later at most. A slash command
//! never gets there, so the app does not ask about one.

use std::collections::HashMap;
use std::sync::Mutex;

use jiff::tz::TimeZone;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, place_from_stored};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{
    SubmittedTextReader, TranscriptTailCache, UserTurnRecord,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::SubmissionContext;
use serde_json::Value;

use super::session_history_parser::find_recent_rollout;
use super::transcript_parser::{is_context_wrapper, rollout_file_pattern};
use crate::Machine;
use crate::json::{object, parse_record, text};
use crate::shared::locked;

/// Where the rollouts of the sessions that are typed into are. The app holds one.
///
/// The app looks every 25 ms, so it must not search the folders each time.
#[derive(Debug, Default)]
pub struct CodexRolloutPaths {
    by_session: Mutex<HashMap<String, String>>,
}

impl CodexRolloutPaths {
    /// `resolveCodexRolloutPath(agentSessionId, place)`. Reads the disk.
    #[must_use]
    pub fn resolve(
        &self,
        machine: &Machine,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        let known = locked(&self.by_session).get(agent_session_id).cloned();
        if let Some(known) = known {
            if machine.disk.exists(&known) {
                return Some(known);
            }
            locked(&self.by_session).remove(agent_session_id);
        }
        let pattern = JsRegex::new(&rollout_file_pattern(agent_session_id), "");
        let found = find_recent_rollout(machine, place, &pattern)?;
        locked(&self.by_session).insert(agent_session_id.to_owned(), found.clone());
        Some(found)
    }

    /// `createCodexCommandInjectionVerifier()`: whether the text became a message of the user. Reads the disk.
    #[must_use]
    pub fn is_submitted(
        &self,
        machine: &Machine,
        tails: &TranscriptTailCache,
        context: &SubmissionContext,
    ) -> bool {
        // A host's rollout cannot be read from here. To say "not sent" would start a working session again.
        if let SubmissionContext::CommandInjection { cli_target, .. } = context
            && let Some(target) = cli_target.as_ref().and_then(Option::as_ref)
            && matches!(place_from_stored(target), Some(CliPlace::Ssh(_)))
        {
            return true;
        }
        SubmittedTextReader {
            cache: tails,
            disk: &*machine.disk,
            resolve_path: &|agent_session_id, _, place| {
                self.resolve(machine, agent_session_id, place)
            },
            // It takes no zone. Codex writes its times in UTC, so none is needed.
            extract_user_turn: |line| extract_codex_user_turn(line, &TimeZone::UTC),
        }
        .is_submitted(context, machine.clock.now_ms())
    }
}

/// `extractCodexUserTurn(line)`: a message of the user, in either of the two forms Codex writes one. `None` also for
/// a line that is not whole, where the original throws.
#[must_use]
pub fn extract_codex_user_turn(line: &str, zone: &TimeZone) -> Option<UserTurnRecord> {
    let record = parse_record(js::trim(line))?;
    let payload = object(&record, "payload")?;
    let message = match (text(&record, "type")?, text(payload, "type")?) {
        ("response_item", "message") if text(payload, "role") == Some("user") => {
            match payload.get("content")? {
                Value::Array(parts) => parts
                    .iter()
                    .filter_map(|part| text(part.as_object()?, "text"))
                    .collect(),
                Value::String(content) => content.clone(),
                _ => return None,
            }
        }
        ("event_msg", "user_message") => text(payload, "message")?.to_owned(),
        _ => return None,
    };
    if is_context_wrapper(&message) {
        return None;
    }
    let time = text(&record, "timestamp").and_then(|text| js::parse_date(text, zone));
    Some(UserTurnRecord {
        timestamp_ms: time.map(|time| time as f64),
        text: message,
    })
}
