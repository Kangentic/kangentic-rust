//! `permission-rejection-transcript.ts`: which of the calls that wait for a permission were refused. Claude runs no
//! hook for a refusal, and writes it only to the conversation.

use std::collections::HashSet;
use std::io;

use indexmap::IndexSet;
use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::transcript::subagent_usage_parser::locate_claude_subagent_dir;
use kangentic_agent_claude::claude::transcript::transcript_locator::{
    ClaudeTranscriptLocator, ClaudeTranscriptQuery,
};
use kangentic_shared_domain::js;
use serde_json::Value;

/// How long a hook has to say it first. An approved call that failed writes an error as well.
const HOOK_SETTLE_MS: i64 = 2_500;
/// The end of the file is enough, and it is read every two seconds.
const TAIL_BYTES: u64 = 256 * 1024;
const NANOSECONDS_IN_A_MILLISECOND: i128 = 1_000_000;

/// The last whole lines of a file.
fn read_tail(machine: &Machine, path: &str) -> io::Result<String> {
    let file = machine.disk.open(path)?;
    let size = file.size()?;
    let start = size.saturating_sub(TAIL_BYTES);
    let bytes = file.read_at(start, usize::try_from(size - start).unwrap_or(usize::MAX))?;
    let text = String::from_utf8_lossy(&bytes);
    if start == 0 {
        return Ok(text.into_owned());
    }
    let whole_lines = text
        .split_once('\n')
        .map_or("", |(_, whole_lines)| whole_lines);
    Ok(whole_lines.to_owned())
}

/// The conversations of the agents this one started, those written to since then.
fn subagent_transcripts_written_since(
    machine: &Machine,
    directory: &str,
    since_ms: i64,
) -> Vec<String> {
    let mut names = machine.disk.names_in(directory).unwrap_or_default();
    if !machine.platform.is_windows() {
        // As Node lists a folder. Windows gives them in its own order in both.
        names.sort_unstable();
    }
    let transcripts = names
        .into_iter()
        .filter(|name| name.ends_with(".jsonl"))
        .map(|name| machine.platform.join(&[directory, &name]));
    let since_ns = i128::from(since_ms) * NANOSECONDS_IN_A_MILLISECOND;
    let is_recent = |path: &String| {
        let stat = machine.disk.stat(path);
        stat.is_ok_and(|stat| stat.modified_ns >= since_ns)
    };
    transcripts.filter(is_recent).collect()
}

/// `reportRejectedPromptTools(options)`: those of `tool_ids` that have an error for a result, written since `since_ms`.
/// Whatever the error says, the wait is over. It does not wait for a search: [`ClaudeTranscriptLocator::peek`].
#[must_use]
pub fn report_rejected_prompt_tools(
    machine: &Machine,
    locator: &ClaudeTranscriptLocator,
    query: &ClaudeTranscriptQuery,
    tool_ids: &[String],
    since_ms: i64,
) -> Vec<String> {
    if tool_ids.is_empty() {
        return Vec::new();
    }
    let mut files = vec![locator.peek(query)];
    let directory = locate_claude_subagent_dir(locator, query);
    files.extend(subagent_transcripts_written_since(
        machine, &directory, since_ms,
    ));
    let tracked: HashSet<&str> = tool_ids.iter().map(String::as_str).collect();
    let settled_by = machine.clock.now_ms() - HOOK_SETTLE_MS;
    let mut rejected = IndexSet::new();
    for text in files
        .iter()
        .filter_map(|file| read_tail(machine, file).ok())
    {
        for line in text.split('\n') {
            if !tracked.iter().any(|tool_id| line.contains(tool_id)) {
                continue;
            }
            let Some(record) = crate::json_object(line) else {
                continue;
            };
            let text_of = |key: &str| record.get(key).and_then(Value::as_str);
            let stamp = text_of("timestamp").and_then(|stamp| js::parse_date(stamp, &machine.zone));
            let stamped_at = stamp.unwrap_or(0);
            if text_of("type") != Some("user") || stamped_at < since_ms || stamped_at > settled_by {
                continue;
            }
            let content = record
                .get("message")
                .and_then(|message| message.get("content"));
            for block in content.and_then(Value::as_array).into_iter().flatten() {
                let is_error = block.get("is_error") == Some(&Value::Bool(true));
                let is_result = block.get("type").and_then(Value::as_str) == Some("tool_result");
                let tool_id = block.get("tool_use_id").and_then(Value::as_str);
                if let Some(tool_id) =
                    tool_id.filter(|id| is_error && is_result && tracked.contains(id))
                {
                    rejected.insert(tool_id.to_owned());
                }
            }
        }
    }
    rejected.into_iter().collect()
}
