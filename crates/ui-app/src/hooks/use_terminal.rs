//! A terminal in its pane.

pub mod pty_echo;
pub mod replay_width;
pub mod theme;

/// Whether a pane that keeps its terminal changed to another session. Nothing may do that: a terminal belongs to
/// the session it was made for.
#[must_use]
pub fn is_session_swap_without_remount(
    previous_session_id: Option<&str>,
    next_session_id: Option<&str>,
    has_live_terminal: bool,
) -> bool {
    has_live_terminal
        && previous_session_id.is_some()
        && next_session_id.is_some()
        && previous_session_id != next_session_id
}
