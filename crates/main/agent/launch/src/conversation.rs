//! What the app reads out of an agent's own conversation file.

mod anchor;
mod page;
mod preview;
mod run_transcript;
mod scan;
mod session_start;
mod submitted;
mod tail;
mod tool_calls;
mod truncation;

pub use anchor::{TranscriptAnchor, TranscriptPositionSource};
pub use page::{
    JsonlCursor, JsonlHistory, JsonlLine, PAGE_READ_BUDGET_MS, TranscriptPage, TranscriptPageRead,
    TranscriptPageReadRequest, jsonl_earlier_history, jsonl_source_token, read_jsonl_history_page,
    split_jsonl_lines, stamp_origin,
};
pub use preview::{MESSAGE_PREVIEW_MAX_CHARS, assistant_message_previews, last_assistant_preview};
pub use run_transcript::{RunTranscriptInput, resolve_run_transcript_path};
pub use scan::{
    JsonlWindow, JsonlWindowOptions, MostRecentDirs, RankedEntry, SESSION_SCAN_HEAD_BYTES,
    count_newlines_before, list_most_recent_dirs, list_most_recent_files, parse_jsonl_records,
    read_head_bytes, read_jsonl_window, read_tail_bytes, read_whole_file, stream_jsonl_records,
    stream_jsonl_views,
};
pub use session_start::session_start_of_line;
pub use submitted::{
    ResolveTranscriptPath, SubmittedTextReader, TAIL_BYTES, TAIL_CACHE_LIMIT, TranscriptTailCache,
    UserTurnRecord, scan_for_submitted_text,
};
pub use tail::format_conversation_tail;
pub use tool_calls::{
    ApplyLine, CallWindow, TOOL_CALL_READ_CHUNK_BYTES, ToolCallCursor, ToolCallCursors,
    ToolCallEntry, for_each_complete_line, tool_call_timestamp_ms,
};
pub use truncation::{
    MAX_PARSE_SOURCE_BYTES, TruncatedHistory, build_truncation_marker, cap_to_newest_entries,
    prepend_truncation_marker,
};
