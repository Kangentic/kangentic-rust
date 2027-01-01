//! `diff-panel.ts`: keeps Claude's diff panel closed when a session starts.
//!
//! The panel shares its rows with the conversation, so whoever reads the screen would read both as one line. Claude keeps
//! whether it is open in one place for all sessions, `.claude.json`, and has no flag for it. So the app writes it before
//! every start. `/diff` still opens it.

use kangentic_agent_launch::folders::{RewriteOptions, atomic_write_file_with_backup};
use kangentic_shared_domain::js;
use kangentic_shared_domain::missing_file::is_not_found;
use serde_json::Value;

use super::launch::claude_json_lock::{ClaudeJsonLock, ClaudeJsonLockError, claude_json_path};
use crate::Machine;
use crate::json::Record;

const LOG_TAG: &str = "[CLAUDE_DIFF_PANEL]";
const PANEL_KEY: &str = "diffSidebarOpen";

/// Closes the panel in the `.claude.json` of this computer's Claude. A lock that stays held only leaves the write out:
/// the panel then opens once.
///
/// Wait for its end. Dropped before, it gives the lock back while the write still runs.
///
/// # Errors
/// When the lock cannot be made at all.
pub async fn ensure_diff_panel_closed(
    machine: &Machine,
    lock: &ClaudeJsonLock,
) -> Result<(), ClaudeJsonLockError> {
    match lock.with_lock(None, machine.blocking(close_panel)).await {
        Err(error) if error.is_timeout() => {
            tracing::warn!("{LOG_TAG} Skipping the diff panel write; {error}");
            Ok(())
        }
        other => other,
    }
}

fn close_panel(machine: &Machine) {
    let path = claude_json_path(machine, None);
    let mut state = match machine.disk.read_text(&path) {
        // The file holds the user's login. One that is read while Claude writes it must not be written back. That goes
        // for JSON Rust cannot hold as well, such as half an emoji: written back it would be another text.
        Ok(raw) => {
            let Ok(Value::Object(state)) = serde_json::from_str(&raw) else {
                tracing::warn!("{LOG_TAG} {path} is not a JSON object; leaving it untouched");
                return;
            };
            state
        }
        Err(error) if is_not_found(&error) => Record::new(),
        Err(error) => {
            tracing::warn!("{LOG_TAG} Could not read {path}; leaving it untouched: {error}");
            return;
        }
    };
    if !apply_diff_panel_closed(&mut state) {
        return;
    }
    let options = RewriteOptions {
        backup: false,
        log_tag: LOG_TAG,
    };
    let text = js::stringify_pretty(&Value::Object(state));
    atomic_write_file_with_backup(&*machine.disk, &path, &text, options);
}

/// Closes the panel in what a `.claude.json` holds. `true` when that changed something.
pub fn apply_diff_panel_closed(state: &mut Record) -> bool {
    let closed = Value::Bool(false);
    state.insert(PANEL_KEY.to_owned(), closed.clone()) != Some(closed)
}
