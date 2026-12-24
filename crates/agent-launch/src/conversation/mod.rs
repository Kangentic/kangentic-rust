//! What the app reads out of an agent's own conversation file.

mod anchor;
mod preview;
mod session_start;
mod tail;
mod truncation;

pub use anchor::{TranscriptAnchor, TranscriptPositionSource};
pub use preview::{MESSAGE_PREVIEW_MAX_CHARS, assistant_message_previews, last_assistant_preview};
pub use session_start::session_start_of_line;
pub use tail::format_conversation_tail;
pub use truncation::{
    MAX_PARSE_SOURCE_BYTES, TruncatedHistory, build_truncation_marker, cap_to_newest_entries,
    prepend_truncation_marker,
};
