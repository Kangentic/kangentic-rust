//! What a window and the process that runs the terminals say to each other, and input worth timing.

use std::sync::LazyLock;

use kangentic_shared_types::{Is, Number};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::js;

/// The exit code of a session whose terminal process went away under it.
pub const PTY_HOST_LOST_EXIT_CODE: i32 = -2;

/// Sessions lost within this time of each other are told about once.
pub const PTY_HOST_LOST_NOTICE_WINDOW_MS: u64 = 5_000;

/// From a window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ToPtyHostPortMessage {
    Write {
        session_id: String,
        data: String,
    },
    /// The window has drawn this much, in UTF-16 units.
    Ack {
        session_id: String,
        bytes: Number,
    },
}

/// To a window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FromPtyHostPortMessage {
    Data {
        session_id: String,
        data: String,
    },
    Scrollback {
        request_id: Number,
        data: String,
        /// Whether more is kept than `data` has.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_cut: bool,
    },
    ScrollbackFailed {
        request_id: Number,
        message: String,
    },
}

/// What a request for a terminal's earlier output returns: the output, or that it comes as a message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum ScrollbackInvokeResult {
    SentToPort {
        sent_to_port: Is<true>,
    },
    Returned {
        sent_to_port: Is<false>,
        data: String,
        /// Whether more is kept than `data` has.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_cut: bool,
    },
}

/// Input that is timed until the terminal answers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoundTripInput {
    Mouse,
    Key,
}

/// Whether the input is one mouse report and nothing else.
#[must_use]
pub fn is_single_mouse_report(data: &str) -> bool {
    static NAMED_REPORT: LazyLock<Regex> =
        LazyLock::new(|| js::pattern(r"^\x1b\[<[0-9]+;[0-9]+;[0-9]+[Mm]$"));
    NAMED_REPORT.is_match(data)
        || data
            .strip_prefix("\x1b[M")
            .is_some_and(|report| js::length(report) == 3)
}

/// Whether the input is one printable ASCII character or Backspace.
#[must_use]
pub fn is_single_keystroke(data: &str) -> bool {
    matches!(data.as_bytes(), [b' '..=0x7F | 0x08])
}
