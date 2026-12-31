//! A transcript as a flat list of events, each tool call with its result.

use std::collections::{HashMap, HashSet};

use kangentic_shared_types::{
    Number, OrUnknown, TranscriptBlock, TranscriptEntry, TranscriptSystemSubtype,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::tool_diff::{FileEdit, parse_file_edit_tool};
use crate::js;
use kangentic_shared_types::text_enum;

/// The version of [`ConversationEvent`]'s shape.
pub const CONVERSATION_EVENT_SCHEMA_VERSION: u32 = 1;

/// The name of a call whose result is there and the call is not.
const ORPHAN_RESULT_NAME: &str = "(orphan result)";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutcome {
    pub content: String,
    pub is_error: bool,
}

text_enum! {
    pub enum ConversationRole {
        User = "user",
        Assistant = "assistant",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ConversationEvent {
    Message {
        role: ConversationRole,
        uuid: String,
        ts: Number,
        text: String,
    },
    Thinking {
        uuid: String,
        ts: Number,
        text: String,
    },
    ToolCall {
        uuid: String,
        ts: Number,
        tool_id: String,
        name: String,
        input: Value,
        result: Option<ToolOutcome>,
    },
    FileEdit {
        uuid: String,
        ts: Number,
        tool_id: String,
        name: String,
        edit: FileEdit,
        result: Option<ToolOutcome>,
    },
    System {
        uuid: String,
        ts: Number,
        subtype: OrUnknown<TranscriptSystemSubtype>,
        text: String,
    },
}

fn outcome(content: &str, is_error: Option<bool>) -> ToolOutcome {
    ToolOutcome {
        content: content.to_owned(),
        is_error: is_error.unwrap_or(false),
    }
}

/// The events of a transcript. A kind of entry or block this version does not know gives none.
#[must_use]
pub fn normalize_transcript(entries: &[TranscriptEntry]) -> Vec<ConversationEvent> {
    let mut results = HashMap::new();
    let mut calls = HashSet::new();
    for entry in entries {
        match entry {
            TranscriptEntry::ToolResult {
                tool_use_id,
                content,
                is_error,
                ..
            } => {
                results.insert(tool_use_id.as_str(), (content.as_str(), *is_error));
            }
            TranscriptEntry::Assistant { blocks, .. } => {
                calls.extend(blocks.iter().filter_map(|block| match block {
                    TranscriptBlock::ToolUse { id, .. } => Some(id.as_str()),
                    _ => None,
                }));
            }
            _ => {}
        }
    }

    let mut events = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            TranscriptEntry::User { uuid, ts, text, .. } => {
                events.push(ConversationEvent::Message {
                    role: ConversationRole::User,
                    uuid: uuid.clone(),
                    ts: *ts,
                    text: text.clone(),
                })
            }
            TranscriptEntry::System {
                uuid,
                ts,
                subtype,
                text,
                ..
            } => events.push(ConversationEvent::System {
                uuid: uuid.clone(),
                ts: *ts,
                subtype: subtype.clone(),
                text: text.clone(),
            }),
            TranscriptEntry::ToolResult {
                uuid,
                ts,
                tool_use_id,
                content,
                is_error,
                ..
            } if !calls.contains(tool_use_id.as_str()) => {
                events.push(ConversationEvent::ToolCall {
                    uuid: uuid.clone(),
                    ts: *ts,
                    tool_id: tool_use_id.clone(),
                    name: ORPHAN_RESULT_NAME.to_owned(),
                    input: Value::Null,
                    result: Some(outcome(content, *is_error)),
                })
            }
            TranscriptEntry::Assistant {
                uuid, ts, blocks, ..
            } => events.extend(blocks.iter().filter_map(|block| {
                normalize_block(block, uuid, *ts, |id| {
                    results
                        .get(id)
                        .map(|(content, is_error)| outcome(content, *is_error))
                })
            })),
            TranscriptEntry::ToolResult { .. } | TranscriptEntry::Unknown(_) => {}
        }
    }
    events
}

fn normalize_block(
    block: &TranscriptBlock,
    uuid: &str,
    ts: Number,
    result_of: impl Fn(&str) -> Option<ToolOutcome>,
) -> Option<ConversationEvent> {
    let uuid = uuid.to_owned();
    match block {
        TranscriptBlock::Text { text } => {
            (!js::trim(text).is_empty()).then(|| ConversationEvent::Message {
                role: ConversationRole::Assistant,
                uuid,
                ts,
                text: text.clone(),
            })
        }
        TranscriptBlock::Thinking { text } => Some(ConversationEvent::Thinking {
            uuid,
            ts,
            text: text.clone(),
        }),
        TranscriptBlock::ToolUse {
            id, name, input, ..
        } => {
            let (tool_id, name, result) = (id.clone(), name.clone(), result_of(id));
            Some(match parse_file_edit_tool(input) {
                Some(edit) => ConversationEvent::FileEdit {
                    uuid,
                    ts,
                    tool_id,
                    name,
                    edit,
                    result,
                },
                None => ConversationEvent::ToolCall {
                    uuid,
                    ts,
                    tool_id,
                    name,
                    input: input.clone(),
                    result,
                },
            })
        }
        TranscriptBlock::Unknown(_) => None,
    }
}
