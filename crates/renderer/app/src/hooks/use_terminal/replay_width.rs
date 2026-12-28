//! Whether a session's screen still fits once it is written into the terminal.
//!
//! A terminal wraps its lines again when its width changes, but not those of a program that fills the screen. Such
//! a screen, written at a width the terminal no longer has, stays broken until it is written again.

use serde::Serialize;

/// How often a screen is written again because of its width, one after the other.
const MAX_REPLAY_WIDTH_REPLAYS: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidthAcceptReason {
    /// The terminal was gone at one of the two times.
    UnknownWidth,
    WidthHeld,
    /// The terminal wraps these lines by itself.
    NormalBuffer,
    AttemptCap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(
    tag = "action",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum ReplayWidthDecision {
    Accept {
        reason: WidthAcceptReason,
        /// Whether the next screen that does not fit may be written again.
        refund_budget: bool,
    },
    Replay {
        next_attempts: u32,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct ReplayWidth {
    /// The terminal's width as the screen was written.
    pub cols_at_write: Option<u32>,
    pub cols_now: Option<u32>,
    /// Whether a program fills the screen now.
    pub alt_screen: bool,
    /// How often this screen was written again already.
    pub attempts: u32,
}

/// Whether the screen stays or is written again.
#[must_use]
pub fn resolve_replay_width_action(width: ReplayWidth) -> ReplayWidthDecision {
    let reason = match (width.cols_at_write, width.cols_now) {
        (None, _) | (_, None) => WidthAcceptReason::UnknownWidth,
        (Some(at_write), Some(now)) if at_write == now => WidthAcceptReason::WidthHeld,
        _ if !width.alt_screen => WidthAcceptReason::NormalBuffer,
        _ if width.attempts >= MAX_REPLAY_WIDTH_REPLAYS => WidthAcceptReason::AttemptCap,
        _ => {
            let next_attempts = width.attempts + 1;
            return ReplayWidthDecision::Replay { next_attempts };
        }
    };
    ReplayWidthDecision::Accept {
        reason,
        refund_budget: reason != WidthAcceptReason::AttemptCap,
    }
}
