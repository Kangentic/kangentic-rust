//! Counts a finished session's tool calls again, from its own log of events.

use std::io;
use std::path::Path;

use indexmap::IndexMap;
use kangentic_shared_types::{Number, OrUnknown, PerToolStat, SessionEvent};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::events::new_event;
use crate::usage_accumulator::UsageAccumulator;

/// The logs on the disk. Reading them blocks, and one can be a hundred megabytes.
pub trait EventLogs {
    /// Whether the file is there.
    ///
    /// # Errors
    /// When it is not, or nobody can tell.
    fn check(&self, file: &Path) -> io::Result<()>;

    /// `streamJsonlRecords`: gives each line that is a JSON object to `on_record`, and says whether the file
    /// was read to its end.
    fn read_records(&self, file: &Path, on_record: &mut dyn FnMut(&Map<String, Value>)) -> bool;
}

/// What was counted again.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ToolBreakdownReplayResult {
    /// By session id, for each log that was read to its end.
    pub breakdowns: IndexMap<String, Vec<PerToolStat>>,
    /// The sessions whose log is there and could not be read to its end. They can be tried again.
    pub unreadable: Vec<String>,
}

/// Counts the tool calls of each session in `sessions_folder`. A session without a log is in neither list.
#[must_use]
pub fn replay_tool_breakdowns(
    logs: &dyn EventLogs,
    sessions_folder: &Path,
    session_ids: &[String],
) -> ToolBreakdownReplayResult {
    let mut result = ToolBreakdownReplayResult::default();
    for session_id in session_ids {
        // The id becomes a folder name.
        let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        if session_id.is_empty() || !session_id.bytes().all(is_plain) {
            continue;
        }
        let file = sessions_folder.join(session_id).join("events.jsonl");
        match logs.check(&file) {
            Ok(()) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                continue;
            }
            Err(_) => {
                result.unreadable.push(session_id.clone());
                continue;
            }
        }
        let mut accumulator = UsageAccumulator::default();
        let read_whole = logs.read_records(&file, &mut |record| {
            if let Some(event) = tool_event(record) {
                accumulator.record_tool_event(session_id, &event);
            }
        });
        if read_whole {
            let breakdown = accumulator.tool_breakdown(session_id);
            result.breakdowns.insert(session_id.clone(), breakdown);
        } else {
            result.unreadable.push(session_id.clone());
        }
    }
    result
}

/// The parts of a record that count for tool calls. Only the time and the kind have to be there, so a record
/// with an odd value elsewhere still counts.
fn tool_event(record: &Map<String, Value>) -> Option<SessionEvent> {
    let text = |key: &str| record.get(key).and_then(Value::as_str).map(str::to_owned);
    let number = |key: &str| record.get(key).and_then(Value::as_f64).map(Number::new);
    let known = match OrUnknown::from_text(record.get("type")?.as_str()?) {
        OrUnknown::Known(known) => known,
        OrUnknown::Unknown(_) => return None,
    };
    Some(SessionEvent {
        tool: text("tool"),
        detail: text("detail"),
        tool_id: text("toolId"),
        cost_usd: number("costUsd"),
        input_tokens: number("inputTokens"),
        output_tokens: number("outputTokens"),
        ..new_event(number("ts")?.get(), known)
    })
}
