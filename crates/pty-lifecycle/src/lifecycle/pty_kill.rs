//! Ending a terminal that may already be gone.

use crate::pty_handle::PtyHandle;

/// Ends the terminal, and says whether that worked. One that is gone, or that the system refuses to signal, is
/// no surprise and is not logged.
pub fn safe_kill_pty(pty: &dyn PtyHandle) -> bool {
    let Err(error) = pty.kill() else {
        return true;
    };
    if !matches!(error.code.as_deref(), Some("EACCES" | "ESRCH")) {
        tracing::warn!("[SESSION] pty.kill() failed: {error}");
    }
    false
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::pty_handle::PtyKillError;
    use crate::testing::log::StoryLog;
    use crate::testing::pty::FakePty;

    #[test]
    fn matches_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "safe-kill") {
            let error = case.argument::<Option<String>>(0).map(|code| PtyKillError {
                code: Some(code).filter(|code| !code.is_empty()),
                message: "Error: kill failed".to_owned(),
            });
            let (log, pty) = (StoryLog::default(), FakePty::failing(error));
            let landed = log.with_warnings(|| safe_kill_pty(&*pty));
            case.assert_returns(&json!({ "landed": landed, "warnings": log.take() }));
        }
    }
}
