//! The tool calls of a conversation, for the counts beside a session.

use jiff::tz::TimeZone;
use kangentic_agent_launch::conversation::{ToolCallCursor, ToolCallEntry, tool_call_timestamp_ms};

use crate::claude::transcript::tool_result_tokens::estimate_tool_result_tokens;
use crate::json;

/// Whether a subagent made the call. What it got back is not part of the conversation.
#[derive(Debug, Clone, Copy)]
pub(super) struct IsSidechain(bool);

/// Takes one line of the file: the calls of the agent's, or the results of a user's.
pub(super) fn apply_tool_call_line(cursor: &mut ToolCallCursor<IsSidechain>, line: &str) {
    let may_hold_tool_use = line.contains("\"tool_use\"");
    if !may_hold_tool_use && !line.contains("\"tool_result\"") {
        return;
    }
    let Some(record) = json::parse_record(line) else {
        return;
    };
    let content =
        json::object(&record, "message").and_then(|message| json::list(message, "content"));
    let Some(content) = content else {
        return;
    };
    let blocks = content.iter().filter_map(|block| block.as_object());
    match json::text(&record, "type") {
        Some("assistant") if may_hold_tool_use => {
            // The cursors take a plain function, so it cannot have the `Machine` and its zone. Claude writes times in UTC.
            let timestamp_ms = tool_call_timestamp_ms(record.get("timestamp"), &TimeZone::system());
            let is_sidechain = IsSidechain(json::is_true(&record, "isSidechain"));
            for block in blocks.filter(|block| json::text(block, "type") == Some("tool_use")) {
                let call = ToolCallEntry {
                    timestamp_ms,
                    tool_name: json::filled_text(block, "name")
                        .unwrap_or("tool")
                        .to_owned(),
                    result_tokens: None,
                    extra: is_sidechain,
                };
                cursor.add(json::text(block, "id").unwrap_or(""), call);
            }
        }
        Some("user") => {
            for block in blocks.filter(|block| json::text(block, "type") == Some("tool_result")) {
                let call = json::text(block, "tool_use_id").and_then(|id| cursor.call_mut(id));
                if let Some(call) =
                    call.filter(|call| !call.extra.0 && call.result_tokens.is_none())
                {
                    call.result_tokens = Some(estimate_tool_result_tokens(block.get("content")));
                }
            }
        }
        _ => {}
    }
}
