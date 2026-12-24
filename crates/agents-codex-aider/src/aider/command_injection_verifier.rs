//! `command-injection-verifier.ts`: whether Aider took a command the app typed.

use kangentic_agent_launch::conversation::TranscriptTailCache;
use kangentic_shared_domain::js;
use kangentic_shared_types::SubmissionContext;

use super::history_paths::aider_history_path;
use crate::Machine;
use crate::shared::filled;

/// How far a file's time may lie before the moment the text was sent.
const SENT_AT_TOLERANCE_MS: f64 = 50.0;

/// `extractLastAiderUserPrompt(lines)`: the message the file ends on. `None` when it ends on something else.
#[must_use]
pub fn extract_last_aider_user_prompt(lines: &[String]) -> Option<String> {
    let end = lines.iter().rposition(|line| !js::trim(line).is_empty())? + 1;
    let start = lines[..end]
        .iter()
        .rposition(|line| !line.starts_with("####"))
        .map_or(0, |other| other + 1);
    if start == end {
        return None;
    }
    let message: Vec<&str> = lines[start..end]
        .iter()
        .map(|line| js::trim(&line[4..]))
        .collect();
    Some(js::trim(&message.join("\n")).to_owned())
}

/// `createAiderCommandInjectionVerifier()`: whether the newest message in the session's file is the text that was
/// sent. A file last written before then is no answer yet. Reads the disk.
#[must_use]
pub fn is_aider_command_submitted(
    machine: &Machine,
    tails: &TranscriptTailCache,
    context: &SubmissionContext,
) -> bool {
    let SubmissionContext::CommandInjection {
        text,
        agent_session_id,
        cwd,
        sent_at,
        ..
    } = context
    else {
        return false;
    };
    let Some(cwd) = filled(cwd.as_deref()) else {
        return false;
    };
    let path = aider_history_path(cwd, agent_session_id.as_deref(), machine.platform);
    let sent_at = sent_at.map_or_else(|| machine.clock.now_ms() as f64, |sent_at| sent_at.get());
    let Ok(stat) = machine.disk.stat(&path) else {
        return false;
    };
    if stat.modified_ns as f64 / 1e6 < sent_at - SENT_AT_TOLERANCE_MS {
        return false;
    }
    tails
        .read_lines(&*machine.disk, &path)
        .and_then(|lines| extract_last_aider_user_prompt(&lines))
        .is_some_and(|prompt| prompt == js::trim(text))
}
