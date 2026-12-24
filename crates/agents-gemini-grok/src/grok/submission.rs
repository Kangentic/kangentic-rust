//! `command-injection-verifier.ts`: whether a text that was typed into Grok became a message of the user.

use kangentic_agent_launch::conversation::{SubmittedTextReader, TranscriptTailCache, UserTurnRecord};
use kangentic_agents_copilot_kimi_cursor::cursor::cursor_displayed_user_text;
use kangentic_shared_types::SubmissionContext;

use super::session_paths::locate_grok_transcript_file;
use super::transcript::{extract_text_content, unwrap_user_query};
use crate::Machine;
use crate::json::{filled_text, object, parse_record, text};

/// `extractGrokUserTurn(line)`: a message of the user, in either of the two forms Grok writes one.
#[must_use]
pub fn extract_grok_user_turn(line: &str) -> Option<UserTurnRecord> {
    let record = parse_record(line)?;
    let turn = |text| UserTurnRecord {
        timestamp_ms: None,
        text,
    };
    if text(&record, "role") == Some("user")
        && let Some(message) = object(&record, "message")
    {
        let stored = extract_text_content(message.get("content"))?;
        return cursor_displayed_user_text(&stored).map(turn);
    }
    // Grok wrote a synthetic one itself.
    if text(&record, "type") != Some("user") || filled_text(&record, "synthetic_reason").is_some() {
        return None;
    }
    let said = extract_text_content(record.get("content"))?;
    Some(turn(unwrap_user_query(&said).to_owned()))
}

/// `createGrokCommandInjectionVerifier()`. Reads the disk.
#[must_use]
pub fn is_grok_command_submitted(
    machine: &Machine,
    tails: &TranscriptTailCache,
    context: &SubmissionContext,
) -> bool {
    SubmittedTextReader {
        cache: tails,
        disk: &*machine.disk,
        resolve_path: &|agent_session_id, cwd, place| {
            locate_grok_transcript_file(machine, cwd, agent_session_id, place)
        },
        extract_user_turn: extract_grok_user_turn,
    }
    .is_submitted(context, machine.clock.now_ms())
}
